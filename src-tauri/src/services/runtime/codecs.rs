use crate::prelude::Result;
use crate::services::runtime::tasks::{run_cancellable_command, TaskEmitter};
use crate::services::stores::prefixes::PrefixArch;
use anyhow::Context;
use log::{debug, info};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri_plugin_http::reqwest;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

const VN_WINESTUFF_BASE: &str = "https://raw.githubusercontent.com/b-fission/vn_winestuff/master";
const LAVFILTERS_URL: &str =
    "https://github.com/Nevcairiel/LAVFilters/releases/download/0.77.2/LAVFilters-0.77.2-Installer.exe";
const USER_AGENT: &str = "tadokuHYPR/1.12.0";

pub const DGVOODOO_CONF: &str = "\
[General]\r\n\
OutputAPI = d3d11_fl11_0\r\n\
\r\n\
[Glide]\r\n\
3DfxWatermark = false\r\n\
3DfxSplashScreen = false\r\n\
\r\n\
[DirectX]\r\n\
dgVoodooWatermark = false\r\n";

pub const CODEC_ORDER: [&str; 7] = [
    "quartz2",
    "mciqtz32",
    "wmp11",
    "mf",
    "lavfilters",
    "quartz_dx",
    "xaudio29",
];

#[derive(Serialize, Debug, Clone)]
pub struct CodecInfo {
    pub id: String,
    pub name: String,
    pub description: String,
}

pub fn codec_catalog() -> Vec<CodecInfo> {
    vec![
        CodecInfo {
            id: "quartz2".into(),
            name: "Quartz2".into(),
            description: "DirectShow quartz2 filter pack for WMV/MPEG opening & ending videos".into(),
        },
        CodecInfo {
            id: "mciqtz32".into(),
            name: "MCI Quartz32".into(),
            description: "Native mciqtz32 and mciavi32 DLLs for older MCI video engines".into(),
        },
        CodecInfo {
            id: "wmp11".into(),
            name: "WMP 11".into(),
            description: "Windows Media Format 11 runtime (WMV/WMA playback)".into(),
        },
        CodecInfo {
            id: "mf".into(),
            name: "Media Foundation".into(),
            description: "Windows Media Foundation codecs (MP4/H.264/AAC playback)".into(),
        },
        CodecInfo {
            id: "lavfilters".into(),
            name: "LAV Filters".into(),
            description: "LAVFilters 0.77.2 DirectShow splitters & decoders + VKD3D copy".into(),
        },
        CodecInfo {
            id: "quartz_dx".into(),
            name: "Quartz DX + dgVoodoo2".into(),
            description: "Native DirectShow quartz/amstream/devenum paired with dgVoodoo2 ddraw".into(),
        },
        CodecInfo {
            id: "xaudio29".into(),
            name: "XAudio 2.9".into(),
            description: "Native xaudio2_9 and xaudio2_8 audio runtime DLLs".into(),
        },
    ]
}

pub fn normalize_codec_verbs(verbs: &[String]) -> Result<Vec<String>> {
    let mut requested = HashSet::new();
    for raw in verbs {
        for token in raw.split_whitespace() {
            let clean = token.trim().to_ascii_lowercase();
            if clean.is_empty() {
                continue;
            }
            if !CODEC_ORDER.contains(&clean.as_str()) {
                anyhow::bail!("Unknown codec verb '{}'", token);
            }
            requested.insert(clean);
        }
    }

    let ordered = CODEC_ORDER
        .iter()
        .filter(|verb| requested.contains(**verb))
        .map(|verb| (*verb).to_string())
        .collect();
    Ok(ordered)
}

pub fn clsid_inproc_server_key(arch: PrefixArch, clsid: &str) -> String {
    let wownode = match arch {
        PrefixArch::Win64 => "\\Wow6432Node",
        PrefixArch::Win32 => "",
    };
    format!(
        "HKLM\\Software{}\\Classes\\CLSID\\{{{}}}\\InprocServer32",
        wownode, clsid
    )
}

fn sysdir_name(arch: PrefixArch) -> &'static str {
    match arch {
        PrefixArch::Win64 => "syswow64",
        PrefixArch::Win32 => "system32",
    }
}

fn detect_prefix_arch(prefix_path: &Path) -> Result<PrefixArch> {
    let sys32 = prefix_path.join("drive_c").join("windows").join("system32");
    if !sys32.is_dir() {
        anyhow::bail!(
            "Prefix '{}' is not initialized yet (missing drive_c/windows/system32).",
            prefix_path.display()
        );
    }
    if prefix_path
        .join("drive_c")
        .join("windows")
        .join("syswow64")
        .is_dir()
    {
        Ok(PrefixArch::Win64)
    } else {
        Ok(PrefixArch::Win32)
    }
}

fn resolve_wine64_bin(wine_bin: &Path) -> PathBuf {
    let candidate = wine_bin.with_file_name("wine64");
    if candidate.exists() {
        candidate
    } else {
        wine_bin.to_path_buf()
    }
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
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{:02x}", b);
    }
    Ok(hex)
}

async fn ensure_cached_asset(
    client: &reqwest::Client,
    cache_root: &Path,
    subdir: &str,
    filename: &str,
    url: &str,
    expected_sha256: &str,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<PathBuf> {
    let target_dir = cache_root.join(subdir);
    tokio::fs::create_dir_all(&target_dir).await?;
    let target_path = target_dir.join(filename);

    if target_path.is_file() {
        let path_clone = target_path.clone();
        let actual = tokio::task::spawn_blocking(move || compute_sha256_hex(&path_clone))
            .await
            .context("SHA-256 task panicked")??;
        if actual.eq_ignore_ascii_case(expected_sha256) {
            emitter.log("info", format!("Using cached codec asset {}/{}", subdir, filename));
            return Ok(target_path);
        }
        emitter.log(
            "warn",
            format!(
                "Cached codec asset {}/{} failed SHA-256 check; re-downloading...",
                subdir, filename
            ),
        );
        let _ = tokio::fs::remove_file(&target_path).await;
    }

    if cancel.is_cancelled() {
        anyhow::bail!("Codec installation cancelled");
    }

    emitter.log("info", format!("Downloading {}/{}...", subdir, filename));
    let part_path = target_dir.join(format!("{}.download", filename));

    let download_result: Result<()> = async {
        let mut resp = client
            .get(url)
            .send()
            .await
            .with_context(|| format!("Failed downloading {}", url))?;

        if !resp.status().is_success() {
            anyhow::bail!("HTTP {} while downloading {}", resp.status(), url);
        }

        let mut file = tokio::fs::File::create(&part_path).await?;
        loop {
            let chunk_opt = tokio::select! {
                _ = cancel.cancelled() => anyhow::bail!("Codec download cancelled"),
                res = resp.chunk() => res.context("Error reading codec download stream")?,
            };
            let Some(chunk) = chunk_opt else {
                break;
            };
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        Ok(())
    }
    .await;

    if let Err(err) = download_result {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(err);
    }

    let part_clone = part_path.clone();
    let actual = tokio::task::spawn_blocking(move || compute_sha256_hex(&part_clone))
        .await
        .context("SHA-256 verification panicked")??;

    if !actual.eq_ignore_ascii_case(expected_sha256) {
        let _ = tokio::fs::remove_file(&part_path).await;
        anyhow::bail!(
            "SHA-256 mismatch on {}/{}: expected {}, got {}",
            subdir,
            filename,
            expected_sha256,
            actual
        );
    }

    tokio::fs::rename(&part_path, &target_path).await?;
    Ok(target_path)
}

async fn ensure_vn_asset(
    client: &reqwest::Client,
    cache_root: &Path,
    subdir: &str,
    filename: &str,
    expected_sha256: &str,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<PathBuf> {
    let url = format!("{}/{}/{}", VN_WINESTUFF_BASE, subdir, filename);
    ensure_cached_asset(
        client,
        cache_root,
        subdir,
        filename,
        &url,
        expected_sha256,
        cancel,
        emitter,
    )
    .await
}

pub fn extract_zip_safely(zip_path: &Path, dest_dir: &Path) -> Result<()> {
    if dest_dir.exists() {
        fs::remove_dir_all(dest_dir)?;
    }
    fs::create_dir_all(dest_dir)?;

    let file = File::open(zip_path)
        .with_context(|| format!("Failed to open zip archive {}", zip_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("Failed to parse zip archive {}", zip_path.display()))?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel_path) = entry.enclosed_name() else {
            anyhow::bail!("Unsafe entry path detected inside {}", zip_path.display());
        };
        let out_path = dest_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut outfile = File::create(&out_path)?;
            io::copy(&mut entry, &mut outfile)?;
        }
    }

    Ok(())
}

async fn run_wine_cmd(
    bin: &Path,
    args: &[&str],
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<String> {
    debug!("Running Wine codec command: {} {:?}", bin.display(), args);
    let mut wine_env = env.clone();
    wine_env.insert("WINEDEBUG".into(), "-all".into());
    run_cancellable_command(bin, args, &wine_env, cancel, emitter).await
}

async fn override_dll(
    wine_bin: &Path,
    env: &HashMap<String, String>,
    dll: &str,
    mode: Option<&str>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let mut args = vec![
        "reg",
        "add",
        r"HKCU\Software\Wine\DllOverrides",
        "/f",
        "/t",
        "REG_SZ",
        "/v",
        dll,
    ];
    if let Some(m) = mode {
        args.push("/d");
        args.push(m);
    }
    run_wine_cmd(wine_bin, &args, env, cancel, emitter).await?;
    Ok(())
}

async fn disable_winegstreamer(
    wine_bin: &Path,
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    for dll in ["winegstreamer", "ir50_32", "wmvcore"] {
        override_dll(wine_bin, env, dll, None, cancel, emitter).await?;
    }
    Ok(())
}

async fn set_class_dll_32(
    wine_bin: &Path,
    env: &HashMap<String, String>,
    arch: PrefixArch,
    clsid: &str,
    dll_win_path: &str,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let key = clsid_inproc_server_key(arch, clsid);
    run_wine_cmd(
        wine_bin,
        &["reg", "add", &key, "/f", "/t", "REG_SZ", "/ve", "/d", dll_win_path],
        env,
        cancel,
        emitter,
    )
    .await?;
    Ok(())
}

async fn get_windows_ver(
    wine_bin: &Path,
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> String {
    match run_wine_cmd(wine_bin, &["winecfg", "-v"], env, cancel, emitter).await {
        Ok(output) => output
            .lines()
            .map(str::trim)
            .find(|line| line.to_ascii_lowercase().starts_with("win"))
            .map(str::to_string)
            .unwrap_or_else(|| String::from("win10")),
        Err(_) => String::from("win10"),
    }
}

async fn set_windows_ver(
    wine_bin: &Path,
    env: &HashMap<String, String>,
    arch: PrefixArch,
    req_ver: &str,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let effective = if req_ver == "winxp" && arch == PrefixArch::Win64 {
        "winxp64"
    } else {
        req_ver
    };
    run_wine_cmd(wine_bin, &["winecfg", "-v", effective], env, cancel, emitter).await?;
    Ok(())
}

fn copy_all_files_in_dir(src_dir: &Path, dst_dir: &Path) -> Result<()> {
    fs::create_dir_all(dst_dir)?;
    for entry in fs::read_dir(src_dir)
        .with_context(|| format!("Failed to read directory {}", src_dir.display()))?
    {
        let entry = entry?;
        let src = entry.path();
        if src.is_file() {
            let dst = dst_dir.join(entry.file_name());
            fs::copy(&src, &dst).with_context(|| {
                format!("Failed copying {} to {}", src.display(), dst.display())
            })?;
        }
    }
    Ok(())
}

fn copy_wine_vkd3d_files(
    wine_bin: &Path,
    prefix_path: &Path,
    arch: PrefixArch,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let Some(wine_base) = wine_bin.parent().and_then(|p| p.parent()) else {
        return Ok(());
    };
    let sysdir = sysdir_name(arch);
    let marker = wine_base.join("lib").join("vkd3d").join("libvkd3d-1.dll");
    let target_marker = prefix_path
        .join("drive_c")
        .join("windows")
        .join(sysdir)
        .join("libvkd3d-1.dll");

    if marker.is_file() && !target_marker.is_file() {
        emitter.log("info", "Copying Wine libvkd3d DLLs into prefix...");
        let src32 = wine_base.join("lib").join("vkd3d");
        let dst32 = prefix_path.join("drive_c").join("windows").join(sysdir);
        for entry in fs::read_dir(&src32)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("dll") {
                fs::copy(&path, dst32.join(entry.file_name()))?;
            }
        }

        if arch == PrefixArch::Win64 {
            let src64 = wine_base.join("lib64").join("vkd3d");
            let dst64 = prefix_path.join("drive_c").join("windows").join("system32");
            if src64.is_dir() {
                for entry in fs::read_dir(&src64)? {
                    let entry = entry?;
                    let path = entry.path();
                    if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("dll") {
                        fs::copy(&path, dst64.join(entry.file_name()))?;
                    }
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn install_quartz2(
    client: &reqwest::Client,
    cache_root: &Path,
    prefix_path: &Path,
    arch: PrefixArch,
    wine_bin: &Path,
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let sysdir = sysdir_name(arch);
    let dest = prefix_path.join("drive_c").join("windows").join(sysdir);

    let amstream = ensure_vn_asset(
        client,
        cache_root,
        "quartz2",
        "amstream.dll",
        "26012b03ad7c0802a2f26bf89c6510a78f6f4ae44d5e5eed164e22db7db334f0",
        cancel,
        emitter,
    )
    .await?;
    let devenum = ensure_vn_asset(
        client,
        cache_root,
        "quartz2",
        "devenum.dll",
        "ed55a2ab8ab2675f277bedae94d30e0fb4e0174e92014c0b95d51e9a6379c301",
        cancel,
        emitter,
    )
    .await?;
    let quartz2 = ensure_vn_asset(
        client,
        cache_root,
        "quartz2",
        "quartz2.dll",
        "fa52a0d0647413deeef57c5cb632f73a97a48588c16877fc1cc66404c3c21a2b",
        cancel,
        emitter,
    )
    .await?;

    disable_winegstreamer(wine_bin, env, cancel, emitter).await?;
    for dll in ["amstream", "devenum", "quartz"] {
        override_dll(wine_bin, env, dll, Some("native,builtin"), cancel, emitter).await?;
    }

    fs::create_dir_all(&dest)?;
    fs::copy(&quartz2, dest.join("quartz2.dll"))?;
    fs::copy(&amstream, dest.join("amstream.dll"))?;
    fs::copy(&devenum, dest.join("devenum.dll"))?;

    let devenum_win = format!("c:/windows/{}/devenum.dll", sysdir);
    let quartz2_win = format!("c:/windows/{}/quartz2.dll", sysdir);
    run_wine_cmd(wine_bin, &["regsvr32.exe", "/s", &devenum_win], env, cancel, emitter).await?;
    run_wine_cmd(wine_bin, &["regsvr32.exe", "/s", &quartz2_win], env, cancel, emitter).await?;

    let quartz_win = format!("c:\\windows\\{}\\quartz.dll", sysdir);
    for clsid in [
        "79376820-07D0-11CF-A24D-0020AFD79767",
        "6BC1CFFA-8FC1-4261-AC22-CFB4CC38DB50",
        "70E102B0-5556-11CE-97C0-00AA0055595A",
        "51B4ABF3-748F-4E3B-A276-C828330E926A",
        "B87BEB7B-8D29-423F-AE4D-6582C10175AC",
    ] {
        set_class_dll_32(wine_bin, env, arch, clsid, &quartz_win, cancel, emitter).await?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn install_mciqtz32(
    client: &reqwest::Client,
    cache_root: &Path,
    prefix_path: &Path,
    arch: PrefixArch,
    wine_bin: &Path,
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let sysdir = sysdir_name(arch);
    let dest = prefix_path.join("drive_c").join("windows").join(sysdir);

    let mciqtz32 = ensure_vn_asset(
        client,
        cache_root,
        "mciqtz32",
        "mciqtz32.dll",
        "43d131bfd6884e2d8d0317aabaf0564e36937347ab43feccfc2b1c9d38c8527b",
        cancel,
        emitter,
    )
    .await?;
    let mciavi32 = ensure_vn_asset(
        client,
        cache_root,
        "mciqtz32",
        "mciavi32.dll",
        "1671e341a26430ae056271dd74e2ddb0646f348870ce23c9c79e9abe98ef7d14",
        cancel,
        emitter,
    )
    .await?;

    fs::create_dir_all(&dest)?;
    fs::copy(&mciqtz32, dest.join("mciqtz32.dll"))?;
    fs::copy(&mciavi32, dest.join("mciavi32.dll"))?;

    disable_winegstreamer(wine_bin, env, cancel, emitter).await?;
    override_dll(wine_bin, env, "mciqtz32", Some("native"), cancel, emitter).await?;
    override_dll(wine_bin, env, "mciavi32", Some("native"), cancel, emitter).await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn install_wmp11(
    client: &reqwest::Client,
    cache_root: &Path,
    prefix_path: &Path,
    arch: PrefixArch,
    wine_bin: &Path,
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let (fname, hash) = match arch {
        PrefixArch::Win32 => (
            "wmfdist11.exe",
            "ddfea7b588200d8bb021dbf1716efb9f63029a0dd016d4c12db89734852e528d",
        ),
        PrefixArch::Win64 => (
            "wmfdist11-64.exe",
            "eba63fa648016f3801e503fc91d9572b82aeb0409e73c27de0b4fbc51e81e505",
        ),
    };

    let installer =
        ensure_vn_asset(client, cache_root, "wmp11", fname, hash, cancel, emitter).await?;

    let prev_osver = get_windows_ver(wine_bin, env, cancel, emitter).await;
    set_windows_ver(wine_bin, env, arch, "winxp", cancel, emitter).await?;

    let install_res: Result<()> = async {
        disable_winegstreamer(wine_bin, env, cancel, emitter).await?;
        for dll in ["qasf", "wmvcore", "wmvdecod", "wmadmod", "wmasf"] {
            override_dll(wine_bin, env, dll, Some("native"), cancel, emitter).await?;
        }

        let sysdir_path = prefix_path
            .join("drive_c")
            .join("windows")
            .join(sysdir_name(arch));
        for dll in ["qasf.dll", "wmasf.dll", "wmvcore.dll", "wmadmod.dll"] {
            let p = sysdir_path.join(dll);
            if p.exists() {
                let _ = fs::remove_file(&p);
            }
        }

        let installer_str = installer.to_string_lossy().into_owned();
        run_wine_cmd(wine_bin, &[&installer_str, "/q"], env, cancel, emitter).await?;
        Ok(())
    }
    .await;

    let _ = set_windows_ver(wine_bin, env, arch, &prev_osver, cancel, emitter).await;
    install_res
}

#[allow(clippy::too_many_arguments)]
async fn install_mf(
    client: &reqwest::Client,
    cache_root: &Path,
    prefix_path: &Path,
    arch: PrefixArch,
    wine_bin: &Path,
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let sysdir = sysdir_name(arch);
    let override_dlls = [
        "colorcnv",
        "dxva2",
        "evr",
        "mf",
        "mferror",
        "mfplat",
        "mfplay",
        "mfreadwrite",
        "mp4sdecd",
        "msmpeg2adec",
        "msmpeg2vdec",
        "sqmapi",
        "wmadmod",
        "wmvdecod",
    ];
    let register_dlls = [
        "colorcnv",
        "evr",
        "mp4sdecd",
        "msmpeg2adec",
        "msmpeg2vdec",
        "wmadmod",
        "wmvdecod",
    ];

    let mf32_zip = ensure_vn_asset(
        client,
        cache_root,
        "mf",
        "mf32.zip",
        "7d8e909178f2c56f65e2f9668ef939e644403a844fc75ce7a3f920c8d489bda0",
        cancel,
        emitter,
    )
    .await?;

    let temp_dir = cache_root.join("mf").join(format!("tmp-{}", uuid::Uuid::new_v4()));
    let result: Result<()> = async {
        let zip_clone = mf32_zip.clone();
        let temp_clone = temp_dir.clone();
        tokio::task::spawn_blocking(move || extract_zip_safely(&zip_clone, &temp_clone))
            .await
            .context("mf32 extraction panicked")??;

        let dest32 = prefix_path.join("drive_c").join("windows").join(sysdir);
        copy_all_files_in_dir(&temp_dir.join("syswow64"), &dest32)?;

        disable_winegstreamer(wine_bin, env, cancel, emitter).await?;
        for dll in override_dlls {
            override_dll(wine_bin, env, dll, Some("native"), cancel, emitter).await?;
        }

        let reg_exe_32 = format!("c:/windows/{}/reg.exe", sysdir);
        let mf_reg = temp_dir.join("mf.reg").to_string_lossy().into_owned();
        let wmf_reg = temp_dir.join("wmf.reg").to_string_lossy().into_owned();
        run_wine_cmd(wine_bin, &[&reg_exe_32, "import", &mf_reg], env, cancel, emitter).await?;
        run_wine_cmd(wine_bin, &[&reg_exe_32, "import", &wmf_reg], env, cancel, emitter).await?;

        let regsvr_32 = format!("c:/windows/{}/regsvr32.exe", sysdir);
        for dll in register_dlls {
            let target = format!("c:/windows/{}/{}.dll", sysdir, dll);
            run_wine_cmd(wine_bin, &[&regsvr_32, "/s", &target], env, cancel, emitter).await?;
        }

        if arch == PrefixArch::Win64 {
            let mf64_zip = ensure_vn_asset(
                client,
                cache_root,
                "mf",
                "mf64.zip",
                "528cea0283db362a35555cd616a621f1cfa2e39be3be65f38487ebf22cf4da11",
                cancel,
                emitter,
            )
            .await?;

            let zip64_clone = mf64_zip.clone();
            let temp64_clone = temp_dir.clone();
            tokio::task::spawn_blocking(move || extract_zip_safely(&zip64_clone, &temp64_clone))
                .await
                .context("mf64 extraction panicked")??;

            let dest64 = prefix_path.join("drive_c").join("windows").join("system32");
            copy_all_files_in_dir(&temp_dir.join("system32"), &dest64)?;

            let wine64_bin = resolve_wine64_bin(wine_bin);
            let mf_reg_64 = temp_dir.join("mf.reg").to_string_lossy().into_owned();
            let wmf_reg_64 = temp_dir.join("wmf.reg").to_string_lossy().into_owned();
            run_wine_cmd(
                &wine64_bin,
                &["c:/windows/system32/reg.exe", "import", &mf_reg_64],
                env,
                cancel,
                emitter,
            )
            .await?;
            run_wine_cmd(
                &wine64_bin,
                &["c:/windows/system32/reg.exe", "import", &wmf_reg_64],
                env,
                cancel,
                emitter,
            )
            .await?;

            for dll in register_dlls {
                let target = format!("c:/windows/system32/{}.dll", dll);
                run_wine_cmd(
                    &wine64_bin,
                    &["c:/windows/system32/regsvr32.exe", "/s", &target],
                    env,
                    cancel,
                    emitter,
                )
                .await?;
            }
        }

        Ok(())
    }
    .await;

    let _ = fs::remove_dir_all(&temp_dir);
    result
}

#[allow(clippy::too_many_arguments)]
async fn install_lavfilters(
    client: &reqwest::Client,
    cache_root: &Path,
    prefix_path: &Path,
    arch: PrefixArch,
    wine_bin: &Path,
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let fname = "LAVFilters-0.77.2-Installer.exe";
    let installer = ensure_cached_asset(
        client,
        cache_root,
        "lavfilters",
        fname,
        LAVFILTERS_URL,
        "3bf333bae56f9856fb7db96ce2410df1da3958ac6a9fd5ac965d33c7af6f27d7",
        cancel,
        emitter,
    )
    .await?;

    copy_wine_vkd3d_files(wine_bin, prefix_path, arch, emitter)?;

    let installer_str = installer.to_string_lossy().into_owned();
    run_wine_cmd(
        wine_bin,
        &[
            &installer_str,
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/SP-",
        ],
        env,
        cancel,
        emitter,
    )
    .await?;

    for fmt in ["wma", "wmapro", "wmalossless"] {
        run_wine_cmd(
            wine_bin,
            &[
                "reg",
                "add",
                r"HKCU\Software\LAV\Audio\Formats",
                "/f",
                "/t",
                "REG_DWORD",
                "/v",
                fmt,
                "/d",
                "1",
            ],
            env,
            cancel,
            emitter,
        )
        .await?;
    }

    run_wine_cmd(
        wine_bin,
        &[
            "reg",
            "add",
            r"HKCU\Software\LAV\Video\Output",
            "/f",
            "/t",
            "REG_DWORD",
            "/v",
            "yuy2",
            "/d",
            "0",
        ],
        env,
        cancel,
        emitter,
    )
    .await?;

    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn install_quartz_dx(
    client: &reqwest::Client,
    cache_root: &Path,
    prefix_path: &Path,
    arch: PrefixArch,
    wine_bin: &Path,
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let sysdir = sysdir_name(arch);
    let dest = prefix_path.join("drive_c").join("windows").join(sysdir);

    let amstream = ensure_vn_asset(
        client,
        cache_root,
        "quartz_dx",
        "amstream.dll",
        "0e87db588c7740c7c8e9d19af9b4843e497759300888445388ff915c5ccd145c",
        cancel,
        emitter,
    )
    .await?;
    let devenum = ensure_vn_asset(
        client,
        cache_root,
        "quartz_dx",
        "devenum.dll",
        "ab49f2ebb9f99b640c14a4a1d830b35685aa758c7b1f5c62d77fdb6e09081387",
        cancel,
        emitter,
    )
    .await?;
    let quartz = ensure_vn_asset(
        client,
        cache_root,
        "quartz_dx",
        "quartz.dll",
        "a378764866d8dd280e63dda4e62c5b10626cf46a230768fb24c3c3d5f7263b87",
        cancel,
        emitter,
    )
    .await?;

    fs::create_dir_all(&dest)?;
    fs::copy(&amstream, dest.join("amstream.dll"))?;
    fs::copy(&devenum, dest.join("devenum.dll"))?;
    fs::copy(&quartz, dest.join("quartz.dll"))?;

    disable_winegstreamer(wine_bin, env, cancel, emitter).await?;
    for dll in ["amstream", "devenum", "quartz"] {
        override_dll(wine_bin, env, dll, Some("native,builtin"), cancel, emitter).await?;
        let target = format!("c:/windows/{}/{}.dll", sysdir, dll);
        let regsvr = format!("c:/windows/{}/regsvr32.exe", sysdir);
        run_wine_cmd(wine_bin, &[&regsvr, "/s", &target], env, cancel, emitter).await?;
    }

    let dgvoodoo_zip = ensure_vn_asset(
        client,
        cache_root,
        "dgvoodoo2",
        "dgVoodoo2_8_1.zip",
        "15f95a5c163f74105a03479fb2e868c04c432680e0892bf559198a93a7cd1c25",
        cancel,
        emitter,
    )
    .await?;

    let temp_dir = cache_root
        .join("dgvoodoo2")
        .join(format!("tmp-{}", uuid::Uuid::new_v4()));

    let dg_res: Result<()> = async {
        let zip_clone = dgvoodoo_zip.clone();
        let temp_clone = temp_dir.clone();
        tokio::task::spawn_blocking(move || extract_zip_safely(&zip_clone, &temp_clone))
            .await
            .context("dgVoodoo2 extraction panicked")??;

        let ddraw_src = temp_dir.join("MS").join("x86").join("DDraw.dll");
        if !ddraw_src.is_file() {
            anyhow::bail!("Expected MS/x86/DDraw.dll not found inside dgVoodoo2 archive");
        }
        fs::copy(&ddraw_src, dest.join("ddraw.dll"))?;
        fs::write(dest.join("dgVoodoo.conf"), DGVOODOO_CONF.as_bytes())?;
        override_dll(wine_bin, env, "ddraw", Some("native"), cancel, emitter).await?;
        Ok(())
    }
    .await;

    let _ = fs::remove_dir_all(&temp_dir);
    dg_res
}

#[allow(clippy::too_many_arguments)]
async fn install_xaudio29(
    client: &reqwest::Client,
    cache_root: &Path,
    prefix_path: &Path,
    arch: PrefixArch,
    wine_bin: &Path,
    env: &HashMap<String, String>,
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<()> {
    let sysdir = sysdir_name(arch);
    let dest = prefix_path.join("drive_c").join("windows").join(sysdir);

    let xaudio = ensure_vn_asset(
        client,
        cache_root,
        "xaudio29",
        "xaudio2_9.dll",
        "667787326dd6cc94f16e332fd271d15aabe1aba2003964986c8ac56de07d5b57",
        cancel,
        emitter,
    )
    .await?;

    fs::create_dir_all(&dest)?;
    fs::copy(&xaudio, dest.join("xaudio2_9.dll"))?;
    fs::copy(&xaudio, dest.join("xaudio2_8.dll"))?;

    override_dll(wine_bin, env, "xaudio2_9", Some("native"), cancel, emitter).await?;
    override_dll(wine_bin, env, "xaudio2_8", Some("native"), cancel, emitter).await?;
    Ok(())
}

pub async fn install_codecs(
    prefix_path: &Path,
    wine_bin: &Path,
    cache_root: &Path,
    base_env: &HashMap<String, String>,
    verbs: &[String],
    cancel: &CancellationToken,
    emitter: &TaskEmitter<'_>,
) -> Result<Vec<String>> {
    let ordered = normalize_codec_verbs(verbs)?;
    if ordered.is_empty() {
        return Ok(Vec::new());
    }

    if !wine_bin.exists() {
        anyhow::bail!("Wine executable not found at {}", wine_bin.display());
    }

    let arch = detect_prefix_arch(prefix_path)?;
    let mut env = base_env.clone();
    env.insert(
        "WINEPREFIX".into(),
        prefix_path.to_string_lossy().into_owned(),
    );
    env.insert(
        "WINEARCH".into(),
        match arch {
            PrefixArch::Win64 => "win64".into(),
            PrefixArch::Win32 => "win32".into(),
        },
    );

    // End any prior session cleanly before mutating DLLs/registry
    let _ = run_wine_cmd(wine_bin, &["wineboot", "-e"], &env, cancel, emitter).await;

    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(20))
        .build()
        .context("Failed building HTTP client for codecs")?;

    let mut installed = Vec::new();
    for verb in &ordered {
        if cancel.is_cancelled() {
            anyhow::bail!("Codec installation cancelled");
        }
        info!("Installing codec '{}' into {}", verb, prefix_path.display());
        emitter.log("info", format!("=== Installing codec: {} ===", verb));

        match verb.as_str() {
            "quartz2" => {
                install_quartz2(&client, cache_root, prefix_path, arch, wine_bin, &env, cancel, emitter)
                    .await?
            }
            "mciqtz32" => {
                install_mciqtz32(&client, cache_root, prefix_path, arch, wine_bin, &env, cancel, emitter)
                    .await?
            }
            "wmp11" => {
                install_wmp11(&client, cache_root, prefix_path, arch, wine_bin, &env, cancel, emitter)
                    .await?
            }
            "mf" => {
                install_mf(&client, cache_root, prefix_path, arch, wine_bin, &env, cancel, emitter)
                    .await?
            }
            "lavfilters" => {
                install_lavfilters(
                    &client,
                    cache_root,
                    prefix_path,
                    arch,
                    wine_bin,
                    &env,
                    cancel,
                    emitter,
                )
                .await?
            }
            "quartz_dx" => {
                install_quartz_dx(&client, cache_root, prefix_path, arch, wine_bin, &env, cancel, emitter)
                    .await?
            }
            "xaudio29" => {
                install_xaudio29(&client, cache_root, prefix_path, arch, wine_bin, &env, cancel, emitter)
                    .await?
            }
            other => anyhow::bail!("Unsupported codec verb '{}'", other),
        }

        installed.push(verb.clone());
    }

    Ok(installed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn normalizes_and_orders_codec_verbs() {
        let input = vec![
            "xaudio29".into(),
            "mf wmp11".into(),
            "quartz2".into(),
            "wmp11".into(),
        ];
        let normalized = normalize_codec_verbs(&input).unwrap();
        assert_eq!(normalized, vec!["quartz2", "wmp11", "mf", "xaudio29"]);

        assert!(normalize_codec_verbs(&["invalid_verb".into()]).is_err());
    }

    #[test]
    fn generates_clsid_registry_keys_for_win32_and_win64() {
        let clsid = "79376820-07D0-11CF-A24D-0020AFD79767";
        assert_eq!(
            clsid_inproc_server_key(PrefixArch::Win64, clsid),
            r"HKLM\Software\Wow6432Node\Classes\CLSID\{79376820-07D0-11CF-A24D-0020AFD79767}\InprocServer32"
        );
        assert_eq!(
            clsid_inproc_server_key(PrefixArch::Win32, clsid),
            r"HKLM\Software\Classes\CLSID\{79376820-07D0-11CF-A24D-0020AFD79767}\InprocServer32"
        );
    }

    #[test]
    fn verifies_sha256_and_extracts_zip_safely() {
        let base =
            std::env::temp_dir().join(format!("tadoku-codec-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();

        let sample = base.join("hello.txt");
        fs::write(&sample, b"hello").unwrap();
        assert_eq!(
            compute_sha256_hex(&sample).unwrap(),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );

        let zip_path = base.join("test.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("MS/x86/DDraw.dll", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"MZ").unwrap();
            zw.finish().unwrap();
        }

        let extract_dir = base.join("out");
        extract_zip_safely(&zip_path, &extract_dir).unwrap();
        assert_eq!(
            fs::read(extract_dir.join("MS/x86/DDraw.dll")).unwrap(),
            b"MZ"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
