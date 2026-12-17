use super::*;

#[test]
fn optional_failure_only_removes_an_unchanged_unusable_legacy_fallback() {
    let mut draft = fixture();
    draft.set_shared_model("provider:failed");
    set_role_pin(&mut draft, Role::Talk, Some("provider:failed".into()));
    let setup = attempt(&draft, &[Job::Model(Role::Talk)]);
    let omitted = setup.failed_shared_model(&draft);
    let mut current = draft.clone();
    setup.omit_failures(&mut draft);
    save_selection(&mut current, &draft, omitted.as_deref());
    assert_eq!(current.model_settings().shared(), None);
    current.set_shared_model("provider:other");
    save_selection(&mut current, &draft, omitted.as_deref());
    assert_eq!(current.model_settings().shared(), Some("provider:other"));
    current.set_shared_model("provider:failed");
    set_role_pin(&mut draft, Role::Translate, Some("provider:failed".into()));
    save_selection(&mut current, &draft, omitted.as_deref());
    assert_eq!(current.model_settings().shared(), Some("provider:failed"));
}

fn fixture() -> SettingsFile {
    let mut draft = SettingsFile::default();
    set_role_pin(
        &mut draft,
        Role::Translate,
        Some("provider:translate".into()),
    );
    set_snapshot(&mut draft, true, true);
    draft
}

fn attempt(draft: &SettingsFile, failures: &[Job]) -> SetupState {
    let mut setup = SetupState::start(draft);
    while let Some(job) = setup.next() {
        assert_eq!(setup.stage, Stage::Running);
        assert!(setup.next().is_none(), "must not start a second job");
        let result = if failures.contains(&job) {
            Err("fixture".to_owned())
        } else {
            Ok(())
        };
        setup.finish_job(job, result);
    }
    setup
}

#[test]
fn required_failure_never_completes_or_offers_partial_save() {
    for failure in [Job::Provider, Job::Model(Role::Translate), Job::Save] {
        let mut draft = fixture();
        let setup = attempt(&draft, &[failure]);
        assert_eq!(setup.stage, Stage::RequiredFailure);
        assert!(
            setup
                .jobs
                .iter()
                .all(|(job, status)| *job != Job::Save || *status != Status::Done)
        );
        setup.omit_failures(&mut draft);
        assert_eq!(draft, fixture());
        assert_eq!(attempt(&draft, &[]).stage, Stage::Complete);
    }
}

#[test]
fn missing_ocr_skips_inpaint_and_does_not_apply_before_consent() {
    let mut draft = fixture();
    let setup = attempt(&draft, &[Job::Snapshot]);
    assert_eq!(setup.stage, Stage::OptionalFailure);
    assert!(setup.jobs.contains(&(Job::Inpaint, Status::Waiting)));
    assert!(setup.jobs.contains(&(Job::Save, Status::Waiting)));
    assert!(draft.snapshot_settings().enabled);
    setup.omit_failures(&mut draft);
    assert!(!draft.snapshot_settings().enabled);
    assert!(!draft.snapshot_settings().inpaint_enabled);
}

#[test]
fn partial_setup_preserves_ocr_and_successful_roles() {
    let mut draft = fixture();
    set_role_pin(&mut draft, Role::Talk, Some("provider:talk".into()));
    set_role_pin(&mut draft, Role::Learn, Some("provider:learn".into()));
    let setup = attempt(&draft, &[Job::Inpaint, Job::Model(Role::Learn)]);
    assert_eq!(setup.stage, Stage::OptionalFailure);
    assert!(setup.jobs.contains(&(Job::Snapshot, Status::Done)));
    assert_eq!(role_pin(&draft, Role::Learn), Some("provider:learn"));
    setup.omit_failures(&mut draft);
    assert!(draft.snapshot_settings().enabled);
    assert!(!draft.snapshot_settings().inpaint_enabled);
    assert_eq!(
        role_pin(&draft, Role::Translate),
        Some("provider:translate")
    );
    assert_eq!(role_pin(&draft, Role::Talk), Some("provider:talk"));
    assert_eq!(role_pin(&draft, Role::Learn), None);
    assert_eq!(attempt(&draft, &[]).stage, Stage::Complete);
}

#[test]
fn omitting_a_snapshot_model_restores_translation_fallback_without_disabling_ocr() {
    let mut draft = fixture();
    set_role_pin(&mut draft, Role::Snapshot, Some("provider:missing".into()));
    let setup = attempt(&draft, &[Job::Model(Role::Snapshot)]);
    setup.omit_failures(&mut draft);
    assert!(draft.snapshot_settings().enabled);
    assert!(draft.snapshot_settings().inpaint_enabled);
    assert_eq!(role_pin(&draft, Role::Snapshot), None);
    assert_eq!(
        role_pin(&draft, Role::Translate),
        Some("provider:translate")
    );
}

#[test]
fn snapshot_off_cannot_start_a_dependent_download() {
    let mut draft = fixture();
    set_snapshot(&mut draft, false, true);
    let setup = SetupState::start(&draft);
    assert!(!draft.snapshot_settings().inpaint_enabled);
    assert!(
        !setup
            .jobs
            .iter()
            .any(|(job, _)| matches!(job, Job::Snapshot | Job::Inpaint))
    );
}
