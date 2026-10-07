using System.Diagnostics;
using System.Runtime.InteropServices;
using MultiWindowShare.Capture;
using MultiWindowShare.Core;
using NAudio.CoreAudioApi;
using NAudio.Wave;

namespace MultiWindowShare.Audio;

internal sealed class AudioShare : IDisposable
{
    private const int PrimeMs = 40;
    private const int MaxBufferedMs = 200;
    private const int OutputLatencyMs = 40;
    private const int SamplesPerMs = ProcessLoopbackCapture.SampleRate / 1000 * ProcessLoopbackCapture.Channels;
    private const uint SnapProcess = 0x00000002;
    private const uint ProcessQueryLimitedInformation = 0x1000;
    private static readonly IntPtr InvalidHandle = new(-1);
    private static readonly string[] CallApps = ["Discord", "DiscordPTB", "DiscordCanary", "DiscordDevelopment"];

    private readonly AudioMix _mix = new(PrimeMs * SamplesPerMs, MaxBufferedMs * SamplesPerMs);
    private readonly Dictionary<int, ProcessLoopbackCapture> _captures = [];
    private readonly MMDevice _device;
    private readonly WasapiOut _output;
    private readonly MixProvider _provider;

    public AudioShare(string deviceId)
    {
        using var enumerator = new MMDeviceEnumerator();
        _device = enumerator.GetDevice(deviceId);
        DeviceName = _device.FriendlyName;
        _provider = new MixProvider(_mix);
        _output = new WasapiOut(_device, AudioClientShareMode.Shared, true, OutputLatencyMs);
        try
        {
            _output.PlaybackStopped += (_, e) => Stopped?.Invoke(e.Exception?.Message ?? "audio output stopped");
            _output.Init(_provider);
            _output.Play();
        }
        catch
        {
            _output.Dispose();
            _device.Dispose();
            throw;
        }
    }

    public event Action<string>? Stopped;

    public string DeviceName { get; }

    public int SourceCount => _captures.Count;

    public float TakePeak() => _provider.TakePeak();

    public IReadOnlyDictionary<IntPtr, string> Follow(IReadOnlyList<CaptureTarget> targets)
    {
        var problems = new Dictionary<IntPtr, string>();
        var owners = new Dictionary<int, List<CaptureTarget>>();
        foreach (CaptureTarget target in targets)
        {
            int pid = AudioProcessOf(target.Handle);
            if (pid == 0)
            {
                continue;
            }

            if (IsCallApp(pid))
            {
                problems[target.Handle] = $"{target.Title}: Discord's own sound is the call, and sending it back would echo";
                continue;
            }

            if (!owners.TryGetValue(pid, out List<CaptureTarget>? list))
            {
                owners[pid] = list = [];
            }

            list.Add(target);
        }

        AudioPlan plan = ProcessTree.Plan(Snapshot(), Environment.ProcessId, owners.Keys);
        foreach (int pid in plan.ContainsSelf)
        {
            foreach (CaptureTarget target in owners[pid])
            {
                problems[target.Handle] = $"{target.Title}: MultiWindowShare was started from this app, and its sound would loop back into the mix";
            }
        }

        foreach (KeyValuePair<int, string> failure in Capture(plan.Capture))
        {
            foreach (CaptureTarget target in owners[failure.Key])
            {
                problems[target.Handle] = $"{target.Title}: {failure.Value}";
            }
        }

        return problems;
    }

    public IReadOnlyDictionary<int, string> Capture(IReadOnlyCollection<int> pids)
    {
        foreach (int pid in _captures.Keys.Except(pids).ToList())
        {
            _captures[pid].Dispose();
            _captures.Remove(pid);
        }

        var failures = new Dictionary<int, string>();
        foreach (int pid in pids.Except(_captures.Keys).ToList())
        {
            var capture = new ProcessLoopbackCapture(pid, _mix);
            try
            {
                capture.Start();
                _captures[pid] = capture;
            }
            catch (Exception ex)
            {
                failures[pid] = $"sound capture failed: {ex.Message}";
            }
        }

        return failures;
    }

    public void Dispose()
    {
        foreach (ProcessLoopbackCapture capture in _captures.Values)
        {
            capture.Dispose();
        }

        _captures.Clear();
        _output.Dispose();
        _device.Dispose();
    }

    private static int AudioProcessOf(IntPtr hwnd)
    {
        GetWindowThreadProcessId(hwnd, out int pid);
        if (pid == 0 || !string.Equals(ProcessName(pid), "ApplicationFrameHost", StringComparison.OrdinalIgnoreCase))
        {
            return pid;
        }

        int hosted = pid;
        EnumChildWindows(hwnd, (child, _) =>
        {
            GetWindowThreadProcessId(child, out int childPid);
            if (childPid != 0 && childPid != pid)
            {
                hosted = childPid;
                return false;
            }

            return true;
        }, IntPtr.Zero);
        return hosted;
    }

    private static bool IsCallApp(int pid) =>
        CallApps.Contains(ProcessName(pid), StringComparer.OrdinalIgnoreCase);

    private static string ProcessName(int pid)
    {
        try
        {
            using var process = Process.GetProcessById(pid);
            return process.ProcessName;
        }
        catch (Exception)
        {
            return string.Empty;
        }
    }

    internal static Dictionary<int, ProcessEntry> Snapshot()
    {
        var processes = new Dictionary<int, ProcessEntry>();
        IntPtr snapshot = CreateToolhelp32Snapshot(SnapProcess, 0);
        if (snapshot == InvalidHandle)
        {
            return processes;
        }

        try
        {
            var entry = new ProcessEntry32 { Size = Marshal.SizeOf<ProcessEntry32>() };
            for (bool more = Process32First(snapshot, ref entry); more; more = Process32Next(snapshot, ref entry))
            {
                processes[entry.ProcessId] = new ProcessEntry(entry.ProcessId, entry.ParentProcessId, CreatedAt(entry.ProcessId));
            }
        }
        finally
        {
            CloseHandle(snapshot);
        }

        return processes;
    }

    private static long CreatedAt(int pid)
    {
        IntPtr process = OpenProcess(ProcessQueryLimitedInformation, false, pid);
        if (process == IntPtr.Zero)
        {
            return 0;
        }

        try
        {
            return GetProcessTimes(process, out long created, out _, out _, out _) ? created : 0;
        }
        finally
        {
            CloseHandle(process);
        }
    }

    private sealed class MixProvider(AudioMix mix) : ISampleProvider
    {
        private float _peak;

        public WaveFormat WaveFormat { get; } =
            WaveFormat.CreateIeeeFloatWaveFormat(ProcessLoopbackCapture.SampleRate, ProcessLoopbackCapture.Channels);

        public int Read(float[] buffer, int offset, int count)
        {
            Span<float> dest = buffer.AsSpan(offset, count);
            mix.Read(dest);
            float peak = 0f;
            foreach (float sample in dest)
            {
                peak = Math.Max(peak, Math.Abs(sample));
            }

            if (peak > Volatile.Read(ref _peak))
            {
                Volatile.Write(ref _peak, peak);
            }

            return count;
        }

        public float TakePeak() => Interlocked.Exchange(ref _peak, 0f);
    }

    private delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lparam);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ProcessEntry32
    {
        public int Size;
        public uint Usage;
        public int ProcessId;
        public IntPtr DefaultHeapId;
        public uint ModuleId;
        public uint Threads;
        public int ParentProcessId;
        public int PriorityClassBase;
        public uint Flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)]
        public string ExeFile;
    }

    [DllImport("user32.dll")]
    private static extern int GetWindowThreadProcessId(IntPtr hwnd, out int processId);

    [DllImport("user32.dll")]
    private static extern bool EnumChildWindows(IntPtr parent, EnumWindowsProc callback, IntPtr lparam);

    [DllImport("kernel32.dll")]
    private static extern IntPtr CreateToolhelp32Snapshot(uint flags, int processId);

    [DllImport("kernel32.dll", EntryPoint = "Process32FirstW", CharSet = CharSet.Unicode)]
    private static extern bool Process32First(IntPtr snapshot, ref ProcessEntry32 entry);

    [DllImport("kernel32.dll", EntryPoint = "Process32NextW", CharSet = CharSet.Unicode)]
    private static extern bool Process32Next(IntPtr snapshot, ref ProcessEntry32 entry);

    [DllImport("kernel32.dll")]
    private static extern IntPtr OpenProcess(uint access, bool inheritHandle, int processId);

    [DllImport("kernel32.dll")]
    private static extern bool GetProcessTimes(IntPtr process, out long creation, out long exit, out long kernel, out long user);

    [DllImport("kernel32.dll")]
    private static extern bool CloseHandle(IntPtr handle);
}
