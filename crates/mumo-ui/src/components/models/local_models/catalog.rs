use crate::components::button::ButtonLabelExt as _;
use gpui_kit::{
    AnyElement, App, Context, FontWeight, IntoElement, ParentElement, Styled, Window,
    base::input::Input, div, prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    byok::managed_local::{PLAMO_0_8B_TERMS_URL, PRIMARY_LOCAL_MODEL_REPO},
    theme::ThemePalette,
};

use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, button::row_button, grouped_card::GroupedCardRow, mumo_button,
    },
    motion::rgba_alpha,
    settings::parts::{
        field_label, group_surface, input_shell, row_copy, section_heading, settings_group,
    },
    typography::TextRole,
};

use super::{LocalModelHost, LocalModelsState, LocalPage, installed_repo};

pub(crate) struct RecommendedLocalModel {
    pub(crate) repo: &'static str,
    pub(crate) title: &'static str,
    pub(crate) translation_only: bool,
    pub(crate) terms_url: &'static str,
    pub(crate) description: fn() -> &'static str,
}

pub(crate) const RECOMMENDED_LOCAL_MODELS: [RecommendedLocalModel; 4] = [
    RecommendedLocalModel {
        repo: PRIMARY_LOCAL_MODEL_REPO,
        title: "PLaMo 3 Translate 0.8B",
        translation_only: true,
        terms_url: PLAMO_0_8B_TERMS_URL,
        description: || ui_text!("settings.providers.local_models.recommended_plamo_0_8b"),
    },
    RecommendedLocalModel {
        repo: "pfnet/plamo-3-translate-2b-GGUF",
        title: "PLaMo 3 Translate 2B",
        translation_only: true,
        terms_url: "https://huggingface.co/pfnet/plamo-3-translate-2b-GGUF/blob/main/README_ja.md",
        description: || ui_text!("settings.providers.local_models.recommended_plamo_2b"),
    },
    RecommendedLocalModel {
        repo: "tencent/Hy-MT2-1.8B-GGUF",
        title: "HY-MT2 1.8B",
        translation_only: true,
        terms_url: "https://huggingface.co/tencent/Hy-MT2-1.8B-GGUF",
        description: || ui_text!("settings.providers.local_models.recommended_hy_mt2"),
    },
    RecommendedLocalModel {
        repo: "Qwen/Qwen3-4B-GGUF",
        title: "Qwen3 4B",
        translation_only: false,
        terms_url: "https://huggingface.co/Qwen/Qwen3-4B-GGUF",
        description: || ui_text!("settings.providers.local_models.recommended_qwen3_4b"),
    },
];

impl LocalModelsState {
    /// Onboarding opens on the compact model list; Settings retains its category browser.
    pub(crate) fn catalog_for_selection<T: LocalModelHost>(
        &self,
        selection: Option<(&str, String)>,
        p: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> AnyElement {
        if self.page == LocalPage::HuggingFace {
            return self.repository_form(p, cx).into_any_element();
        }
        if self.page != LocalPage::Library {
            return self.catalog(p, window, cx);
        }
        let available: Vec<_> = RECOMMENDED_LOCAL_MODELS
            .iter()
            .filter(|item| !installed_repo(&self.installed, item.repo))
            .collect();
        let busy = self.dialog_open();
        let mut card = group_surface(p);
        for (index, item) in available.iter().enumerate() {
            let repo = item.repo;
            let current = selection
                .as_ref()
                .filter(|(id, _)| repo.eq_ignore_ascii_case(id));
            card = card.child(
                grouped_button("ob-local-rec", index, available.len(), p, window, cx)
                    .selected(current.is_some())
                    .accessibility_label(item.title)
                    .disabled(busy)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.inspect_repo(repo.to_owned(), cx)),
                    )
                    .child(
                        div()
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(I::Cpu, 16.)),
                    )
                    .child(
                        TextRole::InteractiveItem
                            .apply(div())
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(item.title),
                    )
                    .when_some(current, |row, (_, label)| {
                        row.child(
                            TextRole::Helper
                                .apply(div())
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(label.clone()),
                        )
                        .child(
                            div()
                                .text_color(rgb(p.primary.rgb()))
                                .child(icon(I::Check, 16.)),
                        )
                    }),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .items_center()
            .w_full()
            .when(!available.is_empty(), |root| root.child(card))
            .child(
                mumo_button(
                    "ob-local-hugging-face",
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
                    p,
                )
                .disabled(busy)
                .text_label(ui_text!("settings.providers.local_models.hugging_face"))
                .child(icon(I::CaretRight, 14.))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.navigate_local(LocalPage::HuggingFace, window, cx)
                })),
            )
            .into_any_element()
    }

    pub(crate) fn catalog<T: LocalModelHost>(
        &self,
        palette: &ThemePalette,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> AnyElement {
        let p = *palette;
        let busy = self.dialog_open();
        match self.page {
            LocalPage::Library => {
                let options = [
                    (
                        LocalPage::Recommended,
                        ui_text!("settings.providers.local_models.browse"),
                        ui_text!("settings.providers.local_models.recommended_desc"),
                    ),
                    (
                        LocalPage::HuggingFace,
                        ui_text!("settings.providers.local_models.hugging_face"),
                        ui_text!("settings.providers.local_models.gguf_add"),
                    ),
                ];
                let mut card = group_surface(&p);
                for (index, (page, label, description)) in options.into_iter().enumerate() {
                    card = card.child(
                        grouped_button("local-category", index, options.len(), &p, window, cx)
                            .disabled(busy)
                            .accessibility_label(label)
                            .child(row_copy(label, Some(description), &p))
                            .child(icon(I::CaretRight, 16.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.navigate_local(page, window, cx)
                            })),
                    );
                }
                settings_group(
                    section_heading().child(ui_text!("settings.providers.local_models.add")),
                    card,
                )
                .into_any_element()
            }
            LocalPage::Recommended => {
                let mut card = group_surface(&p);
                for (index, item) in RECOMMENDED_LOCAL_MODELS.iter().enumerate() {
                    let is_installed = installed_repo(&self.installed, item.repo);
                    let repo_id = item.repo;
                    let tag = if item.translation_only {
                        ui_text!("settings.providers.local_models.recommended_tag_translate")
                    } else {
                        ui_text!("settings.providers.local_models.recommended_tag_chat")
                    };

                    card = card.child(
                        grouped_button(
                            "local-rec",
                            index,
                            RECOMMENDED_LOCAL_MODELS.len(),
                            &p,
                            window,
                            cx,
                        )
                        .accessibility_label(item.title)
                        .disabled(busy || is_installed)
                        .when(is_installed, |row| {
                            row.bg(gpui_kit::Hsla::transparent_black())
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.inspect_repo(repo_id.to_owned(), cx)
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .flex_wrap()
                                        .gap(px(6.))
                                        .child(
                                            TextRole::InteractiveItem
                                                .apply(div())
                                                .min_w_0()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(item.title),
                                        )
                                        .child(
                                            TextRole::CompactBadge
                                                .apply(div())
                                                .px(px(7.))
                                                .py(px(1.))
                                                .rounded_full()
                                                .bg(rgba_alpha(p.primary, 0.12))
                                                .text_color(rgb(p.primary.rgb()))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(tag),
                                        ),
                                )
                                .child(
                                    TextRole::Helper
                                        .apply(div())
                                        .text_color(rgb(p.muted_foreground.rgb()))
                                        .child((item.description)()),
                                ),
                        )
                        .child(if is_installed {
                            TextRole::CompactBadge
                                .apply(div())
                                .px(px(9.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(rgba_alpha(p.primary, 0.15))
                                .text_color(rgb(p.primary.rgb()))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(ui_text!("settings.providers.local_models.installed_badge"))
                                .into_any_element()
                        } else {
                            div()
                                .text_color(rgb(p.muted_foreground.rgb()))
                                .child(icon(I::ArrowRight, 15.))
                                .into_any_element()
                        }),
                    );
                }

                card.into_any_element()
            }
            LocalPage::HuggingFace => group_surface(&p)
                .child(self.repository_form(&p, cx).p(px(16.)))
                .into_any_element(),
        }
    }

    fn repository_form<T: LocalModelHost>(
        &self,
        p: &ThemePalette,
        cx: &mut Context<T>,
    ) -> gpui_kit::Div {
        let busy = self.dialog_open();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(field_label(
                ui_text!("settings.providers.local_models.repository_id"),
                p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex_1().min_w_0().child(
                            input_shell(p, Input::new(&self.repo_input))
                                .when(busy, |d| d.opacity(0.55)),
                        ),
                    )
                    .child(
                        mumo_button(
                            "local-inspect",
                            ButtonVariant::Secondary,
                            ButtonSize::Default,
                            p,
                        )
                        .disabled(busy)
                        .text_label(if self.inspecting {
                            ui_text!("settings.providers.local_models.checking")
                        } else {
                            ui_text!("settings.providers.local_models.find")
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.inspect_input(cx))),
                    ),
            )
    }
}

fn grouped_button(
    id: &'static str,
    index: usize,
    count: usize,
    p: &ThemePalette,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::base::Button {
    row_button(
        (id, index),
        gpui_kit::Hsla::transparent_black(),
        rgb(p.foreground.rgb()).into(),
        p,
        window,
        cx,
    )
    .grouped_corners(index, count)
    .w_full()
    .min_h(px(64.))
    .flex()
    .items_center()
    .justify_between()
    .gap(px(12.))
    .px(px(16.))
    .py(px(12.))
    .when(index > 0, |row| {
        row.border_t_1().border_color(rgb(p.border.rgb()))
    })
}
