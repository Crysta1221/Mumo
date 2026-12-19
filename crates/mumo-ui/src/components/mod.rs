pub mod assistant_avatar;
mod controls;
mod layout;
mod models;
mod overlays;
pub mod progress;
pub mod reveal;
mod text;

pub use controls::{button, segmented, select, switch};
pub(crate) use controls::{input, validation};
pub(crate) use input::SecretInput;
pub(crate) use layout::grouped_card;
pub use layout::result_card;
pub(crate) use models::{local_models, model_picker, provider_options, snapshot_download};
pub use overlays::{dialog, list_popover, toast, tooltip};
pub use text::{gradient_text, highlight, rotating_text};

pub(crate) fn keyed_id(prefix: &'static str, id: &gpui_kit::ElementId) -> gpui_kit::ElementId {
    gpui_kit::SharedString::from(format!("{prefix}:{id:?}")).into()
}

pub(crate) fn indexed_id(id: &gpui_kit::ElementId, index: usize) -> gpui_kit::ElementId {
    (gpui_kit::SharedString::from(format!("{id:?}")), index).into()
}

pub use assistant_avatar::{AssistantAvatar, AvatarMood, AvatarVariant, assistant_avatar};
pub use button::{ButtonSize, ButtonVariant, mumo_button, mumo_icon_button};
pub use dialog::{DialogSize, MumoDialog, mumo_dialog};
pub use gradient_text::{GradientText, gradient_text};
pub use highlight::{
    HighlightText, first_match_byte_range, highlight_band_text, match_byte_ranges,
};
pub(crate) use layout::scroll_area::{SmoothScrollExt, WheelScroll, scroll_to_smooth_item};
pub use list_popover::{
    ListPopoverList, ListPopoverSelected, PhosphorIconLead, PopoverItem, PopoverLeading,
    list_popover, render_leading,
};
pub use overlays::popover::MumoPopover;
pub use progress::{MumoProgress, mumo_progress};
pub use result_card::{ResultCard, result_card};
pub use reveal::{Reveal, reveal};
pub use rotating_text::{EmptyHeadline, Headline, empty_headline};
pub use segmented::{SegmentedControl, SegmentedSize, mumo_segmented};
pub use select::{MumoSelect, SelectOption, SelectSize, mumo_select};
pub use switch::{MumoSwitch, mumo_switch};
pub use toast::{MumoToast, ToastMessage, ToastTone, mumo_toast};
pub use tooltip::{shortcut_badge, with_tooltip, with_tooltip_shortcut};
