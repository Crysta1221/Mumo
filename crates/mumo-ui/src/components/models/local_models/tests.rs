use mumo_core::byok::managed_local::{
    self, InstalledModel, PLAMO_0_8B_TERMS_URL, PRIMARY_LOCAL_MODEL_REPO, Variant,
};

use super::{
    catalog::RECOMMENDED_LOCAL_MODELS,
    dialog::{
        VARIANT_GAP, VARIANT_MIN_HEIGHT, download_total_summary_for_estimate, selected_index,
        should_show_quantization_picker, variant_viewport_height,
    },
    installed_repo,
    jobs::{download_feedback, validate_search},
    preferred_variant_file,
};

#[test]
fn failed_role_save_never_reports_an_install_as_fully_configured() {
    let model = InstalledModel {
        id: "installed-id".into(),
        repo: "test/local".into(),
        file: "test-model.gguf".into(),
        size: 1,
        profile: managed_local::Profile::Chat,
    };
    let error = download_feedback(Ok(Some(model)), |id| {
        assert_eq!(id, "installed-id");
        Err(std::io::Error::other("test-save-failure"))
    })
    .unwrap_err();
    assert!(error.contains("test-model"));
    assert!(error.contains("test-save-failure"));
}

#[test]
fn failed_and_cancelled_downloads_do_not_assign_models() {
    let cancelled = download_feedback(Ok(None), |_| panic!("unexpected assignment"));
    assert!(cancelled.is_ok());
    let failed = download_feedback(Err("test-failure".into()), |_| {
        panic!("unexpected assignment")
    });
    assert_eq!(failed.unwrap_err(), "test-failure");
}

#[test]
fn quantization_viewport_fits_short_lists_and_overflows_at_four_cards() {
    assert_eq!(variant_viewport_height(2), 128.);
    assert_eq!(variant_viewport_height(3), 195.);
    for count in [4, 24] {
        let height = variant_viewport_height(count);
        let content = count as f32 * VARIANT_MIN_HEIGHT + (count - 1) as f32 * VARIANT_GAP;
        assert_eq!(height, 195.);
        assert!(content - height >= VARIANT_MIN_HEIGHT + VARIANT_GAP);
    }
}

fn variant(file: &str, size: u64) -> Variant {
    Variant {
        file: file.to_owned(),
        size,
        sha256: "a".repeat(64),
    }
}

#[test]
fn recommendations_disable_installed_repositories_regardless_of_case_or_variant() {
    let installed = [InstalledModel {
        id: "test".to_owned(),
        repo: "qwen/QWEN3-4b-GGUF".to_owned(),
        file: "Qwen3-4B-Q8_0.gguf".to_owned(),
        size: 1,
        profile: managed_local::Profile::Chat,
    }];
    assert!(installed_repo(&installed, "Qwen/Qwen3-4B-GGUF"));
    assert!(!installed_repo(&installed, PRIMARY_LOCAL_MODEL_REPO));
    assert!(!installed_repo(&[], "Qwen/Qwen3-4B-GGUF"));
}

#[test]
fn search_rejects_installed_repository_ids_and_hub_urls() {
    let installed = [InstalledModel {
        id: "test".into(),
        repo: PRIMARY_LOCAL_MODEL_REPO.into(),
        file: "plamo-3-translate-0.8b-Q4_K_M.gguf".into(),
        size: 1,
        profile: managed_local::Profile::Plamo,
    }];
    for source in [
        "  pfnet/plamo-3-translate-0.8b-gguf  ",
        "https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF/tree/main",
        "https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF/resolve/main/model.gguf",
    ] {
        assert_eq!(
            validate_search(&installed, source).unwrap_err(),
            ui_text!("settings.providers.local_models.already_installed")
        );
    }
    assert!(validate_search(&installed, "pfnet/plamo-3-translate-2b-GGUF").is_ok());
    assert!(validate_search(&[], PRIMARY_LOCAL_MODEL_REPO).is_ok());
    assert!(validate_search(&installed, " ").is_err());
}

#[test]
fn preferred_variant_selects_q4_k_m_over_smaller_variants() {
    let variants = vec![
        variant("plamo-3-translate-0.8b-Q2_K.gguf", 350 * 1024 * 1024),
        variant("plamo-3-translate-0.8b-Q4_K_M.gguf", 573 * 1024 * 1024),
        variant("plamo-3-translate-0.8b-Q8_0.gguf", 850 * 1024 * 1024),
    ];
    assert_eq!(
        preferred_variant_file(&variants).as_deref(),
        Some("plamo-3-translate-0.8b-Q4_K_M.gguf")
    );
    assert!(should_show_quantization_picker(&variants));
}

#[test]
fn reopening_scrolls_to_current_variant_or_the_default() {
    let variants = [
        variant("model-Q2_K.gguf", 200),
        variant("model-Q4_K_M.gguf", 400),
        variant("model-Q8_0.gguf", 800),
    ];
    assert_eq!(selected_index(&variants, Some("model-Q8_0.gguf")), Some(2));
    assert_eq!(selected_index(&variants, None), Some(1));
    assert_eq!(selected_index(&variants, Some("removed.gguf")), Some(1));
    assert_eq!(selected_index(&[], None), None);
}

#[test]
fn single_candidate_hides_quantization_picker() {
    let single = vec![variant("model-Q4_K_M.gguf", 573 * 1024 * 1024)];
    assert!(!should_show_quantization_picker(&single));
    assert_eq!(
        preferred_variant_file(&single).as_deref(),
        Some("model-Q4_K_M.gguf")
    );

    let empty: Vec<Variant> = Vec::new();
    assert!(!should_show_quantization_picker(&empty));
    assert_eq!(preferred_variant_file(&empty), None);
}

#[test]
fn primary_recommended_model_is_plamo_0_8b_with_readme_ja() {
    let primary = &RECOMMENDED_LOCAL_MODELS[0];
    assert_eq!(primary.repo, PRIMARY_LOCAL_MODEL_REPO);
    assert_eq!(primary.title, "PLaMo 3 Translate 0.8B");
    assert!(primary.translation_only);
    assert_eq!(primary.terms_url, PLAMO_0_8B_TERMS_URL);
}

#[test]
fn download_total_summary_does_not_claim_runtime_installed_when_unavailable() {
    let unsupported = managed_local::DownloadSizeEstimate {
        model_bytes: 573_000_000,
        runtime_bytes: 0,
        total_bytes: 573_000_000,
        runtime_installed: false,
    };
    let summary = download_total_summary_for_estimate(unsupported);
    assert_eq!(summary, "573 MB");
    assert!(!summary.contains("インストール済み"));
    assert!(!summary.contains("already installed"));

    let installed = managed_local::DownloadSizeEstimate {
        model_bytes: 573_000_000,
        runtime_bytes: 0,
        total_bytes: 573_000_000,
        runtime_installed: true,
    };
    let installed_summary = download_total_summary_for_estimate(installed);
    assert!(installed_summary.contains("573 MB"));
}
