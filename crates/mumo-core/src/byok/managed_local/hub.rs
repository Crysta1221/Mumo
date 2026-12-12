use std::sync::LazyLock;

use percent_encoding::percent_decode_str;
use regex::Regex;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};

const HUB: &str = "https://huggingface.co";
pub const PRIMARY_LOCAL_MODEL_REPO: &str = "pfnet/plamo-3-translate-0.8b-GGUF";
pub const PLAMO_0_8B_TERMS_URL: &str =
    "https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF/blob/main/README_ja.md";
const PLAMO_2B_TERMS_URL: &str =
    "https://huggingface.co/pfnet/plamo-3-translate-2b-GGUF/blob/main/README_ja.md";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Serialize)]
pub struct Repository {
    pub repo: String,
    pub revision: String,
    pub variants: Vec<Variant>,
    #[serde(skip_serializing)]
    pub(super) quantized_base: Option<String>,
}

#[derive(Deserialize)]
struct ModelInfo {
    sha: String,
    siblings: Vec<Sibling>,
    #[serde(default)]
    tags: Vec<String>,
}

fn quantized_base(tags: &[String]) -> Option<&str> {
    let mut bases = tags
        .iter()
        .filter_map(|tag| tag.strip_prefix("base_model:quantized:"));
    let base = bases.next()?;
    bases.next().is_none().then_some(base)
}

#[derive(Deserialize)]
struct Sibling {
    rfilename: String,
    lfs: Option<Lfs>,
}

#[derive(Deserialize)]
struct Lfs {
    sha256: String,
    size: u64,
}

fn safe_id(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

pub(super) fn valid_hash(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn parse_source(raw: &str) -> Result<(String, &str, Option<String>), String> {
    // URLs and repository IDs identify a public Hub repository only. Network requests always start on the Hub.
    let invalid = || {
        "Hugging Faceのモデルリポジトリ（例: pfnet/plamo-3-translate-0.8b-GGUF）、またはGGUFファイルのURLを入力してください。".to_string()
    };
    let raw = raw.trim();
    if let Some(path) = raw.strip_prefix("https://huggingface.co/") {
        let path = path
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .trim_end_matches('/');
        let parts = path.split('/').collect::<Vec<_>>();
        let [owner, name, tail @ ..] = parts.as_slice() else {
            return Err(invalid());
        };
        if !safe_id(owner) || !safe_id(name) {
            return Err(invalid());
        }
        let (revision, file) = match tail {
            [] => ("main", None),
            ["tree", revision] if safe_id(revision) => (*revision, None),
            ["blob" | "resolve", revision, file @ ..] if safe_id(revision) && !file.is_empty() => {
                let file = file.join("/");
                let file = percent_decode_str(&file)
                    .decode_utf8()
                    .map_err(|_| invalid())?;
                (*revision, Some(file.into_owned()))
            }
            _ => return Err(invalid()),
        };
        return Ok((format!("{owner}/{name}"), revision, file));
    }
    if raw.contains("://") {
        return Err(invalid());
    }
    let path = raw.trim_matches('/');
    let parts = path.split('/').collect::<Vec<_>>();
    let [owner, name] = parts.as_slice() else {
        return Err(invalid());
    };
    if !safe_id(owner) || !safe_id(name) {
        return Err(invalid());
    }
    Ok((format!("{owner}/{name}"), "main", None))
}

/// Returns the model card / terms URL for a Hugging Face repository.
pub fn repository_terms_url(repo: &str) -> String {
    let trimmed = repo.trim().trim_matches('/');
    if trimmed.eq_ignore_ascii_case(PRIMARY_LOCAL_MODEL_REPO) {
        return PLAMO_0_8B_TERMS_URL.to_owned();
    }
    if trimmed.eq_ignore_ascii_case("pfnet/plamo-3-translate-2b-GGUF") {
        return PLAMO_2B_TERMS_URL.to_owned();
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if let [owner, name] = parts.as_slice()
        && safe_id(owner)
        && safe_id(name)
    {
        return hub_url(&[owner, name]).to_string();
    }
    HUB.to_owned()
}

/// Extracts a normalized GGUF quantization label (e.g., `Q4_K_M`, `Q8_0`, `BF16`) from a filename.
pub fn extract_quantization(file: &str) -> Option<String> {
    static QUANT_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:^|[-_.])((?:UD[-_])?(?:IQ[1-4]_(?:XXS|XS|S|M|NL)|TQ[12]_0|Q[2-8]_(?:K_(?:XXS|XS|S|M|L|XL)|K|0|1)|BF16|F16|FP16|F32|FP32|MXFP4(?:_MOE)?))(?:$|[-_.])",
        )
        .expect("valid GGUF quantization regex")
    });
    let base = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let stem = if base.len() >= 5 && base[base.len() - 5..].eq_ignore_ascii_case(".gguf") {
        &base[..base.len() - 5]
    } else {
        base
    };
    let matched = QUANT_RE
        .captures_iter(stem)
        .filter_map(|caps| caps.get(1))
        .last()?;
    let mut normalized = matched.as_str().to_ascii_uppercase();
    if normalized.starts_with("UD_") {
        normalized.replace_range(..3, "UD-");
    }
    Some(normalized)
}

/// Display label for a GGUF variant's quantization (falls back to filename stem if unrecognized).
pub fn variant_quantization_label(variant: &Variant) -> String {
    if let Some(quant) = extract_quantization(&variant.file) {
        return quant;
    }
    let base = variant
        .file
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&variant.file);
    if base.len() >= 5 && base[base.len() - 5..].eq_ignore_ascii_case(".gguf") {
        base[..base.len() - 5].to_owned()
    } else {
        base.to_owned()
    }
}

/// Returns the known recommended variant (`Q4_K_M`) if present.
/// Returns `None` when no known recommended quantization exists, avoiding false "recommended" labels.
pub fn recommended_variant(variants: &[Variant]) -> Option<&Variant> {
    variants
        .iter()
        .find(|v| extract_quantization(&v.file).as_deref() == Some("Q4_K_M"))
}

/// Returns the variant to preselect: the recommended variant if available, otherwise the first candidate.
pub fn default_selected_variant(variants: &[Variant]) -> Option<&Variant> {
    recommended_variant(variants).or_else(|| variants.first())
}

/// Returns `true` only when `file` matches the repository's known recommended variant.
pub fn is_recommended_variant(variants: &[Variant], file: &str) -> bool {
    recommended_variant(variants).is_some_and(|v| v.file == file)
}

fn hub_url(path: &[&str]) -> Url {
    let mut url = Url::parse(HUB).expect("valid Hugging Face origin");
    url.path_segments_mut()
        .expect("hierarchical origin")
        .extend(path);
    url
}

pub(super) fn download_url(repo: &str, revision: &str, file: &str) -> Url {
    let parts = repo
        .split('/')
        .chain(["resolve", revision])
        .chain(file.split('/'))
        .collect::<Vec<_>>();
    hub_url(&parts)
}

pub(super) async fn inspect(client: &Client, source: &str) -> Result<Repository, String> {
    let (repo, revision, file) = parse_source(source)?;
    let (owner, name) = repo.split_once('/').expect("parsed repository");
    let mut url = hub_url(&["api", "models", owner, name, "revision", revision]);
    url.query_pairs_mut().append_pair("blobs", "true");
    let info: ModelInfo = client
        .get(url)
        .send()
        .await
        .map_err(|_| "Hugging Faceに接続できませんでした。")?
        .error_for_status()
        .map_err(|_| "公開されているHugging Faceモデルを確認できませんでした。")?
        .json()
        .await
        .map_err(|_| "Hugging Faceのファイル情報を読み取れませんでした。")?;
    if !valid_hash(&info.sha, 40) {
        return Err("モデルのリビジョンを確認できませんでした。".into());
    }
    let mut variants = Vec::new();
    for entry in info.siblings {
        let Some(lfs) = entry.lfs else {
            continue;
        };
        let lower = entry.rfilename.to_ascii_lowercase();
        if !lower.ends_with(".gguf")
            || lower
                .rsplit('/')
                .next()
                .is_some_and(|name| name.split(['.', '-', '_']).any(|part| part == "mmproj"))
            || lower.rsplit_once("-of-").is_some_and(|(_, end)| {
                end.strip_suffix(".gguf").is_some_and(|count| {
                    count.len() == 5 && count.bytes().all(|b| b.is_ascii_digit())
                })
            })
            || entry
                .rfilename
                .split('/')
                .any(|part| part.is_empty() || matches!(part, "." | ".."))
            || !valid_hash(&lfs.sha256, 64)
            || lfs.size == 0
        {
            continue;
        }
        if file
            .as_ref()
            .is_some_and(|wanted| wanted != &entry.rfilename)
        {
            continue;
        }
        variants.push(Variant {
            file: entry.rfilename,
            size: lfs.size,
            sha256: lfs.sha256.to_ascii_lowercase(),
        });
    }
    if variants.is_empty() {
        return Err("ダウンロードできる単一ファイルのGGUFが見つかりませんでした。".into());
    }
    variants.sort_by(|a, b| a.size.cmp(&b.size).then(a.file.cmp(&b.file)));
    Ok(Repository {
        repo,
        quantized_base: quantized_base(&info.tags).map(str::to_owned),
        revision: info.sha,
        variants,
    })
}

#[cfg(test)]
mod tests {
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
            parse_source(
                "https://huggingface.co/pfnet/model/resolve/main/quant/Q4.gguf?download=true"
            )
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
}
