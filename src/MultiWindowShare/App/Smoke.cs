using System.Windows.Forms;
using MultiWindowShare.Capture;
using MultiWindowShare.UI;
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

            ok &= CheckAddRemove(compositor, all.Skip(targets.Count).ToList(), targets.Count);
            ok &= CheckResize(compositor);
        }

        ok &= CheckPreviews(targets);

        form.Close();

        using (var animated = new AnimatedWindow())
        {
            ok &= CheckSourceFrameRate(animated);
        }

        using (var output = new CompositorForm(targets, 1920, 1080))
        {
            output.StartPosition = FormStartPosition.Manual;
            output.Location = new System.Drawing.Point(-4000, -4000);
            output.ShowInTaskbar = false;
            output.Show();
            for (int i = 0; i < 60; i++)
            {
                Application.DoEvents();
                Thread.Sleep(16);
            }

            output.Close();
        }

        Console.WriteLine("output window open/close ok");
        return ok ? 0 : 1;
    }

    private static bool CheckAddRemove(GridCompositor compositor, List<CaptureTarget> spares, int baseline)
    {
        if (spares.Count == 0)
        {
            Console.WriteLine("runtime add/remove skipped: no spare window");
            return true;
        }

        CaptureTarget extra = spares[0];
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
        output.Close();

        bool ok = fps >= MinimumFps;
        Console.WriteLine($"{(ok ? "source frame rate ok" : "source frame rate too low")}: {fps:0.#} fps from a {animated.PresentsPerSecond:0.#} fps window");
        return ok;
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

    private static bool CheckResize(GridCompositor compositor)
    {
        compositor.QueueResize(1280, 720);
        RenderFrames(compositor, 2);

        bool ok = compositor.Width == 1280 && compositor.Height == 720;
        Console.WriteLine(ok ? "swap chain resize ok" : $"swap chain resize failed: {compositor.Width}x{compositor.Height}");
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
}
