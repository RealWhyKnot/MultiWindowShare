using MultiWindowShare.Core;
using Xunit;

namespace MultiWindowShare.Tests;

public class FittedLayoutTests
{
    [Fact]
    public void TwoWidescreenSourcesCropToOneStrip()
    {
        FittedLayout fit = GridLayout.Fit([new(1920, 1080), new(1920, 1080)], 1920, 1080);

        Assert.Equal((1920, 540), (fit.Width, fit.Height));
        Assert.Equal(new Tile(0, 0, 960, 540), fit.Tiles[0]);
        Assert.Equal(new Tile(960, 0, 960, 540), fit.Tiles[1]);
    }

    [Fact]
    public void AFourByThreeSourceLosesItsPillarbox()
    {
        FittedLayout fit = GridLayout.Fit([new(1600, 1200)], 1920, 1080);

        Assert.Equal((1440, 1080), (fit.Width, fit.Height));
        Assert.Equal(new Tile(0, 0, 1440, 1080), fit.Tiles[0]);
    }

    [Fact]
    public void ASmallSourceKeepsItsOwnResolution()
    {
        FittedLayout fit = GridLayout.Fit([new(800, 600)], 1920, 1080);

        Assert.Equal((800, 600), (fit.Width, fit.Height));
        Assert.Equal(new Tile(0, 0, 800, 600), fit.Tiles[0]);
    }

    [Fact]
    public void OneLargeSourceKeepsTheCanvasAtTheBox()
    {
        FittedLayout fit = GridLayout.Fit([new(800, 600), new(2560, 1440)], 1920, 1080);

        Assert.True(fit.Width == 1920 || fit.Height == 1080, $"canvas {fit.Width}x{fit.Height} does not touch the box");
    }

    [Fact]
    public void ASourceWithNoFrameYetFillsTheBoxAtSixteenByNine()
    {
        FittedLayout fit = GridLayout.Fit([new(0, 0)], 1920, 1080);

        Assert.Equal((1920, 1080), (fit.Width, fit.Height));
        Assert.Single(fit.Tiles);
    }

    [Fact]
    public void NoSourcesGiveTheBoxAndNoTiles()
    {
        FittedLayout fit = GridLayout.Fit([], 1280, 720);

        Assert.Equal((1280, 720), (fit.Width, fit.Height));
        Assert.Empty(fit.Tiles);
    }

    public static TheoryData<int[]> Mixes => new()
    {
        new[] { 1920, 1080 },
        new[] { 1920, 1080, 1920, 1080, 1920, 1080 },
        new[] { 1080, 1920, 1920, 1080 },
        new[] { 1080, 1920, 1080, 1920, 1080, 1920 },
        new[] { 2560, 1080, 1920, 1080, 1440, 1080 },
        new[] { 1920, 1080, 1801, 1013, 1080, 1920, 2560, 1080, 1024, 768, 1920, 1080, 1279, 719 },
    };

    [Theory]
    [MemberData(nameof(Mixes))]
    public void TilesKeepAspectStayInsideAndNeverOverlap(int[] dims)
    {
        IReadOnlyList<SourceSize> sources = Sources(dims);

        FittedLayout fit = GridLayout.Fit(sources, 1920, 1080);

        Assert.InRange(fit.Width, 2, 1920);
        Assert.InRange(fit.Height, 2, 1080);
        Assert.Equal(0, fit.Width % 2);
        Assert.Equal(0, fit.Height % 2);
        for (int i = 0; i < sources.Count; i++)
        {
            Tile t = fit.Tiles[i];
            Assert.InRange(t.X, 0, fit.Width - t.Width);
            Assert.InRange(t.Y, 0, fit.Height - t.Height);
            double widthAtAspect = t.Height * sources[i].Width / (double)sources[i].Height;
            Assert.True(Math.Abs(t.Width - widthAtAspect) <= 2, $"tile {i} is {t.Width}x{t.Height}, expected width near {widthAtAspect:0.#}");
            for (int j = i + 1; j < sources.Count; j++)
            {
                Tile u = fit.Tiles[j];
                bool overlap = t.X < u.X + u.Width && u.X < t.X + t.Width && t.Y < u.Y + u.Height && u.Y < t.Y + t.Height;
                Assert.False(overlap, $"tiles {i} and {j} overlap");
            }
        }
    }

    [Theory]
    [MemberData(nameof(Mixes))]
    public void ShownInTheBoxTheTilesAreNeverSmallerThanTheLetterboxedLayout(int[] dims)
    {
        IReadOnlyList<SourceSize> sources = Sources(dims);

        FittedLayout fit = GridLayout.Fit(sources, 1920, 1080);
        double shown = Math.Min(1920.0 / fit.Width, 1080.0 / fit.Height);
        double fittedArea = fit.Tiles.Sum(t => (double)t.Width * t.Height) * shown * shown;
        double letterboxedArea = GridLayout.Compute(sources, 1920, 1080).Sum(t => (double)t.Width * t.Height);

        Assert.True(fittedArea >= letterboxedArea * 0.99, $"fitted {fittedArea:0} px² against letterboxed {letterboxedArea:0}");
    }

    [Fact]
    public void AOnePixelSourceResizeKeepsTheCanvas()
    {
        FittedLayout before = GridLayout.Fit([new(1600, 900), new(1600, 900)], 1920, 1080);
        FittedLayout after = GridLayout.Fit([new(1600, 900), new(1601, 900)], 1920, 1080);

        Assert.True(Math.Abs(before.Width - after.Width) <= 2 && Math.Abs(before.Height - after.Height) <= 2,
            $"canvas jumped from {before.Width}x{before.Height} to {after.Width}x{after.Height}");
    }

    private static IReadOnlyList<SourceSize> Sources(int[] dims) =>
        [.. Enumerable.Range(0, dims.Length / 2).Select(i => new SourceSize(dims[i * 2], dims[(i * 2) + 1]))];
}
