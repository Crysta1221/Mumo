use super::*;
use crate::components::snapshot_download::{DialogActions, DialogView, render_dialog};

impl OnboardingView {
    pub(in super::super) fn render_snapshot_dialog(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.snapshot_dialog.as_ref()?;
        Some(render_dialog(
            DialogView {
                id: "ob-snapshot-dialog",
                pack_id: dialog.pack_id,
                title: &dialog.title,
                phase: &dialog.phase,
            },
            DialogActions {
                close: Self::close_snapshot_download,
                start: Self::begin_snapshot_download,
                cancel: Self::cancel_snapshot_download,
                error: |this, error, cx| this.show_error(error, cx),
            },
            &self.palette,
            self.scheme,
            cx,
        ))
    }
}
