use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, Focusable as _, FontWeight,
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window,
    base::input::{Input, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mumo_core::{
    byok::{
        keys::byok_store_api_key,
        models::{byok_fetch_models, byok_test_connection},
        types::{AuthMode, FetchModelsInput, NameValuePair, ProviderKind},
    },
    storage::{ProviderFile, ProviderStore},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, SelectOption, mumo_button, mumo_icon_button, mumo_select,
        reveal::reveal_lazy,
    },
    motion::{hover_bg, rgba_alpha},
    settings::{
        SettingsChange,
        parts::{field_label, group_surface, input_shell, logo_tile, row_copy, surface_border},
    },
    turn_config::fetch_models_input,
};

use super::{OnboardingView, Step};

#[derive(Clone, Copy)]
pub(super) struct OnboardingPreset {
    pub(super) id: &'static str,
    pub(super) name: &'static str,
    pub(super) kind: ProviderKind,
    pub(super) default_url: &'static str,
    pub(super) is_gateway: bool,
}

pub(super) const ONBOARDING_PRESETS: [OnboardingPreset; 8] = [
    OnboardingPreset {
        id: "openai",
        name: "OpenAI",
        kind: ProviderKind::Openai,
        default_url: "https://api.openai.com/v1",
        is_gateway: false,
    },
    OnboardingPreset {
        id: "anthropic",
        name: "Anthropic",
        kind: ProviderKind::Anthropic,
        default_url: "https://api.anthropic.com",
        is_gateway: false,
    },
    OnboardingPreset {
        id: "gemini",
        name: "Gemini",
        kind: ProviderKind::Gemini,
        default_url: "https://generativelanguage.googleapis.com/v1beta",
        is_gateway: false,
    },
    OnboardingPreset {
        id: "groq",
        name: "Groq",
        kind: ProviderKind::Groq,
        default_url: "https://api.groq.com/openai/v1",
        is_gateway: false,
    },
    OnboardingPreset {
        id: "xai",
        name: "xAI",
        kind: ProviderKind::Xai,
        default_url: "https://api.x.ai/v1",
        is_gateway: false,
    },
    OnboardingPreset {
        id: "gateway",
        name: "カスタムゲートウェイ",
        kind: ProviderKind::OpenaiCompat,
        default_url: "",
        is_gateway: true,
    },
    OnboardingPreset {
        id: "ollama",
        name: "Ollama",
        kind: ProviderKind::Ollama,
        default_url: "http://localhost:11434",
        is_gateway: false,
    },
    OnboardingPreset {
        id: "lmstudio",
        name: "LM Studio",
        kind: ProviderKind::OpenaiCompat,
        default_url: "http://localhost:1234/v1",
        is_gateway: false,
    },
];

const AUTH_OPTIONS: [(AuthMode, &str, &str); 6] = [
    (AuthMode::Default, "default", "デフォルト"),
    (AuthMode::Bearer, "bearer", "Bearer トークン"),
    (AuthMode::XApiKey, "x_api_key", "x-api-key ヘッダー"),
    (AuthMode::ApiKey, "api_key", "api-key ヘッダー"),
    (AuthMode::CustomHeader, "custom_header", "カスタムヘッダー"),
    (AuthMode::None, "none", "認証なし"),
];

const GATEWAY_KINDS: [(ProviderKind, &str); 4] = [
    (ProviderKind::OpenaiCompat, "OpenAI 互換"),
    (ProviderKind::AnthropicCompat, "Anthropic 互換"),
    (ProviderKind::Gemini, "Gemini"),
    (ProviderKind::Ollama, "Ollama"),
];

fn auth_mode_key(mode: AuthMode) -> &'static str {
    AUTH_OPTIONS
        .iter()
        .find(|(m, _, _)| *m == mode)
        .map_or("default", |(_, key, _)| *key)
}

fn kind_key(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenaiCompat => "openai_compat",
        ProviderKind::AnthropicCompat => "anthropic_compat",
        ProviderKind::Gemini => "gemini",
        ProviderKind::Ollama => "ollama",
        _ => "openai_compat",
    }
}

pub(super) struct PairInputRow {
    pub(super) name: Entity<InputState>,
    pub(super) value: Entity<InputState>,
}

pub(super) struct OnboardingProviderEditor {
    pub(super) preset_id: String,
    pub(super) preset_name: String,
    pub(super) is_gateway: bool,
    pub(super) kind: ProviderKind,
    pub(super) name_input: Entity<InputState>,
    pub(super) url_input: Entity<InputState>,
    pub(super) key_input: Entity<InputState>,
    pub(super) auth_mode: AuthMode,
    pub(super) auth_header_name: Entity<InputState>,
    pub(super) auth_header_prefix: Entity<InputState>,
    pub(super) custom_headers: Vec<PairInputRow>,
    pub(super) query_params: Vec<PairInputRow>,
    pub(super) advanced_open: bool,
    pub(super) reveal_key: bool,
    pub(super) testing: bool,
    pub(super) saving: bool,
}

impl OnboardingProviderEditor {
    pub(super) fn is_busy(&self) -> bool {
        self.testing || self.saving
    }

    pub(super) fn set_inputs_disabled(&self, disabled: bool, cx: &mut Context<OnboardingView>) {
        for input in [
            &self.name_input,
            &self.url_input,
            &self.key_input,
            &self.auth_header_name,
            &self.auth_header_prefix,
        ] {
            input.update(cx, |state, cx| state.set_disabled(disabled, cx));
        }
        for row in self.custom_headers.iter().chain(self.query_params.iter()) {
            row.name
                .update(cx, |state, cx| state.set_disabled(disabled, cx));
            row.value
                .update(cx, |state, cx| state.set_disabled(disabled, cx));
        }
    }
}

fn collect_pairs(rows: &[PairInputRow], cx: &App) -> Vec<NameValuePair> {
    rows.iter()
        .filter_map(|row| {
            let name = row.name.read(cx).value().trim().to_owned();
            if name.is_empty() {
                return None;
            }
            Some(NameValuePair {
                name,
                value: row.value.read(cx).value().trim().to_owned(),
            })
        })
        .collect()
}

impl OnboardingView {
    pub(super) fn open_preset_editor(
        &mut self,
        preset: OnboardingPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name_input = cx.new(|cx| InputState::new(window, cx).default_value(preset.name));
        let url_input = cx.new(|cx| InputState::new(window, cx).default_value(preset.default_url));
        let key_input = cx.new(|cx| InputState::new(window, cx).masked(true));
        let auth_header_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("X-API-Key"));
        let auth_header_prefix = cx.new(|cx| InputState::new(window, cx));

        key_input.focus_handle(cx).focus(window, cx);
        self.editor = Some(OnboardingProviderEditor {
            preset_id: preset.id.to_owned(),
            preset_name: preset.name.to_owned(),
            is_gateway: preset.is_gateway,
            kind: preset.kind,
            name_input,
            url_input,
            key_input,
            auth_mode: AuthMode::Default,
            auth_header_name,
            auth_header_prefix,
            custom_headers: Vec::new(),
            query_params: Vec::new(),
            advanced_open: false,
            reveal_key: false,
            testing: false,
            saving: false,
        });
        cx.notify();
    }

    pub(super) fn test_onboarding_provider(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else {
            return;
        };
        if ed.is_busy() {
            return;
        }
        let kind = ed.kind;
        let base_url = ed.url_input.read(cx).value().trim().to_owned();
        let typed_key = ed.key_input.read(cx).value().trim().to_owned();
        let auth_mode = ed.auth_mode;
        let auth_header_name = {
            let s = ed.auth_header_name.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let auth_header_prefix = {
            let s = ed.auth_header_prefix.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let custom_headers = collect_pairs(&ed.custom_headers, cx);
        let query_params = collect_pairs(&ed.query_params, cx);

        if base_url.is_empty() {
            self.show_error("URL を入力してください", cx);
            return;
        }

        ed.testing = true;
        if let Some(ed) = &self.editor {
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let input = FetchModelsInput {
            provider_id: format!("draft-{}", Uuid::new_v4()),
            kind,
            base_url,
            api_key_override: (!typed_key.is_empty()).then_some(typed_key),
            auth_mode,
            auth_header_name,
            auth_header_prefix,
            custom_headers,
            query_params,
        };
        let task = self
            .runtime
            .spawn(async move { byok_test_connection(input).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if let Some(ed) = &mut this.editor {
                    ed.testing = false;
                }
                if let Some(ed) = &this.editor {
                    ed.set_inputs_disabled(ed.is_busy(), cx);
                }
                match res {
                    Ok(result) if result.ok => this.show_status(result.message, cx),
                    Ok(result) => this.show_error(result.message, cx),
                    Err(err) => this.show_error(err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_provider_and_advance(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = &mut self.editor else {
            return;
        };
        if ed.is_busy() {
            return;
        }
        let clean_name = {
            let s = ed.name_input.read(cx).value().trim().to_owned();
            if s.is_empty() {
                ed.preset_name.clone()
            } else {
                s
            }
        };
        let clean_url = ed.url_input.read(cx).value().trim().to_owned();
        if clean_url.is_empty() {
            self.show_error("URL を入力してください", cx);
            return;
        }
        let typed_key = ed.key_input.read(cx).value().trim().to_owned();
        let auth_mode = ed.auth_mode;
        let kind = ed.kind;
        let preset_id = ed.preset_id.clone();
        let auth_header_name = {
            let s = ed.auth_header_name.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let auth_header_prefix = {
            let s = ed.auth_header_prefix.read(cx).value().trim().to_owned();
            (!s.is_empty()).then_some(s)
        };
        let custom_headers = collect_pairs(&ed.custom_headers, cx);
        let query_params = collect_pairs(&ed.query_params, cx);

        let store = ProviderStore::new(&self.paths);
        let provider_id = if store.load(&preset_id).is_err() && preset_id != "gateway" {
            preset_id.clone()
        } else {
            format!("{preset_id}-{}", &Uuid::new_v4().to_string()[..8])
        };

        let mut file = ProviderFile::new(
            provider_id.clone(),
            clean_name.clone(),
            serde_json::to_value(kind)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| "openai_compat".into()),
            clean_url,
        );
        file.enabled = true;
        file.extra
            .insert("presetId".into(), Value::String(preset_id));
        file.extra.insert(
            "authMode".into(),
            serde_json::to_value(auth_mode).unwrap_or_else(|_| json!("default")),
        );
        if let Some(v) = auth_header_name {
            file.extra.insert("authHeaderName".into(), Value::String(v));
        }
        if let Some(v) = auth_header_prefix {
            file.extra
                .insert("authHeaderPrefix".into(), Value::String(v));
        }
        file.extra
            .insert("customHeaders".into(), json!(custom_headers));
        file.extra.insert("queryParams".into(), json!(query_params));

        if let Err(err) = store.save(&file) {
            self.show_error(format!("保存に失敗しました: {err}"), cx);
            return;
        }

        ed.saving = true;
        if let Some(ed) = &self.editor {
            ed.set_inputs_disabled(true, cx);
        }
        cx.notify();

        let id_for_settings = provider_id.clone();
        self.patch_settings(
            SettingsChange::Providers,
            move |settings| {
                let mut ids: Vec<String> = settings
                    .extra
                    .get("providerIds")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                if !ids.iter().any(|x| x == &id_for_settings) {
                    ids.push(id_for_settings);
                    settings.extra.insert("providerIds".into(), json!(ids));
                }
            },
            cx,
        );

        let paths = Arc::new(self.paths.clone());
        let saved_file = file.clone();
        let key_id = provider_id.clone();
        let display_name = clean_name;
        let task = self.runtime.spawn(async move {
            if !typed_key.is_empty() {
                let _ = byok_store_api_key(&key_id, Some(&typed_key));
            }
            if let Some(input) = fetch_models_input(&saved_file)
                && let Ok(fetched) = byok_fetch_models(input).await
            {
                let store = ProviderStore::new(&paths);
                if let Ok(mut current) = store.load(&key_id) {
                    current.models = fetched
                        .models
                        .into_iter()
                        .filter_map(|m| serde_json::to_value(m).ok())
                        .collect();
                    let _ = store.save(&current);
                }
            }
        });

        cx.spawn_in(window, async move |weak, cx| {
            let _ = task.await;
            let _ = weak.update_in(cx, |this, window, cx| {
                this.editor = None;
                let settings = this.store.snapshot();
                let has_translate = super::models::role_pin(&settings, super::models::OnboardingRole::Translate).is_some();
                if !has_translate {
                    this.auto_assign_roles(true, cx);
                }
                this.show_status(format!("{display_name} を保存しました"), cx);
                cx.emit(super::OnboardingEvent::Changed(SettingsChange::Providers));
                this.go_to_step(Step::Models, window, cx);
            });
        })
        .detach();
    }

    fn render_kv_block(
        label: &'static str,
        add_label: &'static str,
        is_query: bool,
        busy: bool,
        rows: &[PairInputRow],
        p: &mumo_core::theme::ThemePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut col = div().flex().flex_col().gap(px(6.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(field_label(label, p))
                .child(
                    mumo_button(
                        SharedString::from(format!("ob-kv-add-{label}")),
                        ButtonVariant::Ghost,
                        ButtonSize::Default,
                        p,
                    )
                    .disabled(busy)
                    .child(icon(I::Plus, 15.))
                    .child(add_label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(ed) = &mut this.editor {
                            let row = PairInputRow {
                                name: cx.new(|cx| {
                                    InputState::new(window, cx)
                                        .placeholder(if is_query { "キー" } else { "ヘッダー名" })
                                }),
                                value: cx.new(|cx| InputState::new(window, cx).placeholder("値")),
                            };
                            if is_query {
                                ed.query_params.push(row);
                            } else {
                                ed.custom_headers.push(row);
                            }
                            cx.notify();
                        }
                    })),
                ),
        );

        for (index, row) in rows.iter().enumerate() {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div().flex_1().min_w_0().child(
                            input_shell(p, Input::new(&row.name)).when(busy, |d| d.opacity(0.55)),
                        ),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            input_shell(p, Input::new(&row.value)).when(busy, |d| d.opacity(0.55)),
                        ),
                    )
                    .child(
                        mumo_icon_button(
                            SharedString::from(format!("ob-kv-del-{label}-{index}")),
                            I::X,
                            "削除",
                            ButtonSize::Icon,
                            p,
                        )
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(ed) = &mut this.editor {
                                if is_query {
                                    if index < ed.query_params.len() {
                                        ed.query_params.remove(index);
                                    }
                                } else if index < ed.custom_headers.len() {
                                    ed.custom_headers.remove(index);
                                }
                                cx.notify();
                            }
                        })),
                    ),
            );
        }
        col
    }

    fn render_extra_fields(
        ed: &OnboardingProviderEditor,
        busy: bool,
        p: mumo_core::theme::ThemePalette,
        scheme: mumo_core::theme::ColorScheme,
        cx: &mut Context<Self>,
    ) -> (Div, Div) {
        let mut auth_fields = div().flex().flex_col().gap(px(14.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field_label("認証方式", &p))
                .child(
                    mumo_select(
                        "ob-provider-auth-mode",
                        AUTH_OPTIONS
                            .iter()
                            .map(|(_, key, label)| SelectOption::new(*key, *label))
                            .collect(),
                        auth_mode_key(ed.auth_mode),
                        &p,
                        scheme,
                    )
                    .w_full(true)
                    .disabled(busy)
                    .on_change(cx.listener(|this, key, _, cx| {
                        if let Some((mode, _, _)) =
                            AUTH_OPTIONS.iter().find(|(_, value, _)| value == key)
                            && let Some(ed) = &mut this.editor
                        {
                            ed.auth_mode = *mode;
                            cx.notify();
                        }
                    })),
                ),
        );

        if ed.auth_mode == AuthMode::CustomHeader {
            auth_fields = auth_fields.child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label("ヘッダー名", &p))
                            .child(
                                input_shell(&p, Input::new(&ed.auth_header_name))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(field_label("プレフィックス", &p))
                            .child(
                                input_shell(&p, Input::new(&ed.auth_header_prefix))
                                    .when(busy, |d| d.opacity(0.55)),
                            ),
                    ),
            );
        }

        let connection_fields = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::render_kv_block(
                "カスタムヘッダー",
                "ヘッダーを追加",
                false,
                busy,
                &ed.custom_headers,
                &p,
                cx,
            ))
            .child(Self::render_kv_block(
                "クエリパラメーター",
                "追加",
                true,
                busy,
                &ed.query_params,
                &p,
                cx,
            ));

        (auth_fields, connection_fields)
    }

    pub(super) fn render_providers(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let scheme = self.scheme;

        if let Some(ed) = &self.editor {
            let busy = ed.is_busy();
            let identity_col = div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(
                    div()
                        .grid()
                        .grid_cols(if ed.is_gateway { 2 } else { 1 })
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(field_label("接続名", &p))
                                .child(
                                    input_shell(&p, Input::new(&ed.name_input))
                                        .when(busy, |d| d.opacity(0.55)),
                                ),
                        )
                        .when(ed.is_gateway, |row| {
                            row.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(field_label("プロトコル", &p))
                                    .child(
                                        mumo_select(
                                            "ob-provider-gw-kind",
                                            GATEWAY_KINDS
                                                .iter()
                                                .map(|(k, label)| {
                                                    SelectOption::new(kind_key(*k), *label)
                                                })
                                                .collect(),
                                            kind_key(ed.kind),
                                            &p,
                                            scheme,
                                        )
                                        .w_full(true)
                                        .disabled(busy)
                                        .on_change(cx.listener(|this, key, _, cx| {
                                            if let Some((kind, _)) = GATEWAY_KINDS
                                                .iter()
                                                .find(|(k, _)| kind_key(*k) == *key)
                                                && let Some(ed) = &mut this.editor
                                            {
                                                ed.kind = *kind;
                                                cx.notify();
                                            }
                                        })),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label(
                            if ed.is_gateway {
                                "ゲートウェイ URL"
                            } else {
                                "Base URL"
                            },
                            &p,
                        ))
                        .child(
                            input_shell(&p, Input::new(&ed.url_input))
                                .when(busy, |d| d.opacity(0.55)),
                        ),
                );

            let key_field = (ed.auth_mode != AuthMode::None).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(field_label("API キー", &p))
                    .child(
                        input_shell(
                            &p,
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().flex_1().min_w_0().child(Input::new(&ed.key_input)))
                                .child(
                                    mumo_icon_button(
                                        "ob-provider-key-reveal",
                                        if ed.reveal_key { I::EyeSlash } else { I::Eye },
                                        if ed.reveal_key {
                                            "キーを隠す"
                                        } else {
                                            "キーを表示"
                                        },
                                        ButtonSize::IconXs,
                                        &p,
                                    )
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(ed) = &mut this.editor {
                                            ed.reveal_key = !ed.reveal_key;
                                            ed.key_input.update(cx, |input, cx| {
                                                input.set_masked(!ed.reveal_key, window, cx);
                                            });
                                            cx.notify();
                                        }
                                    })),
                                ),
                        )
                        .when(busy, |d| d.opacity(0.55)),
                    )
            });

            let mut auth_col = div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .pt(px(18.))
                .border_t_1()
                .border_color(surface_border(&p));

            if ed.is_gateway {
                let (auth_fields, connection_fields) =
                    Self::render_extra_fields(ed, busy, p, scheme, cx);
                auth_col = auth_col
                    .child(auth_fields)
                    .children(key_field)
                    .child(connection_fields);
            } else {
                let adv_open = ed.advanced_open;
                let weak = cx.entity().downgrade();
                let advanced = reveal_lazy("ob-provider-adv-reveal", adv_open, move |_, cx| {
                    weak.update(cx, |this, cx| {
                        let Some(ed) = &this.editor else {
                            return div().into_any_element();
                        };
                        let (auth_fields, connection_fields) =
                            Self::render_extra_fields(ed, busy, p, scheme, cx);
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .child(auth_fields)
                            .child(connection_fields)
                            .into_any_element()
                    })
                    .unwrap_or_else(|_| div().into_any_element())
                });

                auth_col = auth_col.children(key_field).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .items_start()
                        .child(
                            mumo_button(
                                "ob-provider-adv-toggle",
                                ButtonVariant::Ghost,
                                ButtonSize::Default,
                                &p,
                            )
                            .disabled(busy)
                            .child(icon(
                                if adv_open {
                                    I::CaretDown
                                } else {
                                    I::CaretRight
                                },
                                13.,
                            ))
                            .child("詳細設定")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ed) = &mut this.editor {
                                    ed.advanced_open = !ed.advanced_open;
                                    cx.notify();
                                }
                            })),
                        )
                        .child(advanced),
                );
            }

            return div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .w_full()
                .child(identity_col)
                .child(auth_col)
                .into_any_element();
        }

        // Flat list of all presets (with connected badge on configured rows)
        let saved = super::list_providers(&self.paths);
        let hover = hover_bg(&p);
        let root = div().flex().flex_col().gap(px(16.)).w_full();

        let preset_rows = group_surface(&p).children(
            ONBOARDING_PRESETS
                .iter()
                .copied()
                .enumerate()
                .map(|(i, preset)| {
                    let is_conn = saved.iter().any(|prov| {
                        prov.extra
                            .get("presetId")
                            .and_then(Value::as_str)
                            .unwrap_or(&prov.id)
                            == preset.id
                    });
                    div()
                        .id(SharedString::from(format!("ob-preset-row-{}", preset.id)))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .min_h(px(54.))
                        .px(px(16.))
                        .py(px(10.))
                        .when(i > 0, |row| {
                            row.border_t_1().border_color(surface_border(&p))
                        })
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_preset_editor(preset, window, cx);
                        }))
                        .child(logo_tile(preset.id, preset.kind, &p))
                        .child(row_copy(preset.name, None, &p))
                        .child(if is_conn {
                            div()
                                .px(px(9.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(rgba_alpha(p.status.good.color, p.status.good.background_alpha))
                                .text_color(rgb(p.status.good.color.rgb()))
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("接続済み")
                                .into_any_element()
                        } else {
                            div()
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(icon(I::Plus, 15.))
                                .into_any_element()
                        })
                }),
        );

        root.child(preset_rows).into_any_element()
    }
}
