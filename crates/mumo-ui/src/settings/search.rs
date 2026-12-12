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

#[derive(Clone, Copy)]
enum SearchResult {
    Item(&'static SettingItem),
    Section(SettingsSection),
}

impl SearchResult {
    fn section(self) -> SettingsSection {
        match self {
            Self::Item(item) => item.section,
            Self::Section(section) => section,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Item(item) => (item.label)(),
            Self::Section(section) => section.label(),
        }
    }
}

fn search(query: &str) -> Vec<SearchResult> {
    let query = query.to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    let items = GENERAL_ITEMS
        .iter()
        .filter(|item| item.matches(&words))
        .map(SearchResult::Item);
    let sections = SettingsSection::ALL.into_iter().filter(|section| {
        let label = section.label().to_lowercase();
        let subtitle = section.subtitle().to_lowercase();
        words
            .iter()
            .all(|word| label.contains(word) || subtitle.contains(word))
    });
    items.chain(sections.map(SearchResult::Section)).collect()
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
        self.search_item = match result {
            SearchResult::Item(item) => Some(item.id),
            SearchResult::Section(_) => None,
        };
    }
}
