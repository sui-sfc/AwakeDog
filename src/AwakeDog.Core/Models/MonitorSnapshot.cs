namespace AwakeDog.Core.Models;

public enum AwakeState
{
    Disabled,
    Idle,
    PreventingSleep,
}

public enum NotificationKind
{
    Heartbeat,
    PreventionStarted,
    PreventionStopped,
    Test,
}

public sealed record RunningProcessInfo(
    string ProcessName,
    string DisplayName,
    string? WindowTitle);

public sealed record NotificationPayload(
    NotificationKind Kind,
    string DeviceName,
    IReadOnlyList<string> ActiveProcesses,
    TimeSpan ActiveDuration,
    bool PreventDisplaySleep,
    int HeartbeatIntervalMinutes,
    DateTimeOffset TimestampUtc,
    string? Reason = null);

public sealed record NotificationResult(
    bool Success,
    string? ErrorMessage = null,
    int? StatusCode = null);

public sealed record MonitorSnapshot(
    AwakeState State,
    bool SleepPreventionEnabled,
    bool PreventDisplaySleep,
    bool DiscordWebhookEnabled,
    bool IsWebhookConfigured,
    IReadOnlyList<string> MatchedProcesses,
    DateTimeOffset? PreventionStartedAtUtc,
    TimeSpan ActiveDuration,
    DateTimeOffset? LastCheckedAtUtc,
    DateTimeOffset? LastNotificationSentAtUtc,
    DateTimeOffset? NextNotificationAtUtc,
    string? LastNotificationError)
{
    public static MonitorSnapshot Initial(AppSettings settings, bool isWebhookConfigured) =>
        new(
            State: settings.SleepPreventionEnabled ? AwakeState.Idle : AwakeState.Disabled,
            SleepPreventionEnabled: settings.SleepPreventionEnabled,
            PreventDisplaySleep: settings.PreventDisplaySleep,
            DiscordWebhookEnabled: settings.DiscordWebhookEnabled,
            IsWebhookConfigured: isWebhookConfigured,
            MatchedProcesses: Array.Empty<string>(),
            PreventionStartedAtUtc: null,
            ActiveDuration: TimeSpan.Zero,
            LastCheckedAtUtc: null,
            LastNotificationSentAtUtc: null,
            NextNotificationAtUtc: null,
            LastNotificationError: null);
}
