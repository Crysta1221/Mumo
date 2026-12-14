pub mod assistant_avatar;
pub mod button;
pub mod dialog;
pub mod gradient_text;
pub(crate) mod grouped_card;
pub mod highlight;
pub(crate) mod input;
pub(crate) use input::SecretInput;
pub mod list_popover;
pub(crate) mod local_models;
pub(crate) mod model_picker;
mod popover;
pub mod progress;
pub(crate) mod provider_options;
pub mod result_card;
pub mod reveal;
pub mod rotating_text;
mod scroll_area;
pub mod segmented;
pub mod select;
pub(crate) mod snapshot_download;
pub mod switch;
pub mod toast;
pub mod tooltip;

pub(crate) fn keyed_id(prefix: &'static str, id: &gpui_kit::ElementId) -> gpui_kit::ElementId {
    gpui_kit::SharedString::from(format!("{prefix}:{id:?}")).into()
}

pub(crate) fn indexed_id(id: &gpui_kit::ElementId, index: usize) -> gpui_kit::ElementId {
    (gpui_kit::SharedString::from(format!("{id:?}")), index).into()
}

pub use assistant_avatar::{AssistantAvatar, AvatarMood, AvatarVariant, assistant_avatar};
pub use button::{ButtonSize, ButtonVariant, mumo_button, mumo_icon_button, mumo_toggle_button};
pub use dialog::{DialogSize, MumoDialog, mumo_dialog};
pub use gradient_text::{GradientText, gradient_text};
pub use highlight::{
    HighlightText, first_match_byte_range, highlight_band_text, match_byte_ranges,
};
pub use list_popover::{
    ListPopoverList, ListPopoverSelected, PhosphorIconLead, PopoverItem, PopoverLeading,
    list_popover, render_leading,
};
pub use popover::MumoPopover;
pub use progress::{MumoProgress, mumo_progress};
pub use result_card::{ResultCard, result_card};
pub use reveal::{Reveal, reveal};
pub use rotating_text::{EmptyHeadline, HEADLINES, Headline, empty_headline};
pub(crate) use scroll_area::{SmoothScrollExt, WheelScroll, scroll_to_smooth_item};
pub use segmented::{SegmentedControl, SegmentedSize, mumo_segmented};
pub use select::{MumoSelect, SelectOption, SelectSize, mumo_select};
pub use switch::{MumoSwitch, mumo_switch};
pub use toast::{MumoToast, ToastMessage, ToastTone, mumo_toast};
pub use tooltip::{shortcut_badge, with_tooltip, with_tooltip_shortcut};
