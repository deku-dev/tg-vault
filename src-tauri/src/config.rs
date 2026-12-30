use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectedChat {
    pub id: i64,
    pub access_hash: Option<i64>,
    pub kind: String, // "channel" | "group" | "user"
    pub title: String,
    pub username: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub api_id: Option<i32>,
    pub api_hash: Option<String>,
    pub selected_chat: Option<SelectedChat>,
    pub cache_limit_mb: u64,
    pub auto_sync_on_start: bool,
    pub auto_check_updates: bool,
    pub prefetch_thumbs: bool,
    pub update_repo: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            api_id: None,
            api_hash: None,
            selected_chat: None,
            cache_limit_mb: 1024,
            auto_sync_on_start: true,
            auto_check_updates: true,
            prefetch_thumbs: true,
            update_repo: "deku-dev/tg-vault".to_string(),
        }
    }
}

impl AppConfig {
    pub fn load(data_dir: &Path) -> Self {
        let path = Self::file_path(data_dir);
        match std::fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let path = Self::file_path(data_dir);
        let tmp = data_dir.join("config.json.tmp");
        let data = serde_json::to_string_pretty(self)?;
        std::fs::write(&tmp, data)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    fn file_path(data_dir: &Path) -> PathBuf {
        data_dir.join("config.json")
    }
}
