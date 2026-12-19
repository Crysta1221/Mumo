# Mumo

![Mumo](assets/branding/readme-translation.png)

Mumo は、翻訳・会話・語学学習・画面キャプチャ翻訳など多機能な翻訳アプリを目指して作られたソフトウェアです。お手持ちのAPIキーやローカルモデルを通して利用できます。

## 主な機能

- **翻訳・会話・学習モード**: 用途に合わせて切り替えられ、添削カードやクイズ、文体スタイル・用語集のカスタマイズに対応
- **スナップショット翻訳**: 画面上の範囲を選んで文字認識（OCR）し、訳文をそのまま重ねて表示（高精度な背景補完にも対応）
- **PDF 翻訳**: PDF のページ表示・翻訳・テキスト編集・書き出しに対応
- **柔軟なプロバイダー対応**: OpenAI / Anthropic / Gemini / Groq / xAI / Ollama / LM Studio / カスタムゲートウェイに対応
- **外観と音声**: ライト・ダーク・6 種のテーマプリセット、カスタムテーマ、音声読み上げに対応

## インストールと使い方

1. [GitHub Releases](https://github.com/Crysta1221/mumo/releases/latest) から `Mumo_<version>_x64-setup.exe` をダウンロードして実行します。
2. 初回起動時のオンボーディングで外観と AI プロバイダーを設定すると、すぐ使い始められます。
3. 新しいバージョンが公開されると、設定の **「このアプリについて」** からアップデートができます。

> [!WARNING]
> 本アプリケーションはコード署名を行っていないため、Windows Defender などのセキュリティソフトによりブロックされる場合があります。必要に応じて除外設定を行ったうえでご利用ください。

## 開発ガイド

本プロジェクトでは、ツールチェーンに`rust-lld`を使用しています。主なコマンドは以下の通りです。

```powershell
# 変更を監視して自動ビルド・再起動
cargo dev

# 単発起動 / テスト / Lint
cargo run --locked -p mumo-app
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings

# Windows x64 インストーラーのビルド（出力先: installer/output/）
cargo xtask package
```

### ディレクトリ構成

| パス | 内容 |
| --- | --- |
| `crates/mumo-app/` | ウィンドウ、トレイ、単一インスタンス管理、キャプチャ HUD |
| `crates/mumo-ui/` | GPUI 画面（ワークスペース、設定、オンボーディング、PDF、共通部品） |
| `crates/mumo-ui/locales/` | UI 翻訳カタログ（各言語フォルダの `locale.json` で表示名を定義） |
| `crates/mumo-core/` | 設定・履歴保存、AI プロバイダー、ハーネス、PDF/OCR、音声、テーマ、アップデーター |
| `crates/xtask/` | 開発時のファイル監視、ビルド、インストーラーの作成 |
| `installer/` | Windows 向け WiX 4 / WPF インストーラー（詳細は [`installer/README.md`](installer/README.md)） |

Rust のファイル構成は[モジュールとテストの配置](docs/development/testing.md)を参照してください。

デザイン規約・トークンは [`docs/DESIGN.md`](docs/DESIGN.md) にあります。

### 表示言語の追加・名前の変更

`crates/mumo-ui/locales/<言語コード>/` に JSON カタログを配置すると、ビルド時に自動検出され設定の **「一般 → 表示言語」** に追加されます。各言語フォルダ直下の `locale.json`（例: `{"name": "日本語"}` / `{"name": "English"}`）で、UI 上に表示される言語名を自由に設定できます。

## コントリビュート

不具合報告や機能追加の Issue・Pull Request を歓迎します。AI が生成したコードによるコントリビューションも受け付けますが、提出したコードに対する責任は PR の作成者が負うものとします。<br> なお、AI を用いた大量の Issue・PR の作成は控えてください。プロジェクトと無関係なものはクローズします。<br> 詳しくは [コントリビューションガイド](CONTRIBUTING.md)をご覧ください。

## プライバシーポリシー

本アプリケーションをご利用される前に、以下のプライバシーポリシーをご確認ください。<br> [プライバシーポリシー](PRIVACY.md)

## ライセンス

本アプリケーションは MIT License のもとで公開されています。
