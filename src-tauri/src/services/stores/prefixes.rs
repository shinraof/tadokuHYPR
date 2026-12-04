use crate::prelude::Result;
use crate::services::runtime::runners::RunnerKind;
use anyhow::{anyhow, Context};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PrefixArch {
    #[default]
    Win64,
    Win32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct PrefixRecord {
    pub name: String,
    pub path: String,
    pub runner_path: String,
    pub runner_type: RunnerKind,
    pub arch: PrefixArch,
    pub codecs: Vec<String>,
    pub winetricks: Vec<String>,
    pub fonts_linked: bool,
    pub dpi_scaled: bool,
    pub wayland_driver: bool,
    pub dxvk_installed: bool,
    pub updated_at: String,
}

impl Default for PrefixRecord {
    fn default() -> Self {
        Self {
            name: String::new(),
            path: String::new(),
            runner_path: String::new(),
            runner_type: RunnerKind::Wine,
            arch: PrefixArch::default(),
            codecs: Vec::new(),
            winetricks: Vec::new(),
            fonts_linked: false,
            dpi_scaled: false,
            wayland_driver: false,
            dxvk_installed: false,
            updated_at: now_timestamp(),
        }
    }
}

pub fn now_timestamp() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn validate_prefix_name(name: &str) -> Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Prefix name cannot be empty.");
    }
    if trimmed != name {
        anyhow::bail!("Prefix name cannot start or end with whitespace.");
    }
    if trimmed.starts_with('.') {
        anyhow::bail!("Prefix name cannot start with '.'.");
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        anyhow::bail!("Prefix name contains invalid path characters.");
    }

    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "native" | "windows" | "psx" | "ps2" | "ps3" | "psp" | "switch" | "pc-98"
    ) {
        anyhow::bail!("Prefix name '{}' is reserved.", trimmed);
    }

    Ok(())
}

pub struct PrefixesStore {
    file_path: PathBuf,
}

impl PrefixesStore {
    pub fn new(app_handle: &AppHandle) -> Result<Self> {
        let base_app_path = app_handle
            .path()
            .app_local_data_dir()
            .context("Failed to resolve app_local_data_dir")?;
        Ok(Self::from_path(base_app_path.join("prefixes.json")))
    }

    pub fn from_path(file_path: PathBuf) -> Self {
        Self { file_path }
    }

    pub fn get_all(&self) -> Result<HashMap<String, PrefixRecord>> {
        if !self.file_path.exists() {
            return Ok(HashMap::new());
        }
        let content = fs::read_to_string(&self.file_path).with_context(|| {
            format!("Failed to read prefixes store at {}", self.file_path.display())
        })?;
        if content.trim().is_empty() {
            return Ok(HashMap::new());
        }
        let map: HashMap<String, PrefixRecord> = serde_json::from_str(&content).with_context(|| {
            format!(
                "Failed to parse prefixes store at {}",
                self.file_path.display()
            )
        })?;
        Ok(map)
    }

    fn save_all(&self, map: &HashMap<String, PrefixRecord>) -> Result<()> {
        if let Some(parent) = self.file_path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create store directory {}", parent.display())
            })?;
        }
        let json = serde_json::to_string_pretty(map).context("Failed to serialize prefixes")?;
        let tmp_path = self.file_path.with_extension("json.tmp");
        fs::write(&tmp_path, json).with_context(|| {
            format!("Failed to write temporary prefixes file {}", tmp_path.display())
        })?;
        fs::rename(&tmp_path, &self.file_path).with_context(|| {
            format!("Failed to commit prefixes store {}", self.file_path.display())
        })?;
        Ok(())
    }

    pub fn get(&self, name: &str) -> Result<Option<PrefixRecord>> {
        let map = self.get_all()?;
        Ok(map.get(name).cloned())
    }

    pub fn upsert(&self, mut record: PrefixRecord) -> Result<()> {
        record.updated_at = now_timestamp();
        let mut map = self.get_all()?;
        map.insert(record.name.clone(), record);
        self.save_all(&map)
    }

    pub fn delete(&self, name: &str) -> Result<Option<PrefixRecord>> {
        let mut map = self.get_all()?;
        let removed = map.remove(name);
        if removed.is_some() {
            self.save_all(&map)?;
        }
        Ok(removed)
    }

    pub fn rename(&self, old_name: &str, new_name: &str, new_path: &str) -> Result<PrefixRecord> {
        let mut map = self.get_all()?;
        if map.contains_key(new_name) {
            anyhow::bail!("A prefix named '{}' already exists.", new_name);
        }
        let mut record = map
            .remove(old_name)
            .ok_or_else(|| anyhow!("Prefix '{}' not found.", old_name))?;

        record.name = new_name.to_string();
        record.path = new_path.to_string();
        record.updated_at = now_timestamp();

        map.insert(new_name.to_string(), record.clone());
        self.save_all(&map)?;
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_prefix_names() {
        assert!(validate_prefix_name("kirikiri-proton").is_ok());
        assert!(validate_prefix_name("My VN Prefix 01").is_ok());

        assert!(validate_prefix_name("").is_err());
        assert!(validate_prefix_name("   ").is_err());
        assert!(validate_prefix_name(" leading").is_err());
        assert!(validate_prefix_name(".hidden").is_err());
        assert!(validate_prefix_name("a/b").is_err());
        assert!(validate_prefix_name("a\\b").is_err());
        assert!(validate_prefix_name("a..b").is_err());
        assert!(validate_prefix_name("Native").is_err());
        assert!(validate_prefix_name("PC-98").is_err());
        assert!(validate_prefix_name("windows").is_err());
    }

    #[test]
    fn prefixes_store_roundtrip() {
        let tmp_dir =
            std::env::temp_dir().join(format!("tadoku-prefix-store-{}", uuid::Uuid::new_v4()));
        let store = PrefixesStore::from_path(tmp_dir.join("prefixes.json"));

        assert!(store.get_all().unwrap().is_empty());

        let record = PrefixRecord {
            name: "vn-default".to_string(),
            path: "/tmp/prefixes/vn-default".to_string(),
            runner_path: "/tmp/runners/GE-Proton11-16".to_string(),
            runner_type: RunnerKind::Proton,
            arch: PrefixArch::Win64,
            codecs: vec!["quartz2".into(), "wmp11".into()],
            winetricks: vec!["vcrun2022".into()],
            fonts_linked: true,
            dpi_scaled: false,
            wayland_driver: false,
            dxvk_installed: false,
            updated_at: String::new(),
        };

        store.upsert(record.clone()).unwrap();
        let fetched = store.get("vn-default").unwrap().unwrap();
        assert_eq!(fetched.name, "vn-default");
        assert_eq!(fetched.codecs, vec!["quartz2", "wmp11"]);

        let renamed = store
            .rename("vn-default", "vn-renamed", "/tmp/prefixes/vn-renamed")
            .unwrap();
        assert_eq!(renamed.name, "vn-renamed");
        assert!(store.get("vn-default").unwrap().is_none());
        assert!(store.get("vn-renamed").unwrap().is_some());

        let deleted = store.delete("vn-renamed").unwrap();
        assert!(deleted.is_some());
        assert!(store.get_all().unwrap().is_empty());

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
