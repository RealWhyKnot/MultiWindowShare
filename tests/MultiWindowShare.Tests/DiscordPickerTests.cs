using MultiWindowShare.Core;
using Xunit;

namespace MultiWindowShare.Tests;

public class DiscordPickerTests
{
    [Theory]
    [InlineData(0x00000000)]
    [InlineData(0x00040000)]
    [InlineData(0x00050100)]
    public void ListsPlainAndAppWindows(int exStyle)
    {
        Assert.True(DiscordPicker.Lists(exStyle));
    }

    [Theory]
    [InlineData(0x08000000)]
    [InlineData(0x08040000)]
    [InlineData(0x00000080)]
    [InlineData(0x00000020)]
    public void SkipsNoActivateToolAndTransparentWindows(int exStyle)
    {
        Assert.False(DiscordPicker.Lists(exStyle));
    }
}
