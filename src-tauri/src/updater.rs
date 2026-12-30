use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_notes: String,
    pub apk_url: Option<String>,
    pub apk_name: Option<String>,
    pub apk_size: Option<u64>,
    pub html_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub percent: f32,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    body: Option<String>,
    html_url: String,
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

pub async fn check_github_update(repo: &str, current_version: &str) -> Result<UpdateInfo> {
    let repo = repo.trim().trim_matches('/');
    if !repo.contains('/') {
        return Err(anyhow!("Вкажіть GitHub репозиторій у форматі owner/repo"));
    }

    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = reqwest::Client::builder()
        .user_agent("TgVault-Updater/1.0")
        .build()?;

    let resp = client.get(&url).send().await?;
    if resp.status().as_u16() == 404 {
        return Ok(UpdateInfo {
            current_version: current_version.to_string(),
            latest_version: current_version.to_string(),
            update_available: false,
            release_notes: "Релізів ще немає".to_string(),
            apk_url: None,
            apk_name: None,
            apk_size: None,
            html_url: format!("https://github.com/{repo}/releases"),
        });
    }
    if !resp.status().is_success() {
        return Err(anyhow!("GitHub API повернув статус {}", resp.status()));
    }

    let release: GithubRelease = resp.json().await?;
    let latest_str = release.tag_name.trim_start_matches('v').to_string();

    let cur_v = Version::parse(current_version.trim_start_matches('v')).ok();
    let lat_v = Version::parse(&latest_str).ok();
    let update_available = match (cur_v, lat_v) {
        (Some(c), Some(l)) => l > c,
        _ => latest_str != current_version,
    };

    // Prefer universal or arm64 APK asset
    let apk = release
        .assets
        .iter()
        .find(|a| a.name.ends_with(".apk") && (a.name.contains("arm64") || a.name.contains("universal")))
        .or_else(|| release.assets.iter().find(|a| a.name.ends_with(".apk")));

    Ok(UpdateInfo {
        current_version: current_version.to_string(),
        latest_version: latest_str,
        update_available,
        release_notes: release.body.unwrap_or_default(),
        apk_url: apk.map(|a| a.browser_download_url.clone()),
        apk_name: apk.map(|a| a.name.clone()),
        apk_size: apk.map(|a| a.size),
        html_url: release.html_url,
    })
}

pub async fn download_apk(
    app: &AppHandle,
    apk_url: &str,
    dest_dir: &Path,
) -> Result<(PathBuf, String)> {
    tokio::fs::create_dir_all(dest_dir).await?;
    let dest_path = dest_dir.join("tg-vault-update.apk");
    let tmp_path = dest_dir.join("tg-vault-update.apk.part");

    let client = reqwest::Client::builder()
        .user_agent("TgVault-Updater/1.0")
        .build()?;
    let resp = client.get(apk_url).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("Помилка завантаження APK: HTTP {}", resp.status()));
    }

    let total = resp.content_length();
    let mut stream = resp.bytes_stream();
    let mut file = tokio::fs::File::create(&tmp_path).await?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emitted: u64 = 0;

    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        file.write_all(&bytes).await?;
        hasher.update(&bytes);
        downloaded += bytes.len() as u64;

        if downloaded - last_emitted >= 64 * 1024 || total.is_some_and(|t| downloaded >= t) {
            last_emitted = downloaded;
            let percent = total
                .map(|t| if t > 0 { (downloaded as f32 / t as f32) * 100.0 } else { 0.0 })
                .unwrap_or(0.0);
            let _ = app.emit(
                "update-download-progress",
                DownloadProgress {
                    downloaded,
                    total,
                    percent,
                },
            );
        }
    }

    file.flush().await?;
    drop(file);
    tokio::fs::rename(&tmp_path, &dest_path).await?;

    let sha256 = hex::encode(hasher.finalize());
    Ok((dest_path, sha256))
}
