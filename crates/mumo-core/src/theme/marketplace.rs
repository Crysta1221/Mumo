//! Read Open VSX color themes and import their palettes.

use std::{
    collections::HashSet,
    io::{Cursor, Read},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, ensure};
use futures_util::{StreamExt, stream};
use reqwest::{Client, Url, redirect};
use serde::Deserialize;
use serde_json::{Map, Value};
use zip::ZipArchive;

use super::{Theme, parse_theme, strip_jsonc};

const REGISTRY: &str = "https://open-vsx.org";
const PAGE_SIZE: usize = 18;
const METADATA_LIMIT: usize = 1024 * 1024;
const ICON_LIMIT: usize = 384 * 1024;
const PACKAGE_LIMIT: usize = 32 * 1024 * 1024;
const THEME_LIMIT: usize = 2 * 1024 * 1024;
const MAX_THEMES: usize = 64;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Downloads,
    Relevance,
    Recent,
}

impl Sort {
    pub fn key(self) -> &'static str {
        match self {
            Self::Downloads => "downloadCount",
            Self::Relevance => "relevance",
            Self::Recent => "timestamp",
        }
    }
}

pub struct SearchPage {
    pub listings: Vec<Listing>,
    pub next_offset: Option<usize>,
}

#[derive(Clone)]
pub struct Listing {
    pub title: String,
    pub publisher: String,
    pub description: String,
    pub downloads: u64,
    pub icon: Option<Vec<u8>>,
    pub registry_page: String,
    pub repository: Option<String>,
    id_prefix: String,
    package: Url,
}

impl Listing {
    pub fn id_prefix(&self) -> &str {
        &self.id_prefix
    }
}

pub struct InstalledThemes {
    pub themes: Vec<Theme>,
    pub skipped: usize,
}

#[derive(Clone)]
pub struct Registry(Client);

impl Registry {
    pub fn new() -> Result<Self> {
        Ok(Self(
            Client::builder()
                .https_only(true)
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(20))
                .redirect(redirect::Policy::custom(|attempt| {
                    if registry_url(attempt.url()) && attempt.previous().len() < 4 {
                        attempt.follow()
                    } else {
                        attempt.error("Unexpected Open VSX redirect")
                    }
                }))
                .build()?,
        ))
    }

    pub async fn search(&self, query: &str, sort: Sort, offset: usize) -> Result<SearchPage> {
        let mut url = Url::parse(&format!("{REGISTRY}/api/-/search"))?;
        url.query_pairs_mut()
            .append_pair("category", "Themes")
            .append_pair("query", query.trim())
            .append_pair("size", &PAGE_SIZE.to_string())
            .append_pair("offset", &offset.to_string())
            .append_pair("sortBy", sort.key())
            .append_pair("sortOrder", "desc");
        let response: WireSearch = serde_json::from_slice(&self.get(url, METADATA_LIMIT).await?)?;
        let next = offset + response.extensions.len();
        let next_offset = (next > offset && next < response.total_size).then_some(next);
        let checks: Vec<_> = stream::iter(response.extensions)
            .map(|item| self.check_listing(item))
            .buffered(8)
            .collect()
            .await;
        ensure!(
            checks.is_empty() || checks.iter().any(Result::is_ok),
            "Could not read Open VSX manifests"
        );
        Ok(SearchPage {
            listings: checks
                .into_iter()
                .filter_map(|result| result.ok().flatten())
                .collect(),
            next_offset,
        })
    }

    async fn check_listing(&self, item: WireListing) -> Result<Option<Listing>> {
        let Some(package) = item
            .files
            .download
            .and_then(|raw| Url::parse(&raw).ok())
            .filter(registry_url)
        else {
            return Ok(None);
        };
        let mut manifest_url = package.clone();
        manifest_url
            .path_segments_mut()
            .map_err(|()| anyhow!("Invalid package URL"))?
            .pop()
            .push("package.json");
        let manifest: Manifest =
            serde_json::from_slice(&self.get(manifest_url, METADATA_LIMIT).await?)?;
        if !manifest.is_color_theme() {
            return Ok(None);
        }
        let icon = match item
            .files
            .icon
            .and_then(|raw| Url::parse(&raw).ok())
            .filter(registry_url)
        {
            Some(url) => {
                tokio::time::timeout(Duration::from_millis(1500), self.get(url, ICON_LIMIT))
                    .await
                    .ok()
                    .and_then(Result::ok)
            }
            None => None,
        };
        let mut page = Url::parse(REGISTRY)?;
        page.path_segments_mut()
            .map_err(|()| anyhow!("Invalid registry URL"))?
            .extend(["extension", &item.namespace, &item.name]);
        let id_prefix = format!("open-vsx:{}/{}/", item.namespace, item.name).to_ascii_lowercase();
        Ok(Some(Listing {
            title: item
                .display_name
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(item.name),
            publisher: item.namespace,
            description: item.description.unwrap_or_default(),
            downloads: item.download_count,
            icon,
            registry_page: page.into(),
            repository: manifest.repository(),
            id_prefix,
            package,
        }))
    }

    pub async fn install(&self, listing: Listing) -> Result<InstalledThemes> {
        self.install_package(listing.package, listing.id_prefix, listing.publisher)
            .await
    }

    /// Resolve the current package for a saved variant without changing its identity.
    pub async fn refresh_variant(&self, id: &str) -> Result<Theme> {
        let package_id = id
            .strip_prefix("open-vsx:")
            .ok_or_else(|| anyhow!("Not a marketplace theme"))?;
        let mut segments = package_id.splitn(3, '/');
        let (Some(publisher), Some(package), Some(path)) =
            (segments.next(), segments.next(), segments.next())
        else {
            return Err(anyhow!("Invalid marketplace theme identifier"));
        };
        ensure!(
            !publisher.is_empty() && !package.is_empty() && !path.is_empty(),
            "Incomplete marketplace theme identifier"
        );
        let mut metadata_url = Url::parse(REGISTRY)?;
        metadata_url
            .path_segments_mut()
            .map_err(|()| anyhow!("Invalid registry URL"))?
            .extend(["api", publisher, package, "latest"]);
        #[derive(Deserialize)]
        struct Metadata {
            files: WireFiles,
        }
        let metadata: Metadata =
            serde_json::from_slice(&self.get(metadata_url, METADATA_LIMIT).await?)?;
        let url = Url::parse(
            &metadata
                .files
                .download
                .ok_or_else(|| anyhow!("Theme package is unavailable"))?,
        )?;
        let prefix = format!("open-vsx:{publisher}/{package}/");
        self.install_package(url, prefix, publisher.to_owned())
            .await?
            .themes
            .into_iter()
            .find(|theme| theme.id == id)
            .ok_or_else(|| anyhow!("Theme variant is absent from the current package"))
    }

    async fn install_package(
        &self,
        package: Url,
        id_prefix: String,
        publisher: String,
    ) -> Result<InstalledThemes> {
        let bytes = self.get(package, PACKAGE_LIMIT).await?;
        tokio::task::spawn_blocking(move || read_package(&bytes, &id_prefix, &publisher)).await?
    }

    async fn get(&self, url: Url, limit: usize) -> Result<Vec<u8>> {
        ensure!(registry_url(&url), "Unexpected Open VSX URL");
        let mut response = self.0.get(url).send().await?.error_for_status()?;
        ensure!(
            response.content_length().unwrap_or(0) <= limit as u64,
            "Open VSX response is too large"
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                bytes.len() + chunk.len() <= limit,
                "Open VSX response is too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

fn registry_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some("open-vsx.org" | "openvsx.eclipsecontent.org")
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireSearch {
    extensions: Vec<WireListing>,
    total_size: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireListing {
    namespace: String,
    name: String,
    display_name: Option<String>,
    description: Option<String>,
    #[serde(default)]
    download_count: u64,
    files: WireFiles,
}

#[derive(Deserialize)]
struct WireFiles {
    download: Option<String>,
    icon: Option<String>,
}

#[derive(Default, Deserialize)]
struct Contributions {
    #[serde(default)]
    themes: Vec<Contribution>,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    contributes: Contributions,
    #[serde(default)]
    repository: Value,
}

impl Manifest {
    fn is_color_theme(&self) -> bool {
        self.categories
            .first()
            .is_some_and(|category| category.eq_ignore_ascii_case("Themes"))
            && !self.contributes.themes.is_empty()
    }

    fn repository(&self) -> Option<String> {
        let raw = self
            .repository
            .as_str()
            .or_else(|| self.repository["url"].as_str())?;
        let raw = raw.strip_prefix("git+").unwrap_or(raw);
        let url = Url::parse(raw).ok()?;
        (url.scheme() == "https" && url.username().is_empty() && url.password().is_none())
            .then(|| raw.trim_end_matches(".git").to_owned())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contribution {
    path: String,
    label: Option<String>,
    ui_theme: Option<String>,
}

type Package<'a> = ZipArchive<Cursor<&'a [u8]>>;

fn read_package(bytes: &[u8], id_prefix: &str, publisher: &str) -> Result<InstalledThemes> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let mut budget = PACKAGE_LIMIT;
    let manifest: Manifest =
        serde_json::from_value(read_json(&mut archive, "package.json", &mut budget)?)?;
    ensure!(
        manifest.is_color_theme(),
        "The package is not a color theme"
    );
    ensure!(
        manifest.contributes.themes.len() <= MAX_THEMES,
        "Too many color themes"
    );
    let mut themes = Vec::new();
    let mut seen = HashSet::new();
    let mut skipped = 0;
    for contribution in manifest.contributes.themes {
        let theme = (|| -> Result<Option<Theme>> {
            let path = package_path("", &contribution.path)?;
            if !seen.insert(path.clone()) {
                return Ok(None);
            }
            let colors = read_colors(&mut archive, &path, &mut budget, 0)?;
            let json = serde_json::json!({
                "name": contribution.label.filter(|name| !name.starts_with('%')),
                "type": contribution.ui_theme,
                "colors": colors,
            });
            let mut theme = parse_theme(&json.to_string(), Some(&path))
                .map_err(anyhow::Error::msg)?
                .theme;
            theme.id = format!("{id_prefix}{path}");
            theme.author = publisher.into();
            Ok(Some(theme))
        })();
        match theme {
            Ok(Some(theme)) => themes.push(theme),
            Ok(None) => {}
            Err(_) => skipped += 1,
        }
    }
    ensure!(
        !themes.is_empty(),
        "The package has no compatible color themes"
    );
    Ok(InstalledThemes { themes, skipped })
}

fn read_json(archive: &mut Package<'_>, path: &str, budget: &mut usize) -> Result<Value> {
    let file = archive.by_name(&format!("extension/{path}"))?;
    let limit = THEME_LIMIT.min(*budget);
    ensure!(file.size() <= limit as u64, "Theme entry is too large");
    let mut text = String::new();
    file.take(limit as u64 + 1).read_to_string(&mut text)?;
    ensure!(text.len() <= limit, "Theme entry is too large");
    *budget -= text.len();
    serde_json::from_str(&strip_jsonc(text.trim_start_matches('\u{feff}')))
        .context("Invalid theme JSON")
}

fn read_colors(
    archive: &mut Package<'_>,
    path: &str,
    budget: &mut usize,
    depth: usize,
) -> Result<Map<String, Value>> {
    ensure!(depth < 8, "Theme includes are nested too deeply");
    let json = read_json(archive, path, budget)?;
    let mut colors = Map::new();
    if let Some(include) = json["include"].as_str() {
        let parent = path.rsplit_once('/').map_or("", |(dir, _)| dir);
        colors = read_colors(archive, &package_path(parent, include)?, budget, depth + 1)?;
    }
    if let Some(own) = json["colors"].as_object() {
        colors.extend(own.clone());
    }
    Ok(colors)
}

fn package_path(parent: &str, child: &str) -> Result<String> {
    let child = child.replace('\\', "/");
    ensure!(
        !child.starts_with('/') && !child.contains([':', '\0']),
        "Invalid theme path"
    );
    let mut parts: Vec<_> = parent.split('/').filter(|part| !part.is_empty()).collect();
    for part in child.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts
                    .pop()
                    .context("Theme path leaves the extension directory")?;
            }
            _ => parts.push(part),
        }
    }
    ensure!(!parts.is_empty(), "Empty theme path");
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;
    use crate::theme::{Color, ColorScheme};

    fn vsix(files: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (path, text) in files {
            writer
                .start_file(*path, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn imports_only_declared_color_themes_and_resolves_relative_includes() {
        let bytes = vsix(&[
            (
                "extension/package.json",
                r#"{"categories":["Themes","Snippets"],"main":"./code.js","contributes":{"themes":[{"label":"Example Light","uiTheme":"vs","path":"./themes/light.jsonc"},{"path":"../../outside.json"}],"iconThemes":[{"path":"ignored.json"}]}}"#,
            ),
            (
                "extension/themes/light.jsonc",
                r##"{ "include": "../base.json", "colors": { "sideBar.background": "#ffffff", }, }"##,
            ),
            (
                "extension/base.json",
                r##"{"colors":{"editor.background":"#f5f5f5","editor.foreground":"#181818","button.background":"#155a8a"}}"##,
            ),
            (
                "extension/code.js",
                "throw new Error('extension code should never execute');",
            ),
        ]);
        let imported = read_package(&bytes, "open-vsx:acme/example/", "Acme").unwrap();
        assert_eq!(imported.skipped, 1);
        assert_eq!(imported.themes.len(), 1);
        let theme = &imported.themes[0];
        assert_eq!(theme.id, "open-vsx:acme/example/themes/light.jsonc");
        assert_eq!(theme.name, "Example Light");
        assert_eq!(theme.author, "Acme");
        assert_eq!(
            theme.palette(ColorScheme::Light).content,
            Color::new(0xf5f5f5)
        );
    }

    #[test]
    fn icon_only_packages_are_not_importable() {
        let bytes = vsix(&[(
            "extension/package.json",
            r#"{"categories":["Themes"],"contributes":{"iconThemes":[{"path":"./icons.json"}]}}"#,
        )]);
        assert!(read_package(&bytes, "open-vsx:acme/icons/", "Acme").is_err());
    }

    #[test]
    fn auxiliary_themes_in_language_extensions_are_excluded() {
        let manifest: Manifest = serde_json::from_str(
            r#"{"categories":["Programming Languages","Themes"],"contributes":{"themes":[{"path":"./theme.json"}]}}"#,
        )
        .unwrap();
        assert!(!manifest.is_color_theme());
    }
}
