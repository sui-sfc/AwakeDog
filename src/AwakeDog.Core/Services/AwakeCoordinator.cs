using AwakeDog.Core.Models;
using AwakeDog.Core.Utilities;

namespace AwakeDog.Core.Services;

public sealed class AwakeCoordinator : IDisposable
{
    private readonly IProcessScanner _processScanner;
    private readonly ISleepPreventer _sleepPreventer;
    private readonly IWebhookNotifier _webhookNotifier;
    private readonly IClock _clock;
    private readonly SemaphoreSlim _gate = new(1, 1);

    private AppSettings _settings;
    private MonitorSnapshot _snapshot;
    private DateTimeOffset? _preventionStartedAtUtc;
    private DateTimeOffset? _lastCheckedAtUtc;
    private DateTimeOffset? _lastNotificationSentAtUtc;
    private DateTimeOffset? _lastHeartbeatReferenceUtc;
    private DateTimeOffset? _nextNotificationAtUtc;
    private string? _lastNotificationError;
    private IReadOnlyList<string> _lastMatchedProcesses = Array.Empty<string>();
    private bool _disposed;

    public event EventHandler<MonitorSnapshot>? SnapshotChanged;

    public MonitorSnapshot CurrentSnapshot => _snapshot;

    public AppSettings CurrentSettings => _settings.CloneNormalized();

    public AwakeCoordinator(
        AppSettings initialSettings,
        IProcessScanner processScanner,
        ISleepPreventer sleepPreventer,
        IWebhookNotifier webhookNotifier,
        IClock? clock = null)
    {
        ArgumentNullException.ThrowIfNull(initialSettings);
        _processScanner = processScanner ?? throw new ArgumentNullException(nameof(processScanner));
        _sleepPreventer = sleepPreventer ?? throw new ArgumentNullException(nameof(sleepPreventer));
        _webhookNotifier = webhookNotifier ?? throw new ArgumentNullException(nameof(webhookNotifier));
        _clock = clock ?? new SystemClock();

        _settings = initialSettings.CloneNormalized();
        _snapshot = MonitorSnapshot.Initial(_settings, _webhookNotifier.IsValidWebhookUrl(_settings.DiscordWebhookUrl));
    }

    public async Task<MonitorSnapshot> PollAsync(CancellationToken cancellationToken = default)
    {
        await _gate.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            ThrowIfDisposed();
            return await EvaluateLockedAsync(
                stopReasonOverride: null,
                cancellationToken: cancellationToken).ConfigureAwait(false);
        }
        finally
        {
            _gate.Release();
        }
    }

    public async Task<MonitorSnapshot> UpdateSettingsAsync(
        AppSettings newSettings,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(newSettings);

        await _gate.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            ThrowIfDisposed();

            var previousSettings = _settings;
            var normalized = newSettings.CloneNormalized();
            _settings = normalized;

            string? stopReason = null;
            if (previousSettings.SleepPreventionEnabled && !normalized.SleepPreventionEnabled)
            {
                stopReason = "スリープ防止機能が手動でオフにされました。";
            }

            if (_preventionStartedAtUtc.HasValue && normalized.SleepPreventionEnabled)
            {
                var webhookConfigured = _webhookNotifier.IsValidWebhookUrl(normalized.DiscordWebhookUrl);
                if (!normalized.DiscordWebhookEnabled || !webhookConfigured)
                {
                    _nextNotificationAtUtc = null;
                }
                else if (!previousSettings.DiscordWebhookEnabled
                    || previousSettings.DiscordIntervalMinutes != normalized.DiscordIntervalMinutes
                    || !_nextNotificationAtUtc.HasValue)
                {
                    var now = _clock.UtcNow;
                    var interval = TimeSpan.FromMinutes(normalized.DiscordIntervalMinutes);
                    var reference = _lastHeartbeatReferenceUtc ?? _preventionStartedAtUtc.Value;
                    var candidate = reference + interval;
                    _nextNotificationAtUtc = candidate <= now ? now + interval : candidate;
                }
            }

            return await EvaluateLockedAsync(
                stopReasonOverride: stopReason,
                cancellationToken: cancellationToken).ConfigureAwait(false);
        }
        finally
        {
            _gate.Release();
        }
    }

    public async Task<NotificationResult> SendTestNotificationAsync(
        string? webhookUrlOverride = null,
        string? deviceNameOverride = null,
        CancellationToken cancellationToken = default)
    {
        await _gate.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            ThrowIfDisposed();

            var now = _clock.UtcNow;
            var url = string.IsNullOrWhiteSpace(webhookUrlOverride)
                ? _settings.DiscordWebhookUrl
                : webhookUrlOverride.Trim();
            var deviceName = string.IsNullOrWhiteSpace(deviceNameOverride)
                ? _settings.EffectiveDeviceName
                : deviceNameOverride.Trim();

            var duration = _preventionStartedAtUtc.HasValue
                ? now - _preventionStartedAtUtc.Value
                : TimeSpan.Zero;

            var payload = new NotificationPayload(
                Kind: NotificationKind.Test,
                DeviceName: deviceName,
                ActiveProcesses: _lastMatchedProcesses,
                ActiveDuration: duration,
                PreventDisplaySleep: _settings.PreventDisplaySleep,
                HeartbeatIntervalMinutes: _settings.DiscordIntervalMinutes,
                TimestampUtc: now);

            var result = await _webhookNotifier.SendAsync(url, payload, cancellationToken).ConfigureAwait(false);
            if (result.Success)
            {
                _lastNotificationSentAtUtc = now;
                _lastNotificationError = null;
            }
            else
            {
                _lastNotificationError = result.ErrorMessage;
            }

            PublishSnapshot(now);
            return result;
        }
        finally
        {
            _gate.Release();
        }
    }

    private async Task<MonitorSnapshot> EvaluateLockedAsync(
        string? stopReasonOverride,
        CancellationToken cancellationToken)
    {
        var now = _clock.UtcNow;
        _lastCheckedAtUtc = now;

        var wasPreventing = _preventionStartedAtUtc.HasValue;
        var previousMatched = _lastMatchedProcesses;
        var isWebhookConfigured = _webhookNotifier.IsValidWebhookUrl(_settings.DiscordWebhookUrl);
        var canSendWebhook = _settings.DiscordWebhookEnabled && isWebhookConfigured;
        var heartbeatInterval = TimeSpan.FromMinutes(_settings.DiscordIntervalMinutes);

        if (!_settings.SleepPreventionEnabled)
        {
            if (wasPreventing || _sleepPreventer.IsPreventingSleep)
            {
                var duration = _preventionStartedAtUtc.HasValue
                    ? now - _preventionStartedAtUtc.Value
                    : TimeSpan.Zero;

                _sleepPreventer.SetSleepPrevention(false, false);
                _preventionStartedAtUtc = null;
                _lastHeartbeatReferenceUtc = null;
                _nextNotificationAtUtc = null;
                _lastMatchedProcesses = Array.Empty<string>();

                if (wasPreventing && canSendWebhook && _settings.NotifyOnStateChange)
                {
                    await SendAndRecordAsync(
                        new NotificationPayload(
                            Kind: NotificationKind.PreventionStopped,
                            DeviceName: _settings.EffectiveDeviceName,
                            ActiveProcesses: previousMatched,
                            ActiveDuration: duration,
                            PreventDisplaySleep: _settings.PreventDisplaySleep,
                            HeartbeatIntervalMinutes: _settings.DiscordIntervalMinutes,
                            TimestampUtc: now,
                            Reason: stopReasonOverride ?? "スリープ防止機能がオフになりました。"),
                        now,
                        cancellationToken).ConfigureAwait(false);
                }
            }
            else
            {
                _lastMatchedProcesses = Array.Empty<string>();
                _nextNotificationAtUtc = null;
            }

            return PublishSnapshot(now);
        }

        IReadOnlyCollection<string> runningProcesses;
        try
        {
            runningProcesses = _processScanner.GetRunningProcessNames();
        }
        catch
        {
            runningProcesses = Array.Empty<string>();
        }

        var matched = ProcessNameMatcher.FindMatches(_settings.TargetProcesses, runningProcesses);

        if (matched.Count > 0)
        {
            _lastMatchedProcesses = matched;

            if (!wasPreventing)
            {
                // Transition: Idle -> PreventingSleep
                _sleepPreventer.SetSleepPrevention(true, _settings.PreventDisplaySleep);
                _preventionStartedAtUtc = now;
                _lastHeartbeatReferenceUtc = now;
                _nextNotificationAtUtc = canSendWebhook ? now + heartbeatInterval : null;

                if (canSendWebhook && _settings.NotifyOnStateChange)
                {
                    await SendAndRecordAsync(
                        new NotificationPayload(
                            Kind: NotificationKind.PreventionStarted,
                            DeviceName: _settings.EffectiveDeviceName,
                            ActiveProcesses: matched,
                            ActiveDuration: TimeSpan.Zero,
                            PreventDisplaySleep: _settings.PreventDisplaySleep,
                            HeartbeatIntervalMinutes: _settings.DiscordIntervalMinutes,
                            TimestampUtc: now),
                        now,
                        cancellationToken).ConfigureAwait(false);
                }
            }
            else
            {
                // Continue preventing sleep; ensure display sleep flag stays in sync.
                if (!_sleepPreventer.IsPreventingSleep
                    || _sleepPreventer.IsPreventingDisplaySleep != _settings.PreventDisplaySleep)
                {
                    _sleepPreventer.SetSleepPrevention(true, _settings.PreventDisplaySleep);
                }

                if (!canSendWebhook)
                {
                    _nextNotificationAtUtc = null;
                }
                else
                {
                    if (!_nextNotificationAtUtc.HasValue)
                    {
                        _nextNotificationAtUtc = now + heartbeatInterval;
                    }

                    if (now >= _nextNotificationAtUtc.Value)
                    {
                        var duration = now - _preventionStartedAtUtc!.Value;
                        _lastHeartbeatReferenceUtc = now;
                        _nextNotificationAtUtc = now + heartbeatInterval;

                        await SendAndRecordAsync(
                            new NotificationPayload(
                                Kind: NotificationKind.Heartbeat,
                                DeviceName: _settings.EffectiveDeviceName,
                                ActiveProcesses: matched,
                                ActiveDuration: duration,
                                PreventDisplaySleep: _settings.PreventDisplaySleep,
                                HeartbeatIntervalMinutes: _settings.DiscordIntervalMinutes,
                                TimestampUtc: now),
                            now,
                            cancellationToken).ConfigureAwait(false);
                    }
                }
            }
        }
        else
        {
            // No target processes running.
            if (wasPreventing || _sleepPreventer.IsPreventingSleep)
            {
                var duration = _preventionStartedAtUtc.HasValue
                    ? now - _preventionStartedAtUtc.Value
                    : TimeSpan.Zero;

                _sleepPreventer.SetSleepPrevention(false, false);
                _preventionStartedAtUtc = null;
                _lastHeartbeatReferenceUtc = null;
                _nextNotificationAtUtc = null;
                _lastMatchedProcesses = Array.Empty<string>();

                if (wasPreventing && canSendWebhook && _settings.NotifyOnStateChange)
                {
                    await SendAndRecordAsync(
                        new NotificationPayload(
                            Kind: NotificationKind.PreventionStopped,
                            DeviceName: _settings.EffectiveDeviceName,
                            ActiveProcesses: previousMatched,
                            ActiveDuration: duration,
                            PreventDisplaySleep: _settings.PreventDisplaySleep,
                            HeartbeatIntervalMinutes: _settings.DiscordIntervalMinutes,
                            TimestampUtc: now,
                            Reason: "監視対象アプリが終了しました。"),
                        now,
                        cancellationToken).ConfigureAwait(false);
                }
            }
            else
            {
                _lastMatchedProcesses = Array.Empty<string>();
                _nextNotificationAtUtc = null;
            }
        }

        return PublishSnapshot(now);
    }

    private async Task SendAndRecordAsync(
        NotificationPayload payload,
        DateTimeOffset now,
        CancellationToken cancellationToken)
    {
        var result = await _webhookNotifier.SendAsync(_settings.DiscordWebhookUrl, payload, cancellationToken)
            .ConfigureAwait(false);

        if (result.Success)
        {
            _lastNotificationSentAtUtc = now;
            _lastNotificationError = null;
        }
        else
        {
            _lastNotificationError = result.ErrorMessage;
        }
    }

    private MonitorSnapshot PublishSnapshot(DateTimeOffset now)
    {
        var state = !_settings.SleepPreventionEnabled
            ? AwakeState.Disabled
            : _preventionStartedAtUtc.HasValue
                ? AwakeState.PreventingSleep
                : AwakeState.Idle;

        var activeDuration = _preventionStartedAtUtc.HasValue
            ? now - _preventionStartedAtUtc.Value
            : TimeSpan.Zero;

        if (activeDuration < TimeSpan.Zero)
        {
            activeDuration = TimeSpan.Zero;
        }

        var snapshot = new MonitorSnapshot(
            State: state,
            SleepPreventionEnabled: _settings.SleepPreventionEnabled,
            PreventDisplaySleep: _settings.PreventDisplaySleep,
            DiscordWebhookEnabled: _settings.DiscordWebhookEnabled,
            IsWebhookConfigured: _webhookNotifier.IsValidWebhookUrl(_settings.DiscordWebhookUrl),
            MatchedProcesses: _lastMatchedProcesses,
            PreventionStartedAtUtc: _preventionStartedAtUtc,
            ActiveDuration: activeDuration,
            LastCheckedAtUtc: _lastCheckedAtUtc,
            LastNotificationSentAtUtc: _lastNotificationSentAtUtc,
            NextNotificationAtUtc: _nextNotificationAtUtc,
            LastNotificationError: _lastNotificationError);

        _snapshot = snapshot;
        SnapshotChanged?.Invoke(this, snapshot);
        return snapshot;
    }

    private void ThrowIfDisposed()
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        try
        {
            _sleepPreventer.SetSleepPrevention(false, false);
        }
        catch
        {
            // Ensure Dispose never throws during app shutdown.
        }

        _gate.Dispose();
    }
}
