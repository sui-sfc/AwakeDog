using System.Diagnostics;
using AwakeDog.Core.Models;
using AwakeDog.Core.Services;
using AwakeDog.Core.Utilities;

namespace AwakeDog.UI;

public sealed class SettingsForm : Form
{
    private readonly IProcessScanner _processScanner;
    private readonly string _settingsFilePath;
    private readonly Func<AppSettings, Task<AppSettings>> _onSaveSettings;
    private readonly Func<bool, Task> _onToggleSleepPrevention;
    private readonly Func<bool, Task> _onToggleDiscordWebhook;
    private readonly Func<string, string, Task<NotificationResult>> _onSendTestNotification;
    private readonly Func<Task> _onCheckNow;

    // Live status controls
    private readonly Panel _statusCard;
    private readonly Label _statusTitleLabel;
    private readonly Label _statusDetailLabel;
    private readonly Label _webhookStatusLabel;
    private readonly Button _sleepToggleButton;
    private readonly Button _discordToggleButton;

    // Target apps & sleep settings controls
    private readonly ListBox _processListBox;
    private readonly TextBox _processInputBox;
    private readonly CheckBox _preventDisplayCheckBox;
    private readonly NumericUpDown _pollIntervalNumeric;
    private readonly CheckBox _startWithWindowsCheckBox;
    private readonly CheckBox _startMinimizedCheckBox;

    // Discord settings controls
    private readonly TextBox _webhookUrlTextBox;
    private readonly Button _revealWebhookButton;
    private readonly NumericUpDown _discordIntervalNumeric;
    private readonly CheckBox _notifyStateChangeCheckBox;
    private readonly TextBox _deviceNameTextBox;
    private readonly Button _testWebhookButton;
    private readonly Label _testResultLabel;

    // Footer controls
    private readonly Label _saveFeedbackLabel;
    private readonly Button _saveButton;

    private bool _currentSleepEnabled;
    private bool _currentDiscordEnabled;

    public bool AllowExit { get; set; }

    public SettingsForm(
        AppSettings initialSettings,
        MonitorSnapshot initialSnapshot,
        IProcessScanner processScanner,
        string settingsFilePath,
        Icon appIcon,
        Func<AppSettings, Task<AppSettings>> onSaveSettings,
        Func<bool, Task> onToggleSleepPrevention,
        Func<bool, Task> onToggleDiscordWebhook,
        Func<string, string, Task<NotificationResult>> onSendTestNotification,
        Func<Task> onCheckNow)
    {
        _processScanner = processScanner;
        _settingsFilePath = settingsFilePath;
        _onSaveSettings = onSaveSettings;
        _onToggleSleepPrevention = onToggleSleepPrevention;
        _onToggleDiscordWebhook = onToggleDiscordWebhook;
        _onSendTestNotification = onSendTestNotification;
        _onCheckNow = onCheckNow;

        Text = "AwakeDog — スリープ防止 & Discord 通知";
        Icon = appIcon;
        StartPosition = FormStartPosition.CenterScreen;
        Size = new Size(680, 680);
        MinimumSize = new Size(620, 600);
        BackColor = Color.FromArgb(248, 250, 252);
        Padding = new Padding(14);

        var root = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            ColumnCount = 1,
            RowCount = 3,
        };
        root.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        root.RowStyles.Add(new RowStyle(SizeType.Percent, 100f));
        root.RowStyles.Add(new RowStyle(SizeType.AutoSize));

        // 1. Live Status Card
        _statusCard = new Panel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            BackColor = Color.White,
            Padding = new Padding(14, 12, 14, 12),
            Margin = new Padding(0, 0, 0, 12),
        };
        _statusCard.Paint += DrawCardBorder;

        var statusLayout = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            ColumnCount = 1,
            RowCount = 4,
        };
        statusLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        statusLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        statusLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        statusLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));

        _statusTitleLabel = new Label
        {
            AutoSize = true,
            Font = new Font("Yu Gothic UI", 12.5f, FontStyle.Bold),
            ForeColor = Color.FromArgb(15, 23, 42),
            Margin = new Padding(0, 0, 0, 4),
        };

        _statusDetailLabel = new Label
        {
            AutoSize = true,
            ForeColor = Color.FromArgb(51, 65, 85),
            Margin = new Padding(0, 0, 0, 2),
        };

        _webhookStatusLabel = new Label
        {
            AutoSize = true,
            ForeColor = Color.FromArgb(71, 85, 105),
            Margin = new Padding(0, 0, 0, 10),
        };

        var quickToggleRow = new FlowLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            FlowDirection = FlowDirection.LeftToRight,
            WrapContents = true,
            Margin = new Padding(0),
        };

        _sleepToggleButton = CreateToggleButton();
        _sleepToggleButton.Click += async (_, _) => await ToggleSleepAsync();

        _discordToggleButton = CreateToggleButton();
        _discordToggleButton.Click += async (_, _) => await ToggleDiscordAsync();

        quickToggleRow.Controls.Add(_sleepToggleButton);
        quickToggleRow.Controls.Add(_discordToggleButton);

        statusLayout.Controls.Add(_statusTitleLabel, 0, 0);
        statusLayout.Controls.Add(_statusDetailLabel, 0, 1);
        statusLayout.Controls.Add(_webhookStatusLabel, 0, 2);
        statusLayout.Controls.Add(quickToggleRow, 0, 3);
        _statusCard.Controls.Add(statusLayout);

        // 2. Settings Tabs
        var tabControl = new TabControl
        {
            Dock = DockStyle.Fill,
            Margin = new Padding(0, 0, 0, 12),
        };

        // --- Tab 1: Apps & Sleep ---
        var appsTab = new TabPage("監視アプリ・スリープ設定")
        {
            BackColor = Color.White,
            Padding = new Padding(14),
        };

        var appsLayout = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            ColumnCount = 1,
            RowCount = 5,
        };
        appsLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        appsLayout.RowStyles.Add(new RowStyle(SizeType.Percent, 100f));
        appsLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        appsLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        appsLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));

        var appsHeader = new Label
        {
            Text = "以下のいずれかのアプリが起動している間だけ、PC のスリープを防止します。",
            AutoSize = true,
            ForeColor = Color.FromArgb(71, 85, 105),
            Margin = new Padding(0, 0, 0, 8),
        };

        _processListBox = new ListBox
        {
            Dock = DockStyle.Fill,
            IntegralHeight = false,
            SelectionMode = SelectionMode.MultiExtended,
            Font = new Font("Consolas", 10f),
            Margin = new Padding(0, 0, 0, 8),
        };

        var addRow = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            ColumnCount = 4,
            RowCount = 1,
            Margin = new Padding(0, 0, 0, 12),
        };
        addRow.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100f));
        addRow.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        addRow.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        addRow.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));

        _processInputBox = new TextBox
        {
            Dock = DockStyle.Fill,
            PlaceholderText = "例: blender.exe または obs64",
            Margin = new Padding(0, 2, 6, 0),
        };
        _processInputBox.KeyDown += (_, e) =>
        {
            if (e.KeyCode == Keys.Enter)
            {
                e.SuppressKeyPress = true;
                AddManualProcess();
            }
        };

        var addButton = new Button
        {
            Text = "追加",
            AutoSize = true,
            Padding = new Padding(10, 3, 10, 3),
            Margin = new Padding(0, 0, 6, 0),
        };
        addButton.Click += (_, _) => AddManualProcess();

        var pickButton = new Button
        {
            Text = "実行中のアプリから選択...",
            AutoSize = true,
            Padding = new Padding(10, 3, 10, 3),
            Margin = new Padding(0, 0, 6, 0),
        };
        pickButton.Click += (_, _) => OpenProcessPicker();

        var removeButton = new Button
        {
            Text = "削除",
            AutoSize = true,
            Padding = new Padding(10, 3, 10, 3),
        };
        removeButton.Click += (_, _) => RemoveSelectedProcesses();

        addRow.Controls.Add(_processInputBox, 0, 0);
        addRow.Controls.Add(addButton, 1, 0);
        addRow.Controls.Add(pickButton, 2, 0);
        addRow.Controls.Add(removeButton, 3, 0);

        var optionsGroup = new FlowLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            FlowDirection = FlowDirection.TopDown,
            WrapContents = false,
            Margin = new Padding(0, 0, 0, 6),
        };

        _preventDisplayCheckBox = new CheckBox
        {
            Text = "ディスプレイの消灯も防止する（モニターもオンのまま維持）",
            AutoSize = true,
            Margin = new Padding(0, 2, 0, 6),
        };

        _startWithWindowsCheckBox = new CheckBox
        {
            Text = "Windows 起動時に AwakeDog を自動起動する（トレイ常駐）",
            AutoSize = true,
            Margin = new Padding(0, 2, 0, 6),
        };

        _startMinimizedCheckBox = new CheckBox
        {
            Text = "手動起動時もウィンドウを開かずタスクトレイに常駐する",
            AutoSize = true,
            Margin = new Padding(0, 2, 0, 6),
        };

        optionsGroup.Controls.Add(_preventDisplayCheckBox);
        optionsGroup.Controls.Add(_startWithWindowsCheckBox);
        optionsGroup.Controls.Add(_startMinimizedCheckBox);

        var pollRow = new FlowLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            FlowDirection = FlowDirection.LeftToRight,
            Margin = new Padding(0),
        };

        pollRow.Controls.Add(new Label
        {
            Text = "プロセス監視の間隔:",
            AutoSize = true,
            Margin = new Padding(0, 5, 6, 0),
        });

        _pollIntervalNumeric = new NumericUpDown
        {
            Minimum = AppSettings.MinPollIntervalSeconds,
            Maximum = AppSettings.MaxPollIntervalSeconds,
            Width = 76,
            Margin = new Padding(0, 1, 6, 0),
        };
        pollRow.Controls.Add(_pollIntervalNumeric);

        pollRow.Controls.Add(new Label
        {
            Text = "秒ごと",
            AutoSize = true,
            Margin = new Padding(0, 5, 0, 0),
        });

        appsLayout.Controls.Add(appsHeader, 0, 0);
        appsLayout.Controls.Add(_processListBox, 0, 1);
        appsLayout.Controls.Add(addRow, 0, 2);
        appsLayout.Controls.Add(optionsGroup, 0, 3);
        appsLayout.Controls.Add(pollRow, 0, 4);
        appsTab.Controls.Add(appsLayout);

        // --- Tab 2: Discord Webhook ---
        var discordTab = new TabPage("Discord Webhook 通知")
        {
            BackColor = Color.White,
            Padding = new Padding(14),
        };

        var discordLayout = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            ColumnCount = 1,
            RowCount = 8,
        };
        for (var i = 0; i < 7; i++)
        {
            discordLayout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        }

        discordLayout.RowStyles.Add(new RowStyle(SizeType.Percent, 100f));

        var discordIntro = new Label
        {
            Text = "監視対象アプリが起動中（スリープ防止中）の間、指定した間隔ごとに Discord Webhook へ稼働レポートを送信します。\n上部ボタンまたはタスクトレイメニューから、いつでも途中でオフにできます。",
            AutoSize = true,
            ForeColor = Color.FromArgb(71, 85, 105),
            Margin = new Padding(0, 0, 0, 14),
        };

        var urlLabel = new Label
        {
            Text = "Discord Webhook URL",
            AutoSize = true,
            Font = new Font("Yu Gothic UI", 9f, FontStyle.Bold),
            Margin = new Padding(0, 0, 0, 4),
        };

        var urlRow = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            ColumnCount = 2,
            RowCount = 1,
            Margin = new Padding(0, 0, 0, 12),
        };
        urlRow.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100f));
        urlRow.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));

        _webhookUrlTextBox = new TextBox
        {
            Dock = DockStyle.Fill,
            UseSystemPasswordChar = true,
            PlaceholderText = "https://discord.com/api/webhooks/...",
            Margin = new Padding(0, 2, 8, 0),
        };

        _revealWebhookButton = new Button
        {
            Text = "表示",
            AutoSize = true,
            Padding = new Padding(10, 3, 10, 3),
        };
        _revealWebhookButton.Click += (_, _) =>
        {
            _webhookUrlTextBox.UseSystemPasswordChar = !_webhookUrlTextBox.UseSystemPasswordChar;
            _revealWebhookButton.Text = _webhookUrlTextBox.UseSystemPasswordChar ? "表示" : "隠す";
        };

        urlRow.Controls.Add(_webhookUrlTextBox, 0, 0);
        urlRow.Controls.Add(_revealWebhookButton, 1, 0);

        var intervalRow = new FlowLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            FlowDirection = FlowDirection.LeftToRight,
            Margin = new Padding(0, 0, 0, 10),
        };

        intervalRow.Controls.Add(new Label
        {
            Text = "定期通知の間隔:",
            AutoSize = true,
            Margin = new Padding(0, 5, 8, 0),
        });

        _discordIntervalNumeric = new NumericUpDown
        {
            Minimum = AppSettings.MinDiscordIntervalMinutes,
            Maximum = AppSettings.MaxDiscordIntervalMinutes,
            Width = 84,
            Margin = new Padding(0, 1, 6, 0),
        };
        intervalRow.Controls.Add(_discordIntervalNumeric);

        intervalRow.Controls.Add(new Label
        {
            Text = "分ごと（対象アプリ起動中のみ送信）",
            AutoSize = true,
            Margin = new Padding(0, 5, 0, 0),
            ForeColor = Color.FromArgb(71, 85, 105),
        });

        _notifyStateChangeCheckBox = new CheckBox
        {
            Text = "スリープ防止の開始時・終了時にも Discord へ通知する",
            AutoSize = true,
            Margin = new Padding(0, 0, 0, 14),
        };

        var deviceRow = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            ColumnCount = 2,
            RowCount = 1,
            Margin = new Padding(0, 0, 0, 14),
        };
        deviceRow.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        deviceRow.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100f));

        deviceRow.Controls.Add(new Label
        {
            Text = "通知に表示する PC 名:",
            AutoSize = true,
            Anchor = AnchorStyles.Left,
            Margin = new Padding(0, 4, 10, 0),
        }, 0, 0);

        _deviceNameTextBox = new TextBox
        {
            Dock = DockStyle.Fill,
            PlaceholderText = $"空欄時はホスト名 ({Environment.MachineName}) を使用",
        };
        deviceRow.Controls.Add(_deviceNameTextBox, 1, 0);

        var testRow = new FlowLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            FlowDirection = FlowDirection.LeftToRight,
            Margin = new Padding(0),
        };

        _testWebhookButton = new Button
        {
            Text = "テスト通知を送信",
            AutoSize = true,
            Padding = new Padding(12, 5, 12, 5),
            Margin = new Padding(0, 0, 10, 0),
        };
        _testWebhookButton.Click += async (_, _) => await SendTestNotificationAsync();

        _testResultLabel = new Label
        {
            AutoSize = true,
            Margin = new Padding(0, 7, 0, 0),
            ForeColor = Color.FromArgb(71, 85, 105),
        };

        testRow.Controls.Add(_testWebhookButton);
        testRow.Controls.Add(_testResultLabel);

        discordLayout.Controls.Add(discordIntro, 0, 0);
        discordLayout.Controls.Add(urlLabel, 0, 1);
        discordLayout.Controls.Add(urlRow, 0, 2);
        discordLayout.Controls.Add(intervalRow, 0, 3);
        discordLayout.Controls.Add(_notifyStateChangeCheckBox, 0, 4);
        discordLayout.Controls.Add(deviceRow, 0, 5);
        discordLayout.Controls.Add(testRow, 0, 6);
        discordTab.Controls.Add(discordLayout);

        tabControl.TabPages.Add(appsTab);
        tabControl.TabPages.Add(discordTab);

        // 3. Footer Action Bar
        var footer = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            AutoSize = true,
            ColumnCount = 5,
            RowCount = 1,
        };
        footer.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        footer.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        footer.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100f));
        footer.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        footer.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));

        var openFolderButton = new Button
        {
            Text = "設定フォルダ",
            AutoSize = true,
            Padding = new Padding(8, 5, 8, 5),
            Margin = new Padding(0, 0, 6, 0),
        };
        openFolderButton.Click += (_, _) => OpenSettingsFolder();

        var checkNowButton = new Button
        {
            Text = "今すぐチェック",
            AutoSize = true,
            Padding = new Padding(8, 5, 8, 5),
            Margin = new Padding(0, 0, 8, 0),
        };
        checkNowButton.Click += async (_, _) =>
        {
            checkNowButton.Enabled = false;
            try
            {
                await _onCheckNow();
            }
            finally
            {
                checkNowButton.Enabled = true;
            }
        };

        _saveFeedbackLabel = new Label
        {
            AutoSize = true,
            Anchor = AnchorStyles.Right,
            ForeColor = Color.FromArgb(22, 163, 74),
            Margin = new Padding(0, 7, 10, 0),
        };

        _saveButton = new Button
        {
            Text = "保存して適用",
            AutoSize = true,
            Padding = new Padding(14, 6, 14, 6),
            BackColor = Color.FromArgb(37, 99, 235),
            ForeColor = Color.White,
            FlatStyle = FlatStyle.Flat,
            Margin = new Padding(0, 0, 8, 0),
        };
        _saveButton.FlatAppearance.BorderSize = 0;
        _saveButton.Click += async (_, _) => await SaveSettingsAsync();

        var hideButton = new Button
        {
            Text = "トレイにしまう",
            AutoSize = true,
            Padding = new Padding(12, 6, 12, 6),
        };
        hideButton.Click += (_, _) => Hide();

        footer.Controls.Add(openFolderButton, 0, 0);
        footer.Controls.Add(checkNowButton, 1, 0);
        footer.Controls.Add(_saveFeedbackLabel, 2, 0);
        footer.Controls.Add(_saveButton, 3, 0);
        footer.Controls.Add(hideButton, 4, 0);

        root.Controls.Add(_statusCard, 0, 0);
        root.Controls.Add(tabControl, 0, 1);
        root.Controls.Add(footer, 0, 2);

        Controls.Add(root);

        LoadSettingsIntoControls(initialSettings);
        UpdateSnapshot(initialSnapshot);
    }

    public void LoadSettingsIntoControls(AppSettings settings)
    {
        var normalized = settings.CloneNormalized();

        _currentSleepEnabled = normalized.SleepPreventionEnabled;
        _currentDiscordEnabled = normalized.DiscordWebhookEnabled;

        _processListBox.BeginUpdate();
        try
        {
            _processListBox.Items.Clear();
            foreach (var proc in normalized.TargetProcesses)
            {
                _processListBox.Items.Add(proc);
            }
        }
        finally
        {
            _processListBox.EndUpdate();
        }

        _preventDisplayCheckBox.Checked = normalized.PreventDisplaySleep;
        _pollIntervalNumeric.Value = normalized.PollIntervalSeconds;
        _startWithWindowsCheckBox.Checked = normalized.StartWithWindows;
        _startMinimizedCheckBox.Checked = normalized.StartMinimized;

        _webhookUrlTextBox.Text = normalized.DiscordWebhookUrl;
        _discordIntervalNumeric.Value = normalized.DiscordIntervalMinutes;
        _notifyStateChangeCheckBox.Checked = normalized.NotifyOnStateChange;
        _deviceNameTextBox.Text = normalized.DeviceName;

        UpdateToggleButtonVisuals();
    }

    public void UpdateSnapshot(MonitorSnapshot snapshot)
    {
        if (InvokeRequired)
        {
            BeginInvoke(() => UpdateSnapshot(snapshot));
            return;
        }

        _currentSleepEnabled = snapshot.SleepPreventionEnabled;
        _currentDiscordEnabled = snapshot.DiscordWebhookEnabled;
        UpdateToggleButtonVisuals();

        switch (snapshot.State)
        {
            case AwakeState.PreventingSleep:
                _statusCard.BackColor = Color.FromArgb(240, 253, 244);
                _statusTitleLabel.Text = "🐕 スリープ防止中";
                _statusTitleLabel.ForeColor = Color.FromArgb(21, 128, 61);
                var apps = string.Join(", ", snapshot.MatchedProcesses);
                var duration = DiscordWebhookNotifier.FormatDuration(snapshot.ActiveDuration);
                var mode = snapshot.PreventDisplaySleep ? "システム＋画面" : "システムのみ";
                _statusDetailLabel.Text = $"検出中: {apps}   |   連続防止: {duration}   |   モード: {mode}";
                break;

            case AwakeState.Idle:
                _statusCard.BackColor = Color.FromArgb(239, 246, 255);
                _statusTitleLabel.Text = "👀 待機中（対象アプリを監視しています）";
                _statusTitleLabel.ForeColor = Color.FromArgb(29, 78, 216);
                _statusDetailLabel.Text = _processListBox.Items.Count == 0
                    ? "監視対象アプリがまだ登録されていません。下のリストからアプリを追加してください。"
                    : "現在、監視対象アプリは起動していません（通常の省電力設定で動作中）。";
                break;

            default:
                _statusCard.BackColor = Color.FromArgb(241, 245, 249);
                _statusTitleLabel.Text = "💤 スリープ防止オフ（一時停止中）";
                _statusTitleLabel.ForeColor = Color.FromArgb(71, 85, 105);
                _statusDetailLabel.Text = "スリープ防止機能は現在オフになっています。必要なときにオンへ切り替えられます。";
                break;
        }

        if (!string.IsNullOrWhiteSpace(snapshot.LastNotificationError))
        {
            _webhookStatusLabel.ForeColor = Color.FromArgb(185, 28, 28);
            _webhookStatusLabel.Text = $"Discord 通知エラー: {snapshot.LastNotificationError}";
        }
        else if (!snapshot.DiscordWebhookEnabled)
        {
            _webhookStatusLabel.ForeColor = Color.FromArgb(100, 116, 139);
            _webhookStatusLabel.Text = "Discord 通知: オフ（途中停止中）";
        }
        else if (!snapshot.IsWebhookConfigured)
        {
            _webhookStatusLabel.ForeColor = Color.FromArgb(146, 64, 14);
            _webhookStatusLabel.Text = "Discord 通知: Webhook URL が未設定です（Discord タブから設定できます）";
        }
        else
        {
            _webhookStatusLabel.ForeColor = Color.FromArgb(51, 65, 85);
            var lastSent = snapshot.LastNotificationSentAtUtc.HasValue
                ? snapshot.LastNotificationSentAtUtc.Value.ToLocalTime().ToString("HH:mm:ss")
                : "なし";
            var nextSend = snapshot.NextNotificationAtUtc.HasValue
                ? snapshot.NextNotificationAtUtc.Value.ToLocalTime().ToString("HH:mm:ss")
                : "対象アプリ起動時に予定";
            _webhookStatusLabel.Text = $"Discord 通知: オン   |   最終送信: {lastSent}   |   次回定期通知: {nextSend}";
        }

        _statusCard.Invalidate();
    }

    protected override void OnFormClosing(FormClosingEventArgs e)
    {
        if (!AllowExit && e.CloseReason == CloseReason.UserClosing)
        {
            e.Cancel = true;
            Hide();
            return;
        }

        base.OnFormClosing(e);
    }

    private AppSettings CollectSettingsFromControls()
    {
        var targets = new List<string>();
        foreach (var item in _processListBox.Items)
        {
            if (item is string text && !string.IsNullOrWhiteSpace(text))
            {
                targets.Add(text);
            }
        }

        return new AppSettings
        {
            TargetProcesses = targets,
            SleepPreventionEnabled = _currentSleepEnabled,
            PreventDisplaySleep = _preventDisplayCheckBox.Checked,
            PollIntervalSeconds = (int)_pollIntervalNumeric.Value,
            DiscordWebhookEnabled = _currentDiscordEnabled,
            DiscordWebhookUrl = _webhookUrlTextBox.Text.Trim(),
            DiscordIntervalMinutes = (int)_discordIntervalNumeric.Value,
            NotifyOnStateChange = _notifyStateChangeCheckBox.Checked,
            DeviceName = _deviceNameTextBox.Text.Trim(),
            StartWithWindows = _startWithWindowsCheckBox.Checked,
            StartMinimized = _startMinimizedCheckBox.Checked,
        }.CloneNormalized();
    }

    private async Task SaveSettingsAsync()
    {
        var settings = CollectSettingsFromControls();

        if (!string.IsNullOrWhiteSpace(settings.DiscordWebhookUrl))
        {
            using var validator = new DiscordWebhookNotifier();
            if (!validator.IsValidWebhookUrl(settings.DiscordWebhookUrl))
            {
                MessageBox.Show(
                    this,
                    "入力された Discord Webhook URL の形式が正しくありません。\nhttps://discord.com/api/webhooks/... の形式で入力してください。",
                    "AwakeDog",
                    MessageBoxButtons.OK,
                    MessageBoxIcon.Warning);
                return;
            }
        }

        _saveButton.Enabled = false;
        _saveFeedbackLabel.Text = "保存中...";
        _saveFeedbackLabel.ForeColor = Color.FromArgb(71, 85, 105);

        try
        {
            var persisted = await _onSaveSettings(settings);
            LoadSettingsIntoControls(persisted);
            _saveFeedbackLabel.ForeColor = Color.FromArgb(22, 163, 74);
            _saveFeedbackLabel.Text = $"保存しました ({DateTime.Now:HH:mm:ss})";
        }
        catch (Exception ex)
        {
            _saveFeedbackLabel.ForeColor = Color.FromArgb(185, 28, 28);
            _saveFeedbackLabel.Text = "保存に失敗しました";
            MessageBox.Show(
                this,
                $"設定の保存中にエラーが発生しました:\n{ex.Message}",
                "AwakeDog",
                MessageBoxButtons.OK,
                MessageBoxIcon.Error);
        }
        finally
        {
            _saveButton.Enabled = true;
        }
    }

    private async Task ToggleSleepAsync()
    {
        _sleepToggleButton.Enabled = false;
        try
        {
            await _onToggleSleepPrevention(!_currentSleepEnabled);
        }
        finally
        {
            _sleepToggleButton.Enabled = true;
        }
    }

    private async Task ToggleDiscordAsync()
    {
        _discordToggleButton.Enabled = false;
        try
        {
            await _onToggleDiscordWebhook(!_currentDiscordEnabled);
        }
        finally
        {
            _discordToggleButton.Enabled = true;
        }
    }

    private async Task SendTestNotificationAsync()
    {
        _testWebhookButton.Enabled = false;
        _testResultLabel.ForeColor = Color.FromArgb(71, 85, 105);
        _testResultLabel.Text = "送信中...";

        try
        {
            var result = await _onSendTestNotification(
                _webhookUrlTextBox.Text.Trim(),
                _deviceNameTextBox.Text.Trim());

            if (result.Success)
            {
                _testResultLabel.ForeColor = Color.FromArgb(22, 163, 74);
                _testResultLabel.Text = $"送信成功 ({DateTime.Now:HH:mm:ss})";
            }
            else
            {
                _testResultLabel.ForeColor = Color.FromArgb(185, 28, 28);
                _testResultLabel.Text = result.ErrorMessage ?? "送信に失敗しました。";
            }
        }
        finally
        {
            _testWebhookButton.Enabled = true;
        }
    }

    private void AddManualProcess()
    {
        var formatted = ProcessNameMatcher.FormatDisplayName(_processInputBox.Text);
        if (formatted.Length == 0)
        {
            return;
        }

        AddProcessIfMissing(formatted);
        _processInputBox.Clear();
        _processInputBox.Focus();
    }

    private void OpenProcessPicker()
    {
        var existing = _processListBox.Items.Cast<string>().ToList();
        using var dialog = new ProcessPickerDialog(_processScanner, existing);
        if (dialog.ShowDialog(this) != DialogResult.OK)
        {
            return;
        }

        foreach (var name in dialog.SelectedProcessNames)
        {
            AddProcessIfMissing(name);
        }
    }

    private void AddProcessIfMissing(string processName)
    {
        var key = ProcessNameMatcher.NormalizeKey(processName);
        if (key.Length == 0)
        {
            return;
        }

        foreach (var existing in _processListBox.Items.Cast<string>())
        {
            if (string.Equals(ProcessNameMatcher.NormalizeKey(existing), key, StringComparison.OrdinalIgnoreCase))
            {
                return;
            }
        }

        _processListBox.Items.Add(ProcessNameMatcher.FormatDisplayName(processName));
    }

    private void RemoveSelectedProcesses()
    {
        if (_processListBox.SelectedIndices.Count == 0)
        {
            return;
        }

        var indices = _processListBox.SelectedIndices.Cast<int>().OrderByDescending(i => i).ToList();
        foreach (var index in indices)
        {
            _processListBox.Items.RemoveAt(index);
        }
    }

    private void OpenSettingsFolder()
    {
        try
        {
            var directory = Path.GetDirectoryName(_settingsFilePath);
            if (!string.IsNullOrWhiteSpace(directory))
            {
                Directory.CreateDirectory(directory);
                Process.Start(new ProcessStartInfo
                {
                    FileName = directory,
                    UseShellExecute = true,
                });
            }
        }
        catch (Exception ex)
        {
            MessageBox.Show(
                this,
                $"設定フォルダを開けませんでした: {ex.Message}",
                "AwakeDog",
                MessageBoxButtons.OK,
                MessageBoxIcon.Warning);
        }
    }

    private void UpdateToggleButtonVisuals()
    {
        if (_currentSleepEnabled)
        {
            _sleepToggleButton.Text = "● スリープ防止: ON（クリックでオフ）";
            _sleepToggleButton.BackColor = Color.FromArgb(22, 163, 74);
            _sleepToggleButton.ForeColor = Color.White;
        }
        else
        {
            _sleepToggleButton.Text = "○ スリープ防止: OFF（クリックでオン）";
            _sleepToggleButton.BackColor = Color.FromArgb(100, 116, 139);
            _sleepToggleButton.ForeColor = Color.White;
        }

        if (_currentDiscordEnabled)
        {
            _discordToggleButton.Text = "● Discord 通知: ON（クリックでオフ）";
            _discordToggleButton.BackColor = Color.FromArgb(88, 101, 242);
            _discordToggleButton.ForeColor = Color.White;
        }
        else
        {
            _discordToggleButton.Text = "○ Discord 通知: OFF（クリックでオン）";
            _discordToggleButton.BackColor = Color.FromArgb(100, 116, 139);
            _discordToggleButton.ForeColor = Color.White;
        }
    }

    private static Button CreateToggleButton()
    {
        var button = new Button
        {
            AutoSize = true,
            FlatStyle = FlatStyle.Flat,
            Padding = new Padding(10, 5, 10, 5),
            Margin = new Padding(0, 0, 10, 4),
            Cursor = Cursors.Hand,
            Font = new Font("Yu Gothic UI", 9f, FontStyle.Bold),
        };
        button.FlatAppearance.BorderSize = 0;
        return button;
    }

    private static void DrawCardBorder(object? sender, PaintEventArgs e)
    {
        if (sender is not Control control)
        {
            return;
        }

        using var pen = new Pen(Color.FromArgb(203, 213, 225));
        e.Graphics.DrawRectangle(pen, 0, 0, control.Width - 1, control.Height - 1);
    }
}
