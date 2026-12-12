//! Catalog, download, verification, and local storage for PP-OCR models.
//!
//! All model files live under `%APPDATA%\Mumo\ocr\` (`app.path().config_dir()/Mumo/ocr`).
//! Nothing is embedded in the binary; models are fetched on demand with SHA-256
//! verification (when pinned), 125 ms throttled progress reporting, and watch-based
//! cancellation.

use std::{
    future::Future,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex as SyncMutex,
    time::{Duration, Instant},
};

use super::Snapshot;
use reqwest::{Client, Url};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempPath};
use tokio::sync::mpsc::UnboundedSender;
use tokio::{
    io::AsyncWriteExt,
    sync::{Mutex, watch},
};

pub(crate) const BASE_PACK_ID: &str = "base";
pub const INPAINT_PACK_ID: &str = "inpaint";
const CANCELLED: &str = "ダウンロードをキャンセルしました。";
const PROGRESS_INTERVAL: Duration = Duration::from_millis(125);

static CHANGES: Mutex<()> = Mutex::const_new(());
static OCR_FS_LOCK: SyncMutex<()> = SyncMutex::new(());
static INSTALLING: SyncMutex<Option<ActiveInstall>> = SyncMutex::new(None);

/// Serializes OCR model loading in `ocr.rs` against file installs and removals in `models.rs`.
pub(crate) fn with_ocr_fs_lock<T>(f: impl FnOnce() -> T) -> T {
    let _guard = OCR_FS_LOCK.lock().expect("ocr fs lock");
    f()
}

struct ActiveInstall {
    id: uuid::Uuid,
    cancel: Option<watch::Sender<bool>>,
}

pub(crate) struct Cancellation(watch::Receiver<bool>);

impl Cancellation {
    fn check(&self) -> Result<(), String> {
        if *self.0.borrow() {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }

    async fn during<T>(&mut self, operation: impl Future<Output = T>) -> Result<T, String> {
        self.check()?;
        tokio::select! {
            biased;
            _ = self.0.wait_for(|cancelled| *cancelled) => Err(CANCELLED.into()),
            result = operation => Ok(result),
        }
    }
}

struct InstallGuard;

impl InstallGuard {
    fn begin(id: uuid::Uuid) -> Result<(Self, Cancellation), String> {
        let mut active = INSTALLING.lock().expect("ocr install lock");
        if active.is_some() {
            return Err("別のOCRモデルをダウンロード中です。".into());
        }
        let (sender, receiver) = watch::channel(false);
        *active = Some(ActiveInstall {
            id,
            cancel: Some(sender),
        });
        Ok((Self, Cancellation(receiver)))
    }

    fn commit(&self, cancellation: &Cancellation) -> Result<(), String> {
        let mut active = INSTALLING.lock().expect("ocr install lock");
        cancellation.check()?;
        // Cancellation and publication share this lock so only one can win.
        active.as_mut().expect("active ocr install").cancel = None;
        Ok(())
    }
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        *INSTALLING.lock().expect("ocr install lock") = None;
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct BaseFileSpec {
    pub(crate) file: &'static str,
    pub(crate) url: &'static str,
    pub(crate) sha256: Option<&'static str>,
    pub(crate) approx_bytes: u64,
}

pub(crate) const BASE_DET_FILE: &str = "PP-OCRv6_det_small.onnx";
pub(crate) const BASE_REC_FILE: &str = "PP-OCRv6_rec_small.onnx";
pub(crate) const BASE_DICT_FILE: &str = "ppocrv6_dict.txt";

pub(crate) const BASE_FILES: [BaseFileSpec; 3] = [
    BaseFileSpec {
        file: BASE_DET_FILE,
        url: "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv6/det/PP-OCRv6_det_small.onnx",
        sha256: Some("090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f"),
        approx_bytes: 9_929_594,
    },
    BaseFileSpec {
        file: BASE_REC_FILE,
        url: "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv6/rec/PP-OCRv6_rec_small.onnx",
        sha256: Some("6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884"),
        approx_bytes: 21_234_383,
    },
    BaseFileSpec {
        file: BASE_DICT_FILE,
        url: "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/paddle/PP-OCRv6/rec/PP-OCRv6_rec_small/ppocrv6_dict.txt",
        sha256: None,
        approx_bytes: 74_946,
    },
];

pub(crate) const INPAINT_FILE: BaseFileSpec = BaseFileSpec {
    file: super::inpaint::INPAINT_MODEL_FILE,
    url: "https://huggingface.co/Carve/LaMa-ONNX/resolve/main/lama_fp32.onnx",
    sha256: Some("1faef5301d78db7dda502fe59966957ec4b79dd64e16f03ed96913c7a4eb68d6"),
    approx_bytes: 208_000_000,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct OptionalPackSpec {
    pub(crate) id: &'static str,
    pub(crate) approx_onnx_bytes: u64,
}

const DICT_APPROX_BYTES: u64 = 50_000;

pub(crate) const OPTIONAL_PACKS: [OptionalPackSpec; 7] = [
    OptionalPackSpec {
        id: "korean",
        approx_onnx_bytes: 13_400_000,
    },
    OptionalPackSpec {
        id: "cyrillic",
        approx_onnx_bytes: 8_400_000,
    },
    OptionalPackSpec {
        id: "arabic",
        approx_onnx_bytes: 8_400_000,
    },
    OptionalPackSpec {
        id: "th",
        approx_onnx_bytes: 8_400_000,
    },
    OptionalPackSpec {
        id: "devanagari",
        approx_onnx_bytes: 8_400_000,
    },
    OptionalPackSpec {
        id: "ta",
        approx_onnx_bytes: 8_400_000,
    },
    OptionalPackSpec {
        id: "te",
        approx_onnx_bytes: 8_400_000,
    },
];

impl OptionalPackSpec {
    pub(crate) fn onnx_file(&self) -> String {
        format!("{}_PP-OCRv5_mobile_rec.onnx", self.id)
    }

    pub(crate) fn dict_file(&self) -> String {
        format!("dict_{}.txt", self.id)
    }

    pub(crate) fn onnx_url(&self) -> String {
        format!(
            "https://huggingface.co/PaddlePaddle/{}_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.onnx",
            self.id
        )
    }

    pub(crate) fn yml_url(&self) -> String {
        format!(
            "https://huggingface.co/PaddlePaddle/{}_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.yml",
            self.id
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BaseOcrPaths {
    pub(crate) det: PathBuf,
    pub(crate) rec: PathBuf,
    pub(crate) dict: PathBuf,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OcrPackStatus {
    pub id: &'static str,
    pub installed: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OcrStatus {
    pub base_installed: bool,
    pub base_size_bytes: u64,
    pub inpaint_installed: bool,
    pub inpaint_size_bytes: u64,
    pub packs: Vec<OcrPackStatus>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrDownloadProgress {
    pub phase: &'static str,
    pub file: String,
    pub received: u64,
    pub total: u64,
    pub file_index: usize,
    pub file_count: usize,
}

pub(crate) fn is_base_installed_in(root: &Path) -> bool {
    base_paths_in(root).is_some()
}

pub(crate) fn base_paths_in(root: &Path) -> Option<BaseOcrPaths> {
    let det = root.join(BASE_DET_FILE);
    let rec = root.join(BASE_REC_FILE);
    let dict = root.join(BASE_DICT_FILE);
    if non_empty_file(&det) && non_empty_file(&rec) && non_empty_file(&dict) {
        Some(BaseOcrPaths { det, rec, dict })
    } else {
        None
    }
}

pub(crate) fn installed_pack_paths_in(root: &Path) -> Vec<(&'static str, PathBuf, PathBuf)> {
    OPTIONAL_PACKS
        .iter()
        .filter_map(|pack| {
            let onnx = root.join(pack.onnx_file());
            let dict = root.join(pack.dict_file());
            (non_empty_file(&onnx) && non_empty_file(&dict)).then_some((pack.id, onnx, dict))
        })
        .collect()
}

pub(crate) fn status_in(root: &Path) -> OcrStatus {
    let base_size_bytes = match base_paths_in(root) {
        Some(paths) => file_len(&paths.det) + file_len(&paths.rec) + file_len(&paths.dict),
        None => 0,
    };
    let inpaint_path = root.join(INPAINT_FILE.file);
    let inpaint_installed = non_empty_file(&inpaint_path);
    let inpaint_size_bytes = if inpaint_installed {
        file_len(&inpaint_path)
    } else {
        0
    };
    let packs = OPTIONAL_PACKS
        .iter()
        .map(|pack| {
            let onnx = root.join(pack.onnx_file());
            let dict = root.join(pack.dict_file());
            let installed = non_empty_file(&onnx) && non_empty_file(&dict);
            let size_bytes = if installed {
                file_len(&onnx) + file_len(&dict)
            } else {
                0
            };
            OcrPackStatus {
                id: pack.id,
                installed,
                size_bytes,
            }
        })
        .collect();
    OcrStatus {
        base_installed: base_size_bytes > 0,
        base_size_bytes,
        inpaint_installed,
        inpaint_size_bytes,
        packs,
    }
}

fn non_empty_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |meta| meta.len())
}

fn file_error(error: impl std::fmt::Display) -> String {
    format!("OCRモデルを保存できませんでした: {error}")
}

fn client() -> Result<Client, String> {
    Client::builder()
        .https_only(true)
        // ModelScope's LFS CDN rejects requests without a User-Agent (HTTP 403).
        .user_agent(concat!("Mumo/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30 * 60))
        .build()
        .map_err(|e| e.to_string())
}

struct PlannedDownload {
    url: Url,
    target_name: String,
    sha256: Option<&'static str>,
    approx_bytes: u64,
    extract_dict_from_yml: bool,
}

fn plan_pack(pack_id: &str) -> Result<Vec<PlannedDownload>, String> {
    if pack_id == BASE_PACK_ID {
        return BASE_FILES
            .iter()
            .map(|spec| {
                let url = Url::parse(spec.url).map_err(|e| e.to_string())?;
                Ok(PlannedDownload {
                    url,
                    target_name: spec.file.to_string(),
                    sha256: spec.sha256,
                    approx_bytes: spec.approx_bytes,
                    extract_dict_from_yml: false,
                })
            })
            .collect();
    }
    if pack_id == INPAINT_PACK_ID {
        let url = Url::parse(INPAINT_FILE.url).map_err(|e| e.to_string())?;
        return Ok(vec![PlannedDownload {
            url,
            target_name: INPAINT_FILE.file.to_string(),
            sha256: INPAINT_FILE.sha256,
            approx_bytes: INPAINT_FILE.approx_bytes,
            extract_dict_from_yml: false,
        }]);
    }
    let spec = OPTIONAL_PACKS
        .iter()
        .find(|p| p.id == pack_id)
        .ok_or_else(|| format!("不明なOCR言語パックです: {pack_id}"))?;
    Ok(vec![
        PlannedDownload {
            url: Url::parse(&spec.onnx_url()).map_err(|e| e.to_string())?,
            target_name: spec.onnx_file(),
            sha256: None,
            approx_bytes: spec.approx_onnx_bytes,
            extract_dict_from_yml: false,
        },
        PlannedDownload {
            url: Url::parse(&spec.yml_url()).map_err(|e| e.to_string())?,
            target_name: spec.dict_file(),
            sha256: None,
            approx_bytes: DICT_APPROX_BYTES,
            extract_dict_from_yml: true,
        },
    ])
}

/// Approximate download size in bytes for an OCR pack ("base", "inpaint", or an optional pack id).
/// Used by the settings UI to show "about this size" before a pack is installed.
pub fn approx_ocr_bytes(pack_id: &str) -> u64 {
    if pack_id == BASE_PACK_ID {
        BASE_FILES.iter().map(|file| file.approx_bytes).sum()
    } else if pack_id == INPAINT_PACK_ID {
        INPAINT_FILE.approx_bytes
    } else {
        OPTIONAL_PACKS
            .iter()
            .find(|pack| pack.id == pack_id)
            .map_or(0, |pack| pack.approx_onnx_bytes + DICT_APPROX_BYTES)
    }
}

struct PackProgress<'a> {
    file_index: usize,
    file_count: usize,
    received_before: u64,
    total_estimate: &'a mut u64,
    sender: &'a UnboundedSender<OcrDownloadProgress>,
}

async fn download_one(
    client: &Client,
    plan: &PlannedDownload,
    dest: &Path,
    pack_progress: PackProgress<'_>,
    cancellation: &mut Cancellation,
) -> Result<u64, String> {
    let PackProgress {
        file_index,
        file_count,
        received_before,
        total_estimate,
        sender: progress,
    } = pack_progress;
    let response = cancellation
        .during(client.get(plan.url.clone()).send())
        .await?
        .map_err(|_| {
            "OCRモデルのダウンロードに失敗しました。ネットワーク接続を確認してください。"
                .to_string()
        })?;
    let mut response = response.error_for_status().map_err(|err| {
        if let Some(status) = err.status() {
            format!(
                "OCRモデルのダウンロードに失敗しました（HTTP {}）。",
                status.as_u16()
            )
        } else {
            "OCRモデルのダウンロードに失敗しました。ネットワーク接続を確認してください。"
                .to_string()
        }
    })?;
    let expected_len = response.content_length();
    if let Some(exact) = expected_len {
        *total_estimate = total_estimate
            .saturating_sub(plan.approx_bytes)
            .saturating_add(exact);
    }
    let mut file = tokio::fs::File::create(dest).await.map_err(file_error)?;
    let mut hash = Sha256::new();
    let mut received_here = 0_u64;
    let mut last_report = Instant::now();
    let _ = progress.send(OcrDownloadProgress {
        phase: "download",
        file: plan.target_name.clone(),
        received: received_before,
        total: *total_estimate,
        file_index,
        file_count,
    });
    let result: Result<(), String> = async {
        while let Some(chunk) = cancellation
            .during(response.chunk())
            .await?
            .map_err(|_| "OCRモデルのダウンロードが中断されました。")?
        {
            received_here += chunk.len() as u64;
            file.write_all(&chunk).await.map_err(file_error)?;
            hash.update(&chunk);
            let total_received = received_before + received_here;
            if last_report.elapsed() >= PROGRESS_INTERVAL {
                let _ = progress.send(OcrDownloadProgress {
                    phase: "download",
                    file: plan.target_name.clone(),
                    received: total_received,
                    total: (*total_estimate).max(total_received),
                    file_index,
                    file_count,
                });
                last_report = Instant::now();
            }
        }
        Ok(())
    }
    .await;
    // Close the Win32 file handle synchronously before returning so `TempPath::drop` can
    // delete the partial `.tmp*` file immediately on cancel or error without sharing violations.
    if let Err(err) = result {
        drop(file.into_std().await);
        return Err(err);
    }
    if let Err(err) = file.flush().await.map_err(file_error) {
        drop(file.into_std().await);
        return Err(err);
    }
    if received_here == 0 {
        drop(file.into_std().await);
        return Err("ダウンロードされたファイルが空でした。".into());
    }
    if let Some(expected_len) = expected_len
        && received_here != expected_len
    {
        drop(file.into_std().await);
        return Err("ダウンロードが途中で終了しました。".into());
    }
    if let Some(expected) = plan.sha256 {
        let _ = progress.send(OcrDownloadProgress {
            phase: "verify",
            file: plan.target_name.clone(),
            received: received_before + received_here,
            total: (*total_estimate).max(received_before + received_here),
            file_index,
            file_count,
        });
        let actual = crate::hex_lower(&hash.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            drop(file.into_std().await);
            return Err("ダウンロードしたファイルのSHA-256チェックサムが一致しません。".into());
        }
    }
    let synced = file.sync_all().await.map_err(file_error);
    drop(file.into_std().await);
    synced?;
    Ok(received_here)
}

/// Extracts the `PostProcess.character_dict` YAML sequence from PaddleOCR's `inference.yml`
/// into a newline-delimited dictionary file.
pub(crate) fn extract_character_dict(yml: &str) -> Result<String, String> {
    let mut in_dict = false;
    let mut dict_indent = 0usize;
    let mut entries = Vec::new();

    for raw_line in yml.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if !in_dict {
            if trimmed == "character_dict:" {
                in_dict = true;
                dict_indent = indent;
            }
            continue;
        }
        if indent < dict_indent {
            break;
        }
        let Some(after_dash) = trimmed.strip_prefix('-') else {
            // Reached a sibling key at the same indentation.
            if indent <= dict_indent {
                break;
            }
            continue;
        };
        // A list item is `- <scalar>`.
        let raw_item = after_dash.strip_prefix(' ').unwrap_or(after_dash).trim();
        let decoded = decode_yaml_scalar(raw_item)?;
        if !decoded.is_empty() {
            // Keep one entry per line so raw `\r`/`\n` tokens never split dict lines and shift CTC indices.
            entries.push(decoded.replace(['\r', '\n'], " "));
        }
    }

    if entries.is_empty() {
        return Err("inference.yml に character_dict が見つかりませんでした。".into());
    }
    let mut out = entries.join("\n");
    out.push('\n');
    Ok(out)
}

fn decode_yaml_hex(
    chars: &mut std::str::Chars<'_>,
    digits: usize,
    prefix: char,
) -> Result<char, String> {
    let hex: String = chars.by_ref().take(digits).collect();
    if hex.len() != digits {
        return Err(format!("無効なYAMLエスケープです: \\{prefix}{hex}"));
    }
    let code = u32::from_str_radix(&hex, 16)
        .map_err(|_| format!("無効なYAMLエスケープです: \\{prefix}{hex}"))?;
    char::from_u32(code).ok_or_else(|| format!("無効なUnicodeコードポイントです: {code}"))
}

fn decode_yaml_scalar(raw: &str) -> Result<String, String> {
    if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        let inner = &raw[1..raw.len() - 1];
        return Ok(inner.replace("''", "'"));
    }
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('x') => out.push(decode_yaml_hex(&mut chars, 2, 'x')?),
                Some('u') => out.push(decode_yaml_hex(&mut chars, 4, 'u')?),
                Some('U') => out.push(decode_yaml_hex(&mut chars, 8, 'U')?),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        }
        return Ok(out);
    }
    Ok(raw.to_string())
}

fn cleanup_orphan_temp_files(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.starts_with(".tmp"))
            && entry.file_type().is_ok_and(|ft| ft.is_file())
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

async fn install_planned(
    client: &Client,
    root: &Path,
    plans: Vec<PlannedDownload>,
    progress: &UnboundedSender<OcrDownloadProgress>,
    installing: &InstallGuard,
    cancellation: &mut Cancellation,
    on_before_persist: impl FnOnce(),
) -> Result<OcrStatus, String> {
    std::fs::create_dir_all(root).map_err(file_error)?;
    cleanup_orphan_temp_files(root);

    let file_count = plans.len();
    let mut total_estimate: u64 = plans.iter().map(|p| p.approx_bytes).sum();
    let mut received_before = 0_u64;
    let mut staged: Vec<(TempPath, PathBuf)> = Vec::with_capacity(file_count);

    for (idx, plan) in plans.into_iter().enumerate() {
        let temp = NamedTempFile::new_in(root)
            .map_err(file_error)?
            .into_temp_path();
        let bytes_here = match download_one(
            client,
            &plan,
            &temp,
            PackProgress {
                file_index: idx + 1,
                file_count,
                received_before,
                total_estimate: &mut total_estimate,
                sender: progress,
            },
            cancellation,
        )
        .await
        {
            Ok(bytes) => bytes,
            Err(err) => {
                drop(temp);
                drop(staged);
                cleanup_orphan_temp_files(root);
                return Err(err);
            }
        };
        received_before += bytes_here;

        if plan.extract_dict_from_yml {
            let yml = tokio::fs::read_to_string(&temp).await.map_err(file_error)?;
            let dict = extract_character_dict(&yml)?;
            let mut dict_temp = NamedTempFile::new_in(root).map_err(file_error)?;
            dict_temp.write_all(dict.as_bytes()).map_err(file_error)?;
            dict_temp.as_file().sync_all().map_err(file_error)?;
            drop(temp);
            staged.push((dict_temp.into_temp_path(), root.join(&plan.target_name)));
        } else {
            staged.push((temp, root.join(&plan.target_name)));
        }
    }

    let _changes = CHANGES.lock().await;
    installing.commit(cancellation)?;

    with_ocr_fs_lock(|| {
        on_before_persist();
        let mut persisted: Vec<PathBuf> = Vec::with_capacity(staged.len());
        for (temp, target) in staged {
            if let Err(err) = temp.persist(&target) {
                for done in persisted {
                    let _ = std::fs::remove_file(done);
                }
                return Err(file_error(err));
            }
            persisted.push(target);
        }
        Ok(status_in(root))
    })
}

pub async fn snapshot_ocr_status(app: &Snapshot) -> Result<OcrStatus, String> {
    let root = app.inner.paths.ocr_dir();
    if CHANGES.try_lock().is_ok() && INSTALLING.lock().expect("ocr install lock").is_none() {
        cleanup_orphan_temp_files(&root);
    }
    Ok(status_in(&root))
}

pub fn snapshot_ocr_cancel(download_id: uuid::Uuid) -> bool {
    let active = INSTALLING.lock().expect("ocr install lock");
    active
        .as_ref()
        .filter(|install| install.id == download_id)
        .and_then(|install| install.cancel.as_ref())
        .is_some_and(|sender| sender.send(true).is_ok())
}

pub async fn snapshot_ocr_install(
    app: &Snapshot,
    pack_id: String,
    download_id: uuid::Uuid,
    progress: UnboundedSender<OcrDownloadProgress>,
) -> Result<Option<OcrStatus>, String> {
    let (installing, mut cancellation) = InstallGuard::begin(download_id)?;
    let _ = progress.send(OcrDownloadProgress {
        phase: "prepare",
        file: pack_id.clone(),
        received: 0,
        total: 0,
        file_index: 0,
        file_count: 0,
    });
    let plans = plan_pack(&pack_id)?;
    let root = app.inner.paths.ocr_dir();
    let client = client()?;
    match install_planned(
        &client,
        &root,
        plans,
        &progress,
        &installing,
        &mut cancellation,
        || {
            if pack_id == INPAINT_PACK_ID {
                app.inner.inpaint.unload();
            } else {
                app.inner.ocr.unload();
            }
        },
    )
    .await
    {
        Err(error) if error == CANCELLED => Ok(None),
        result => result.map(Some),
    }
}

pub(crate) async fn remove_pack_with_unload(
    app: &Snapshot,
    pack_id: &str,
    on_before_remove: impl FnOnce(),
) -> Result<OcrStatus, String> {
    let _changes = CHANGES
        .try_lock()
        .map_err(|_| "別のOCRモデルを処理中です。")?;
    let root = app.inner.paths.ocr_dir();
    with_ocr_fs_lock(|| {
        on_before_remove();
        remove_pack_in(&root, pack_id)
    })
}

pub(crate) fn remove_pack_in(root: &Path, pack_id: &str) -> Result<OcrStatus, String> {
    if pack_id == BASE_PACK_ID {
        for spec in BASE_FILES {
            remove_if_exists(&root.join(spec.file))?;
        }
        return Ok(status_in(root));
    }
    if pack_id == INPAINT_PACK_ID {
        remove_if_exists(&root.join(INPAINT_FILE.file))?;
        return Ok(status_in(root));
    }
    let spec = OPTIONAL_PACKS
        .iter()
        .find(|p| p.id == pack_id)
        .ok_or_else(|| format!("不明なOCR言語パックです: {pack_id}"))?;
    remove_if_exists(&root.join(spec.onnx_file()))?;
    remove_if_exists(&root.join(spec.dict_file()))?;
    Ok(status_in(root))
}

fn remove_if_exists(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(file_error(err)),
    }
}

pub async fn snapshot_ocr_remove(app: &Snapshot, pack_id: String) -> Result<OcrStatus, String> {
    let is_inpaint = pack_id == INPAINT_PACK_ID;
    remove_pack_with_unload(app, &pack_id, || {
        if is_inpaint {
            app.inner.inpaint.unload();
        } else {
            app.inner.ocr.unload();
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_http::{Response, serve};

    static TEST_INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[test]
    fn catalog_contains_base_and_seven_optional_packs() {
        assert_eq!(BASE_FILES.len(), 3);
        assert!(BASE_FILES[0].sha256.is_some());
        assert!(BASE_FILES[1].sha256.is_some());
        assert!(BASE_FILES[2].sha256.is_none());
        let ids: Vec<_> = OPTIONAL_PACKS.iter().map(|p| p.id).collect();
        assert_eq!(
            ids,
            [
                "korean",
                "cyrillic",
                "arabic",
                "th",
                "devanagari",
                "ta",
                "te"
            ]
        );
        assert!(INPAINT_FILE.sha256.is_some());
        assert_eq!(approx_ocr_bytes(INPAINT_PACK_ID), INPAINT_FILE.approx_bytes);
    }

    #[test]
    fn inpaint_status_and_removal_track_inpaint_onnx() {
        let root = tempfile::tempdir().unwrap();
        let initial = status_in(root.path());
        assert!(!initial.inpaint_installed);
        assert_eq!(initial.inpaint_size_bytes, 0);

        let path = root.path().join(INPAINT_FILE.file);
        std::fs::write(&path, b"fake-inpaint-model").unwrap();
        let installed = status_in(root.path());
        assert!(installed.inpaint_installed);
        assert_eq!(installed.inpaint_size_bytes, 18);

        let after_remove = remove_pack_in(root.path(), INPAINT_PACK_ID).unwrap();
        assert!(!after_remove.inpaint_installed);
        assert_eq!(after_remove.inpaint_size_bytes, 0);
        assert!(!path.exists());
    }

    #[test]
    fn extracts_character_dict_including_yaml_quotes_and_escapes() {
        let sample = "\
Global:
  model_name: cyrillic_PP-OCRv5_mobile_rec
PreProcess:
  transform_ops:
  - KeepKeys:
      keep_keys:
      - image
PostProcess:
  name: CTCLabelDecode
  character_dict:
  - '!'
  - '\"'
  - '#'
  - $
  - ''''
  - '-'
  - \\
  - ᄀ
  - Я
";
        let got = extract_character_dict(sample).unwrap();
        assert_eq!(got, "!\n\"\n#\n$\n'\n-\n\\\nᄀ\nЯ\n");
    }

    #[test]
    fn rejects_inference_yml_without_character_dict() {
        let missing = "Global:\n  model_name: foo\nPostProcess:\n  name: CTCLabelDecode\n";
        assert!(extract_character_dict(missing).is_err());
    }

    #[tokio::test]
    async fn installs_and_removes_base_and_optional_packs_and_detects_sha_mismatch() {
        let _install_guard = TEST_INSTALL_LOCK.lock().await;
        let root = tempfile::tempdir().unwrap();
        let det = b"det-bytes";
        let rec = b"rec-bytes";
        let dict = b"a\nb\n";
        let det_sha: &'static str =
            Box::leak(crate::hex_lower(&Sha256::digest(det)).into_boxed_str());
        let rec_sha: &'static str =
            Box::leak(crate::hex_lower(&Sha256::digest(rec)).into_boxed_str());

        let (base_url, server) = serve(vec![
            Response {
                status: "200 OK",
                content_type: "application/octet-stream",
                extra_headers: String::new(),
                body: det.to_vec(),
            },
            Response {
                status: "200 OK",
                content_type: "application/octet-stream",
                extra_headers: String::new(),
                body: rec.to_vec(),
            },
            Response {
                status: "200 OK",
                content_type: "text/plain",
                extra_headers: String::new(),
                body: dict.to_vec(),
            },
            // Second install attempt with wrong sha
            Response {
                status: "200 OK",
                content_type: "application/octet-stream",
                extra_headers: String::new(),
                body: b"corrupted".to_vec(),
            },
        ])
        .await;

        let plans = vec![
            PlannedDownload {
                url: Url::parse(&format!("{base_url}/det")).unwrap(),
                target_name: BASE_DET_FILE.into(),
                sha256: Some(det_sha),
                approx_bytes: det.len() as u64,
                extract_dict_from_yml: false,
            },
            PlannedDownload {
                url: Url::parse(&format!("{base_url}/rec")).unwrap(),
                target_name: BASE_REC_FILE.into(),
                sha256: Some(rec_sha),
                approx_bytes: rec.len() as u64,
                extract_dict_from_yml: false,
            },
            PlannedDownload {
                url: Url::parse(&format!("{base_url}/dict")).unwrap(),
                target_name: BASE_DICT_FILE.into(),
                sha256: None,
                approx_bytes: dict.len() as u64,
                extract_dict_from_yml: false,
            },
        ];

        let client = Client::new();
        let progress = tokio::sync::mpsc::unbounded_channel().0;
        let (guard, mut cancel) = InstallGuard::begin(uuid::Uuid::new_v4()).unwrap();
        let status = install_planned(
            &client,
            root.path(),
            plans,
            &progress,
            &guard,
            &mut cancel,
            || (),
        )
        .await
        .unwrap();
        drop(guard);

        assert!(status.base_installed);
        assert!(is_base_installed_in(root.path()));
        assert!(base_paths_in(root.path()).is_some());

        // Verify SHA-256 mismatch fails and leaves directory untouched.
        let bad_dir = tempfile::tempdir().unwrap();
        let bad_plans = vec![PlannedDownload {
            url: Url::parse(&format!("{base_url}/bad")).unwrap(),
            target_name: BASE_DET_FILE.into(),
            sha256: Some(det_sha),
            approx_bytes: 9,
            extract_dict_from_yml: false,
        }];
        let (guard, mut cancel) = InstallGuard::begin(uuid::Uuid::new_v4()).unwrap();
        let err = install_planned(
            &client,
            bad_dir.path(),
            bad_plans,
            &progress,
            &guard,
            &mut cancel,
            || (),
        )
        .await
        .unwrap_err();
        drop(guard);
        assert!(err.contains("SHA-256"), "{err}");
        assert!(!is_base_installed_in(bad_dir.path()));
        assert_eq!(bad_dir.path().read_dir().unwrap().count(), 0);

        let after_remove = remove_pack_in(root.path(), BASE_PACK_ID).unwrap();
        assert!(!after_remove.base_installed);
        assert!(base_paths_in(root.path()).is_none());

        assert_eq!(server.await.unwrap().len(), 4);
    }

    #[tokio::test]
    async fn optional_pack_install_extracts_dict_from_inference_yml() {
        let _install_guard = TEST_INSTALL_LOCK.lock().await;
        let root = tempfile::tempdir().unwrap();
        let yml = b"PostProcess:\n  name: CTCLabelDecode\n  character_dict:\n  - \xEA\xB0\x80\n  - ''''\n";
        let (base_url, server) = serve(vec![
            Response {
                status: "200 OK",
                content_type: "application/octet-stream",
                extra_headers: String::new(),
                body: b"fake-onnx".to_vec(),
            },
            Response {
                status: "200 OK",
                content_type: "text/yaml",
                extra_headers: String::new(),
                body: yml.to_vec(),
            },
        ])
        .await;
        let plans = vec![
            PlannedDownload {
                url: Url::parse(&format!("{base_url}/inference.onnx")).unwrap(),
                target_name: "korean_PP-OCRv5_mobile_rec.onnx".into(),
                sha256: None,
                approx_bytes: 9,
                extract_dict_from_yml: false,
            },
            PlannedDownload {
                url: Url::parse(&format!("{base_url}/inference.yml")).unwrap(),
                target_name: "dict_korean.txt".into(),
                sha256: None,
                approx_bytes: yml.len() as u64,
                extract_dict_from_yml: true,
            },
        ];
        let client = Client::new();
        let progress = tokio::sync::mpsc::unbounded_channel().0;
        let (guard, mut cancel) = InstallGuard::begin(uuid::Uuid::new_v4()).unwrap();
        let status = install_planned(
            &client,
            root.path(),
            plans,
            &progress,
            &guard,
            &mut cancel,
            || (),
        )
        .await
        .unwrap();
        drop(guard);

        let korean = status.packs.iter().find(|p| p.id == "korean").unwrap();
        assert!(korean.installed);
        assert_eq!(
            std::fs::read_to_string(root.path().join("dict_korean.txt")).unwrap(),
            "가\n'\n"
        );
        assert_eq!(installed_pack_paths_in(root.path()).len(), 1);
        assert_eq!(server.await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn cancellation_cleans_up_temp_files_and_releases_slot() {
        let _install_guard = TEST_INSTALL_LOCK.lock().await;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
            time::timeout,
        };

        let id = uuid::Uuid::new_v4();
        let (guard, mut cancellation) = InstallGuard::begin(id).unwrap();
        let root = tempfile::tempdir().unwrap();
        let temp = NamedTempFile::new_in(root.path()).unwrap().into_temp_path();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0_u8; 2048]).await.unwrap();
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\n\r\nONNX")
                .await
                .unwrap();
            std::future::pending::<()>().await;
        });

        let client = Client::new();
        let progress = tokio::sync::mpsc::unbounded_channel().0;
        let cancel_after_write = async {
            while std::fs::metadata(&temp).unwrap().len() == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(!snapshot_ocr_cancel(uuid::Uuid::nil()));
            assert!(snapshot_ocr_cancel(id));
        };

        let plan = PlannedDownload {
            url,
            target_name: BASE_DET_FILE.to_owned(),
            sha256: None,
            approx_bytes: 4096,
            extract_dict_from_yml: false,
        };
        let mut total_estimate = plan.approx_bytes;
        let (result, ()) = timeout(Duration::from_secs(5), async {
            tokio::join!(
                download_one(
                    &client,
                    &plan,
                    &temp,
                    PackProgress {
                        file_index: 1,
                        file_count: 1,
                        received_before: 0,
                        total_estimate: &mut total_estimate,
                        sender: &progress,
                    },
                    &mut cancellation,
                ),
                cancel_after_write
            )
        })
        .await
        .unwrap();

        assert_eq!(result.unwrap_err(), CANCELLED);
        assert!(guard.commit(&cancellation).is_err());
        drop(temp);
        assert_eq!(root.path().read_dir().unwrap().count(), 0);
        drop(guard);
        assert!(!snapshot_ocr_cancel(id));
        server.abort();
    }

    #[test]
    fn decodes_yaml_hex_unicode_and_keeps_newline_tokens_single_line() {
        let sample = "\
PostProcess:
  character_dict:
  - \"\\x41\"
  - \"\\xE9\"
  - \"\\U0001F600\"
  - \"\\n\"
  - \"\\r\"
  - \"Z\"
";
        let got = extract_character_dict(sample).unwrap();
        let lines: Vec<_> = got.lines().collect();
        assert_eq!(lines, ["A", "é", "😀", " ", " ", "Z"]);
    }

    #[tokio::test]
    async fn rejects_truncated_content_length_and_sweeps_orphan_temp_files() {
        let _install_guard = TEST_INSTALL_LOCK.lock().await;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(".tmp_stale"), b"orphan").unwrap();
        assert!(root.path().join(".tmp_stale").exists());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0_u8; 2048]).await.unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 64\r\nConnection: close\r\n\r\nshort",
                )
                .await
                .unwrap();
            let _ = socket.shutdown().await;
        });

        let plans = vec![PlannedDownload {
            url,
            target_name: BASE_DICT_FILE.into(),
            sha256: None,
            approx_bytes: 64,
            extract_dict_from_yml: false,
        }];
        let client = Client::new();
        let progress = tokio::sync::mpsc::unbounded_channel().0;
        let (guard, mut cancel) = InstallGuard::begin(uuid::Uuid::new_v4()).unwrap();
        let err = install_planned(
            &client,
            root.path(),
            plans,
            &progress,
            &guard,
            &mut cancel,
            || (),
        )
        .await
        .unwrap_err();
        drop(guard);

        assert!(
            err.contains("途中で終了") || err.contains("中断されました"),
            "{err}"
        );
        assert!(!root.path().join(".tmp_stale").exists());
        assert!(!root.path().join(BASE_DICT_FILE).exists());
        server.await.unwrap();
    }
}
