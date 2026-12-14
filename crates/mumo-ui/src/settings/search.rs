use super::{
    SettingsSection, SettingsView, items::SettingItem, pages::general::GENERAL_ITEMS, parts,
};
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::button::row_button,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Focusable as _, Hsla, IntoElement, ParentElement, Styled,
    Window,
    base::input::{Input, InputAccessibility, InputEvent, InputState},
    div, px, rgb,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchTarget {
    Section(SettingsSection),
    LocalModels,
    Provider(&'static str),
    OtherProviders,
}

#[derive(Clone, Copy)]
struct SearchEntry {
    id: &'static str,
    section: SettingsSection,
    target: SearchTarget,
    label: fn() -> &'static str,
    keywords: &'static [&'static str],
}

impl SearchEntry {
    fn matches(&self, words: &[&str]) -> bool {
        let label = (self.label)();
        let section_label = self.section.label();
        let section_subtitle = self.section.subtitle();
        words.iter().all(|word| {
            [self.id, label, section_label, section_subtitle]
                .into_iter()
                .chain(self.keywords.iter().copied())
                .any(|text| text.to_lowercase().contains(word))
        })
    }
}

static SEARCH_ENTRIES: [SearchEntry; 19] = [
    SearchEntry {
        id: "provider-gemini",
        section: SettingsSection::Providers,
        target: SearchTarget::Provider("gemini"),
        label: || ui_text!("settings.navigation.search_item.provider_gemini"),
        keywords: &[
            "gemini",
            "google",
            "ai studio",
            "api key",
            "apiキー",
            "接続先",
            "プロバイダー",
        ],
    },
    SearchEntry {
        id: "provider-chatgpt",
        section: SettingsSection::Providers,
        target: SearchTarget::Provider("chatgpt-oauth"),
        label: || ui_text!("settings.navigation.search_item.provider_chatgpt"),
        keywords: &[
            "chatgpt",
            "openai",
            "oauth",
            "サインイン",
            "ログイン",
            "gpt",
            "接続先",
            "プロバイダー",
        ],
    },
    SearchEntry {
        id: "provider-local-models",
        section: SettingsSection::Providers,
        target: SearchTarget::LocalModels,
        label: || ui_text!("settings.navigation.search_item.local_models"),
        keywords: &[
            "plamo",
            "plamo 3",
            "量子化",
            "quantization",
            "q4_k_m",
            "gguf",
            "hugging face",
            "ローカル",
            "ローカルモデル",
            "ローカルllm",
            "このpcで翻訳",
            "オフライン",
            "llama",
            "qwen",
            "hy-mt",
        ],
    },
    SearchEntry {
        id: "provider-local-servers",
        section: SettingsSection::Providers,
        target: SearchTarget::OtherProviders,
        label: || ui_text!("settings.navigation.search_item.provider_local_servers"),
        keywords: &[
            "ollama",
            "lm studio",
            "lmstudio",
            "ローカル",
            "localhost",
            "接続先",
        ],
    },
    SearchEntry {
        id: "provider-anthropic",
        section: SettingsSection::Providers,
        target: SearchTarget::Provider("anthropic"),
        label: || ui_text!("settings.navigation.search_item.provider_anthropic"),
        keywords: &["anthropic", "claude", "api key", "apiキー", "接続先"],
    },
    SearchEntry {
        id: "provider-other",
        section: SettingsSection::Providers,
        target: SearchTarget::OtherProviders,
        label: || ui_text!("settings.navigation.search_item.provider_other"),
        keywords: &[
            "groq",
            "xai",
            "grok",
            "カスタム",
            "gateway",
            "openai互換",
            "base url",
            "ヘッダー",
            "ほかの接続方法",
        ],
    },
    SearchEntry {
        id: "models-roles",
        section: SettingsSection::Models,
        target: SearchTarget::Section(SettingsSection::Models),
        label: || ui_text!("settings.navigation.search_item.models_roles"),
        keywords: &[
            "モデル",
            "model",
            "翻訳モデル",
            "会話",
            "学習",
            "スナップショット",
            "割り当て",
            "role",
        ],
    },
    SearchEntry {
        id: "snapshot-ocr",
        section: SettingsSection::Snapshot,
        target: SearchTarget::Section(SettingsSection::Snapshot),
        label: || ui_text!("settings.navigation.search_item.snapshot_ocr"),
        keywords: &[
            "画面翻訳",
            "スナップショット",
            "snapshot",
            "ocr",
            "文字認識",
            "キャプチャ",
            "範囲選択",
            "pp-ocr",
        ],
    },
    SearchEntry {
        id: "snapshot-inpaint",
        section: SettingsSection::Snapshot,
        target: SearchTarget::Section(SettingsSection::Snapshot),
        label: || ui_text!("settings.navigation.search_item.snapshot_inpaint"),
        keywords: &[
            "背景補完",
            "lama",
            "inpaint",
            "画面翻訳",
            "スナップショット",
        ],
    },
    SearchEntry {
        id: "speech-rate",
        section: SettingsSection::Speech,
        target: SearchTarget::Section(SettingsSection::Speech),
        label: || ui_text!("settings.navigation.search_item.speech_rate"),
        keywords: &["読み上げ", "音声", "tts", "速度", "rate", "speed"],
    },
    SearchEntry {
        id: "speech-voices",
        section: SettingsSection::Speech,
        target: SearchTarget::Section(SettingsSection::Speech),
        label: || ui_text!("settings.navigation.search_item.speech_voices"),
        keywords: &[
            "音声",
            "os音声",
            "os の音声",
            "読み上げ",
            "テスト再生",
            "試聴",
            "voice",
            "tts",
        ],
    },
    SearchEntry {
        id: "speech-engines",
        section: SettingsSection::Speech,
        target: SearchTarget::Section(SettingsSection::Speech),
        label: || ui_text!("settings.navigation.search_item.speech_engines"),
        keywords: &[
            "読み上げエンジン",
            "外部",
            "voicevox",
            "irodori",
            "coeiroink",
            "gemini tts",
            "音声 api",
            "tts",
        ],
    },
    SearchEntry {
        id: "appearance-colors",
        section: SettingsSection::Appearance,
        target: SearchTarget::Section(SettingsSection::Appearance),
        label: || ui_text!("settings.navigation.search_item.appearance_colors"),
        keywords: &[
            "配色",
            "ライト",
            "ダーク",
            "システム",
            "light",
            "dark",
            "外観",
        ],
    },
    SearchEntry {
        id: "appearance-theme",
        section: SettingsSection::Appearance,
        target: SearchTarget::Section(SettingsSection::Appearance),
        label: || ui_text!("settings.navigation.search_item.appearance_theme"),
        keywords: &[
            "テーマ",
            "theme",
            "マーケットプレイス",
            "marketplace",
            "インポート",
            "プリセット",
        ],
    },
    SearchEntry {
        id: "appearance-background",
        section: SettingsSection::Appearance,
        target: SearchTarget::Section(SettingsSection::Appearance),
        label: || ui_text!("settings.navigation.search_item.appearance_background"),
        keywords: &["背景画像", "壁紙", "不透明度", "background", "wallpaper"],
    },
    SearchEntry {
        id: "styles-custom",
        section: SettingsSection::Styles,
        target: SearchTarget::Section(SettingsSection::Styles),
        label: || ui_text!("settings.navigation.search_item.styles_custom"),
        keywords: &["文体", "トーン", "カスタム文体", "style", "tone"],
    },
    SearchEntry {
        id: "glossary-terms",
        section: SettingsSection::Glossary,
        target: SearchTarget::Section(SettingsSection::Glossary),
        label: || ui_text!("settings.navigation.search_item.glossary_terms"),
        keywords: &["用語集", "訳語", "原語", "辞書", "glossary", "terminology"],
    },
    SearchEntry {
        id: "shortcuts-keys",
        section: SettingsSection::Shortcuts,
        target: SearchTarget::Section(SettingsSection::Shortcuts),
        label: || ui_text!("settings.navigation.search_item.shortcuts_keys"),
        keywords: &[
            "ショートカット",
            "ホットキー",
            "キーバインド",
            "shortcut",
            "hotkey",
            "ctrl",
            "グローバル",
        ],
    },
    SearchEntry {
        id: "about-updates",
        section: SettingsSection::About,
        target: SearchTarget::Section(SettingsSection::About),
        label: || ui_text!("settings.navigation.search_item.about_updates"),
        keywords: &[
            "アップデート",
            "更新",
            "バージョン",
            "ビルド",
            "github",
            "version",
            "update",
        ],
    },
];

#[derive(Clone, Copy)]
enum SearchResult {
    Item(&'static SettingItem),
    Entry(&'static SearchEntry),
    Section(SettingsSection),
}

impl SearchResult {
    fn section(self) -> SettingsSection {
        match self {
            Self::Item(item) => item.section,
            Self::Entry(entry) => entry.section,
            Self::Section(section) => section,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Item(item) => (item.label)(),
            Self::Entry(entry) => (entry.label)(),
            Self::Section(section) => section.label(),
        }
    }
}

fn search(query: &str) -> Vec<SearchResult> {
    let query = query.to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let items = GENERAL_ITEMS
        .iter()
        .filter(|item| item.matches(&words))
        .map(SearchResult::Item);
    let entries = SEARCH_ENTRIES
        .iter()
        .filter(|entry| entry.matches(&words))
        .map(SearchResult::Entry);
    let sections = SettingsSection::ALL.into_iter().filter(|section| {
        let label = section.label().to_lowercase();
        let subtitle = section.subtitle().to_lowercase();
        words
            .iter()
            .all(|word| label.contains(word) || subtitle.contains(word))
    });
    items
        .chain(entries)
        .chain(sections.map(SearchResult::Section))
        .collect()
}

impl SettingsView {
    pub(super) fn init_settings_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let label = ui_text!("settings.navigation.search");
            let mut input = InputState::new(window, cx).placeholder(label);
            input.set_accessibility(InputAccessibility::new(None).with_label(Some(label.into())));
            input
        });
        cx.subscribe_in(
            &input,
            window,
            |view, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    let input = input.read(cx);
                    let query = input.value();
                    if !input.is_composing()
                        && !query.trim().is_empty()
                        && let Some(result) = search(&query).first().copied()
                    {
                        view.open_search_result(result, window, cx);
                    }
                }
            },
        )
        .detach();
        self.search_input = Some(input);
    }

    pub(super) fn settings_search_field(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.search_input.as_ref()?;
        let p = &self.palette;
        let border = if input.focus_handle(cx).is_focused(window) {
            rgb(p.ring.rgb()).into()
        } else {
            parts::surface_border(p)
        };
        Some(
            div()
                .flex_shrink_0()
                .px(px(12.))
                .pb(px(8.))
                .child(
                    parts::input_shell(
                        p,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(icon(I::MagnifyingGlass, 15.)),
                            )
                            .child(div().flex_1().min_w_0().child(Input::new(input))),
                    )
                    .border_color(border)
                    .py(px(6.)),
                )
                .into_any_element(),
        )
    }

    pub(super) fn settings_search_results(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let query = self.search_input.as_ref()?.read(cx).value();
        if query.trim().is_empty() {
            return None;
        }
        let results = search(&query);
        let p = self.palette;
        let list = div().flex().flex_col().gap(px(2.)).px(px(12.)).pb(px(12.));
        if results.is_empty() {
            return Some(
                list.child(
                    div()
                        .px(px(6.))
                        .py(px(8.))
                        .text_size(px(12.))
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(ui_text!("settings.navigation.search_empty")),
                )
                .into_any_element(),
            );
        }
        Some(
            list.children(results.into_iter().enumerate().map(|(index, result)| {
                row_button(
                    ("settings-search-result", index),
                    Hsla::transparent_black(),
                    rgb(p.foreground.rgb()).into(),
                    &p,
                    window,
                    cx,
                )
                .accessibility_label(result.label())
                .w_full()
                .px(px(8.))
                .py(px(6.))
                .rounded(px(8.))
                .text_size(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .child(result.label())
                        .children(match result {
                            SearchResult::Item(item) => Some(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(item.section.label()),
                            ),
                            SearchResult::Entry(entry) => Some(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(entry.section.label()),
                            ),
                            SearchResult::Section(_) => None,
                        }),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_search_result(result, window, cx);
                }))
            }))
            .into_any_element(),
        )
    }

    fn open_search_result(
        &mut self,
        result: SearchResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = &self.search_input {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.navigate(result.section(), true, window, cx);
        self.focus.focus(window, cx);
        if let SearchResult::Entry(entry) = result {
            match entry.target {
                SearchTarget::LocalModels => self.open_local_models(window, cx),
                SearchTarget::Provider(id) => self.open_matching_provider(id, window, cx),
                SearchTarget::OtherProviders => {
                    self.providers.choosing_preset = true;
                    self.providers.other_presets_open = true;
                }
                SearchTarget::Section(_) => {}
            }
        }
        self.search_item = match result {
            SearchResult::Item(item) => Some(item.id),
            SearchResult::Entry(entry) => Some(entry.id),
            SearchResult::Section(_) => None,
        };
    }

    fn open_matching_provider(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        use super::pages::providers::{OTHER_PRESETS, PRIMARY_PRESETS};
        let store = mumo_core::storage::ProviderStore::new(&self.paths);
        let mut saved = crate::turn_config::merged_provider_ids(&store, &self.store.snapshot())
            .into_iter()
            .filter_map(|key| store.load(&key).ok())
            .filter(|file| {
                file.extra
                    .get("presetId")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&file.id)
                    == id
            });
        if let Some(file) = saved.next() {
            // Leave the list visible when the user has several matching accounts.
            if saved.next().is_none() {
                self.open_provider_editor(Some(file), None, window, cx);
            }
        } else if let Some(preset) = PRIMARY_PRESETS
            .into_iter()
            .chain(OTHER_PRESETS)
            .find(|preset| preset.preset_id == id)
        {
            self.open_provider_preset(preset, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_search_finds_providers_local_models_and_other_sections() {
        let gemini = search("Gemini");
        assert!(
            gemini
                .iter()
                .any(|hit| hit.section() == SettingsSection::Providers
                    && matches!(hit, SearchResult::Entry(entry) if entry.target == SearchTarget::Provider("gemini"))),
            "expected Gemini provider entry"
        );

        let chatgpt = search("ChatGPT");
        assert!(
            chatgpt
                .iter()
                .any(|hit| hit.section() == SettingsSection::Providers
                    && matches!(hit, SearchResult::Entry(entry) if entry.target == SearchTarget::Provider("chatgpt-oauth"))),
            "expected ChatGPT provider entry"
        );

        let quant = search("量子化");
        assert!(
            quant.iter().any(|hit| matches!(
                hit,
                SearchResult::Entry(entry)
                    if entry.id == "provider-local-models"
                        && entry.target == SearchTarget::LocalModels
            )),
            "expected quantization query to route to local models"
        );

        let plamo = search("PLaMo");
        assert!(plamo.iter().any(|hit| matches!(
            hit,
            SearchResult::Entry(entry)
                if entry.id == "provider-local-models"
                    && entry.target == SearchTarget::LocalModels
        )));

        let ollama = search("Ollama");
        assert!(
            ollama
                .iter()
                .any(|hit| hit.section() == SettingsSection::Providers)
        );

        let lmstudio = search("LM Studio");
        assert!(
            lmstudio
                .iter()
                .any(|hit| hit.section() == SettingsSection::Providers)
        );

        let speech = search("音声");
        assert!(
            speech
                .iter()
                .any(|hit| hit.section() == SettingsSection::Speech)
        );

        let shortcuts = search("ショートカット");
        assert!(
            shortcuts
                .iter()
                .any(|hit| hit.section() == SettingsSection::Shortcuts)
        );

        let snapshot = search("画面翻訳");
        assert!(
            snapshot
                .iter()
                .any(|hit| hit.section() == SettingsSection::Snapshot)
        );

        let tray = search("トレイ");
        assert!(tray.iter().any(|hit| matches!(
            hit,
            SearchResult::Item(item) if item.id == "minimizeToTray"
        )));
    }
}
