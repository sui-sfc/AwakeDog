using AwakeDog.Core.Models;
using AwakeDog.Core.Services;
using AwakeDog.Core.Utilities;

namespace AwakeDog.UI;

public sealed class ProcessPickerDialog : Form
{
    private readonly IProcessScanner _processScanner;
    private readonly HashSet<string> _alreadyConfiguredKeys;
    private readonly TextBox _searchBox;
    private readonly ListView _listView;
    private readonly Label _countLabel;

    private IReadOnlyList<RunningProcessInfo> _allProcesses = Array.Empty<RunningProcessInfo>();
    private readonly HashSet<string> _selectedDisplayNames = new(StringComparer.OrdinalIgnoreCase);

    public IReadOnlyList<string> SelectedProcessNames =>
        _selectedDisplayNames.OrderBy(n => n, StringComparer.OrdinalIgnoreCase).ToList();

    public ProcessPickerDialog(IProcessScanner processScanner, IEnumerable<string> alreadyConfigured)
    {
        _processScanner = processScanner ?? throw new ArgumentNullException(nameof(processScanner));
        _alreadyConfiguredKeys = new HashSet<string>(
            alreadyConfigured.Select(ProcessNameMatcher.NormalizeKey).Where(k => k.Length > 0),
            StringComparer.OrdinalIgnoreCase);

        Text = "実行中のアプリから選択";
        StartPosition = FormStartPosition.CenterParent;
        Size = new Size(640, 480);
        MinimumSize = new Size(500, 380);
        ShowInTaskbar = false;
        MinimizeBox = false;
        MaximizeBox = false;
        Padding = new Padding(12);

        var root = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            ColumnCount = 1,
            RowCount = 4,
        };
        root.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        root.RowStyles.Add(new RowStyle(SizeType.AutoSize));
        root.RowStyles.Add(new RowStyle(SizeType.Percent, 100f));
        root.RowStyles.Add(new RowStyle(SizeType.AutoSize));

        var hintLabel = new Label
        {
            Text = "監視対象に追加したいアプリにチェックを入れてください（ウィンドウを持つアプリを上位に表示しています）。",
            AutoSize = true,
            Dock = DockStyle.Fill,
            Margin = new Padding(0, 0, 0, 8),
            ForeColor = Color.FromArgb(71, 85, 105),
        };

        var searchPanel = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            ColumnCount = 2,
            RowCount = 1,
            AutoSize = true,
            Margin = new Padding(0, 0, 0, 8),
        };
        searchPanel.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100f));
        searchPanel.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));

        _searchBox = new TextBox
        {
            Dock = DockStyle.Fill,
            PlaceholderText = "アプリ名やウィンドウタイトルで絞り込み...",
            Margin = new Padding(0, 0, 8, 0),
        };
        _searchBox.TextChanged += (_, _) => PopulateList();

        var refreshButton = new Button
        {
            Text = "最新の情報に更新",
            AutoSize = true,
            Padding = new Padding(8, 3, 8, 3),
        };
        refreshButton.Click += (_, _) => LoadProcesses();

        searchPanel.Controls.Add(_searchBox, 0, 0);
        searchPanel.Controls.Add(refreshButton, 1, 0);

        _listView = new ListView
        {
            Dock = DockStyle.Fill,
            View = View.Details,
            CheckBoxes = true,
            FullRowSelect = true,
            GridLines = true,
            HideSelection = false,
            Margin = new Padding(0, 0, 0, 8),
        };
        _listView.Columns.Add("プロセス名", 210);
        _listView.Columns.Add("ウィンドウタイトル", 360);
        _listView.ItemChecked += OnItemChecked;

        var bottomPanel = new TableLayoutPanel
        {
            Dock = DockStyle.Fill,
            ColumnCount = 3,
            RowCount = 1,
            AutoSize = true,
        };
        bottomPanel.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100f));
        bottomPanel.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        bottomPanel.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));

        _countLabel = new Label
        {
            Text = "選択中: 0 件",
            AutoSize = true,
            Anchor = AnchorStyles.Left,
            ForeColor = Color.FromArgb(51, 65, 85),
        };

        var okButton = new Button
        {
            Text = "選択したアプリを追加",
            DialogResult = DialogResult.OK,
            AutoSize = true,
            Padding = new Padding(12, 5, 12, 5),
            BackColor = Color.FromArgb(37, 99, 235),
            ForeColor = Color.White,
            FlatStyle = FlatStyle.Flat,
            Margin = new Padding(0, 0, 8, 0),
        };
        okButton.FlatAppearance.BorderSize = 0;

        var cancelButton = new Button
        {
            Text = "キャンセル",
            DialogResult = DialogResult.Cancel,
            AutoSize = true,
            Padding = new Padding(12, 5, 12, 5),
        };

        bottomPanel.Controls.Add(_countLabel, 0, 0);
        bottomPanel.Controls.Add(okButton, 1, 0);
        bottomPanel.Controls.Add(cancelButton, 2, 0);

        root.Controls.Add(hintLabel, 0, 0);
        root.Controls.Add(searchPanel, 0, 1);
        root.Controls.Add(_listView, 0, 2);
        root.Controls.Add(bottomPanel, 0, 3);

        Controls.Add(root);
        AcceptButton = okButton;
        CancelButton = cancelButton;

        LoadProcesses();
    }

    private void LoadProcesses()
    {
        _allProcesses = _processScanner.GetRunningProcesses();
        PopulateList();
    }

    private void PopulateList()
    {
        var filter = _searchBox.Text.Trim();
        _listView.ItemChecked -= OnItemChecked;
        _listView.BeginUpdate();
        try
        {
            _listView.Items.Clear();

            foreach (var proc in _allProcesses)
            {
                if (filter.Length > 0
                    && !proc.DisplayName.Contains(filter, StringComparison.OrdinalIgnoreCase)
                    && (proc.WindowTitle is null || !proc.WindowTitle.Contains(filter, StringComparison.OrdinalIgnoreCase)))
                {
                    continue;
                }

                var key = ProcessNameMatcher.NormalizeKey(proc.DisplayName);
                var alreadyAdded = _alreadyConfiguredKeys.Contains(key);
                var titleText = string.IsNullOrWhiteSpace(proc.WindowTitle)
                    ? (alreadyAdded ? "(登録済み)" : string.Empty)
                    : (alreadyAdded ? $"{proc.WindowTitle}  [登録済み]" : proc.WindowTitle);

                var item = new ListViewItem(proc.DisplayName)
                {
                    Tag = proc.DisplayName,
                    Checked = _selectedDisplayNames.Contains(proc.DisplayName),
                };
                item.SubItems.Add(titleText);

                if (alreadyAdded)
                {
                    item.ForeColor = Color.FromArgb(100, 116, 139);
                }

                _listView.Items.Add(item);
            }
        }
        finally
        {
            _listView.EndUpdate();
            _listView.ItemChecked += OnItemChecked;
            UpdateCountLabel();
        }
    }

    private void OnItemChecked(object? sender, ItemCheckedEventArgs e)
    {
        if (e.Item.Tag is not string displayName)
        {
            return;
        }

        if (e.Item.Checked)
        {
            _selectedDisplayNames.Add(displayName);
        }
        else
        {
            _selectedDisplayNames.Remove(displayName);
        }

        UpdateCountLabel();
    }

    private void UpdateCountLabel()
    {
        _countLabel.Text = $"選択中: {_selectedDisplayNames.Count} 件";
    }
}
