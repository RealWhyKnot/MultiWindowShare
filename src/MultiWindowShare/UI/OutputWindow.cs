using System.Runtime.InteropServices;
using System.Windows.Forms;
using MultiWindowShare.Capture;

namespace MultiWindowShare.UI;

internal sealed class OutputWindow : NativeWindow
{
    public const string Title = "MultiWindowShare Output";

    private const int WsPopup = unchecked((int)0x80000000);
    private const int WmSize = 0x0005;
    private const int WmClose = 0x0010;
    private const int WmGetMinMaxInfo = 0x0024;
    private const int WmWindowPosChanging = 0x0046;
    private const int WmDisplayChange = 0x007E;
    private const int WmSetIcon = 0x0080;
    private const int WmSysCommand = 0x0112;
    private const int WmCanvasResized = 0x8001;
    private const int WmSourceClosed = 0x8002;
    private const int WmRenderFailed = 0x8003;
    private const int ScMinimize = 0xF020;
    private const int SizeMinimized = 1;
    private const int SwShowNoActivate = 4;
    private const uint SwpNoSize = 0x0001;
    private const uint SwpNoMove = 0x0002;
    private const uint SwpNoZOrder = 0x0004;
    private const uint SwpNoActivate = 0x0010;
    private const int SmXVirtualScreen = 76;
    private const int SmYVirtualScreen = 77;
    private const int SmCxVirtualScreen = 78;
    private const int OffscreenGap = 64;
    private const int MaxTrackSize = 16384;
    private const uint FrameWaitMs = 100;
    private const int MaxConsecutiveRenderFailures = 50;
    private const int RenderRetryDelayMs = 100;
    private const int MaxRebuilds = 5;
    private const int RebuildBackoffMs = 500;
    private const int CleanFramesBeforeRebuildReset = 600;
    private const int CloseJoinTimeoutMs = 5000;
    private static readonly IntPtr PerMonitorAwareV2 = new(-4);
    private static readonly int WmTaskbarCreated = RegisterWindowMessage("TaskbarCreated");

    private readonly object _gate = new();
    private readonly List<CaptureTarget> _targets;
    private volatile GridCompositor? _compositor;
    private Thread? _renderThread;
    private volatile bool _running;
    private volatile bool _rebuildRequested;
    private bool _closed;
    private volatile string? _failure;
    private int _boxWidth;
    private int _boxHeight;

    public OutputWindow(IEnumerable<CaptureTarget> targets, int boxWidth, int boxHeight)
    {
        _targets = [.. targets];
        _boxWidth = boxWidth;
        _boxHeight = boxHeight;
        CanvasWidth = boxWidth;
        CanvasHeight = boxHeight;
    }

    public event Action<IntPtr>? SourceClosed;

    public event Action<int, int>? CanvasResized;

    public event Action<string?>? Closed;

    public int CanvasWidth { get; private set; }

    public int CanvasHeight { get; private set; }

    public GridCompositor? Compositor => _compositor;

    public string? LastError { get; private set; }

    public IReadOnlyList<string> Open()
    {
        IntPtr previous = SetThreadDpiAwarenessContext(PerMonitorAwareV2);
        try
        {
            Point origin = OffscreenOrigin();
            CreateHandle(new CreateParams
            {
                Caption = Title,
                Style = WsPopup,
                X = origin.X,
                Y = origin.Y,
                Width = CanvasWidth,
                Height = CanvasHeight,
            });
        }
        finally
        {
            SetThreadDpiAwarenessContext(previous);
        }

        if (AppIcon.Value is { } icon)
        {
            SendMessage(Handle, WmSetIcon, 0, icon.Handle);
            SendMessage(Handle, WmSetIcon, 1, icon.Handle);
        }

        ShowWindow(Handle, SwShowNoActivate);
        RemoveTaskbarButton();

        List<string> failed = [];
        lock (_gate)
        {
            _compositor = CreateCompositor(failed);
        }

        _running = true;
        _renderThread = new Thread(RenderLoop) { IsBackground = true, Name = "compositor-render" };
        _renderThread.Start();
        return failed;
    }

    public void AddSource(CaptureTarget target)
    {
        lock (_gate)
        {
            if (_targets.Any(t => t.Handle == target.Handle))
            {
                return;
            }

            _compositor?.AddSource(target.Handle, target.Title);
            _targets.Add(target);
        }
    }

    public void RemoveSource(IntPtr hwnd)
    {
        lock (_gate)
        {
            _targets.RemoveAll(t => t.Handle == hwnd);
            _compositor?.RemoveSource(hwnd);
        }
    }

    public void RequestRebuild()
    {
        _rebuildRequested = true;
    }

    public void SetStreamBox(int width, int height)
    {
        lock (_gate)
        {
            _boxWidth = width;
            _boxHeight = height;
            _compositor?.SetStreamBox(width, height);
        }
    }

    public void Close(string? error = null)
    {
        if (_closed)
        {
            return;
        }

        _closed = true;
        _running = false;
        bool joined = _renderThread is null || _renderThread.Join(CloseJoinTimeoutMs);
        lock (_gate)
        {
            if (joined)
            {
                _compositor?.Dispose();
            }

            _compositor = null;
        }

        if (Handle != IntPtr.Zero)
        {
            DestroyHandle();
        }

        Closed?.Invoke(error);
    }

    protected override void WndProc(ref Message m)
    {
        if (m.Msg == WmTaskbarCreated)
        {
            RemoveTaskbarButton();
        }

        switch (m.Msg)
        {
            case WmGetMinMaxInfo:
                base.WndProc(ref m);
                MinMaxInfo info = Marshal.PtrToStructure<MinMaxInfo>(m.LParam);
                info.MaxTrackWidth = MaxTrackSize;
                info.MaxTrackHeight = MaxTrackSize;
                Marshal.StructureToPtr(info, m.LParam, false);
                m.Result = IntPtr.Zero;
                return;

            case WmWindowPosChanging:
                WindowPos pos = Marshal.PtrToStructure<WindowPos>(m.LParam);
                Point origin = OffscreenOrigin();
                pos.X = origin.X;
                pos.Y = origin.Y;
                pos.Width = CanvasWidth;
                pos.Height = CanvasHeight;
                pos.Flags &= ~(SwpNoMove | SwpNoSize);
                Marshal.StructureToPtr(pos, m.LParam, false);
                m.Result = IntPtr.Zero;
                return;

            case WmDisplayChange:
                base.WndProc(ref m);
                Reposition();
                return;

            case WmSysCommand when ((int)m.WParam & 0xFFF0) == ScMinimize:
                m.Result = IntPtr.Zero;
                return;

            case WmSize when (int)m.WParam == SizeMinimized:
                base.WndProc(ref m);
                ShowWindowAsync(Handle, SwShowNoActivate);
                return;

            case WmClose:
                Close();
                return;

            case WmCanvasResized:
                CanvasWidth = (int)m.WParam;
                CanvasHeight = (int)m.LParam;
                Reposition();
                CanvasResized?.Invoke(CanvasWidth, CanvasHeight);
                return;

            case WmSourceClosed:
                IntPtr closed = m.WParam;
                lock (_gate)
                {
                    _targets.RemoveAll(t => t.Handle == closed);
                }

                SourceClosed?.Invoke(closed);
                return;

            case WmRenderFailed:
                Close(_failure);
                return;
        }

        base.WndProc(ref m);
    }

    private GridCompositor CreateCompositor(List<string> failed)
    {
        var compositor = new GridCompositor(Handle, _boxWidth, _boxHeight);
        compositor.SourceClosed += hwnd => Post(WmSourceClosed, hwnd, IntPtr.Zero);
        compositor.CanvasResized += (width, height) => Post(WmCanvasResized, width, height);
        foreach (CaptureTarget target in _targets.ToArray())
        {
            try
            {
                compositor.AddSource(target.Handle, target.Title);
            }
            catch (Exception ex)
            {
                failed.Add($"{target.Title}: {ex.Message}");
                Post(WmSourceClosed, target.Handle, IntPtr.Zero);
            }
        }

        return compositor;
    }

    private void RenderLoop()
    {
        int failures = 0;
        int rebuilds = 0;
        int cleanFrames = 0;
        while (_running)
        {
            GridCompositor? compositor = _compositor;
            if (compositor is null)
            {
                return;
            }

            if (_rebuildRequested)
            {
                _rebuildRequested = false;
                if (!Rebuild(ref rebuilds, new InvalidOperationException("Rebuild requested")))
                {
                    return;
                }

                continue;
            }

            try
            {
                compositor.WaitForFrame(FrameWaitMs);
                compositor.Render();
                failures = 0;
                if (++cleanFrames >= CleanFramesBeforeRebuildReset)
                {
                    rebuilds = 0;
                }
            }
            catch (Exception ex)
            {
                cleanFrames = 0;
                LastError = $"{ex.GetType().Name}: {ex.Message}";
                if (!_running)
                {
                    return;
                }

                if (!compositor.IsDeviceLost && ++failures < MaxConsecutiveRenderFailures)
                {
                    Thread.Sleep(RenderRetryDelayMs);
                    continue;
                }

                failures = 0;
                if (!Rebuild(ref rebuilds, ex))
                {
                    return;
                }
            }
        }
    }

    private bool Rebuild(ref int rebuilds, Exception cause)
    {
        while (_running)
        {
            if (++rebuilds > MaxRebuilds)
            {
                _failure = $"Rendering stopped: {cause.Message}";
                Post(WmRenderFailed, 0, 0);
                return false;
            }

            Thread.Sleep(RebuildBackoffMs * rebuilds);
            try
            {
                lock (_gate)
                {
                    GridCompositor? old = _compositor;
                    _compositor = null;
                    try
                    {
                        old?.Dispose();
                    }
                    catch (Exception)
                    {
                    }

                    if (!_running)
                    {
                        return false;
                    }

                    _compositor = CreateCompositor([]);
                }

                return true;
            }
            catch (Exception ex)
            {
                cause = ex;
                LastError = $"{ex.GetType().Name}: {ex.Message}";
            }
        }

        return false;
    }

    private void Reposition()
    {
        Point origin = OffscreenOrigin();
        SetWindowPos(Handle, IntPtr.Zero, origin.X, origin.Y, CanvasWidth, CanvasHeight, SwpNoZOrder | SwpNoActivate);
    }

    private void Post(int message, nint wParam, nint lParam)
    {
        PostMessage(Handle, message, wParam, lParam);
    }

    private void RemoveTaskbarButton()
    {
        try
        {
            var taskbar = (ITaskbarList)new TaskbarList();
            taskbar.HrInit();
            taskbar.DeleteTab(Handle);
            Marshal.ReleaseComObject(taskbar);
        }
        catch (COMException)
        {
        }
    }

    private static Point OffscreenOrigin() => new(
        GetSystemMetrics(SmXVirtualScreen) + GetSystemMetrics(SmCxVirtualScreen) + OffscreenGap,
        GetSystemMetrics(SmYVirtualScreen));

    [StructLayout(LayoutKind.Sequential)]
    private struct MinMaxInfo
    {
        public int ReservedX;
        public int ReservedY;
        public int MaxWidth;
        public int MaxHeight;
        public int MaxPositionX;
        public int MaxPositionY;
        public int MinTrackWidth;
        public int MinTrackHeight;
        public int MaxTrackWidth;
        public int MaxTrackHeight;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct WindowPos
    {
        public IntPtr Hwnd;
        public IntPtr InsertAfter;
        public int X;
        public int Y;
        public int Width;
        public int Height;
        public uint Flags;
    }

    [ComImport, Guid("56FDF342-FD6D-11D0-958A-006097C9A090"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface ITaskbarList
    {
        void HrInit();

        void AddTab(IntPtr hwnd);

        void DeleteTab(IntPtr hwnd);

        void ActivateTab(IntPtr hwnd);

        void SetActiveAlt(IntPtr hwnd);
    }

    [ComImport, Guid("56FDF344-FD6D-11D0-958A-006097C9A090")]
    private class TaskbarList
    {
    }

    [DllImport("user32.dll")]
    private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int RegisterWindowMessage(string message);

    [DllImport("user32.dll")]
    private static extern bool ShowWindow(IntPtr hwnd, int command);

    [DllImport("user32.dll")]
    private static extern int GetSystemMetrics(int index);

    [DllImport("user32.dll")]
    private static extern bool SetWindowPos(IntPtr hwnd, IntPtr insertAfter, int x, int y, int width, int height, uint flags);

    [DllImport("user32.dll")]
    private static extern bool ShowWindowAsync(IntPtr hwnd, int command);

    [DllImport("user32.dll")]
    private static extern bool PostMessage(IntPtr hwnd, int message, nint wParam, nint lParam);

    [DllImport("user32.dll")]
    private static extern IntPtr SendMessage(IntPtr hwnd, int message, nint wParam, IntPtr lParam);
}
