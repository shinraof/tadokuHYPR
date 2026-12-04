use crate::prelude::{Fetchable, Result};
use crate::services::gdrive::{self, RemoteDriveFile};
use crate::services::state::ManagedState;
use crate::services::stores::games::{
    Game, GameSavedataConfig, GamesStore, LaunchTarget, SavedataFileGroup, SavedataFolder,
    SavedataMode,
};
use crate::services::stores::prefixes::{now_timestamp, PrefixesStore};
use anyhow::{anyhow, Context};
use futures_util::stream::{self, StreamExt};
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};

pub const SYNC_LOCATION_METADATA_FILENAME: &str = ".lvnm_savedata_location.json";
pub const SECONDARY_SOURCE_FOLDER: &str = ".lvnm_sources";
pub const DELETION_SAFETY_THRESHOLD: f64 = 0.7;
pub const MTIME_TOLERANCE_SECS: f64 = 1.0;

const SAVEDATA_FOLDER_NAMES: &[&str] = &["savedata", "userdata", "save", "saves"];
const SAVEDATA_SEARCH_MAX_DEPTH: usize = 4;

const KNOWN_FOLDER_PARTS: &[(&str, &[&str])] = &[
    ("saved_games", &["Saved Games"]),
    ("documents", &["Documents"]),
    ("roaming_app_data", &["AppData", "Roaming"]),
    ("local_app_data_low", &["AppData", "LocalLow"]),
    ("local_app_data", &["AppData", "Local"]),
];

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConflictResolution {
    #[default]
    Defer,
    PreferLocal,
    PreferRemote,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SyncConflict {
    pub rel_path: String,
    pub local_mtime: f64,
    pub remote_mtime: f64,
}

#[derive(Serialize, Debug, Clone)]
pub struct SavedataSyncResult {
    pub game_id: String,
    pub uploaded: Vec<String>,
    pub downloaded: Vec<String>,
    pub deleted_local: Vec<String>,
    pub deleted_remote: Vec<String>,
    pub skipped: Vec<String>,
    pub deferred_conflicts: Vec<SyncConflict>,
    pub restored_savedata_config: Option<GameSavedataConfig>,
    pub synced_at: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct DetectedSavedataCandidate {
    pub path: String,
    pub reason: String,
    pub score: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PortableLocationRef {
    Install {
        rel_path: String,
    },
    WindowsUserFolder {
        folder: String,
        rel_path: String,
    },
    Prefix {
        rel_path: String,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PortableLocationSource {
    pub source_id: String,
    pub location: PortableLocationRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PortableLocationFile {
    pub version: u32,
    pub mode: SavedataMode,
    pub sources: Vec<PortableLocationSource>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
struct GsyncMetadataFile {
    manifests: HashMap<String, HashMap<String, f64>>,
    location_references: HashMap<String, PortableLocationFile>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UploadItem {
    pub rel_path: String,
    pub existing_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DownloadItem {
    pub rel_path: String,
    pub file_id: String,
    pub remote_mtime: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteDeleteItem {
    pub rel_path: String,
    pub file_id: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct SyncPlan {
    pub uploads: Vec<UploadItem>,
    pub downloads: Vec<DownloadItem>,
    pub delete_local: Vec<String>,
    pub delete_remote: Vec<RemoteDeleteItem>,
    pub skipped: Vec<String>,
    pub deferred_conflicts: Vec<SyncConflict>,
}

pub fn portable_rel_string(raw: &str) -> String {
    raw.replace('\\', "/").trim_matches('/').to_string()
}

pub fn safe_relative_path(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return None;
    }

    let mut out = PathBuf::new();
    for (idx, part) in trimmed.split('/').enumerate() {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains('\0') {
            return None;
        }
        if idx == 0 && part.len() >= 2 && part.as_bytes()[1] == b':' {
            return None;
        }
        out.push(part);
    }

    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

fn normalized_source_id(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "primary"
    } else {
        trimmed
    }
}

pub fn cloud_path_for(source_id: &str, rel_posix: &str) -> String {
    let sid = normalized_source_id(source_id);
    let clean_rel = portable_rel_string(rel_posix);
    if sid == "primary" {
        clean_rel
    } else {
        format!("{}/{}/{}", SECONDARY_SOURCE_FOLDER, sid, clean_rel)
    }
}

fn source_relative_cloud_path<'a>(source_id: &str, cloud_path: &'a str) -> Option<&'a str> {
    let sid = normalized_source_id(source_id);
    if sid == "primary" {
        if cloud_path.starts_with(&format!("{}/", SECONDARY_SOURCE_FOLDER)) {
            None
        } else {
            Some(cloud_path)
        }
    } else {
        let prefix = format!("{}/{}/", SECONDARY_SOURCE_FOLDER, sid);
        cloud_path.strip_prefix(&prefix)
    }
}

#[derive(Debug, Clone)]
enum ActiveSource<'a> {
    Folder(&'a SavedataFolder),
    FileGroup(&'a SavedataFileGroup),
}

impl<'a> ActiveSource<'a> {
    fn source_id(&self) -> &str {
        match self {
            Self::Folder(f) => normalized_source_id(&f.source_id),
            Self::FileGroup(g) => normalized_source_id(&g.source_id),
        }
    }

    fn root(&self) -> &str {
        match self {
            Self::Folder(f) => f.path.trim(),
            Self::FileGroup(g) => g.root.trim(),
        }
    }

    fn is_managed_rel(&self, rel_path: &str) -> bool {
        let clean = portable_rel_string(rel_path);
        match self {
            Self::Folder(f) => !f
                .excluded
                .iter()
                .map(|e| portable_rel_string(e))
                .any(|e| e == clean),
            Self::FileGroup(g) => g
                .files
                .iter()
                .map(|p| portable_rel_string(p))
                .any(|p| p == clean),
        }
    }
}

fn active_sources(cfg: &GameSavedataConfig) -> Vec<ActiveSource<'_>> {
    match cfg.mode {
        SavedataMode::Folders => cfg.folders.iter().map(ActiveSource::Folder).collect(),
        SavedataMode::Files => cfg
            .file_groups
            .iter()
            .map(ActiveSource::FileGroup)
            .collect(),
    }
}

pub fn has_configured_savedata(cfg: &GameSavedataConfig) -> bool {
    active_sources(cfg).iter().any(|s| match s {
        ActiveSource::Folder(f) => !f.path.trim().is_empty(),
        ActiveSource::FileGroup(g) => !g.root.trim().is_empty() && !g.files.is_empty(),
    })
}

fn local_target_for_cloud_path(cfg: &GameSavedataConfig, cloud_path: &str) -> Option<PathBuf> {
    for source in active_sources(cfg) {
        let Some(rel_path) = source_relative_cloud_path(source.source_id(), cloud_path) else {
            continue;
        };
        if !source.is_managed_rel(rel_path) {
            continue;
        }
        let root_str = source.root();
        if root_str.is_empty() {
            continue;
        }
        let safe_rel = safe_relative_path(rel_path)?;
        return Some(Path::new(root_str).join(safe_rel));
    }
    None
}

pub fn collect_managed_files(cfg: &GameSavedataConfig) -> Result<HashMap<String, PathBuf>> {
    let sources = active_sources(cfg);
    let mut seen_ids = HashSet::new();
    for s in &sources {
        let sid = s.source_id();
        if !seen_ids.insert(sid.to_string()) {
            anyhow::bail!("Duplicate savedata source_id '{}'; source IDs must be unique.", sid);
        }
    }

    let mut managed = HashMap::new();
    for source in sources {
        let root_str = source.root();
        if root_str.is_empty() {
            continue;
        }
        let root_path = Path::new(root_str);
        if !root_path.is_dir() {
            continue;
        }
        let canon_root = fs::canonicalize(root_path).unwrap_or_else(|_| root_path.to_path_buf());

        let candidates: Vec<(String, PathBuf)> = match source {
            ActiveSource::Folder(_) => {
                let mut files = Vec::new();
                collect_files_recursive(root_path, root_path, &mut files);
                files
            }
            ActiveSource::FileGroup(group) => group
                .files
                .iter()
                .filter_map(|rel| {
                    let safe_rel = safe_relative_path(rel)?;
                    let full = root_path.join(&safe_rel);
                    Some((portable_rel_string(rel), full))
                })
                .collect(),
        };

        for (rel_posix, full_path) in candidates {
            if !source.is_managed_rel(&rel_posix) || !full_path.is_file() {
                continue;
            }
            let Ok(canon_file) = fs::canonicalize(&full_path) else {
                continue;
            };
            if !canon_file.starts_with(&canon_root) {
                warn!(
                    "Skipping savedata file outside its configured root: {}",
                    full_path.display()
                );
                continue;
            }
            let cloud_key = cloud_path_for(source.source_id(), &rel_posix);
            managed.insert(cloud_key, full_path);
        }
    }

    Ok(managed)
}

fn collect_files_recursive(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_files_recursive(root, &path, out);
        } else if file_type.is_file() {
            if let Ok(rel) = path.relative_from(root) {
                out.push((rel, path));
            }
        }
    }
}

trait PathRelExt {
    fn relative_from(&self, base: &Path) -> std::result::Result<String, ()>;
}

impl PathRelExt for Path {
    fn relative_from(&self, base: &Path) -> std::result::Result<String, ()> {
        let rel = self.strip_prefix(base).map_err(|_| ())?;
        let parts: Vec<&str> = rel
            .components()
            .filter_map(|c| c.as_os_str().to_str())
            .collect();
        Ok(parts.join("/"))
    }
}

fn windows_known_folders_on_host() -> Vec<(&'static str, PathBuf)> {
    let mut out = Vec::new();
    if let Some(home) = dirs::home_dir() {
        out.push(("saved_games", home.join("Saved Games")));
        out.push(("local_app_data_low", home.join("AppData").join("LocalLow")));
    }
    if let Some(docs) = dirs::document_dir() {
        out.push(("documents", docs));
    }
    if let Some(roaming) = dirs::data_dir() {
        out.push(("roaming_app_data", roaming));
    }
    if let Some(local) = dirs::data_local_dir() {
        out.push(("local_app_data", local));
    }
    out
}

fn prefix_user_dirs(prefix_path: &Path) -> Vec<PathBuf> {
    let users_root = prefix_path.join("drive_c").join("users");
    let Ok(entries) = fs::read_dir(&users_root) else {
        return Vec::new();
    };

    let mut preferred = Vec::new();
    let mut others = Vec::new();
    let current_user = std::env::var("USER").ok();

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("Public") {
            continue;
        }
        if name == "steamuser" || current_user.as_deref() == Some(name.as_str()) {
            preferred.push(path);
        } else {
            others.push(path);
        }
    }

    preferred.extend(others);
    preferred
}

fn prefix_savedata_search_roots(prefix_path: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for user_dir in prefix_user_dirs(prefix_path) {
        for &(_, parts) in KNOWN_FOLDER_PARTS {
            let mut candidate = user_dir.clone();
            for p in parts {
                candidate.push(p);
            }
            if candidate.is_dir() {
                roots.push(candidate);
            }
        }
    }
    roots
}

fn is_fuzzy_name_match(folder_name_lower: &str, targets_lower: &HashSet<String>) -> bool {
    if folder_name_lower.len() < 4 {
        return false;
    }
    for target in targets_lower {
        if target.len() < 4 {
            continue;
        }
        if target.contains(folder_name_lower) || folder_name_lower.contains(target.as_str()) {
            return true;
        }
    }
    false
}

fn search_dir_candidates(
    base_dir: &Path,
    targets_lower: &HashSet<String>,
    out: &mut HashMap<String, DetectedSavedataCandidate>,
) {
    let mut stack: Vec<(PathBuf, usize)> = vec![(base_dir.to_path_buf(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        if depth >= SAVEDATA_SEARCH_MAX_DEPTH {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let next_depth = depth + 1;

            let score = if targets_lower.contains(&name_lower) {
                Some((80 + (next_depth as u32).min(10), "Exact game name match in save root"))
            } else if is_fuzzy_name_match(&name_lower, targets_lower) {
                Some((45 + (next_depth as u32).min(10), "Partial game name match in save root"))
            } else {
                None
            };

            if let Some((s, reason)) = score {
                let path_str = path.to_string_lossy().into_owned();
                let replace = out
                    .get(&path_str)
                    .map(|prev| s > prev.score)
                    .unwrap_or(true);
                if replace {
                    out.insert(
                        path_str.clone(),
                        DetectedSavedataCandidate {
                            path: path_str,
                            reason: reason.to_string(),
                            score: s,
                        },
                    );
                }
            }

            if next_depth < SAVEDATA_SEARCH_MAX_DEPTH {
                stack.push((path, next_depth));
            }
        }
    }
}

pub fn auto_detect_savedata_candidates(
    game: &Game,
    prefix_path: Option<&Path>,
) -> Vec<DetectedSavedataCandidate> {
    let mut candidates: HashMap<String, DetectedSavedataCandidate> = HashMap::new();

    if !game.exe_file_path.trim().is_empty() {
        let exe_path = Path::new(game.exe_file_path.trim());
        if let Some(install_dir) = exe_path.parent() {
            if let Ok(entries) = fs::read_dir(install_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_dir() {
                        continue;
                    }
                    let name_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if SAVEDATA_FOLDER_NAMES.contains(&name_lower.as_str()) {
                        let s = p.to_string_lossy().into_owned();
                        candidates.insert(
                            s.clone(),
                            DetectedSavedataCandidate {
                                path: s,
                                reason: String::from("Savedata directory next to game executable"),
                                score: 100,
                            },
                        );
                    }
                }
            }
        }
    }

    let mut targets_lower = HashSet::new();
    let title_lower = game.title.trim().to_ascii_lowercase();
    if !title_lower.is_empty() {
        targets_lower.insert(title_lower);
    }
    if let Fetchable::Available(ref alt) = game.alt_title {
        let alt_lower = alt.trim().to_ascii_lowercase();
        if !alt_lower.is_empty() {
            targets_lower.insert(alt_lower);
        }
    }
    if let Some(stem) = Path::new(game.exe_file_path.trim())
        .file_stem()
        .and_then(|s| s.to_str())
    {
        let stem_lower = stem.trim().to_ascii_lowercase();
        if !stem_lower.is_empty() {
            targets_lower.insert(stem_lower);
        }
    }

    if !targets_lower.is_empty() {
        let mut search_roots = Vec::new();
        if let Some(prefix_dir) = prefix_path {
            search_roots.extend(prefix_savedata_search_roots(prefix_dir));
        }
        if cfg!(windows) || prefix_path.is_none() {
            for (_, root) in windows_known_folders_on_host() {
                if root.is_dir() {
                    search_roots.push(root);
                }
            }
        }

        for root in search_roots {
            search_dir_candidates(&root, &targets_lower, &mut candidates);
        }
    }

    let mut list: Vec<DetectedSavedataCandidate> = candidates.into_values().collect();
    list.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
    list
}

fn known_folder_ref_from_prefix_rel(rel: &str) -> Option<PortableLocationRef> {
    let parts: Vec<&str> = rel
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    // drive_c/users/<username>/<known_folder_parts...>/<subpath...>
    if parts.len() < 4
        || !parts[0].eq_ignore_ascii_case("drive_c")
        || !parts[1].eq_ignore_ascii_case("users")
    {
        return None;
    }

    let after_user = &parts[3..];
    for &(folder_id, folder_parts) in KNOWN_FOLDER_PARTS {
        if after_user.len() >= folder_parts.len()
            && after_user[..folder_parts.len()]
                .iter()
                .zip(folder_parts.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            let rest = after_user[folder_parts.len()..].join("/");
            return Some(PortableLocationRef::WindowsUserFolder {
                folder: folder_id.to_string(),
                rel_path: rest,
            });
        }
    }

    None
}

fn compute_portable_path_ref(
    game: &Game,
    prefix_path: Option<&Path>,
    raw_path: &str,
) -> Option<PortableLocationRef> {
    let src = fs::canonicalize(raw_path).unwrap_or_else(|_| PathBuf::from(raw_path.trim()));

    if !game.exe_file_path.trim().is_empty() {
        if let Some(install_dir) = Path::new(game.exe_file_path.trim()).parent() {
            let canon_install =
                fs::canonicalize(install_dir).unwrap_or_else(|_| install_dir.to_path_buf());
            if let Ok(rel) = src.relative_from(&canon_install) {
                return Some(PortableLocationRef::Install { rel_path: rel });
            }
        }
    }

    if let Some(prefix_dir) = prefix_path {
        let canon_prefix =
            fs::canonicalize(prefix_dir).unwrap_or_else(|_| prefix_dir.to_path_buf());
        if let Ok(rel) = src.relative_from(&canon_prefix) {
            if let Some(known) = known_folder_ref_from_prefix_rel(&rel) {
                return Some(known);
            }
            return Some(PortableLocationRef::Prefix { rel_path: rel });
        }
    }

    for (folder_id, host_path) in windows_known_folders_on_host() {
        let canon_host = fs::canonicalize(&host_path).unwrap_or(host_path);
        if let Ok(rel) = src.relative_from(&canon_host) {
            return Some(PortableLocationRef::WindowsUserFolder {
                folder: folder_id.to_string(),
                rel_path: rel,
            });
        }
    }

    None
}

pub fn compute_portable_location_reference(
    game: &Game,
    prefix_path: Option<&Path>,
) -> Option<PortableLocationFile> {
    let sources = active_sources(&game.savedata);
    let mut portable_sources = Vec::new();

    for src in sources {
        let root = src.root();
        if root.is_empty() {
            continue;
        }
        let location = compute_portable_path_ref(game, prefix_path, root)?;
        let (excluded, files) = match src {
            ActiveSource::Folder(f) => (f.excluded.clone(), Vec::new()),
            ActiveSource::FileGroup(g) => (Vec::new(), g.files.clone()),
        };
        portable_sources.push(PortableLocationSource {
            source_id: src.source_id().to_string(),
            location,
            excluded,
            files,
        });
    }

    if portable_sources.is_empty() {
        None
    } else {
        Some(PortableLocationFile {
            version: 2,
            mode: game.savedata.mode,
            sources: portable_sources,
        })
    }
}

fn known_folder_parts_by_id(folder_id: &str) -> Option<&'static [&'static str]> {
    KNOWN_FOLDER_PARTS
        .iter()
        .find(|&&(id, _)| id == folder_id)
        .map(|&(_, parts)| parts)
}

fn resolve_portable_path_ref(
    loc: &PortableLocationRef,
    game: &Game,
    prefix_path: Option<&Path>,
) -> Option<PathBuf> {
    match loc {
        PortableLocationRef::Install { rel_path } => {
            let exe = game.exe_file_path.trim();
            if exe.is_empty() {
                return None;
            }
            let install_dir = Path::new(exe).parent()?;
            if portable_rel_string(rel_path).is_empty() {
                Some(install_dir.to_path_buf())
            } else {
                let safe = safe_relative_path(rel_path)?;
                Some(install_dir.join(safe))
            }
        }
        PortableLocationRef::Prefix { rel_path } => {
            let prefix_dir = prefix_path?;
            if portable_rel_string(rel_path).is_empty() {
                Some(prefix_dir.to_path_buf())
            } else {
                let safe = safe_relative_path(rel_path)?;
                let posix = portable_rel_string(&safe.to_string_lossy());
                let parts: Vec<&str> = posix.split('/').filter(|s| !s.is_empty()).collect();
                if parts.len() >= 3
                    && parts[0].eq_ignore_ascii_case("drive_c")
                    && parts[1].eq_ignore_ascii_case("users")
                {
                    let user_dir = prefix_user_dirs(prefix_dir)
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| prefix_dir.join("drive_c").join("users").join("steamuser"));
                    let mut out = user_dir;
                    for seg in &parts[3..] {
                        out.push(seg);
                    }
                    Some(out)
                } else {
                    Some(prefix_dir.join(safe))
                }
            }
        }
        PortableLocationRef::WindowsUserFolder { folder, rel_path } => {
            let parts = known_folder_parts_by_id(folder)?;
            let base = if cfg!(windows) || prefix_path.is_none() {
                windows_known_folders_on_host()
                    .into_iter()
                    .find(|(id, _)| id == folder)
                    .map(|(_, p)| p)?
            } else {
                let prefix_dir = prefix_path?;
                let user_dir = prefix_user_dirs(prefix_dir)
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| prefix_dir.join("drive_c").join("users").join("steamuser"));
                let mut b = user_dir;
                for p in parts {
                    b.push(p);
                }
                b
            };

            if portable_rel_string(rel_path).is_empty() {
                Some(base)
            } else {
                let safe = safe_relative_path(rel_path)?;
                Some(base.join(safe))
            }
        }
    }
}

pub fn resolve_portable_location_reference(
    loc_file: &PortableLocationFile,
    game: &Game,
    prefix_path: Option<&Path>,
) -> Option<GameSavedataConfig> {
    if loc_file.sources.is_empty() {
        return None;
    }

    let mut cfg = GameSavedataConfig {
        version: 1,
        mode: loc_file.mode,
        folders: Vec::new(),
        file_groups: Vec::new(),
        gdrive_enabled: game.savedata.gdrive_enabled,
        gdrive_folder_name: game.savedata.gdrive_folder_name.clone(),
    };

    for s in &loc_file.sources {
        let resolved_root = resolve_portable_path_ref(&s.location, game, prefix_path)?;
        let root_str = resolved_root.to_string_lossy().into_owned();
        match loc_file.mode {
            SavedataMode::Folders => {
                cfg.folders.push(SavedataFolder {
                    path: root_str,
                    excluded: s.excluded.clone(),
                    source_id: normalized_source_id(&s.source_id).to_string(),
                });
            }
            SavedataMode::Files => {
                cfg.file_groups.push(SavedataFileGroup {
                    root: root_str,
                    files: s.files.clone(),
                    source_id: normalized_source_id(&s.source_id).to_string(),
                });
            }
        }
    }

    Some(cfg)
}

pub fn check_deletion_safety(
    delete_count: usize,
    known_count: usize,
    direction: &str,
    game_title: &str,
) -> Result<()> {
    if known_count == 0 || delete_count == 0 {
        return Ok(());
    }
    let ratio = (delete_count as f64) / (known_count as f64);
    if ratio >= DELETION_SAFETY_THRESHOLD {
        anyhow::bail!(
            "Sync aborted for '{}': {}/{} previously-known files would be deleted {}. \
             This usually means the savedata path changed, the folder is empty/unmounted, \
             or files were moved outside a sync. Verify before retrying.",
            game_title,
            delete_count,
            known_count,
            direction
        );
    }
    Ok(())
}

pub fn plan_three_way_sync(
    game_title: &str,
    local_mtimes: &HashMap<String, f64>,
    remote_files: &HashMap<String, RemoteDriveFile>,
    manifest: &HashMap<String, f64>,
    conflict_resolution: ConflictResolution,
) -> Result<SyncPlan> {
    let mut all_paths: HashSet<String> = HashSet::new();
    all_paths.extend(local_mtimes.keys().cloned());
    all_paths.extend(remote_files.keys().cloned());
    all_paths.extend(manifest.keys().cloned());

    let mut sorted_paths: Vec<String> = all_paths.into_iter().collect();
    sorted_paths.sort();

    let mut plan = SyncPlan::default();

    for rel_path in sorted_paths {
        let local_mtime = local_mtimes.get(&rel_path).copied();
        let remote_meta = remote_files.get(&rel_path);
        let was_known = manifest.contains_key(&rel_path);

        match (local_mtime, remote_meta) {
            (Some(l_mtime), Some(r_meta)) => {
                let r_mtime = r_meta.modified_time_secs;
                if !was_known && l_mtime > r_mtime + MTIME_TOLERANCE_SECS {
                    match conflict_resolution {
                        ConflictResolution::PreferLocal => {
                            plan.uploads.push(UploadItem {
                                rel_path,
                                existing_id: Some(r_meta.id.clone()),
                            });
                        }
                        ConflictResolution::PreferRemote => {
                            plan.downloads.push(DownloadItem {
                                rel_path,
                                file_id: r_meta.id.clone(),
                                remote_mtime: r_mtime,
                            });
                        }
                        ConflictResolution::Defer => {
                            plan.deferred_conflicts.push(SyncConflict {
                                rel_path,
                                local_mtime: l_mtime,
                                remote_mtime: r_mtime,
                            });
                        }
                    }
                } else if l_mtime > r_mtime + MTIME_TOLERANCE_SECS {
                    plan.uploads.push(UploadItem {
                        rel_path,
                        existing_id: Some(r_meta.id.clone()),
                    });
                } else if r_mtime > l_mtime + MTIME_TOLERANCE_SECS {
                    plan.downloads.push(DownloadItem {
                        rel_path,
                        file_id: r_meta.id.clone(),
                        remote_mtime: r_mtime,
                    });
                } else {
                    plan.skipped.push(rel_path);
                }
            }
            (Some(_), None) => {
                if was_known {
                    plan.delete_local.push(rel_path);
                } else {
                    plan.uploads.push(UploadItem {
                        rel_path,
                        existing_id: None,
                    });
                }
            }
            (None, Some(r_meta)) => {
                if was_known {
                    plan.delete_remote.push(RemoteDeleteItem {
                        rel_path,
                        file_id: r_meta.id.clone(),
                    });
                } else {
                    plan.downloads.push(DownloadItem {
                        rel_path,
                        file_id: r_meta.id.clone(),
                        remote_mtime: r_meta.modified_time_secs,
                    });
                }
            }
            (None, None) => {
                // Present only in old manifest; missing on both sides -> drop cleanly.
            }
        }
    }

    check_deletion_safety(
        plan.delete_local.len(),
        manifest.len(),
        "locally",
        game_title,
    )?;
    check_deletion_safety(
        plan.delete_remote.len(),
        manifest.len(),
        "from Google Drive",
        game_title,
    )?;

    Ok(plan)
}

fn metadata_file_path(app_handle: &AppHandle) -> Result<PathBuf> {
    let base = app_handle
        .path()
        .app_local_data_dir()
        .context("Failed to resolve app_local_data_dir")?;
    Ok(base.join("gsync_metadata.json"))
}

fn load_gsync_metadata(app_handle: &AppHandle) -> GsyncMetadataFile {
    let Ok(path) = metadata_file_path(app_handle) else {
        return GsyncMetadataFile::default();
    };
    let Ok(content) = fs::read_to_string(&path) else {
        return GsyncMetadataFile::default();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

fn save_gsync_metadata(app_handle: &AppHandle, meta: &GsyncMetadataFile) -> Result<()> {
    let path = metadata_file_path(app_handle)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(meta)
        .context("Failed serializing gsync metadata")?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn reset_sync_manifest(app_handle: &AppHandle, game_id: &str) -> Result<()> {
    let mut meta = load_gsync_metadata(app_handle);
    let mut changed = false;
    if meta.manifests.remove(game_id).is_some() {
        changed = true;
    }
    if meta.location_references.remove(game_id).is_some() {
        changed = true;
    }
    if changed {
        save_gsync_metadata(app_handle, &meta)?;
        info!("Reset Google Drive sync manifest for game '{}'.", game_id);
    }
    Ok(())
}

pub fn savedata_selection_changed(prev: &GameSavedataConfig, next: &GameSavedataConfig) -> bool {
    prev.mode != next.mode
        || prev.folders != next.folders
        || prev.file_groups != next.file_groups
        || prev.gdrive_folder_name != next.gdrive_folder_name
}

fn resolve_game_prefix_path(app_handle: &AppHandle, game: &Game) -> Option<PathBuf> {
    if let LaunchTarget::Prefix(ref name) = game.launch_config.target {
        if let Ok(store) = PrefixesStore::new(app_handle) {
            if let Ok(Some(record)) = store.get(name) {
                if !record.path.trim().is_empty() {
                    return Some(PathBuf::from(record.path));
                }
            }
        }
    }
    None
}

fn collect_local_mtimes(files: &HashMap<String, PathBuf>) -> HashMap<String, f64> {
    let mut out = HashMap::new();
    for (rel, path) in files {
        if let Ok(meta) = fs::metadata(path) {
            if let Ok(mtime) = meta.modified() {
                out.insert(rel.clone(), gdrive::system_time_to_f64(mtime));
            }
        }
    }
    out
}

pub fn auto_detect_and_apply_savedata(
    app_handle: &AppHandle,
    game_id: &str,
) -> Result<Vec<DetectedSavedataCandidate>> {
    let games_store = GamesStore::new(app_handle)?;
    let game = games_store
        .get(game_id)
        .ok_or_else(|| anyhow!("Game '{}' not found.", game_id))?;
    let prefix_path = resolve_game_prefix_path(app_handle, &game);
    Ok(auto_detect_savedata_candidates(&game, prefix_path.as_deref()))
}

pub async fn sync_game_savedata(
    app_handle: &AppHandle,
    game_id: &str,
    conflict_resolution: ConflictResolution,
) -> Result<SavedataSyncResult> {
    let savedata_settings = {
        let managed = app_handle.state::<ManagedState>();
        let lock = managed.lock()?;
        lock.settings.savedata.clone()
    };

    if !savedata_settings.enabled {
        anyhow::bail!(
            "Cloud Savedata Sync is disabled. Enable it in Settings → Cloud Savedata Sync."
        );
    }

    let games_store = GamesStore::new(app_handle)?;
    let mut game = games_store
        .get(game_id)
        .ok_or_else(|| anyhow!("Game '{}' not found.", game_id))?;

    if !game.savedata.gdrive_enabled && !savedata_settings.sync_all_by_default {
        anyhow::bail!(
            "Google Drive sync is not enabled for '{}'. Enable it in the Savedata tab.",
            game.title
        );
    }

    let token = gdrive::get_access_token(app_handle).await?;
    let client = gdrive::build_http_client()?;
    let prefix_path = resolve_game_prefix_path(app_handle, &game);

    let remote_folder_name = game
        .savedata
        .gdrive_folder_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(game.title.trim())
        .to_string();

    let root_folder_id = gdrive::get_or_create_root_folder(app_handle, &client, &token).await?;
    let mut gsync_meta = load_gsync_metadata(app_handle);

    let (folder_id, mut remote_files, mut remote_folders, mut manifest) =
        match gdrive::find_folder(&client, &token, &remote_folder_name, Some(&root_folder_id)).await?
        {
            Some(existing_id) => {
                let (files, folders) =
                    gdrive::build_remote_tree(&client, &token, &existing_id).await?;
                let saved_manifest = gsync_meta
                    .manifests
                    .get(game_id)
                    .cloned()
                    .unwrap_or_default();
                (existing_id, files, folders, saved_manifest)
            }
            None => {
                let new_id =
                    gdrive::create_folder(&client, &token, &remote_folder_name, Some(&root_folder_id))
                        .await?;
                // Fresh remote folder -> empty manifest avoids accidental deletion of local files.
                (new_id, HashMap::new(), HashMap::new(), HashMap::new())
            }
        };

    let existing_location_meta = remote_files.remove(SYNC_LOCATION_METADATA_FILENAME);
    let was_configured_initially = has_configured_savedata(&game.savedata);
    let mut restored_savedata_config: Option<GameSavedataConfig> = None;

    if !was_configured_initially {
        if let Some(ref loc_meta) = existing_location_meta {
            if let Ok(bytes) = gdrive::download_file_bytes(&client, &token, &loc_meta.id).await {
                if let Ok(loc_file) = serde_json::from_slice::<PortableLocationFile>(&bytes) {
                    if let Some(restored) = resolve_portable_location_reference(
                        &loc_file,
                        &game,
                        prefix_path.as_deref(),
                    ) {
                        game.savedata = restored.clone();
                        restored_savedata_config = Some(restored.clone());
                        games_store.update_game(game_id, |g| {
                            g.savedata = restored;
                        })?;
                    }
                }
            }
        }

        if !has_configured_savedata(&game.savedata) && savedata_settings.auto_detect {
            let detected = auto_detect_savedata_candidates(&game, prefix_path.as_deref());
            if let Some(best) = detected.first() {
                info!(
                    "Auto-detected savedata folder for '{}': {}",
                    game.title, best.path
                );
                let mut cfg = game.savedata.clone();
                cfg.mode = SavedataMode::Folders;
                cfg.folders = vec![SavedataFolder {
                    path: best.path.clone(),
                    excluded: Vec::new(),
                    source_id: String::from("primary"),
                }];
                game.savedata = cfg.clone();
                restored_savedata_config = Some(cfg.clone());
                games_store.update_game(game_id, |g| {
                    g.savedata = cfg;
                })?;
            }
        }

        if !has_configured_savedata(&game.savedata) {
            anyhow::bail!(
                "No savedata path configured or detected for '{}'. Configure it in the game's Savedata tab.",
                game.title
            );
        }

        // Ensure newly restored directories exist on disk before downloading.
        for source in active_sources(&game.savedata) {
            let root = source.root();
            if !root.is_empty() {
                fs::create_dir_all(root)?;
            }
        }
    } else {
        for source in active_sources(&game.savedata) {
            let root = source.root();
            if !root.is_empty() && !Path::new(root).exists() {
                anyhow::bail!(
                    "Configured savedata path for '{}' does not exist: '{}'. \
                     If the game moved, update its Savedata config before syncing.",
                    game.title,
                    root
                );
            }
        }
    }

    let local_files_by_rel = collect_managed_files(&game.savedata)?;
    let local_mtimes = collect_local_mtimes(&local_files_by_rel);

    remote_files.retain(|rel, _| local_target_for_cloud_path(&game.savedata, rel).is_some());
    manifest.retain(|rel, _| local_target_for_cloud_path(&game.savedata, rel).is_some());

    let plan = plan_three_way_sync(
        &game.title,
        &local_mtimes,
        &remote_files,
        &manifest,
        conflict_resolution,
    )?;

    // Ensure remote subfolders sequentially before concurrent file uploads.
    let mut upload_jobs: Vec<(String, PathBuf, String, Option<String>)> = Vec::new();
    for item in &plan.uploads {
        let Some(local_path) = local_files_by_rel.get(&item.rel_path) else {
            continue;
        };
        let rel_dir = item
            .rel_path
            .rsplit_once('/')
            .map(|(dir, _)| dir)
            .unwrap_or("");
        let parent_id = if item.existing_id.is_some() {
            folder_id.clone()
        } else {
            gdrive::ensure_folder_path(&client, &token, &folder_id, rel_dir, &mut remote_folders)
                .await?
        };
        upload_jobs.push((
            item.rel_path.clone(),
            local_path.clone(),
            parent_id,
            item.existing_id.clone(),
        ));
    }

    let upload_results: Vec<Result<String>> = stream::iter(upload_jobs)
        .map(|(rel_path, local_path, parent_id, existing_id)| {
            let client = client.clone();
            let token = token.clone();
            async move {
                gdrive::upload_local_file(
                    &client,
                    &token,
                    &local_path,
                    &parent_id,
                    existing_id.as_deref(),
                )
                .await?;
                Ok(rel_path)
            }
        })
        .buffer_unordered(4)
        .collect()
        .await;

    let mut uploaded = Vec::new();
    for res in upload_results {
        uploaded.push(res?);
    }

    let mut download_jobs: Vec<(String, PathBuf, String, f64)> = Vec::new();
    for item in &plan.downloads {
        let Some(local_target) = local_target_for_cloud_path(&game.savedata, &item.rel_path) else {
            continue;
        };
        download_jobs.push((
            item.rel_path.clone(),
            local_target,
            item.file_id.clone(),
            item.remote_mtime,
        ));
    }

    let download_results: Vec<Result<String>> = stream::iter(download_jobs)
        .map(|(rel_path, local_target, file_id, remote_mtime)| {
            let client = client.clone();
            let token = token.clone();
            async move {
                gdrive::download_file_to_path(&client, &token, &file_id, &local_target, remote_mtime)
                    .await?;
                Ok(rel_path)
            }
        })
        .buffer_unordered(4)
        .collect()
        .await;

    let mut downloaded = Vec::new();
    for res in download_results {
        downloaded.push(res?);
    }

    let trash_results: Vec<Result<String>> = stream::iter(plan.delete_remote.clone())
        .map(|item| {
            let client = client.clone();
            let token = token.clone();
            async move {
                gdrive::trash_file(&client, &token, &item.file_id).await?;
                Ok(item.rel_path)
            }
        })
        .buffer_unordered(4)
        .collect()
        .await;

    let mut deleted_remote = Vec::new();
    for res in trash_results {
        deleted_remote.push(res?);
    }

    let mut deleted_local = Vec::new();
    for rel_path in &plan.delete_local {
        if let Some(local_path) = local_files_by_rel.get(rel_path) {
            match fs::remove_file(local_path) {
                Ok(()) => deleted_local.push(rel_path.clone()),
                Err(e) => warn!("Failed to remove local save '{}': {}", local_path.display(), e),
            }
        }
    }

    let deferred_set: HashSet<String> = plan
        .deferred_conflicts
        .iter()
        .map(|c| c.rel_path.clone())
        .collect();

    let updated_files = collect_managed_files(&game.savedata)?;
    let mut new_manifest = collect_local_mtimes(&updated_files);
    for deferred in &deferred_set {
        new_manifest.remove(deferred);
    }
    gsync_meta
        .manifests
        .insert(game_id.to_string(), new_manifest);

    if let Some(portable_ref) = compute_portable_location_reference(&game, prefix_path.as_deref()) {
        let should_upload = existing_location_meta.is_none()
            || gsync_meta.location_references.get(game_id) != Some(&portable_ref);
        if should_upload {
            let loc_bytes = serde_json::to_vec_pretty(&portable_ref)
                .context("Failed serializing portable savedata location")?;
            let now_rfc = gdrive::f64_to_rfc3339(gdrive::system_time_to_f64(
                std::time::SystemTime::now(),
            ));
            if let Err(e) = gdrive::upload_file_bytes(
                &client,
                &token,
                SYNC_LOCATION_METADATA_FILENAME,
                &folder_id,
                existing_location_meta.as_ref().map(|m| m.id.as_str()),
                &now_rfc,
                &loc_bytes,
            )
            .await
            {
                warn!(
                    "Failed uploading portable savedata location metadata for '{}': {}",
                    game.title, e
                );
            } else {
                gsync_meta
                    .location_references
                    .insert(game_id.to_string(), portable_ref);
            }
        }
    }

    save_gsync_metadata(app_handle, &gsync_meta)?;

    uploaded.sort();
    downloaded.sort();
    deleted_local.sort();
    deleted_remote.sort();

    info!(
        "Google Drive sync for '{}': {} uploaded, {} downloaded, {} deleted locally, {} deleted remotely, {} unchanged, {} conflicts",
        game.title,
        uploaded.len(),
        downloaded.len(),
        deleted_local.len(),
        deleted_remote.len(),
        plan.skipped.len(),
        plan.deferred_conflicts.len()
    );

    Ok(SavedataSyncResult {
        game_id: game_id.to_string(),
        uploaded,
        downloaded,
        deleted_local,
        deleted_remote,
        skipped: plan.skipped,
        deferred_conflicts: plan.deferred_conflicts,
        restored_savedata_config,
        synced_at: now_timestamp(),
    })
}

pub async fn maybe_run_post_exit_sync(app_handle: AppHandle, game_id: String) {
    let savedata_settings = {
        let managed = app_handle.state::<ManagedState>();
        let Ok(lock) = managed.lock() else {
            return;
        };
        lock.settings.savedata.clone()
    };

    if !savedata_settings.enabled || !gdrive::is_logged_in(&app_handle) {
        return;
    }

    let Ok(games_store) = GamesStore::new(&app_handle) else {
        return;
    };
    let Some(game) = games_store.get(&game_id) else {
        return;
    };

    if !game.savedata.gdrive_enabled && !savedata_settings.sync_all_by_default {
        return;
    }

    let title = game.title.clone();
    debug!("Starting post-exit Google Drive sync for '{}'", title);

    match sync_game_savedata(&app_handle, &game_id, ConflictResolution::Defer).await {
        Ok(result) => {
            let _ = app_handle.emit(
                "savedata_sync_finished",
                json!({
                    "game_id": game_id,
                    "title": title,
                    "result": result,
                    "error": Value_null(),
                }),
            );
        }
        Err(err) => {
            let msg = format!("{:#}", err);
            warn!("Post-exit Google Drive sync failed for '{}': {}", title, msg);
            let _ = app_handle.emit(
                "savedata_sync_finished",
                json!({
                    "game_id": game_id,
                    "title": title,
                    "result": Value_null(),
                    "error": msg,
                }),
            );
        }
    }
}

fn value_null() -> serde_json::Value {
    serde_json::Value::Null
}

#[allow(non_snake_case)]
#[inline]
fn Value_null() -> serde_json::Value {
    value_null()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn validates_safe_relative_paths() {
        assert_eq!(
            safe_relative_path(r"slot1\save01.dat").as_deref(),
            Some(Path::new("slot1/save01.dat"))
        );
        assert!(safe_relative_path("../escape").is_none());
        assert!(safe_relative_path("/etc/passwd").is_none());
        assert!(safe_relative_path(r"C:\Windows\System32").is_none());
        assert!(safe_relative_path("").is_none());
    }

    #[test]
    fn three_way_sync_plans_uploads_downloads_deletes_and_conflicts() {
        let remote = |id: &str, mtime: f64| RemoteDriveFile {
            id: id.to_string(),
            name: id.to_string(),
            modified_time_secs: mtime,
            size: 10,
        };

        let mut local = HashMap::new();
        local.insert("new_local.dat".into(), 200.0);
        local.insert("unchanged.dat".into(), 100.0);
        local.insert("newer_local.dat".into(), 150.0);
        local.insert("newer_remote.dat".into(), 100.0);
        local.insert("deleted_remotely.dat".into(), 100.0);
        local.insert("ambiguous_conflict.dat".into(), 200.0);

        let mut rem = HashMap::new();
        rem.insert("new_remote.dat".into(), remote("r1", 100.0));
        rem.insert("unchanged.dat".into(), remote("r2", 100.4));
        rem.insert("newer_local.dat".into(), remote("r3", 100.0));
        rem.insert("newer_remote.dat".into(), remote("r4", 150.0));
        rem.insert("deleted_locally.dat".into(), remote("r5", 100.0));
        rem.insert("ambiguous_conflict.dat".into(), remote("r6", 150.0));

        let mut manifest = HashMap::new();
        manifest.insert("unchanged.dat".into(), 100.0);
        manifest.insert("newer_local.dat".into(), 100.0);
        manifest.insert("newer_remote.dat".into(), 100.0);
        manifest.insert("deleted_remotely.dat".into(), 100.0);
        manifest.insert("deleted_locally.dat".into(), 100.0);
        // Notice: ambiguous_conflict.dat is NOT in manifest!

        let deferred =
            plan_three_way_sync("TestVN", &local, &rem, &manifest, ConflictResolution::Defer)
                .unwrap();

        assert!(deferred
            .uploads
            .iter()
            .any(|u| u.rel_path == "new_local.dat" && u.existing_id.is_none()));
        assert!(deferred
            .uploads
            .iter()
            .any(|u| u.rel_path == "newer_local.dat" && u.existing_id.as_deref() == Some("r3")));
        assert!(deferred
            .downloads
            .iter()
            .any(|d| d.rel_path == "new_remote.dat" && d.file_id == "r1"));
        assert!(deferred
            .downloads
            .iter()
            .any(|d| d.rel_path == "newer_remote.dat" && d.file_id == "r4"));
        assert_eq!(deferred.delete_local, vec!["deleted_remotely.dat"]);
        assert_eq!(deferred.delete_remote.len(), 1);
        assert_eq!(deferred.delete_remote[0].file_id, "r5");
        assert_eq!(deferred.skipped, vec!["unchanged.dat"]);
        assert_eq!(deferred.deferred_conflicts.len(), 1);
        assert_eq!(deferred.deferred_conflicts[0].rel_path, "ambiguous_conflict.dat");

        let prefer_local = plan_three_way_sync(
            "TestVN",
            &local,
            &rem,
            &manifest,
            ConflictResolution::PreferLocal,
        )
        .unwrap();
        assert!(prefer_local.deferred_conflicts.is_empty());
        assert!(prefer_local
            .uploads
            .iter()
            .any(|u| u.rel_path == "ambiguous_conflict.dat"));

        let prefer_remote = plan_three_way_sync(
            "TestVN",
            &local,
            &rem,
            &manifest,
            ConflictResolution::PreferRemote,
        )
        .unwrap();
        assert!(prefer_remote.deferred_conflicts.is_empty());
        assert!(prefer_remote
            .downloads
            .iter()
            .any(|d| d.rel_path == "ambiguous_conflict.dat"));
    }

    #[test]
    fn aborts_sync_on_mass_deletion_safeguard() {
        assert!(check_deletion_safety(0, 10, "locally", "Game").is_ok());
        assert!(check_deletion_safety(6, 10, "locally", "Game").is_ok());
        assert!(check_deletion_safety(7, 10, "locally", "Game").is_err());
        assert!(check_deletion_safety(10, 0, "from Google Drive", "Game").is_ok());
    }

    #[test]
    fn maps_and_resolves_portable_location_references() {
        let base = std::env::temp_dir().join(format!("tadoku-save-ref-{}", uuid::Uuid::new_v4()));
        let prefix1 = base.join("prefix1");
        let prefix2 = base.join("prefix2");
        let game_dir = base.join("game");
        let save_appdata = prefix1.join("drive_c/users/steamuser/AppData/Roaming/Key/SummerPockets");
        let save_install = game_dir.join("savedata");

        fs::create_dir_all(&save_appdata).unwrap();
        fs::create_dir_all(&save_install).unwrap();
        fs::create_dir_all(prefix2.join("drive_c/users/alice/AppData/Roaming")).unwrap();
        File::create(game_dir.join("SiglusEngine.exe")).unwrap();

        let game = Game {
            title: "Summer Pockets".into(),
            exe_file_path: game_dir.join("SiglusEngine.exe").to_string_lossy().into(),
            savedata: GameSavedataConfig {
                version: 1,
                mode: SavedataMode::Folders,
                folders: vec![
                    SavedataFolder {
                        path: save_appdata.to_string_lossy().into(),
                        excluded: vec![],
                        source_id: "primary".into(),
                    },
                    SavedataFolder {
                        path: save_install.to_string_lossy().into(),
                        excluded: vec!["thumb.bin".into()],
                        source_id: "cfg".into(),
                    },
                ],
                file_groups: vec![],
                gdrive_enabled: true,
                gdrive_folder_name: None,
            },
            ..Game::default()
        };

        let portable = compute_portable_location_reference(&game, Some(&prefix1)).unwrap();
        assert_eq!(portable.sources.len(), 2);
        assert_eq!(
            portable.sources[0].location,
            PortableLocationRef::WindowsUserFolder {
                folder: "roaming_app_data".into(),
                rel_path: "Key/SummerPockets".into(),
            }
        );
        assert_eq!(
            portable.sources[1].location,
            PortableLocationRef::Install {
                rel_path: "savedata".into(),
            }
        );

        let restored = resolve_portable_location_reference(&portable, &game, Some(&prefix2)).unwrap();
        assert_eq!(restored.folders.len(), 2);
        assert_eq!(
            PathBuf::from(&restored.folders[0].path),
            prefix2.join("drive_c/users/alice/AppData/Roaming/Key/SummerPockets")
        );
        assert_eq!(PathBuf::from(&restored.folders[1].path), save_install);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn auto_detects_savedata_in_install_and_prefix() {
        let base = std::env::temp_dir().join(format!("tadoku-autodetect-{}", uuid::Uuid::new_v4()));
        let prefix = base.join("prefix");
        let game_dir = base.join("game");
        let roaming_save = prefix.join("drive_c/users/steamuser/AppData/Roaming/Yuzusoft/SenrenBanka");
        let local_save = game_dir.join("savedata");

        fs::create_dir_all(&roaming_save).unwrap();
        fs::create_dir_all(&local_save).unwrap();
        File::create(game_dir.join("SenrenBanka.exe")).unwrap();

        let game = Game {
            title: "SenrenBanka".into(),
            exe_file_path: game_dir.join("SenrenBanka.exe").to_string_lossy().into(),
            ..Game::default()
        };

        let detected = auto_detect_savedata_candidates(&game, Some(&prefix));
        assert!(detected.len() >= 2);
        assert_eq!(detected[0].score, 100);
        assert_eq!(PathBuf::from(&detected[0].path), local_save);
        assert!(detected.iter().any(|d| PathBuf::from(&d.path) == roaming_save));

        let _ = fs::remove_dir_all(&base);
    }
}
