using MultiWindowShare.Core;
using Xunit;

namespace MultiWindowShare.Tests;

public class AudioMixTests
{
    [Fact]
    public void StaysSilentUntilASourceHasPrimed()
    {
        var mix = new AudioMix(primeSamples: 4, maxSamples: 16);
        mix.Add(1);
        mix.Write(1, [0.5f, 0.5f]);

        var dest = new float[2];
        mix.Read(dest);

        Assert.Equal([0f, 0f], dest);
    }

    [Fact]
    public void PlaysAPrimedSourceInOrder()
    {
        var mix = new AudioMix(primeSamples: 4, maxSamples: 16);
        mix.Add(1);
        mix.Write(1, [0.1f, 0.2f, 0.3f, 0.4f]);

        var dest = new float[4];
        mix.Read(dest);

        Assert.Equal([0.1f, 0.2f, 0.3f, 0.4f], dest);
    }

    [Fact]
    public void SumsSources()
    {
        var mix = new AudioMix(primeSamples: 2, maxSamples: 16);
        mix.Add(1);
        mix.Add(2);
        mix.Write(1, [0.1f, 0.2f]);
        mix.Write(2, [0.3f, -0.4f]);

        var dest = new float[2];
        mix.Read(dest);

        Assert.Equal(0.4f, dest[0], 1e-6f);
        Assert.Equal(-0.2f, dest[1], 1e-6f);
    }

    [Fact]
    public void PadsAnUnderrunWithSilenceAndPrimesAgain()
    {
        var mix = new AudioMix(primeSamples: 2, maxSamples: 16);
        mix.Add(1);
        mix.Write(1, [0.5f, 0.5f]);

        var dest = new float[4];
        mix.Read(dest);
        Assert.Equal([0.5f, 0.5f, 0f, 0f], dest);

        mix.Write(1, [0.7f]);
        var next = new float[1];
        mix.Read(next);
        Assert.Equal([0f], next);
    }

    [Fact]
    public void TrimsASourceThatRunsAheadBackToThePrimeLevel()
    {
        var mix = new AudioMix(primeSamples: 2, maxSamples: 4);
        mix.Add(1);
        mix.Write(1, [0.1f, 0.2f, 0.3f, 0.4f]);
        mix.Write(1, [0.5f]);

        var dest = new float[2];
        mix.Read(dest);
        Assert.Equal([0.4f, 0.5f], dest);

        var rest = new float[1];
        mix.Read(rest);
        Assert.Equal([0f], rest);
    }

    [Fact]
    public void IgnoresWritesForUnknownOrRemovedSources()
    {
        var mix = new AudioMix(primeSamples: 1, maxSamples: 4);
        mix.Write(9, [0.5f]);
        mix.Add(1);
        mix.Remove(1);
        mix.Write(1, [0.5f]);

        var dest = new float[1];
        mix.Read(dest);

        Assert.Equal([0f], dest);
        Assert.Equal(0, mix.Count);
    }

    [Fact]
    public void RejectsAPrimeLevelAboveTheCap()
    {
        Assert.Throws<ArgumentOutOfRangeException>(() => new AudioMix(primeSamples: 8, maxSamples: 4));
    }
}
