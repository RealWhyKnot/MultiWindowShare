using MultiWindowShare.Core;
using Xunit;

namespace MultiWindowShare.Tests;

public class UpdateTests
{
    [Theory]
    [InlineData("v2026.10.8.0", ReleaseChannel.Stable)]
    [InlineData("2026.10.8.0", ReleaseChannel.Stable)]
    [InlineData("2026.10.8.0+5b7e9d9", ReleaseChannel.Stable)]
    [InlineData("v2026.10.8.1-beta", ReleaseChannel.Beta)]
    [InlineData("2026.10.8.3-AB12", ReleaseChannel.Dev)]
    public void ParsesTheChannelFromTheSuffix(string text, ReleaseChannel channel)
    {
        Assert.True(ReleaseVersion.TryParse(text, out ReleaseVersion version));
        Assert.Equal(channel, version.Channel);
        Assert.Equal((2026, 10, 8), (version.Year, version.Month, version.Day));
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("0.0.0")]
    [InlineData("v2026.10.8")]
    [InlineData("2026.10.8.x")]
    [InlineData("2026.10.-8.0")]
    public void RejectsVersionsWithoutFourNumbers(string? text)
    {
        Assert.False(ReleaseVersion.TryParse(text, out _));
    }

    [Fact]
    public void ComparesNumbersFirstAndRanksStableAboveBetaOfTheSameNumbers()
    {
        Assert.True(Parse("2026.10.9.0").CompareTo(Parse("2026.10.8.5")) > 0);
        Assert.True(Parse("2026.11.1.0").CompareTo(Parse("2026.10.31.9")) > 0);
        Assert.True(Parse("2026.10.8.0").CompareTo(Parse("2026.10.8.0-beta")) > 0);
        Assert.Equal(0, Parse("v2026.10.8.0").CompareTo(Parse("2026.10.8.0")));
    }

    [Fact]
    public void StableBuildsSkipPrereleasesAndDrafts()
    {
        GithubRelease[] releases =
        [
            Release("v2026.10.9.0-beta", prerelease: true),
            Release("v2026.10.10.0", draft: true),
            Release("v2026.10.8.1"),
            Release("v2026.10.8.0"),
        ];

        Assert.Equal("v2026.10.8.1", ReleaseSelector.Select(releases, Parse("2026.10.8.0"))?.TagName);
    }

    [Fact]
    public void BetaBuildsTakeTheNewestReleaseOfEitherKind()
    {
        GithubRelease[] releases =
        [
            Release("v2026.10.8.1"),
            Release("v2026.10.9.0-beta", prerelease: true),
        ];

        Assert.Equal("v2026.10.9.0-beta", ReleaseSelector.Select(releases, Parse("2026.10.8.0-beta"))?.TagName);
        Assert.Equal("v2026.10.9.0", ReleaseSelector.Select([.. releases, Release("v2026.10.9.0")], Parse("2026.10.9.0-beta"))?.TagName);
    }

    [Fact]
    public void NothingIsOfferedWhenNoReleaseIsNewer()
    {
        GithubRelease[] releases = [Release("v2026.10.8.0"), Release("v2026.8.19.0"), Release("not-a-version")];

        Assert.Null(ReleaseSelector.Select(releases, Parse("2026.10.8.0")));
    }

    [Fact]
    public void DevBuildsNeverUpdate()
    {
        Assert.Null(ReleaseSelector.Select([Release("v2099.1.1.0")], Parse("2026.10.8.3-AB12")));
    }

    [Fact]
    public void AssetNamesMatchWhatTheReleaseScriptUploads()
    {
        Assert.Equal("MultiWindowShare-Setup-2026.10.8.0.exe", UpdateAssets.SetupName("v2026.10.8.0"));
        Assert.Equal("MultiWindowShare-v2026.10.8.0-win-x64.zip", UpdateAssets.ZipName("v2026.10.8.0"));
        Assert.Equal("MultiWindowShare-v2026.10.8.0.integrity.tsv", UpdateAssets.IntegrityName("v2026.10.8.0"));
        Assert.Equal("MultiWindowShare-Setup-2026.10.9.0-beta.exe", UpdateAssets.SetupName("v2026.10.9.0-beta"));
    }

    [Fact]
    public void ReadsTheRowForTheAssetFromTheChecksumFile()
    {
        string tsv = "name\tsha256\tbytes\r\n"
            + "MultiWindowShare-Setup-2026.10.8.0.exe\tEF565542E12460EBCA9D11294688EFCA4D091E007640CBBA61128AD41CAE17C5\t52480148\r\n"
            + "MultiWindowShare-v2026.10.8.0-win-x64.zip\tfddbb4de15dd180e37c2c8c36880d9f6a666f5744195bd612937fb1af0107052\t53877591\r\n";

        (string sha256, long bytes) = UpdateAssets.ParseIntegrity(tsv, "MultiWindowShare-Setup-2026.10.8.0.exe");

        Assert.Equal("ef565542e12460ebca9d11294688efca4d091e007640cbba61128ad41cae17c5", sha256);
        Assert.Equal(52480148, bytes);
        Assert.Equal(53877591, UpdateAssets.ParseIntegrity(tsv, "MultiWindowShare-v2026.10.8.0-win-x64.zip").Bytes);
    }

    [Theory]
    [InlineData("name\tsha256\tbytes\nother.exe\t" + Hash + "\t10\n")]
    [InlineData("a.exe\tabc\t10\n")]
    [InlineData("a.exe\t" + Hash + "\t0\n")]
    [InlineData("a.exe\t" + Hash + "\tlots\n")]
    public void RejectsAMissingOrMalformedRow(string tsv)
    {
        Assert.Throws<InvalidDataException>(() => UpdateAssets.ParseIntegrity(tsv, "a.exe"));
    }

    [Fact]
    public void TheSetupScriptQuotesPathsAndPassesTheInstallFolderLast()
    {
        string script = UpdateScript.RunSetup(4242, @"C:\Users\O'Neil\update\Setup.exe", @"C:\Users\O'Neil\update",
            @"C:\Users\O'Neil\AppData\Local\Programs\MultiWindowShare", @"C:\Users\O'Neil\AppData\Local\Programs\MultiWindowShare\MultiWindowShare.exe",
            @"C:\Users\O'Neil\update.log");

        Assert.Contains("Wait-Process -Id 4242 ", script);
        Assert.Contains(@"-FilePath 'C:\Users\O''Neil\update\Setup.exe' -ArgumentList '/S /D=C:\Users\O''Neil\AppData\Local\Programs\MultiWindowShare' -Wait", script);
        Assert.Contains(@"Start-Process -FilePath 'C:\Users\O''Neil\AppData\Local\Programs\MultiWindowShare\MultiWindowShare.exe'", script);
        Assert.Contains(@"Remove-Item -LiteralPath 'C:\Users\O''Neil\update' -Recurse", script);
        Assert.DoesNotContain("O'N", script);
    }

    private const string Hash = "fddbb4de15dd180e37c2c8c36880d9f6a666f5744195bd612937fb1af0107052";

    private static ReleaseVersion Parse(string text)
    {
        Assert.True(ReleaseVersion.TryParse(text, out ReleaseVersion version));
        return version;
    }

    private static GithubRelease Release(string tag, bool prerelease = false, bool draft = false) =>
        new() { TagName = tag, Prerelease = prerelease, Draft = draft };
}
