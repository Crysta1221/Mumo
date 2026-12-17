use super::{Job, OnboardingView, Role, Status, role_pin};
use crate::turn_config::{Model, models_from_catalog, roles::role_allows};
use gpui_kit::Context;
use mumo_core::{
    byok::{
        MANAGED_LOCAL_PROVIDER_ID,
        managed_local::{self, Variant},
    },
    paths::AppPaths,
    snapshot::{
        Snapshot,
        models::{self, OcrDownloadProgress, OcrStatus},
    },
    storage::{ProviderStore, SettingsFile},
};
use tokio::{
    sync::mpsc::{UnboundedSender, unbounded_channel},
    task::JoinHandle,
};
use uuid::Uuid;

struct Download {
    repo: String,
    revision: String,
    variant: Variant,
}

impl OnboardingView {
    pub(super) fn prepare_job(&mut self, job: Job, cx: &mut Context<Self>) {
        match job {
            Job::Provider => {
                let model = self.assigned_model(Role::Translate);
                let result = model
                    .filter(|m| !m.target.provider_id.is_empty())
                    .map(|_| ())
                    .ok_or_else(|| ui_text!("onboarding_final.missing_provider").to_owned());
                self.setup.finish_job(job, result);
                self.advance_setup(cx);
            }
            Job::Model(role) => {
                let Some(model) = self.assigned_model(role) else {
                    self.setup.finish_job(
                        job,
                        Err(ui_text!("onboarding_final.missing_model").to_owned()),
                    );
                    self.advance_setup(cx);
                    return;
                };
                // Do not try to download a shared file twice in a single attempt.
                let prior =
                    self.setup
                        .jobs
                        .iter()
                        .find_map(|(other, status)| match (other, status) {
                            (Job::Model(other), Status::Failed(reason))
                                if role_pin(&self.draft, *other)
                                    == Some(model.reference.as_str())
                                    && matches!(role, Role::Talk | Role::Learn)
                                    && matches!(other, Role::Talk | Role::Learn) =>
                            {
                                Some(reason.clone())
                            }
                            _ => None,
                        });
                if let Some(reason) = prior {
                    self.setup.finish_job(job, Err(reason));
                    self.advance_setup(cx);
                    return;
                }
                let paths = self.paths.clone();
                let draft = self.draft.clone();
                let pending = self.pending_provider.as_ref().map(|p| p.file.clone());
                let download = self
                    .local_plan
                    .pending()
                    .find(|(_, v)| v.sha256 == model.raw_model_id)
                    .map(|(repo, variant)| Download {
                        repo: repo.repo.clone(),
                        revision: repo.revision.clone(),
                        variant: variant.clone(),
                    });
                let (tx, rx) = unbounded_channel();
                let task = self.runtime.spawn(async move {
                    if model.target.provider_id == MANAGED_LOCAL_PROVIDER_ID {
                        install_model(&paths, &draft, role, model, download, tx).await
                    } else {
                        let id = &model.target.provider_id;
                        let provider = match pending.filter(|p| p.id == *id) {
                            Some(file) => file,
                            None => ProviderStore::new(&paths)
                                .load(id)
                                .map_err(|err| err.to_string())?,
                        };
                        verify_assignment(
                            &draft,
                            role,
                            &models_from_catalog(&draft, &[provider], &[]),
                        )
                    }
                });
                self.track_job(job, task, rx, |p| (p.received, p.total), cx);
            }
            Job::Snapshot | Job::Inpaint => {
                let snapshot = self.snapshot.clone();
                let (tx, rx) = unbounded_channel();
                let task = self.runtime.spawn(async move {
                    let snapshot = snapshot
                        .ok_or_else(|| ui_text!("onboarding_final.unavailable").to_owned())?;
                    install_pack(snapshot, job, tx).await
                });
                self.track_job(job, task, rx, |p| (p.received, p.total), cx);
            }
            Job::Save => unreachable!("save is the final transaction, not a preparation job"),
        }
    }

    fn track_job<T: 'static>(
        &mut self,
        job: Job,
        task: JoinHandle<Result<(), String>>,
        mut updates: tokio::sync::mpsc::UnboundedReceiver<T>,
        bytes: fn(T) -> (u64, u64),
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |weak, cx| {
            while let Some(update) = updates.recv().await {
                let (received, total) = bytes(update);
                let _ = weak.update(cx, |this, cx| {
                    this.setup.fraction =
                        (total > 0).then(|| (received as f32 / total as f32).min(1.));
                    cx.notify();
                });
            }
            let result = task.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = weak.update(cx, |this, cx| {
                this.setup.finish_job(job, result);
                this.advance_setup(cx);
            });
        })
        .detach();
    }

    pub(super) fn assigned_model(&self, role: Role) -> Option<Model> {
        let pin = role_pin(&self.draft, role)?;
        self.role_models()
            .into_iter()
            .find(|m| m.reference == pin && role_allows(m, role))
    }
}

fn verify_assignment(draft: &SettingsFile, role: Role, available: &[Model]) -> Result<(), String> {
    if available.iter().any(|model| {
        Some(model.reference.as_str()) == role_pin(draft, role) && role_allows(model, role)
    }) {
        Ok(())
    } else {
        Err(ui_text!("onboarding_final.missing_model").to_owned())
    }
}

async fn install_model(
    paths: &AppPaths,
    draft: &SettingsFile,
    role: Role,
    model: Model,
    download: Option<Download>,
    tx: UnboundedSender<managed_local::Progress>,
) -> Result<(), String> {
    let installed = managed_local::local_models_list(paths)?
        .into_iter()
        .find(|item| item.id == model.raw_model_id && managed_local::is_runtime_installed(paths));
    let installed = match (installed, download) {
        (Some(item), _) => item,
        (None, Some(download)) => managed_local::local_model_install(
            paths,
            Uuid::new_v4(),
            download.repo,
            download.revision,
            download.variant.file,
            tx,
        )
        .await?
        .ok_or_else(|| ui_text!("onboarding_final.interrupted").to_owned())?,
        (None, None) => return Err(ui_text!("onboarding_final.missing_model").to_owned()),
    };
    // The actual GGUF profile can be stricter than the repository metadata.
    verify_assignment(draft, role, &models_from_catalog(draft, &[], &[installed]))
}

async fn install_pack(
    snapshot: Snapshot,
    job: Job,
    tx: UnboundedSender<OcrDownloadProgress>,
) -> Result<(), String> {
    let present = |status: &OcrStatus| {
        if job == Job::Snapshot {
            status.base_installed
        } else {
            status.inpaint_installed
        }
    };
    if present(&models::snapshot_ocr_status(&snapshot).await?) {
        return Ok(());
    }
    let pack = if job == Job::Snapshot {
        "base"
    } else {
        models::INPAINT_PACK_ID
    };
    let installed =
        models::snapshot_ocr_install(&snapshot, pack.to_owned(), Uuid::new_v4(), tx).await?;
    if installed.as_ref().is_some_and(present) {
        Ok(())
    } else {
        Err(ui_text!("onboarding_final.interrupted").to_owned())
    }
}
