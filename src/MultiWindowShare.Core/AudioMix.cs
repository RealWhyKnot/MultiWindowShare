namespace MultiWindowShare.Core;

public sealed class AudioMix
{
    private readonly object _lock = new();
    private readonly Dictionary<int, Source> _sources = [];
    private readonly List<float[]> _buffers = [];
    private readonly List<float> _gains = [];
    private readonly int _primeSamples;
    private readonly int _maxSamples;

    public AudioMix(int primeSamples, int maxSamples)
    {
        if (primeSamples <= 0 || maxSamples < primeSamples)
        {
            throw new ArgumentOutOfRangeException(nameof(primeSamples));
        }

        _primeSamples = primeSamples;
        _maxSamples = maxSamples;
    }

    public int Count
    {
        get
        {
            lock (_lock)
            {
                return _sources.Count;
            }
        }
    }

    public void Add(int id)
    {
        lock (_lock)
        {
            _sources.TryAdd(id, new Source(new RingBuffer(_maxSamples * 2)));
        }
    }

    public void Remove(int id)
    {
        lock (_lock)
        {
            _sources.Remove(id);
        }
    }

    public void Write(int id, ReadOnlySpan<float> samples)
    {
        lock (_lock)
        {
            if (!_sources.TryGetValue(id, out Source? source))
            {
                return;
            }

            source.Ring.Write(samples);
            if (source.Ring.Count > _maxSamples)
            {
                source.Ring.Discard(source.Ring.Count - _primeSamples);
            }
        }
    }

    public void Read(Span<float> dest)
    {
        lock (_lock)
        {
            _buffers.Clear();
            _gains.Clear();
            foreach (Source source in _sources.Values)
            {
                if (source.Buffer.Length < dest.Length)
                {
                    source.Buffer = new float[dest.Length];
                }

                Span<float> buffer = source.Buffer.AsSpan(0, dest.Length);
                buffer.Clear();
                if (!source.Primed && source.Ring.Count >= _primeSamples)
                {
                    source.Primed = true;
                }

                if (source.Primed && source.Ring.Read(buffer) < dest.Length)
                {
                    source.Primed = false;
                }

                _buffers.Add(source.Buffer);
                _gains.Add(1f);
            }

            Mixer.MixInto(dest, _buffers, _gains);
        }
    }

    private sealed class Source(RingBuffer ring)
    {
        public RingBuffer Ring { get; } = ring;

        public float[] Buffer { get; set; } = [];

        public bool Primed { get; set; }
    }
}
