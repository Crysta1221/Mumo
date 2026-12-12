//! Ephemeral Windows UI Automation container lookup for snapshot patches.
//!
//! Queries `ElementFromPoint` once per captured block inside the OCR worker thread and
//! immediately releases COM/UIA objects before returning, keeping 0 bytes resident.

use super::patch::Patch;
use super::state::Region;

#[cfg(windows)]
pub(crate) fn refine_patches_with_uia(region: Region, patches: &mut [Patch]) {
    imp::refine_patches_with_uia(region, patches);
}

#[cfg(not(windows))]
pub(crate) fn refine_patches_with_uia(_region: Region, _patches: &mut [Patch]) {}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, UIA_ButtonControlTypeId, UIA_HeaderItemControlTypeId,
        UIA_HyperlinkControlTypeId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId,
        UIA_TabItemControlTypeId,
    };

    use super::super::patch::{Patch, TextAlign};
    use super::super::state::Region;

    const CONTAINER_PAD_PX: i32 = 4;
    const ENCLOSE_TOLERANCE_PX: i32 = 3;
    const CENTER_TOLERANCE_RATIO: f32 = 0.16;

    struct ComGuard(bool);

    impl ComGuard {
        fn init() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Self(hr.is_ok())
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    pub(super) fn refine_patches_with_uia(region: Region, patches: &mut [Patch]) {
        if patches.is_empty() || region.w <= 0 || region.h <= 0 {
            return;
        }
        let _com = ComGuard::init();
        let Ok(automation): windows::core::Result<IUIAutomation> =
            (unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) })
        else {
            return;
        };

        for patch in patches.iter_mut() {
            if patch.h <= 0 || patch.w <= 0 || patch.backdrop.is_some() {
                continue;
            }
            // Only refine compact UI controls and single-line headers/labels.
            if !patch.one_line && patch.h > (patch.em.round() as i32 * 4).max(72) {
                continue;
            }
            let screen_pt = POINT {
                x: region.x + patch.x + patch.w / 2,
                y: region.y + patch.y + patch.h / 2,
            };
            let Ok(element) = (unsafe { automation.ElementFromPoint(screen_pt) }) else {
                continue;
            };
            let Ok(rect) = (unsafe { element.CurrentBoundingRectangle() }) else {
                continue;
            };
            let control_type = unsafe { element.CurrentControlType() }.ok();
            apply_container_bounds(region, patch, rect, control_type.map(|c| c.0));
        }
    }

    fn apply_container_bounds(
        region: Region,
        patch: &mut Patch,
        rect: RECT,
        control_type: Option<i32>,
    ) {
        let cw = rect.right - rect.left;
        let ch = rect.bottom - rect.top;
        if cw <= 0 || ch <= 0 {
            return;
        }
        // Ignore oversized containers (whole window/document panes).
        if cw > region.w || ch > (patch.h * 3).max(72) {
            return;
        }

        let left = (rect.left - region.x).max(0);
        let top = (rect.top - region.y).max(0);
        let right = (rect.right - region.x).min(region.w);
        let bottom = (rect.bottom - region.y).min(region.h);
        if right <= left || bottom <= top {
            return;
        }

        // Verify the UIA element actually encloses this patch.
        if left > patch.x + ENCLOSE_TOLERANCE_PX
            || right < patch.x + patch.w - ENCLOSE_TOLERANCE_PX
            || top > patch.y + ENCLOSE_TOLERANCE_PX
            || bottom < patch.y + patch.h - ENCLOSE_TOLERANCE_PX
        {
            return;
        }

        let inner_left = (left + CONTAINER_PAD_PX).min(patch.x);
        let inner_right = (right - CONTAINER_PAD_PX).max(patch.x + patch.w);
        let inner_w = (inner_right - inner_left).max(patch.w);

        // Clamp rightward growth so translations do not bleed across control borders.
        let right_budget = (inner_right - patch.x).max(patch.w);
        patch.max_w = patch.max_w.min(right_budget).max(patch.w);
        patch.min_x = patch.min_x.max(inner_left).min(patch.x);

        let is_compact_control = matches!(
            control_type,
            Some(c)
                if c == UIA_ButtonControlTypeId.0
                    || c == UIA_TabItemControlTypeId.0
                    || c == UIA_HeaderItemControlTypeId.0
                    || c == UIA_MenuItemControlTypeId.0
                    || c == UIA_HyperlinkControlTypeId.0
                    || c == UIA_ListItemControlTypeId.0
        );

        // Detect centered labels inside buttons/tabs/headers.
        if patch.one_line && (is_compact_control || inner_w >= patch.w + 16) {
            let patch_center = patch.x as f32 + patch.w as f32 * 0.5;
            let container_center = inner_left as f32 + inner_w as f32 * 0.5;
            let offset_ratio = (patch_center - container_center).abs() / inner_w.max(1) as f32;
            if offset_ratio <= CENTER_TOLERANCE_RATIO {
                patch.align = TextAlign::Center;
                patch.min_x = inner_left;
                patch.max_w = inner_w.min(region.w - inner_left).max(patch.w);
            }
        }
    }
}
