use crate::prelude::Result;
use crate::services::state::ManagedState;
use anyhow::{anyhow, Context};
use chrono::{DateTime, Utc};
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use tauri_plugin_http::reqwest;
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;
use url::form_urlencoded;

const USER_AGENT: &str = "tadokuHYPR/1.12.0";
const DEVICE_CODE_URL: &str = "https://oauth2.googleapis.com/device/code";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const DRIVE_FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
const DRIVE_UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3/files";
const DRIVE_ABOUT_URL: &str = "https://www.googleapis.com/drive/v3/about";
const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const DEFAULT_ROOT_FOLDER: &str = "TadokuHYPR";

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct GdriveCredentialsFile {
    pub client_secret: String,
    pub refresh_token: String,
    pub account_email: Option<String>,
    pub account_name: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GdriveAuthStatus {
    pub connected: bool,
    pub has_client_id: bool,
    pub has_client_secret: bool,
    pub account_email: Option<String>,
    pub account_name: Option<String>,
    pub root_folder: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct DeviceCodeInfo {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone)]
pub struct RemoteDriveFile {
    pub id: String,
    #[allow(dead_code)]
    pub name: String,
    pub modified_time_secs: f64,
    #[allow(dead_code)]
    pub size: u64,
}

#[derive(Default)]
struct GdriveTokenCache {
    access_token: Option<String>,
    expires_at_epoch: i64,
    root_folder_name: Option<String>,
    root_folder_id: Option<String>,
}

pub struct GdriveClientState {
    inner: AsyncMutex<GdriveTokenCache>,
}

impl Default for GdriveClientState {
    fn default() -> Self {
        Self::new()
    }
}

impl GdriveClientState {
    pub fn new() -> Self {
        Self {
            inner: AsyncMutex::new(GdriveTokenCache::default()),
        }
    }

    pub async fn invalidate_cache(&self) {
        let mut guard = self.inner.lock().await;
        guard.access_token = None;
        guard.expires_at_epoch = 0;
        guard.root_folder_name = None;
        guard.root_folder_id = None;
    }

    pub async fn invalidate_root_folder_cache(&self) {
        let mut guard = self.inner.lock().await;
        guard.root_folder_name = None;
        guard.root_folder_id = None;
    }
}

pub fn build_http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(45))
        .build()
        .context("Failed to build Google Drive HTTP client")
}

fn credentials_file_path(app_handle: &AppHandle) -> Result<PathBuf> {
    let base = app_handle
        .path()
        .app_local_data_dir()
        .context("Failed to resolve app_local_data_dir")?;
    Ok(base.join("gdrive_auth.json"))
}

pub fn load_credentials(app_handle: &AppHandle) -> Result<GdriveCredentialsFile> {
    let path = credentials_file_path(app_handle)?;
    if !path.exists() {
        return Ok(GdriveCredentialsFile::default());
    }
    let content = fs::read_to_string(&path)
        .with_context(|| format!("Failed to read '{}'", path.display()))?;
    if content.trim().is_empty() {
        return Ok(GdriveCredentialsFile::default());
    }
    let creds: GdriveCredentialsFile = serde_json::from_str(&content)
        .with_context(|| format!("Failed to parse '{}'", path.display()))?;
    Ok(creds)
}

pub fn save_credentials(app_handle: &AppHandle, creds: &GdriveCredentialsFile) -> Result<()> {
    let path = credentials_file_path(app_handle)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(creds)
        .context("Failed to serialize Google Drive credentials")?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)
        .with_context(|| format!("Failed to write '{}'", tmp.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }

    fs::rename(&tmp, &path)
        .with_context(|| format!("Failed to commit '{}'", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }

    Ok(())
}

pub fn normalized_root_folder_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_ROOT_FOLDER.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn is_logged_in(app_handle: &AppHandle) -> bool {
    load_credentials(app_handle)
        .map(|c| !c.refresh_token.trim().is_empty())
        .unwrap_or(false)
}

pub fn get_auth_status(app_handle: &AppHandle) -> Result<GdriveAuthStatus> {
    let (client_id, root_folder) = {
        let managed = app_handle.state::<ManagedState>();
        let lock = managed.lock()?;
        (
            lock.settings.savedata.gdrive_client_id.trim().to_string(),
            normalized_root_folder_name(&lock.settings.savedata.gdrive_root_folder),
        )
    };
    let creds = load_credentials(app_handle)?;
    Ok(GdriveAuthStatus {
        connected: !creds.refresh_token.trim().is_empty(),
        has_client_id: !client_id.is_empty(),
        has_client_secret: !creds.client_secret.trim().is_empty(),
        account_email: creds.account_email,
        account_name: creds.account_name,
        root_folder,
    })
}

pub async fn save_client_credentials(
    app_handle: &AppHandle,
    client_id: String,
    client_secret: Option<String>,
) -> Result<GdriveAuthStatus> {
    let clean_id = client_id.trim().to_string();
    {
        let managed = app_handle.state::<ManagedState>();
        let mut lock = managed.lock()?;
        lock.update_settings(app_handle, |s| {
            s.savedata.gdrive_client_id = clean_id;
        })?;
    }

    if let Some(secret) = client_secret {
        let trimmed_secret = secret.trim().to_string();
        let mut creds = load_credentials(app_handle)?;
        creds.client_secret = trimmed_secret;
        save_credentials(app_handle, &creds)?;
    }

    let gdrive_state = app_handle.state::<GdriveClientState>();
    gdrive_state.invalidate_cache().await;

    get_auth_status(app_handle)
}

fn read_client_id_and_secret(app_handle: &AppHandle) -> Result<(String, String)> {
    let client_id = {
        let managed = app_handle.state::<ManagedState>();
        let lock = managed.lock()?;
        lock.settings.savedata.gdrive_client_id.trim().to_string()
    };
    if client_id.is_empty() {
        anyhow::bail!(
            "Google OAuth Client ID is not configured. Add it under Settings → Cloud Savedata Sync."
        );
    }

    let creds = load_credentials(app_handle)?;
    let client_secret = creds.client_secret.trim().to_string();
    if client_secret.is_empty() {
        anyhow::bail!(
            "Google OAuth Client Secret is not configured. Add it under Settings → Cloud Savedata Sync."
        );
    }

    Ok((client_id, client_secret))
}

fn encode_form(pairs: &[(&str, &str)]) -> String {
    let mut ser = form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        ser.append_pair(k, v);
    }
    ser.finish()
}

pub async fn start_device_flow(app_handle: &AppHandle) -> Result<DeviceCodeInfo> {
    let (client_id, _client_secret) = read_client_id_and_secret(app_handle)?;
    let client = build_http_client()?;

    let body = encode_form(&[("client_id", &client_id), ("scope", DRIVE_SCOPE)]);
    let resp = client
        .post(DEVICE_CODE_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .context("Failed reaching Google OAuth device code endpoint")?;

    let status = resp.status();
    let payload: Value = resp
        .json()
        .await
        .context("Failed parsing Google OAuth device code response")?;

    if !status.is_success() {
        let err_desc = payload
            .get("error_description")
            .or_else(|| payload.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown error");
        anyhow::bail!("Google OAuth device flow failed ({}): {}", status, err_desc);
    }

    let device_code = payload
        .get("device_code")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Google OAuth response missing device_code"))?
        .to_string();
    let user_code = payload
        .get("user_code")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Google OAuth response missing user_code"))?
        .to_string();
    let verification_url = payload
        .get("verification_url")
        .or_else(|| payload.get("verification_uri"))
        .and_then(|v| v.as_str())
        .unwrap_or("https://www.google.com/device")
        .to_string();
    let expires_in = payload
        .get("expires_in")
        .and_then(|v| v.as_u64())
        .unwrap_or(1800);
    let interval = payload
        .get("interval")
        .and_then(|v| v.as_u64())
        .unwrap_or(5)
        .max(1);

    Ok(DeviceCodeInfo {
        device_code,
        user_code,
        verification_url,
        expires_in,
        interval,
    })
}

async fn fetch_about_user(client: &reqwest::Client, access_token: &str) -> (Option<String>, Option<String>) {
    let Ok(resp) = client
        .get(DRIVE_ABOUT_URL)
        .bearer_auth(access_token)
        .query(&[("fields", "user(emailAddress,displayName)")])
        .send()
        .await
    else {
        return (None, None);
    };
    if !resp.status().is_success() {
        return (None, None);
    }
    let Ok(val) = resp.json::<Value>().await else {
        return (None, None);
    };
    let user = val.get("user");
    let email = user
        .and_then(|u| u.get("emailAddress"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let name = user
        .and_then(|u| u.get("displayName"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    (email, name)
}

pub async fn poll_device_flow_login(
    app_handle: &AppHandle,
    device_code: &str,
    interval_secs: u64,
    expires_in_secs: u64,
    cancel: CancellationToken,
) -> Result<GdriveAuthStatus> {
    let (client_id, client_secret) = read_client_id_and_secret(app_handle)?;
    let client = build_http_client()?;

    let mut current_interval = interval_secs.clamp(2, 30);
    let timeout_secs = expires_in_secs.clamp(30, 1800);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);

    loop {
        if cancel.is_cancelled() {
            anyhow::bail!("Google sign-in cancelled.");
        }
        if tokio::time::Instant::now() >= deadline {
            anyhow::bail!("Google sign-in timed out before authorization was completed.");
        }

        tokio::select! {
            _ = cancel.cancelled() => {
                anyhow::bail!("Google sign-in cancelled.");
            }
            _ = tokio::time::sleep(Duration::from_secs(current_interval)) => {}
        }

        let body = encode_form(&[
            ("client_id", &client_id),
            ("client_secret", &client_secret),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ]);

        let resp = client
            .post(TOKEN_URL)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .context("Failed polling Google OAuth token endpoint")?;

        let payload: Value = resp
            .json()
            .await
            .context("Failed parsing Google OAuth token response")?;

        if let Some(access_token) = payload.get("access_token").and_then(|v| v.as_str()) {
            let refresh_token = payload
                .get("refresh_token")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    anyhow!("Google OAuth response did not include a refresh_token. Ensure this is a Desktop/TV OAuth client.")
                })?
                .to_string();
            let expires_in = payload
                .get("expires_in")
                .and_then(|v| v.as_i64())
                .unwrap_or(3600);

            let (email, name) = fetch_about_user(&client, access_token).await;

            let mut creds = load_credentials(app_handle)?;
            creds.refresh_token = refresh_token;
            creds.account_email = email;
            creds.account_name = name;
            save_credentials(app_handle, &creds)?;

            let gdrive_state = app_handle.state::<GdriveClientState>();
            {
                let mut cache = gdrive_state.inner.lock().await;
                cache.access_token = Some(access_token.to_string());
                cache.expires_at_epoch = Utc::now().timestamp() + expires_in - 60;
                cache.root_folder_name = None;
                cache.root_folder_id = None;
            }

            info!("Google Drive OAuth device login completed.");
            return get_auth_status(app_handle);
        }

        let err_code = payload
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown_error");
        match err_code {
            "authorization_pending" => continue,
            "slow_down" => {
                current_interval = (current_interval + 5).min(60);
                continue;
            }
            _ => {
                let desc = payload
                    .get("error_description")
                    .and_then(|v| v.as_str())
                    .unwrap_or(err_code);
                anyhow::bail!("Google sign-in failed: {}", desc);
            }
        }
    }
}

pub async fn logout(app_handle: &AppHandle) -> Result<GdriveAuthStatus> {
    let mut creds = load_credentials(app_handle)?;
    let token_to_revoke = creds.refresh_token.trim().to_string();

    if !token_to_revoke.is_empty() {
        if let Ok(client) = build_http_client() {
            let body = encode_form(&[("token", &token_to_revoke)]);
            if let Err(e) = client
                .post(REVOKE_URL)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(body)
                .send()
                .await
            {
                warn!("Best-effort Google token revoke failed: {}", e);
            }
        }
    }

    creds.refresh_token.clear();
    creds.account_email = None;
    creds.account_name = None;
    save_credentials(app_handle, &creds)?;

    let gdrive_state = app_handle.state::<GdriveClientState>();
    gdrive_state.invalidate_cache().await;

    info!("Logged out of Google Drive.");
    get_auth_status(app_handle)
}

pub async fn get_access_token(app_handle: &AppHandle) -> Result<String> {
    let gdrive_state = app_handle.state::<GdriveClientState>();
    let mut cache = gdrive_state.inner.lock().await;

    let now = Utc::now().timestamp();
    if let Some(ref token) = cache.access_token {
        if now < cache.expires_at_epoch {
            return Ok(token.clone());
        }
    }

    let (client_id, client_secret) = read_client_id_and_secret(app_handle)?;
    let creds = load_credentials(app_handle)?;
    let refresh_token = creds.refresh_token.trim().to_string();
    if refresh_token.is_empty() {
        anyhow::bail!("Not signed in to Google Drive.");
    }

    let client = build_http_client()?;
    let body = encode_form(&[
        ("client_id", &client_id),
        ("client_secret", &client_secret),
        ("refresh_token", &refresh_token),
        ("grant_type", "refresh_token"),
    ]);

    let resp = client
        .post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .context("Failed refreshing Google Drive access token")?;

    let status = resp.status();
    let payload: Value = resp
        .json()
        .await
        .context("Failed parsing Google OAuth refresh response")?;

    if !status.is_success() {
        let msg = payload
            .get("error_description")
            .or_else(|| payload.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("Token refresh rejected");
        anyhow::bail!("Google Drive authentication expired or rejected ({}): {}", status, msg);
    }

    let access_token = payload
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Token refresh response missing access_token"))?
        .to_string();
    let expires_in = payload
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .unwrap_or(3600);

    cache.access_token = Some(access_token.clone());
    cache.expires_at_epoch = Utc::now().timestamp() + expires_in - 60;
    debug!("Refreshed Google Drive access token.");
    Ok(access_token)
}

pub fn escape_drive_query_literal(input: &str) -> String {
    input.replace('\\', "\\\\").replace('\'', "\\'")
}

pub fn system_time_to_f64(time: SystemTime) -> f64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(dur) => dur.as_secs_f64(),
        Err(err) => -(err.duration().as_secs_f64()),
    }
}

pub fn f64_to_rfc3339(epoch_secs: f64) -> String {
    let clamped = if epoch_secs.is_finite() {
        epoch_secs
    } else {
        0.0
    };
    let nanos = (clamped * 1_000_000_000.0).round() as i64;
    let dt = DateTime::<Utc>::from_timestamp_nanos(nanos);
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn parse_rfc3339_secs(raw: &str) -> Result<f64> {
    let dt = DateTime::parse_from_rfc3339(raw)
        .with_context(|| format!("Invalid RFC 3339 timestamp '{}'", raw))?;
    let secs = dt.timestamp() as f64 + (f64::from(dt.timestamp_subsec_nanos()) / 1_000_000_000.0);
    Ok(secs)
}

pub fn build_multipart_related_body(
    boundary: &str,
    metadata_json: &str,
    content: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(metadata_json.len() + content.len() + 256);
    out.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    out.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
    out.extend_from_slice(metadata_json.as_bytes());
    out.extend_from_slice(format!("\r\n--{}\r\n", boundary).as_bytes());
    out.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    out.extend_from_slice(content);
    out.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());
    out
}

pub async fn find_folder(
    client: &reqwest::Client,
    token: &str,
    name: &str,
    parent_id: Option<&str>,
) -> Result<Option<String>> {
    let escaped_name = escape_drive_query_literal(name);
    let mut q = format!(
        "name = '{}' and mimeType = '{}' and trashed = false",
        escaped_name, FOLDER_MIME
    );
    if let Some(pid) = parent_id {
        q.push_str(&format!(" and '{}' in parents", escape_drive_query_literal(pid)));
    }

    let resp = client
        .get(DRIVE_FILES_URL)
        .bearer_auth(token)
        .query(&[
            ("q", q.as_str()),
            ("spaces", "drive"),
            ("fields", "files(id, name)"),
        ])
        .send()
        .await
        .with_context(|| format!("Failed searching Google Drive folder '{}'", name))?;

    let status = resp.status();
    let payload: Value = resp
        .json()
        .await
        .context("Failed parsing Google Drive folder search response")?;
    if !status.is_success() {
        anyhow::bail!("Google Drive API error ({}) while finding folder '{}': {}", status, name, payload);
    }

    let id = payload
        .get("files")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|f| f.get("id"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string);

    Ok(id)
}

pub async fn create_folder(
    client: &reqwest::Client,
    token: &str,
    name: &str,
    parent_id: Option<&str>,
) -> Result<String> {
    let mut metadata = json!({
        "name": name,
        "mimeType": FOLDER_MIME,
    });
    if let Some(pid) = parent_id {
        metadata["parents"] = json!([pid]);
    }

    let resp = client
        .post(DRIVE_FILES_URL)
        .bearer_auth(token)
        .query(&[("fields", "id")])
        .json(&metadata)
        .send()
        .await
        .with_context(|| format!("Failed creating Google Drive folder '{}'", name))?;

    let status = resp.status();
    let payload: Value = resp
        .json()
        .await
        .context("Failed parsing Google Drive create_folder response")?;
    if !status.is_success() {
        anyhow::bail!(
            "Google Drive API error ({}) while creating folder '{}': {}",
            status,
            name,
            payload
        );
    }

    let id = payload
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Google Drive create_folder response missing id"))?
        .to_string();

    info!("Created Google Drive folder '{}' ({})", name, id);
    Ok(id)
}

pub async fn get_or_create_root_folder(
    app_handle: &AppHandle,
    client: &reqwest::Client,
    token: &str,
) -> Result<String> {
    let root_name = {
        let managed = app_handle.state::<ManagedState>();
        let lock = managed.lock()?;
        normalized_root_folder_name(&lock.settings.savedata.gdrive_root_folder)
    };

    let gdrive_state = app_handle.state::<GdriveClientState>();
    {
        let cache = gdrive_state.inner.lock().await;
        if cache.root_folder_name.as_deref() == Some(root_name.as_str()) {
            if let Some(ref id) = cache.root_folder_id {
                return Ok(id.clone());
            }
        }
    }

    let folder_id = match find_folder(client, token, &root_name, None).await? {
        Some(existing) => existing,
        None => create_folder(client, token, &root_name, None).await?,
    };

    {
        let mut cache = gdrive_state.inner.lock().await;
        cache.root_folder_name = Some(root_name);
        cache.root_folder_id = Some(folder_id.clone());
    }

    Ok(folder_id)
}

pub async fn build_remote_tree(
    client: &reqwest::Client,
    token: &str,
    root_folder_id: &str,
) -> Result<(HashMap<String, RemoteDriveFile>, HashMap<String, String>)> {
    let mut file_map: HashMap<String, RemoteDriveFile> = HashMap::new();
    let mut folder_map: HashMap<String, String> = HashMap::new();
    let mut stack: Vec<(String, String)> = vec![(root_folder_id.to_string(), String::new())];

    while let Some((current_id, prefix)) = stack.pop() {
        let query = format!(
            "'{}' in parents and trashed = false",
            escape_drive_query_literal(&current_id)
        );
        let mut page_token: Option<String> = None;

        loop {
            let mut req = client
                .get(DRIVE_FILES_URL)
                .bearer_auth(token)
                .query(&[
                    ("q", query.as_str()),
                    ("spaces", "drive"),
                    ("pageSize", "1000"),
                    (
                        "fields",
                        "nextPageToken, files(id, name, mimeType, modifiedTime, size)",
                    ),
                ]);
            if let Some(ref pt) = page_token {
                req = req.query(&[("pageToken", pt.as_str())]);
            }

            let resp = req
                .send()
                .await
                .context("Failed listing Google Drive folder contents")?;
            let status = resp.status();
            let payload: Value = resp
                .json()
                .await
                .context("Failed parsing Google Drive file list response")?;

            if !status.is_success() {
                anyhow::bail!(
                    "Google Drive API error ({}) listing folder '{}': {}",
                    status,
                    current_id,
                    payload
                );
            }

            if let Some(files) = payload.get("files").and_then(|v| v.as_array()) {
                for f in files {
                    let Some(id) = f.get("id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let Some(name) = f.get("name").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let mime = f
                        .get("mimeType")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();

                    let rel_path = if prefix.is_empty() {
                        name.to_string()
                    } else {
                        format!("{}/{}", prefix, name)
                    };

                    if mime == FOLDER_MIME {
                        folder_map.insert(rel_path.clone(), id.to_string());
                        stack.push((id.to_string(), rel_path));
                    } else {
                        let mtime_str = f
                            .get("modifiedTime")
                            .and_then(|v| v.as_str())
                            .unwrap_or("1970-01-01T00:00:00Z");
                        let modified_time_secs = parse_rfc3339_secs(mtime_str).unwrap_or(0.0);
                        let size = f
                            .get("size")
                            .and_then(|v| v.as_str())
                            .and_then(|s| s.parse::<u64>().ok())
                            .or_else(|| f.get("size").and_then(|v| v.as_u64()))
                            .unwrap_or(0);

                        file_map.insert(
                            rel_path,
                            RemoteDriveFile {
                                id: id.to_string(),
                                name: name.to_string(),
                                modified_time_secs,
                                size,
                            },
                        );
                    }
                }
            }

            page_token = payload
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            if page_token.is_none() {
                break;
            }
        }
    }

    Ok((file_map, folder_map))
}

pub async fn ensure_folder_path(
    client: &reqwest::Client,
    token: &str,
    root_folder_id: &str,
    relative_dir: &str,
    folder_map: &mut HashMap<String, String>,
) -> Result<String> {
    let trimmed = relative_dir.trim_matches('/');
    if trimmed.is_empty() {
        return Ok(root_folder_id.to_string());
    }

    if let Some(existing) = folder_map.get(trimmed) {
        return Ok(existing.clone());
    }

    let mut current_parent_id = root_folder_id.to_string();
    let mut current_path = String::new();

    for part in trimmed.split('/').filter(|s| !s.is_empty()) {
        if !current_path.is_empty() {
            current_path.push('/');
        }
        current_path.push_str(part);

        if let Some(existing) = folder_map.get(&current_path) {
            current_parent_id = existing.clone();
            continue;
        }

        let new_id = create_folder(client, token, part, Some(&current_parent_id)).await?;
        folder_map.insert(current_path.clone(), new_id.clone());
        current_parent_id = new_id;
    }

    Ok(current_parent_id)
}

pub async fn upload_file_bytes(
    client: &reqwest::Client,
    token: &str,
    name: &str,
    parent_id: &str,
    existing_file_id: Option<&str>,
    mtime_rfc3339: &str,
    bytes: &[u8],
) -> Result<String> {
    let boundary = format!("tadoku-{}", uuid::Uuid::new_v4().simple());

    let (method_url, is_patch, metadata) = if let Some(file_id) = existing_file_id {
        (
            format!("{}/{}", DRIVE_UPLOAD_URL, file_id),
            true,
            json!({ "modifiedTime": mtime_rfc3339 }),
        )
    } else {
        (
            DRIVE_UPLOAD_URL.to_string(),
            false,
            json!({
                "name": name,
                "parents": [parent_id],
                "modifiedTime": mtime_rfc3339,
            }),
        )
    };

    let body = build_multipart_related_body(&boundary, &metadata.to_string(), bytes);
    let content_type = format!("multipart/related; boundary={}", boundary);

    let builder = if is_patch {
        client.patch(&method_url)
    } else {
        client.post(&method_url)
    };

    let resp = builder
        .bearer_auth(token)
        .query(&[("uploadType", "multipart"), ("fields", "id")])
        .header("Content-Type", content_type)
        .body(body)
        .send()
        .await
        .with_context(|| format!("Failed uploading '{}' to Google Drive", name))?;

    let status = resp.status();
    let payload: Value = resp
        .json()
        .await
        .context("Failed parsing Google Drive upload response")?;
    if !status.is_success() {
        anyhow::bail!(
            "Google Drive upload error ({}) for '{}': {}",
            status,
            name,
            payload
        );
    }

    let id = payload
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    Ok(id)
}

pub async fn upload_local_file(
    client: &reqwest::Client,
    token: &str,
    local_path: &Path,
    parent_id: &str,
    existing_file_id: Option<&str>,
) -> Result<String> {
    let meta = tokio::fs::metadata(local_path)
        .await
        .with_context(|| format!("Failed stating local file '{}'", local_path.display()))?;
    let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
    let mtime_rfc3339 = f64_to_rfc3339(system_time_to_f64(mtime));
    let bytes = tokio::fs::read(local_path)
        .await
        .with_context(|| format!("Failed reading local file '{}'", local_path.display()))?;
    let name = local_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("Invalid local filename '{}'", local_path.display()))?;

    upload_file_bytes(
        client,
        token,
        name,
        parent_id,
        existing_file_id,
        &mtime_rfc3339,
        &bytes,
    )
    .await
}

pub async fn download_file_bytes(
    client: &reqwest::Client,
    token: &str,
    file_id: &str,
) -> Result<Vec<u8>> {
    let url = format!("{}/{}", DRIVE_FILES_URL, file_id);
    let resp = client
        .get(&url)
        .bearer_auth(token)
        .query(&[("alt", "media")])
        .send()
        .await
        .with_context(|| format!("Failed downloading Drive file '{}'", file_id))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!(
            "Google Drive download failed ({}) for file '{}': {}",
            status,
            file_id,
            text
        );
    }

    let bytes = resp
        .bytes()
        .await
        .with_context(|| format!("Failed reading downloaded bytes for '{}'", file_id))?;
    Ok(bytes.to_vec())
}

pub async fn download_file_to_path(
    client: &reqwest::Client,
    token: &str,
    file_id: &str,
    local_path: &Path,
    remote_mtime_secs: f64,
) -> Result<()> {
    let bytes = download_file_bytes(client, token, file_id).await?;
    if let Some(parent) = local_path.parent() {
        tokio::fs::create_dir_all(parent).await.with_context(|| {
            format!("Failed creating local save directory '{}'", parent.display())
        })?;
    }

    let part_name = format!(
        ".{}.{}.part",
        local_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("save"),
        uuid::Uuid::new_v4().simple()
    );
    let part_path = local_path.with_file_name(part_name);

    tokio::fs::write(&part_path, &bytes)
        .await
        .with_context(|| format!("Failed writing temp file '{}'", part_path.display()))?;
    tokio::fs::rename(&part_path, local_path).await.with_context(|| {
        format!(
            "Failed committing downloaded save file '{}'",
            local_path.display()
        )
    })?;

    let local_owned = local_path.to_path_buf();
    let clamped_secs = if remote_mtime_secs.is_finite() && remote_mtime_secs >= 0.0 {
        remote_mtime_secs
    } else {
        0.0
    };
    tokio::task::spawn_blocking(move || {
        if let Ok(file) = File::options().write(true).open(&local_owned) {
            let mtime = UNIX_EPOCH + Duration::from_secs_f64(clamped_secs);
            let _ = file.set_modified(mtime);
        }
    })
    .await
    .ok();

    Ok(())
}

pub async fn trash_file(client: &reqwest::Client, token: &str, file_id: &str) -> Result<()> {
    let url = format!("{}/{}", DRIVE_FILES_URL, file_id);
    let resp = client
        .patch(&url)
        .bearer_auth(token)
        .json(&json!({ "trashed": true }))
        .send()
        .await
        .with_context(|| format!("Failed trashing Drive file '{}'", file_id))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!(
            "Failed trashing Drive file '{}' ({}): {}",
            file_id,
            status,
            text
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_drive_query_literals() {
        assert_eq!(
            escape_drive_query_literal("Fate/stay'night\\test"),
            "Fate/stay\\'night\\\\test"
        );
    }

    #[test]
    fn builds_valid_multipart_related_payload() {
        let body = build_multipart_related_body(
            "abc123",
            r#"{"name":"save01.dat"}"#,
            b"\x01\x02\x03",
        );
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("--abc123\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n"));
        assert!(text.contains(r#"{"name":"save01.dat"}"#));
        assert!(text.contains("\r\n--abc123\r\nContent-Type: application/octet-stream\r\n\r\n"));
        assert!(body.ends_with(b"\x01\x02\x03\r\n--abc123--\r\n"));
    }

    #[test]
    fn roundtrips_rfc3339_timestamps() {
        let ts = 1_765_000_123.456;
        let formatted = f64_to_rfc3339(ts);
        let parsed = parse_rfc3339_secs(&formatted).unwrap();
        assert!((parsed - ts).abs() < 0.002);
    }
}
