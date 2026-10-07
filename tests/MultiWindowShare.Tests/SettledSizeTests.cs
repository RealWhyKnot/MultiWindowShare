using MultiWindowShare.Core;
using Xunit;

namespace MultiWindowShare.Tests;

public class SettledSizeTests
{
    [Fact]
    public void TheFirstSizeAppliesAtOnce()
    {
        var size = new SettledSize(300);

        Assert.True(size.Offer(1920, 540, 0));
        Assert.Equal((1920, 540), (size.Width, size.Height));
    }

    [Fact]
    public void ANewSizeWaitsUntilItHasHeldForTheSettlePeriod()
    {
        var size = new SettledSize(300);
        size.Offer(1920, 540, 0);

        Assert.False(size.Offer(1920, 1080, 1000));
        Assert.False(size.Offer(1920, 1080, 1299));
        Assert.True(size.Offer(1920, 1080, 1300));
        Assert.Equal((1920, 1080), (size.Width, size.Height));
    }

    [Fact]
    public void ASizeThatKeepsMovingNeverApplies()
    {
        var size = new SettledSize(300);
        size.Offer(1920, 540, 0);

        for (int t = 0; t < 2000; t += 16)
        {
            Assert.False(size.Offer(1000 + t, 540, t));
        }

        Assert.Equal((1920, 540), (size.Width, size.Height));
    }

    [Fact]
    public void ReturningToTheCurrentSizeCancelsThePendingOne()
    {
        var size = new SettledSize(300);
        size.Offer(1920, 540, 0);
        size.Offer(1920, 1080, 100);
        size.Offer(1920, 540, 200);

        Assert.False(size.Offer(1920, 1080, 450));
        Assert.Equal((1920, 540), (size.Width, size.Height));
    }
}
