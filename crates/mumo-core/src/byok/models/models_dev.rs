//! A public modality supplement, never a list of models available to this user.
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::Path,
    sync::RwLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::{Client, StatusCode, header, redirect};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{paths::AppPaths, storage::atomic};

const CACHE_FILE: &str = "models-dev-v1.json";
const API_URL: &str = "https://models.dev/api.json";
const MAX_AGE: u64 = 24 * 60 * 60;
const MAX_CACHE_BYTES: usize = 1024 * 1024;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Modes {
    pub input: Vec<String>,
    pub output: Vec<String>,
}

impl Modes {
    pub(super) fn valid(&self) -> bool {
        [&self.input, &self.output].into_iter().all(|list| {
            (1..=5).contains(&list.len())
                && list.iter().all(|item| {
                    matches!(item.as_str(), "text" | "audio" | "image" | "video" | "pdf")
                })
        })
    }
}

type Providers = BTreeMap<String, BTreeMap<String, Modes>>;

#[derive(Default)]
pub(super) struct Catalog(RwLock<Providers>);

pub(super) static CURRENT: Catalog = Catalog(RwLock::new(BTreeMap::new()));

#[derive(Default, Deserialize, Serialize)]
struct Snapshot {
    checked_at: u64,
    etag: Option<String>,
    providers: Providers,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 512 && !id.chars().any(|ch| ch.is_control() || ch.is_whitespace())
}

fn load(path: &Path) -> Option<Snapshot> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_CACHE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_CACHE_BYTES {
        return None;
    }
    let mut saved: Snapshot = serde_json::from_slice(&bytes).ok()?;
    saved.etag = saved
        .etag
        .filter(|tag| header::HeaderValue::from_str(tag).is_ok());
    (!saved.providers.is_empty()
        && saved.providers.values().all(|models| {
            !models.is_empty()
                && models
                    .iter()
                    .all(|(id, modes)| valid_id(id) && modes.valid())
        }))
    .then_some(saved)
}

// Parse only the v1 identity and modality fields. Provider URLs, pricing, status and
// other metadata in the feed must not change app policy, routing or availability.
fn parse(bytes: &[u8]) -> Option<Providers> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Feed {
        google: Value,
        openai: Value,
        anthropic: Value,
        groq: Value,
        xai: Value,
    }
    let feed: Feed = serde_json::from_slice(bytes).ok()?;
    let mut providers = Providers::new();
    for (key, group) in [
        ("google", feed.google),
        ("openai", feed.openai),
        ("anthropic", feed.anthropic),
        ("groq", feed.groq),
        ("xai", feed.xai),
    ] {
        let Some(models) = group["models"].as_object().filter(|_| group["id"] == key) else {
            continue;
        };
        let name = if key == "google" { "gemini" } else { key };
        for (id, model) in models {
            if model["id"] == id.as_str()
                && valid_id(id)
                && let Ok(modes) = Modes::deserialize(&model["modalities"])
                && modes.valid()
            {
                providers
                    .entry(name.to_owned())
                    .or_default()
                    .insert(id.to_owned(), modes);
            }
        }
    }
    (!providers.is_empty()).then_some(providers)
}

async fn revalidate(url: &str, saved: &mut Snapshot) -> Option<()> {
    let client = Client::builder()
        .user_agent(concat!("Mumo/", env!("CARGO_PKG_VERSION")))
        .redirect(redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .build()
        .ok()?;
    let mut request = client.get(url).header(header::ACCEPT, "application/json");
    if let Some(tag) = &saved.etag {
        request = request.header(header::IF_NONE_MATCH, tag);
    }
    let mut response = request.send().await.ok()?;
    if response.status() == StatusCode::NOT_MODIFIED && saved.etag.is_some() {
        return Some(());
    }
    if response.status() != StatusCode::OK
        || response
            .content_length()
            .is_some_and(|n| n > MAX_BYTES as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_BYTES - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let updates = tokio::task::spawn_blocking(move || parse(&bytes))
        .await
        .ok()??;
    // An omitted model is not evidence of retirement; keep the last valid description.
    for (name, models) in updates {
        saved.providers.entry(name).or_default().extend(models);
    }
    saved.etag = response
        .headers()
        .get(header::ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    Some(())
}

impl Catalog {
    pub(super) fn lookup(&self, provider: &str, id: &str) -> Option<Modes> {
        self.0.read().ok()?.get(provider)?.get(id).cloned()
    }

    async fn refresh(&self, path: &Path, url: &str, now: u64) -> bool {
        let mut saved = load(path).unwrap_or_default();
        if (saved.providers.is_empty()
            || now
                .checked_sub(saved.checked_at)
                .is_none_or(|n| n >= MAX_AGE))
            && revalidate(url, &mut saved).await.is_some()
        {
            saved.checked_at = now;
            if let Ok(bytes) = serde_json::to_vec(&saved)
                && bytes.len() <= MAX_CACHE_BYTES
            {
                let _ = atomic::write(path, &bytes);
            }
        }
        self.publish(saved.providers)
    }

    fn publish(&self, providers: Providers) -> bool {
        if providers.is_empty() {
            return false;
        }
        let mut current = self.0.write().unwrap_or_else(|e| e.into_inner());
        if *current == providers {
            return false;
        }
        *current = providers;
        true
    }
}

/// Publish the last good snapshot before waiting for revalidation, even when stale.
pub fn load_models_dev_cache(paths: &AppPaths) -> bool {
    load(&paths.local_data_dir.join(CACHE_FILE))
        .is_some_and(|saved| CURRENT.publish(saved.providers))
}

/// Run at startup off the UI thread. True means that existing model rows need reclassification.
pub async fn refresh_models_dev_catalog(paths: &AppPaths) -> bool {
    let path = paths.local_data_dir.join(CACHE_FILE);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    CURRENT.refresh(&path, API_URL, now).await
}

#[cfg(test)]
mod tests;
