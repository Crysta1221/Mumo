# 読み上げエンジンを追加する

追加する前に、[事前 Issue のルール](../../CONTRIBUTING.md#issue-で報告提案する)を確認してください。

### 既存の通信方式を使う場合

認証、ボイス一覧、音声合成のリクエストと出力形式が既存エンジンと同じなら、先に設定画面で接続先を変更して動作を確認してください。サービス名を選べるようにするには、[該当するアダプター](../../crates/mumo-core/src/tts/remote/) の `SPEC` にプリセットを追加します。例えば VOICEVOX Nemo は [voicevox.rs](../../crates/mumo-core/src/tts/remote/voicevox.rs)、Irodori TTS は [speech_api.rs](../../crates/mumo-core/src/tts/remote/speech_api.rs) の既存の通信処理を使います。

```rust
preset("VOICEVOX Nemo", Some("http://127.0.0.1:50121"), None),
```

プリセットには重複しない名前と安定した既定の URL を使ってください。同じ接続先が複数モデルを提供する場合は、モデルごとに接続を追加せず、同じエンジンのモデル一覧に載せます。接続名を変更して再保存した場合と、`presetId` がない以前の設定でも、別の接続先が一覧から消えないことを確認してください。互換プリセットのために画面側へ専用の分岐を追加する必要はありません。

### 新しい通信方式を追加する場合

1. [tts/remote](../../crates/mumo-core/src/tts/remote/) に方式ごとのアダプターファイルを作ります。[Aniwaffle](../../crates/mumo-core/src/tts/remote/aniwaffle/mod.rs) のように、ファイル内の `SPEC` に認証、プリセット、対応言語、モデル・ボイス一覧と合成処理をまとめて定義します。URL を編集させない API は、アダプターで公式の接続先を固定します。
2. [remote/mod.rs](../../crates/mumo-core/src/tts/remote/mod.rs) にモジュールを宣言し、[engine/mod.rs](../../crates/mumo-core/src/tts/engine/mod.rs) の `engines!` に `方式名 ["保存用の安定した ID"] => remote::ファイル名::SPEC,` を 1 行追加します。画面や一覧・合成ごとの振り分けを追加する必要はありません。既存の保存用 ID は変更しないでください。
3. [共通の HTTP 処理](../../crates/mumo-core/src/tts/remote/http/mod.rs) を使い、タイムアウト、リダイレクトの禁止、ループバック以外の HTTPS、レスポンスサイズの上限を設定します。音声は WAV のバイト列と再生速度を返し、速度変更は一度だけ行ってください。
4. API キーは [OS の資格情報ストア](../../crates/mumo-core/src/tts/keys.rs) に保存し、設定ファイル、ログ、テストデータには含めないでください。専用 API のキーは公式の接続先だけに送り、接続先を変更したときに保存済みキーを引き継がないでください。

Mumo の読み上げエンジンは Rust で実装してアプリに組み込みます。実行時に外部プラグインを読み込む仕組みではありません。

### モデルとボイスの扱い

モデルは合成方式を、ボイスは話者やスタイルを選ぶものです。VOICEVOX のように話者やスタイルだけを公開するエンジンは、モデルのグループを作らず、エンジンを選んでボイスを取得します。Aniwaffle のようにモデル一覧がある場合は、読み上げ設定を開いたときや接続の保存時に対応モデルを取得し、1 件以上あればエンジン名をカテゴリとして列挙します。ボイス一覧は言語ごとにエンジンやモデルを選んでから取得し、一覧取得では音声合成をしません。接続を追加しただけでは、既存の読み上げ先は切り替わりません。

- 公式の音声モデル一覧 API がある場合は `SPEC.models` に `Catalog::Remote` を指定し、取得した `TtsModel { id, name }` を返します。固定リストで代用せず、取得に失敗しても設定済みのモデル ID は変更しません。API を呼ばない既知の一覧は `Catalog::BuiltIn`、一覧がない方式は `Catalog::None` を使います。モデル ID の必須・任意は一覧の有無とは別に `ModelChoice` で指定します。
- 汎用の互換 API ではモデル ID の手入力を残します。未指定で既定モデルが使えるサービスでは、未指定の意味を変えないでください。
- [読み上げ設定](../../crates/mumo-ui/src/settings/pages/speech/page/mod.rs) では言語ごとの `ttsRoutes` にモデルとボイスを保存します。同じ接続でモデルを変えても使用できるボイスは維持し、接続を変えた場合は以前のボイスを引き継ぎません。

### 読み上げの動作確認

[ダミー API を使ったテスト](../../crates/mumo-core/src/tts/remote/aniwaffle/tests.rs) を参考に、偽のキーで、リクエスト先と内容、異常なレスポンス、認証エラーを確認してください。保存後に接続を開き直し、一覧取得、モデルやボイスの選択、テスト用の接続先での再生まで確認します。試せなかった項目は PR に書いてください。

```sh
cargo test --locked --offline -p mumo-core --lib tts::
cargo test --locked --offline -p mumo-ui speech
```

アプリを変更した場合は、[PR 前の共通チェック](../../CONTRIBUTING.md#プルリクエストを送る前に) も実行してください。
