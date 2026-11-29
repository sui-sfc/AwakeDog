using AwakeDog.Core.Models;
using AwakeDog.Core.Services;
using AwakeDog.Platform;
using Microsoft.Win32;

namespace AwakeDog.UI;

public sealed class TrayApplicationContext : ApplicationContext
{
    private readonly SettingsStore _settingsStore;
    private readonly WindowsProcessScanner _processScanner;
    private readonly WindowsSleepPreventer _sleepPreventer;
    private readonly DiscordWebhookNotifier _webhookNotifier;
    private readonly AwakeCoordinator _coordinator;
    private readonly CancellationTokenSource _shutdownCts = new();
    private readonly EventWaitHandle? _showWindowSignal;
    private readonly Control _uiMarshalControl;

    private readonly Icon _activeIcon;
    private readonly Icon _idleIcon;
    private readonly Icon _disabledIcon;
    private readonly NotifyIcon _notifyIcon;
    private readonly ToolStripMenuItem _statusMenuItem;
    private readonly ToolStripMenuItem _sleepToggleMenuItem;
    private readonly ToolStripMenuItem _discordToggleMenuItem;
    private readonly System.Windows.Forms.Timer _pollTimer;

    private SettingsForm? _settingsForm;
    private bool _pollInFlight;
    private bool _isDisposed;

    public TrayApplicationContext(bool startMinimized, EventWaitHandle? showWindowSignal)
    {
        _showWindowSignal = showWindowSignal;

        // Ensure a Win32 handle exists on the UI thread for safe cross-thread BeginInvoke even when minimized.
        _uiMarshalControl = new Control();
        _ = _uiMarshalControl.Handle;

        _settingsStore = new SettingsStore();
        var isFirstLaunch = !_settingsStore.Exists;
        var settings = _settingsStore.Load();

        // Sync startup checkbox with actual Windows registry state on boot.
        settings.StartWithWindows = WindowsStartupManager.IsEnabled();

        _processScanner = new WindowsProcessScanner();
        _sleepPreventer = new WindowsSleepPreventer();
        _webhookNotifier = new DiscordWebhookNotifier();
        _coordinator = new AwakeCoordinator(
            settings,
            _processScanner,
            _sleepPreventer,
            _webhookNotifier);

        _activeIcon = TrayIconFactory.CreateStateIcon(AwakeState.PreventingSleep, 32);
        _idleIcon = TrayIconFactory.CreateStateIcon(AwakeState.Idle, 32);
        _disabledIcon = TrayIconFactory.CreateStateIcon(AwakeState.Disabled, 32);

        _statusMenuItem = new ToolStripMenuItem("状態: 初期化中...")
        {
            Enabled = false,
        };

        var openMenuItem = new ToolStripMenuItem("設定・ステータスを開く...")
        {
            Font = new Font(SystemFonts.MenuFont ?? Control.DefaultFont, FontStyle.Bold),
        };
        openMenuItem.Click += (_, _) => ShowSettingsWindow();

        _sleepToggleMenuItem = new ToolStripMenuItem("スリープ防止を有効にする")
        {
            Checked = settings.SleepPreventionEnabled,
        };
        _sleepToggleMenuItem.Click += async (_, _) =>
        {
            var current = _coordinator.CurrentSettings;
            await SetSleepPreventionEnabledAsync(!current.SleepPreventionEnabled);
        };

        _discordToggleMenuItem = new ToolStripMenuItem("Discord 通知を有効にする")
        {
            Checked = settings.DiscordWebhookEnabled,
        };
        _discordToggleMenuItem.Click += async (_, _) =>
        {
            var current = _coordinator.CurrentSettings;
            await SetDiscordWebhookEnabledAsync(!current.DiscordWebhookEnabled);
        };

        var checkNowMenuItem = new ToolStripMenuItem("今すぐチェック");
        checkNowMenuItem.Click += async (_, _) => await TriggerPollAsync();

        var exitMenuItem = new ToolStripMenuItem("終了");
        exitMenuItem.Click += (_, _) => ExitApplication();

        var menu = new ContextMenuStrip();
        menu.Items.Add(_statusMenuItem);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add(openMenuItem);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add(_sleepToggleMenuItem);
        menu.Items.Add(_discordToggleMenuItem);
        menu.Items.Add(checkNowMenuItem);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add(exitMenuItem);

        _notifyIcon = new NotifyIcon
        {
            Icon = SelectIcon(_coordinator.CurrentSnapshot.State),
            Text = "AwakeDog",
            ContextMenuStrip = menu,
            Visible = true,
        };
        _notifyIcon.DoubleClick += (_, _) => ShowSettingsWindow();

        _coordinator.SnapshotChanged += OnSnapshotChanged;
        SystemEvents.SessionEnding += OnSessionEnding;

        _pollTimer = new System.Windows.Forms.Timer
        {
            Interval = settings.PollIntervalSeconds * 1000,
        };
        _pollTimer.Tick += async (_, _) => await TriggerPollAsync();
        _pollTimer.Start();

        StartActivationListener();
        ApplySnapshotToTray(_coordinator.CurrentSnapshot);

        // Kick off an immediate check once the message loop is ready.
        _uiMarshalControl.BeginInvoke(async () => await TriggerPollAsync());

        // Show settings window on first launch or when not explicitly minimized.
        var shouldStartMinimized = startMinimized || (!isFirstLaunch && settings.StartMinimized);
        if (!shouldStartMinimized)
        {
            ShowSettingsWindow();
        }
    }

    public void ShowSettingsWindow()
    {
        if (_isDisposed)
        {
            return;
        }

        if (_settingsForm is null || _settingsForm.IsDisposed)
        {
            _settingsForm = new SettingsForm(
                initialSettings: _coordinator.CurrentSettings,
                initialSnapshot: _coordinator.CurrentSnapshot,
                processScanner: _processScanner,
                settingsFilePath: _settingsStore.SettingsFilePath,
                appIcon: _activeIcon,
                onSaveSettings: SaveSettingsAsync,
                onToggleSleepPrevention: SetSleepPreventionEnabledAsync,
                onToggleDiscordWebhook: SetDiscordWebhookEnabledAsync,
                onSendTestNotification: SendTestNotificationAsync,
                onCheckNow: TriggerPollAsync);
        }

        if (!_settingsForm.Visible)
        {
            _settingsForm.Show();
        }

        if (_settingsForm.WindowState == FormWindowState.Minimized)
        {
            _settingsForm.WindowState = FormWindowState.Normal;
        }

        _settingsForm.Activate();
        _settingsForm.BringToFront();
    }

    private async Task<AppSettings> SaveSettingsAsync(AppSettings newSettings)
    {
        var normalized = newSettings.CloneNormalized();

        if (!WindowsStartupManager.TrySetEnabled(normalized.StartWithWindows, out var startupError)
            && !string.IsNullOrWhiteSpace(startupError))
        {
            MessageBox.Show(
                startupError,
                "AwakeDog",
                MessageBoxButtons.OK,
                MessageBoxIcon.Warning);
            normalized.StartWithWindows = WindowsStartupManager.IsEnabled();
        }

        _settingsStore.Save(normalized);
        _pollTimer.Interval = normalized.PollIntervalSeconds * 1000;
        await _coordinator.UpdateSettingsAsync(normalized, _shutdownCts.Token);
        return normalized;
    }

    private async Task SetSleepPreventionEnabledAsync(bool enabled)
    {
        var updated = _coordinator.CurrentSettings;
        updated.SleepPreventionEnabled = enabled;
        _settingsStore.Save(updated);
        await _coordinator.UpdateSettingsAsync(updated, _shutdownCts.Token);
    }

    private async Task SetDiscordWebhookEnabledAsync(bool enabled)
    {
        var updated = _coordinator.CurrentSettings;
        updated.DiscordWebhookEnabled = enabled;
        _settingsStore.Save(updated);
        await _coordinator.UpdateSettingsAsync(updated, _shutdownCts.Token);
    }

    private Task<NotificationResult> SendTestNotificationAsync(string webhookUrl, string deviceName)
    {
        return _coordinator.SendTestNotificationAsync(webhookUrl, deviceName, _shutdownCts.Token);
    }

    private async Task TriggerPollAsync()
    {
        if (_isDisposed || _pollInFlight)
        {
            return;
        }

        _pollInFlight = true;
        try
        {
            await _coordinator.PollAsync(_shutdownCts.Token);
        }
        catch (OperationCanceledException)
        {
            // Expected on shutdown.
        }
        catch (ObjectDisposedException)
        {
            // Expected on shutdown.
        }
        finally
        {
            _pollInFlight = false;
        }
    }

    private void OnSnapshotChanged(object? sender, MonitorSnapshot snapshot)
    {
        if (_isDisposed || !_uiMarshalControl.IsHandleCreated)
        {
            return;
        }

        try
        {
            _uiMarshalControl.BeginInvoke(() =>
            {
                if (_isDisposed)
                {
                    return;
                }

                ApplySnapshotToTray(snapshot);
                _settingsForm?.UpdateSnapshot(snapshot);
            });
        }
        catch (ObjectDisposedException)
        {
            // Shutting down.
        }
    }

    private void ApplySnapshotToTray(MonitorSnapshot snapshot)
    {
        _notifyIcon.Icon = SelectIcon(snapshot.State);
        _sleepToggleMenuItem.Checked = snapshot.SleepPreventionEnabled;
        _discordToggleMenuItem.Checked = snapshot.DiscordWebhookEnabled;

        var statusSummary = snapshot.State switch
        {
            AwakeState.PreventingSleep =>
                $"🐕 スリープ防止中 ({string.Join(", ", snapshot.MatchedProcesses.Take(2))})",
            AwakeState.Idle => "👀 監視中（待機）",
            _ => "💤 スリープ防止オフ",
        };

        _statusMenuItem.Text = statusSummary;

        var discordSuffix = snapshot.DiscordWebhookEnabled ? "Discord:ON" : "Discord:OFF";
        var tooltip = $"{statusSummary} | {discordSuffix}";
        _notifyIcon.Text = TruncateTrayTooltip(tooltip);
    }

    private Icon SelectIcon(AwakeState state) => state switch
    {
        AwakeState.PreventingSleep => _activeIcon,
        AwakeState.Idle => _idleIcon,
        _ => _disabledIcon,
    };

    private static string TruncateTrayTooltip(string text)
    {
        // Keep safely within the classic 63-char Win32 NOTIFYICONDATA tooltip cap.
        const int maxLen = 63;
        return text.Length <= maxLen ? text : string.Concat(text.AsSpan(0, maxLen - 1), "…");
    }

    private void StartActivationListener()
    {
        if (_showWindowSignal is null)
        {
            return;
        }

        var listenerThread = new Thread(() =>
        {
            WaitHandle[] handles = [_showWindowSignal, _shutdownCts.Token.WaitHandle];
            while (!_shutdownCts.IsCancellationRequested)
            {
                var signaled = WaitHandle.WaitAny(handles);
                if (signaled != 0)
                {
                    break;
                }

                if (!_isDisposed && _uiMarshalControl.IsHandleCreated)
                {
                    try
                    {
                        _uiMarshalControl.BeginInvoke(ShowSettingsWindow);
                    }
                    catch
                    {
                        break;
                    }
                }
            }
        })
        {
            Name = "AwakeDog.ActivationListener",
            IsBackground = true,
        };
        listenerThread.Start();
    }

    private void OnSessionEnding(object? sender, SessionEndingEventArgs e)
    {
        _sleepPreventer.SetSleepPrevention(false, false);
    }

    private void ExitApplication()
    {
        if (_settingsForm is not null && !_settingsForm.IsDisposed)
        {
            _settingsForm.AllowExit = true;
            _settingsForm.Close();
        }

        ExitThread();
    }

    protected override void Dispose(bool disposing)
    {
        if (!_isDisposed && disposing)
        {
            _isDisposed = true;

            SystemEvents.SessionEnding -= OnSessionEnding;
            _coordinator.SnapshotChanged -= OnSnapshotChanged;

            _shutdownCts.Cancel();
            _pollTimer.Stop();
            _pollTimer.Dispose();

            _notifyIcon.Visible = false;
            _notifyIcon.Dispose();

            _settingsForm?.Dispose();
            _coordinator.Dispose();
            _sleepPreventer.Dispose();
            _webhookNotifier.Dispose();

            _activeIcon.Dispose();
            _idleIcon.Dispose();
            _disabledIcon.Dispose();

            _uiMarshalControl.Dispose();
            _shutdownCts.Dispose();
        }

        base.Dispose(disposing);
    }
}
