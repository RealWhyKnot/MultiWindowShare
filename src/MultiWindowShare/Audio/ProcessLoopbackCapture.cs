using System.Runtime.InteropServices;
using MultiWindowShare.Core;

namespace MultiWindowShare.Audio;

internal sealed class ProcessLoopbackCapture : IDisposable
{
    public const int SampleRate = 48000;
    public const int Channels = 2;

    private const string VirtualLoopbackDevice = "VAD\\Process_Loopback";
    private const int ActivationTypeProcessLoopback = 1;
    private const int LoopbackModeIncludeTree = 0;
    private const int ShareModeShared = 0;
    private const uint StreamFlagsLoopback = 0x00020000;
    private const uint StreamFlagsEventCallback = 0x00040000;
    private const uint BufferFlagsSilent = 0x2;
    private const ushort WaveFormatIeeeFloat = 3;
    private const long BufferDuration = 2_000_000;
    private const int WaitMs = 100;
    private const int StartTimeoutMs = 5000;

    private static readonly Guid IID_IAudioClient = new("1CB9AD4C-DBFA-4c32-B178-C2F568A703B2");
    private static readonly Guid IID_IAudioCaptureClient = new("C8ADBD64-E71E-48a0-A4DE-185C395CD317");

    private readonly int _pid;
    private readonly AudioMix _mix;
    private readonly AutoResetEvent _packetReady = new(false);
    private readonly ManualResetEvent _started = new(false);
    private Thread? _thread;
    private volatile bool _running;
    private volatile string? _fault;
    private Exception? _startError;

    public ProcessLoopbackCapture(int pid, AudioMix mix)
    {
        _pid = pid;
        _mix = mix;
    }

    public string? Fault => _fault;

    public void Start()
    {
        _running = true;
        _mix.Add(_pid);
        _thread = new Thread(Run) { IsBackground = true, Name = $"loopback-{_pid}" };
        _thread.SetApartmentState(ApartmentState.MTA);
        _thread.Start();
        if (!_started.WaitOne(StartTimeoutMs))
        {
            _startError = new TimeoutException("audio capture did not start");
        }

        if (_startError is not null)
        {
            Dispose();
            throw _startError;
        }
    }

    public void Dispose()
    {
        _running = false;
        _packetReady.Set();
        bool joined = _thread is null || _thread == Thread.CurrentThread || _thread.Join(1000);
        _mix.Remove(_pid);
        if (joined)
        {
            _packetReady.Dispose();
            _started.Dispose();
        }
    }

    private void Run()
    {
        IAudioClient? client = null;
        IAudioCaptureClient? capture = null;
        float[] scratch = [];
        try
        {
            try
            {
                client = Activate(_pid);
                var format = new WaveFormatEx
                {
                    wFormatTag = WaveFormatIeeeFloat,
                    nChannels = Channels,
                    nSamplesPerSec = SampleRate,
                    wBitsPerSample = 32,
                    nBlockAlign = Channels * 4,
                    nAvgBytesPerSec = SampleRate * Channels * 4,
                };
                Check(client.Initialize(ShareModeShared, StreamFlagsLoopback | StreamFlagsEventCallback, BufferDuration, 0, ref format, IntPtr.Zero), "IAudioClient.Initialize");
                Check(client.SetEventHandle(_packetReady.SafeWaitHandle.DangerousGetHandle()), "IAudioClient.SetEventHandle");
                Check(client.GetService(IID_IAudioCaptureClient, out object service), "IAudioClient.GetService");
                capture = (IAudioCaptureClient)service;
                Check(client.Start(), "IAudioClient.Start");
            }
            catch (Exception ex)
            {
                _startError = ex;
                return;
            }
            finally
            {
                _started.Set();
            }

            while (_running)
            {
                _packetReady.WaitOne(WaitMs);
                Check(capture.GetNextPacketSize(out uint packet), "GetNextPacketSize");
                while (packet > 0 && _running)
                {
                    Check(capture.GetBuffer(out IntPtr data, out uint frames, out uint flags, out _, out _), "GetBuffer");
                    int samples = (int)frames * Channels;
                    if (scratch.Length < samples)
                    {
                        scratch = new float[samples];
                    }

                    if ((flags & BufferFlagsSilent) != 0 || data == IntPtr.Zero)
                    {
                        Array.Clear(scratch, 0, samples);
                    }
                    else
                    {
                        Marshal.Copy(data, scratch, 0, samples);
                    }

                    capture.ReleaseBuffer(frames);
                    _mix.Write(_pid, scratch.AsSpan(0, samples));
                    Check(capture.GetNextPacketSize(out packet), "GetNextPacketSize");
                }
            }
        }
        catch (Exception ex)
        {
            if (_running)
            {
                _fault = AudioShare.Describe(ex);
            }
        }
        finally
        {
            if (capture is not null)
            {
                Marshal.ReleaseComObject(capture);
            }

            if (client is not null)
            {
                client.Stop();
                Marshal.ReleaseComObject(client);
            }
        }
    }

    private static IAudioClient Activate(int pid)
    {
        var activation = new AudioClientActivationParams
        {
            ActivationType = ActivationTypeProcessLoopback,
            TargetProcessId = pid,
            ProcessLoopbackMode = LoopbackModeIncludeTree,
        };

        int blobSize = Marshal.SizeOf<AudioClientActivationParams>();
        IntPtr blob = Marshal.AllocHGlobal(blobSize);
        IntPtr propvariant = Marshal.AllocHGlobal(24);
        try
        {
            Marshal.StructureToPtr(activation, blob, false);
            for (int i = 0; i < 24; i++)
            {
                Marshal.WriteByte(propvariant, i, 0);
            }

            Marshal.WriteInt16(propvariant, 0, 65);
            Marshal.WriteInt32(propvariant, 8, blobSize);
            Marshal.WriteIntPtr(propvariant, 16, blob);

            var handler = new ActivationHandler();
            ActivateAudioInterfaceAsync(VirtualLoopbackDevice, IID_IAudioClient, propvariant, handler, out _);
            if (!handler.Done.WaitOne(StartTimeoutMs))
            {
                throw new TimeoutException("process loopback activation did not complete");
            }

            Check(handler.ActivateResult, "process loopback activation");
            return handler.Interface as IAudioClient
                ?? throw new InvalidOperationException("process loopback activation returned no audio client");
        }
        finally
        {
            Marshal.FreeHGlobal(propvariant);
            Marshal.FreeHGlobal(blob);
        }
    }

    private static void Check(int hr, string what)
    {
        if (hr != 0)
        {
            throw new COMException($"{what} failed (0x{hr:X8})", hr);
        }
    }

    [DllImport("Mmdevapi.dll", ExactSpelling = true, PreserveSig = false)]
    private static extern void ActivateAudioInterfaceAsync(
        [MarshalAs(UnmanagedType.LPWStr)] string deviceInterfacePath,
        [MarshalAs(UnmanagedType.LPStruct)] Guid riid,
        IntPtr activationParams,
        IActivateAudioInterfaceCompletionHandler completionHandler,
        out IActivateAudioInterfaceAsyncOperation operation);

    private sealed class ActivationHandler : IActivateAudioInterfaceCompletionHandler
    {
        public readonly ManualResetEvent Done = new(false);
        public int ActivateResult = -1;
        public object? Interface;

        public void ActivateCompleted(IActivateAudioInterfaceAsyncOperation operation)
        {
            operation.GetActivateResult(out ActivateResult, out Interface);
            Done.Set();
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct AudioClientActivationParams
    {
        public int ActivationType;
        public int TargetProcessId;
        public int ProcessLoopbackMode;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    private struct WaveFormatEx
    {
        public ushort wFormatTag;
        public ushort nChannels;
        public uint nSamplesPerSec;
        public uint nAvgBytesPerSec;
        public ushort nBlockAlign;
        public ushort wBitsPerSample;
        public ushort cbSize;
    }

    [ComImport, Guid("41D949AB-9862-444A-80F6-C261334DA5EB"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IActivateAudioInterfaceCompletionHandler
    {
        void ActivateCompleted(IActivateAudioInterfaceAsyncOperation operation);
    }

    [ComImport, Guid("72A22D78-CDE4-431D-B8CC-843A71199B6D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IActivateAudioInterfaceAsyncOperation
    {
        [PreserveSig]
        int GetActivateResult(out int activateResult, [MarshalAs(UnmanagedType.IUnknown)] out object activateInterface);
    }

    [ComImport, Guid("1CB9AD4C-DBFA-4c32-B178-C2F568A703B2"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioClient
    {
        [PreserveSig]
        int Initialize(int shareMode, uint streamFlags, long hnsBufferDuration, long hnsPeriodicity, ref WaveFormatEx format, IntPtr sessionGuid);

        [PreserveSig]
        int GetBufferSize(out uint numBufferFrames);

        [PreserveSig]
        int GetStreamLatency(out long latency);

        [PreserveSig]
        int GetCurrentPadding(out uint numPaddingFrames);

        [PreserveSig]
        int IsFormatSupported(int shareMode, ref WaveFormatEx format, IntPtr closestMatch);

        [PreserveSig]
        int GetMixFormat(out IntPtr deviceFormat);

        [PreserveSig]
        int GetDevicePeriod(out long defaultPeriod, out long minimumPeriod);

        [PreserveSig]
        int Start();

        [PreserveSig]
        int Stop();

        [PreserveSig]
        int Reset();

        [PreserveSig]
        int SetEventHandle(IntPtr eventHandle);

        [PreserveSig]
        int GetService([MarshalAs(UnmanagedType.LPStruct)] Guid riid, [MarshalAs(UnmanagedType.IUnknown)] out object ppv);
    }

    [ComImport, Guid("C8ADBD64-E71E-48a0-A4DE-185C395CD317"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioCaptureClient
    {
        [PreserveSig]
        int GetBuffer(out IntPtr data, out uint numFramesToRead, out uint flags, out ulong devicePosition, out ulong qpcPosition);

        [PreserveSig]
        int ReleaseBuffer(uint numFramesRead);

        [PreserveSig]
        int GetNextPacketSize(out uint numFramesInNextPacket);
    }
}
