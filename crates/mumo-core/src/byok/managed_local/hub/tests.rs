use super::*;

#[test]
fn uses_only_an_unambiguous_quantized_base() {
    let base = "tencent/Hy-MT2-1.8B";
    let quantized = format!("base_model:quantized:{base}");
    assert_eq!(
        quantized_base(&[format!("base_model:{base}"), quantized.clone()]),
        Some(base)
    );
    assert_eq!(
        quantized_base(&[format!("base_model:finetune:{base}")]),
        None
    );
    assert_eq!(
        quantized_base(&[quantized, "base_model:quantized:other/model".into()]),
        None
    );
}

#[test]
fn accepts_repo_file_and_revision_urls_on_hugging_face_only() {
    assert_eq!(
        parse_source("pfnet/plamo-3-translate-0.8b-GGUF").unwrap(),
        ("pfnet/plamo-3-translate-0.8b-GGUF".into(), "main", None)
    );
    assert_eq!(
        parse_source("https://huggingface.co/pfnet/model/tree/v2/").unwrap(),
        ("pfnet/model".into(), "v2", None)
    );
    assert_eq!(
        parse_source("https://huggingface.co/pfnet/model/resolve/main/quant/Q4.gguf?download=true")
            .unwrap()
            .2
            .as_deref(),
        Some("quant/Q4.gguf")
    );
    assert!(parse_source("https://huggingface.co.example.test/pfnet/model").is_err());
    assert!(parse_source("http://huggingface.co/pfnet/model").is_err());
    assert!(parse_source("https://huggingface.co/pfnet/../resolve/main/q4.gguf").is_err());
    assert!(parse_source("pfnet/../model").is_err());
    assert!(parse_source("only-one-segment").is_err());
}

#[test]
fn extracts_quantization_and_selects_q4_k_m_as_recommended() {
    assert_eq!(
        extract_quantization("plamo-3-translate-0.8b-Q4_K_M.gguf").as_deref(),
        Some("Q4_K_M")
    );
    assert_eq!(
        extract_quantization("gguf/model_q8_0.GGUF").as_deref(),
        Some("Q8_0")
    );
    assert_eq!(
        extract_quantization("model-bf16.gguf").as_deref(),
        Some("BF16")
    );
    assert_eq!(
        extract_quantization("model-IQ4_XS.gguf").as_deref(),
        Some("IQ4_XS")
    );
    assert_eq!(extract_quantization("custom-weights.gguf"), None);

    let variants = vec![
        Variant {
            file: "plamo-3-translate-0.8b-Q2_K.gguf".into(),
            size: 350_000_000,
            sha256: "a".repeat(64),
        },
        Variant {
            file: "plamo-3-translate-0.8b-Q4_K_M.gguf".into(),
            size: 600_000_000,
            sha256: "b".repeat(64),
        },
        Variant {
            file: "plamo-3-translate-0.8b-Q8_0.gguf".into(),
            size: 900_000_000,
            sha256: "c".repeat(64),
        },
    ];
    assert_eq!(
        recommended_variant(&variants).map(|v| v.file.as_str()),
        Some("plamo-3-translate-0.8b-Q4_K_M.gguf")
    );
    assert_eq!(
        default_selected_variant(&variants).map(|v| v.file.as_str()),
        Some("plamo-3-translate-0.8b-Q4_K_M.gguf")
    );
    assert!(is_recommended_variant(
        &variants,
        "plamo-3-translate-0.8b-Q4_K_M.gguf"
    ));
    assert!(!is_recommended_variant(
        &variants,
        "plamo-3-translate-0.8b-Q2_K.gguf"
    ));
}

#[test]
fn does_not_falsely_mark_recommended_when_q4_k_m_is_absent() {
    let variants = vec![
        Variant {
            file: "model-Q4_K_S.gguf".into(),
            size: 400_000_000,
            sha256: "a".repeat(64),
        },
        Variant {
            file: "model-Q8_0.gguf".into(),
            size: 800_000_000,
            sha256: "b".repeat(64),
        },
    ];
    assert_eq!(recommended_variant(&variants), None);
    assert!(!is_recommended_variant(&variants, "model-Q4_K_S.gguf"));
    assert!(!is_recommended_variant(&variants, "model-Q8_0.gguf"));
    // Default selection still picks the first candidate so the user can download without false recommendation.
    assert_eq!(
        default_selected_variant(&variants).map(|v| v.file.as_str()),
        Some("model-Q4_K_S.gguf")
    );
}

#[test]
fn single_candidate_without_q4_k_m_is_selected_but_not_recommended() {
    let variants = vec![Variant {
        file: "model-F16.gguf".into(),
        size: 1_500_000_000,
        sha256: "a".repeat(64),
    }];
    assert_eq!(recommended_variant(&variants), None);
    assert_eq!(
        default_selected_variant(&variants).map(|v| v.file.as_str()),
        Some("model-F16.gguf")
    );
    assert!(!is_recommended_variant(&variants, "model-F16.gguf"));
}

#[test]
fn exposes_plamo_readme_ja_terms_url() {
    assert_eq!(
        repository_terms_url(PRIMARY_LOCAL_MODEL_REPO),
        PLAMO_0_8B_TERMS_URL
    );
    assert_eq!(
        repository_terms_url("PFNET/plamo-3-translate-0.8b-gguf"),
        PLAMO_0_8B_TERMS_URL
    );
    assert_eq!(
        repository_terms_url("Qwen/Qwen3-4B-GGUF"),
        "https://huggingface.co/Qwen/Qwen3-4B-GGUF"
    );
}
