using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using MultiWindowShare.Audio;
using MultiWindowShare.Capture;
using MultiWindowShare.Core;
using MultiWindowShare.UI;
using NAudio.CoreAudioApi;
using NAudio.Wave;
using NAudio.Wave.SampleProviders;
using Vortice.Direct3D;
using Vortice.Direct3D11;
using Vortice.DXGI;
using Vortice.Mathematics;

namespace MultiWindowShare.App;

// Headless check that the capture and compositing path really runs: builds the D3D11 device, compiles
// the shaders, captures real windows, presents frames, then exercises runtime add/remove and swap
// chain resize. Run with --smoke. The window sits off-screen so the check does not interrupt whatever
// is on the desktop.
internal static class Smoke
{
    private const double MinimumFps = 30;
    private const int MeasureMs = 2000;
    private const int SettleMs = 700;
    private const float ToneGain = 0.25f;
    private const int ToneLifetimeMs = 30000;
    private const int ToneStartTimeoutMs = 10000;

    public static int Run(int sourceCount, int frames)
    {
        List<CaptureTarget> all = [.. WindowEnumerator.TopLevelWindows(Environment.ProcessId)];
        List<CaptureTarget> targets = [.. all.Take(sourceCount)];
        if (targets.Count == 0)
        {
            Console.WriteLine("no capturable windows found");
            return 1;
        }

        using var form = new Form
        {
            StartPosition = FormStartPosition.Manual,
            Location = new System.Drawing.Point(-4000, -4000),
            ClientSize = new System.Drawing.Size(640, 360),
            ShowInTaskbar = false,
            Text = "MultiWindowShare smoke",
        };
        form.Show();

        bool ok;
        using (var compositor = new GridCompositor(form.Handle, 1920, 1080))
        {
            foreach (CaptureTarget target in targets)
            {
                compositor.AddSource(target.Handle, target.Title);
                Console.WriteLine($"source: {target.Title}");
            }

            RenderFrames(compositor, frames);
            Console.WriteLine($"presented {frames} frames at {compositor.Width}x{compositor.Height}");

            int live = PrintStatuses(compositor);
            Console.WriteLine(live == targets.Count
                ? $"all {live} sources delivered frames"
                : $"only {live} of {targets.Count} sources delivered frames");
            ok = live > 0;

            ok &= CheckAddRemove(compositor, all.Skip(targets.Count).ToList());
            ok &= CheckFit(compositor, 1920, 1080);
            compositor.SetStreamBox(1280, 720);
            ok &= CheckFit(compositor, 1280, 720);
        }

        ok &= CheckPreviews(targets);

        form.Close();

        using var animated = new AnimatedWindow();
        ok &= CheckSourceFrameRate(animated);
        ok &= CheckHiddenOutput([.. targets, new CaptureTarget(animated.Handle, animated.Title)]);
        ok &= CheckAudio(new CaptureTarget(animated.Handle, animated.Title));
        return ok ? 0 : 1;
    }

    public static void PlayTone(string deviceId)
    {
        using var enumerator = new MMDeviceEnumerator();
        using MMDevice device = enumerator.GetDevice(deviceId);
        using var output = new WasapiOut(device, AudioClientShareMode.Shared, true, 50);
        output.Init(new SignalGenerator(ProcessLoopbackCapture.SampleRate, ProcessLoopbackCapture.Channels)
        {
            Type = SignalGeneratorType.Sin,
            Frequency = 440,
            Gain = ToneGain,
        });
        output.Play();

        using var window = new Form
        {
            StartPosition = FormStartPosition.Manual,
            Location = new System.Drawing.Point(-4000, -4000),
            ClientSize = new System.Drawing.Size(320, 180),
            ShowInTaskbar = false,
            Text = "MultiWindowShare smoke tone",
        };
        using var lifetime = new System.Windows.Forms.Timer { Interval = ToneLifetimeMs };
        lifetime.Tick += (_, _) => window.Close();
        window.Shown += (_, _) =>
        {
            Console.WriteLine(window.Handle.ToInt64());
            Console.Out.Flush();
            lifetime.Start();
        };
        Application.Run(window);
    }

    private static bool CheckAudio(CaptureTarget ownWindow)
    {
        string? saved = AppSettings.Load().SinkDeviceId;
        AudioEndpoint? sink = AudioEndpoints.Render().FirstOrDefault(e => e.Id == saved);
        if (sink is null)
        {
            Console.WriteLine("audio skipped: no audio sink saved in settings, and the test tone must not reach speakers");
            return true;
        }

        using Process tone = Process.Start(new ProcessStartInfo(Environment.ProcessPath!, ["--smoke-tone", sink.Id])
        {
            UseShellExecute = false,
            RedirectStandardOutput = true,
        })!;
        try
        {
            Task<string?> line = tone.StandardOutput.ReadLineAsync();
            if (!line.Wait(ToneStartTimeoutMs) || !long.TryParse(line.Result, out long handle))
            {
                Console.WriteLine("audio failed: the tone helper never reported its window");
                return false;
            }

            var toneWindow = new CaptureTarget(new IntPtr(handle), "MultiWindowShare smoke tone");
            Dictionary<int, ProcessEntry> processes = AudioShare.Snapshot();
            bool tree = processes.TryGetValue(tone.Id, out ProcessEntry child) && child.ParentId == Environment.ProcessId
                && ProcessTree.IsAncestor(processes, Environment.ProcessId, tone.Id)
                && !ProcessTree.IsAncestor(processes, tone.Id, Environment.ProcessId);
            Console.WriteLine(tree ? "process tree ok: the tone process is a child of this one" : "process tree failed: the snapshot lost the tone process's parent");

            bool guarded;
            bool mixed;
            bool released;
            using (var audio = new AudioShare(sink.Id))
            {
                IReadOnlyDictionary<IntPtr, string> refused = audio.Follow([ownWindow]);
                guarded = refused.ContainsKey(ownWindow.Handle) && audio.SourceCount == 0;
                Console.WriteLine(guarded ? "echo guard ok: refused sound from this process's own window" : "echo guard failed: captured this process's own sound");

                mixed = CheckMix(audio, toneWindow, "audio mix");

                audio.Follow([]);
                Pump(200);
                audio.TakePeak();
                Pump(SettleMs);
                float after = audio.TakePeak();
                released = after < 0.001f && audio.SourceCount == 0;
                Console.WriteLine(released ? "audio source removal ok" : $"audio source removal failed: peak {after:0.000}");
            }

            bool restarted;
            using (var audio = new AudioShare(sink.Id))
            {
                restarted = CheckMix(audio, toneWindow, "audio restart");
            }

            return tree && guarded && mixed && released && restarted;
        }
        finally
        {
            tone.Kill();
        }
    }

    private static bool CheckMix(AudioShare audio, CaptureTarget source, string name)
    {
        var clock = Stopwatch.StartNew();
        IReadOnlyDictionary<IntPtr, string> problems = audio.Follow([source]);
        long followMs = clock.ElapsedMilliseconds;
        foreach (string problem in problems.Values)
        {
            Console.WriteLine($"  {problem}");
        }

        clock.Restart();
        while (clock.ElapsedMilliseconds < ToneStartTimeoutMs && audio.TakePeak() < ToneGain / 2)
        {
            Pump(100);
        }

        Pump(SettleMs);
        audio.TakePeak();
        Pump(MeasureMs);
        float peak = audio.TakePeak();
        bool ok = problems.Count == 0 && audio.SourceCount == 1 && Math.Abs(peak - ToneGain) < 0.02f;
        Console.WriteLine($"{(ok ? $"{name} ok" : $"{name} failed")}: peak {peak:0.000} from a {ToneGain:0.00} tone in another process's window, played into {audio.DeviceName}, capture started in {followMs} ms");
        return ok;
    }

    private static bool CheckAddRemove(GridCompositor compositor, List<CaptureTarget> spares)
    {
        if (spares.Count == 0)
        {
            Console.WriteLine("runtime add/remove skipped: no spare window");
            return true;
        }

        CaptureTarget extra = spares[0];
        int baseline = compositor.SourceStatuses().Count;
        compositor.AddSource(extra.Handle, extra.Title);
        RenderFrames(compositor, 30);
        int afterAdd = compositor.SourceStatuses().Count;

        compositor.RemoveSource(extra.Handle);
        RenderFrames(compositor, 30);
        int afterRemove = compositor.SourceStatuses().Count;

        bool ok = afterAdd == baseline + 1 && afterRemove == baseline;
        Console.WriteLine(ok ? "runtime add/remove ok" : $"runtime add/remove failed: {afterAdd} then {afterRemove}");
        return ok;
    }

    private static bool CheckFit(GridCompositor compositor, int boxWidth, int boxHeight)
    {
        FittedLayout expected = default;
        bool ok = false;
        var clock = Stopwatch.StartNew();
        while (!ok && clock.ElapsedMilliseconds < SettleMs * 4)
        {
            RenderFor(compositor, 100);
            expected = GridLayout.Fit(
                [.. compositor.SourceStatuses().Select(s => new SourceSize(s.Width, s.Height))], boxWidth, boxHeight);
            ok = compositor.Width == expected.Width && compositor.Height == expected.Height;
        }

        Console.WriteLine(ok
            ? $"canvas fits the {boxWidth}x{boxHeight} box at {compositor.Width}x{compositor.Height}"
            : $"canvas fit failed: {compositor.Width}x{compositor.Height}, expected {expected.Width}x{expected.Height}");
        return ok;
    }

    private static bool CheckSourceFrameRate(AnimatedWindow animated)
    {
        using var output = new Form
        {
            StartPosition = FormStartPosition.Manual,
            Location = new System.Drawing.Point(-4000, -4000),
            ClientSize = new System.Drawing.Size(640, 360),
            ShowInTaskbar = false,
            Text = "MultiWindowShare smoke fps",
        };
        output.Show();
        using var compositor = new GridCompositor(output.Handle, 1920, 1080);
        compositor.AddSource(animated.Handle, animated.Title);
        RenderFor(compositor, SettleMs);

        int before = compositor.SourceStatuses()[0].FramesArrived;
        RenderFor(compositor, MeasureMs);
        double fps = (compositor.SourceStatuses()[0].FramesArrived - before) * 1000.0 / MeasureMs;

        bool ok = fps >= MinimumFps;
        Console.WriteLine($"{(ok ? "source frame rate ok" : "source frame rate too low")}: {fps:0.#} fps from a {animated.PresentsPerSecond:0.#} fps window");

        System.Drawing.Size original = animated.ClientSize;
        animated.ClientSize = new System.Drawing.Size(original.Width + 160, original.Height + 90);
        System.Drawing.Size grown = animated.ClientSize;
        SourceStatus status = default;
        var clock = Stopwatch.StartNew();
        while (clock.ElapsedMilliseconds < MeasureMs)
        {
            RenderFor(compositor, 100);
            status = compositor.SourceStatuses()[0];
            if (status.Width == grown.Width && status.Height == grown.Height)
            {
                break;
            }
        }

        int arrived = status.FramesArrived;
        RenderFor(compositor, SettleMs);
        status = compositor.SourceStatuses()[0];
        bool followed = status.Width == grown.Width && status.Height == grown.Height && status.FramesArrived > arrived;
        Console.WriteLine(followed
            ? $"source resize ok: capture follows {original.Width}x{original.Height} -> {grown.Width}x{grown.Height} and keeps delivering"
            : $"source resize failed: capture is {status.Width}x{status.Height} after the window became {grown.Width}x{grown.Height}");
        animated.ClientSize = original;
        output.Close();
        return ok && followed;
    }

    private static bool CheckHiddenOutput(IReadOnlyList<CaptureTarget> targets)
    {
        var output = new OutputWindow(targets, 1920, 1080);
        string? closedWith = "never closed";
        output.Closed += error => closedWith = error;
        IReadOnlyList<string> failed = output.Open();
        foreach (string failure in failed)
        {
            Console.WriteLine($"  could not capture {failure}");
        }

        Pump(SettleMs);

        IntPtr hwnd = output.Handle;
        bool ok = true;
        IntPtr previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try
        {
            GetWindowRect(hwnd, out Rect window);
            GetClientRect(hwnd, out Rect client);
            var desktop = new Rectangle(GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79));
            var bounds = Rectangle.FromLTRB(window.Left, window.Top, window.Right, window.Bottom);
            bool hidden = !desktop.IntersectsWith(bounds);
            bool exact = client.Right == output.CanvasWidth && client.Bottom == output.CanvasHeight;
            GridCompositor? compositor = output.Compositor;
            bool fitted = compositor is not null && compositor.Width == output.CanvasWidth && compositor.Height == output.CanvasHeight;
            Console.WriteLine($"output window {bounds.Width}x{bounds.Height} at {bounds.X},{bounds.Y}, desktop {desktop}, client {client.Right}x{client.Bottom}, canvas {output.CanvasWidth}x{output.CanvasHeight}");
            Console.WriteLine(hidden ? "output window is off every monitor" : "output window overlaps a monitor");
            Console.WriteLine(exact && fitted ? "output window matches the canvas" : "output window does not match the canvas");
            ok &= hidden && exact && fitted;
        }
        finally
        {
            SetThreadDpiAwarenessContext(previous);
        }

        int exStyle = (int)GetWindowLongPtr(hwnd, -20);
        DwmGetWindowAttribute(hwnd, 14, out int cloaked, sizeof(int));
        bool listable = IsWindowVisible(hwnd) && !IsIconic(hwnd) && cloaked == 0
            && DiscordPicker.Lists(exStyle) && GetWindow(hwnd, 4) == IntPtr.Zero;
        bool background = GetForegroundWindow() != hwnd;
        Console.WriteLine(listable ? "output window passes the screen-share picker filters" : $"output window would be missing from screen-share pickers (ex style 0x{exStyle:X8})");
        Console.WriteLine(background ? "output window opened without taking focus" : "output window took focus");
        ok &= listable && background;

        ok &= CheckExternalCapture(hwnd, output.CanvasWidth, output.CanvasHeight);

        GridCompositor? before = output.Compositor;
        int sourceCount = before?.SourceStatuses().Count ?? 0;
        output.RequestRebuild();
        Pump(SettleMs * 2);
        GridCompositor? after = output.Compositor;
        bool rebuilt = after is not null && after != before && after.SourceStatuses().Count == sourceCount;
        Console.WriteLine(rebuilt ? $"compositor rebuilt with {sourceCount} sources" : $"compositor rebuild failed: {output.LastError}");
        ok &= rebuilt && CheckExternalCapture(hwnd, output.CanvasWidth, output.CanvasHeight);

        SendMessage(hwnd, 0x0112, 0xF020, IntPtr.Zero);
        Pump(200);
        bool stillUp = !IsIconic(hwnd);
        Console.WriteLine(stillUp ? "output window refuses to minimize" : "output window minimized");
        ok &= stillUp;

        output.Close();
        bool closed = closedWith is null && !IsWindow(hwnd);
        Console.WriteLine(closed ? "output window open/close ok" : $"output window close failed: {closedWith}");
        return ok && closed;
    }

    private static bool CheckExternalCapture(IntPtr hwnd, int width, int height)
    {
        D3D11.D3D11CreateDevice(null!, DriverType.Hardware, DeviceCreationFlags.BgraSupport, null!,
            out ID3D11Device? device, out ID3D11DeviceContext? context).CheckError();
        using (device)
        using (context)
        {
            var gate = new object();
            using var capture = new WindowCapture(hwnd, OutputWindow.Title, device!, context!, gate,
                Direct3D11Interop.CreateWinRtDevice(device!));
            Pump(SettleMs);
            int before = capture.FramesArrived;
            Pump(MeasureMs);
            double fps = (capture.FramesArrived - before) * 1000.0 / MeasureMs;
            bool ok = fps >= MinimumFps && capture.Width == width && capture.Height == height;
            Console.WriteLine($"{(ok ? "external capture ok" : "external capture failed")}: {fps:0.#} fps at {capture.Width}x{capture.Height}{(capture.LastError is null ? string.Empty : $", {capture.LastError}")}");
            return ok;
        }
    }

    // A single refusal is legitimate (a minimized window has nothing to paint), but a desktop where
    // no listed window produces a thumbnail means the preview path is broken.
    private static bool CheckPreviews(IReadOnlyList<CaptureTarget> targets)
    {
        Bitmap? scratch = null;
        int produced = 0;
        try
        {
            foreach (CaptureTarget target in targets)
            {
                using Bitmap? thumb = PreviewCapture.TryCapture(target.Handle, ref scratch, 96, 54);
                if (thumb is not null)
                {
                    produced++;
                }
            }
        }
        finally
        {
            scratch?.Dispose();
        }

        bool ok = produced > 0;
        Console.WriteLine(ok ? $"preview thumbs ok for {produced} of {targets.Count} windows" : "preview thumbs failed for every window");
        return ok;
    }

    private static void RenderFrames(GridCompositor compositor, int count)
    {
        for (int i = 0; i < count; i++)
        {
            compositor.WaitForFrame(100);
            compositor.Render();
            Application.DoEvents();
        }
    }

    private static void RenderFor(GridCompositor compositor, int milliseconds)
    {
        var clock = System.Diagnostics.Stopwatch.StartNew();
        while (clock.ElapsedMilliseconds < milliseconds)
        {
            RenderFrames(compositor, 1);
        }
    }

    private static void Pump(int milliseconds)
    {
        var clock = System.Diagnostics.Stopwatch.StartNew();
        while (clock.ElapsedMilliseconds < milliseconds)
        {
            Application.DoEvents();
            Thread.Sleep(5);
        }
    }

    private static int PrintStatuses(GridCompositor compositor)
    {
        int live = 0;
        foreach (SourceStatus status in compositor.SourceStatuses())
        {
            Console.WriteLine($"  {(status.HasFrame ? $"{status.Width}x{status.Height}" : "no texture")}  arrived={status.FramesArrived}  {status.Title}");
            if (status.LastError is not null)
            {
                Console.WriteLine($"        error: {status.LastError}");
            }

            if (status.HasFrame)
            {
                live++;
            }
        }

        return live;
    }

    private sealed class AnimatedWindow : IDisposable
    {
        private readonly Form _form;
        private readonly ID3D11Device _device;
        private readonly ID3D11DeviceContext _context;
        private readonly IDXGISwapChain1 _swapChain;
        private readonly ID3D11RenderTargetView _target;
        private readonly Thread _thread;
        private readonly System.Diagnostics.Stopwatch _clock = System.Diagnostics.Stopwatch.StartNew();
        private volatile bool _running = true;
        private int _presents;

        public AnimatedWindow()
        {
            _form = new Form
            {
                FormBorderStyle = FormBorderStyle.None,
                StartPosition = FormStartPosition.Manual,
                Location = new System.Drawing.Point(-4000, 0),
                ShowInTaskbar = false,
                Text = Title,
            };
            _form.Show();
            _form.ClientSize = new System.Drawing.Size(640, 360);

            D3D11.D3D11CreateDevice(null!, DriverType.Hardware, DeviceCreationFlags.BgraSupport, null!,
                out ID3D11Device? device, out ID3D11DeviceContext? context).CheckError();
            _device = device!;
            _context = context!;
            using IDXGIFactory2 factory = DXGI.CreateDXGIFactory1<IDXGIFactory2>();
            _swapChain = factory.CreateSwapChainForHwnd(_device, _form.Handle, new SwapChainDescription1
            {
                Width = 640,
                Height = 360,
                Format = Format.B8G8R8A8_UNorm,
                BufferCount = 2,
                BufferUsage = Usage.RenderTargetOutput,
                SwapEffect = SwapEffect.FlipDiscard,
                SampleDescription = new SampleDescription(1, 0),
            });
            using ID3D11Texture2D backBuffer = _swapChain.GetBuffer<ID3D11Texture2D>(0);
            _target = _device.CreateRenderTargetView(backBuffer);
            _thread = new Thread(Animate) { IsBackground = true, Name = "smoke-animated-source" };
            _thread.Start();
        }

        public string Title => "MultiWindowShare smoke animated source";

        public IntPtr Handle => _form.Handle;

        public System.Drawing.Size ClientSize
        {
            get => _form.ClientSize;
            set => _form.ClientSize = value;
        }

        public double PresentsPerSecond => _presents * 1000.0 / Math.Max(1, _clock.ElapsedMilliseconds);

        private void Animate()
        {
            while (_running)
            {
                _context.OMSetRenderTargets(_target);
                _context.ClearRenderTargetView(_target, new Color4((_presents % 60) / 60f, 0.3f, 0.6f, 1f));
                _swapChain.Present(1, PresentFlags.None);
                _presents++;
            }
        }

        public void Dispose()
        {
            _running = false;
            _thread.Join(1000);
            _context.ClearState();
            _context.Flush();
            _target.Dispose();
            _swapChain.Dispose();
            _context.Dispose();
            _device.Dispose();
            _form.Close();
            _form.Dispose();
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Rect
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [DllImport("user32.dll")]
    private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);

    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);

    [DllImport("user32.dll")]
    private static extern bool GetClientRect(IntPtr hwnd, out Rect rect);

    [DllImport("user32.dll")]
    private static extern int GetSystemMetrics(int index);

    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
    private static extern IntPtr GetWindowLongPtr(IntPtr hwnd, int index);

    [DllImport("user32.dll")]
    private static extern IntPtr GetWindow(IntPtr hwnd, uint command);

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr hwnd);

    [DllImport("user32.dll")]
    private static extern bool IsIconic(IntPtr hwnd);

    [DllImport("user32.dll")]
    private static extern bool IsWindow(IntPtr hwnd);

    [DllImport("user32.dll")]
    private static extern IntPtr SendMessage(IntPtr hwnd, int message, nint wParam, IntPtr lParam);

    [DllImport("dwmapi.dll")]
    private static extern int DwmGetWindowAttribute(IntPtr hwnd, int attribute, out int value, int size);
}
