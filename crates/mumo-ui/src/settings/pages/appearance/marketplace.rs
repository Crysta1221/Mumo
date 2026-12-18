use crate::components::button::ButtonLabelExt as _;
use crate::typography::{TextRole, TextRoleExt};
use std::{io::Cursor, sync::Arc};

use gpui_kit::{RenderImage, StatefulInteractiveElement, base::Scrollbar, img, point};
use mumo_core::theme::marketplace::{Listing, Registry, Sort};
use tokio_util::sync::CancellationToken;

use super::*;
use crate::assets::spinning_svg;
use crate::components::{DialogSize, MumoPopover, SmoothScrollExt, mumo_dialog, mumo_icon_button};
use crate::settings::parts::empty_note;

const SORTS: [(Sort, usize); 3] = [
    (
        Sort::Downloads,
        ui_key!("settings.appearance.marketplace.downloads"),
    ),
    (
        Sort::Relevance,
        ui_key!("settings.appearance.marketplace.relevance"),
    ),
    (
        Sort::Recent,
        ui_key!("settings.appearance.marketplace.recent"),
    ),
];

pub(super) enum ImportDialog {
    File(Uuid),
    Reading(Uuid),
    Marketplace(Box<Marketplace>),
}

impl ImportDialog {
    pub(super) fn input(&self) -> Option<&Entity<InputState>> {
        match self {
            Self::Marketplace(marketplace) => Some(&marketplace.input),
            _ => None,
        }
    }
}

pub(super) struct Marketplace {
    id: Uuid,
    registry: Registry,
    lifetime: CancellationToken,
    search: CancellationToken,
    request: Uuid,
    input: Entity<InputState>,
    sort: Sort,
    scroll: ScrollHandle,
    cards: Vec<Card>,
    next_offset: Option<usize>,
    loading: bool,
    failed: bool,
    installing: Option<String>,
}

impl Drop for Marketplace {
    fn drop(&mut self) {
        self.lifetime.cancel();
    }
}

struct Card {
    listing: Listing,
    icon: Option<Arc<RenderImage>>,
}

impl Card {
    fn new(mut listing: Listing) -> Self {
        let icon = listing.icon.take().and_then(|bytes| {
            let mut reader = image::ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()
                .ok()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(512);
            limits.max_image_height = Some(512);
            limits.max_alloc = Some(2 * 1024 * 1024);
            reader.limits(limits);
            let mut rgba = reader.decode().ok()?.thumbnail(88, 88).into_rgba8();
            for pixel in rgba.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])))
        });
        Self { listing, icon }
    }
}

impl SettingsView {
    pub(in crate::settings) fn back_theme_import(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = &mut self.appearance else {
            return false;
        };
        match &state.import_dialog {
            Some(ImportDialog::Marketplace(_) | ImportDialog::Reading(_)) => {}
            Some(ImportDialog::File(_)) => return true,
            None => return false,
        }
        state.clear_import();
        self.focus.focus(window, cx);
        cx.notify();
        true
    }

    fn open_theme_marketplace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self
            .appearance
            .as_ref()
            .map(|state| state.theme_filter.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        let Ok(registry) = Registry::new() else {
            self.error(ui_text!("settings.appearance.marketplace.search_error"), cx);
            return;
        };
        let Some(state) = &mut self.appearance else {
            return;
        };
        let input = cx.new(|cx| {
            let label = ui_text!("settings.appearance.marketplace.search");
            let end = query.len();
            let mut input = InputState::new(window, cx)
                .placeholder(label)
                .default_value(query);
            input.set_selected_range(end..end, cx);
            input.set_accessibility(
                gpui_kit::base::input::InputAccessibility::new(Some(gpui_kit::Role::TextInput))
                    .with_label(Some(label.into())),
            );
            input
        });
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, _, cx| {
            if !input.read(cx).is_composing()
                && matches!(event, InputEvent::Change | InputEvent::PressEnter { .. })
            {
                this.search_theme_marketplace(
                    false,
                    if matches!(event, InputEvent::Change) {
                        Duration::from_millis(280)
                    } else {
                        Duration::ZERO
                    },
                    cx,
                );
            }
        })
        .detach();
        let lifetime = CancellationToken::new();
        state.import_dialog = Some(ImportDialog::Marketplace(Box::new(Marketplace {
            id: Uuid::new_v4(),
            registry,
            search: lifetime.child_token(),
            lifetime,
            request: Uuid::new_v4(),
            input,
            sort: Sort::default(),
            scroll: ScrollHandle::new(),
            cards: Vec::new(),
            next_offset: None,
            loading: false,
            failed: false,
            installing: None,
        })));
        self.search_theme_marketplace(false, Duration::ZERO, cx);
    }

    pub(in crate::settings) fn theme_marketplace_focus(
        &self,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::FocusHandle> {
        match self.appearance.as_ref()?.import_dialog.as_ref()? {
            ImportDialog::Marketplace(marketplace) => Some(marketplace.input.focus_handle(cx)),
            _ => None,
        }
    }

    fn theme_marketplace(&mut self) -> Option<&mut Marketplace> {
        match self.appearance.as_mut()?.import_dialog.as_mut()? {
            ImportDialog::Marketplace(marketplace) => Some(marketplace),
            _ => None,
        }
    }

    fn search_theme_marketplace(&mut self, more: bool, delay: Duration, cx: &mut Context<Self>) {
        let Some(marketplace) = self.theme_marketplace() else {
            return;
        };
        if marketplace.installing.is_some() {
            return;
        }
        let offset = if more {
            let Some(offset) = marketplace.next_offset.filter(|_| !marketplace.loading) else {
                return;
            };
            offset
        } else {
            marketplace.cards.clear();
            marketplace.next_offset = None;
            marketplace.scroll.set_offset(point(px(0.), px(0.)));
            0
        };
        marketplace.search.cancel();
        marketplace.search = marketplace.lifetime.child_token();
        let cancel = marketplace.search.clone();
        let request = Uuid::new_v4();
        marketplace.request = request;
        marketplace.loading = true;
        marketplace.failed = false;
        let query = marketplace.input.read(cx).value().trim().to_owned();
        let sort = marketplace.sort;
        let registry = marketplace.registry.clone();
        let task = self.runtime.spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => None,
                result = async {
                    tokio::time::sleep(delay).await;
                    registry.search(&query, sort, offset).await.map(|page| (
                        page.listings.into_iter().map(Card::new).collect::<Vec<_>>(),
                        page.next_offset,
                    ))
                } => Some(result),
            }
        });
        cx.spawn(async move |weak, cx| {
            let result = match task.await {
                Ok(Some(result)) => result.ok(),
                Ok(None) => return,
                Err(_) => None,
            };
            let _ = weak.update(cx, |this, cx| {
                let Some(marketplace) = this
                    .theme_marketplace()
                    .filter(|item| item.request == request)
                else {
                    return;
                };
                marketplace.loading = false;
                if let Some((cards, next)) = result {
                    marketplace.next_offset = next;
                    for card in cards {
                        if !marketplace
                            .cards
                            .iter()
                            .any(|item| item.listing.id_prefix() == card.listing.id_prefix())
                        {
                            marketplace.cards.push(card);
                        }
                    }
                } else {
                    marketplace.failed = true;
                    this.error(ui_text!("settings.appearance.marketplace.search_error"), cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn install_marketplace_theme(&mut self, listing: Listing, cx: &mut Context<Self>) {
        let Some(marketplace) = self
            .theme_marketplace()
            .filter(|item| item.installing.is_none())
        else {
            return;
        };
        let id = marketplace.id;
        marketplace.installing = Some(listing.id_prefix().into());
        marketplace
            .input
            .update(cx, |input, cx| input.set_disabled(true, cx));
        let pack = listing.id_prefix().trim_end_matches('/').to_owned();
        let title = listing.title.clone();
        let cancel = marketplace.lifetime.clone();
        let registry = marketplace.registry.clone();
        let task = self.runtime.spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => None,
                result = registry.install(listing) => Some(result),
            }
        });
        cx.spawn(async move |weak, cx| {
            let result = match task.await {
                Ok(Some(result)) => result.ok(),
                Ok(None) => return,
                Err(_) => None,
            };
            let _ = weak.update(cx, |this, cx| {
                let Some(marketplace) = this.theme_marketplace().filter(|item| item.id == id)
                else {
                    return;
                };
                marketplace.installing = None;
                marketplace
                    .input
                    .update(cx, |input, cx| input.set_disabled(false, cx));
                let Some(installed) = result else {
                    this.error(
                        ui_text!("settings.appearance.marketplace.install_error"),
                        cx,
                    );
                    return;
                };
                let count = installed.themes.len();
                let skipped = installed.skipped;
                if this.change(
                    SettingsChange::Theme,
                    move |settings| {
                        let mut customs = custom_themes(settings);
                        for theme in installed.themes {
                            if let Some(current) =
                                customs.iter_mut().find(|item| item.id == theme.id)
                            {
                                current.light = theme.light;
                                current.dark = theme.dark;
                            } else {
                                customs.push(theme);
                            }
                        }
                        settings.extra.insert("customThemes".into(), json!(customs));
                        set_marketplace_option(settings, &pack, "name", title);
                    },
                    cx,
                ) {
                    let message = if skipped == 0 {
                        ui_fmt!("settings.appearance.marketplace.installed", count = count)
                    } else {
                        ui_fmt!(
                            "settings.appearance.marketplace.partially_installed",
                            count = count,
                            skipped = skipped
                        )
                    };
                    this.status(message, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::settings) fn theme_import_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.appearance.as_ref()?.import_dialog.as_ref()?;
        let (id, width, content) = match state {
            ImportDialog::Marketplace(marketplace) => (
                "theme-marketplace",
                790.,
                self.marketplace_contents(marketplace, window, cx),
            ),
            ImportDialog::Reading(_) => (
                "theme-import-reading",
                448.,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(22.))
                    .child(
                        self.import_header(ui_text!("settings.appearance.marketplace.title"), cx),
                    )
                    .child(theme_loading(
                        ui_text!("settings.appearance.theme_import.reading"),
                        &self.palette,
                        cx,
                    ))
                    .into_any_element(),
            ),
            ImportDialog::File(_) => return None,
        };
        Some(
            mumo_dialog(
                id,
                true,
                DialogSize::Center,
                &self.palette,
                self.scheme,
                content,
            )
            .max_width(width)
            .on_dismiss(cx.listener(|this, _, window, cx| {
                this.back_theme_import(window, cx);
            }))
            .into_any_element(),
        )
    }

    fn import_header(&self, title: &'static str, cx: &Context<Self>) -> gpui_kit::Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .text_role(TextRole::PageHeading)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                mumo_icon_button(
                    "close-theme-import",
                    I::X,
                    ui_text!("common.close"),
                    ButtonSize::IconSm,
                    &self.palette,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.back_theme_import(window, cx);
                })),
            )
    }

    pub(super) fn theme_import_picker(&self, cx: &Context<Self>) -> MumoPopover {
        let palette = self.palette;
        let label = ui_text!("settings.appearance.marketplace.title");
        let view = cx.entity().downgrade();
        let choices = [
            (
                true,
                I::Storefront,
                ui_text!("settings.appearance.marketplace.source"),
            ),
            (
                false,
                I::FolderOpen,
                ui_text!("settings.appearance.marketplace.file"),
            ),
        ];
        MumoPopover::new("theme-import-picker")
            .anchor(Anchor::TopRight)
            .offset(px(8.))
            .trigger(
                mumo_button(
                    "theme-import",
                    ButtonVariant::Default,
                    ButtonSize::Default,
                    &palette,
                )
                .accessibility_label(label)
                .child(icon(I::Plus, 16.))
                .child(label),
            )
            .content(move |_, _, cx| {
                let popover = cx.weak_entity();
                div()
                    .flex()
                    .flex_col()
                    .w(px(246.))
                    .gap(px(2.))
                    .p(px(4.))
                    .rounded(px(18.))
                    .border_1()
                    .border_color(surface_border(&palette))
                    .bg(rgb(palette.popover.rgb()))
                    .text_color(rgb(palette.popover_foreground.rgb()))
                    .shadow_lg()
                    .children(choices.into_iter().map(|(online, glyph, title)| {
                        let popover = popover.clone();
                        let view = view.clone();
                        mumo_button(
                            ("theme-import-choice", usize::from(online)),
                            ButtonVariant::Ghost,
                            ButtonSize::Default,
                            &palette,
                        )
                        .accessibility_label(title)
                        .w_full()
                        .rounded(px(14.))
                        .justify_start()
                        .gap(px(10.))
                        .child(icon(glyph, 16.))
                        .child(title)
                        .on_click(move |_, window, cx| {
                            if let Some(popover) = popover.upgrade() {
                                popover.update(cx, |state, cx| state.dismiss(window, cx));
                            }
                            let _ = view.update(cx, |this, cx| {
                                if online {
                                    this.open_theme_marketplace(window, cx);
                                } else {
                                    this.import_theme_file(window, cx);
                                }
                            });
                        })
                    }))
            })
    }

    fn marketplace_contents(
        &self,
        marketplace: &Marketplace,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = &self.palette;
        let muted = rgb(p.muted_foreground.rgb());
        let customs = custom_themes(&self.store.snapshot());
        // Extend the viewport into the dialog padding while keeping the cards aligned.
        let scrollbar_gutter = px(16.);
        let cards = div()
            .grid()
            .grid_cols(if window.viewport_size().width < px(640.) {
                1
            } else {
                2
            })
            .gap(px(10.))
            .children(marketplace.cards.iter().map(|card| {
                let installed = customs
                    .iter()
                    .any(|theme| theme.id.starts_with(card.listing.id_prefix()));
                self.marketplace_card(card, installed, marketplace.installing.as_deref(), cx)
            }));
        let body = div()
            .id("theme-marketplace-results")
            .h_full()
            .overflow_y_scroll()
            .smooth_scroll(&marketplace.scroll)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .pr(scrollbar_gutter)
                    .pb(px(6.))
                    .child(cards)
                    .when(marketplace.loading, |body| {
                        body.child(theme_loading(
                            ui_text!("settings.appearance.marketplace.searching"),
                            p,
                            cx,
                        ))
                    })
                    .when(
                        !marketplace.loading && marketplace.cards.is_empty() && !marketplace.failed,
                        |body| {
                            body.child(empty_note(
                                ui_text!("settings.appearance.marketplace.empty"),
                                p,
                            ))
                        },
                    )
                    .when(
                        !marketplace.loading
                            && (marketplace.next_offset.is_some() || marketplace.failed),
                        |body| {
                            let more = marketplace.next_offset.is_some();
                            body.child(
                                div().flex().justify_center().child(
                                    mumo_button(
                                        "marketplace-more",
                                        ButtonVariant::Outline,
                                        ButtonSize::Default,
                                        p,
                                    )
                                    .disabled(marketplace.installing.is_some())
                                    .text_label(if marketplace.failed {
                                        ui_text!("settings.appearance.marketplace.retry")
                                    } else {
                                        ui_text!("settings.appearance.marketplace.more")
                                    })
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.search_theme_marketplace(more, Duration::ZERO, cx)
                                        },
                                    )),
                                ),
                            )
                        },
                    ),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(22.))
            .pb(px(12.))
            .h((window.viewport_size().height - px(108.)).clamp(px(0.), px(690.)))
            .child(self.import_header(ui_text!("settings.appearance.marketplace.title"), cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex_1().min_w_0().child(input_shell(
                            p,
                            div()
                                .flex()
                                .items_center()
                                .gap(px(9.))
                                .child(div().text_color(muted).child(icon(I::MagnifyingGlass, 17.)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&marketplace.input)),
                                ),
                        )),
                    )
                    .child(
                        mumo_select(
                            "theme-marketplace-sort",
                            SORTS
                                .iter()
                                .map(|(value, label)| {
                                    SelectOption::new(value.key(), crate::i18n::lookup(*label))
                                })
                                .collect(),
                            marketplace.sort.key(),
                            p,
                            self.scheme,
                        )
                        .disabled(marketplace.installing.is_some())
                        .width(150.)
                        .accessibility_label(ui_text!("settings.appearance.marketplace.sort"))
                        .on_change(cx.listener(|this, key, _, cx| {
                            let Some((sort, _)) = SORTS.iter().find(|(sort, _)| sort.key() == key)
                            else {
                                return;
                            };
                            if let Some(marketplace) = this
                                .theme_marketplace()
                                .filter(|item| item.installing.is_none())
                            {
                                marketplace.sort = *sort;
                                this.search_theme_marketplace(false, Duration::ZERO, cx);
                            }
                        })),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .mr(-scrollbar_gutter)
                    .child(body)
                    .child(Scrollbar::vertical(&marketplace.scroll)),
            )
            .child(
                div().flex().justify_end().child(
                    mumo_button(
                        "close-marketplace",
                        ButtonVariant::Default,
                        ButtonSize::Default,
                        p,
                    )
                    .accessibility_label(ui_text!("common.close"))
                    .child(ui_text!("common.close"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.back_theme_import(window, cx);
                    })),
                ),
            )
            .into_any_element()
    }

    fn marketplace_card(
        &self,
        card: &Card,
        installed: bool,
        installing: Option<&str>,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let p = &self.palette;
        let muted = rgb(p.muted_foreground.rgb());
        let item = &card.listing;
        let id = item.id_prefix();
        let listing = item.clone();
        let url = item
            .repository
            .clone()
            .unwrap_or_else(|| item.registry_page.clone());
        let link_name = if item.repository.is_some() {
            ui_text!("settings.appearance.marketplace.repository")
        } else {
            ui_text!("settings.appearance.marketplace.listing")
        };
        let is_installing = installing == Some(item.id_prefix());
        let activity = match (is_installing, installed) {
            (true, _) => ui_text!("settings.appearance.marketplace.installing"),
            (false, true) => ui_text!("settings.appearance.marketplace.installed_button"),
            (false, false) => ui_text!("settings.appearance.marketplace.install"),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .min_w_0()
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(p.border.rgb()))
            .bg(rgba_alpha(p.card, 0.55))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(40.))
                            .flex_shrink_0()
                            .rounded(px(8.))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgb(p.muted.rgb()))
                            .text_color(muted)
                            .child(if let Some(image) = &card.icon {
                                img(image.clone()).size(px(40.)).into_any_element()
                            } else {
                                icon(I::Palette, 20.).into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .truncate()
                                    .text_role(TextRole::InteractiveItem)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(item.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_role(TextRole::Helper)
                                    .text_color(muted)
                                    .child(ui_fmt!(
                                        "settings.appearance.marketplace.publisher_downloads",
                                        publisher = item.publisher,
                                        count = item.downloads,
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(36.))
                    .line_clamp(2)
                    .text_role(TextRole::Secondary)
                    .text_color(muted)
                    .child(item.description.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        mumo_icon_button(
                            SharedString::from(format!("marketplace-link-{id}")),
                            I::ArrowSquareOut,
                            link_name,
                            ButtonSize::Icon,
                            p,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if open::that_detached(&url).is_err() {
                                this.error(
                                    ui_text!("settings.appearance.marketplace.link_error"),
                                    cx,
                                );
                            }
                        })),
                    )
                    .child(
                        mumo_button(
                            SharedString::from(format!("marketplace-install-{id}")),
                            ButtonVariant::Outline,
                            ButtonSize::Default,
                            p,
                        )
                        .accessibility_label(format!("{activity} {}", item.title))
                        .disabled(installed || installing.is_some())
                        .when(is_installing, |button| {
                            button.child(theme_spinner(16., p, cx))
                        })
                        .child(activity)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.install_marketplace_theme(listing.clone(), cx)
                        })),
                    ),
            )
    }
}

fn theme_spinner(size: f32, p: &ThemePalette, cx: &Context<SettingsView>) -> AnyElement {
    let color = rgb(p.primary.rgb());
    if cx.reduce_motion() {
        div()
            .text_color(color)
            .child(icon(I::CircleNotch, size))
            .into_any_element()
    } else {
        spinning_svg("circle-notch", size, 900, color.into()).into_any_element()
    }
}

pub(super) fn theme_loading(
    label: &'static str,
    p: &ThemePalette,
    cx: &Context<SettingsView>,
) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .p(px(18.))
        .text_role(TextRole::Secondary)
        .text_color(rgb(p.muted_foreground.rgb()))
        .child(theme_spinner(18., p, cx))
        .child(label)
}
