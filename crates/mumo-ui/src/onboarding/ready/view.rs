use super::super::art::{OnboardingArt, render_art};
use super::{Job, OnboardingView, Role, Stage, Status, Step, set_snapshot};
use crate::components::button::ButtonLabelExt as _;
use crate::{
    assets::{PhosphorIcon as I, icon},
    components::{
        ButtonSize, ButtonVariant, button::row_button, grouped_card::GroupedCardRow, mumo_button,
        mumo_progress, mumo_switch,
    },
    settings::{
        RoleUi,
        parts::{group_row, group_surface, row_copy},
    },
    typography::{TextRole, TextRoleExt},
};
use gpui_kit::{
    AnyElement, Context, FontWeight, Hsla, IntoElement, ParentElement, Styled, Window, div, point,
    prelude::FluentBuilder as _, px, rgb,
};
use mumo_core::{
    byok::{MANAGED_LOCAL_PROVIDER_ID, managed_local::variant_quantization_label},
    theme::{DEFAULT_THEME_ID, PRESETS},
};

impl OnboardingView {
    pub(in super::super) fn render_snapshot_step(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let available = cfg!(windows) && self.snapshot.is_some();
        let snapshot = self.draft.snapshot_settings();
        let labels = [
            (I::Scan, Role::Snapshot.onboarding_label(), snapshot.enabled),
            (
                I::MagicWand,
                ui_text!("onboarding.ready.inpaint_toggle"),
                snapshot.enabled && snapshot.inpaint_enabled,
            ),
        ];
        let mut card = group_surface(&p);
        for (index, (symbol, label, checked)) in labels.into_iter().enumerate() {
            card = card.child(
                group_row(&p, index > 0)
                    .child(
                        div()
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .child(icon(symbol, 18.)),
                    )
                    .child(row_copy(label, None, &p))
                    .child(
                        mumo_switch(("ob-snapshot", index), checked, &p, self.scheme)
                            .accessibility_label(label)
                            .disabled(!available || self.is_any_busy())
                            .on_toggle(cx.listener(move |this, &next, _, cx| {
                                let current = this.draft.snapshot_settings();
                                let (enabled, inpaint) = if index == 0 {
                                    (next, next && current.inpaint_enabled)
                                } else {
                                    (next || current.enabled, next)
                                };
                                set_snapshot(&mut this.draft, enabled, inpaint);
                                cx.notify();
                            })),
                    ),
            );
        }
        card.into_any_element()
    }

    pub(in super::super) fn final_secondary(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = match self.setup.stage {
            Stage::RequiredFailure => ui_text!("onboarding_final.revise"),
            Stage::OptionalFailure => ui_text!("onboarding_final.omit"),
            _ => return div().into_any_element(),
        };
        mumo_button(
            "ob-recover",
            ButtonVariant::Secondary,
            ButtonSize::Default,
            &self.palette,
        )
        .text_label(label)
        .on_click(cx.listener(|this, _, window, cx| match this.setup.stage {
            Stage::RequiredFailure => {
                this.setup.stage = Stage::Review;
                this.scroll.set_offset(point(px(0.), px(0.)));
                this.focus.focus(window, cx);
                cx.notify();
            }
            Stage::OptionalFailure => {
                if let Some(shared) = this.setup.failed_shared_model(&this.draft) {
                    this.setup.omitted_shared = Some(shared);
                }
                this.setup.omit_failures(&mut this.draft);
                this.final_primary(window, cx);
                this.setup.launch_after_save = true;
            }
            _ => {}
        }))
        .into_any_element()
    }

    pub(in super::super) fn render_final_step(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let (art, title, hint) = match self.setup.stage {
            Stage::Review => return self.review_rows(window, cx),
            Stage::Running => (
                OnboardingArt::Setup,
                ui_text!("onboarding_final.applying"),
                ui_text!("onboarding_final.applying_hint"),
            ),
            Stage::RequiredFailure => (
                OnboardingArt::RequiredFailure,
                match self.setup.failed().find(|job| job.required()) {
                    Some(Job::Provider) => ui_text!("onboarding_final.required_provider"),
                    Some(Job::Model(Role::Translate)) => {
                        ui_text!("onboarding_final.required_translate")
                    }
                    Some(Job::Save) => ui_text!("onboarding_final.required_save"),
                    _ => ui_text!("onboarding_final.required"),
                },
                ui_text!("onboarding_final.required_hint"),
            ),
            Stage::OptionalFailure => (
                OnboardingArt::OptionalFailure,
                match self.setup.failed().collect::<Vec<_>>().as_slice() {
                    [Job::Inpaint] => ui_text!("onboarding_final.optional_inpaint"),
                    [Job::Snapshot] => ui_text!("onboarding_final.optional_snapshot"),
                    _ => ui_text!("onboarding_final.optional"),
                },
                if self.setup.failed().eq([Job::Inpaint]) {
                    ui_text!("onboarding_final.optional_inpaint_hint")
                } else {
                    ui_text!("onboarding_final.optional_hint")
                },
            ),
            Stage::Complete => {
                return div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(render_art(OnboardingArt::Complete))
                    .child(
                        div()
                            .mt(px(19.))
                            .text_role(TextRole::HeroHeading)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_center()
                            .child(ui_text!("onboarding_final.complete")),
                    )
                    .child(
                        div()
                            .mt(px(7.))
                            .text_role(TextRole::UiBody)
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .text_center()
                            .child(if self.setup.skipped {
                                ui_text!("onboarding.welcome.skipped_hint")
                            } else {
                                ui_text!("onboarding_final.complete_hint")
                            }),
                    )
                    .into_any_element();
            }
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(24.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .w_full()
                    .child(render_art(art))
                    .child(
                        div()
                            .mt(px(19.))
                            .text_role(TextRole::StepHeading)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_center()
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(7.))
                            .text_role(TextRole::UiBody)
                            .text_color(rgb(p.muted_foreground.rgb()))
                            .text_center()
                            .child(hint),
                    ),
            )
            .child(self.setup_progress())
            .into_any_element()
    }

    fn review_rows(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let appearance = match self.draft.theme.as_str() {
            "light" => ui_text!("onboarding.appearance.light"),
            "dark" => ui_text!("onboarding.appearance.dark"),
            _ => ui_text!("onboarding.appearance.system"),
        };
        let theme = self
            .draft
            .extra
            .get("themeId")
            .and_then(|v| v.as_str())
            .unwrap_or(DEFAULT_THEME_ID);
        let name = PRESETS
            .iter()
            .find(|preset| preset.id == theme)
            .map(crate::preferences::theme_label)
            .unwrap_or_else(|| crate::preferences::theme_label(&PRESETS[0]));
        let models = self.role_models();
        let selected = |role| {
            let pin = super::role_pin(&self.draft, role)?;
            models
                .iter()
                .find(|m| m.reference == pin && crate::turn_config::roles::role_allows(m, role))
        };
        let provider = selected(Role::Translate).map_or_else(
            || ui_text!("onboarding.ready.no_providers").to_owned(),
            |model| model.provider_name.clone(),
        );
        let locale = crate::i18n::locale_from_settings(&self.draft);
        let locale = crate::i18n::locales()
            .iter()
            .find(|entry| entry.id == locale)
            .map_or(locale, |entry| entry.name);
        let mut rows = vec![
            (
                Step::Language,
                ui_text!("settings.general.ui_language.label"),
                locale.to_owned(),
            ),
            (
                Step::Appearance,
                ui_text!("onboarding.ready.row_appearance"),
                format!("{name} ・ {appearance}"),
            ),
            (
                Step::Providers,
                ui_text!("onboarding_final.provider"),
                provider,
            ),
        ];
        for role in Role::ALL {
            if let Some(model) = selected(role) {
                let mut name = model.name.clone();
                if model.target.provider_id == MANAGED_LOCAL_PROVIDER_ID
                    && let Some((_, variant)) = self
                        .local_plan
                        .pending()
                        .find(|(_, variant)| variant.sha256 == model.raw_model_id)
                {
                    let label = variant_quantization_label(variant);
                    if !name
                        .to_ascii_lowercase()
                        .contains(&label.to_ascii_lowercase())
                    {
                        name = format!("{name} ・ {label}");
                    }
                }
                let label = if role == Role::Snapshot {
                    ui_text!("onboarding_final.snapshot_model")
                } else {
                    role.onboarding_label()
                };
                rows.push((Step::Models, label, name));
            }
        }
        let snapshot = self.draft.snapshot_settings();
        let flag = |on| {
            if on {
                ui_text!("onboarding_final.on")
            } else {
                ui_text!("onboarding_final.off")
            }
            .to_owned()
        };
        rows.push((
            Step::Snapshot,
            Role::Snapshot.onboarding_label(),
            flag(snapshot.enabled),
        ));
        rows.push((
            Step::Snapshot,
            ui_text!("onboarding.ready.inpaint_toggle"),
            flag(snapshot.enabled && snapshot.inpaint_enabled),
        ));

        let mut card = group_surface(&p);
        let count = rows.len();
        let compact = window.viewport_size().height <= px(660.);
        for (index, (step, label, value)) in rows.into_iter().enumerate() {
            card = card.child(
                row_button(
                    ("ob-review", index),
                    Hsla::transparent_black(),
                    rgb(p.foreground.rgb()).into(),
                    &p,
                    window,
                    cx,
                )
                .accessibility_label(format!("{label}: {value}"))
                .w_full()
                .min_h(px(if compact { 54. } else { 64. }))
                .grouped_corners(index, count)
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(16.))
                .py(px(if compact { 8. } else { 12. }))
                .when(index > 0, |row| {
                    row.border_t_1().border_color(rgb(p.border.rgb()))
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .text_role(TextRole::InteractiveItem)
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_right()
                        .text_role(TextRole::UiBody)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.muted_foreground.rgb()))
                        .child(value),
                )
                .child(icon(I::CaretRight, 16.))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.go_to_step(step, window, cx)),
                ),
            );
        }
        card.into_any_element()
    }

    fn setup_progress(&self) -> AnyElement {
        let p = self.palette;
        let mut card = group_surface(&p);
        for (index, (job, status)) in self.setup.jobs.iter().enumerate() {
            let mut downloading = matches!(job, Job::Snapshot | Job::Inpaint);
            let title = match job {
                Job::Provider => ui_text!("onboarding_final.provider_check").to_owned(),
                Job::Model(role) => {
                    downloading = super::role_pin(&self.draft, *role)
                        .and_then(|pin| pin.split_once(':'))
                        .is_some_and(|(id, model)| {
                            id == MANAGED_LOCAL_PROVIDER_ID
                                && self.local_plan.pending().any(|(_, v)| v.sha256 == model)
                        });
                    if downloading {
                        ui_fmt!(
                            "onboarding_final.role_download",
                            role = role.onboarding_label()
                        )
                    } else {
                        ui_fmt!(
                            "onboarding_final.role_setup",
                            role = role.onboarding_label()
                        )
                    }
                }
                Job::Snapshot => ui_text!("onboarding_final.snapshot").to_owned(),
                Job::Inpaint => ui_text!("onboarding_final.inpaint").to_owned(),
                Job::Save => ui_text!("onboarding_final.save").to_owned(),
            };
            let (glyph, color, status_text) = match status {
                Status::Waiting => (
                    I::Circle,
                    p.muted_foreground,
                    ui_text!("onboarding_final.waiting"),
                ),
                Status::Active => (
                    if downloading {
                        I::DownloadSimple
                    } else {
                        I::GearSix
                    },
                    p.primary,
                    ui_text!("onboarding_final.running"),
                ),
                Status::Done => (
                    I::CheckCircle,
                    p.status.good.color,
                    ui_text!("onboarding_final.done"),
                ),
                Status::Failed(_) => (
                    I::Warning,
                    p.status.bad.color,
                    ui_text!("onboarding_final.failed"),
                ),
            };
            let reason = if let Status::Failed(error) = status {
                Some(error.as_str())
            } else {
                None
            };
            card = card.child(
                group_row(&p, index > 0)
                    .child(div().text_color(rgb(color.rgb())).child(icon(glyph, 18.)))
                    .min_h(px(52.))
                    .child(row_copy(title, reason, &p))
                    .child(
                        div()
                            .text_role(TextRole::Secondary)
                            .text_color(rgb(if reason.is_some() {
                                p.status.bad.color
                            } else {
                                p.muted_foreground
                            }
                            .rgb()))
                            .child(status_text),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(24.))
            .when(self.final_busy(), |body| {
                body.child(
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .gap(px(16.))
                        .child(div().flex_1().min_w_0().child(
                            mumo_progress("ob-setup-progress", self.setup.fraction, &p).height(5.),
                        ))
                        .when_some(self.setup.fraction, |row, value| {
                            row.child(
                                div()
                                    .text_role(TextRole::Secondary)
                                    .text_color(rgb(p.muted_foreground.rgb()))
                                    .child(format!("{:.0}%", value * 100.)),
                            )
                        }),
                )
            })
            .child(card)
            .into_any_element()
    }
}
