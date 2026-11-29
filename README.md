# 🐕 AwakeDog

**AwakeDog** は、指定したアプリケーションが起動している間だけ Windows PC のスリープを防止し、稼働状況を Discord Webhook へ定期通知する Windows 向けタスクトレイ常駐ユーティリティです。

## 主な機能

- **特定アプリの起動中だけスリープ防止**
  - 登録したプロセス（例: `blender.exe`, `obs64.exe`, `ffmpeg.exe` など）のいずれかが動作している間だけ、Windows API (`SetThreadExecutionState`) でスリープを防止します。
  - 対象アプリがすべて終了すると、自動的に通常のスリープ設定へ戻ります。
  - 「実行中のアプリから選択...」ダイアログから、現在起動しているアプリを一覧検索して簡単に登録できます。
  - オプションで **ディスプレイの消灯防止（画面オン維持）** も選択できます。
- **タスクトレイ常駐 & 自動起動**
  - ウィンドウを閉じてもタスクトレイに常駐し続けます。
  - アイコンの色と表情で現在の状態（緑: スリープ防止中 / 青: 監視待機中 / グレー: オフ）が一目で分かります。
  - Windows 起動時の自動常駐（スタートアップ登録）と多重起動防止に対応しています。
- **Discord Webhook 定期通知（対象アプリ起動中のみ）**
  - 監視対象アプリが起動中（スリープ防止中）の間、設定した間隔（分単位）ごとに PC 名・検出中のアプリ・連続防止時間を Discord へ Embed 形式で通知します。
  - スリープ防止の開始時・終了時の通知（任意でオン／オフ切替可能）および、設定画面からのテスト送信にも対応しています。
- **いつでも途中でオン／オフ切り替え**
  - **スリープ防止機能** と **Discord 通知機能** を、タスクトレイの右クリックメニューまたは設定画面の上部ボタンから、それぞれ独立してワンクリックでオン／オフできます。
  - スリープ防止をオフにすると即座に Windows のスリープ防止状態を解除します。

## 使い方

### 1. 実行ファイルの入手（またはビルド）

- **GitHub Actions / Releases からダウンロード**: `AwakeDog.exe`（.NET ランタイム同梱の単一実行ファイル）をダウンロードしてそのまま起動できます。
- **ローカルでビルドする場合**（要 .NET 8 SDK）:
  ```powershell
  dotnet test AwakeDog.sln -c Release
  dotnet publish src/AwakeDog/AwakeDog.csproj -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -o publish/win-x64
  ```
  `publish/win-x64/AwakeDog.exe` が生成されます。

### 2. 初期設定

1. `AwakeDog.exe` を起動します（初回起動時は設定画面が開きます）。
2. **「監視アプリ・スリープ設定」** タブで、スリープを防ぎたいアプリを手入力または **「実行中のアプリから選択...」** から追加します。
3. **「Discord Webhook 通知」** タブで Discord サーバーの Webhook URL と通知間隔（デフォルト 30 分）を入力し、**「テスト通知を送信」** で疎通確認します。
4. **「保存して適用」** をクリックし、ウィンドウを閉じる（または「トレイにしまう」）とタスクトレイで常駐監視が始まります。

### 3. 途中でのオン／オフ操作

タスクトレイの AwakeDog アイコンを右クリックすると、いつでも以下の操作が可能です：

- `✓ スリープ防止を有効にする` — オフにするとスリープ防止と定期通知を即座に一時停止します。
- `✓ Discord 通知を有効にする` — スリープ防止は維持したまま、Discord への送信だけを途中で止められます。
- `設定・ステータスを開く...` — 現在の検出アプリ・連続防止時間・次回通知予定を確認できます。
- `終了` — スリープ防止状態を確実に解除して AwakeDog を終了します。

## 設定ファイルの保存先

設定は以下の JSON ファイルに保存されます：

```text
%APPDATA%\AwakeDog\settings.json
```

## プロジェクト構成

```text
AwakeDog.sln
├── src/
│   ├── AwakeDog.Core/     # プロセス照合・状態管理・設定永続化・Discord Webhook 送信ロジック
│   └── AwakeDog/          # Windows Forms トレイ常駐 UI・Win32 API 連携
├── tests/
│   └── AwakeDog.Tests/    # xUnit によるユニットテスト
└── .github/workflows/
    └── build.yml          # Windows 向けテスト・単一 .exe ビルド・Release 自動化
```

## ライセンス

[MIT License](LICENSE)
