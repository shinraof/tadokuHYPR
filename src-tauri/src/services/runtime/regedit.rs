use crate::prelude::Result;
use crate::services::runtime::prefixes;
use crate::services::runtime::runners::RunnerKind;
use crate::services::stores::games::{GamesStore, LaunchTarget, SavedataMode};
use crate::services::stores::prefixes::{PrefixRecord, PrefixesStore};
use anyhow::{anyhow, Context};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct DetectedRegistryKey {
    pub key_path: String,
    pub hive: String,
    pub score: u32,
    pub reason: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct PrefixMigrationRequest {
    pub game_id: String,
    pub source_prefix: String,
    pub target_prefix: String,
    pub copy_registry: bool,
    pub registry_key: Option<String>,
    pub copy_savedata: bool,
    #[serde(default)]
    pub extra_savedata_paths: Vec<String>,
    #[serde(default)]
    pub update_game_target: bool,
}

#[derive(Serialize, Debug, Clone, Default)]
pub struct PrefixMigrationResult {
    pub registry_copied: bool,
    pub registry_key_used: Option<String>,
    pub files_copied: usize,
    pub dirs_mapped: Vec<String>,
    pub warnings: Vec<String>,
}

const IGNORED_SOFTWARE_ROOTS: &[&str] = &[
    "microsoft",
    "wine",
    "classes",
    "policies",
    "mozilla",
    "khronos",
    "valve",
    "steam",
    "directx",
    "directshow",
    "lav",
    "dxvk",
    "registeredapplications",
    "odbc",
    "gnuwin32",
    "openal",
    "vulkan",
    "clients",
];

const GENERIC_EXE_STEMS: &[&str] = &[
    "game",
    "start",
    "launcher",
    "setup",
    "install",
    "config",
    "play",
    "bgi",
    "siglusengine",
    "majiro",
    "advhd",
    "ethornell",
    "kirikiri",
    "krkr",
    "real_live",
    "reallive",
];

const STOP_WORDS: &[&str] = &["the", "and", "for", "with", "ver", "edition", "vol"];

pub fn unescape_wine_reg_string(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            match chars[i + 1] {
                '\\' => {
                    out.push('\\');
                    i += 2;
                    continue;
                }
                '"' => {
                    out.push('"');
                    i += 2;
                    continue;
                }
                'n' => {
                    out.push('\n');
                    i += 2;
                    continue;
                }
                'r' => {
                    out.push('\r');
                    i += 2;
                    continue;
                }
                't' => {
                    out.push('\t');
                    i += 2;
                    continue;
                }
                'x' | 'u' if i + 5 < chars.len() => {
                    let hex: String = chars[i + 2..i + 6].iter().collect();
                    if let Ok(code) = u16::from_str_radix(&hex, 16) {
                        // Handle UTF-16 surrogate pair if present
                        if (0xD800..=0xDBFF).contains(&code)
                            && i + 11 < chars.len()
                            && chars[i + 6] == '\\'
                            && (chars[i + 7] == 'x' || chars[i + 7] == 'u')
                        {
                            let low_hex: String = chars[i + 8..i + 12].iter().collect();
                            if let Ok(low) = u16::from_str_radix(&low_hex, 16) {
                                if (0xDC00..=0xDFFF).contains(&low) {
                                    let combined =
                                        0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                    if let Some(ch) = char::from_u32(combined) {
                                        out.push(ch);
                                        i += 12;
                                        continue;
                                    }
                                }
                            }
                        }

                        if let Some(ch) = char::from_u32(code as u32) {
                            out.push(ch);
                            i += 6;
                            continue;
                        }
                    }
                }
                _ => {}
            }
        }
        out.push(chars[i]);
        i += 1;
    }

    out
}

fn should_skip_software_subkey(rel_key: &str) -> bool {
    let parts: Vec<&str> = rel_key.split('\\').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 {
        return true;
    }
    if !parts[0].eq_ignore_ascii_case("software") {
        return true;
    }

    let first = parts[1].to_ascii_lowercase();
    if first == "wow6432node" {
        if parts.len() < 3 {
            return true;
        }
        let second = parts[2].to_ascii_lowercase();
        return IGNORED_SOFTWARE_ROOTS.contains(&second.as_str());
    }

    IGNORED_SOFTWARE_ROOTS.contains(&first.as_str())
}

fn collapse_software_root(rel_key: &str) -> String {
    let parts: Vec<&str> = rel_key.split('\\').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 && parts[1].eq_ignore_ascii_case("wow6432node") {
        let take = parts.len().min(4);
        parts[..take].join("\\")
    } else {
        let take = parts.len().min(3);
        parts[..take].join("\\")
    }
}

fn tokenize_title(text: &str, min_len: usize) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut buf = String::new();

    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                buf.push(lc);
            }
        } else if !buf.is_empty() {
            if buf.chars().count() >= min_len && !STOP_WORDS.contains(&buf.as_str()) {
                tokens.push(std::mem::take(&mut buf));
            } else {
                buf.clear();
            }
        }
    }
    if !buf.is_empty() && buf.chars().count() >= min_len && !STOP_WORDS.contains(&buf.as_str()) {
        tokens.push(buf);
    }
    tokens
}

fn parse_wine_section_header(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') {
        return None;
    }
    let close_idx = trimmed.rfind(']')?;
    if close_idx <= 1 {
        return None;
    }
    let inside = &trimmed[1..close_idx];
    let unescaped = unescape_wine_reg_string(inside);
    Some(unescaped.trim_matches('\\').to_string())
}

pub fn detect_registry_keys_from_contents(
    user_reg: Option<&str>,
    system_reg: Option<&str>,
    exe_path: &str,
    game_title: &str,
    alt_title: Option<&str>,
) -> Vec<DetectedRegistryKey> {
    let exe = Path::new(exe_path.trim());
    let install_unix_norm = exe
        .parent()
        .and_then(|p| p.to_str())
        .map(|s| s.trim().replace('\\', "/").trim_end_matches('/').to_lowercase())
        .filter(|s| s.len() >= 4);

    let install_wine_norm = install_unix_norm
        .as_ref()
        .map(|s| format!("z:{}", s.replace('/', "\\")));

    let exe_filename = exe
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| s.len() >= 5);

    let exe_stem = exe
        .file_stem()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| s.len() >= 3 && !GENERIC_EXE_STEMS.contains(&s.as_str()));

    let full_title_norm = game_title.trim().to_lowercase();
    let title_tokens = tokenize_title(game_title, 3);
    let alt_full_norm = alt_title
        .map(|s| s.trim().to_lowercase())
        .filter(|s| s.chars().count() >= 2);
    let alt_tokens = alt_title
        .map(|s| tokenize_title(s, 2))
        .unwrap_or_default();

    let mut best_by_root: HashMap<(String, String), DetectedRegistryKey> = HashMap::new();

    for (hive_short, reg_opt) in [("HKCU", user_reg), ("HKLM", system_reg)] {
        let Some(reg_content) = reg_opt else {
            continue;
        };

        let mut current_key: Option<String> = None;
        let mut section_lines: Vec<String> = Vec::new();

        let flush_section = |key_opt: Option<String>,
                             lines: &[String],
                             best: &mut HashMap<(String, String), DetectedRegistryKey>| {
            let Some(rel_key) = key_opt else {
                return;
            };
            if should_skip_software_subkey(&rel_key) {
                return;
            }

            let root_rel = collapse_software_root(&rel_key);
            let unescaped_body = lines
                .iter()
                .map(|l| unescape_wine_reg_string(l))
                .collect::<Vec<_>>()
                .join("\n");

            let key_lower = rel_key.to_lowercase();
            let body_lower = unescaped_body.to_lowercase();
            let body_slashes_norm = body_lower.replace('/', "\\");

            let mut score = 0u32;
            let mut reasons: Vec<&str> = Vec::new();

            if let (Some(unix_dir), Some(wine_dir)) = (&install_unix_norm, &install_wine_norm) {
                if body_lower.contains(unix_dir.as_str())
                    || body_slashes_norm.contains(wine_dir.as_str())
                {
                    score += 100;
                    reasons.push("Matches install directory");
                }
            }

            let mut matched_exe = false;
            if let Some(ref fname) = exe_filename {
                if body_lower.contains(fname.as_str()) || key_lower.contains(fname.as_str()) {
                    matched_exe = true;
                }
            }
            if !matched_exe {
                if let Some(ref stem) = exe_stem {
                    if key_lower.contains(stem.as_str()) || body_lower.contains(stem.as_str()) {
                        matched_exe = true;
                    }
                }
            }
            if matched_exe {
                score += 45;
                reasons.push("Matches executable name");
            }

            let mut matched_title = false;
            if full_title_norm.chars().count() >= 4
                && (key_lower.contains(&full_title_norm) || body_lower.contains(&full_title_norm))
            {
                score += 60;
                reasons.push("Matches game title");
                matched_title = true;
            }
            if let Some(ref alt) = alt_full_norm {
                if key_lower.contains(alt.as_str()) || body_lower.contains(alt.as_str()) {
                    score += 60;
                    if !matched_title {
                        reasons.push("Matches Japanese title");
                    }
                    matched_title = true;
                }
            }
            if !matched_title {
                let token_hit = title_tokens
                    .iter()
                    .chain(alt_tokens.iter())
                    .any(|tok| key_lower.contains(tok.as_str()) || body_lower.contains(tok.as_str()));
                if token_hit {
                    score += 40;
                    reasons.push("Matches title keyword");
                }
            }

            if score == 0 {
                return;
            }

            let full_key_path = format!("{}\\{}", hive_short, root_rel);
            let reason_str = reasons.join(", ");
            let map_key = (hive_short.to_string(), root_rel.to_ascii_lowercase());

            match best.get_mut(&map_key) {
                Some(existing) => {
                    if score > existing.score {
                        existing.score = score;
                        existing.reason = reason_str;
                        existing.key_path = full_key_path;
                    }
                }
                None => {
                    best.insert(
                        map_key,
                        DetectedRegistryKey {
                            key_path: full_key_path,
                            hive: hive_short.to_string(),
                            score,
                            reason: reason_str,
                        },
                    );
                }
            }
        };

        for line in reg_content.lines() {
            if let Some(new_key) = parse_wine_section_header(line) {
                flush_section(current_key.take(), &section_lines, &mut best_by_root);
                section_lines.clear();
                current_key = Some(new_key);
            } else if current_key.is_some() {
                let trimmed = line.trim();
                if !trimmed.starts_with('#') && !trimmed.is_empty() {
                    section_lines.push(line.to_string());
                }
            }
        }
        flush_section(current_key.take(), &section_lines, &mut best_by_root);
    }

    let mut results: Vec<DetectedRegistryKey> = best_by_root.into_values().collect();
    results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.key_path.cmp(&b.key_path)));
    results.truncate(15);
    results
}

pub fn detect_game_registry_keys(
    app_handle: &AppHandle,
    game_id: &str,
    prefix_name: Option<&str>,
) -> Result<Vec<DetectedRegistryKey>> {
    let games_store = GamesStore::new(app_handle)?;
    let game = games_store
        .get(game_id)
        .ok_or_else(|| anyhow!("Game '{}' not found.", game_id))?;

    let resolved_prefix_name = match prefix_name {
        Some(name) if !name.trim().is_empty() => name.trim().to_string(),
        _ => match &game.launch_config.target {
            LaunchTarget::Prefix(name) => name.clone(),
            _ => anyhow::bail!("No Wine/Proton prefix specified for registry auto-detection."),
        },
    };

    let prefixes_store = PrefixesStore::new(app_handle)?;
    let prefix = prefixes_store
        .get(&resolved_prefix_name)?
        .ok_or_else(|| anyhow!("Prefix '{}' not found.", resolved_prefix_name))?;

    let prefix_dir = Path::new(&prefix.path);
    let user_reg = fs::read(prefix_dir.join("user.reg"))
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    let system_reg = fs::read(prefix_dir.join("system.reg"))
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned());

    let alt_title = match &game.alt_title {
        crate::prelude::Fetchable::Available(val) => Some(val.as_str()),
        _ => None,
    };

    Ok(detect_registry_keys_from_contents(
        user_reg.as_deref(),
        system_reg.as_deref(),
        &game.exe_file_path,
        &game.title,
        alt_title,
    ))
}

pub fn normalize_registry_key(raw: &str) -> Result<(String, String, String)> {
    let cleaned = raw.trim().replace("\\\\", "\\").trim_matches('\\').to_string();
    if cleaned.is_empty() {
        anyhow::bail!("Registry key path cannot be empty.");
    }

    let lower = cleaned.to_ascii_lowercase();
    let (reg_file, hive_full, rel) = if lower == "hkcu" || lower == "hkey_current_user" {
        anyhow::bail!("Please provide a subkey under HKEY_CURRENT_USER (for example HKCU\\Software\\...).");
    } else if lower == "hklm" || lower == "hkey_local_machine" {
        anyhow::bail!("Please provide a subkey under HKEY_LOCAL_MACHINE (for example HKLM\\Software\\...).");
    } else if let Some(rest) = cleaned
        .strip_prefix("HKCU\\")
        .or_else(|| cleaned.strip_prefix("hkcu\\"))
        .or_else(|| {
            if lower.starts_with("hkey_current_user\\") {
                Some(&cleaned["hkey_current_user\\".len()..])
            } else {
                None
            }
        })
    {
        ("user.reg", "HKEY_CURRENT_USER", rest.trim_matches('\\'))
    } else if let Some(rest) = cleaned
        .strip_prefix("HKLM\\")
        .or_else(|| cleaned.strip_prefix("hklm\\"))
        .or_else(|| {
            if lower.starts_with("hkey_local_machine\\") {
                Some(&cleaned["hkey_local_machine\\".len()..])
            } else {
                None
            }
        })
    {
        ("system.reg", "HKEY_LOCAL_MACHINE", rest.trim_matches('\\'))
    } else {
        ("user.reg", "HKEY_CURRENT_USER", cleaned.as_str())
    };

    if rel.is_empty() {
        anyhow::bail!("Registry subkey cannot be empty.");
    }

    Ok((
        reg_file.to_string(),
        hive_full.to_string(),
        rel.to_string(),
    ))
}

pub fn extract_reg_subtree(
    reg_content: &str,
    hive_full: &str,
    relative_key: &str,
) -> Option<String> {
    let target_norm = relative_key.replace("\\\\", "\\").trim_matches('\\').to_string();
    if target_norm.is_empty() {
        return None;
    }
    let target_lower = target_norm.to_ascii_lowercase();
    let child_prefix = format!("{}\\", target_lower);

    let mut sections: Vec<String> = Vec::new();
    let mut current_header: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();

    let flush = |hdr: Option<String>, lines: &[String], out: &mut Vec<String>| {
        if let Some(h) = hdr {
            let mut block = String::new();
            block.push_str(&format!("[{}\\{}]\r\n", hive_full, h));
            let mut end = lines.len();
            while end > 0 && lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            for line in &lines[..end] {
                block.push_str(line.trim_end_matches('\r'));
                block.push_str("\r\n");
            }
            out.push(block);
        }
    };

    for line in reg_content.lines() {
        if let Some(hdr) = parse_wine_section_header(line) {
            flush(current_header.take(), &current_lines, &mut sections);
            current_lines.clear();

            let hdr_lower = hdr.to_ascii_lowercase();
            if hdr_lower == target_lower || hdr_lower.starts_with(&child_prefix) {
                current_header = Some(hdr);
            }
        } else if current_header.is_some() {
            let trimmed = line.trim();
            if trimmed.starts_with("#time=") || trimmed.starts_with("#arch=") {
                continue;
            }
            current_lines.push(line.to_string());
        }
    }
    flush(current_header.take(), &current_lines, &mut sections);

    if sections.is_empty() {
        return None;
    }

    let mut reg_doc = String::from("Windows Registry Editor Version 5.00\r\n\r\n");
    reg_doc.push_str(&sections.join("\r\n"));
    reg_doc.push_str("\r\n");
    Some(reg_doc)
}

pub fn encode_utf16le_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.push(0xFF);
    bytes.push(0xFE);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

pub async fn import_reg_file_into_prefix(
    target_prefix: &PrefixRecord,
    reg_text: &str,
) -> Result<()> {
    let (mut env, _runner_cmd, wine_bin) = prefixes::build_prefix_env(target_prefix)?;
    env.entry("LANG".into())
        .or_insert_with(|| "ja_JP.UTF-8".into());
    if let Some(bin_dir) = wine_bin.parent() {
        let prev = env.get("PATH").cloned().unwrap_or_default();
        let next = if prev.is_empty() {
            bin_dir.to_string_lossy().into_owned()
        } else {
            format!("{}:{}", bin_dir.display(), prev)
        };
        env.insert("PATH".into(), next);
    }

    let tmp_path = std::env::temp_dir().join(format!("tadoku_reg_{}.reg", uuid::Uuid::new_v4()));
    let encoded = encode_utf16le_with_bom(reg_text);
    tokio::fs::write(&tmp_path, encoded)
        .await
        .with_context(|| format!("Failed writing temp registry file {}", tmp_path.display()))?;

    let tmp_str = tmp_path.to_string_lossy().into_owned();
    let output_res = tokio::process::Command::new(&wine_bin)
        .args(["regedit", "/S", &tmp_str])
        .env_clear()
        .envs(&env)
        .output()
        .await;

    let _ = tokio::fs::remove_file(&tmp_path).await;

    let output = output_res.with_context(|| {
        format!(
            "Failed running '{}' regedit in prefix '{}'",
            wine_bin.display(),
            target_prefix.name
        )
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!(
            "regedit exited with status {} while importing into '{}': {}",
            output.status,
            target_prefix.name,
            stderr.trim()
        );
    }

    Ok(())
}

pub fn detect_prefix_username(prefix_dir: &Path, runner_type: RunnerKind) -> String {
    let users_dir = prefix_dir.join("drive_c").join("users");
    let preferred = match runner_type {
        RunnerKind::Proton => "steamuser".to_string(),
        RunnerKind::Wine => std::env::var("USER").unwrap_or_else(|_| "user".to_string()),
    };

    if users_dir.join(&preferred).is_dir() {
        return preferred;
    }

    if let Ok(entries) = fs::read_dir(&users_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.eq_ignore_ascii_case("Public") && !name.eq_ignore_ascii_case("default") {
                return name;
            }
        }
    }

    preferred
}

pub fn remap_prefix_savedata_path(
    path: &Path,
    src_prefix_dir: &Path,
    dst_prefix_dir: &Path,
    _src_user: &str,
    dst_user: &str,
) -> Option<PathBuf> {
    let rel = path.strip_prefix(src_prefix_dir).ok()?;
    let components: Vec<_> = rel.components().collect();
    if components.len() >= 3 {
        let c0 = components[0].as_os_str().to_string_lossy();
        let c1 = components[1].as_os_str().to_string_lossy();
        let c2 = components[2].as_os_str().to_string_lossy();
        if c0.eq_ignore_ascii_case("drive_c")
            && c1.eq_ignore_ascii_case("users")
            && !c2.eq_ignore_ascii_case("Public")
            && !c2.eq_ignore_ascii_case("default")
        {
            let mut remapped = dst_prefix_dir.join("drive_c").join("users").join(dst_user);
            for comp in &components[3..] {
                remapped.push(comp.as_os_str());
            }
            return Some(remapped);
        }
    }

    Some(dst_prefix_dir.join(rel))
}

fn copy_dir_recursive_no_symlinks(
    src_dir: &Path,
    dst_dir: &Path,
    excluded: &HashSet<String>,
) -> Result<usize> {
    if !src_dir.exists() {
        return Ok(0);
    }

    let meta = fs::symlink_metadata(src_dir)?;
    if meta.file_type().is_symlink() {
        anyhow::bail!(
            "Refusing to traverse symlink '{}' during prefix migration.",
            src_dir.display()
        );
    }

    fs::create_dir_all(dst_dir)
        .with_context(|| format!("Failed creating target directory {}", dst_dir.display()))?;

    let mut copied = 0usize;
    for entry in fs::read_dir(src_dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if excluded.contains(&name) || excluded.contains(&name.to_ascii_lowercase()) {
            continue;
        }

        let src_item = entry.path();
        let item_meta = fs::symlink_metadata(&src_item)?;
        if item_meta.file_type().is_symlink() {
            continue;
        }

        let dst_item = dst_dir.join(&name);
        if item_meta.is_dir() {
            copied += copy_dir_recursive_no_symlinks(&src_item, &dst_item, excluded)?;
        } else if item_meta.is_file() {
            fs::copy(&src_item, &dst_item).with_context(|| {
                format!(
                    "Failed copying savedata file '{}' -> '{}'",
                    src_item.display(),
                    dst_item.display()
                )
            })?;
            copied += 1;
        }
    }

    Ok(copied)
}

pub async fn migrate_game_between_prefixes(
    app_handle: &AppHandle,
    req: PrefixMigrationRequest,
) -> Result<PrefixMigrationResult> {
    if req.source_prefix.trim() == req.target_prefix.trim() {
        anyhow::bail!("Source and target prefixes must be different.");
    }

    let prefixes_store = PrefixesStore::new(app_handle)?;
    let src_prefix = prefixes_store
        .get(&req.source_prefix)?
        .ok_or_else(|| anyhow!("Source prefix '{}' not found.", req.source_prefix))?;
    let dst_prefix = prefixes_store
        .get(&req.target_prefix)?
        .ok_or_else(|| anyhow!("Target prefix '{}' not found.", req.target_prefix))?;

    let games_store = GamesStore::new(app_handle)?;
    let game = games_store
        .get(&req.game_id)
        .ok_or_else(|| anyhow!("Game '{}' not found.", req.game_id))?;

    let mut result = PrefixMigrationResult::default();
    let src_dir = PathBuf::from(&src_prefix.path);
    let dst_dir = PathBuf::from(&dst_prefix.path);

    if req.copy_registry {
        let chosen_key = req
            .registry_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| {
                let k = game.launch_config.registry_key.trim();
                if k.is_empty() {
                    None
                } else {
                    Some(k.to_string())
                }
            });

        if let Some(ref key_str) = chosen_key {
            let (reg_filename, hive_full, rel_key) = normalize_registry_key(key_str)?;
            let reg_file_path = src_dir.join(&reg_filename);
            if !reg_file_path.exists() {
                let msg = format!(
                    "Registry hive '{}' not found in source prefix '{}'.",
                    reg_filename, src_prefix.name
                );
                if !req.copy_savedata {
                    anyhow::bail!(msg);
                }
                result.warnings.push(msg);
            } else {
                let bytes = fs::read(&reg_file_path)?;
                let content = String::from_utf8_lossy(&bytes);
                if let Some(exported) = extract_reg_subtree(&content, &hive_full, &rel_key) {
                    import_reg_file_into_prefix(&dst_prefix, &exported).await?;
                    result.registry_copied = true;
                    result.registry_key_used = Some(key_str.clone());
                } else {
                    let msg = format!(
                        "Registry key '{}' was not found inside source prefix '{}'.",
                        key_str, src_prefix.name
                    );
                    if !req.copy_savedata {
                        anyhow::bail!(msg);
                    }
                    result.warnings.push(msg);
                }
            }
        } else if !req.copy_savedata {
            anyhow::bail!("No registry key provided or saved for this game.");
        } else {
            result
                .warnings
                .push("Skipped registry copy: no registry key specified.".to_string());
        }
    }

    if req.copy_savedata {
        let src_user = detect_prefix_username(&src_dir, src_prefix.runner_type);
        let dst_user = detect_prefix_username(&dst_dir, dst_prefix.runner_type);
        let src_canon = fs::canonicalize(&src_dir).unwrap_or_else(|_| src_dir.clone());

        match game.savedata.mode {
            SavedataMode::Folders => {
                for folder in &game.savedata.folders {
                    let raw = folder.path.trim();
                    if raw.is_empty() {
                        continue;
                    }
                    let src_path = PathBuf::from(raw);
                    let resolved_src = fs::canonicalize(&src_path).unwrap_or(src_path);
                    let mapped_opt = remap_prefix_savedata_path(
                        &resolved_src,
                        &src_canon,
                        &dst_dir,
                        &src_user,
                        &dst_user,
                    );
                    match mapped_opt {
                        Some(dst_path) => {
                            let excluded: HashSet<String> = folder
                                .excluded
                                .iter()
                                .flat_map(|e| [e.clone(), e.to_ascii_lowercase()])
                                .collect();
                            if resolved_src.exists() {
                                let count = copy_dir_recursive_no_symlinks(
                                    &resolved_src,
                                    &dst_path,
                                    &excluded,
                                )?;
                                result.files_copied += count;
                                result.dirs_mapped.push(format!(
                                    "{} -> {}",
                                    resolved_src.display(),
                                    dst_path.display()
                                ));
                            } else {
                                result.warnings.push(format!(
                                    "Savedata folder '{}' does not exist in source prefix.",
                                    resolved_src.display()
                                ));
                            }
                        }
                        None => {
                            result.warnings.push(format!(
                                "Skipped '{}' because it is outside the source prefix (already shared across prefixes).",
                                resolved_src.display()
                            ));
                        }
                    }
                }
            }
            SavedataMode::Files => {
                for group in &game.savedata.file_groups {
                    let raw_root = group.root.trim();
                    if raw_root.is_empty() {
                        continue;
                    }
                    let root_path = PathBuf::from(raw_root);
                    let resolved_root = fs::canonicalize(&root_path).unwrap_or(root_path);
                    match remap_prefix_savedata_path(
                        &resolved_root,
                        &src_canon,
                        &dst_dir,
                        &src_user,
                        &dst_user,
                    ) {
                        Some(dst_root) => {
                            fs::create_dir_all(&dst_root)?;
                            for rel_file in &group.files {
                                let src_file = resolved_root.join(rel_file);
                                if src_file.is_file() {
                                    let dst_file = dst_root.join(rel_file);
                                    if let Some(parent) = dst_file.parent() {
                                        fs::create_dir_all(parent)?;
                                    }
                                    fs::copy(&src_file, &dst_file)?;
                                    result.files_copied += 1;
                                }
                            }
                            result.dirs_mapped.push(format!(
                                "{} -> {}",
                                resolved_root.display(),
                                dst_root.display()
                            ));
                        }
                        None => {
                            result.warnings.push(format!(
                                "Skipped '{}' because it is outside the source prefix (already shared across prefixes).",
                                resolved_root.display()
                            ));
                        }
                    }
                }
            }
        }

        for extra in &req.extra_savedata_paths {
            let trimmed = extra.trim();
            if trimmed.is_empty() {
                continue;
            }
            let src_path = PathBuf::from(trimmed);
            let resolved_src = fs::canonicalize(&src_path).unwrap_or(src_path);
            match remap_prefix_savedata_path(
                &resolved_src,
                &src_canon,
                &dst_dir,
                &src_user,
                &dst_user,
            ) {
                Some(dst_path) => {
                    if resolved_src.is_dir() {
                        let count = copy_dir_recursive_no_symlinks(
                            &resolved_src,
                            &dst_path,
                            &HashSet::new(),
                        )?;
                        result.files_copied += count;
                        result.dirs_mapped.push(format!(
                            "{} -> {}",
                            resolved_src.display(),
                            dst_path.display()
                        ));
                    } else if resolved_src.is_file() {
                        if let Some(parent) = dst_path.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        fs::copy(&resolved_src, &dst_path)?;
                        result.files_copied += 1;
                        result.dirs_mapped.push(format!(
                            "{} -> {}",
                            resolved_src.display(),
                            dst_path.display()
                        ));
                    } else {
                        result.warnings.push(format!(
                            "Extra savedata path '{}' does not exist.",
                            resolved_src.display()
                        ));
                    }
                }
                None => {
                    result.warnings.push(format!(
                        "Skipped '{}' because it is outside the source prefix (already shared across prefixes).",
                        resolved_src.display()
                    ));
                }
            }
        }
    }

    if req.update_game_target {
        let reg_to_save = req
            .registry_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        games_store.update_game(&req.game_id, |g| {
            g.launch_config.target = LaunchTarget::Prefix(dst_prefix.name.clone());
            if g.launch_config.registry_key.trim().is_empty() {
                if let Some(ref k) = reg_to_save {
                    g.launch_config.registry_key = k.clone();
                }
            }
        })?;
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescapes_wine_reg_strings_and_utf16() {
        assert_eq!(
            unescape_wine_reg_string("Software\\\\Vendor\\\\\\x3042\\x3044"),
            "Software\\Vendor\\あい"
        );
        assert_eq!(
            unescape_wine_reg_string("C:\\\\Games\\\\\"Test\"\\nLine2"),
            "C:\\Games\\\"Test\"\nLine2"
        );
    }

    #[test]
    fn detects_registry_keys_and_skips_system_roots() {
        let user_reg = r#"WINE REGISTRY Version 2
;; All keys relative to \\User\\S-1-5-21-0-0-0-1000

[Software\\Microsoft\\Windows\\CurrentVersion] 1700000000
"ProgramFilesDir"="C:\\Program Files"

[Software\\Wine\\Drivers] 1700000000
"Graphics"="x11"

[Software\\ExampleStudio\\TsukihimeVN\\Options] 1700000001
#time=1db000000000000
"InstallDir"="Z:\\home\\deck\\Games\\TsukiRemake"
"Title"="\\x6708\\x59EB"
"#;

        let detected = detect_registry_keys_from_contents(
            Some(user_reg),
            None,
            "/home/deck/Games/TsukiRemake/tsuki.exe",
            "Tsukihime VN",
            Some("月姫"),
        );

        assert_eq!(detected.len(), 1);
        assert_eq!(detected[0].hive, "HKCU");
        assert_eq!(detected[0].key_path, "HKCU\\Software\\ExampleStudio\\TsukihimeVN");
        assert!(detected[0].score >= 160);
    }

    #[test]
    fn extracts_subtree_and_encodes_utf16le_bom() {
        let user_reg = r#"WINE REGISTRY Version 2

[Software\\OtherVendor\\Ignore] 1700000000
"Foo"="Bar"

[Software\\MyStudio\\MyVN] 1700000001
#time=123456
#arch=win64
"SavePath"="C:\\users\\steamuser\\Documents\\MyVN"

[Software\\MyStudio\\MyVN\\Video] 1700000002
"Volume"=dword:00000064
"#;

        let (_reg_file, hive_full, rel) = normalize_registry_key("HKCU\\Software\\MyStudio\\MyVN").unwrap();
        let exported = extract_reg_subtree(user_reg, &hive_full, &rel).unwrap();

        assert!(exported.starts_with("Windows Registry Editor Version 5.00\r\n\r\n"));
        assert!(exported.contains("[HKEY_CURRENT_USER\\Software\\MyStudio\\MyVN]"));
        assert!(exported.contains("[HKEY_CURRENT_USER\\Software\\MyStudio\\MyVN\\Video]"));
        assert!(!exported.contains("OtherVendor"));
        assert!(!exported.contains("#time="));
        assert!(!exported.contains("#arch="));

        let bom = encode_utf16le_with_bom(&exported);
        assert_eq!(&bom[..2], &[0xFF, 0xFE]);
    }

    #[test]
    fn remaps_prefix_savedata_paths_across_proton_and_wine_users() {
        let src_prefix = Path::new("/home/user/.local/share/tadoku/prefixes/proton-prefix");
        let dst_prefix = Path::new("/home/user/.local/share/tadoku/prefixes/wine-prefix");

        let inside_users = Path::new(
            "/home/user/.local/share/tadoku/prefixes/proton-prefix/drive_c/users/steamuser/AppData/Roaming/Key/Game",
        );
        let remapped = remap_prefix_savedata_path(
            inside_users,
            src_prefix,
            dst_prefix,
            "steamuser",
            "alice",
        )
        .unwrap();
        assert_eq!(
            remapped,
            Path::new(
                "/home/user/.local/share/tadoku/prefixes/wine-prefix/drive_c/users/alice/AppData/Roaming/Key/Game"
            )
        );

        let inside_programdata = Path::new(
            "/home/user/.local/share/tadoku/prefixes/proton-prefix/drive_c/ProgramData/Studio/Save",
        );
        let remapped_pd = remap_prefix_savedata_path(
            inside_programdata,
            src_prefix,
            dst_prefix,
            "steamuser",
            "alice",
        )
        .unwrap();
        assert_eq!(
            remapped_pd,
            Path::new(
                "/home/user/.local/share/tadoku/prefixes/wine-prefix/drive_c/ProgramData/Studio/Save"
            )
        );

        let outside = Path::new("/home/user/Games/MyVN/savedata");
        assert!(remap_prefix_savedata_path(
            outside,
            src_prefix,
            dst_prefix,
            "steamuser",
            "alice",
        )
        .is_none());
    }
}
