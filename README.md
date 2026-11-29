# 🐕 AwakeDog

**AwakeDog** は、指定したアプリケーションが起動している間だけ Windows PC のスリープを防止し、稼働状況を Discord Webhook へ定期通知する **超軽量ネイティブ Windows 常駐ユーティリティ（Rust + Win32 API）** です。

外部ランタイム（.NET / WebView2 / Electron など）を一切必要とせず、単一の軽量 `.exe`（約 500KB 前後）で低メモリに常駐します。

## 主な機能

- **特定アプリの起動中だけスリープ防止**
  - 登録したプロセス（例: `blender.exe`, `obs64.exe`, `ffmpeg.exe` など）のいずれかが動作している間だけ、Win32 API (`SetThreadExecutionState`) でスリープを防止します。
  - 対象アプリがすべて終了すると、自動的に通常のスリープ設定へ戻ります。
  - **「実行中から選択...」** ダイアログで現在起動しているアプリを一覧検索して簡単に登録できます。
  - オプションで **ディスプレイの消灯防止（画面オン維持）** も選択できます。
- **超軽量ネイティブ・タスクトレイ常駐**
  - Rust + Win32 API (`Shell_NotifyIconW`, `WinHTTP`, `CreateToolhelp32Snapshot`) のみで構成。追加ランタイム不要で即起動・省メモリです。
  - アイコンの色と表情で状態（緑: スリープ防止中 / 青: 監視待機中 / グレー: オフ）が一目で分かります。
  - `explorer.exe` 再起動時のトレイアイコン自動復帰、多重起動防止、Windows 自動起動（スタートアップ登録）に対応しています。
- **Discord Webhook 定期通知（対象アプリ起動中のみ）**
  - 監視対象アプリが動作中（スリープ防止中）の間、指定した間隔（分単位）ごとに PC 名・検出アプリ・連続防止時間を Discord へ Embed 形式で通知します（Windows 標準の WinHTTP を使用）。
  - スリープ防止の開始・終了時通知（オン／オフ可）や、設定画面からのテスト送信にも対応しています。
- **いつでも途中でオン／オフ切り替え**
  - **スリープ防止機能** と **Discord 通知機能** を、タスクトレイの右クリックメニューまたは設定画面の上部ボタンから、それぞれ独立してワンクリックでオン／オフできます。
  - スリープ防止をオフにすると即座に `SetThreadExecutionState` を解除します。

## 使い方

### 1. 実行ファイルの入手（またはビルド）

- **GitHub Actions / Releases からダウンロード**: 単一ファイル `AwakeDog.exe` をダウンロードしてそのまま起動できます（追加インストール不要）。
- **ローカルでビルドする場合**（要 Rust ツールチェーン）:
  ```powershell
  cargo test
  cargo build --release
  ```
  `target/release/AwakeDog.exe` が生成されます。

### 2. 初期設定

1. `AwakeDog.exe` を起動します（初回起動時は設定画面が開きます）。
2. **「監視対象アプリ・スリープ設定」** で、スリープを防ぎたいアプリを手入力または **「実行中から選択...」** から追加します。
3. **「Discord Webhook 通知設定」** で Discord の Webhook URL と通知間隔（デフォルト 30 分）を入力し、**「テスト通知を送信」** で疎通確認します。
4. **「保存して適用」** をクリックし、ウィンドウを閉じる（または「トレイにしまう」）とタスクトレイで常駐監視が始まります。

### 3. 途中でのオン／オフ操作

タスクトレイの AwakeDog アイコンを右クリックすると、いつでも以下の操作が可能です：

- `✓ スリープ防止を有効にする` — オフにするとスリープ防止と定期通知を即座に一時停止します。
- `✓ Discord 通知を有効にする` — スリープ防止は維持したまま、Discord への送信だけを途中で止められます。
- `設定・ステータスを開く...` — 現在の検出アプリ・連続防止時間・次回通知予定を確認できます。
- `終了` — スリープ防止状態を確実に解除して AwakeDog を終了します。

## 設定ファイルの保存先

```text
%APPDATA%\AwakeDog\settings.json
```

## プロジェクト構成

```text
Cargo.toml               # 最小依存・サイズ最適化リリース設定
awakedog.manifest        # Common Controls v6 / PerMonitorV2 DPI マニフェスト
build.rs                 # MSVC 向けマニフェスト埋め込み
src/
├── main.rs              # エントリポイント（多重起動防止 Mutex / Event）
├── core/                # クロスプラットフォームでテスト可能なコアロジック
│   ├── matcher.rs       # プロセス名正規化・照合
│   ├── settings.rs      # 設定モデル・アトミック JSON 永続化
│   ├── discord.rs       # Discord Webhook URL 検証・Embed JSON 生成
│   ├── coordinator.rs   # 監視・スリープ防止・定期通知ステートマシン
│   └── time_fmt.rs      # UTC ISO-8601 / ローカル時刻 / 日本語経過時間整形
└── platform/            # Windows ネイティブ Win32 実装
    ├── sleep.rs         # 専用スレッド上の SetThreadExecutionState 制御
    ├── process.rs       # ToolHelp32 + EnumWindows によるプロセス収集
    ├── winhttp.rs       # WinHTTP による Discord Webhook HTTPS POST
    ├── startup.rs       # HKCU Run レジストリ自動起動管理
    ├── icon.rs          # アンチエイリアス済み状態別犬アイコン生成
    ├── picker.rs        # 実行中アプリ選択ダイアログ
    ├── settings_ui.rs   # ネイティブ Win32 設定・ライブステータス画面
    └── tray.rs          # トレイ常駐・右クリックメニュー・非同期ワーカー
```

## ライセンス

[MIT License](LICENSE)
