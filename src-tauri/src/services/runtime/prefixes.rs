use crate::prelude::Result;
use crate::services::runtime::runners::{self, RunnerKind};
use crate::services::runtime::tasks::{run_cancellable_command, TaskEmitter};
use crate::services::runtime::{
    clean_env, codecs, command_available_on_path, winetricks, ResolvedRuntimePaths,
};
use crate::services::stores::games::{GamesStore, LaunchTarget};
use crate::services::stores::prefixes::{
    now_timestamp, validate_prefix_name, PrefixArch, PrefixRecord, PrefixesStore,
};
use anyhow::{anyhow, Context};
use flate2::read::GzDecoder;
use log::{info, warn};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tar::Archive;
use tauri::AppHandle;
use tauri_plugin_http::reqwest;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

const DXVK_LATEST_API: &str = "https://api.github.com/repos/doitsujin/dxvk/releases/latest";
const USER_AGENT: &str = "tadokuHYPR/1.12.0";

#[derive(Serialize, Debug, Clone)]
pub struct PrefixView {
    #[serde(flatten)]
    pub record: PrefixRecord,
    pub exists_on_disk: bool,
    pub runner_name: String,
    pub runner_valid: bool,
    pub used_by_games: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreatePrefixRequest {
    pub name: String,
    pub runner_path: String,
    #[serde(default)]
    pub arch: PrefixArch,
    #[serde(default)]
    pub codecs: Vec<String>,
    #[serde(default)]
    pub winetricks: Vec<String>,
    #[serde(default)]
    pub link_fonts: bool,
    #[serde(default)]
    pub dpi_scaled: bool,
    #[serde(default)]
    pub wayland_driver: bool,
    #[serde(default)]
    pub install_dxvk: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct EditPrefixRequest {
    pub name: String,
    pub runner_path: Option<String>,
    #[serde(default)]
    pub add_codecs: Vec<String>,
    #[serde(default)]
    pub add_winetricks: Vec<String>,
    pub link_fonts: Option<bool>,
    pub dpi_scaled: Option<bool>,
    pub wayland_driver: Option<bool>,
    pub install_dxvk: Option<bool>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum PrefixUtility {
    Winecfg,
    Regedit,
    Taskmgr,
    CustomExe(String),
}

pub fn detect_runner_kind_from_path(runner_path: &Path) -> RunnerKind {
    if runner_path.join("proton").exists() || runner_path.join("files").join("bin").join("wine").exists()
    {
        RunnerKind::Proton
    } else {
        RunnerKind::Wine
    }
}

pub fn resolve_wine_bin(runner_path: &Path, kind: RunnerKind) -> PathBuf {
    match kind {
        RunnerKind::Proton => {
            let files_wine = runner_path.join("files").join("bin").join("wine");
            if files_wine.exists() {
                files_wine
            } else {
                runner_path.join("bin").join("wine")
            }
        }
        RunnerKind::Wine => runner_path.join("bin").join("wine"),
    }
}

pub fn build_prefix_env(
    record: &PrefixRecord,
) -> Result<(HashMap<String, String>, Vec<String>, PathBuf)> {
    let runner_path = PathBuf::from(&record.runner_path);
    if !runners::is_runner_valid(&runner_path) {
        anyhow::bail!(
            "Runner '{}' for prefix '{}' is missing or invalid.",
            record.runner_path,
            record.name
        );
    }

    let mut env = clean_env();
    env.insert("WINEPREFIX".into(), record.path.clone());

    let wine_bin = resolve_wine_bin(&runner_path, record.runner_type);
    env.insert("WINE".into(), wine_bin.to_string_lossy().into_owned());

    let runner_cmd = match record.runner_type {
        RunnerKind::Proton => {
            env.insert("PROTONPATH".into(), record.runner_path.clone());
            env.insert("GAMEID".into(), "umu-default".into());
            env.insert("STORE".into(), "none".into());
            vec!["umu-run".to_string()]
        }
        RunnerKind::Wine => {
            if let Some(bin_dir) = wine_bin.parent() {
                let prev_path = env.get("PATH").cloned().unwrap_or_default();
                let new_path = if prev_path.is_empty() {
                    bin_dir.to_string_lossy().into_owned()
                } else {
                    format!("{}:{}", bin_dir.display(), prev_path)
                };
                env.insert("PATH".into(), new_path);
            }
            if record.arch == PrefixArch::Win32 {
                env.insert("WINEARCH".into(), "win32".into());
            }
            vec![wine_bin.to_string_lossy().into_owned()]
        }
    };

    Ok((env, runner_cmd, wine_bin))
}

fn build_prefix_view(
    record: PrefixRecord,
    games_by_prefix: &HashMap<String, Vec<String>>,
) -> PrefixView {
    let prefix_dir = Path::new(&record.path);
    let exists_on_disk = prefix_dir.join("drive_c").is_dir() || prefix_dir.is_dir();
    let runner_path = Path::new(&record.runner_path);
    let runner_name = runner_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&record.runner_path)
        .to_string();
    let runner_valid = runners::is_runner_valid(runner_path);
    let used_by_games = games_by_prefix
        .get(&record.name)
        .cloned()
        .unwrap_or_default();

    PrefixView {
        record,
        exists_on_disk,
        runner_name,
        runner_valid,
        used_by_games,
    }
}

pub fn list_prefixes(app_handle: &AppHandle) -> Result<Vec<PrefixView>> {
    let store = PrefixesStore::new(app_handle)?;
    let records = store.get_all()?;

    let mut games_by_prefix: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(games_store) = GamesStore::new(app_handle) {
        if let Ok(games) = games_store.get_all() {
            for game in games.values() {
                if let LaunchTarget::Prefix(ref prefix_name) = game.launch_config.target {
                    games_by_prefix
                        .entry(prefix_name.clone())
                        .or_default()
                        .push(game.title.clone());
                }
            }
        }
    }
    for titles in games_by_prefix.values_mut() {
        titles.sort();
    }

    let mut views: Vec<PrefixView> = records
        .into_values()
        .map(|rec| build_prefix_view(rec, &games_by_prefix))
        .collect();

    views.sort_by(|a, b| {
        a.record
            .name
            .to_ascii_lowercase()
            .cmp(&b.record.name.to_ascii_lowercase())
    });

    Ok(views)
}

async fn run_streaming_command(
    program: &str,
    args: &[&str],
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let _ = run_cancellable_command(Path::new(program), args, env, cancel, emitter).await?;
    Ok(())
}

pub fn compute_dpi_for_height(height: u32, disable: bool) -> u32 {
    if disable || height <= 1080 {
        96
    } else if height < 1440 {
        144
    } else {
        168
    }
}

#[derive(Deserialize)]
struct HyprMonitor {
    height: u32,
    #[serde(default)]
    focused: bool,
}

fn detect_primary_monitor_height() -> Option<u32> {
    if let Ok(out) = std::process::Command::new("hyprctl")
        .args(["monitors", "-j"])
        .output()
    {
        if out.status.success() {
            if let Ok(monitors) = serde_json::from_slice::<Vec<HyprMonitor>>(&out.stdout) {
                if let Some(focused) = monitors.iter().find(|m| m.focused) {
                    return Some(focused.height);
                }
                if let Some(first) = monitors.first() {
                    return Some(first.height);
                }
            }
        }
    }

    if let Ok(out) = std::process::Command::new("xrandr")
        .arg("--current")
        .output()
    {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let lines: Vec<&str> = stdout.lines().collect();
            let preferred = lines
                .iter()
                .find(|l| l.contains(" connected primary "))
                .or_else(|| lines.iter().find(|l| l.contains(" connected ")));
            if let Some(line) = preferred {
                for token in line.split_whitespace() {
                    if let Some((res_part, _)) = token.split_once('+') {
                        if let Some((_, h_str)) = res_part.split_once('x') {
                            if let Ok(h) = h_str.parse::<u32>() {
                                return Some(h);
                            }
                        }
                    }
                }
            }
        }
    }

    None
}

async fn apply_dpi_to_prefix(
    runner_cmd: &[String],
    env: &HashMap<String, String>,
    disable: bool,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<bool> {
    let dpi = if disable {
        96
    } else {
        let Some(height) = detect_primary_monitor_height() else {
            emitter.log(
                "warn",
                "Could not detect primary monitor resolution; skipping HiDPI scaling.",
            );
            return Ok(false);
        };
        let d = compute_dpi_for_height(height, false);
        emitter.log(
            "info",
            format!("Detected monitor height {}px -> setting LogPixels={}", height, d),
        );
        if d == 96 {
            return Ok(true);
        }
        d
    };

    let dpi_str = dpi.to_string();
    let program = &runner_cmd[0];
    run_streaming_command(
        program,
        &[
            "reg",
            "add",
            r"HKCU\Control Panel\Desktop",
            "/v",
            "LogPixels",
            "/t",
            "REG_DWORD",
            "/d",
            &dpi_str,
            "/f",
        ],
        env,
        cancel,
        emitter,
    )
    .await?;

    Ok(true)
}

async fn apply_wayland_driver(
    runner_cmd: &[String],
    env: &HashMap<String, String>,
    enable: bool,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let driver = if enable { "wayland" } else { "x11" };
    emitter.log(
        "info",
        format!("Setting Wine graphics driver to '{}'...", driver),
    );
    let program = &runner_cmd[0];
    run_streaming_command(
        program,
        &[
            "reg",
            "add",
            r"HKCU\Software\Wine\Drivers",
            "/v",
            "Graphics",
            "/t",
            "REG_SZ",
            "/d",
            driver,
            "/f",
        ],
        env,
        cancel,
        emitter,
    )
    .await
}

fn link_fonts_into_prefix(
    font_folder: &str,
    prefix_path: &Path,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let trimmed = font_folder.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Font folder is not configured in Settings.");
    }
    let src_dir = Path::new(trimmed);
    if !src_dir.is_dir() {
        anyhow::bail!("Configured font folder '{}' does not exist.", trimmed);
    }

    #[cfg(unix)]
    {
        let target_dir = prefix_path.join("drive_c").join("windows").join("Fonts");
        fs::create_dir_all(&target_dir)?;
        let mut count = 0usize;

        for entry in fs::read_dir(src_dir)? {
            let entry = entry?;
            let src_file = entry.path();
            if !src_file.is_file() {
                continue;
            }
            let dest_link = target_dir.join(entry.file_name());
            if fs::symlink_metadata(&dest_link).is_ok() {
                let _ = fs::remove_file(&dest_link);
            }
            std::os::unix::fs::symlink(&src_file, &dest_link).with_context(|| {
                format!(
                    "Failed symlinking font {} -> {}",
                    src_file.display(),
                    dest_link.display()
                )
            })?;
            count += 1;
        }

        emitter.log("info", format!("Symlinked {} font files into prefix.", count));
        Ok(())
    }

    #[cfg(not(unix))]
    {
        let _ = (prefix_path, emitter);
        anyhow::bail!("Font symlinking is only supported on Unix systems.");
    }
}

#[derive(Deserialize)]
struct DxvkRelease {
    tag_name: String,
    assets: Vec<runners::GithubAsset>,
}

async fn install_dxvk_into_prefix(
    prefix_path: &Path,
    dxvk_cache_dir: &Path,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(20))
        .build()?;

    emitter.log("info", "Fetching latest DXVK release metadata...");
    let resp = client
        .get(DXVK_LATEST_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("Failed to fetch latest DXVK release")?;

    if !resp.status().is_success() {
        anyhow::bail!("GitHub API returned {} for DXVK release", resp.status());
    }

    let release: DxvkRelease = resp.json().await?;
    let cache_folder = dxvk_cache_dir.join(&release.tag_name);

    if !cache_folder.is_dir() {
        let asset = release
            .assets
            .iter()
            .find(|a| a.name.ends_with(".tar.gz"))
            .ok_or_else(|| anyhow!("No .tar.gz archive found in DXVK release {}", release.tag_name))?;

        emitter.log("info", format!("Downloading DXVK {}...", release.tag_name));
        tokio::fs::create_dir_all(dxvk_cache_dir).await?;
        let part_path = dxvk_cache_dir.join(format!(".{}.part", asset.name));
        let tmp_extract = dxvk_cache_dir.join(format!(".extract-{}", uuid::Uuid::new_v4()));

        let dl_res: Result<()> = async {
            let mut dl_resp = client.get(&asset.browser_download_url).send().await?;
            if !dl_resp.status().is_success() {
                anyhow::bail!("DXVK download failed with HTTP {}", dl_resp.status());
            }
            let mut file = tokio::fs::File::create(&part_path).await?;
            loop {
                let chunk_opt = tokio::select! {
                    _ = cancel.cancelled() => anyhow::bail!("DXVK download cancelled"),
                    res = dl_resp.chunk() => res?,
                };
                let Some(chunk) = chunk_opt else {
                    break;
                };
                file.write_all(&chunk).await?;
            }
            file.flush().await?;

            let p_clone = part_path.clone();
            let tmp_clone = tmp_extract.clone();
            let top = tokio::task::spawn_blocking(move || -> Result<String> {
                if tmp_clone.exists() {
                    fs::remove_dir_all(&tmp_clone)?;
                }
                fs::create_dir_all(&tmp_clone)?;
                let f = File::open(&p_clone)?;
                let mut archive = Archive::new(GzDecoder::new(f));
                let mut top_dir = None;
                for entry_res in archive.entries()? {
                    let mut entry = entry_res?;
                    let rel = entry.path()?.into_owned();
                    if let Some(top) = runners::validate_tar_entry_path(&rel)? {
                        if top_dir.is_none() {
                            top_dir = Some(top);
                        }
                    }
                    entry.unpack_in(&tmp_clone)?;
                }
                top_dir.ok_or_else(|| anyhow!("Empty DXVK archive"))
            })
            .await
            .context("DXVK extraction panicked")??;

            if cache_folder.exists() {
                tokio::fs::remove_dir_all(&cache_folder).await?;
            }
            tokio::fs::rename(tmp_extract.join(&top), &cache_folder).await?;
            Ok(())
        }
        .await;

        let _ = tokio::fs::remove_file(&part_path).await;
        let _ = tokio::fs::remove_dir_all(&tmp_extract).await;
        dl_res?;
    } else {
        emitter.log("info", format!("Using cached DXVK {}", release.tag_name));
    }

    let sys32 = prefix_path.join("drive_c").join("windows").join("system32");
    let syswow64 = prefix_path.join("drive_c").join("windows").join("syswow64");
    let dlls = ["d3d9.dll", "d3d10core.dll", "d3d11.dll", "dxgi.dll"];

    fs::create_dir_all(&sys32)?;
    for dll in dlls {
        let src = cache_folder.join("x64").join(dll);
        if src.is_file() {
            fs::copy(&src, sys32.join(dll))?;
        }
    }

    if syswow64.is_dir() {
        for dll in dlls {
            let src = cache_folder.join("x32").join(dll);
            if src.is_file() {
                fs::copy(&src, syswow64.join(dll))?;
            }
        }
    }

    emitter.log("info", "DXVK DLLs installed successfully.");
    Ok(())
}

pub(crate) fn prefix_creation_step_labels(
    req: &CreatePrefixRequest,
    runner_type: RunnerKind,
    arch: PrefixArch,
    codec_verbs: &[String],
    trick_verbs: &[String],
) -> Vec<&'static str> {
    let mut steps: Vec<&'static str> = vec!["Initializing prefix (wineboot)"];
    if !codec_verbs.is_empty() {
        steps.push("Installing video codecs");
    }
    if !trick_verbs.is_empty() {
        steps.push("Installing winetricks");
    }
    if req.link_fonts {
        steps.push("Symlinking system fonts");
    }
    if req.dpi_scaled {
        steps.push("Applying HiDPI scaling");
    }
    if req.wayland_driver {
        steps.push("Enabling Wayland driver");
    }
    if req.install_dxvk && runner_type == RunnerKind::Wine && arch == PrefixArch::Win64 {
        steps.push("Installing DXVK");
    }
    steps
}

pub async fn create_prefix(
    app_handle: &AppHandle,
    paths: &ResolvedRuntimePaths,
    req: CreatePrefixRequest,
    task_id: &str,
    cancel: CancellationToken,
) -> Result<PrefixView> {
    validate_prefix_name(&req.name)?;

    let store = PrefixesStore::new(app_handle)?;
    if store.get(&req.name)?.is_some() {
        anyhow::bail!("A prefix named '{}' already exists.", req.name);
    }

    let runner_path = PathBuf::from(req.runner_path.trim());
    if !runners::is_runner_valid(&runner_path) {
        anyhow::bail!("Selected runner path '{}' is invalid or missing.", req.runner_path);
    }

    let runner_type = detect_runner_kind_from_path(&runner_path);
    if runner_type == RunnerKind::Proton && !command_available_on_path("umu-run") {
        anyhow::bail!("'umu-run' was not found on PATH. Install umu-launcher to create Proton prefixes.");
    }

    let arch = match runner_type {
        RunnerKind::Proton => PrefixArch::Win64,
        RunnerKind::Wine => req.arch,
    };

    let codec_verbs = codecs::normalize_codec_verbs(&req.codecs)?;
    let trick_verbs = winetricks::parse_winetrick_verbs(&req.winetricks)?;
    if !trick_verbs.is_empty() && !command_available_on_path("winetricks") {
        anyhow::bail!("'winetricks' was not found on PATH.");
    }

    let steps = prefix_creation_step_labels(&req, runner_type, arch, &codec_verbs, &trick_verbs);
    let emitter = TaskEmitter::new(app_handle, task_id);
    emitter.started(format!("Creating prefix: {}", req.name), &steps);

    let total_steps = steps.len();
    let res = provision_prefix_with_emitter(
        app_handle,
        paths,
        req,
        0,
        total_steps,
        &cancel,
        &emitter,
    )
    .await;

    match &res {
        Ok(_) => {
            if let Some(last_label) = steps.last() {
                emitter.progress(total_steps.saturating_sub(1), *last_label, 100, "Complete");
            }
            emitter.finished(true, None);
        }
        Err(err) => {
            let msg = format!("{:#}", err);
            emitter.log("error", &msg);
            emitter.finished(false, Some(msg));
        }
    }

    res
}

pub(crate) async fn provision_prefix_with_emitter(
    app_handle: &AppHandle,
    paths: &ResolvedRuntimePaths,
    req: CreatePrefixRequest,
    start_step_idx: usize,
    total_steps: usize,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<PrefixView> {
    validate_prefix_name(&req.name)?;

    let store = PrefixesStore::new(app_handle)?;
    if store.get(&req.name)?.is_some() {
        anyhow::bail!("A prefix named '{}' already exists.", req.name);
    }

    let runner_path = PathBuf::from(req.runner_path.trim());
    if !runners::is_runner_valid(&runner_path) {
        anyhow::bail!("Selected runner path '{}' is invalid or missing.", req.runner_path);
    }

    let runner_type = detect_runner_kind_from_path(&runner_path);
    if runner_type == RunnerKind::Proton && !command_available_on_path("umu-run") {
        anyhow::bail!("'umu-run' was not found on PATH. Install umu-launcher to create Proton prefixes.");
    }

    let arch = match runner_type {
        RunnerKind::Proton => PrefixArch::Win64,
        RunnerKind::Wine => req.arch,
    };

    let codec_verbs = codecs::normalize_codec_verbs(&req.codecs)?;
    let trick_verbs = winetricks::parse_winetrick_verbs(&req.winetricks)?;
    if !trick_verbs.is_empty() && !command_available_on_path("winetricks") {
        anyhow::bail!("'winetricks' was not found on PATH.");
    }

    let prefixes_root = PathBuf::from(&paths.prefixes_dir);
    tokio::fs::create_dir_all(&prefixes_root).await?;
    let prefix_dir = prefixes_root.join(&req.name);
    if prefix_dir.join("drive_c").exists() {
        anyhow::bail!(
            "Prefix directory '{}' already exists on disk.",
            prefix_dir.display()
        );
    }

    let steps = prefix_creation_step_labels(&req, runner_type, arch, &codec_verbs, &trick_verbs);
    let total_steps = total_steps.max(start_step_idx + steps.len()).max(1);
    let step_pct = |global_idx: usize| -> u8 { ((global_idx * 100) / total_steps).min(99) as u8 };

    let mut record = PrefixRecord {
        name: req.name.clone(),
        path: prefix_dir.to_string_lossy().into_owned(),
        runner_path: runner_path.to_string_lossy().into_owned(),
        runner_type,
        arch,
        codecs: Vec::new(),
        winetricks: Vec::new(),
        fonts_linked: false,
        dpi_scaled: false,
        wayland_driver: false,
        dxvk_installed: false,
        updated_at: now_timestamp(),
    };

    let mut local_idx = 0usize;

    // Step 1: wineboot -u
    let g_idx = start_step_idx + local_idx;
    emitter.progress(g_idx, steps[local_idx], step_pct(g_idx), "Running wineboot");
    emitter.log("info", format!("Initializing prefix at {}...", prefix_dir.display()));
    tokio::fs::create_dir_all(&prefix_dir).await?;

    let (env, runner_cmd, wine_bin) = build_prefix_env(&record)?;
    if let Err(err) =
        run_streaming_command(&runner_cmd[0], &["wineboot", "-u"], &env, cancel, emitter).await
    {
        if prefix_dir.exists() && !prefix_dir.join("drive_c").exists() {
            let _ = fs::remove_dir_all(&prefix_dir);
        }
        return Err(err);
    }

    store.upsert(record.clone())?;
    local_idx += 1;

    // Optional: codecs
    if !codec_verbs.is_empty() {
        let g_idx = start_step_idx + local_idx;
        emitter.progress(g_idx, steps[local_idx], step_pct(g_idx), codec_verbs.join(", "));
        let installed = codecs::install_codecs(
            &prefix_dir,
            &wine_bin,
            Path::new(&paths.codecs_cache_dir),
            &env,
            &codec_verbs,
            cancel,
            emitter,
        )
        .await?;
        record.codecs = installed;
        store.upsert(record.clone())?;
        local_idx += 1;
    }

    // Optional: winetricks
    if !trick_verbs.is_empty() {
        let g_idx = start_step_idx + local_idx;
        emitter.progress(g_idx, steps[local_idx], step_pct(g_idx), trick_verbs.join(", "));
        let installed = winetricks::install_winetricks(&env, &trick_verbs, cancel, emitter).await?;
        record.winetricks = installed;
        store.upsert(record.clone())?;
        local_idx += 1;
    }

    // Optional: font symlinking
    if req.link_fonts {
        let g_idx = start_step_idx + local_idx;
        emitter.progress(g_idx, steps[local_idx], step_pct(g_idx), &paths.font_folder);
        link_fonts_into_prefix(&paths.font_folder, &prefix_dir, emitter)?;
        record.fonts_linked = true;
        store.upsert(record.clone())?;
        local_idx += 1;
    }

    // Optional: HiDPI scaling
    if req.dpi_scaled {
        let g_idx = start_step_idx + local_idx;
        emitter.progress(g_idx, steps[local_idx], step_pct(g_idx), "LogPixels");
        if apply_dpi_to_prefix(&runner_cmd, &env, false, cancel, emitter).await? {
            record.dpi_scaled = true;
            store.upsert(record.clone())?;
        }
        local_idx += 1;
    }

    // Optional: Wayland driver
    if req.wayland_driver {
        let g_idx = start_step_idx + local_idx;
        emitter.progress(g_idx, steps[local_idx], step_pct(g_idx), "Graphics=wayland");
        apply_wayland_driver(&runner_cmd, &env, true, cancel, emitter).await?;
        record.wayland_driver = true;
        store.upsert(record.clone())?;
        local_idx += 1;
    }

    // Optional: DXVK (Wine 64-bit)
    if req.install_dxvk && runner_type == RunnerKind::Wine && arch == PrefixArch::Win64 {
        let g_idx = start_step_idx + local_idx;
        emitter.progress(g_idx, steps[local_idx], step_pct(g_idx), "doitsujin/dxvk");
        install_dxvk_into_prefix(
            &prefix_dir,
            Path::new(&paths.dxvk_cache_dir),
            cancel,
            emitter,
        )
        .await?;
        record.dxvk_installed = true;
        store.upsert(record.clone())?;
    }

    emitter.log("info", format!("Prefix '{}' is ready.", req.name));

    let view = build_prefix_view(record, &HashMap::new());
    Ok(view)
}

pub async fn edit_prefix(
    app_handle: &AppHandle,
    paths: &ResolvedRuntimePaths,
    req: EditPrefixRequest,
    task_id: &str,
    cancel: CancellationToken,
) -> Result<PrefixView> {
    let store = PrefixesStore::new(app_handle)?;
    let mut record = store
        .get(&req.name)?
        .ok_or_else(|| anyhow!("Prefix '{}' not found.", req.name))?;

    if let Some(ref new_runner) = req.runner_path {
        let trimmed = new_runner.trim();
        if trimmed != record.runner_path {
            let rpath = PathBuf::from(trimmed);
            if !runners::is_runner_valid(&rpath) {
                anyhow::bail!("Selected runner '{}' is invalid or missing.", trimmed);
            }
            record.runner_path = trimmed.to_string();
            record.runner_type = detect_runner_kind_from_path(&rpath);
        }
    }

    if record.runner_type == RunnerKind::Proton && !command_available_on_path("umu-run") {
        anyhow::bail!("'umu-run' was not found on PATH.");
    }

    let requested_codecs = codecs::normalize_codec_verbs(&req.add_codecs)?;
    let new_codecs: Vec<String> = requested_codecs
        .into_iter()
        .filter(|c| !record.codecs.contains(c))
        .collect();

    let requested_tricks = winetricks::parse_winetrick_verbs(&req.add_winetricks)?;
    let new_tricks: Vec<String> = requested_tricks
        .into_iter()
        .filter(|t| !record.winetricks.contains(t))
        .collect();

    if !new_tricks.is_empty() && !command_available_on_path("winetricks") {
        anyhow::bail!("'winetricks' was not found on PATH.");
    }

    let do_fonts = req.link_fonts == Some(true) && !record.fonts_linked;
    let do_dpi = req.dpi_scaled.is_some_and(|v| v != record.dpi_scaled);
    let do_wayland = req.wayland_driver.is_some_and(|v| v != record.wayland_driver);
    let do_dxvk = req.install_dxvk == Some(true)
        && !record.dxvk_installed
        && record.runner_type == RunnerKind::Wine
        && record.arch == PrefixArch::Win64;

    let mut steps: Vec<&str> = Vec::new();
    if req.runner_path.is_some() {
        steps.push("Saving runner configuration");
    }
    if !new_codecs.is_empty() {
        steps.push("Installing video codecs");
    }
    if !new_tricks.is_empty() {
        steps.push("Installing winetricks");
    }
    if do_fonts {
        steps.push("Symlinking system fonts");
    }
    if do_dpi {
        steps.push("Updating HiDPI scaling");
    }
    if do_wayland {
        steps.push("Updating Wayland driver");
    }
    if do_dxvk {
        steps.push("Installing DXVK");
    }
    if steps.is_empty() {
        steps.push("No prefix changes requested");
    }

    let emitter = TaskEmitter::new(app_handle, task_id);
    emitter.started(format!("Updating prefix: {}", req.name), &steps);

    let res: Result<PrefixView> = async {
        let (env, runner_cmd, wine_bin) = build_prefix_env(&record)?;
        let prefix_dir = PathBuf::from(&record.path);
        let mut step_idx = 0usize;
        let total_steps = steps.len().max(1);
        let step_pct = |idx: usize| -> u8 { ((idx * 100) / total_steps).min(99) as u8 };

        if req.runner_path.is_some() {
            emitter.progress(step_idx, steps[step_idx], step_pct(step_idx), &record.runner_path);
            store.upsert(record.clone())?;
            step_idx += 1;
        }

        if !new_codecs.is_empty() {
            emitter.progress(step_idx, steps[step_idx], step_pct(step_idx), new_codecs.join(", "));
            let installed = codecs::install_codecs(
                &prefix_dir,
                &wine_bin,
                Path::new(&paths.codecs_cache_dir),
                &env,
                &new_codecs,
                &cancel,
                &emitter,
            )
            .await?;
            for c in installed {
                if !record.codecs.contains(&c) {
                    record.codecs.push(c);
                }
            }
            record.codecs = codecs::normalize_codec_verbs(&record.codecs)?;
            store.upsert(record.clone())?;
            step_idx += 1;
        }

        if !new_tricks.is_empty() {
            emitter.progress(step_idx, steps[step_idx], step_pct(step_idx), new_tricks.join(", "));
            let installed =
                winetricks::install_winetricks(&env, &new_tricks, &cancel, &emitter).await?;
            for t in installed {
                if !record.winetricks.contains(&t) {
                    record.winetricks.push(t);
                }
            }
            record.winetricks.sort();
            store.upsert(record.clone())?;
            step_idx += 1;
        }

        if do_fonts {
            emitter.progress(step_idx, steps[step_idx], step_pct(step_idx), &paths.font_folder);
            link_fonts_into_prefix(&paths.font_folder, &prefix_dir, &emitter)?;
            record.fonts_linked = true;
            store.upsert(record.clone())?;
            step_idx += 1;
        }

        if do_dpi {
            let enable_dpi = req.dpi_scaled.unwrap_or(false);
            emitter.progress(step_idx, steps[step_idx], step_pct(step_idx), "LogPixels");
            let applied =
                apply_dpi_to_prefix(&runner_cmd, &env, !enable_dpi, &cancel, &emitter).await?;
            if applied || !enable_dpi {
                record.dpi_scaled = enable_dpi;
                store.upsert(record.clone())?;
            }
            step_idx += 1;
        }

        if do_wayland {
            let enable_wl = req.wayland_driver.unwrap_or(false);
            emitter.progress(
                step_idx,
                steps[step_idx],
                step_pct(step_idx),
                if enable_wl { "wayland" } else { "x11" },
            );
            apply_wayland_driver(&runner_cmd, &env, enable_wl, &cancel, &emitter).await?;
            record.wayland_driver = enable_wl;
            store.upsert(record.clone())?;
            step_idx += 1;
        }

        if do_dxvk {
            emitter.progress(step_idx, steps[step_idx], step_pct(step_idx), "doitsujin/dxvk");
            install_dxvk_into_prefix(
                &prefix_dir,
                Path::new(&paths.dxvk_cache_dir),
                &cancel,
                &emitter,
            )
            .await?;
            record.dxvk_installed = true;
            store.upsert(record.clone())?;
        }

        emitter.progress(steps.len() - 1, steps[steps.len() - 1], 100, "Complete");
        emitter.log("info", format!("Prefix '{}' updated.", req.name));

        let views = list_prefixes(app_handle)?;
        views
            .into_iter()
            .find(|v| v.record.name == req.name)
            .ok_or_else(|| anyhow!("Prefix '{}' disappeared after update.", req.name))
    }
    .await;

    match &res {
        Ok(_) => emitter.finished(true, None),
        Err(err) => {
            let msg = format!("{:#}", err);
            emitter.log("error", &msg);
            emitter.finished(false, Some(msg));
        }
    }

    res
}

pub fn rename_prefix(app_handle: &AppHandle, old_name: &str, new_name: &str) -> Result<PrefixView> {
    validate_prefix_name(new_name)?;
    if old_name == new_name {
        anyhow::bail!("New prefix name is unchanged.");
    }

    let store = PrefixesStore::new(app_handle)?;
    let existing = store
        .get(old_name)?
        .ok_or_else(|| anyhow!("Prefix '{}' not found.", old_name))?;
    if store.get(new_name)?.is_some() {
        anyhow::bail!("A prefix named '{}' already exists.", new_name);
    }

    let old_path = PathBuf::from(&existing.path);
    let new_path = old_path
        .parent()
        .map(|p| p.join(new_name))
        .ok_or_else(|| anyhow!("Invalid prefix path '{}'", existing.path))?;

    if new_path.exists() {
        anyhow::bail!(
            "Target prefix directory '{}' already exists on disk.",
            new_path.display()
        );
    }

    if old_path.exists() {
        fs::rename(&old_path, &new_path).with_context(|| {
            format!(
                "Failed renaming prefix directory '{}' -> '{}'",
                old_path.display(),
                new_path.display()
            )
        })?;
    }

    let new_path_str = new_path.to_string_lossy().into_owned();
    store.rename(old_name, new_name, &new_path_str)?;

    // Cascade prefix reference updates across saved games
    if let Ok(games_store) = GamesStore::new(app_handle) {
        if let Ok(games) = games_store.get_all() {
            for (game_id, game) in games {
                if let LaunchTarget::Prefix(ref target_name) = game.launch_config.target {
                    if target_name == old_name {
                        let new_target = LaunchTarget::Prefix(new_name.to_string());
                        if let Err(e) = games_store.update_game(&game_id, |g| {
                            g.launch_config.target = new_target;
                        }) {
                            warn!(
                                "Failed updating game '{}' prefix reference to '{}': {}",
                                game_id, new_name, e
                            );
                        }
                    }
                }
            }
        }
    }

    list_prefixes(app_handle)?
        .into_iter()
        .find(|v| v.record.name == new_name)
        .ok_or_else(|| anyhow!("Renamed prefix '{}' not found.", new_name))
}

pub fn delete_prefix(
    app_handle: &AppHandle,
    paths: &ResolvedRuntimePaths,
    name: &str,
) -> Result<()> {
    let store = PrefixesStore::new(app_handle)?;
    let record = store
        .get(name)?
        .ok_or_else(|| anyhow!("Prefix '{}' not found.", name))?;

    let target = Path::new(&record.path);
    if target.exists() {
        let canon_target = fs::canonicalize(target)
            .with_context(|| format!("Failed resolving prefix path '{}'", record.path))?;
        if let Ok(canon_root) = fs::canonicalize(&paths.prefixes_dir) {
            if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
                anyhow::bail!(
                    "Refusing to delete '{}' outside configured prefixes directory '{}'",
                    record.path,
                    paths.prefixes_dir
                );
            }
        }
        fs::remove_dir_all(&canon_target).with_context(|| {
            format!("Failed removing prefix directory '{}'", record.path)
        })?;
    }

    store.delete(name)?;
    info!("Deleted prefix '{}'", name);
    Ok(())
}

pub fn run_prefix_utility(
    app_handle: &AppHandle,
    prefix_name: &str,
    utility: PrefixUtility,
) -> Result<()> {
    let store = PrefixesStore::new(app_handle)?;
    let record = store
        .get(prefix_name)?
        .ok_or_else(|| anyhow!("Prefix '{}' not found.", prefix_name))?;

    let (mut env, runner_cmd, _wine_bin) = build_prefix_env(&record)?;
    if record.runner_type == RunnerKind::Proton {
        if !command_available_on_path("umu-run") {
            anyhow::bail!("'umu-run' was not found on PATH.");
        }
        env.insert("PROTON_VERB".into(), "runinprefix".into());
    }

    let target_arg = match utility {
        PrefixUtility::Winecfg => "winecfg".to_string(),
        PrefixUtility::Regedit => "regedit".to_string(),
        PrefixUtility::Taskmgr => "taskmgr".to_string(),
        PrefixUtility::CustomExe(path) => {
            if path.trim().is_empty() {
                anyhow::bail!("Executable path cannot be empty.");
            }
            path
        }
    };

    let mut cmd = std::process::Command::new(&runner_cmd[0]);
    cmd.arg(&target_arg)
        .envs(&env)
        .current_dir(&record.path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    cmd.spawn()
        .with_context(|| format!("Failed launching '{}' in prefix '{}'", target_arg, prefix_name))?;

    Ok(())
}

fn find_terminal_emulator() -> Option<String> {
    if let Ok(term) = std::env::var("TERMINAL") {
        let trimmed = term.trim();
        if !trimmed.is_empty() && command_available_on_path(trimmed) {
            return Some(trimmed.to_string());
        }
    }

    for candidate in [
        "kitty",
        "alacritty",
        "foot",
        "ghostty",
        "wezterm",
        "konsole",
        "gnome-terminal",
        "xfce4-terminal",
        "xterm",
    ] {
        if command_available_on_path(candidate) {
            return Some(candidate.to_string());
        }
    }

    None
}

pub fn open_prefix_terminal(app_handle: &AppHandle, prefix_name: &str) -> Result<()> {
    let store = PrefixesStore::new(app_handle)?;
    let record = store
        .get(prefix_name)?
        .ok_or_else(|| anyhow!("Prefix '{}' not found.", prefix_name))?;

    let (mut env, runner_cmd, _) = build_prefix_env(&record)?;
    env.insert("UMU_LOG".into(), "1".into());
    env.insert("PREFIX_RUNNER_CMD".into(), runner_cmd.join(" "));

    let term = find_terminal_emulator()
        .ok_or_else(|| anyhow!("No supported terminal emulator found on PATH or $TERMINAL."))?;

    let mut cmd = std::process::Command::new(&term);
    cmd.envs(&env)
        .current_dir(&record.path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    cmd.spawn()
        .with_context(|| format!("Failed opening terminal '{}' in '{}'", term, record.path))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_hidpi_thresholds() {
        assert_eq!(compute_dpi_for_height(1080, false), 96);
        assert_eq!(compute_dpi_for_height(1200, false), 144);
        assert_eq!(compute_dpi_for_height(1439, false), 144);
        assert_eq!(compute_dpi_for_height(1440, false), 168);
        assert_eq!(compute_dpi_for_height(2160, false), 168);
        assert_eq!(compute_dpi_for_height(2160, true), 96);
    }
}
