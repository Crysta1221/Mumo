# Mumo へのコントリビュート

不具合の報告、翻訳の修正、機能の提案や実装を歓迎します。開発環境とディレクトリ構成は [README の開発ガイド](README.md#開発ガイド) を参照してください。

## Issue で報告・提案する

不具合の報告には、OS と Mumo のバージョン、再現手順、期待した結果、実際の結果を書いてください。翻訳の誤りを報告するときは、表示言語、画面名、現在の文言、修正案があると該当箇所を特定しやすくなります。

機能を提案するときは、どんな場面で何をしたいかを説明してください。

ログやスクリーンショットを公開する前に、API キー、認証トークン、個人情報、非公開の原文や訳文を取り除いてください。

**AI プロバイダーや読み上げエンジン・プリセットの追加には、実装前に [追加用の Issue](.github/ISSUE_TEMPLATE/03-provider.yml) が必要です。** 外部 API・ローカル等を問わず、VOICEVOX 互換など、既存方式のプリセットだけを追加する場合も対象です。Issue には公式の API 仕様やドキュメントと追加理由を書き、PR 本文からリンクしてください。

## 開発手順

- [画面の翻訳を追加・修正する](docs/development/localization.md)
- [読み上げエンジンを追加する](docs/development/speech-engines.md)
- [AI プロバイダーを追加する](docs/development/ai-providers.md)
- [モジュールとテストの配置](docs/development/testing.md)

## 画面を変更する

[デザイン規約](docs/DESIGN.md) に従い、テーマの色と[共通コンポーネント](crates/mumo-ui/src/components/)を使ってください。主な動作確認環境は Windows 11 です。

設定画面の入力エラーや保存の失敗は `SettingsView::error` で通知します。接続テストや保存の実行中は、対象の入力欄と操作ボタンを無効にします。処理が成功した場合も失敗した場合も、完了後に再び操作できるようにしてください。

## プルリクエストを送る前に

アプリを変更した場合は、リポジトリのルートで次のコマンドを実行してください。

```sh
cargo test --locked --workspace
cargo build --locked -p mumo-app
cargo clippy --locked --workspace --all-targets -- -D warnings
```

画面や翻訳を変更した場合は、`cargo run --locked -p mumo-app` で起動して表示と操作を確認してください。

コミットの件名は `<gitmoji> <type>: <description>` の形式にします。PR の本文には変更の目的、確認した環境と結果、未確認の項目を書いてください。関連する Issue があればリンクを添えてください。

AI が生成したコードも受け付けています。提出するコードは PR の作成者が内容と動作を確認し、責任を負ってください。AI を使って大量の Issue や PR を作成するのは控えてください。プロジェクトと無関係な投稿はクローズします。
