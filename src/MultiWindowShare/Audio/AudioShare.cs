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
    private const int RetryMs = 10000;
    private const int SamplesPerMs = ProcessLoopbackCapture.SampleRate / 1000 * ProcessLoopbackCapture.Channels;
    private const uint SnapProcess = 0x00000002;
    private const uint ProcessQueryLimitedInformation = 0x1000;
    private static readonly IntPtr InvalidHandle = new(-1);
    private static readonly string[] CallApps = ["Discord", "DiscordPTB", "DiscordCanary", "DiscordDevelopment"];

    private readonly AudioMix _mix = new(PrimeMs * SamplesPerMs, MaxBufferedMs * SamplesPerMs);
    private readonly Dictionary<int, ProcessLoopbackCapture> _captures = [];
    private readonly Dictionary<int, (long RetryAt, string Reason)> _failed = [];
    private readonly Dictionary<IntPtr, int> _hosted = [];
    private readonly MMDevice _device;
    private readonly WasapiOut? _output;
    private readonly MixProvider _provider;
    private HashSet<int> _plannedPids = [];
    private AudioPlan? _plan;

    public AudioShare(string deviceId)
    {
        using var enumerator = new MMDeviceEnumerator();
        _device = enumerator.GetDevice(deviceId);
        DeviceName = _device.FriendlyName;
        _provider = new MixProvider(_mix);
        try
        {
            _output = new WasapiOut(_device, AudioClientShareMode.Shared, true, OutputLatencyMs);
            _output.PlaybackStopped += (_, e) => Stopped?.Invoke(e.Exception is null ? "audio output stopped" : Describe(e.Exception));
            _output.Init(_provider);
            _output.Play();
        }
        catch
        {
            _output?.Dispose();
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
        foreach (IntPtr gone in _hosted.Keys.Except(targets.Select(t => t.Handle)).ToList())
        {
            _hosted.Remove(gone);
        }

        foreach (CaptureTarget target in targets)
        {
            int pid = AudioProcessOf(target.Handle, out bool unresolved);
            if (!unresolved)
            {
                _hosted[target.Handle] = pid;
            }
            else if (_hosted.TryGetValue(target.Handle, out int last) && ProcessName(last).Length > 0)
            {
                pid = last;
            }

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

        if (_plan is null || !_plannedPids.SetEquals(owners.Keys))
        {
            _plan = ProcessTree.Plan(Snapshot(), Environment.ProcessId, owners.Keys);
            _plannedPids = [.. owners.Keys];
        }

        foreach (int pid in _plan.ContainsSelf)
        {
            foreach (CaptureTarget target in owners[pid])
            {
                problems[target.Handle] = $"{target.Title}: MultiWindowShare was started from this app, and its sound would loop back into the mix";
            }
        }

        foreach (KeyValuePair<int, string> failure in Capture(_plan.Capture))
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
        var failures = new Dictionary<int, string>();
        foreach ((int pid, ProcessLoopbackCapture capture) in _captures.ToList())
        {
            string? fault = capture.Fault;
            if (pids.Contains(pid) && fault is null)
            {
                continue;
            }

            capture.Dispose();
            _captures.Remove(pid);
            if (fault is not null && pids.Contains(pid))
            {
                _failed[pid] = (Environment.TickCount64 + RetryMs, $"sound capture stopped: {fault}");
            }
        }

        foreach (int pid in _failed.Keys.Except(pids).ToList())
        {
            _failed.Remove(pid);
        }

        foreach (int pid in pids.Except(_captures.Keys).ToList())
        {
            if (_failed.TryGetValue(pid, out (long RetryAt, string Reason) failed) && Environment.TickCount64 < failed.RetryAt)
            {
                failures[pid] = failed.Reason;
                continue;
            }

            var capture = new ProcessLoopbackCapture(pid, _mix);
            try
            {
                capture.Start();
                _captures[pid] = capture;
                _failed.Remove(pid);
            }
            catch (Exception ex)
            {
                failures[pid] = $"sound capture failed: {Describe(ex)}";
                _failed[pid] = (Environment.TickCount64 + RetryMs, failures[pid]);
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
        _output?.Dispose();
        _device.Dispose();
    }

    public static string Describe(Exception ex) => unchecked((uint)ex.HResult) switch
    {
        0x88890004 => "the device was removed, disabled or reconfigured",
        0x8889000A => "another app is using the device in exclusive mode",
        0x8889000E => "exclusive mode is not allowed on the device",
        0x8889000F => "the device could not be opened",
        0x88890010 => "the Windows Audio service is not running",
        0x80070490 => "the device is not connected",
        _ => ex.Message,
    };

    internal static int AudioProcessOf(IntPtr hwnd, out bool unresolved)
    {
        unresolved = false;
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
        unresolved = hosted == pid;
        return hosted;
    }

    private static bool IsCallApp(int pid) =>
        CallApps.Contains(ProcessName(pid), StringComparer.OrdinalIgnoreCase);

    internal static string ProcessName(int pid)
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
