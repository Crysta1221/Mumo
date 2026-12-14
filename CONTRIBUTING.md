# Mumo へのコントリビュート

不具合の報告、翻訳の修正、機能の提案や実装を歓迎します。開発環境とディレクトリ構成は [README の開発ガイド](README.md#開発ガイド) を参照してください。

## Issue で報告・提案する

不具合の報告には、OS と Mumo のバージョン、再現手順、期待した結果、実際の結果を書いてください。翻訳の誤りを報告するときは、表示言語、画面名、現在の文言、修正案があると該当箇所を特定しやすくなります。

機能を提案するときは、どんな場面で何をしたいかを説明してください。

ログやスクリーンショットを公開する前に、API キー、認証トークン、個人情報、非公開の原文や訳文を取り除いてください。

## 画面の翻訳を追加・修正する

画面の文言は [locales](crates/mumo-ui/locales/) に言語別に保存しています。文言を修正するときは、対象言語の JSON ファイルで該当するキーの値を編集してください。

### 表示言語を追加する

1. `crates/mumo-ui/locales/<言語コード>/` を作り、直下の `locale.json` に言語名を記入します。英語の場合は `{"name": "English"}` です。
2. [日本語](crates/mumo-ui/locales/ja/) と同じフォルダー構成とファイル名で、翻訳する項目を追加します。ビルド時に新しい言語が自動で登録されます。
3. アプリを再ビルドし、設定の「一般」→「表示言語」で追加した言語を選びます。対象の画面を開き、文字の見切れや変数の表示を確認してください。

未翻訳の項目は日本語で表示されます。新しい表示言語を追加するときは、できるだけすべての項目を翻訳してから PR を送ってください。

日本語にないキーを他の言語に追加するとビルドに失敗します。新しい文言が必要な場合は、まず日本語にキーを追加し、Rust 側から `ui_text!` で参照してください。

### 既存の訳文を修正する例

接続先を削除したときの英語の通知を直す場合は、[日本語](crates/mumo-ui/locales/ja/settings/providers.json) で「削除しました」を検索します。同じキーを [英語](crates/mumo-ui/locales/en/settings/providers.json) で探し、右側の文言だけを変更します。

```diff
-  "delete_provider.delete_done": "Deleted \"{name}\"",
+  "delete_provider.delete_done": "Removed \"{name}\"",
```

この例では、[削除処理](crates/mumo-ui/src/settings/pages/providers/actions.rs) の `ui_fmt!` が `{name}` に接続先の名前を入れます。翻訳するときも変数名は残してください。名前のない `{}` には順番に値が入るため、個数と値の順序を保ってください。

設定に保存する値、モデル ID、API に送る識別子、ユーザーが入力した内容は翻訳の対象外です。

## AI プロバイダーを追加する

プロバイダーの追加には事前の Issue 作成が必須です。Issue には公式の API 仕様へのリンクと、追加が必要な理由を書いてください。PR の本文にはその Issue へのリンクを添えてください。

### リクエストの前に

まず設定画面で OpenAI 互換または Anthropic 互換の接続先を選び、ベース URL と認証情報を入力します。モデル一覧を取得して翻訳できれば、個人で使うためにコードを変更する必要はありません。

- 接続先を初回設定と設定画面の一覧に載せたい場合は、プリセットを追加します。
- 認証方法やリクエストの形式が合わない場合は、どの操作で失敗したかを Issue に書き、通信処理も確認してください。

### OpenAI 互換のプリセットを追加する例

[プリセット定義](crates/mumo-ui/src/settings/pages/providers/presets.rs) の `OTHER_PRESETS` に次のような要素を追加し、配列の要素数を 1 増やします。例の名前、ID、URL は実際のサービスに合わせて置き換えてください。

```rust
ProviderPreset {
    preset_id: "example",
    name: || "Example",
    kind: ProviderKind::OpenaiCompat,
    default_url: "https://api.example.com/v1",
    default_auth_mode: AuthMode::Bearer,
    description: || ui_text!("settings.providers.example_description"),
    is_gateway: false,
},
```

1. `preset_id` には既存の接続先と重複しない ID を使います。専用の接続先は `is_gateway: false` にします。初回設定と設定画面は同じ一覧を参照します。
2. この例では Bearer 認証で API キーを必須にしています。`OpenaiCompat` と `AuthMode::Default` の組み合わせでは、[入力欄の判定](crates/mumo-ui/src/components/provider_options.rs) でキーが任意になります。
3. [日本語版](crates/mumo-ui/locales/ja/settings/providers.json) に `"example_description": "Example の API に接続します。"` を追加します。JSON のキーには `settings.providers.` を付けません。英語の説明は同じキーで英語版に追加します。
4. 設定の検索でサービス名から見つけられるようにするには、[search.rs](crates/mumo-ui/src/settings/search.rs) の `provider-other` の検索語にサービス名を追加します。

### 通信処理を追加する場合

Groq は専用の [ProviderKind](crates/mumo-core/src/byok/types.rs) を持ち、通信には [OpenAI の実装](crates/mumo-core/src/byok/providers/openai.rs) を使います。同じ形式のサービスを追加する場合は、[振り分け処理](crates/mumo-core/src/byok/providers/mod.rs) で `ProviderKind::Groq` を検索すると、既定の URL、認証ヘッダー、API キーの要否をどこで指定するか確認できます。

通信形式が異なる場合は [providers](crates/mumo-core/src/byok/providers/) にモジュールを追加し、モデル一覧の取得（`list_models`）、通常の応答（`complete`）、ストリーミング（`stream_attempts`）の呼び出し先を振り分けます。

### 追加後の確認

`cargo test --locked -p mumo-ui settings::pages::providers::tests` で[プリセットのテスト](crates/mumo-ui/src/settings/pages/providers/tests/presets.rs)を実行します。設定を保存して開き直したときに、専用の接続先が汎用ゲートウェイの編集画面に切り替わらないことも確認してください。

既存の設定、履歴、キーリングで使う ID は変更しないでください。認証情報の扱いは [keys.rs](crates/mumo-core/src/byok/keys.rs) を参照し、実際の API キーをコードやテストデータに含めないでください。

接続テストと設定の保存後にアプリを再起動し、保存した接続先でモデルを選んで翻訳できるか確認してください。認証に失敗したときや通信が途中で切れたときも、エラーを確認して再試行できるかを確かめます。

## 画面を変更する

[デザイン規約](docs/DESIGN.md) に従い、テーマの色と[共通コンポーネント](crates/mumo-ui/src/components/)を使ってください。主な動作確認環境は Windows 11 です。

設定画面の入力エラーや保存の失敗は `SettingsView::error` で通知します。接続テストや保存の実行中は、対象の入力欄と操作ボタンを無効にします。処理が成功した場合も失敗した場合も、完了後に再び操作できるようにしてください。

## テストの配置

単体テストは対象のモジュールの下にある `tests/` に配置します。例えばプロバイダーのプリセットを追加するときは、[tests/presets.rs](crates/mumo-ui/src/settings/pages/providers/tests/presets.rs) にテストを追加します。テストファイルを増やした場合は、同じディレクトリの [mod.rs](crates/mumo-ui/src/settings/pages/providers/tests/mod.rs) で宣言してください。例えば `presets.rs` なら `mod presets;` と書きます。

実装が `providers/mod.rs` の場合、テストは `providers/tests/mod.rs` です。実装が `providers/models.rs` なら `providers/models/tests/mod.rs` に配置します。どちらも実装側に次の宣言を残します。

```rust
#[cfg(test)]
mod tests;
```

公開 API を使って複数の機能をまとめて検証する結合テストは、各 crate の直下にある `tests/` に配置してください。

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
