using MultiWindowShare.Core;
using Xunit;

namespace MultiWindowShare.Tests;

public class ProcessTreeTests
{
    private const int Explorer = 10;
    private const int Self = 20;
    private const int Browser = 30;
    private const int BrowserAudio = 31;
    private const int Game = 40;

    private static readonly Dictionary<int, ProcessEntry> Processes = new()
    {
        [Explorer] = new ProcessEntry(Explorer, 4, 100),
        [Self] = new ProcessEntry(Self, Explorer, 200),
        [Browser] = new ProcessEntry(Browser, Explorer, 300),
        [BrowserAudio] = new ProcessEntry(BrowserAudio, Browser, 310),
        [Game] = new ProcessEntry(Game, 999, 400),
    };

    [Fact]
    public void FindsAnAncestorUpTheChain()
    {
        Assert.True(ProcessTree.IsAncestor(Processes, Explorer, BrowserAudio));
        Assert.True(ProcessTree.IsAncestor(Processes, Browser, BrowserAudio));
        Assert.False(ProcessTree.IsAncestor(Processes, BrowserAudio, Browser));
        Assert.False(ProcessTree.IsAncestor(Processes, Browser, Self));
    }

    [Fact]
    public void StopsAtAParentWhoseIdWasReused()
    {
        var reused = new Dictionary<int, ProcessEntry>(Processes)
        {
            [Explorer] = new ProcessEntry(Explorer, 4, 250),
        };

        Assert.False(ProcessTree.IsAncestor(reused, Explorer, Self));
        Assert.True(ProcessTree.IsAncestor(reused, Explorer, BrowserAudio));
    }

    [Fact]
    public void TrustsALinkWhenACreationTimeIsUnknown()
    {
        var unknown = new Dictionary<int, ProcessEntry>(Processes)
        {
            [Self] = new ProcessEntry(Self, Explorer, 0),
        };

        Assert.True(ProcessTree.IsAncestor(unknown, Explorer, Self));
    }

    [Fact]
    public void SurvivesASelfParentedEntry()
    {
        var loop = new Dictionary<int, ProcessEntry> { [5] = new ProcessEntry(5, 5, 1) };

        Assert.False(ProcessTree.IsAncestor(loop, 7, 5));
    }

    [Fact]
    public void RefusesSourcesThatContainThisProcess()
    {
        AudioPlan plan = ProcessTree.Plan(Processes, Self, [Explorer, Self, Game]);

        Assert.Equal([Game], plan.Capture);
        Assert.Equal([Explorer, Self], plan.ContainsSelf);
    }

    [Fact]
    public void CapturesANestedSourceOnlyThroughItsAncestor()
    {
        AudioPlan plan = ProcessTree.Plan(Processes, Self, [BrowserAudio, Browser, Game, Game]);

        Assert.Equal([Browser, Game], plan.Capture);
        Assert.Empty(plan.ContainsSelf);
    }
}
