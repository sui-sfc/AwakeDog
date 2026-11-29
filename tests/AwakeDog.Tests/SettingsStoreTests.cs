using AwakeDog.Core.Models;
using AwakeDog.Core.Services;
using Xunit;

namespace AwakeDog.Tests;

public sealed class SettingsStoreTests : IDisposable
{
    private readonly string _tempDir;
    private readonly string _settingsPath;

    public SettingsStoreTests()
    {
        _tempDir = Path.Combine(Path.GetTempPath(), $"AwakeDogTests_{Guid.NewGuid():N}");
        _settingsPath = Path.Combine(_tempDir, "settings.json");
    }

    [Fact]
    public void Load_ReturnsDefaultsWhenFileMissing()
    {
        var store = new SettingsStore(_settingsPath);

        Assert.False(store.Exists);

        var settings = store.Load();
        Assert.True(settings.SleepPreventionEnabled);
        Assert.True(settings.DiscordWebhookEnabled);
        Assert.Equal(AppSettings.DefaultPollIntervalSeconds, settings.PollIntervalSeconds);
        Assert.Equal(AppSettings.DefaultDiscordIntervalMinutes, settings.DiscordIntervalMinutes);
        Assert.Empty(settings.TargetProcesses);
    }

    [Fact]
    public void SaveAndLoad_RoundTripsNormalizedSettings()
    {
        var store = new SettingsStore(_settingsPath);
        var input = new AppSettings
        {
            TargetProcesses = ["blender", "BLENDER.EXE", "  obs64.exe  "],
            SleepPreventionEnabled = false,
            PreventDisplaySleep = true,
            PollIntervalSeconds = 9999,
            DiscordWebhookEnabled = false,
            DiscordWebhookUrl = "  https://discord.com/api/webhooks/123/abc  ",
            DiscordIntervalMinutes = 0,
            NotifyOnStateChange = false,
            DeviceName = "  Workstation-01  ",
            StartWithWindows = true,
            StartMinimized = true,
        };

        store.Save(input);

        Assert.True(store.Exists);
        var loaded = store.Load();

        Assert.Equal(new[] { "blender.exe", "obs64.exe" }, loaded.TargetProcesses);
        Assert.False(loaded.SleepPreventionEnabled);
        Assert.True(loaded.PreventDisplaySleep);
        Assert.Equal(AppSettings.MaxPollIntervalSeconds, loaded.PollIntervalSeconds);
        Assert.False(loaded.DiscordWebhookEnabled);
        Assert.Equal("https://discord.com/api/webhooks/123/abc", loaded.DiscordWebhookUrl);
        Assert.Equal(AppSettings.MinDiscordIntervalMinutes, loaded.DiscordIntervalMinutes);
        Assert.False(loaded.NotifyOnStateChange);
        Assert.Equal("Workstation-01", loaded.DeviceName);
        Assert.True(loaded.StartWithWindows);
        Assert.True(loaded.StartMinimized);
    }

    [Fact]
    public void Load_FallsBackToDefaultsWhenJsonCorrupt()
    {
        Directory.CreateDirectory(_tempDir);
        File.WriteAllText(_settingsPath, "{ not valid json !!!");

        var store = new SettingsStore(_settingsPath);
        var loaded = store.Load();

        Assert.True(loaded.SleepPreventionEnabled);
        Assert.Equal(AppSettings.DefaultDiscordIntervalMinutes, loaded.DiscordIntervalMinutes);
    }

    public void Dispose()
    {
        if (Directory.Exists(_tempDir))
        {
            Directory.Delete(_tempDir, recursive: true);
        }
    }
}
