use crate::prelude::Result;
use crate::services::runtime::tasks::TaskEmitter;
use crate::services::runtime::ResolvedRuntimePaths;
use anyhow::{anyhow, Context};
use flate2::read::GzDecoder;
use log::{debug, info};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use tar::Archive;
use tauri::{AppHandle, Manager};
use tauri_plugin_http::reqwest;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use xz2::read::XzDecoder;

const USER_AGENT: &str = "tadokuHYPR/1.12.0";
const PROTON_GE_API: &str = "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases";
const PROTON_SALKIM_API: &str = "https://api.github.com/repos/nanomatters/proton-salkim/releases";
const PROTON_CACHYOS_API: &str = "https://api.github.com/repos/CachyOS/proton-cachyos/releases";
const WINE_KRON4EK_API: &str = "https://api.github.com/repos/Kron4ek/Wine-Builds/releases";

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RunnerSource {
    ProtonGe,
    ProtonSalkim,
    ProtonCachyos,
    WineKron4ek,
}

impl RunnerSource {
    pub fn api_url(self) -> &'static str {
        match self {
            Self::ProtonGe => PROTON_GE_API,
            Self::ProtonSalkim => PROTON_SALKIM_API,
            Self::ProtonCachyos => PROTON_CACHYOS_API,
            Self::WineKron4ek => WINE_KRON4EK_API,
        }
    }

    pub fn kind(self) -> RunnerKind {
        match self {
            Self::ProtonGe | Self::ProtonSalkim | Self::ProtonCachyos => RunnerKind::Proton,
            Self::WineKron4ek => RunnerKind::Wine,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::ProtonGe => "Proton-GE",
            Self::ProtonSalkim => "Proton-Salkim",
            Self::ProtonCachyos => "Proton-CachyOS",
            Self::WineKron4ek => "Wine (Kron4ek)",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunnerKind {
    Proton,
    Wine,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormat {
    TarGz,
    TarXz,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChecksumKind {
    Sha512File,
    Sha256Manifest,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RunnerAssetVariant {
    pub id: String,
    pub label: String,
    pub asset_name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub format: ArchiveFormat,
    pub checksum_url: Option<String>,
    pub checksum_kind: Option<ChecksumKind>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RunnerRelease {
    pub source: RunnerSource,
    pub kind: RunnerKind,
    pub tag: String,
    pub name: String,
    pub published_at: String,
    pub prerelease: bool,
    pub html_url: String,
    pub variants: Vec<RunnerAssetVariant>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct InstalledRunner {
    pub name: String,
    pub path: String,
    pub kind: RunnerKind,
    pub source_hint: Option<RunnerSource>,
    pub is_wow64: bool,
    pub used_by_prefixes: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GithubAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GithubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<GithubAsset>,
}

fn build_http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(20))
        .build()
        .context("Failed to build HTTP client")
}

async fn fetch_github_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
) -> Result<T> {
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .with_context(|| format!("Failed to reach GitHub API at {}", url))?;

    let status = response.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        let body = response.text().await.unwrap_or_default();
        if body.to_ascii_lowercase().contains("rate limit")
            || status == reqwest::StatusCode::TOO_MANY_REQUESTS
        {
            anyhow::bail!(
                "GitHub API rate limit exceeded while fetching releases. Please try again later."
            );
        }
        anyhow::bail!("GitHub API rejected request ({}): {}", status, body);
    }

    if !status.is_success() {
        anyhow::bail!("GitHub API returned status {} for {}", status, url);
    }

    response
        .json::<T>()
        .await
        .with_context(|| format!("Failed to parse GitHub response from {}", url))
}

pub async fn fetch_runner_releases(
    source: RunnerSource,
    page: u32,
    per_page: u32,
    include_prereleases: bool,
) -> Result<Vec<RunnerRelease>> {
    let client = build_http_client()?;
    let url = format!(
        "{}?page={}&per_page={}",
        source.api_url(),
        page.max(1),
        per_page.clamp(1, 100)
    );
    let raw_releases: Vec<GithubRelease> = fetch_github_json(&client, &url).await?;
    Ok(parse_releases(source, raw_releases, include_prereleases))
}

pub fn parse_releases(
    source: RunnerSource,
    raw_releases: Vec<GithubRelease>,
    include_prereleases: bool,
) -> Vec<RunnerRelease> {
    raw_releases
        .into_iter()
        .filter(|rel| !rel.draft)
        .filter_map(|rel| parse_single_release(source, rel, include_prereleases))
        .collect()
}

fn parse_single_release(
    source: RunnerSource,
    rel: GithubRelease,
    include_prereleases: bool,
) -> Option<RunnerRelease> {
    let tag = rel.tag_name.clone();
    let variants = match source {
        RunnerSource::ProtonGe => parse_proton_ge_variants(&tag, &rel.assets),
        RunnerSource::ProtonSalkim => parse_proton_salkim_variants(&rel.assets),
        RunnerSource::ProtonCachyos => {
            if rel.prerelease && !include_prereleases {
                return None;
            }
            parse_proton_cachyos_variants(&rel.assets)
        }
        RunnerSource::WineKron4ek => {
            if tag.to_ascii_lowercase().contains("proton") {
                return None;
            }
            parse_wine_kron4ek_variants(&tag, &rel.assets)
        }
    };

    if variants.is_empty() {
        return None;
    }

    Some(RunnerRelease {
        source,
        kind: source.kind(),
        name: rel
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| tag.clone()),
        tag,
        published_at: rel.published_at.unwrap_or_default(),
        prerelease: rel.prerelease,
        html_url: rel.html_url,
        variants,
    })
}

fn find_sha512_asset_url(assets: &[GithubAsset], archive_name: &str, tag: &str) -> Option<String> {
    let stem = archive_name
        .strip_suffix(".tar.gz")
        .or_else(|| archive_name.strip_suffix(".tar.xz"))
        .unwrap_or(archive_name);
    let exact = format!("{}.sha512sum", stem);
    if let Some(a) = assets.iter().find(|a| a.name == exact) {
        return Some(a.browser_download_url.clone());
    }
    let tag_sum = format!("{}.sha512sum", tag);
    assets
        .iter()
        .find(|a| a.name == tag_sum)
        .map(|a| a.browser_download_url.clone())
}

fn archive_format_for_name(name: &str) -> Option<ArchiveFormat> {
    if name.ends_with(".tar.gz") {
        Some(ArchiveFormat::TarGz)
    } else if name.ends_with(".tar.xz") {
        Some(ArchiveFormat::TarXz)
    } else {
        None
    }
}

fn is_arm_asset(name_lower: &str) -> bool {
    name_lower.contains("aarch64") || name_lower.contains("arm64")
}

fn parse_proton_ge_variants(tag: &str, assets: &[GithubAsset]) -> Vec<RunnerAssetVariant> {
    let preferred_x86_64 = format!("{}-x86_64.tar.gz", tag);
    let fallback_tag = format!("{}.tar.gz", tag);

    let chosen = assets
        .iter()
        .find(|a| a.name == preferred_x86_64)
        .or_else(|| assets.iter().find(|a| a.name == fallback_tag))
        .or_else(|| {
            assets.iter().find(|a| {
                let lower = a.name.to_ascii_lowercase();
                lower.ends_with(".tar.gz") && !is_arm_asset(&lower)
            })
        });

    let Some(asset) = chosen else {
        return Vec::new();
    };

    let checksum_url = find_sha512_asset_url(assets, &asset.name, tag);
    vec![RunnerAssetVariant {
        id: String::from("x86_64"),
        label: String::from("x86_64"),
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        size_bytes: asset.size,
        format: ArchiveFormat::TarGz,
        checksum_kind: checksum_url.as_ref().map(|_| ChecksumKind::Sha512File),
        checksum_url,
    }]
}

fn parse_proton_salkim_variants(assets: &[GithubAsset]) -> Vec<RunnerAssetVariant> {
    let mut variants = Vec::new();

    for asset in assets {
        let lower = asset.name.to_ascii_lowercase();
        let Some(format) = archive_format_for_name(&lower) else {
            continue;
        };
        if is_arm_asset(&lower) || !lower.contains("x86_64") {
            continue;
        }

        let (id, label) = if lower.contains("_wow64") || lower.contains("-wow64") {
            ("x86_64_wow64", "WoW64")
        } else if lower.contains("_v3") {
            ("x86_64_v3", "x86_64-v3 (AVX2)")
        } else {
            ("x86_64", "x86_64")
        };

        let checksum_url = find_sha512_asset_url(assets, &asset.name, "");
        variants.push(RunnerAssetVariant {
            id: id.to_string(),
            label: label.to_string(),
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size_bytes: asset.size,
            format,
            checksum_kind: checksum_url.as_ref().map(|_| ChecksumKind::Sha512File),
            checksum_url,
        });
    }

    variants.sort_by_key(|v| match v.id.as_str() {
        "x86_64_wow64" => 0,
        "x86_64" => 1,
        "x86_64_v3" => 2,
        _ => 3,
    });
    variants
}

fn parse_proton_cachyos_variants(assets: &[GithubAsset]) -> Vec<RunnerAssetVariant> {
    let mut variants = Vec::new();

    for asset in assets {
        let lower = asset.name.to_ascii_lowercase();
        let Some(format) = archive_format_for_name(&lower) else {
            continue;
        };
        if is_arm_asset(&lower) || !lower.contains("x86_64") {
            continue;
        }

        let (id, label) = if lower.contains("x86_64_v3-llvm") {
            ("x86_64_v3_llvm", "x86_64-v3 LLVM")
        } else if lower.contains("x86_64-llvm") {
            ("x86_64_llvm", "x86_64 LLVM")
        } else if lower.contains("x86_64_v3") {
            ("x86_64_v3", "x86_64-v3 (AVX2)")
        } else {
            ("x86_64", "x86_64")
        };

        let checksum_url = find_sha512_asset_url(assets, &asset.name, "");
        variants.push(RunnerAssetVariant {
            id: id.to_string(),
            label: label.to_string(),
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size_bytes: asset.size,
            format,
            checksum_kind: checksum_url.as_ref().map(|_| ChecksumKind::Sha512File),
            checksum_url,
        });
    }

    variants.sort_by_key(|v| match v.id.as_str() {
        "x86_64" => 0,
        "x86_64_v3" => 1,
        "x86_64_llvm" => 2,
        "x86_64_v3_llvm" => 3,
        _ => 4,
    });
    variants
}

fn parse_wine_kron4ek_variants(tag: &str, assets: &[GithubAsset]) -> Vec<RunnerAssetVariant> {
    let wow64_name = format!("wine-{}-amd64-wow64.tar.xz", tag);
    let amd64_name = format!("wine-{}-amd64.tar.xz", tag);

    let sha256_url = assets
        .iter()
        .find(|a| a.name == "sha256sums.txt")
        .map(|a| a.browser_download_url.clone());

    let mut variants = Vec::new();

    if let Some(asset) = assets.iter().find(|a| a.name == wow64_name) {
        variants.push(RunnerAssetVariant {
            id: String::from("wow64"),
            label: String::from("WoW64"),
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size_bytes: asset.size,
            format: ArchiveFormat::TarXz,
            checksum_kind: sha256_url.as_ref().map(|_| ChecksumKind::Sha256Manifest),
            checksum_url: sha256_url.clone(),
        });
    }

    if let Some(asset) = assets.iter().find(|a| a.name == amd64_name) {
        variants.push(RunnerAssetVariant {
            id: String::from("amd64"),
            label: String::from("Normal (amd64)"),
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size_bytes: asset.size,
            format: ArchiveFormat::TarXz,
            checksum_kind: sha256_url.as_ref().map(|_| ChecksumKind::Sha256Manifest),
            checksum_url: sha256_url,
        });
    }

    variants
}

pub fn is_runner_valid(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    path.join("bin").join("wine").exists()
        || path.join("files").join("bin").join("wine").exists()
        || path.join("proton").exists()
}

fn detect_runner_kind(path: &Path) -> RunnerKind {
    if path.join("proton").exists() || path.join("files").join("bin").join("wine").exists() {
        RunnerKind::Proton
    } else {
        RunnerKind::Wine
    }
}

pub(crate) fn detect_source_hint(name: &str, kind: RunnerKind) -> Option<RunnerSource> {
    let lower = name.to_ascii_lowercase();
    match kind {
        RunnerKind::Proton => {
            if lower.contains("cachyos") {
                Some(RunnerSource::ProtonCachyos)
            } else if lower.contains("salkim") || lower.contains("wineland") {
                Some(RunnerSource::ProtonSalkim)
            } else if lower.contains("ge-proton") || lower.contains("proton-ge") {
                Some(RunnerSource::ProtonGe)
            } else {
                None
            }
        }
        RunnerKind::Wine => {
            if lower.starts_with("wine-") {
                Some(RunnerSource::WineKron4ek)
            } else {
                None
            }
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RunnerDownloadSpec {
    pub source: RunnerSource,
    pub tag: String,
    pub variant_id: String,
}

pub fn parse_runner_download_spec(
    runner_name: &str,
    runner_type: RunnerKind,
    source_hint: Option<RunnerSource>,
) -> Option<RunnerDownloadSpec> {
    let trimmed = runner_name.trim();
    if trimmed.is_empty() {
        return None;
    }

    let base = Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(trimmed)
        .trim();
    if base.is_empty() {
        return None;
    }

    let lower = base.to_ascii_lowercase();
    let source = source_hint
        .or_else(|| detect_source_hint(base, runner_type))
        .or_else(|| {
            if runner_type == RunnerKind::Proton && lower.starts_with("ge-proton") {
                Some(RunnerSource::ProtonGe)
            } else {
                None
            }
        })?;

    match source {
        RunnerSource::ProtonGe => Some(RunnerDownloadSpec {
            source,
            tag: base.to_string(),
            variant_id: String::from("x86_64"),
        }),
        RunnerSource::WineKron4ek => {
            if !lower.starts_with("wine-") {
                return None;
            }
            let after_wine = &base[5..];
            let after_wine_lower = &lower[5..];
            let (tag, variant_id) = if after_wine_lower.ends_with("-amd64-wow64") {
                let end = after_wine.len() - "-amd64-wow64".len();
                (&after_wine[..end], "wow64")
            } else if after_wine_lower.ends_with("-amd64") {
                let end = after_wine.len() - "-amd64".len();
                (&after_wine[..end], "amd64")
            } else if after_wine_lower.ends_with("-wow64") {
                let end = after_wine.len() - "-wow64".len();
                (&after_wine[..end], "wow64")
            } else {
                return None;
            };

            if tag.is_empty() {
                return None;
            }

            Some(RunnerDownloadSpec {
                source,
                tag: tag.to_string(),
                variant_id: variant_id.to_string(),
            })
        }
        RunnerSource::ProtonCachyos => {
            let (stripped_variant, variant_id) = if lower.ends_with("-x86_64_v3-llvm") {
                (&base[..base.len() - "-x86_64_v3-llvm".len()], "x86_64_v3_llvm")
            } else if lower.ends_with("-x86_64-llvm") {
                (&base[..base.len() - "-x86_64-llvm".len()], "x86_64_llvm")
            } else if lower.ends_with("-x86_64_v3") {
                (&base[..base.len() - "-x86_64_v3".len()], "x86_64_v3")
            } else if lower.ends_with("-x86_64") {
                (&base[..base.len() - "-x86_64".len()], "x86_64")
            } else {
                (base, "x86_64")
            };

            let tag = if stripped_variant.to_ascii_lowercase().starts_with("proton-") {
                &stripped_variant[7..]
            } else {
                stripped_variant
            };
            if tag.is_empty() {
                return None;
            }

            Some(RunnerDownloadSpec {
                source,
                tag: tag.to_string(),
                variant_id: variant_id.to_string(),
            })
        }
        RunnerSource::ProtonSalkim => {
            let (tag, variant_id) = if lower.ends_with("-x86_64_wow64") {
                (&base[..base.len() - "-x86_64_wow64".len()], "x86_64_wow64")
            } else if lower.ends_with("_wow64") {
                (&base[..base.len() - "_wow64".len()], "x86_64_wow64")
            } else if lower.ends_with("-wow64") {
                (&base[..base.len() - "-wow64".len()], "x86_64_wow64")
            } else if lower.ends_with("-x86_64_v3") {
                (&base[..base.len() - "-x86_64_v3".len()], "x86_64_v3")
            } else if lower.ends_with("-x86_64") {
                (&base[..base.len() - "-x86_64".len()], "x86_64")
            } else {
                (base, "x86_64")
            };
            if tag.is_empty() {
                return None;
            }

            Some(RunnerDownloadSpec {
                source,
                tag: tag.to_string(),
                variant_id: variant_id.to_string(),
            })
        }
    }
}

fn asset_stem(asset_name: &str) -> &str {
    asset_name
        .strip_suffix(".tar.gz")
        .or_else(|| asset_name.strip_suffix(".tar.xz"))
        .unwrap_or(asset_name)
}

pub async fn resolve_remote_runner_release(
    runner_name: &str,
    runner_type: RunnerKind,
    source_hint: Option<RunnerSource>,
) -> Result<Option<RunnerDownloadSpec>> {
    let base = Path::new(runner_name.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(runner_name)
        .trim();
    if base.is_empty() {
        return Ok(None);
    }

    let guessed = parse_runner_download_spec(base, runner_type, source_hint);
    let mut candidate_sources: Vec<RunnerSource> = Vec::new();
    if let Some(src) = source_hint.or_else(|| guessed.as_ref().map(|g| g.source)) {
        candidate_sources.push(src);
    } else if runner_type == RunnerKind::Wine {
        candidate_sources.push(RunnerSource::WineKron4ek);
    } else {
        candidate_sources.push(RunnerSource::ProtonGe);
        candidate_sources.push(RunnerSource::ProtonCachyos);
        candidate_sources.push(RunnerSource::ProtonSalkim);
    }

    for source in candidate_sources {
        let Ok(releases) = fetch_runner_releases(source, 1, 30, true).await else {
            continue;
        };
        for release in releases {
            for variant in &release.variants {
                let stem = asset_stem(&variant.asset_name);
                if stem.eq_ignore_ascii_case(base) {
                    return Ok(Some(RunnerDownloadSpec {
                        source,
                        tag: release.tag.clone(),
                        variant_id: variant.id.clone(),
                    }));
                }
            }
            if release.tag.eq_ignore_ascii_case(base) {
                let preferred_variant = guessed
                    .as_ref()
                    .and_then(|g| {
                        release
                            .variants
                            .iter()
                            .find(|v| v.id == g.variant_id)
                            .map(|v| v.id.clone())
                    })
                    .or_else(|| release.variants.first().map(|v| v.id.clone()));
                if let Some(variant_id) = preferred_variant {
                    return Ok(Some(RunnerDownloadSpec {
                        source,
                        tag: release.tag,
                        variant_id,
                    }));
                }
            }
        }
    }

    Ok(None)
}

#[derive(Deserialize)]
struct MinimalPrefixRecord {
    #[serde(default)]
    runner_path: String,
    #[serde(default)]
    runner: String,
}

fn load_prefix_runner_usage(app_handle: &AppHandle) -> HashMap<String, Vec<String>> {
    let mut usage: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(app_data) = app_handle.path().app_local_data_dir() else {
        return usage;
    };
    let prefixes_file = app_data.join("prefixes.json");
    let Ok(content) = fs::read_to_string(prefixes_file) else {
        return usage;
    };
    let Ok(map) = serde_json::from_str::<HashMap<String, MinimalPrefixRecord>>(&content) else {
        return usage;
    };

    for (prefix_name, record) in map {
        let raw = if !record.runner_path.is_empty() {
            record.runner_path
        } else {
            record.runner
        };
        if raw.is_empty() {
            continue;
        }
        let runner_folder = Path::new(&raw)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&raw)
            .to_string();
        usage.entry(runner_folder).or_default().push(prefix_name);
    }

    for prefixes in usage.values_mut() {
        prefixes.sort();
    }

    usage
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum NatToken {
    Num(u64),
    Text(String),
}

pub fn natural_sort_key(input: &str) -> Vec<NatToken> {
    let mut tokens = Vec::new();
    let mut num_buf = String::new();
    let mut text_buf = String::new();

    for ch in input.chars() {
        if ch.is_ascii_digit() {
            if !text_buf.is_empty() {
                tokens.push(NatToken::Text(std::mem::take(&mut text_buf)));
            }
            num_buf.push(ch);
        } else {
            if !num_buf.is_empty() {
                let parsed = num_buf.parse::<u64>().unwrap_or(u64::MAX);
                tokens.push(NatToken::Num(parsed));
                num_buf.clear();
            }
            text_buf.push(ch.to_ascii_lowercase());
        }
    }

    if !num_buf.is_empty() {
        let parsed = num_buf.parse::<u64>().unwrap_or(u64::MAX);
        tokens.push(NatToken::Num(parsed));
    }
    if !text_buf.is_empty() {
        tokens.push(NatToken::Text(text_buf));
    }

    tokens
}

pub fn list_installed_runners(
    paths: &ResolvedRuntimePaths,
    app_handle: &AppHandle,
) -> Result<Vec<InstalledRunner>> {
    let usage = load_prefix_runner_usage(app_handle);
    let mut seen_paths = HashSet::new();
    let mut runners = Vec::new();

    for dir_str in [&paths.proton_runners_dir, &paths.wine_runners_dir] {
        let base_dir = Path::new(dir_str);
        if !base_dir.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(base_dir) else {
            continue;
        };

        for entry in entries.flatten() {
            let entry_path = entry.path();
            if !is_runner_valid(&entry_path) {
                continue;
            }
            let canonical_or_raw = fs::canonicalize(&entry_path)
                .unwrap_or_else(|_| entry_path.clone())
                .to_string_lossy()
                .into_owned();
            if !seen_paths.insert(canonical_or_raw) {
                continue;
            }

            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = detect_runner_kind(&entry_path);
            let source_hint = detect_source_hint(&name, kind);
            let is_wow64 = name.to_ascii_lowercase().contains("wow64");
            let used_by_prefixes = usage.get(&name).cloned().unwrap_or_default();

            runners.push(InstalledRunner {
                name,
                path: entry_path.to_string_lossy().into_owned(),
                kind,
                source_hint,
                is_wow64,
                used_by_prefixes,
            });
        }
    }

    runners.sort_by(|a, b| natural_sort_key(&b.name).cmp(&natural_sort_key(&a.name)));
    Ok(runners)
}

pub fn delete_runner(paths: &ResolvedRuntimePaths, runner_path: &str) -> Result<()> {
    let target = Path::new(runner_path);
    if !target.exists() {
        anyhow::bail!("Runner directory does not exist: {}", runner_path);
    }

    let canon_target = fs::canonicalize(target)
        .with_context(|| format!("Failed to resolve runner path: {}", runner_path))?;
    let target_parent = canon_target
        .parent()
        .ok_or_else(|| anyhow!("Invalid runner path: {}", runner_path))?;

    let mut allowed_roots = Vec::new();
    for dir_str in [&paths.wine_runners_dir, &paths.proton_runners_dir] {
        if let Ok(canon_root) = fs::canonicalize(dir_str) {
            allowed_roots.push(canon_root);
        }
    }

    if !allowed_roots.iter().any(|root| root == target_parent) {
        anyhow::bail!(
            "Refusing to delete '{}' because it is not inside configured runner directories",
            runner_path
        );
    }

    fs::remove_dir_all(&canon_target)
        .with_context(|| format!("Failed to delete runner directory '{}'", runner_path))?;
    info!("Deleted runner at {}", canon_target.display());
    Ok(())
}

pub async fn download_and_install_runner(
    app_handle: &AppHandle,
    paths: &ResolvedRuntimePaths,
    source: RunnerSource,
    tag: &str,
    variant_id: &str,
    task_id: &str,
    cancel: CancellationToken,
) -> Result<InstalledRunner> {
    let emitter = TaskEmitter::new(app_handle, task_id);
    let steps = [
        "Fetching release metadata",
        "Downloading archive",
        "Verifying checksum",
        "Extracting runner",
    ];
    emitter.started(format!("Installing {} ({})", source.display_name(), tag), &steps);

    let outcome = download_and_install_with_emitter(
        app_handle,
        paths,
        source,
        tag,
        variant_id,
        task_id,
        0,
        &cancel,
        &emitter,
    )
    .await;

    match &outcome {
        Ok(installed) => {
            emitter.log(
                "info",
                format!("Installed runner '{}' at {}", installed.name, installed.path),
            );
            emitter.progress(3, "Extracting runner", 100, "Complete");
            emitter.finished(true, None);
        }
        Err(err) => {
            let msg = format!("{:#}", err);
            emitter.log("error", &msg);
            emitter.finished(false, Some(msg));
        }
    }

    outcome
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn download_and_install_with_emitter(
    app_handle: &AppHandle,
    paths: &ResolvedRuntimePaths,
    source: RunnerSource,
    tag: &str,
    variant_id: &str,
    task_id: &str,
    step_offset: usize,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<InstalledRunner> {
    download_and_install_inner(
        app_handle,
        paths,
        source,
        tag,
        variant_id,
        task_id,
        step_offset,
        cancel,
        emitter,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn download_and_install_inner(
    app_handle: &AppHandle,
    paths: &ResolvedRuntimePaths,
    source: RunnerSource,
    tag: &str,
    variant_id: &str,
    task_id: &str,
    step_offset: usize,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<InstalledRunner> {
    if cancel.is_cancelled() {
        anyhow::bail!("Cancelled by user");
    }

    emitter.progress(step_offset, "Fetching release metadata", 0, format!("Tag {}", tag));
    emitter.log(
        "info",
        format!("Fetching {} release metadata for tag '{}'...", source.display_name(), tag),
    );

    let client = build_http_client()?;
    let tag_url = format!("{}/tags/{}", source.api_url(), tag);
    let raw_release: GithubRelease = fetch_github_json(&client, &tag_url).await?;
    let parsed = parse_single_release(source, raw_release, true)
        .ok_or_else(|| anyhow!("No compatible x86_64 runner assets found for tag '{}'", tag))?;

    let variant = parsed
        .variants
        .into_iter()
        .find(|v| v.id == variant_id)
        .ok_or_else(|| anyhow!("Variant '{}' not found in release '{}'", variant_id, tag))?;

    let dest_dir = match source.kind() {
        RunnerKind::Proton => PathBuf::from(&paths.proton_runners_dir),
        RunnerKind::Wine => PathBuf::from(&paths.wine_runners_dir),
    };
    tokio::fs::create_dir_all(&dest_dir)
        .await
        .with_context(|| format!("Failed to create runner directory {}", dest_dir.display()))?;

    let part_path = dest_dir.join(format!(".{}.{}.part", variant.asset_name, task_id));
    let extract_tmp_dir = dest_dir.join(format!(".extract-{}", task_id));

    let result = async {
        // Step 2: Download archive
        emitter.progress(step_offset + 1, "Downloading archive", 0, &variant.asset_name);
        emitter.log("info", format!("Downloading {}", variant.download_url));

        download_stream_to_file(
            &client,
            &variant.download_url,
            &part_path,
            variant.size_bytes,
            step_offset + 1,
            cancel,
            emitter,
        )
        .await?;

        if cancel.is_cancelled() {
            anyhow::bail!("Cancelled by user");
        }

        // Step 3: Verify checksum
        if let (Some(checksum_url), Some(checksum_kind)) =
            (&variant.checksum_url, variant.checksum_kind)
        {
            emitter.progress(step_offset + 2, "Verifying checksum", 0, "Fetching checksum");
            emitter.log("info", format!("Verifying checksum from {}", checksum_url));
            verify_downloaded_checksum(
                &client,
                &part_path,
                &variant.asset_name,
                checksum_url,
                checksum_kind,
                cancel,
                emitter,
            )
            .await?;
            emitter.progress(step_offset + 2, "Verifying checksum", 100, "Checksum verified");
            emitter.log("info", "Checksum verification passed.");
        } else {
            emitter.progress(
                step_offset + 2,
                "Verifying checksum",
                100,
                "No checksum published",
            );
            emitter.log("warn", "No checksum asset published for this release; skipping.");
        }

        if cancel.is_cancelled() {
            anyhow::bail!("Cancelled by user");
        }

        // Step 4: Extract archive into isolated temp dir, then move into dest_dir
        emitter.progress(step_offset + 3, "Extracting runner", 15, &variant.asset_name);
        emitter.log("info", format!("Extracting {}...", variant.asset_name));

        let part_for_extract = part_path.clone();
        let tmp_for_extract = extract_tmp_dir.clone();
        let format = variant.format;
        let cancel_clone = cancel.clone();

        let top_dir_name = tokio::task::spawn_blocking(move || {
            extract_archive_safely(&part_for_extract, &tmp_for_extract, format, &cancel_clone)
        })
        .await
        .context("Extraction task panicked")??;

        let extracted_root = extract_tmp_dir.join(&top_dir_name);
        let final_runner_path = dest_dir.join(&top_dir_name);

        if !is_runner_valid(&extracted_root) {
            anyhow::bail!(
                "Extracted directory '{}' does not contain a valid Wine or Proton runtime",
                top_dir_name
            );
        }

        emitter.progress(
            step_offset + 3,
            "Extracting runner",
            90,
            "Finalizing installation",
        );
        if final_runner_path.exists() {
            emitter.log(
                "info",
                format!("Replacing existing directory {}", final_runner_path.display()),
            );
            tokio::fs::remove_dir_all(&final_runner_path)
                .await
                .with_context(|| {
                    format!(
                        "Failed to remove existing runner directory {}",
                        final_runner_path.display()
                    )
                })?;
        }

        tokio::fs::rename(&extracted_root, &final_runner_path)
            .await
            .with_context(|| {
                format!(
                    "Failed to move runner into {}",
                    final_runner_path.display()
                )
            })?;

        let _ = tokio::fs::remove_dir_all(&extract_tmp_dir).await;
        let _ = tokio::fs::remove_file(&part_path).await;

        let usage = load_prefix_runner_usage(app_handle);
        let kind = detect_runner_kind(&final_runner_path);
        let source_hint = detect_source_hint(&top_dir_name, kind).or(Some(source));
        let is_wow64 = top_dir_name.to_ascii_lowercase().contains("wow64")
            || variant.id.contains("wow64");
        let used_by_prefixes = usage.get(&top_dir_name).cloned().unwrap_or_default();

        emitter.progress(step_offset + 3, "Extracting runner", 100, "Installed");

        Ok(InstalledRunner {
            name: top_dir_name,
            path: final_runner_path.to_string_lossy().into_owned(),
            kind,
            source_hint,
            is_wow64,
            used_by_prefixes,
        })
    }
    .await;

    if result.is_err() {
        let _ = tokio::fs::remove_file(&part_path).await;
        let _ = tokio::fs::remove_dir_all(&extract_tmp_dir).await;
    }

    result
}

async fn download_stream_to_file(
    client: &reqwest::Client,
    url: &str,
    dest_path: &Path,
    expected_size: u64,
    step_index: usize,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let mut response = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("Failed to start download from {}", url))?;

    if !response.status().is_success() {
        anyhow::bail!(
            "Download request failed with HTTP {} for {}",
            response.status(),
            url
        );
    }

    let total_bytes = response.content_length().unwrap_or(expected_size);
    let mut file = tokio::fs::File::create(dest_path)
        .await
        .with_context(|| format!("Failed to create temporary download file {}", dest_path.display()))?;

    let mut downloaded: u64 = 0;
    let mut last_percent: u8 = 0;
    let mut last_emit = Instant::now();

    loop {
        if cancel.is_cancelled() {
            anyhow::bail!("Download cancelled");
        }

        let chunk_opt = tokio::select! {
            _ = cancel.cancelled() => anyhow::bail!("Download cancelled"),
            res = response.chunk() => res.context("Error reading download stream")?,
        };

        let Some(chunk) = chunk_opt else {
            break;
        };

        file.write_all(&chunk)
            .await
            .context("Failed writing downloaded bytes to disk")?;
        downloaded += chunk.len() as u64;

        let percent = if total_bytes > 0 {
            ((downloaded.saturating_mul(100)) / total_bytes).min(100) as u8
        } else {
            0
        };

        if percent != last_percent || last_emit.elapsed() >= Duration::from_millis(150) {
            last_percent = percent;
            last_emit = Instant::now();
            let detail = if total_bytes > 0 {
                format!(
                    "{:.1} / {:.1} MB",
                    downloaded as f64 / (1024.0 * 1024.0),
                    total_bytes as f64 / (1024.0 * 1024.0)
                )
            } else {
                format!("{:.1} MB", downloaded as f64 / (1024.0 * 1024.0))
            };
            emitter.progress(step_index, "Downloading archive", percent, detail);
        }
    }

    file.flush().await.context("Failed to flush download file")?;
    emitter.progress(step_index, "Downloading archive", 100, "Download complete");
    Ok(())
}

async fn verify_downloaded_checksum(
    client: &reqwest::Client,
    archive_path: &Path,
    asset_name: &str,
    checksum_url: &str,
    checksum_kind: ChecksumKind,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let response = tokio::select! {
        _ = cancel.cancelled() => anyhow::bail!("Cancelled"),
        res = client.get(checksum_url).send() => res.with_context(|| format!("Failed to fetch checksum {}", checksum_url))?,
    };

    if !response.status().is_success() {
        emitter.log(
            "warn",
            format!(
                "Checksum file unavailable (HTTP {}), skipping verification.",
                response.status()
            ),
        );
        return Ok(());
    }

    let text = response
        .text()
        .await
        .context("Failed reading checksum text")?;

    let expected = match checksum_kind {
        ChecksumKind::Sha512File => parse_sha512_sum(&text, asset_name),
        ChecksumKind::Sha256Manifest => parse_sha256_manifest(&text, asset_name),
    };

    let Some(expected_hex) = expected else {
        emitter.log(
            "warn",
            format!(
                "Could not find entry for '{}' in checksum file; skipping verification.",
                asset_name
            ),
        );
        return Ok(());
    };

    let path_owned = archive_path.to_path_buf();
    let actual_hex = tokio::task::spawn_blocking(move || match checksum_kind {
        ChecksumKind::Sha512File => compute_sha512_hex(&path_owned),
        ChecksumKind::Sha256Manifest => compute_sha256_hex(&path_owned),
    })
    .await
    .context("Checksum calculation task panicked")??;

    if !actual_hex.eq_ignore_ascii_case(&expected_hex) {
        anyhow::bail!(
            "Checksum mismatch for {}! Expected {}, got {}",
            asset_name,
            expected_hex,
            actual_hex
        );
    }

    Ok(())
}

pub fn parse_sha512_sum(content: &str, asset_name: &str) -> Option<String> {
    let mut single_hash: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        if hash.len() != 128 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }

        if let Some(file_part) = parts.next() {
            let clean_file = file_part.trim_start_matches('*').trim_start_matches("./");
            let file_base = Path::new(clean_file)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(clean_file);
            if clean_file == asset_name || file_base == asset_name {
                return Some(hash.to_ascii_lowercase());
            }
        } else if single_hash.is_none() {
            single_hash = Some(hash.to_ascii_lowercase());
        }
    }

    // Fallback: if file has a single 128-char SHA-512 hash even with different path formatting
    if single_hash.is_none() {
        let valid_hashes: Vec<String> = content
            .lines()
            .filter_map(|line| {
                let first = line.split_whitespace().next()?;
                if first.len() == 128 && first.chars().all(|c| c.is_ascii_hexdigit()) {
                    Some(first.to_ascii_lowercase())
                } else {
                    None
                }
            })
            .collect();
        if valid_hashes.len() == 1 {
            return valid_hashes.into_iter().next();
        }
    }

    single_hash
}

pub fn parse_sha256_manifest(content: &str, asset_name: &str) -> Option<String> {
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let Some(file_part) = parts.next() else {
            continue;
        };
        let clean_file = file_part.trim_start_matches('*').trim_start_matches("./");
        let file_base = Path::new(clean_file)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(clean_file);
        if clean_file == asset_name || file_base == asset_name {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

fn compute_sha512_hex(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let mut hasher = Sha512::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(to_hex(&hasher.finalize()))
}

fn compute_sha256_hex(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(to_hex(&hasher.finalize()))
}

pub fn validate_tar_entry_path(rel_path: &Path) -> Result<Option<String>> {
    let mut top_dir: Option<String> = None;
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => {
                if top_dir.is_none() {
                    top_dir = Some(seg.to_string_lossy().into_owned());
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                anyhow::bail!(
                    "Unsafe path detected inside archive: {}",
                    rel_path.display()
                );
            }
        }
    }
    Ok(top_dir)
}

fn extract_archive_safely(
    archive_path: &Path,
    dest_dir: &Path,
    format: ArchiveFormat,
    cancel: &CancellationToken,
) -> Result<String> {
    if dest_dir.exists() {
        fs::remove_dir_all(dest_dir)?;
    }
    fs::create_dir_all(dest_dir)?;

    let file = File::open(archive_path)
        .with_context(|| format!("Failed to open archive {}", archive_path.display()))?;

    let reader: Box<dyn Read> = match format {
        ArchiveFormat::TarGz => Box::new(GzDecoder::new(file)),
        ArchiveFormat::TarXz => Box::new(XzDecoder::new(file)),
    };

    let mut archive = Archive::new(reader);
    archive.set_preserve_permissions(true);

    let mut top_dirs = HashSet::new();
    let entries = archive
        .entries()
        .context("Failed to iterate tar archive entries")?;

    for entry_res in entries {
        if cancel.is_cancelled() {
            anyhow::bail!("Extraction cancelled");
        }

        let mut entry = entry_res.context("Failed to read archive entry")?;
        let rel_path = entry
            .path()
            .context("Archive entry has invalid UTF-8/path")?
            .into_owned();

        if let Some(top) = validate_tar_entry_path(&rel_path)? {
            top_dirs.insert(top);
        }

        entry
            .unpack_in(dest_dir)
            .with_context(|| format!("Failed to unpack archive entry {}", rel_path.display()))?;
    }

    if top_dirs.len() != 1 {
        anyhow::bail!(
            "Expected exactly 1 top-level directory in runner archive, found {}: {:?}",
            top_dirs.len(),
            top_dirs
        );
    }

    let top = top_dirs.into_iter().next().unwrap();
    debug!("Extracted archive top directory: {}", top);
    Ok(top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use tar::Builder;

    fn make_asset(name: &str, size: u64) -> GithubAsset {
        GithubAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.com/{}", name),
            size,
        }
    }

    #[test]
    fn parses_proton_ge_releases() {
        let raw = vec![GithubRelease {
            tag_name: "GE-Proton11-16".into(),
            name: Some("GE-Proton11-16".into()),
            published_at: Some("2026-11-20T00:00:00Z".into()),
            prerelease: false,
            draft: false,
            html_url: "https://example.com".into(),
            assets: vec![
                make_asset("GE-Proton11-16-aarch64.tar.gz", 100),
                make_asset("GE-Proton11-16-aarch64.sha512sum", 1),
                make_asset("GE-Proton11-16-x86_64.tar.gz", 500_000_000),
                make_asset("GE-Proton11-16-x86_64.sha512sum", 1),
            ],
        }];

        let parsed = parse_releases(RunnerSource::ProtonGe, raw, false);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].variants.len(), 1);
        assert_eq!(parsed[0].variants[0].asset_name, "GE-Proton11-16-x86_64.tar.gz");
        assert_eq!(parsed[0].variants[0].format, ArchiveFormat::TarGz);
        assert_eq!(
            parsed[0].variants[0].checksum_url.as_deref(),
            Some("https://example.com/GE-Proton11-16-x86_64.sha512sum")
        );
    }

    #[test]
    fn parses_proton_salkim_variants() {
        let raw = vec![GithubRelease {
            tag_name: "wineland-11.0-20261202".into(),
            name: None,
            published_at: Some("2026-12-02T00:00:00Z".into()),
            prerelease: false,
            draft: false,
            html_url: "https://example.com".into(),
            assets: vec![
                make_asset("proton-wineland-11.0-20261202-x86_64.tar.xz", 100),
                make_asset("proton-wineland-11.0-20261202-x86_64.sha512sum", 1),
                make_asset("proton-wineland-11.0-20261202-x86_64_v3.tar.xz", 101),
                make_asset("proton-wineland-11.0-20261202-x86_64_v3.sha512sum", 1),
                make_asset("proton-wineland-11.0-20261202-x86_64_wow64.tar.xz", 102),
                make_asset("proton-wineland-11.0-20261202-x86_64_wow64.sha512sum", 1),
            ],
        }];

        let parsed = parse_releases(RunnerSource::ProtonSalkim, raw, false);
        assert_eq!(parsed.len(), 1);
        let ids: Vec<&str> = parsed[0].variants.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, vec!["x86_64_wow64", "x86_64", "x86_64_v3"]);
        assert_eq!(parsed[0].variants[0].format, ArchiveFormat::TarXz);
    }

    #[test]
    fn parses_proton_cachyos_and_filters_prereleases() {
        let raw = vec![
            GithubRelease {
                tag_name: "cachyos-11.0-20261201-nightly".into(),
                name: None,
                published_at: None,
                prerelease: true,
                draft: false,
                html_url: String::new(),
                assets: vec![
                    make_asset("proton-cachyos-11.0-20261201-base-x86_64.tar.xz", 100),
                    make_asset("proton-cachyos-11.0-20261201-base-x86_64_v3-llvm.tar.xz", 101),
                ],
            },
            GithubRelease {
                tag_name: "cachyos-11.0-20261015-slr".into(),
                name: None,
                published_at: None,
                prerelease: false,
                draft: false,
                html_url: String::new(),
                assets: vec![
                    make_asset("proton-cachyos-11.0-20261015-slr-arm64.tar.xz", 99),
                    make_asset("proton-cachyos-11.0-20261015-slr-x86_64.tar.xz", 100),
                    make_asset("proton-cachyos-11.0-20261015-slr-x86_64_v3.tar.xz", 101),
                ],
            },
        ];

        let stable_only = parse_releases(RunnerSource::ProtonCachyos, raw.clone(), false);
        assert_eq!(stable_only.len(), 1);
        assert_eq!(stable_only[0].tag, "cachyos-11.0-20261015-slr");
        assert_eq!(stable_only[0].variants.len(), 2);

        let with_nightly = parse_releases(RunnerSource::ProtonCachyos, raw, true);
        assert_eq!(with_nightly.len(), 2);
        assert_eq!(with_nightly[0].variants[1].id, "x86_64_v3_llvm");
    }

    #[test]
    fn parses_wine_kron4ek_and_skips_proton_tags() {
        let raw = vec![
            GithubRelease {
                tag_name: "proton-11.0-3".into(),
                name: None,
                published_at: None,
                prerelease: false,
                draft: false,
                html_url: String::new(),
                assets: vec![make_asset("wine-proton-11.0-3-amd64-wow64.tar.xz", 100)],
            },
            GithubRelease {
                tag_name: "11.23".into(),
                name: None,
                published_at: None,
                prerelease: false,
                draft: false,
                html_url: String::new(),
                assets: vec![
                    make_asset("sha256sums.txt", 10),
                    make_asset("wine-11.23-amd64.tar.xz", 100),
                    make_asset("wine-11.23-amd64-wow64.tar.xz", 101),
                    make_asset("wine-11.23-staging-amd64-wow64.tar.xz", 102),
                ],
            },
        ];

        let parsed = parse_releases(RunnerSource::WineKron4ek, raw, false);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].tag, "11.23");
        let ids: Vec<&str> = parsed[0].variants.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, vec!["wow64", "amd64"]);
        assert_eq!(
            parsed[0].variants[0].checksum_kind,
            Some(ChecksumKind::Sha256Manifest)
        );
    }

    #[test]
    fn checksum_parsers_work() {
        let sha512 = format!("{}  GE-Proton11-16-x86_64.tar.gz\n", "a".repeat(128));
        assert_eq!(
            parse_sha512_sum(&sha512, "GE-Proton11-16-x86_64.tar.gz").as_deref(),
            Some("a".repeat(128).as_str())
        );

        let manifest = format!(
            "{}  wine-11.23-amd64.tar.xz\n{}  wine-11.23-amd64-wow64.tar.xz\n",
            "b".repeat(64),
            "c".repeat(64)
        );
        assert_eq!(
            parse_sha256_manifest(&manifest, "wine-11.23-amd64-wow64.tar.xz").as_deref(),
            Some("c".repeat(64).as_str())
        );
    }

    #[test]
    fn natural_sorting_orders_versions_correctly() {
        let mut names = vec!["GE-Proton9-27", "GE-Proton11-4", "GE-Proton11-16"];
        names.sort_by(|a, b| natural_sort_key(b).cmp(&natural_sort_key(a)));
        assert_eq!(
            names,
            vec!["GE-Proton11-16", "GE-Proton11-4", "GE-Proton9-27"]
        );
    }

    #[test]
    fn validates_runner_directories_and_rejects_path_traversal() {
        assert!(validate_tar_entry_path(Path::new("runner-1/bin/wine")).is_ok());
        assert!(validate_tar_entry_path(Path::new("../escape")).is_err());
        assert!(validate_tar_entry_path(Path::new("/etc/passwd")).is_err());

        let base = std::env::temp_dir().join(format!("tadoku-runner-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(base.join("wine-test/bin")).unwrap();
        File::create(base.join("wine-test/bin/wine")).unwrap();
        assert!(is_runner_valid(&base.join("wine-test")));

        fs::create_dir_all(base.join("proton-test")).unwrap();
        File::create(base.join("proton-test/proton")).unwrap();
        assert!(is_runner_valid(&base.join("proton-test")));
        assert!(!is_runner_valid(&base.join("nonexistent")));

        // Verify tar.gz extraction creates valid top-level folder
        let tar_gz_path = base.join("sample.tar.gz");
        {
            let gz_file = File::create(&tar_gz_path).unwrap();
            let enc = flate2::write::GzEncoder::new(gz_file, flate2::Compression::default());
            let mut builder = Builder::new(enc);
            let mut header = tar::Header::new_gnu();
            header.set_size(2);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, "sample-runner/bin/wine", &b"hi"[..])
                .unwrap();
            builder.finish().unwrap();
        }

        let out_dir = base.join("out");
        let top = extract_archive_safely(
            &tar_gz_path,
            &out_dir,
            ArchiveFormat::TarGz,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(top, "sample-runner");
        assert!(is_runner_valid(&out_dir.join("sample-runner")));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_runner_download_specs_for_all_sources() {
        assert_eq!(
            parse_runner_download_spec("GE-Proton10-34", RunnerKind::Proton, None),
            Some(RunnerDownloadSpec {
                source: RunnerSource::ProtonGe,
                tag: "GE-Proton10-34".into(),
                variant_id: "x86_64".into(),
            })
        );

        assert_eq!(
            parse_runner_download_spec("wine-10.4-amd64-wow64", RunnerKind::Wine, None),
            Some(RunnerDownloadSpec {
                source: RunnerSource::WineKron4ek,
                tag: "10.4".into(),
                variant_id: "wow64".into(),
            })
        );

        assert_eq!(
            parse_runner_download_spec("wine-10.4-staging-amd64", RunnerKind::Wine, None),
            Some(RunnerDownloadSpec {
                source: RunnerSource::WineKron4ek,
                tag: "10.4-staging".into(),
                variant_id: "amd64".into(),
            })
        );

        assert_eq!(
            parse_runner_download_spec(
                "proton-cachyos-10.0-20260207-slr-x86_64_v3-llvm",
                RunnerKind::Proton,
                None
            ),
            Some(RunnerDownloadSpec {
                source: RunnerSource::ProtonCachyos,
                tag: "cachyos-10.0-20260207-slr".into(),
                variant_id: "x86_64_v3_llvm".into(),
            })
        );

        assert_eq!(
            parse_runner_download_spec(
                "proton-wineland-11.0-20261202-x86_64_wow64",
                RunnerKind::Proton,
                None
            ),
            Some(RunnerDownloadSpec {
                source: RunnerSource::ProtonSalkim,
                tag: "proton-wineland-11.0-20261202".into(),
                variant_id: "x86_64_wow64".into(),
            })
        );
    }
}
