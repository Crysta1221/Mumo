use percent_encoding::percent_decode_str;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};

const HUB: &str = "https://huggingface.co";

#[derive(Debug, Serialize)]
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
    // URLs are used only to identify a public Hub repository. Network requests always start on the Hub.
    let invalid = || {
        "Hugging Faceのモデルリポジトリ、またはGGUFファイルのURLを入力してください。".to_string()
    };
    let raw = raw.trim();
    let path = raw
        .strip_prefix("https://huggingface.co/")
        .ok_or_else(invalid)?;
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
    Ok((format!("{owner}/{name}"), revision, file))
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
        assert!(parse_source("https://huggingface.co/pfnet/../resolve/main/q4.gguf").is_err());
    }
}
