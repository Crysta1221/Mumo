//! `SetWinEventHook` tracking for a single anchored target window.

#[cfg(windows)]
use super::state::{Region, WindowAnchor};

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::ffi::c_void;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_UNCLOAKED,
        GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, OBJID_WINDOW,
        WINEVENT_OUTOFCONTEXT,
    };

    use super::super::overlay;
    use super::super::select;
    use super::{Region, WindowAnchor};

    #[derive(Clone, Copy)]
    struct TrackState {
        hook: isize,
        anchor: WindowAnchor,
        region: Region,
        base_dpi: u32,
        base_size: (i32, i32),
    }

    thread_local! {
        static TRACK: RefCell<Option<TrackState>> = const { RefCell::new(None) };
    }

    pub(crate) fn attach(anchor: Option<WindowAnchor>, region: Region) {
        detach();
        let Some(anchor) = anchor else {
            return;
        };
        if anchor.hwnd == 0 {
            return;
        }
        let hwnd = HWND(anchor.hwnd as *mut c_void);
        unsafe {
            let mut pid = 0u32;
            let thread = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if thread == 0 {
                return;
            }
            let hook = SetWinEventHook(
                EVENT_OBJECT_DESTROY,
                EVENT_OBJECT_UNCLOAKED.max(EVENT_OBJECT_LOCATIONCHANGE),
                None,
                Some(win_event_proc),
                pid,
                thread,
                WINEVENT_OUTOFCONTEXT,
            );
            if !hook.is_invalid() {
                TRACK.with(|slot| {
                    *slot.borrow_mut() = Some(TrackState {
                        hook: hook.0 as isize,
                        anchor,
                        region,
                        base_dpi: anchor.dpi.max(96),
                        base_size: (region.w, region.h),
                    });
                });
            }
        }
    }

    pub(crate) fn detach() {
        let prev = TRACK.with(|slot| slot.borrow_mut().take());
        if let Some(state) = prev
            && state.hook != 0
        {
            unsafe {
                let _ = UnhookWinEvent(HWINEVENTHOOK(state.hook as *mut c_void));
            }
        }
    }

    fn compute_region(state: &TrackState, hwnd: HWND) -> Option<Region> {
        let bounds = select::frame_bounds(hwnd)?;
        if state.anchor.whole {
            let visible = select::snap_bounds(hwnd, &bounds);
            Some(Region {
                x: visible.left,
                y: visible.top,
                w: visible.right - visible.left,
                h: visible.bottom - visible.top,
            })
        } else {
            let current_dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            let base_dpi = state.base_dpi.max(96);
            let scale = |v: i32| {
                if current_dpi == base_dpi {
                    v
                } else {
                    (v as f64 * current_dpi as f64 / base_dpi as f64).round() as i32
                }
            };
            Some(Region {
                x: bounds.left + scale(state.anchor.dx),
                y: bounds.top + scale(state.anchor.dy),
                w: scale(state.base_size.0).max(1),
                h: scale(state.base_size.1).max(1),
            })
        }
    }

    unsafe extern "system" fn win_event_proc(
        _hook: HWINEVENTHOOK,
        _event: u32,
        hwnd: HWND,
        id_object: i32,
        id_child: i32,
        _event_thread: u32,
        _event_time: u32,
    ) {
        if id_object != OBJID_WINDOW.0 || id_child != 0 || select::is_active() {
            return;
        }
        let Some(current) = TRACK.with(|slot| *slot.borrow()) else {
            return;
        };
        if current.anchor.hwnd != hwnd.0 as isize {
            return;
        }

        unsafe {
            if !IsWindow(Some(hwnd)).as_bool()
                || !IsWindowVisible(hwnd).as_bool()
                || select::is_cloaked(hwnd)
            {
                super::super::on_tracked_window_closed();
                return;
            }

            if IsIconic(hwnd).as_bool() {
                overlay::set_minimized(true);
                return;
            }

            overlay::set_minimized(false);
            let Some(new_region) = compute_region(&current, hwnd) else {
                return;
            };
            if new_region == current.region {
                return;
            }
            TRACK.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.region = new_region;
                }
            });

            if (new_region.w, new_region.h) != (current.region.w, current.region.h) {
                overlay::clear_patches();
                overlay::show_frame(new_region);
                super::super::on_tracked_region_resized(new_region);
            } else {
                overlay::move_to(new_region.x, new_region.y);
                super::super::on_tracked_region_moved(new_region);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub(crate) fn detach() {}
}

#[cfg(windows)]
pub(crate) use imp::attach;
pub(crate) use imp::detach;
