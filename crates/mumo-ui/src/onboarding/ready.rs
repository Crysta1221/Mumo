mod install;
#[cfg(test)]
mod tests;
mod view;

use gpui_kit::{Context, Window, point, px};
use mumo_core::storage::SettingsFile;
use serde_json::json;

use super::{OnboardingEvent, OnboardingView, Step, draft::apply_draft};
use crate::turn_config::roles::{Role, role_pin, set_role_pin};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Provider,
    Model(Role),
    Snapshot,
    Inpaint,
    Save,
}

impl Job {
    fn required(self) -> bool {
        matches!(
            self,
            Self::Provider | Self::Model(Role::Translate) | Self::Save
        )
    }
}

#[derive(Default, PartialEq, Eq, Debug, Clone, Copy)]
enum Stage {
    #[default]
    Review,
    Running,
    RequiredFailure,
    OptionalFailure,
    Complete,
}

#[derive(Debug, PartialEq)]
enum Status {
    Waiting,
    Active,
    Done,
    Failed(String),
}

#[derive(Default)]
pub(super) struct SetupState {
    stage: Stage,
    jobs: Vec<(Job, Status)>,
    fraction: Option<f32>,
    skipped: bool,
    launch_after_save: bool,
    omitted_shared: Option<String>,
}

impl SetupState {
    fn start(draft: &SettingsFile) -> Self {
        let snapshot = draft.snapshot_settings();
        let mut jobs = vec![(Job::Provider, Status::Waiting)];
        for role in Role::ALL {
            if role == Role::Translate || role_pin(draft, role).is_some() {
                jobs.push((Job::Model(role), Status::Waiting));
            }
        }
        if snapshot.enabled {
            jobs.push((Job::Snapshot, Status::Waiting));
            if snapshot.inpaint_enabled {
                jobs.push((Job::Inpaint, Status::Waiting));
            }
        }
        jobs.push((Job::Save, Status::Waiting));
        Self {
            stage: Stage::Running,
            jobs,
            fraction: None,
            skipped: false,
            launch_after_save: false,
            omitted_shared: None,
        }
    }

    fn failed_shared_model(&self, draft: &SettingsFile) -> Option<String> {
        let shared = draft.model_settings().shared()?;
        self.failed()
            .any(|job| matches!(job, Job::Model(role) if role_pin(draft, role) == Some(shared)))
            .then(|| shared.to_owned())
    }

    fn failed(&self) -> impl Iterator<Item = Job> + '_ {
        self.jobs
            .iter()
            .filter_map(|(job, status)| matches!(status, Status::Failed(_)).then_some(*job))
    }

    // Continue independent optional jobs. Saving is gated on an explicit decision.
    fn next(&mut self) -> Option<Job> {
        let mut optional_failure = false;
        let mut no_ocr = false;
        for (job, status) in &mut self.jobs {
            match status {
                Status::Done => continue,
                Status::Active => return None,
                Status::Failed(_) if job.required() => {
                    self.stage = Stage::RequiredFailure;
                    return None;
                }
                Status::Failed(_) => {
                    optional_failure = true;
                    no_ocr |= *job == Job::Snapshot;
                    continue;
                }
                Status::Waiting => {}
            }
            if *job == Job::Inpaint && no_ocr {
                continue;
            }
            if *job == Job::Save && optional_failure {
                self.stage = Stage::OptionalFailure;
                return None;
            }
            *status = Status::Active;
            self.fraction = None;
            return Some(*job);
        }
        self.stage = Stage::Complete;
        None
    }

    fn finish_job(&mut self, job: Job, result: Result<(), String>) {
        if let Some((_, status)) = self
            .jobs
            .iter_mut()
            .find(|(id, status)| *id == job && *status == Status::Active)
        {
            *status = result.map_or_else(Status::Failed, |()| Status::Done);
        }
    }

    fn omit_failures(&self, draft: &mut SettingsFile) {
        if self.stage != Stage::OptionalFailure {
            return;
        }
        for job in self.failed() {
            match job {
                Job::Model(role) if role != Role::Translate => set_role_pin(draft, role, None),
                Job::Snapshot => set_snapshot(draft, false, false),
                Job::Inpaint => set_snapshot(draft, true, false),
                _ => {}
            }
        }
    }
}

fn save_selection(current: &mut SettingsFile, draft: &SettingsFile, omitted: Option<&str>) {
    apply_draft(current, draft);
    // Preserve unrelated or changed legacy preferences, and models usable in other roles.
    if let Some(id) = omitted
        && current.model_settings().shared() == Some(id)
        && !Role::ALL
            .into_iter()
            .any(|role| role_pin(draft, role) == Some(id))
    {
        current.extra.remove("model");
    }
}

fn set_snapshot(draft: &mut SettingsFile, enabled: bool, inpaint: bool) {
    draft.extra.insert("snapshotEnabled".into(), json!(enabled));
    draft
        .extra
        .insert("snapshotInpaintEnabled".into(), json!(enabled && inpaint));
}

impl OnboardingView {
    pub(super) fn skip_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step != Step::Welcome || self.is_any_busy() || self.dialog_open {
            return;
        }
        self.setup = SetupState {
            stage: Stage::Complete,
            skipped: true,
            ..Default::default()
        };
        self.go_to_step(Step::Ready, window, cx);
    }

    pub(super) fn final_busy(&self) -> bool {
        self.setup.stage == Stage::Running
    }

    pub(super) fn final_complete(&self) -> bool {
        self.setup.stage == Stage::Complete
    }

    pub(super) fn final_back_allowed(&self) -> bool {
        self.setup.stage == Stage::Review
    }

    pub(super) fn final_primary_label(&self) -> &'static str {
        match self.setup.stage {
            Stage::Review => ui_text!("onboarding_final.start"),
            Stage::Running => "",
            Stage::RequiredFailure | Stage::OptionalFailure => ui_text!("common.retry"),
            Stage::Complete => ui_text!("onboarding_final.launch"),
        }
    }

    pub(super) fn final_primary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step != Step::Ready || self.is_any_busy() {
            return;
        }
        match self.setup.stage {
            Stage::Running => return,
            Stage::Complete => {
                cx.emit(OnboardingEvent::Completed);
                return;
            }
            Stage::Review | Stage::RequiredFailure | Stage::OptionalFailure => {}
        }
        self.setup = SetupState {
            omitted_shared: self.setup.omitted_shared.take(),
            ..SetupState::start(&self.draft)
        };
        self.focus.focus(window, cx);
        self.toast.change_screen();
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.advance_setup(cx);
    }

    fn advance_setup(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(job) = self.setup.next() else {
            self.scroll.set_offset(point(px(0.), px(0.)));
            if self.setup.stage == Stage::Complete {
                self.pending_provider = None;
                if self.setup.launch_after_save {
                    cx.emit(OnboardingEvent::Completed);
                }
            }
            return;
        };

        if job == Job::Save {
            let paths = self.paths.clone();
            let draft = self.draft.clone();
            let pending = self.pending_provider.clone();
            let store = self.store.clone();
            let omitted = self.setup.omitted_shared.clone();
            let task = self.runtime.spawn_blocking(move || {
                let edit = |current: &mut SettingsFile| {
                    save_selection(current, &draft, omitted.as_deref())
                };
                match pending {
                    Some(provider) => provider.commit(&paths, &store, edit),
                    None => store.patch(edit),
                }
            });
            cx.spawn(async move |weak, cx| {
                let result = task
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                let _ = weak.update(cx, |this, cx| {
                    this.setup.finish_job(job, result);
                    this.advance_setup(cx);
                });
            })
            .detach();
            return;
        }

        self.prepare_job(job, cx);
    }
}
