use super::{
    SettingsSection, SettingsView, items::SettingItem, pages::general::GENERAL_ITEMS, parts,
};
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::button::row_button,
    providers::{OTHER_PRESETS, ProviderPreset},
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Focusable as _, Hsla, IntoElement, ParentElement, Styled,
    Window,
    base::input::{Input, InputAccessibility, InputEvent, InputState},
    div, px, rgb,
};
use mumo_core::{
    byok::MANAGED_LOCAL_PROVIDER_ID,
    tts::{EngineInfo, tts_engines},
};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchTarget {
    Section(SettingsSection),
    LocalModels,
    Provider(&'static str),
    LocalServers,
    OtherProviders,
    SpeechEngines,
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
                || self.target.matches_catalog(word)
        })
    }
}

impl SearchTarget {
    fn matches_catalog(self, word: &str) -> bool {
        let matches_preset = |preset: ProviderPreset| {
            [preset.preset_id, (preset.name)()]
                .into_iter()
                .chain(preset.search_keywords.iter().copied())
                .any(|term| term.to_lowercase().contains(word))
        };
        match self {
            Self::Provider(id) => ProviderPreset::by_id(id).is_some_and(matches_preset),
            Self::LocalModels => {
                ProviderPreset::by_id(MANAGED_LOCAL_PROVIDER_ID).is_some_and(matches_preset)
            }
            Self::LocalServers | Self::OtherProviders => OTHER_PRESETS
                .iter()
                .copied()
                .filter(|preset| preset.is_local_server == (self == Self::LocalServers))
                .any(matches_preset),
            Self::SpeechEngines => {
                static ENGINES: OnceLock<Vec<EngineInfo>> = OnceLock::new();
                ENGINES.get_or_init(tts_engines).iter().any(|engine| {
                    [engine.kind.id(), engine.settings.label]
                        .into_iter()
                        .chain(engine.settings.presets.iter().map(|preset| preset.name))
                        .any(|term| term.to_lowercase().contains(word))
                })
            }
            Self::Section(_) => false,
        }
    }
}

static SEARCH_ENTRIES: [SearchEntry; 19] = [
    SearchEntry {
        id: "provider-gemini",
        section: SettingsSection::Providers,
        target: SearchTarget::Provider("gemini"),
        label: || ui_text!("settings.navigation.search_item.provider_gemini"),
        keywords: &[],
    },
    SearchEntry {
        id: "provider-chatgpt",
        section: SettingsSection::Providers,
        target: SearchTarget::Provider("chatgpt-oauth"),
        label: || ui_text!("settings.navigation.search_item.provider_chatgpt"),
        keywords: &[],
    },
    SearchEntry {
        id: "provider-local-models",
        section: SettingsSection::Providers,
        target: SearchTarget::LocalModels,
        label: || ui_text!("settings.navigation.search_item.local_models"),
        keywords: &[],
    },
    SearchEntry {
        id: "provider-local-servers",
        section: SettingsSection::Providers,
        target: SearchTarget::LocalServers,
        label: || ui_text!("settings.navigation.search_item.provider_local_servers"),
        keywords: &[],
    },
    SearchEntry {
        id: "provider-anthropic",
        section: SettingsSection::Providers,
        target: SearchTarget::Provider("anthropic"),
        label: || ui_text!("settings.navigation.search_item.provider_anthropic"),
        keywords: &[],
    },
    SearchEntry {
        id: "provider-other",
        section: SettingsSection::Providers,
        target: SearchTarget::OtherProviders,
        label: || ui_text!("settings.navigation.search_item.provider_other"),
        keywords: &[],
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
        target: SearchTarget::SpeechEngines,
        label: || ui_text!("settings.navigation.search_item.speech_engines"),
        keywords: &["読み上げエンジン", "外部", "音声 api", "tts"],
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
        if !self.navigate(result.section(), true, window, cx) {
            return;
        }
        if let Some(input) = &self.search_input {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.focus.focus(window, cx);
        if let SearchResult::Entry(entry) = result {
            match entry.target {
                SearchTarget::LocalModels => self.open_local_models(window, cx),
                SearchTarget::Provider(id) => self.open_matching_provider(id, window, cx),
                SearchTarget::LocalServers | SearchTarget::OtherProviders => {
                    self.providers.choosing_preset = true;
                    self.providers.other_presets_open = true;
                }
                SearchTarget::Section(_) | SearchTarget::SpeechEngines => {}
            }
        }
        self.search_item = match result {
            SearchResult::Item(item) => Some(item.id),
            SearchResult::Entry(_) | SearchResult::Section(_) => None,
        };
    }

    fn open_matching_provider(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let store = mumo_core::storage::ProviderStore::new(&self.paths);
        let mut saved = crate::turn_config::merged_provider_ids(&store, &self.store.snapshot())
            .into_iter()
            .filter_map(|key| store.load(&key).ok())
            .filter(|file| file.preset_id().unwrap_or(&file.id) == id);
        if let Some(file) = saved.next() {
            // Leave the list visible when the user has several matching accounts.
            if saved.next().is_none() {
                self.open_provider_editor(Some(file), None, window, cx);
            }
        } else if let Some(preset) = ProviderPreset::by_id(id) {
            self.open_provider_preset(preset, window, cx);
        }
    }
}

#[cfg(test)]
mod tests;
