# Mumo コードベース構造・可読性・冗長性 調査レポート

本レポートは、コントリビューションガイド（[`CONTRIBUTING.md`](CONTRIBUTING.md) / [`docs/development/`](docs/development/)）の整備にあたり、Mumo リポジトリ全体を精査して **「わかりづらい構造」「読みにくい箇所」「過度に冗長・重複した実装」「コントリビューターが踏みがちな罠」** を洗い出した調査結果です。

---

## エグゼクティブサマリー

### 対象コードベース規模（実測値）

| クレート / 領域 | 本番ファイル数 | 本番行数 | テストファイル数 | テスト行数 | 合計ファイル数 | 合計行数 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `crates/mumo-ui` | 125 | 47,425 | 38 | 2,591 | 163 | 50,016 |
| `crates/mumo-core` | 103 | 29,876 | 48 | 7,775 | 151 | 37,651 |
| `crates/mumo-app` | 10 | 2,418 | 0 | 0 | 10 | 2,418 |
| `crates/xtask` | 2 | 189 | 1 | 24 | 3 | 213 |
| **Rust 合計（`crates/*`）** | **240** | **79,908** | **87** | **10,390** | **327** | **90,298** |

- **UI 翻訳カタログ（`crates/mumo-ui/locales/{ja,en}`）**: 各言語 39 JSON ファイル / 1,040 行 / **961 キー**（合計 78 ファイル）。ビルド時に `ui_key!` / `ui_text!` マクロとして 1,922 アームを生成し、UI 全体で 1,226 箇所展開されています。
- **インストーラー（`installer/`）**: WiX 4 + WixSharp WPF ブートストラッパーの追跡対象 14 ファイル（`ja/installer.json` を含む）。

### 構造的な 5 大ボトルネック

| # | ボトルネック | 概要と影響 |
| --- | --- | --- |
| 1 | **AI プロバイダー登録の分散と設定／オンボーディング間の二重実装** | TTS の `EngineSpec` + `engines!` マクロとは対照的に、AI プロバイダー（`byok`）は `ProviderKind`・`AuthMode` が `mumo-core` / `mumo-ui` / `mumo-app` に散在。新規プリセット追加で **7〜10 ファイル（コンパイラ強制 0 箇所）**、新規 `ProviderKind` 追加で **17〜21 ファイル**の変更が必要で、設定画面とオンボーディングで約 **1,500〜1,800 行**が重複・ドリフトしています。 |
| 2 | **型なし JSON バッグと文字列ベースのプロトコル** | `SettingsFile.extra`・`ProviderFile.extra`（11 種類のキー）・`reply: serde_json::Value`（UI 10 ファイルで **86 箇所**の `reply["..."]` 直接参照）と、文字列接頭辞によるエラー識別（`MUMO_*:` / `HARNESS_*:`）が多用され、コンパイル時チェックが効きません。 |
| 3 | **巨大 God 構造体と複数ファイル跨ぎの `impl` 分散・巨大ファイル／関数** | `Workspace`（65 フィールド / `impl` 10 ファイル）、`SettingsView`（42〜43 フィールド / `impl` 32 ブロック）、`DocumentView`（計 42 フィールド / 5 ファイル）、`OnboardingView`（28 フィールド）に全画面状態が集中。1,000 行超のファイルが **6 本**、826 行の `Workspace::render`・714 行の `speech_page` などの巨大関数が可読性を下げています。 |
| 4 | **i18n キーの可読性崩壊と `mumo-core` 内の日本語ハードコード** | `components.label.label_4`（猫アバターなのに表示は「吹き出し」）や `settings.providers.labels.label_3` のような**連番・汎用キーが 89 箇所**、**未使用デッドキーが 51 個**存在する一方、`mumo-core` 側の本番コードにも **582 行の日本語文字列ハードコード**（非コメント行）が混在しています。 |
| 5 | **クレート横断での同一機構の乱立** | ダークモード判定（`Oklch` 輝度計算 6 箇所）、プロバイダーロゴ解決（4 箇所）、60 秒アイドルキャッシュ（3 箇所）、ループバック URL 判定（3 箇所）、ID バリデータ（4 箇所）、確認ダイアログ（Settings だけで 5 系統）、トーストタイマー（3 箇所）などが独立実装され、一部で仕様ズレが生じています。 |

### 調査中に見つかった実不具合・仕様ドリフト一覧（構造問題に起因するもの）

| # | 現象 / バグ内容 | 発生箇所と原因 |
| --- | --- | --- |
| 1 | **Anthropic プリセットの既定 URL から `/v1` が欠落** | `presets.rs:99` は `"https://api.anthropic.com"`、`byok/providers/mod.rs:33` は `"https://api.anthropic.com/v1"`。一方 `byok/providers/anthropic.rs:40-45,100-106,131-161` は `/v1` 自動補完を `ProviderKind::AnthropicCompat` にしか行わないため、プリセットのまま接続すると `/v1/messages` ではなく `/messages` へ送信します。 |
| 2 | **`AnthropicCompat` の API キー必須判定がコアと UI で矛盾** | `byok/providers/mod.rs:78-90`（`key_optional`）は `AnthropicCompat` をキー任意としていますが、`components/provider_options.rs:51-60`（`requires_api_key`）は `Ollama \| OpenaiCompat \| ManagedLocal` のみを任意扱いし `AnthropicCompat` を漏らしているため、UI 上で保存不可・未設定警告になります。 |
| 3 | **Snapshot の PLaMo 用語集フィルタ順序バグ＆Hunyuan/Index 用語集欠落** | `harness/capture.rs:531-542` はテキスト一致チェックより先に `.take(12)` するため 13 番目以降の用語が無視されます（`local_translation.rs:23-35` はフィルタ後に `.take(12)`）。また `capture.rs:643-658` は `LocalTranslationHints` の `.style` のみ渡し `glossary` を渡していません。 |
| 4 | **208 MB の LaMa インペイントモデルが終了までメモリ常駐** | `snapshot/inpaint.rs:23-84` の `LoadedInpaint` はバックグラウンド退避タイマーを持たず、`snapshot/mod.rs:551` で「画像ブロックのない次回キャプチャ時」にしか `unload_if_idle()` が呼ばれないため、Snapshot 利用終了後も解放されません。 |
| 5 | **`tts::Address::LocalHttp` が `mumo-core` 側で強制されない** | `tts/remote/http.rs:37-62`（`endpoint` / `endpoint_from`）が `settings.address.is_none()` のみ判定し、`Address::LocalHttp`（COEIROINK 等）に対してローカル限定チェックを行っていません。 |
| 6 | **`SettingsView::back()` の IME ガード漏れ＆処理中強制クローズ** | `settings/mod.rs:476-498` の `is_composing()` 判定が `providers` / `speech` / `appearance.editor` / `local_models` の入力欄を漏らしており、IME 変換中の `Esc` で画面が閉じます。また `L503-520` は `editor.busy` を見ずに `providers.editor` / `speech_state.editor` を破棄します。 |
| 7 | **GPUI の ElementId 衝突** | `message/markdown.rs:57,308,353,366,400,506,530`（メッセージごとに `0..N` を使用し複数返信間で衝突）、`document/pages.rs:491`（`("pdf-block", index)` にページ番号が含まれず複数ページ同時表示で衝突）、`settings/pages/styles/mod.rs:169`（全行が同一 `"style-instruction"`）、`list_popover/view.rs` / `select.rs` の固定 ID。 |
| 8 | **クイズ選択肢 7 件以上でパニック／`"undefined"` 出力** | `message/quiz.rs:160` が上限検査なしで `&LETTERS[index..=index]` をスライスし（L268 にはガードあり）、`mumo-core/src/quiz.rs:109` は範囲外で `"undefined"` を返します。 |
| 9 | **Capture HUD の翻訳ツールチップ不達・アイコンズレ・Win32 サブクラスリーク** | `mumo-app/src/shell/capture_hud_window/view.rs:237-245` のホバー判定配列から `Command::Translation` が抜け、`capture_hud_window.rs:479-481` のツールチップ表示が到達不能。`view.rs:289-314` は `"ollama"` を `I::HardDrives`、`"managed_local"` を `I::Plug` に誤分類。`native.rs:77,134-160` は `WM_NCDESTROY` でのサブクラス解除がありません。 |
| 10 | **背景画像の毎フレーム同期 I/O と AVIF 対応不一致** | `background_layer.rs:60,75` が毎フレーム `render` 内で `std::fs::metadata` と UI スレッド同期画像デコードを実行。`theme/background_image.rs:11` は `"avif"` を許可していますが、`mumo-ui/Cargo.toml:11` の `image` フィーチャに `avif` がなく静かにデコード失敗します。 |
| 11 | **PDF エディターの幅 640〜739px 帯での UI 重なり＆`reduce_motion` 漏れ** | `document/editor.rs:272-289`（`>= 640.` で右ドロワー化）と `document/mod.rs:515-520`（`>= 740.` で下段ナビバーを退避）の境界が 100px ズレており重なります。`workspace/render.rs:115,121,128` は `reduce_motion` ではなく `false` を固定渡ししています。 |
| 12 | **ハーネス固有エラー接頭辞の露出とクロス crate `ui_fmt!` バグ** | `HARNESS_SCOPE_BLOCKED:` / `HARNESS_RESPONSE_BLOCKED:` / `HARNESS_PARSE_ERROR:` が `ByokErrorKind::strip_prefix`（`byok/types.rs:59-75`）に含まれず UI に露出します。`mumo-ui/src/i18n.rs:12-25` の `ui_fmt!` は `$crate::ui_text!` ではなく `ui_text!` を展開するため `mumo-app` から使えません。 |

---

## 第 1 部: AI プロバイダー登録・設定・オンボーディングの深掘り

ユーザーからご指摘のあった **「プロバイダー登録周りのコード量・構造のわかりにくさ」** の核心を整理します。

### 1.1 なぜ複雑でわかりにくくなっているのか（TTS との対比）

同じ外部サービス連携でも、読み上げエンジン（`crates/mumo-core/src/tts/`）と AI プロバイダー（`crates/mumo-core/src/byok/` + `mumo-ui`）では設計の対称性が大きく異なります。

- **TTS 側（`tts/engine.rs` の宣言的 `SPEC` 方式）**:
  - `engines!` マクロ（`tts/engine.rs:10-54`）が `Engine` enum・シリアライズ ID・`Engine::spec() -> &'static EngineSpec` を一括生成。
  - 各エンジンモジュール（`voicevox.rs`, `aniwaffle.rs`, `gemini.rs` 等）が `const SPEC: EngineSpec`（設定メタデータ・モデル/ボイス取得方法・音声合成関数ポインタ）を 1 箇所で定義。
  - 呼び出し側の `tts/remote/mod.rs`（44 行）には **`Engine` に対する `match` 分岐が 1 つもありません**。
  - リモートエンジン追加は原則 **「新規 1 ファイル + `remote/mod.rs` と `engines!` への各 1 行」** で完結します（ただし TTS 側にも後述の設計上の粗は残っています）。
- **AI プロバイダー側（命令的な分岐テーブルの分散）**:
  - `crates/mumo-core/src/byok/providers/mod.rs` は本来「`ProviderKind` をプロトコルへ振り分ける唯一の場所」（冒頭コメント `L5-7`）とされていますが、同ファイル内の **9 個の `match` 関数**（`default_base_url`, `protocol_header`, `default_auth_header`, `key_optional`, `drops_temperature`, `catalog_provider`, `complete`, `stream_attempts`, `list_models`）が別々に分岐しているうえ、**実態としては 12 以上の `mumo-core` ファイルと 15 以上の `mumo-ui` ファイルに知識が漏出**しています。
  - さらに `crates/mumo-core/src/byok/providers/mod.rs:3` のドキュメントコメントは現在も `"Eight kinds share four wire protocols"` と古いままですが、`ProviderKind`（`byok/types.rs:89-99`）は既に **9 種類**（`ManagedLocal` 含む）になっています。
  - `ProviderKind` の出現箇所は **35 ファイル**、`AuthMode` の出現箇所は **37 ファイル**に散らばっています。

### 1.2 コントリビューターが踏む編集チェックリスト（実測）

#### (A) 既存の通信方式（例: `OpenaiCompat`）を使う新規プリセットを 1 件追加する場合: **7〜10 ファイル（コンパイラ保護 0 箇所）**

| # | ファイルと箇所 | 必要な作業とわかりづらさ |
| --- | --- | --- |
| 1 | `crates/mumo-ui/src/settings/pages/providers/presets.rs` | `OTHER_PRESETS: [ProviderPreset; 7]`（`L94`）の固定長配列サイズを手動で `+1` し追加（`PRIMARY_PRESETS` は `L63` で 3 件固定、テスト `tests/presets.rs:75` も 3 件前提）。API キー取得ガイドを付ける場合は `api_key_guide()`（`L169-206`）が **`ProviderKind` で分岐**しているため、`OpenaiCompat` プリセットにはガイドを追加できません（`preset_id` 分岐へ改修が必要）。複数インスタンス許可なら `resolve_id()`（`L33`）や `saved_is_gateway()`（`L208-222`）も要確認。 |
| 2 | `crates/mumo-ui/src/settings/parts.rs:238-282` | `provider_logo()` の `preset_id` 分岐へ追記。 |
| 3 | `crates/mumo-ui/src/workspace/conversation.rs:566-572` | `model_leading()` の `model.reference.starts_with("<id>:")` 分岐へ追記（互換系の場合）。 |
| 4 | `crates/mumo-app/src/shell/capture_hud_window/view.rs:289-314` | `model_icon()` は `kind` 文字列しか受け取れないため、プリセット専用ロゴの区別が構造上不可。 |
| 5 | `assets/logos/<name>.svg` | 独自ロゴを追加する場合。 |
| 6 | `crates/mumo-ui/src/onboarding/providers.rs:102, 266` | ローカルサーバー系ならハードコードされた `preset_id == "ollama" \|\| preset_id == "lmstudio"` の 2 箇所を更新。 |
| 7 | `crates/mumo-ui/src/settings/search.rs:46-138` | `SEARCH_ENTRIES: [SearchEntry; 19]` の固定長配列へ検索キーワード（または専用エントリ）を手動追加。なお現状 `"openai"` は専用ターゲットがなく検索すると `"chatgpt-oauth"` へ遷移します。 |
| 8 | `crates/mumo-ui/locales/{ja,en}/settings/providers.json` | 説明文キー（および `navigation.json` の検索項目）を追加。`build.rs:103-110` が不足キーを日本語で黙ってフォールバックするため、英語訳の入れ忘れに気付きにくいです。 |
| 9 | `crates/mumo-ui/src/settings/pages/providers/tests/presets.rs` | プリセット一覧アサーションを更新。 |

> **隠れた結合の例**: `crates/mumo-ui/src/speech_controller.rs:155-158` は Gemini TTS 用の既定 URL を得るために `PRIMARY_PRESETS` **だけ**を探索して `"gemini"` を探しています。将来の整理で `"gemini"` を `PRIMARY_PRESETS` から移動すると Gemini TTS が壊れます。

#### (B) 新しい `ProviderKind`（または新通信方式）を追加する場合: **17〜21 ファイル（3 クレート跨ぎ）**

上記 (A) の全項目に加え、以下が追加で必要になります。

- **`crates/mumo-core`**:
  1. `byok/types.rs:89-99` (`ProviderKind` variant)
  2. `byok/providers/mod.rs` (8 関数: 網羅マッチ 6 箇所 + 非網羅 `drops_temperature` `L93`・`catalog_provider` `L98`)
  3. `byok/providers/<proto>.rs` + `byok/stream/sse.rs` (`StreamFormat` と `parse_stream_line`)
  4. `byok/stream/mod.rs:69-111` (`AttachmentInput::add_to`) および `L189-201` (**非網羅**の PDF 対応ホワイトリスト)
  5. `byok/models/classify.rs` (`L95,164,210,213`) + `assets/data/model-modalities.json`
  6. 必要に応じて `byok/completion.rs` (`L69,93,132`)、`harness/routing.rs` (`L140,150`)、`document/translate.rs` (`L97`)、`snapshot/mod.rs` (`L448`)
- **`crates/mumo-ui`・`crates/mumo-app`**:
  7. `settings/pages/providers/mod.rs`: `kind_label()` (`L106-118`) + `key_placeholder()` (`L126-137`, **ワイルドカード `_ => "sk-..."`**)
  8. `components/provider_options.rs`: `requires_api_key()` (`L51-60`, **非網羅**) + `GATEWAY_KINDS` (`L33-42`, 固定長 `[GatewayKindOption; 4]`)
  9. `onboarding/providers.rs:57-65`: `kind_key()` (**ワイルドカード `_ => "openai_compat"` のため `GATEWAY_KINDS` 追加時にサイレント破損する罠**)
  10. `settings/parts.rs:284-325` (`provider_logo`)
  11. `workspace/conversation.rs:559-574` (`model_leading`)
  12. `mumo-app/src/shell/capture_hud_window/view.rs:289-314` (`model_icon`, **非網羅文字列マッチ**)
  13. `mumo-ui/src/turn_config.rs:253-262` (`supports_pdf`, **非網羅 `matches!`、しかもデッドフィールド**)

網羅 `match` でコンパイラが教えてくれるのは **わずか 4 ファイル**のみで、残り **7 箇所以上**はワイルドカードや文字列一致で静かにスキップ・誤動作します。

### 1.3 設定画面 vs オンボーディングの二重実装（約 1,500〜1,800 行重複）

`settings/pages/providers/**`（本番 4,325 行）と `onboarding/**`（本番 4,050 行）、および `settings/pages/models.rs`（291 行）の間で、**状態構造体・保存パイプライン・OAuth・UI ビュー・モデル割り当て**がほぼ同じ構造のまま重複し、既に細部の仕様がズレています。

| 対象領域 | Settings 側 | Onboarding 側 | 合計行数 | 既に発生しているドリフト・差異 |
| --- | --- | --- | ---: | --- |
| エディター状態構造体 | `ProviderEditorState` (`providers/mod.rs:152-183`, 28 フィールド) | `OnboardingProviderEditor` (`onboarding/providers.rs:67-86`, 18 フィールド) | — | 18 フィールド中 **15 個が実質同一**（`busy` vs `testing\|saving\|oauth_signing_in` のみ差異） |
| `ProviderFile` 組み立て | `editor.rs:375-416` (42L) | `onboarding/providers.rs:494-534` (41L) | 83 | Settings は新規時のみ `enabled`/`presetId` を設定；Onboarding は常に上書き |
| OAuth `ProviderFile` 組み立て | `editor/oauth.rs:66-90` (25L) | `onboarding/providers/oauth.rs:4-21` (18L) | 43 | Settings は既存 `file.name` を保持；Onboarding は `preset_name` で無条件上書き |
| `settings.extra["providerIds"]` 登録 | `editor.rs:429-433`, `editor/oauth.rs:203-207, 245-249` (計 3 箇所) | `onboarding/providers.rs:193-206` (`register_provider_id`) | ~35 | `start_provider_oauth` 単体の中でも 2 回重複 |
| 接続テスト (`byok_test_connection`) | `editor.rs:239-309` (71L) | `onboarding/providers.rs:354-423` (70L) | 141 | Onboarding は `toast.screen` で画面遷移ガード；Settings には画面遷移ガードなし |
| 保存＋キー保存＋モデル取得 | `editor.rs:311-491` (181L) + `actions.rs:63-189` (127L) | `onboarding/providers.rs:425-653` (229L) | 537 | Settings は `spawn_blocking` + 一意名チェック + `"lastFetchedAt"` 記録；Onboarding は非同期タスク上で同期ファイル保存 + 一意名チェックなし (`false`) + `"lastFetchedAt"` 未記録 |
| ChatGPT OAuth サインイン／アウト | `editor/oauth.rs:4-267` (264L), `269-312` (44L) | `onboarding/providers/oauth.rs:23-210` (188L), `212-288` (77L), `290-336` (47L) | 620 | ほぼ同じ 3 状態 Outcome enum を別定義。さらに両ファイル内部でも `Success` と `SignedInModelFetchFailed` で約 30 行重複 |
| プリセット選択グリッド | `providers/page.rs:236-399` (164L) | `onboarding/providers/view.rs:381-571` (191L) | 355 | レスポンシブ幅 (`640px` vs `560px`)、カード高さ (`144` vs `148`)、バッジ表記（「追加済み」vs「接続済み」）、アイコンサイズ (`16` vs `15`)、準備完了判定が微妙に不一致 |
| ChatGPT OAuth 連携カード | `editor/fields.rs:5-132` (128L) | `onboarding/providers/view.rs:19-120` (102L) | 230 | 接続状態表示・再取得ヒント・使用量バナー・ボタン配置が重複 |
| ゲートウェイ名・プロトコル・URL 欄 | `editor/view.rs:66-146` (81L) | `onboarding/providers/view.rs:183-263` (81L) | 162 | **重大な値表現ズレ**: Settings の `mumo_select` はローカライズ文字列 `kind_label(*kind)` を値に使い、Onboarding は独自 `kind_key(*k)` を使用 |
| API キー入力＋ガイド欄 | `editor/fields.rs:134-195` (62L) | `onboarding/providers/fields.rs:62-100` (39L) | 101 | Onboarding は `key_placeholder(kind)` を呼ばず空文字 `""` を渡し、キー例ヒントが欠落 |
| 詳細設定 (`reveal_lazy`) 折りたたみ | `editor/view.rs:169-225` (57L) | `onboarding/providers/view.rs:292-376` (85L) | 142 | トグル UI・開閉状態が重複 |
| ロール別モデル割り当て画面 | `settings/pages/models.rs:56-291` (236L) | `onboarding/models.rs:170-409` (240L) | 476 | ロールラベル関数・未割り当て文言・翻訳専用モデル案内バナー・i18n キーまで両側で重複 |

### 1.4 依存方向の逆転（レイヤリング崩れ）と三重の識別子

1. **Settings 画面がドメイン層を兼ねている**:
   - `presets.rs` と `auth_ui.rs` が `settings/pages/providers/` 配下に置かれ、`settings/mod.rs:9-14` が 11 シンボルを再エクスポートして `onboarding/` や `speech_controller.rs` が参照する構造になっています。
   - 同様に `crates/mumo-ui/src/components/`（`local_models.rs`, `provider_options/view.rs`, `model_picker.rs`, `snapshot_download.rs`）が上位層である `crate::settings::parts` や `crate::settings::{format_bytes, snapshot_download_details}` へ**逆向きに依存**しています。
2. **`mumo-core` 側の既定値が非公開で UI 側に二重定義を強いている**:
   - `byok/providers/mod.rs` の `default_base_url`, `key_optional`, `catalog_provider` が `pub(super)` のため、UI が `presets.rs` や `provider_options.rs` で再定義せざるを得ず、結果として前述の **Anthropic URL バグ** と **`AnthropicCompat` キー任意判定バグ** を生んでいます。
3. **1 つの接続先に 3 つの識別子が混在**:
   - `ProviderFile.id`（ファイル名・キーリング ID。例: `"openai"`, `"chatgpt-oauth"`, `"gateway-ab12cd34"`）、`extra["presetId"]`（未設定時は `file.id` へフォールバック）、`kind`（OpenAI API と ChatGPT OAuth が同じ `"openai"`）が場面ごとに使い分けられています。
   - さらに `"mumo-local"` は `byok/managed_local/mod.rs:34` で `pub(crate)` に留まっているため、UI 側で **12 箇所以上** マジック文字列 `"mumo-local"` を直書きしており、`ProviderStore` には実体ファイルが存在しない疑似プロバイダーとして `turn_config.rs:88` で特別除外されています。

### 1.5 ChatGPT OAuth (SIWC) の横断的侵入と `byok/oauth.rs`（1,562 行）の肥大化

- ChatGPT OAuth は独立したプロトコルアダプターとして切り出されておらず、`auth_mode == AuthMode::OAuth` の条件分岐が **`mumo-core` 7 ファイルに 13 箇所以上**割り込んでいます（`keys.rs`, `http.rs`, `completion.rs`, `providers/openai.rs`, `stream/mod.rs`, `stream/sse.rs`, `models/mod.rs`）。
- `crates/mumo-core/src/byok/oauth.rs`（**1,562 行**）は単一ファイル内に **6 つの別サブシステム**を同居させています:
  1. クレデンシャル・状態型（`L54-174`）
  2. キーリング／ホスト ID ヘルパー（`L182-222`）
  3. Windows DPAPI FFI＋暗号化ファイル保存＋旧形式移行（`L229-538`、約 310 行、`AppPaths::discover()` を暗黙呼び出し）
  4. JWKS キャッシュ＋Windows CNG / Pure-Rust RS256 署名検証＋OIDC クレーム検証（`L558-1038`、約 480 行）
  5. ローカル HTTP コールバックサーバー（`L1148-1195`）
  6. トークン交換／リフレッシュ／失効フロー（`L1218-1559`、`start_chatgpt_oauth` 175 行・`resolve_oauth_access_token` 131 行でフォーム POST とエラー整形が重複）

### 1.6 ローカルモデル管理の複雑さ（UI 1,597 行 + Core 1,582 行）

- `crates/mumo-ui/src/components/local_models.rs`（**1,203 行**）に「ホストトレイトと非同期ダウンロード制御」「状態管理（12 フィールド・3 `ScrollHandle`）」「推奨モデル 4 種のカタログ（`hub.rs` の拡張）」「サイズ／量子化／フェーズ整形」「約 700 行の GPUI ピッカー／カタログ／進捗ビュー」が同居しています。
- しかも `LocalModelsState.deleting` は本体コンポーネントでは使われず `settings/pages/providers/local_models.rs` 専用（所有権漏れ）、`dialog_open()` は 3 種のダイアログ状態を暗黙結合（`downloading` / `repository` / 確認中）、Settings 側では `ProvidersState` の外側の `SettingsView` 直下に `local_models` と `local_models_open` が置かれており、`sync_locale_inputs` から `local_models.repo_input` が漏れています。
- `crates/mumo-core/src/byok/managed_local/`（本番 1,582 行）も `mod.rs`（585 行）が UI 向けフォーマット・`kernel32::GetDiskFreeSpaceExW` 手書き FFI・ダウンロード・一覧を混在させ、`Profile` 判定が UI/Harness 含む **9 ファイル**に分散、保存先も `paths.models_dir()` と旧 `paths.local_models_dir()` の 2 箇所に跨がっています。

---

## 第 2 部: コードベース全体の横断的な構造・可読性・冗長性の問題

### 2.1 型なし JSON バッグ（`.extra` と `reply: Value`）の蔓延

| 対象 | 現状の型定義 | 影響・引き起こしている冗長性 |
| --- | --- | --- |
| `SettingsFile` (`storage/config.rs:15-22`) | 型付きは `version`, `theme`, `enter_to_send` の **3 項目だけ**。他はすべて `extra: BTreeMap<String, Value>` | UI・Core 全体で文字列キーによる `extra.get/insert` が横行（`settings/pages/styles/mod.rs`・`glossary.rs`・`turn_config.rs`・`background_layer.rs` 等）。たとえば `turn_config/roles.rs` が存在するのに `turn_config.rs:310,547`・`workspace/conversation.rs:99,195`・`providers/local_models.rs:54` は直接 `"roleModels"` を JSON 操作して空文字フィルタを落としています。 |
| `ProviderFile` (`storage/providers.rs:15-27`) | `kind: String`, `models: Vec<Value>`, 残り 11 項目（`presetId`, `authMode`, `authHeaderName`, `authHeaderPrefix`, `customHeaders`, `queryParams`, `enabledModelIds`, `disabledModelIds`, `translationOnlyModelIds`, `lastConnectionStatus`, `lastFetchedAt`）がすべて `extra` | `byok/types.rs` 側でも `FetchModelsInput` / `ProviderTarget` / `CompleteInput` が同じ 8 つのトランスポートフィールドを 3 重定義。橋渡しのため `turn_config.rs:145-152, 263-280` が都度 `serde_json::Map` を組み立てて `serde_json::from_value` で再パースしています。 |
| チャット返信 `reply: Value` (`storage/sessions.rs`) | 会話メッセージの本体が非構造化 `serde_json::Value` | `mumo-ui` 内 10 ファイルに計 **86 箇所**の `reply["..."]` 直接アクセスが散在。さらに `message/quiz.rs:35`（`from_value`）・`message/correction.rs:40`（`correction_data` + `compute_word_diff`）・`appearance/page.rs:29-36`（`custom_themes` 3 回/フレーム）が **毎フレーム再デシリアライズ／クローン** を実行しています。 |

### 2.2 i18n キーの可読性低下と `mumo-core` 内の日本語ハードコード

- **自動採番された不透明キー（89 箇所）**:
  - 機械的な抽出の結果、コード上から意味が一切読めないキーが大量に残存しています。
  - 例: `components.label.label`〜`label_8`（しかも `AvatarVariant::Cat` が「吹き出し」/`"Bubble"`、`Fox` が「ふせん」/`"Note"`、`Sprout` が「はな」/`"Flower"` という名前と実態の不一致つき）、`settings.providers.api` / `api_2` / `api_3`、`settings.providers.labels.label_3`（「Anthropic 互換」）、`settings.providers.open_provider_editor.placeholder_4`（「例: qwen3:8b」）、`settings.about.about_page.version`〜`version_3`。
  - 関数名結合キー（`open_provider_editor`, `local_models_subpage`, `new.placeholder`）も多く、関数名・画面構造と乖離しています。
  - どの言語にも参照されていない **デッドキーが 51 個**残存（`shell.json` に 6、その他メッセージ／プロバイダー等に散在）する一方、`build.rs:103-110` は英語キー欠落をエラーも警告（`cargo:warning=`）も出さず日本語へフォールバックします。
- **`mumo-core` に残る 582 行の日本語ハードコード**:
  - 非コメント・非テスト行に **582 行** の日本語リテラルが存在（`byok/oauth.rs` 96 行、`language.rs` 59 行、`byok/http.rs` 32 行、`harness/capture.rs` 22 行、`style.rs` 19 行、`tts/remote/http.rs` 18 行、`theme/parse.rs` 17 行、`snapshot/models.rs` 16 行等）。
  - 特にエラーメッセージ（`byok`, `tts`, `updater`, `app_info`, `download`, `snapshot`, `theme/parse.rs`）は英語ロケール選択時も日本語のまま表示されます（対照的に `theme/marketplace.rs` だけは英語エラー）。
  - さらにドメインの基準値（`"自動判定"`, `"日本語"`, `"英語"`, `"文体お任せ"`, `"添削"`, `"自然"` 等）が日本語文字列のまま `mumo-core` と `mumo-ui/src/preferences.rs` や `workspace/conversation.rs`・`turn_config.rs`（計 11 箇所の `"日本語"`/`"英語"` リテラル）に直書きされています。

### 2.3 文字列プレフィックスによるエラープロトコル

- `byok/types.rs:6-85` が `MUMO_OAUTH_REAUTH:` や `MUMO_CHATGPT_USAGE_LIMIT:` 等の文字列プレフィックスでエラー種別を伝達し、UI 側で `ByokErrorKind::classify()` / `strip_prefix()` しています。
- しかし `"MUMO_STREAM_INTERRUPTED:"` は定数化すらされず 3 ファイル（`byok/types.rs:52,67`, `byok/stream/mod.rs:327`, `byok/stream/sse.rs:100`）にベタ書きされています。
- `harness/guardrails.rs:13-16` と `harness/json.rs:9` の `HARNESS_SCOPE_BLOCKED:` / `HARNESS_RESPONSE_BLOCKED:` / `HARNESS_PARSE_ERROR:` は `strip_prefix` 対象から漏れており、さらに `byok/models/mod.rs:99` は `send_get_json` が `AuthMode` を渡さないせいで `err.contains("（401）")` という日本語括弧依存の文字列判定をしています。

### 2.4 God 構造体・巨大ファイル・巨大関数ランキング

#### 特に肥大化したファイル（上位 11 本）

| 行数 | ファイル | 混在している主な責務 |
| ---: | --- | --- |
| 1,653 | `crates/mumo-core/src/snapshot/patch.rs` | データモデル、ピクセルグリフ解析、Stage-1 インペイント、日本語禁則折り返し＋`<b>` パース、配置・衝突回避 |
| 1,562 | `crates/mumo-core/src/byok/oauth.rs` | クレデンシャル型、DPAPI FFI 暗号化ストア、JWKS/RS256 検証（CNG＋純 Rust 多倍長演算）、HTTP コールバック、OAuth フロー |
| 1,389 | `crates/mumo-core/src/snapshot/ocr.rs` | スクリプト一覧、BGRA リサンプリング、Win32 CPU/電源 FFI、ONNX 推論、汎用アイドルキャッシュ、段落化アルゴリズム |
| 1,203 | `crates/mumo-ui/src/components/local_models.rs` | Host トレイト＋DL 制御、状態管理、推奨モデル一覧、フォーマット補助、約 700 行の GPUI ピッカー／カタログ／進捗画面 |
| 1,200 | `crates/mumo-core/src/snapshot/mod.rs` | グローバルシングルトン (`OnceLock` / HWND)、UI スレッドディスパッチ、398 行の `run_translate_task`、状態機械 |
| 1,014 | `crates/mumo-core/src/snapshot/select.rs` | Z-order ウィンドウ列挙＆DWM 座標、GDI バッジ管理、ドラッグ状態機械、Win32 ウィンドウプロシージャ 3 系統 |
| 929 | `crates/mumo-ui/src/onboarding/mod.rs` | 5 ステップ統合画面（28 フィールド）＋サブ画面制御＋フォーカストラップ監視＋アニメーションフッター |
| 916 | `crates/mumo-ui/src/message/correction.rs` | 添削差分計算（毎フレーム）、モーションサンプリング、Diff 表示、280 行の `rewrite_card`、ノート描画 |
| 906 | `crates/mumo-ui/src/workspace/conversation.rs` | ロール設定書換、モード切替、ローカルプロファイル分岐、Composer 表示用配列構築（244 行・8 引数の `make_display`） |
| 900 | `crates/mumo-ui/src/workspace/reply.rs` | 返信状態同期、スタイルマーク毎フレーム生成、PDF モーダル開閉、116 行の逆翻訳検証、`MessageState` 組み立て |
| 896 | `crates/mumo-ui/src/message/mod.rs` | 15 フィールドの `MessageState`、アクションハンドラ、`user_message` (218L)、`reply_message` (122L) |

#### 特に肥大化した関数（上位 15 本・本番コード）

| 行数 | 関数名 | 場所 | 問題点 |
| ---: | --- | --- | --- |
| 826 | `Workspace::render` | `crates/mumo-ui/src/workspace/render.rs:33-858` | 描画中に `Composer` や `quiz_ui`（`InputState` 生成）を更新しつつ、メイン一覧・空画面・広/狭サイドバー・全モーダルを一関数で構築 |
| 714 | `SettingsView::speech_page` | `crates/mumo-ui/src/settings/pages/speech/page.rs:94-807` | サブページ分岐前に 150 行のメイン画面リスト同期を実行し、毎フレーム要素状態を書き換え |
| 568 | `OnboardingView::render_providers` | `crates/mumo-ui/src/onboarding/providers/view.rs:4-571` | 5 種類のビュー（ローカル・OAuth・ゲートウェイ・一般プリセット・カード一覧）を 1 関数内で分岐描画 |
| 486 | `Dialog::mode_content` | `crates/mumo-ui/src/workspace/dialog/mode.rs:26-511` | アプローチ選択・詳細度・共通設定・モード別詳細を単一クロージャに詰め込み、`settings.extra["common"]` 更新を 4 回重複 |
| 471 | `SettingsView::render` | `crates/mumo-ui/src/settings/panel.rs:22-492` | サイドバー・検索結果・アニメーションレイヤー・全確認モーダルを単一関数で構築 |
| 399 | `quiz_card` | `crates/mumo-ui/src/message/quiz.rs:27-425` | 選択肢・穴埋め・ヒント・正誤パネル・操作バー・キーイベントを一体化、毎フレーム `Quiz` をデシリアライズ |
| 398 | `run_translate_task` | `crates/mumo-core/src/snapshot/mod.rs:381-778` | 事前ウォーム・OCR・段落化・UIA 補正・Inpaint 2 段階・キャッシュ重複排除・ストリーミング反映を一体化 |
| 392 | `execute_translate` | `crates/mumo-core/src/harness/translate.rs:179-570` | ローカル翻訳分岐（124 行）、プロンプト生成、ストリーミング、JSON パース・リペアを単一関数に直列化 |
| 388 | `Composer::render` | `crates/mumo-ui/src/composer/view.rs:61-448` | モデル/モード/ピッカー/添付/送信判定を深くネスト（送信可否ロジックを `composer/mod.rs` と二重記述） |
| 388 | `Dialog::render_search_dialog` | `crates/mumo-ui/src/workspace/dialog/search/view.rs:3-390` | 検索ハイライト・キー操作・スクロールページング・フッターを一括描画 |
| 381 | `SettingsView::provider_editor_subpage` | `crates/mumo-ui/src/settings/pages/providers/editor/view.rs:4-384` | OAuth/APIキー/ゲートウェイ/モデル一覧カードを深くネストして描画 |
| 378 | `glyphs` | `crates/mumo-core/src/snapshot/patch.rs:211-588` | ヒストグラム・アイコン除去・タイ語声調記号補正・発光/太字/セリフ/等幅判定を連続実行 |
| 335 | `snapshot_page` | `crates/mumo-ui/src/settings/pages/snapshot/view.rs:3-337` | ほぼ同一の 30 行トグルクロージャを 2 回重複 |
| 319 | `about_page` | `crates/mumo-ui/src/settings/pages/about.rs:189-507` | アップデート表示と 60 行の手作りリポジトリボタンを含む |
| 309 | `ListPopoverList::render` | `crates/mumo-ui/src/components/list_popover/view.rs:4-312` | 128 行のインライン仮想化クロージャを内蔵 |

#### God 構造体・分散 `impl`

- **`Workspace`** (`workspace/mod.rs:120-189`): **65 フィールド**（+ `WorkspaceServices` 8 フィールド）、**10 ファイル**に `impl Workspace` が分散。
- **`SettingsView`** (`settings/mod.rs:94-138`): **42〜43 フィールド**、**32 ブロック**の `impl SettingsView` が `settings/` 全域に分散。
- **`DocumentView`** (`document/mod.rs:51-79`): 本体 **27 フィールド** + `PassageEditor` 10 + `Images` 5 = **42 フィールド**が **5 ファイル**へ相互参照。
- **`OnboardingView`** (`onboarding/mod.rs:164-192`): **28 フィールド**（並行 `Option` により無効状態の表現が可能）。

### 2.5 クレート横断での重複実装インベントリ

| 重複機能 | 重複数・箇所 | 問題・差異 |
| --- | --- | --- |
| **ダークモード判定 (`Oklch`)** | **6 箇所** (`button.rs:40`, `segmented.rs:125`, `tooltip.rs:33`, `list_popover/view.rs:8`, `composer/attachments.rs:120`, `document/export.rs:143`) + `theme/parse.rs:314` | 一部のコンポーネントは `scheme: ColorScheme` を引数要求する一方、他は `Oklch(background).l < 0.5` を都度再計算。`theme/parse.rs:314` だけ閾値が `< 0.6`。 |
| **プロバイダーロゴ解決** | **4 箇所** (`settings/parts.rs:222`, `workspace/conversation.rs:555`, `capture_hud_window/view.rs:289`, `list_popover.rs:418`) | 既に `"gateway"` や `"ollama"`・`"managed_local"` で表示がズレています。 |
| **60 秒アイドルキャッシュ** | **3 箇所** (`snapshot/ocr.rs:705` Tokio 監視、`snapshot/inpaint.rs:23` タイマー無しリーク、`document/fonts.rs:64` 生 OS スレッド) | `fonts.rs` の生スレッドは `face_order` を解放せず、`inpaint.rs` は常駐リーク。 |
| **ループバック URL 判定** | **3 箇所** (`byok/http.rs:404`, `tts/remote/http.rs:14`, `document/translate.rs:111`) | 大文字小文字の扱い・`127.0.0.2`・`0.0.0.0` の扱いが 3 者とも異なります。 |
| **プロバイダー ID 検証** | **4 箇所** (`byok/keys.rs:8`, `byok/oauth.rs:182`, `storage/providers.rs:235`, `tts/validate.rs:3`) | 許容文字・`..`・Windows デバイス名（`CON`, `COM1` 等）・文字数上限がバラバラ。 |
| **キャンセル監視ラッパー** | **3 箇所** (`download.rs`, `snapshot/ocr.rs:54`, `harness/capture.rs:124`) | 同一の `watch::Receiver<bool>` ラッパーを個別に定義。 |
| **CJK / 日本語文字判定** | **3 箇所 + 直書き** (`snapshot/ocr.rs:1337`, `harness/routing.rs:4`, `document/layout/text.rs:70`, `snapshot/patch.rs:344,1170`) | 各モジュールで Unicode 範囲定義が微細に異なります。 |
| **モード enum (`Mode` vs `ModeId`)** | **2 種類** (`storage/sessions.rs` `Mode` vs `harness/types.rs` `ModeId`) | `turn_config.rs:325-339` が毎回 1:1 変換関数を通しています。 |
| **トースト状態マシン** | **3 箇所** (`Workspace`, `DocumentView`, `SettingsView`) | `toast` + `toast_seq` + 4.5〜6 秒自動消去タイマーを 3 回コピペ。 |
| **確認ダイアログ実装** | **5 系統** (`settings/` だけでも `dialog_prompt`, `speech`, `appearance`, `snapshot`, `providers/local_models`) | それぞれ独立したフラグと閉じ忘れ防止コードを持っています。 |
| **Tokio→GPUI 非同期ブリッジ** | **30 箇所** (`settings/` だけで `cx.spawn` 25 + `spawn_in` 5) | `JoinError` の潰し方が 4 パターンあり、エラー握り潰し箇所もあります。 |
| **検索欄・スクロール・サブページヘッダー** | 検索欄 **4 箇所** / スクロール枠 **6 箇所** / サブページヘッダー **5 箇所** | アイコンサイズ・余白・フォーカス枠・`parts::input_shell` 利用有無が不一致。 |
| **スタイルマーク描画 (`StyleMark`)** | **4 箇所** (`workspace/conversation.rs:546`, `message/translation.rs:52`, `settings/pages/styles/mod.rs:271,604`) | パースとバッジ生成を各所が個別実装。 |
| **その他小重複** | `updater.rs:464` (`hex_lower` が `crate::hex_lower` と重複)、`byok/http.rs:414` (RFC 3986 パーセントエンコード手書きが `percent-encoding` クレートと重複) | 既存依存・ユーティリティの未使用。 |

### 2.6 旧 Tauri アプリ (`backup/`) の名残とデッドコード

- **ドキュメント／コメントの残骸**: `crates/` 内に `backup/` への言及が **12 箇所**（`components/*`, `settings/parts.rs`）、`AGENTS.md`・`Cargo.toml` にも参照が残存。`installer/README.md:62` は「更新確認時はブラウザを開くのみ」という古い記述のままです。
- **使用されていない死んだコード・フィールド**:
  - `SnapshotLanguageSelection` (`snapshot/state.rs:41-48`、参照 0)
  - `EngineInfo.group` (`tts/engine.rs:119,270`、常に `"api"`)
  - `SpeechEngineMeta::needs_voice_selection` の `!= "engine"` 分岐と `engine_controls` (`speech_controller.rs:113-115,497-499`, `pages/speech/page.rs:433,575,688,742-749`)
  - `LanguageTier` (`language.rs:2-7,15`)
  - `Model.supports_pdf` (`turn_config.rs:44,124,253-262,283`)
  - `EmptyHeadline.mode` (`components/rotating_text.rs:86-87`)
  - `_DURATION_CHECK` (`components/progress.rs:125-126`), `_PERIOD_CHECK` (`components/gradient_text.rs:92-93`)
  - `PdfDocument::render_translated_page` (`document/mod.rs:176-186`、参照 0)
  - `UpdaterBackend::apply_on_exit` (`updater.rs:104,351-353`)
  - `ProviderFile::api_key: Option<()>` (`storage/providers.rs:23-24`)
  - `strip_siwc_unsupported_fields` (`byok/providers/openai.rs:64-89,111` — 空オブジェクトに近い構築直後の `body` から未挿入キー 16 個を削除)
  - `Patch::status` / `STATUS_BG` / `STATUS_FG` (`snapshot/patch.rs:32-35,1117-1154` — テスト専用なのに本番レイアウトに `h == 0` 分岐を強制)

---

## 第 3 部: モジュール別の詳細調査結果

### 3.1 `crates/mumo-core`: `byok`, `storage`, `tts`

- **統計**: `byok/` 21 本番ファイル (6,347L) + 12 テスト (2,299L) / `storage/` 6 本番 (1,264L) + 4 テスト (576L) / `tts/` 15 本番 (1,622L) + 6 テスト (660L)。
- **`byok/http.rs` (502L) & `byok/stream/`**:
  - `completion.rs:116-127` と `models/mod.rs:73-89` が同じ 4 段階のトランスポート準備を重複実行。
  - 送信ラッパーが `send_post_json` / `send_get_json`（`http.rs:448-499`、サイズ上限なし）と `send_post_stream`（`stream/mod.rs:120-145`）に 3 分裂し、前者だけ `AuthMode` を渡さないため OAuth 401 検出が破綻しかけています。
  - プロトコル処理が「テキスト本文構築 (`providers/*.rs`)」「添付画像・PDF の `Value` 直接書き換え (`stream/mod.rs:69-111`)」「SSE 解析 (`stream/sse.rs:63-153`)」の 3 層に分断され、`openai.rs` / `anthropic.rs` / `gemini.rs` / `ollama.rs` すべてで `complete()` と `stream_attempts()` が同じ JSON ペイロードと `/v1` フォールバックを二重構築しています。
  - `byok/models/mod.rs:36-43` は `enrich_model` 内で `classify_model` を呼んだ直後に `build_discovered_models` で再度 `classify_model` を呼んで上書きしており、全モデルで分類処理を 2 回走らせています。
  - `byok/keys.rs:90-96` は `.await` が一切ない同期 OS キーリング呼び出しに `pub async fn` を付けており、`byok_store_api_key`（同期）と非対称、かつ `tts/keys.rs:37` のような長さ・制御文字バリデーションがありません。
- **`storage/`**:
  - `storage/sessions.rs` (719L) にモデル定義・並行排他ストア・PDF インライン移行（`L238-250` と `L329-338` で重複）・レガシースキーマ移行（日本語エラー文字列埋め込み）が混在。
  - `ProviderStore`（`storage/providers.rs:43`）が静的グローバル `Mutex` なのに対し、`SessionStore`（`storage/sessions.rs:179`）はインスタンスごとの `Arc<Mutex<()>>` のため、別インスタンス生成時に排他が効かない罠があります。
  - `ProviderStore::delete_with_cleanup`（`providers.rs:217-220`）はロールバック失敗時に元の `cleanup` エラーを捨ててしまいます。
- **`tts/`（良い点と残る改善点）**:
  - `tts/engine.rs`・`tts/service.rs` (94L)・`tts/remote/http.rs` (154L、サイズ上限あり) は手本になる簡潔さ。
  - 一方、`Engine::System` だけ `engines!` 外で 4 箇所特別扱い（`tts/engine.rs:16,25,32,40,233,236`・`tts/mod.rs:48`・`tts/playback.rs:25`・`tts/validate.rs:24-28`）、`Address::LocalHttp` 未検証、`Audio = (Vec<u8>, f32)` の無名タプル、`Request.gemini_provider_id` の汎用型への漏出、`coeiroink.rs` → `voicevox::voices(..., true)` の boolean フラグ結合、`tts/remote/http.rs:64-77` の毎回 `Client::builder()` 生成が残っています。

### 3.2 `crates/mumo-core`: `snapshot/`（11,432 行 — `mumo-core` 最大）

- **統計**: 16 本番ファイル (9,655L) + 10 テスト (1,777L)。`unsafe` **177 箇所**、`#[cfg...]` **171 箇所**（`ocr.rs` 59、`patch.rs` 49）が本番コードに散在。
- **責務過多のモノリシックファイル**:
  - `patch.rs` (1,653L): 5 ドメイン混在。`wrap_lines_with` がループ内で毎回 `LineSegmenter::new_auto` を生成（`L1224`）。
  - `ocr.rs` (1,389L): `SCRIPTS`（`L65-146`）が `models.rs:126-155` の `OPTIONAL_PACKS` と 7 言語パック定義を二重管理。`groups()`（`L1318-1335`）は O(N³) の配列再ラベル実装。`OcrRuntime::is_loaded` は `IdleCache::is_loaded` が `#[cfg(test)]` だけのせいで `#[cfg(not(test))]` 側に同一ロック処理が重複。
  - `snapshot/mod.rs` (1,200L): グローバル状態（`ACTIVE`, `HUD_HWND`, `PANEL_HWND`）＋メインスレッドバウンス（`L148-159`）＋ロックしてキャンセル確認して通知するボイラープレート **8 回以上**＋398 行の `run_translate_task`。
  - `select.rs` (1,014L): `track.rs` が `select.rs` 末尾のウィンドウ列挙関数群に逆依存。`open_windows()` は 139 行の手動ウィンドウ破棄クリーンアップ。
  - `overlay.rs` (783L) + `overlay/shaping.rs` (758L): 枠線ウィンドウと本文オーバーレイが `OverlayUi` に同居。テキスト選択ドラッグの毎ピクセルで `present_overlay` が `DibSurface`・D2D ブラシ・`IDWriteTextLayout` を全再生成。
  - `models.rs` (802L): 91 行の手書き YAML パーサー、`download_one` で `drop(file.into_std().await)` を 5 回手書き、3 つの静的ロック協調。
  - `inpaint.rs` (242L): 208 MB モデルのメモリリークに加え、`repair_patch` がパッチごとに `ThreadPool::with_num_threads(2)` を新規生成（`L163`）。
- **Win32 FFI の重複**: `below_hud()`（`select.rs:390` vs `overlay.rs:151`）、`dpi_at_region()`（`select.rs:272` vs `overlay.rs:271`）、LPARAM 座標展開、`wide_z()`、`DibSurface`（`surface.rs` vs `screen.rs` の `CaptureHandles`）、`COLORREF` 変換（4 箇所）、`CreateWindowExW` + `WDA_EXCLUDEFROMCAPTURE`（6 箇所）、6 つの独立 `AtomicIsize` HWND 管理、NumPad/`VkKeyScanW` 二重記述（`hotkey.rs`）。

### 3.3 `crates/mumo-core`: `harness/`（5,880 行）

- **統計**: 14 本番ファイル (4,336L) + 8 テスト (1,544L)。
- **翻訳専用ローカルモデルの 3 重分岐とバグ**: `Profile::{Plamo, Hunyuan, TranslateGemma, Index}` と `uses_plamo_ollama_template()` の 5 分岐が `translate.rs:269-392`・`review.rs:154-196`・`capture.rs:630-675` に 3 重実装され、さらに `stream.rs:233-241` まで `system_prompt` の文字列（`"English" | "Japanese"`）を見てガードレール回避を判定しています。その結果、前述の `capture.rs` 用語集バグに加え、ISO 言語コード長上限（無制限 vs 16 vs 8）、TranslateGemma プロンプト 3 重コピペ、`capture.rs:679` のガードレール未通過、英語モードでも日本語フォールバックを返す箇所（`review.rs:274`, `learn.rs:230,291,324,345`）が生じています。
- **プロンプト構築と JSON パースの冗長性**:
  - 8 箇所のプロンプト関数で `WRITING_STYLE`・`CONVERSATION_HISTORY`・`GLOSSARY`・`"自動判定"` 分岐が反復し、`talk.rs` が `learn.rs` から、`learn.rs`/`review.rs` が `translate.rs` からヘルパーを借用する依存絡まりが発生。
  - `capture.rs` の `translate_batched` は 2 段階のリトライ（`run_json_task` の修復呼び出し × 温度 `[0.15, 0.0]`）で最大 **4 回/チャンク** LLM を呼び、`translate_batched` と `translate_per_block` で同じ `FuturesUnordered` + `VecDeque` ワーカーキューを重複実装し、`too_many_arguments` を 4 関数で抑制しています。
  - JSON 抽出 (`extract_json_candidate`) が `'` を文字列区切り扱いして括弧対応を誤るリスクがあり、各パーサーに計約 **250 行**の手動 `.get().and_then(Value::as_str)` が並びます。また `guardrails::check_json` は JSON 内の文字列リーフごとにシステムプロンプト全体の 10-gram `HashSet` を毎回再構築しています。
- **追跡しにくいルーティング＆バッファリング**:
  - ターンルーティングが `turn.rs:122-160`（6 つの真偽値・Option）↔ `routing.rs`（`is_local` 判定 2 回コピペ）↔ `guardrails.rs:92-165`（`route: bool` で 1 語/JSON を切替）を行き来します。
  - `stream_text`（`stream.rs:211-275`）は名前と裏腹にガードレール検証完了まで全応答をバッファリングし最後に 1 回だけ `Delta` を流します。`ModeExecConfig`（15 フィールド）と `RunTurnInput`（17 フィールド）も全モードの項目が平坦に並んでいます。

### 3.4 `crates/mumo-core`: `document/`（3,390 行）

- **統計**: 11 本番ファイル (3,031L) + 1 テスト (359L)。
- **PDF 処理・組版・翻訳の課題**:
  - `preview.rs` の `render_page_preview` と `prepare_translated_page` が同じ単ページ分離→再構築処理（`mod.rs:108-119` 含む）を重複。ページツリー `Parent` 辿りも `redact.rs:51` と `preview.rs:201` で重複、`128 * 1024 * 1024` 上限も 3 箇所に直書き。
  - `redact.rs:142-337` の `Walker` は `Pass::Mark` と `Pass::Remove` が同一順序で走ることへの暗黙依存。上下反転座標変換も `extract.rs:64` と `export.rs:222` に離散。
  - `fonts.rs` (457L): 空のユニット構造体 `struct FontCache;` なのに `&mut self` を取り、実体はグローバル `OnceLock<RwLock<GlobalFontCache>>`。しかも `bytes` と `embeddable` の 2 マップに重複保持＋4 段ネスト＋`FontSet::measurer()` がブロックごとに **2 回** `rustybuzz::Face` を再パースし、`typeset.rs:28-35` もブロックごとに `LineSegmenter` 等を再生成します。
  - `layout.rs` (439L): ページごとに `page_lines()` を 2 回呼び、14 個以上の無名マジック閾値と O(N²) 走査を持ちます。`document/types.rs` は `snapshot/patch.rs` に型があるフォントファミリや配置を `String` で保持。
  - `document/translate.rs` (294L): 段落ごとに `byok_run_turn` を呼ぶため毎回 `reqwest::Client` 生成・`prepare_target()` 実行・空 `mpsc` チャンネル破棄が走ります。また `alternative == true` 経路は `harness::guardrails` や `strip_think_blocks` を迂回して `byok_complete` を直接呼んでいます。

### 3.5 `crates/mumo-core`: `theme/`, `updater.rs`, `markdown.rs`, その他

- **`theme/` (1,897L)**: `marketplace.rs:359-366` が `Value` → `.to_string()` → JSONC 除去 → 再パースという無駄な往復を実行、`Manifest::is_color_theme` は `categories.first()` のみ確認。`ThemeToken::name` は毎回 `format!("{self:?}")` し、`read_mumo_side` も毎回 `serde_json::from_value` しています。`theme/` の警告・エラーは日本語（`parse.rs` 17 箇所等）と英語（`marketplace.rs`）が混在。
- **`updater.rs` (486L)**: `UpdaterBackend` トレイトが実質迂回されており（`about.rs` が具体型 `GitHubReleasesBackend::portable()` 等を直呼び）、`apply_on_exit` も未実装の死んだメソッド。`download_update` 内の `std::fs` 同期書き込み、独自 `hex_lower`（`crate::hex_lower` 重複）、PowerShell インラインスクリプト内の `HKCU:\Software\Mumo\Setup` 等インストーラーとの暗黙契約を抱えています。
- **`markdown.rs` (478L)**: ストリーミングの毎ティックで `repair_cjk_emphasis` と `parse_markdown` が `pulldown_cmark::Parser` を **2 回フル走査**します（`*` / `_` 不在時のスキップなし）。`repair_fences`・`take_alert`・`Examples` 結合条件に理由コメントが不足。
- **`quiz.rs`, `language.rs`, `style.rs`**: `quiz.rs:109` の `"undefined"`、`language.rs` の死んだ `LanguageTier`、`style.rs`（`JAPANESE_FORMS`）と `mumo-ui/src/preferences.rs`（`DEFAULT_JAPANESE_FORM`）の定義分断。

### 3.6 `crates/mumo-ui`: `settings/**`（プロバイダー除く）& `speech_controller`

- **統計**: `settings/` 全体で本番 **16,506 行**（プロバイダー除く監査対象と `speech_controller*` で **12,940 行**、うち Speech UI 関連計 **3,448 行**）。
- **`SettingsView` シェルの構造負荷**:
  - 新規セクション／サブページ追加時に **10 箇所**の手動登録が必要（`section.rs`, `mod.rs` の 7 箇所、`panel.rs` の深度計算とオーバーレイ連鎖、`search.rs`）。
  - `navigate()`（`mod.rs:359-405`）と `close()`（`L407-447`）でリセット対象が非対称。
  - `Form` / `begin_form` / `field` / `setting_row` は `glossary.rs` 専用と化しており、マジックインデックス `0, 1, 2` や二重枠線バグ（空検索時）を発生させています。
  - `about.rs`・`glossary.rs`・`styles/mod.rs` 等が `use crate::settings::*;` でグロブインポートするため、`settings/mod.rs` 先頭に同ファイル自体では未使用の **9 個の import** が放置されています。
- **`settings/search.rs` (554L)**:
  - `SEARCH_ENTRIES: [SearchEntry; 19]` が日英キーワードを手書き二重管理しており、`aniwaffle` のように最新エンジンが既に漏れています。
  - `open_search_result` は 24 項目中 19 項目で `self.search_item` をセットしますが、実際に参照して強調表示するのは `General`（`SettingItem::render`）だけで、残り 19 項目は無効果。`DynamicChoice`（表示言語）も検索対象外です。
- **Speech UI（`pages/speech/**` 2,388L + `speech_controller*` 1,060L）**:
  - `mumo-core::tts` がせっかく型安全な `EngineInfo` を返しているのに、`speech_controller.rs:36-116` が `SpeechEngineMeta` へ変換して `kind`・`voice_mode`・`address` を**文字列へ逆戻り**させています（これが原因で到達不能な `voice_mode != "engine"` デッドコードが発生）。
  - `pages/speech/mod.rs:87-152` に `tts/remote/http.rs` と重複する 66 行の URL 手書きパーサーが存在。
  - OS ボイス状態が `SpeechController` と `SpeechState.os_voices` に二重保持。言語削除時に `SpeechState._subs` から購読を解放せずリーク。`settings.providers.*` の i18n キーや `"provider-*"` ElementId を流用。`connections.rs:229-273` では借用回避のため 12 要素タプル分割を実施。
- **個別設定ページ**:
  - `appearance/` (3,177L): 60 個の `InputState`＋購読を事前一括生成、`export_theme_json` が `Debug` 文字列整形依存、`refresh.rs`/`marketplace.rs` がエラー詳細を握り潰し。
  - `styles/` (1,446L): `MarkPicker::render` が毎フレーム全 1,800 絵文字／1,500 アイコンを検索しクリック時にも再検索、かつ `render` 内で `cx.notify()`。`style_editor_subpage` だけ保存ボタンをフッターではなくスクロール本文内へ配置。
  - `snapshot/` (1,192L): `snapshot_dialog` の `open::that` が同期ブロッキング、`ocr` 状態が `SnapshotUiState` 外の `SettingsView` 直下に分離。
  - `about.rs` (508L): `about` / `about_busy` / `about_update` の 3 フィールド重複。`glossary.rs` (335L): バリデーションエラー時に該当欄へフォーカスしない。

### 3.7 `crates/mumo-ui`: `workspace`, `message`, `composer`, `turn_config`, `document`

- **統計**: 30 本番ファイル **16,313 行**（+ テスト 869 行）、100 行超の関数が **37 本**。
- **`workspace/` (7,594L)**:
  - `self.mode = ...` の直接書き換えが **4 ファイル**に散らばり、副作用（引用・添付クリア）が不揃い（`reply.rs:800` の引用切替で Talk 側へ行く際に PDF 添付が残る等）。
  - `workspace/mod.rs:306-330` と `354-377` で 23 行の `SettingsChange` ハンドラを完全コピペ。
  - 「オーバーレイが開いて操作ブロック中か」の判定が 4 ファイルで微妙に異なる条件で重複。
  - `new_session` / `load_session` が `diff_shown` / `back_open` / `reply_arrival` をクリアせずアプリ終了まで蓄積。
  - `Workspace::message`（`reply.rs:130`）が毎フレーム・メッセージごとに `collect_style_marks(&self.settings)` でスタイル一覧＋JSON 再構築を実行。
  - `needs_composer_refresh` フラグ経由で `render()` 内に子エンティティ更新を持ち込み。`Dialog` は 3 ページ分のフィールドを平坦保持し `unreachable!()` を含みます。
- **`message/` (3,950L)**:
  - 15 フィールドの `MessageState` に文書・差分・音声・学習・逆翻訳用 `ScrollHandle` をすべて詰め込み。`translation.rs:304-415` が `Workspace` の `chat_scroll` を 16ms タイマーループで直接操作して自動スクロールと競合、またレンダリング時に `<TARGET_TEXT>` タグを除去（本来は `mumo-core` 側の責務）。
  - `correction.rs` と `translation.rs` で箇条書きノート・アクションバー（コピー/読み上げ/調整/質問ボタン）を重複実装しつつアイコン・フォントウェイトがズレ、さらに `markdown.rs:364-378` の例文コピーボタンにはコピー完了アニメーションがありません。
- **`composer/` (1,963L) & `turn_config*` (718L)**:
  - `turn_config.rs` (656L) が 5 責務（カタログ読込・モデル解決・JSON ヘルパー・Harness 入力構築・Snapshot 設定構築）を兼務。ローカルモデル能力判定（`"plamo"` / `"hunyuan"` / `"index"`）が `turn_config.rs`・`workspace/conversation.rs`・`dialog/mode.rs` の 4 箇所に分散。
  - `ComposerDisplay`（23 フィールド）が `[_; 6]` の並列配列 3 本を `PickerKind` 添字で同期管理し、さらに `workspace/conversation.rs:786` が付与した `ui_text!("common.translation_only")` を `composer/mod.rs:342` が**ローカライズ文字列比較**で解釈する脆いプロトコルを採用。
  - `update_display` ごとに全 6 個のピッカーを無条件再同期。`pickers.rs:305-456` は `if is_model` 分岐を 7 回繰り返す 152 行・10 引数の巨大関数。`mode_switch.rs:36-52` は毎フレーム `shape_line` を実行。
- **`document/` (2,088L)**:
  - `editor.closing` が閉じた後も残り続け毎フレーム描画計算を実行。`pages.rs:229,286,138,322` に描画中のタスクキャンセル・スクロール更新・`prepaint -> defer -> notify` 暗黙ループが集積。`editor.rs:519` がローカライズ文字列を ElementId に使用、`pages.rs:456` に直書き hex `rgb(0x555555)`。

### 3.8 `crates/mumo-ui/components`・ルートファイル・`mumo-app`・`xtask`・`installer`

- **`components/`（監査分 21 モジュール・4,966L）**:
  - `list_popover` (912L) は高さ定数群と View スタイルの数値同期が暗黙前提、文字列 `.to_lowercase()` を 1 キー入力につき各項目 3 回割当、独自ビューポート反転実装。一方 `select.rs` (347L) はキーボード操作も反転計算もなく丸み値も不一致。
  - `assistant_avatar` (748L) はまばたきタイマーが親ビュー全体を再描画（`cx.notify(window.current_view())`）、SVG パスを毎フレーム再変換、`worried(false)` が手書き座標コピー。
  - `tooltip.rs` (474L) は自前のグローバルキー監視と `TooltipFocusScope` を持ち、`lib.rs:40-42` で設定した `TooltipDefaults` が実質無効。呼び出し側の `.relative()` を暗黙要求。
  - `rotating_text.rs` (500L) は `motion::EASE_OUT` と同名・別値の `EASE_OUT` を定義（`DESIGN.md:90` 違反）、`Instant::now()` 直後の `elapsed().as_nanos()` を乱数シードに使い実質 PID のみに依存、国旗文字列による RTL/スクリプト判定をハードコード。
  - `snapshot_download.rs` が **`src/snapshot_download.rs` と `src/components/snapshot_download.rs` の 2 ファイルに分裂**し `"prepare"`/`"verify"` の生文字列で連携。`components/mod.rs:26-32` の `keyed_id` が毎描画 `format!("{id:?}")` をヒープ割当。非活性不透明度（`0.38`/`0.45`/`0.50`/`0.55`）やコールバック命名（`on_toggle`/`on_change`/`on_select`）・`Fn(&(), ...)` 引数も不統一。
- **`mumo-ui` ルート & `assets/`**:
  - `assets/phosphor.rs` が **1.97 MB** 分の TTF 4 書体をバイナリ埋め込み（`Bold` は 1 箇所・`Light` は 2 箇所しか使われていない）＋実行時に `ttf_parser` → SVG 文字列 → `resvg` 再パース。`assets/icons/rotating/*.svg` は `rotating_svg`/`spinning_svg` が `&'static str` しか受けないためだけに 4 アイコンを重複保持。
  - `motion.rs` (336L) にアニメ曲線と `mix_palette`（58 行のトークン全列挙）が混在。`diff.rs` (183L) と `preferences.rs` (38L) は UI 非依存の純ロジック／共有定数であり `mumo-core` 側にあるべき構造。`titlebar.rs:63` が `WindowControlArea::Close` ではなく文字列 `"close"` で判定。
- **`mumo-app/` (2,418L)**:
  - `capture_hud_window*` (1,895L) で `Hud` と `Panel` が互いのプライベートフィールドを直接読み書きし、`snapshot::set_hud_expanded` を 3 箇所から更新。`UiEvent` が `install` と `Hud::event` に半々に割れ `unreachable!()` で連結。`Panel` が `components/tooltip.rs` や `mumo-ui` のフォントフォールバック（日本語フォント指定）を使わず `"Figtree"` のみ指定し、ピッカー切替時にフッターアイコンをリセット漏れ。disabled ボタンに `.opacity(0.5)` を二重掛け（実効約 `0.19`）。
  - `tray.rs:25-66` に「トレイアイコン」「単一インスタンス起床サブクラス」「クローズ抑止」が結合され、トレイ初期化失敗時に他機能も道連れ。起動時ロケールが英語切替に追従しない。`main.rs:55-86` に起動時ウィンドウフォーカス競合リスクと `snapshot::shutdown()` の二重登録（`capture_hud_window.rs:89`）。
- **`xtask/` (189L) & `installer/`**:
  - `xtask/src/dev.rs` に Ctrl+C ハンドラがなく Windows 上で `mumo-dev.exe` が孤児プロセス化しやすい。また `crates/xtask/` 自体の変更でもアプリ再ビルドが走ります。
  - `installer/` は `ja-JP` / CP932 固定で英語インストーラー未対応。`updater.rs` との暗黙契約（レジストリキー・ファイル名・`/updateonly /R /norestart`）が `xtask/src/main.rs`・`updater.rs`・`Mumo.Setup` に分散。

---

## 第 4 部: 優先度付きリファクタリング方針（P0 → P3）

### P0: 低リスクで即効性の高い不具合・ドリフト修正

1. **プロバイダー設定のコア／UI 不整合修正**:
   - `presets.rs:99` の Anthropic URL を `https://api.anthropic.com/v1` に揃える（または `byok/providers/anthropic.rs` で `ProviderKind::Anthropic` も安全に `/v1` 正規化）。
   - `components/provider_options.rs:51-60` の `requires_api_key` に `ProviderKind::AnthropicCompat` を含める（理想的にはコアの `key_optional` を公開して参照）。
2. **Capture / Inpaint / Speech / Document / HUD の実バグ修正**:
   - `harness/capture.rs:531-542` の PLaMo 用語集を「一致フィルタ後に `.take(12)`」へ修正、Hunyuan/Index にも `glossary` を渡す。
   - `snapshot/inpaint.rs` に `IdleCache` による自動アンロードを入れ、208 MB 常駐リークを解消。
   - `tts/remote/http.rs::endpoint()` で `Address::LocalHttp` のループバック限定を検証。
   - `settings/mod.rs:476-520` の `back()` に全エディタの `is_composing()` と `busy` ガードを追加。
   - GPUI の ElementId 衝突（`markdown.rs`, `document/pages.rs:491`, `styles/mod.rs:169`）と `message/quiz.rs:160` 境界チェック、`document/mod.rs` vs `editor.rs` の 640–739px 重なり、`capture_hud_window/view.rs` の `Command::Translation` ホバー漏れ＆アイコン分類ミス、`native.rs` の `WM_NCDESTROY` サブクラス解除を修正。
   - `background_layer.rs` の毎フレーム `fs::metadata` と UI スレッド同期画像デコードを撤去し、`background_image.rs` の `"avif"` 許可を `Cargo.toml` と整合。
   - `i18n.rs:12-25` の `ui_fmt!` を `$crate::ui_text!` へ修正し、`ByokErrorKind::strip_prefix` に `HARNESS_*:` を追加。

### P1: コントリビュート性・プロバイダー登録体験を劇的に改善する構造整理

1. **`byok` を `tts::EngineSpec` 型の宣言テーブル（`ProviderSpec` + `ProviderTransport`）へ刷新**:
   - `ProviderKind::spec()` に既定 URL・プロトコルヘッダー・認証方式・`key_optional`・`drops_temperature`・`supports_pdf`・`is_local`・カタログキーを集約して `pub` 公開し、UI 側の重複判定を全廃。
   - 添付エンコードと SSE パースを各プロトコルモジュール（`openai`, `openai_responses`, `anthropic`, `gemini`, `ollama`）へ統合し、`complete`/`stream` で共通のペイロードビルダーを利用。
   - `FetchModelsInput` / `ProviderTarget` / `CompleteInput` 共通の `ProviderTransport` 構造体を切り出し、`http.rs` の 3 つの送信ラッパーを `AuthMode` 伝播＆サイズ上限付きの 1 関数へ統合。
2. **UI 側プロバイダー知識を `crates/mumo-ui/src/providers/` へ集約（レイヤリング正常化）**:
   - `presets.rs`・`auth_ui.rs`・`ProviderOptions`・型付き `ProviderFile` 読み書き・接続テスト/保存/OAuth 実行ロジックを `settings/pages/providers/` から独立モジュールへ移設。
   - `PRIMARY_PRESETS` / `OTHER_PRESETS` の固定長配列を単一スライス `PRESETS: &[ProviderPreset]`（`tier`, `is_local_server`, `multi_instance`, `api_key_guide`, `key_placeholder`, `logo`, `search_keywords` を内包）へ統合し、**「プリセット 1 件追加＝原則 1〜2 ファイル編集」** へ短縮。
   - `settings/parts.rs` の汎用カード／ロゴ部品を `components/` へ下げ、`components -> settings` の逆依存を解消。
3. **Settings と Onboarding のプロバイダー／ロール設定 UI を共通コンポーネント化**:
   - `PresetChooser`, `OAuthConnectionCard`, `GatewayIdentityFields`, `RoleModelsSection` 等を共有し、約 1,500 行の重複とドリフトを解消。
4. **型なし JSON バッグの段階的な型付け**:
   - `ProviderFile`・`SettingsFile`・`Reply` に型付き構造体／Enum を導入し、`turn_config.rs` の手動 `Map` 生成や UI 側 86 箇所の `reply["..."]` と毎フレーム `from_value` を廃止。

### P2: 保守性・認知負荷を下げる巨大ファイル／巨大関数の分割

1. **`SettingsView` のページライフサイクル分離**: セクション単位のトレイト／サブ状態（`on_enter`, `on_leave`, `on_locale_change`, `is_composing`, `back`）へ責務を移し、10 箇所の手動登録と単一 `ConfirmDialog` への統合を実現。`Form`/`setting_row` は `GlossaryEditor` へ移行して廃止。
2. **Speech UI のスリム化（3,448L 削減）**: `SpeechEngineMeta` による文字列化を廃止して `mumo_core::tts::{Engine, EngineSettings, Address, ...}` を直接使用。`speech_page` (714L) はサブページ早期リターンとセクション分割、OS ボイス状態の `SpeechController` 一本化を実施。
3. **`Workspace` / `Message` / `DocumentView` の分割**: `Workspace` の 65 フィールドを `SidebarState` / `ChatViewportState` / `DraftStaging` / `ReplyUiState` へ整理し `Workspace::render` (826L) を機能別ヘルパーへ分割。`MessageState` をスリム化して `note_list` / `card_action_bar` を共通化。
4. **`mumo-core` 巨大モジュールの分割**:
   - `byok/oauth.rs` (1,562L) → `oauth/{types, store, jwt, flow}.rs`
   - `harness/` → `local_translation::build_prompt` 統一、`PromptBuilder`、ガードレール `n-gram` 事前構築、`capture.rs` コンテキスト構造体化
   - `snapshot/` → `patch/{mod, glyphs, wrap, layout}.rs`・`ocr/{engine, paragraphs}.rs`・共通 `snapshot/win32.rs`（`Hud` 含むウィンドウ登録統一）
   - `document/` → `fonts.rs` の `FontCache` 整理とブロック毎パーサー再生成排除、`translate.rs` の `Client`/`PreparedTarget` 再利用

### P3: 開発体験とコード衛生の継続改善

1. **i18n キー名の意味化・整理**: 89 箇所の連番キー（`label_2..8` 等）と関数名依存キーを順次リネームし、51 個のデッドキーを削除、ビルド時（`build.rs`）に不足訳の警告を出す仕組みを追加。
2. **`mumo-core` エラーの型付けと日本語直書き解消**: 582 行のコア内日本語文字列（特にエラー・警告・プロトコル定数）を型付きエラー／定数へ置き換え、`mumo-ui/locales/` 側で表示文言を解決。
3. **横断インフラ共通化**: `IdleCache<T>`, `net::is_loopback`, `ThemePalette::is_dark`/`lerp` (`color_tokens!` マクロ活用), `ToastController`, `components::ProviderLogo`, `rotating_svg(PhosphorIcon)`（`assets/icons/rotating/` 削減・フォントサブセット化検討）。
4. **残骸・開発ツールの整備**: `backup/` コメント整理、死んだ型・定数削除、`xtask dev` の Ctrl+C 時子プロセス終了と監視範囲適正化、`installer/README.md` 更新。

---

## 付録: リポジトリ内の良い設計パターン（今後のリファクタリングの模範）

今後コードを整理・統一する際に、本リポジトリ内でそのまま手本にできるクリーンな実装例です。

- **`crates/mumo-core/src/tts/engine.rs`**: `engines!` マクロ + `EngineSpec` + `Catalog<T>` による単一箇所登録パターン（`Engine::System` の特別扱いと日本語直書きを除けば、AI プロバイダー刷新の最良テンプレート）。
- **`crates/mumo-ui/src/settings/pages/general.rs` & `crates/mumo-ui/src/settings/items.rs`**: 宣言的 `SettingItem` 定義（`DynamicChoice` の検索対象化だけ補えば、他設定ページのボイラープレート削減の模範）。
- **`crates/mumo-core/src/storage/atomic.rs` (60L)**: 一時ファイル書き込み → `sync_all` → アトミック置換の単一責務ユーティリティ。
- **`crates/mumo-core/src/tts/service.rs` (94L)**: 競合しない再生ジョブ調停と明確な状態遷移。
- **`crates/mumo-core/src/tts/remote/http.rs` (154L)**: `IpAddr::is_loopback()`・リダイレクト抑止・レスポンスサイズ上限を備えた防御的 HTTP クライアント層。
- **`crates/mumo-core/src/storage/session_pdfs.rs` (71L)** / **`byok/managed_local/gguf.rs` (132L)** / **`byok/managed_local/job.rs` (182L)** / **`test_http.rs` (100L)**: 境界チェック・RAII 解放・単一責務が徹底された小規模モジュール群。
