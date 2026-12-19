use std::sync::mpsc;

pub(super) fn stop_requested() -> bool {
    false
}

pub(super) struct CtrlGuard;

impl CtrlGuard {
    pub(super) fn install(_wake: mpsc::SyncSender<()>) -> Self {
        Self
    }
}
