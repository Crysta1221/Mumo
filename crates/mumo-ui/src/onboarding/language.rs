use gpui_kit::{Anchor, AnyElement, Context, IntoElement, ParentElement};

use crate::{
    components::{SelectOption, mumo_select},
    i18n::{locale_from_settings, locales, set_locale},
    settings::parts::{group_row, group_surface, row_copy},
};

use super::OnboardingView;

impl OnboardingView {
    pub(super) fn render_language(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette;
        let label = ui_text!("settings.general.ui_language.label");
        let options = locales()
            .iter()
            .map(|locale| SelectOption::new(locale.id, locale.name))
            .collect();
        let picker = mumo_select(
            "onboarding-locale",
            options,
            locale_from_settings(&self.draft),
            &palette,
            self.scheme,
        )
        .min_w(142.)
        .anchor(Anchor::TopRight)
        .accessibility_label(label)
        .on_change(cx.listener(|this, id: &String, _, cx| {
            if let Some(locale) = locales().iter().find(|locale| locale.id == id) {
                this.draft
                    .extra
                    .insert("uiLocale".into(), serde_json::json!(locale.id));
                set_locale(locale.id);
                cx.notify();
            }
        }));

        group_surface(&palette)
            .child(
                group_row(&palette, false)
                    .child(row_copy(label, None, &palette))
                    .child(picker),
            )
            .into_any_element()
    }
}
