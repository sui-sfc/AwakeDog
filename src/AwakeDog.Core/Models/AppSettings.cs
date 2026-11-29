using AwakeDog.Core.Utilities;

namespace AwakeDog.Core.Models;

public sealed class AppSettings
{
    public const int MinPollIntervalSeconds = 1;
    public const int MaxPollIntervalSeconds = 300;
    public const int DefaultPollIntervalSeconds = 5;

    public const int MinDiscordIntervalMinutes = 1;
    public const int MaxDiscordIntervalMinutes = 1440;
    public const int DefaultDiscordIntervalMinutes = 30;

    public List<string> TargetProcesses { get; set; } = new();

    public bool SleepPreventionEnabled { get; set; } = true;

    public bool PreventDisplaySleep { get; set; } = false;

    public int PollIntervalSeconds { get; set; } = DefaultPollIntervalSeconds;

    public bool DiscordWebhookEnabled { get; set; } = true;

    public string DiscordWebhookUrl { get; set; } = string.Empty;

    public int DiscordIntervalMinutes { get; set; } = DefaultDiscordIntervalMinutes;

    public bool NotifyOnStateChange { get; set; } = true;

    public string DeviceName { get; set; } = string.Empty;

    public bool StartWithWindows { get; set; } = false;

    public bool StartMinimized { get; set; } = false;

    public string EffectiveDeviceName =>
        string.IsNullOrWhiteSpace(DeviceName) ? Environment.MachineName : DeviceName.Trim();

    public AppSettings CloneNormalized()
    {
        var normalizedTargets = new List<string>();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        if (TargetProcesses is not null)
        {
            foreach (var raw in TargetProcesses)
            {
                var key = ProcessNameMatcher.NormalizeKey(raw);
                if (key.Length > 0 && seen.Add(key))
                {
                    normalizedTargets.Add(ProcessNameMatcher.FormatDisplayName(raw));
                }
            }
        }

        return new AppSettings
        {
            TargetProcesses = normalizedTargets,
            SleepPreventionEnabled = SleepPreventionEnabled,
            PreventDisplaySleep = PreventDisplaySleep,
            PollIntervalSeconds = Math.Clamp(PollIntervalSeconds, MinPollIntervalSeconds, MaxPollIntervalSeconds),
            DiscordWebhookEnabled = DiscordWebhookEnabled,
            DiscordWebhookUrl = (DiscordWebhookUrl ?? string.Empty).Trim(),
            DiscordIntervalMinutes = Math.Clamp(DiscordIntervalMinutes, MinDiscordIntervalMinutes, MaxDiscordIntervalMinutes),
            NotifyOnStateChange = NotifyOnStateChange,
            DeviceName = (DeviceName ?? string.Empty).Trim(),
            StartWithWindows = StartWithWindows,
            StartMinimized = StartMinimized,
        };
    }
}
