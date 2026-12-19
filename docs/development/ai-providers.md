# AI プロバイダーを追加する

追加する前に、[事前 Issue のルール](../../CONTRIBUTING.md#issue-で報告提案する)を確認してください。

### リクエストの前に

まず設定画面で OpenAI 互換または Anthropic 互換の接続先を選び、ベース URL と認証情報を入力します。モデル一覧を取得して翻訳できれば、個人で使うためにコードを変更する必要はありません。

- 接続先を初回設定と設定画面の一覧に載せたい場合は、プリセットを追加します。
- 認証方法やリクエストの形式が合わない場合は、どの操作で失敗したかを Issue に書き、通信処理も確認してください。

### OpenAI 互換のプリセットを追加する例

[プリセット定義](../../crates/mumo-ui/src/providers/presets.rs) の `PRESETS` で、`Tier::Other` の既存項目を複製し、次のフィールドを変更します。例の名前、ID、URL は実際のサービスに合わせて置き換えてください。

```rust
ProviderPreset {
    preset_id: "example",
    name: || "Example",
    kind: ProviderKind::OpenaiCompat,
    default_url: "https://api.example.com/v1",
    default_auth_mode: AuthMode::Bearer,
    description: || ui_text!("settings.providers.example_description"),
    is_gateway: false,
    is_local_server: false,
    tier: Tier::Other,
    logo: ProviderLogo::Mono("logos/example.svg"),
    search_keywords: &["example"],
    key_placeholder: || "ex-...",
    api_key_guide: None,
},
```

1. `preset_id` には既存の接続先と重複しない ID を使います。専用の接続先は `is_gateway: false` にします。初回設定と設定画面は同じ一覧を参照します。
2. この例では Bearer 認証で API キーを必須にしています。`OpenaiCompat` と `AuthMode::Default` の組み合わせでは、[入力欄の判定](../../crates/mumo-ui/src/components/models/provider_options/mod.rs) でキーが任意になります。
3. [日本語](../../crates/mumo-ui/locales/ja/settings/providers.json) に `"example_description": "Example の API に接続します。"` を追加します。JSON のキーには `settings.providers.` を付けません。英語の説明は同じキーで追加します。
4. [設定の検索](../../crates/mumo-ui/src/settings/search/mod.rs)で見つけられるよう、`search_keywords` にサービス名や別名を追加します。

### 通信処理を追加する場合

Groq は専用の [ProviderKind](../../crates/mumo-core/src/byok/types.rs) を持ち、通信には [OpenAI の実装](../../crates/mumo-core/src/byok/providers/openai/mod.rs) を使います。同じ形式のサービスを追加する場合は、[振り分け処理](../../crates/mumo-core/src/byok/providers/mod.rs) で `ProviderKind::Groq` を検索すると、既定の URL、認証ヘッダー、API キーの要否をどこで指定するか確認できます。

通信形式が異なる場合は [providers](../../crates/mumo-core/src/byok/providers/) にモジュールを追加し、モデル一覧の取得（`list_models`）、通常の応答（`complete`）、ストリーミング（`stream_attempts`）の呼び出し先を振り分けます。

### Model capability metadata

The provider's authenticated model list remains authoritative for model availability. Mumo checks the public [models.dev catalog](https://github.com/anomalyco/models.dev#api) in the background at startup when its local copy is due for refresh. It sends no provider API keys or selected model IDs. If the refresh fails, Mumo uses the last valid cache. Without a valid cache, it falls back to bundled metadata and retains previously known capabilities for saved models on official endpoints.

Public catalog metadata supplies input/output capabilities for matching models on official provider endpoints. It does not add models to saved connections or determine provider availability, deprecation, or retirement. Treat an incomplete catalog as missing metadata, not proof that a model was withdrawn.

### 追加後の確認

`cargo test --locked -p mumo-ui settings::pages::providers::tests` で[プリセットのテスト](../../crates/mumo-ui/src/settings/pages/providers/tests/presets.rs)を実行します。設定を保存して開き直したときに、専用の接続先が汎用ゲートウェイの編集画面に切り替わらないことも確認してください。

既存の設定、履歴、キーリングで使う ID は変更しないでください。認証情報の扱いは [keys/mod.rs](../../crates/mumo-core/src/byok/keys/mod.rs) を参照し、実際の API キーをコードやテストデータに含めないでください。

接続テストと設定の保存後にアプリを再起動し、保存した接続先でモデルを選んで翻訳できるか確認してください。認証に失敗したときや通信が途中で切れたときも、エラーを確認して再試行できるかを確認する必要があります。
