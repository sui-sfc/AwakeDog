using AwakeDog.Core.Utilities;
using Xunit;

namespace AwakeDog.Tests;

public sealed class ProcessNameMatcherTests
{
    [Theory]
    [InlineData("blender.exe", "blender")]
    [InlineData("BLENDER.EXE", "blender")]
    [InlineData("blender", "blender")]
    [InlineData("  \"C:\\Program Files\\Blender Foundation\\Blender.exe\"  ", "blender")]
    [InlineData("/usr/bin/ffmpeg", "ffmpeg")]
    [InlineData("", "")]
    [InlineData("   ", "")]
    public void NormalizeKey_HandlesExtensionsPathsAndCasing(string input, string expected)
    {
        Assert.Equal(expected, ProcessNameMatcher.NormalizeKey(input));
    }

    [Theory]
    [InlineData("obs64", "obs64.exe")]
    [InlineData("OBS64.EXE", "OBS64.exe")]
    [InlineData("C:\\Tools\\ffmpeg.exe", "ffmpeg.exe")]
    [InlineData("   ", "")]
    public void FormatDisplayName_NormalizesToExeSuffix(string input, string expected)
    {
        Assert.Equal(expected, ProcessNameMatcher.FormatDisplayName(input));
    }

    [Fact]
    public void FindMatches_MatchesCaseInsensitivelyAndDeduplicates()
    {
        var targets = new[] { "blender.exe", "BLENDER", "obs64", "notepad.exe" };
        var running = new[] { "explorer", "Blender", "OBS64.exe", "chrome" };

        var matches = ProcessNameMatcher.FindMatches(targets, running);

        Assert.Equal(new[] { "blender.exe", "obs64.exe" }, matches);
    }

    [Fact]
    public void FindMatches_ReturnsEmptyWhenNoTargetsRunning()
    {
        var targets = new[] { "blender.exe", "obs64.exe" };
        var running = new[] { "explorer", "chrome" };

        var matches = ProcessNameMatcher.FindMatches(targets, running);

        Assert.Empty(matches);
    }
}
