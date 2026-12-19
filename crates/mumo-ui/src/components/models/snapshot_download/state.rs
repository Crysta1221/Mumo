use gpui_kit::Context;
use mumo_core::snapshot::{
    Snapshot,
    models::{self, OcrDownloadProgress, OcrStatus},
};
use tokio::runtime::Handle;
use uuid::Uuid;

pub(crate) enum DownloadPhase {
    Confirm,
    Active {
        id: Uuid,
        phase: &'static str,
        received: u64,
        total: u64,
        cancelling: bool,
    },
    Complete,
    Error(String),
}

impl DownloadPhase {
    fn active_id(&self) -> Option<Uuid> {
        match self {
            Self::Active { id, .. } => Some(*id),
            _ => None,
        }
    }

    pub fn cancel(&mut self) -> bool {
        let Self::Active { id, cancelling, .. } = self else {
            return false;
        };
        if *cancelling {
            return false;
        }
        if !models::snapshot_ocr_cancel(*id) {
            return false;
        }
        *cancelling = true;
        true
    }

    pub fn start<V: 'static>(
        &mut self,
        snapshot: Snapshot,
        pack: &'static str,
        runtime: &Handle,
        current: fn(&mut V) -> Option<&mut DownloadPhase>,
        done: impl FnOnce(&mut V, Result<Option<OcrStatus>, String>, &mut Context<V>) + 'static,
        cx: &mut Context<V>,
    ) {
        if self.active_id().is_some() {
            return;
        }
        let id = Uuid::new_v4();
        *self = Self::Active {
            id,
            phase: "prepare",
            received: 0,
            total: 0,
            cancelling: false,
        };
        cx.notify();
        let (sender, mut updates) = tokio::sync::mpsc::unbounded_channel::<OcrDownloadProgress>();
        let task = runtime.spawn(models::snapshot_ocr_install(
            &snapshot,
            pack.to_owned(),
            id,
            sender,
        ));
        cx.spawn(async move |weak, cx| {
            while let Some(update) = updates.recv().await {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(Self::Active {
                        id: active,
                        phase,
                        received,
                        total,
                        ..
                    }) = current(this)
                        && *active == id
                    {
                        *phase = update.phase;
                        *received = update.received;
                        *total = update.total;
                        cx.notify();
                    }
                });
            }
            let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update(cx, |this, cx| {
                if current(this).is_some_and(|phase| phase.active_id() == Some(id)) {
                    done(this, result, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
