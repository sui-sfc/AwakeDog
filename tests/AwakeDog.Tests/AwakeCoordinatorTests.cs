using AwakeDog.Core.Models;
using AwakeDog.Core.Services;
using Xunit;

namespace AwakeDog.Tests;

public sealed class AwakeCoordinatorTests
{
    private const string WebhookUrl = "https://discord.com/api/webhooks/111111/token";

    [Fact]
    public async Task PollAsync_DoesNothingWhenNoTargetAppsAreRunning()
    {
        var clock = new FakeClock(new DateTimeOffset(2026, 11, 29, 0, 0, 0, TimeSpan.Zero));
        var scanner = new FakeProcessScanner(["explorer", "chrome"]);
        var sleep = new FakeSleepPreventer();
        var webhook = new FakeWebhookNotifier();

        var settings = CreateDefaultSettings(["blender.exe"]);
        using var coordinator = new AwakeCoordinator(settings, scanner, sleep, webhook, clock);

        var snapshot = await coordinator.PollAsync();

        Assert.Equal(AwakeState.Idle, snapshot.State);
        Assert.False(sleep.IsPreventingSleep);
        Assert.Empty(webhook.SentPayloads);
        Assert.Null(snapshot.NextNotificationAtUtc);

        // Even after a long time while idle, no periodic webhook should be sent.
        clock.Advance(TimeSpan.FromHours(2));
        snapshot = await coordinator.PollAsync();

        Assert.Equal(AwakeState.Idle, snapshot.State);
        Assert.Empty(webhook.SentPayloads);
    }

    [Fact]
    public async Task PollAsync_PreventsSleepAndSendsPeriodicHeartbeatsOnlyWhileTargetIsRunning()
    {
        var clock = new FakeClock(new DateTimeOffset(2026, 11, 29, 1, 0, 0, TimeSpan.Zero));
        var scanner = new FakeProcessScanner(["explorer"]);
        var sleep = new FakeSleepPreventer();
        var webhook = new FakeWebhookNotifier();

        var settings = CreateDefaultSettings(["blender.exe"], discordIntervalMinutes: 30);
        using var coordinator = new AwakeCoordinator(settings, scanner, sleep, webhook, clock);

        // 1. Target starts
        scanner.SetRunning(["explorer", "Blender"]);
        var s1 = await coordinator.PollAsync();

        Assert.Equal(AwakeState.PreventingSleep, s1.State);
        Assert.True(sleep.IsPreventingSleep);
        Assert.False(sleep.IsPreventingDisplaySleep);
        Assert.Equal(new[] { "blender.exe" }, s1.MatchedProcesses);
        Assert.Single(webhook.SentPayloads);
        Assert.Equal(NotificationKind.PreventionStarted, webhook.SentPayloads[0].Kind);
        Assert.Equal(clock.UtcNow + TimeSpan.FromMinutes(30), s1.NextNotificationAtUtc);

        // 2. 15 minutes later -> no heartbeat yet
        clock.Advance(TimeSpan.FromMinutes(15));
        await coordinator.PollAsync();
        Assert.Single(webhook.SentPayloads);

        // 3. 30 minutes elapsed -> periodic heartbeat sent
        clock.Advance(TimeSpan.FromMinutes(15));
        var s2 = await coordinator.PollAsync();
        Assert.Equal(2, webhook.SentPayloads.Count);
        Assert.Equal(NotificationKind.Heartbeat, webhook.SentPayloads[1].Kind);
        Assert.Equal(TimeSpan.FromMinutes(30), webhook.SentPayloads[1].ActiveDuration);
        Assert.Equal(clock.UtcNow + TimeSpan.FromMinutes(30), s2.NextNotificationAtUtc);

        // 4. Target closes -> sleep prevention released & stop notice sent
        clock.Advance(TimeSpan.FromMinutes(10));
        scanner.SetRunning(["explorer"]);
        var s3 = await coordinator.PollAsync();

        Assert.Equal(AwakeState.Idle, s3.State);
        Assert.False(sleep.IsPreventingSleep);
        Assert.Null(s3.NextNotificationAtUtc);
        Assert.Equal(3, webhook.SentPayloads.Count);
        Assert.Equal(NotificationKind.PreventionStopped, webhook.SentPayloads[2].Kind);
        Assert.Equal(TimeSpan.FromMinutes(40), webhook.SentPayloads[2].ActiveDuration);
    }

    [Fact]
    public async Task MidRunToggle_DisablingDiscordStopsWebhooksWhileKeepingSleepPreventionActive()
    {
        var clock = new FakeClock(new DateTimeOffset(2026, 11, 29, 2, 0, 0, TimeSpan.Zero));
        var scanner = new FakeProcessScanner(["obs64"]);
        var sleep = new FakeSleepPreventer();
        var webhook = new FakeWebhookNotifier();

        var settings = CreateDefaultSettings(["obs64.exe"], discordIntervalMinutes: 10);
        using var coordinator = new AwakeCoordinator(settings, scanner, sleep, webhook, clock);

        await coordinator.PollAsync();
        Assert.True(sleep.IsPreventingSleep);
        Assert.Single(webhook.SentPayloads);

        // Turn OFF Discord notifications mid-run
        settings.DiscordWebhookEnabled = false;
        var pausedWebhookSnapshot = await coordinator.UpdateSettingsAsync(settings);

        Assert.Equal(AwakeState.PreventingSleep, pausedWebhookSnapshot.State);
        Assert.True(sleep.IsPreventingSleep);
        Assert.False(pausedWebhookSnapshot.DiscordWebhookEnabled);
        Assert.Null(pausedWebhookSnapshot.NextNotificationAtUtc);

        // Advance well past interval -> still NO webhook sent
        clock.Advance(TimeSpan.FromMinutes(45));
        await coordinator.PollAsync();
        Assert.True(sleep.IsPreventingSleep);
        Assert.Single(webhook.SentPayloads);

        // Turn Discord notifications back ON -> schedules next heartbeat cleanly
        settings.DiscordWebhookEnabled = true;
        var resumedSnapshot = await coordinator.UpdateSettingsAsync(settings);
        Assert.Equal(clock.UtcNow + TimeSpan.FromMinutes(10), resumedSnapshot.NextNotificationAtUtc);

        clock.Advance(TimeSpan.FromMinutes(10));
        await coordinator.PollAsync();
        Assert.Equal(2, webhook.SentPayloads.Count);
        Assert.Equal(NotificationKind.Heartbeat, webhook.SentPayloads[1].Kind);
    }

    [Fact]
    public async Task MidRunToggle_DisablingSleepPreventionImmediatelyReleasesSleepStateAndStopsHeartbeats()
    {
        var clock = new FakeClock(new DateTimeOffset(2026, 11, 29, 3, 0, 0, TimeSpan.Zero));
        var scanner = new FakeProcessScanner(["blender"]);
        var sleep = new FakeSleepPreventer();
        var webhook = new FakeWebhookNotifier();

        var settings = CreateDefaultSettings(["blender.exe"], discordIntervalMinutes: 15);
        using var coordinator = new AwakeCoordinator(settings, scanner, sleep, webhook, clock);

        await coordinator.PollAsync();
        Assert.True(sleep.IsPreventingSleep);
        Assert.Single(webhook.SentPayloads);

        // Disable sleep prevention while Blender is still running
        clock.Advance(TimeSpan.FromMinutes(5));
        settings.SleepPreventionEnabled = false;
        var disabledSnapshot = await coordinator.UpdateSettingsAsync(settings);

        Assert.Equal(AwakeState.Disabled, disabledSnapshot.State);
        Assert.False(sleep.IsPreventingSleep);
        Assert.Null(disabledSnapshot.NextNotificationAtUtc);
        Assert.Equal(2, webhook.SentPayloads.Count);
        Assert.Equal(NotificationKind.PreventionStopped, webhook.SentPayloads[1].Kind);
        Assert.Contains("手動", webhook.SentPayloads[1].Reason);

        // Advance time while disabled -> stays disabled, no heartbeats
        clock.Advance(TimeSpan.FromMinutes(30));
        await coordinator.PollAsync();
        Assert.False(sleep.IsPreventingSleep);
        Assert.Equal(2, webhook.SentPayloads.Count);

        // Re-enable sleep prevention while Blender is still running -> immediately activates
        settings.SleepPreventionEnabled = true;
        var reenabledSnapshot = await coordinator.UpdateSettingsAsync(settings);

        Assert.Equal(AwakeState.PreventingSleep, reenabledSnapshot.State);
        Assert.True(sleep.IsPreventingSleep);
        Assert.Equal(3, webhook.SentPayloads.Count);
        Assert.Equal(NotificationKind.PreventionStarted, webhook.SentPayloads[2].Kind);
    }

    [Fact]
    public async Task NotifyOnStateChangeFalse_SendsOnlyPeriodicHeartbeats()
    {
        var clock = new FakeClock(new DateTimeOffset(2026, 11, 29, 4, 0, 0, TimeSpan.Zero));
        var scanner = new FakeProcessScanner(["ffmpeg"]);
        var sleep = new FakeSleepPreventer();
        var webhook = new FakeWebhookNotifier();

        var settings = CreateDefaultSettings(["ffmpeg.exe"], discordIntervalMinutes: 20);
        settings.NotifyOnStateChange = false;
        using var coordinator = new AwakeCoordinator(settings, scanner, sleep, webhook, clock);

        await coordinator.PollAsync();
        Assert.True(sleep.IsPreventingSleep);
        Assert.Empty(webhook.SentPayloads);

        clock.Advance(TimeSpan.FromMinutes(20));
        await coordinator.PollAsync();
        Assert.Single(webhook.SentPayloads);
        Assert.Equal(NotificationKind.Heartbeat, webhook.SentPayloads[0].Kind);

        scanner.SetRunning([]);
        await coordinator.PollAsync();
        Assert.False(sleep.IsPreventingSleep);
        Assert.Single(webhook.SentPayloads);
    }

    [Fact]
    public async Task UpdatingDisplaySleepOption_AppliesImmediatelyDuringActivePrevention()
    {
        var clock = new FakeClock(new DateTimeOffset(2026, 11, 29, 5, 0, 0, TimeSpan.Zero));
        var scanner = new FakeProcessScanner(["blender"]);
        var sleep = new FakeSleepPreventer();
        var webhook = new FakeWebhookNotifier();

        var settings = CreateDefaultSettings(["blender.exe"]);
        settings.PreventDisplaySleep = false;
        using var coordinator = new AwakeCoordinator(settings, scanner, sleep, webhook, clock);

        await coordinator.PollAsync();
        Assert.True(sleep.IsPreventingSleep);
        Assert.False(sleep.IsPreventingDisplaySleep);

        settings.PreventDisplaySleep = true;
        await coordinator.UpdateSettingsAsync(settings);
        Assert.True(sleep.IsPreventingSleep);
        Assert.True(sleep.IsPreventingDisplaySleep);
    }

    [Fact]
    public async Task SendTestNotificationAsync_RecordsLastSentTimestampAndClearsError()
    {
        var clock = new FakeClock(new DateTimeOffset(2026, 11, 29, 7, 0, 0, TimeSpan.Zero));
        var scanner = new FakeProcessScanner([]);
        var sleep = new FakeSleepPreventer();
        var webhook = new FakeWebhookNotifier();

        using var coordinator = new AwakeCoordinator(
            CreateDefaultSettings(["blender.exe"]),
            scanner,
            sleep,
            webhook,
            clock);

        var failed = await coordinator.SendTestNotificationAsync("https://invalid.example/hook", "CustomPC");
        Assert.False(failed.Success);
        Assert.NotNull(coordinator.CurrentSnapshot.LastNotificationError);
        Assert.Null(coordinator.CurrentSnapshot.LastNotificationSentAtUtc);

        clock.Advance(TimeSpan.FromSeconds(10));
        var succeeded = await coordinator.SendTestNotificationAsync(WebhookUrl, "CustomPC");
        Assert.True(succeeded.Success);
        Assert.Null(coordinator.CurrentSnapshot.LastNotificationError);
        Assert.Equal(clock.UtcNow, coordinator.CurrentSnapshot.LastNotificationSentAtUtc);
        Assert.Single(webhook.SentPayloads);
        Assert.Equal(NotificationKind.Test, webhook.SentPayloads[0].Kind);
        Assert.Equal("CustomPC", webhook.SentPayloads[0].DeviceName);
    }

    [Fact]
    public async Task Dispose_AlwaysReleasesSleepPrevention()
    {
        var clock = new FakeClock(new DateTimeOffset(2026, 11, 29, 6, 0, 0, TimeSpan.Zero));
        var scanner = new FakeProcessScanner(["blender"]);
        var sleep = new FakeSleepPreventer();
        var webhook = new FakeWebhookNotifier();

        var coordinator = new AwakeCoordinator(
            CreateDefaultSettings(["blender.exe"]),
            scanner,
            sleep,
            webhook,
            clock);

        await coordinator.PollAsync();
        Assert.True(sleep.IsPreventingSleep);

        coordinator.Dispose();
        Assert.False(sleep.IsPreventingSleep);
    }

    private static AppSettings CreateDefaultSettings(IEnumerable<string> targets, int discordIntervalMinutes = 30)
    {
        return new AppSettings
        {
            TargetProcesses = targets.ToList(),
            SleepPreventionEnabled = true,
            PreventDisplaySleep = false,
            PollIntervalSeconds = 5,
            DiscordWebhookEnabled = true,
            DiscordWebhookUrl = WebhookUrl,
            DiscordIntervalMinutes = discordIntervalMinutes,
            NotifyOnStateChange = true,
            DeviceName = "TestPC",
        };
    }

    private sealed class FakeClock : IClock
    {
        public DateTimeOffset UtcNow { get; private set; }

        public FakeClock(DateTimeOffset initialUtc) => UtcNow = initialUtc;

        public void Advance(TimeSpan delta) => UtcNow = UtcNow.Add(delta);
    }

    private sealed class FakeProcessScanner : IProcessScanner
    {
        private List<string> _running;

        public FakeProcessScanner(IEnumerable<string> initial) => _running = initial.ToList();

        public void SetRunning(IEnumerable<string> running) => _running = running.ToList();

        public IReadOnlyCollection<string> GetRunningProcessNames() => _running;

        public IReadOnlyList<RunningProcessInfo> GetRunningProcesses() =>
            _running.Select(p => new RunningProcessInfo(p, $"{p}.exe", null)).ToList();
    }

    private sealed class FakeSleepPreventer : ISleepPreventer
    {
        public bool IsPreventingSleep { get; private set; }
        public bool IsPreventingDisplaySleep { get; private set; }

        public void SetSleepPrevention(bool preventSystemSleep, bool preventDisplaySleep)
        {
            IsPreventingSleep = preventSystemSleep;
            IsPreventingDisplaySleep = preventSystemSleep && preventDisplaySleep;
        }

        public void Dispose()
        {
            SetSleepPrevention(false, false);
        }
    }

    private sealed class FakeWebhookNotifier : IWebhookNotifier
    {
        public List<NotificationPayload> SentPayloads { get; } = new();

        public bool IsValidWebhookUrl(string? url) =>
            !string.IsNullOrWhiteSpace(url) && url.StartsWith("https://discord.com/api/webhooks/", StringComparison.OrdinalIgnoreCase);

        public Task<NotificationResult> SendAsync(
            string webhookUrl,
            NotificationPayload payload,
            CancellationToken cancellationToken = default)
        {
            if (!IsValidWebhookUrl(webhookUrl))
            {
                return Task.FromResult(new NotificationResult(false, "Invalid URL"));
            }

            SentPayloads.Add(payload);
            return Task.FromResult(new NotificationResult(true, null, 204));
        }
    }
}
