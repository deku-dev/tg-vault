mod cache;
mod config;
mod db;
mod parser;
mod session;
mod telegram;
mod updater;

use cache::{CacheStats, ImageCache};
use config::{AppConfig, SelectedChat};
use db::{Database, SearchQuery, SearchResponse, TagStat};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};
use telegram::{AuthStatus, DialogInfo, SyncProgress, TelegramManager};
use tokio::sync::RwLock;
use updater::UpdateInfo;

#[cfg(target_os = "android")]
mod android_installer {
    use serde::Serialize;
    use tauri::{
        plugin::{Builder, PluginHandle, TauriPlugin},
        Manager, Runtime,
    };

    pub struct ApkInstallerState<R: Runtime>(pub Option<PluginHandle<R>>);

    #[derive(Serialize)]
    struct InstallArgs {
        path: String,
    }

    #[derive(Serialize)]
    struct OpenUrlArgs {
        url: String,
    }

    #[derive(Serialize)]
    struct SaveImageArgs {
        path: String,
        filename: String,
        mime: String,
    }

    #[derive(Serialize)]
    struct ImmersiveArgs {
        enabled: bool,
    }

    #[derive(Serialize)]
    struct OrientationArgs {
        mode: String,
    }

    pub fn init<R: Runtime>() -> TauriPlugin<R> {
        Builder::new("apk-installer")
            .setup(|app, api| {
                match api.register_android_plugin("dev.deku.tgvault", "ApkInstallerPlugin") {
                    Ok(handle) => {
                        app.manage(ApkInstallerState(Some(handle)));
                    }
                    Err(e) => {
                        tracing::error!("Failed to register ApkInstallerPlugin: {e}");
                        app.manage(ApkInstallerState::<R>(None));
                    }
                }
                Ok(())
            })
            .build()
    }

    pub fn install_apk<R: Runtime>(app: &tauri::AppHandle<R>, path: String) -> Result<(), String> {
        let state = app.state::<ApkInstallerState<R>>();
        let handle = state
            .0
            .as_ref()
            .ok_or_else(|| "Android installer plugin unavailable".to_string())?;
        handle
            .run_mobile_plugin::<serde_json::Value>("installApk", InstallArgs { path })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn open_external_url<R: Runtime>(app: &tauri::AppHandle<R>, url: String) -> Result<(), String> {
        let state = app.state::<ApkInstallerState<R>>();
        let handle = state
            .0
            .as_ref()
            .ok_or_else(|| "Android opener plugin unavailable".to_string())?;
        handle
            .run_mobile_plugin::<serde_json::Value>("openUrl", OpenUrlArgs { url })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn save_to_gallery<R: Runtime>(
        app: &tauri::AppHandle<R>,
        path: String,
        filename: String,
        mime: String,
    ) -> Result<(), String> {
        let state = app.state::<ApkInstallerState<R>>();
        let handle = state
            .0
            .as_ref()
            .ok_or_else(|| "Android gallery plugin unavailable".to_string())?;
        handle
            .run_mobile_plugin::<serde_json::Value>(
                "saveToGallery",
                SaveImageArgs {
                    path,
                    filename,
                    mime,
                },
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn set_immersive_mode<R: Runtime>(
        app: &tauri::AppHandle<R>,
        enabled: bool,
    ) -> Result<(), String> {
        let state = app.state::<ApkInstallerState<R>>();
        let handle = state
            .0
            .as_ref()
            .ok_or_else(|| "Android immersive plugin unavailable".to_string())?;
        handle
            .run_mobile_plugin::<serde_json::Value>("setImmersiveMode", ImmersiveArgs { enabled })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn set_screen_orientation<R: Runtime>(
        app: &tauri::AppHandle<R>,
        mode: String,
    ) -> Result<(), String> {
        let state = app.state::<ApkInstallerState<R>>();
        let handle = state
            .0
            .as_ref()
            .ok_or_else(|| "Android orientation plugin unavailable".to_string())?;
        handle
            .run_mobile_plugin::<serde_json::Value>("setScreenOrientation", OrientationArgs { mode })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

pub struct AppState {
    data_dir: PathBuf,
    cache_dir: PathBuf,
    config: Arc<RwLock<AppConfig>>,
    db: Arc<Database>,
    cache: Arc<ImageCache>,
    tg: Arc<TelegramManager>,
}

#[derive(Serialize)]
struct UpdateInstallResult {
    apk_path: String,
    sha256: String,
    installer_launched: bool,
}

#[tauri::command]
async fn get_config(state: State<'_, AppState>) -> Result<AppConfig, String> {
    Ok(state.config.read().await.clone())
}

#[tauri::command]
async fn update_config(state: State<'_, AppState>, config: AppConfig) -> Result<AppConfig, String> {
    let mut cfg = state.config.write().await;
    *cfg = config.clone();
    cfg.save(&state.data_dir).map_err(|e| e.to_string())?;
    Ok(cfg.clone())
}

#[tauri::command]
async fn auth_status(state: State<'_, AppState>, local_only: Option<bool>) -> Result<AuthStatus, String> {
    if local_only.unwrap_or(false) {
        return Ok(state.tg.auth_status_local().await);
    }
    Ok(state.tg.auth_status().await)
}

#[tauri::command]
async fn request_login_code(
    state: State<'_, AppState>,
    api_id: i32,
    api_hash: String,
    phone: String,
) -> Result<(), String> {
    state
        .tg
        .request_login_code(api_id, api_hash, phone)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn submit_login_code(
    state: State<'_, AppState>,
    code: String,
) -> Result<AuthStatus, String> {
    state
        .tg
        .submit_login_code(code)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn submit_2fa_password(
    state: State<'_, AppState>,
    password: String,
) -> Result<AuthStatus, String> {
    state
        .tg
        .submit_2fa_password(password)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn logout(state: State<'_, AppState>) -> Result<(), String> {
    state.tg.logout().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_dialogs(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<DialogInfo>, String> {
    state
        .tg
        .list_dialogs(limit.unwrap_or(80))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn resolve_chat(
    state: State<'_, AppState>,
    input: String,
) -> Result<SelectedChat, String> {
    state
        .tg
        .resolve_chat(&input)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn select_chat(state: State<'_, AppState>, chat: SelectedChat) -> Result<(), String> {
    state.tg.select_chat(chat).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_sync(
    app: AppHandle,
    state: State<'_, AppState>,
    include_backfill: Option<bool>,
) -> Result<(), String> {
    state
        .tg
        .start_sync(app, include_backfill.unwrap_or(true))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn stop_sync(state: State<'_, AppState>) -> Result<(), String> {
    state.tg.stop_sync();
    Ok(())
}

#[tauri::command]
async fn get_sync_status(state: State<'_, AppState>) -> Result<SyncProgress, String> {
    Ok(state.tg.get_sync_status().await)
}

#[tauri::command]
async fn search_cards(
    state: State<'_, AppState>,
    mut query: SearchQuery,
) -> Result<SearchResponse, String> {
    if query.blocked_tags.is_none() {
        let cfg = state.config.read().await;
        if cfg.blocklist_enabled && !cfg.blocked_tags.is_empty() {
            query.blocked_tags = Some(cfg.blocked_tags.clone());
        }
    }
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || db.search_messages(&query))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn block_tag(state: State<'_, AppState>, tag: String) -> Result<AppConfig, String> {
    let norm = tag.trim().trim_start_matches('#').to_lowercase();
    if norm.is_empty() {
        return Ok(state.config.read().await.clone());
    }
    let mut cfg = state.config.write().await;
    if !cfg.blocked_tags.iter().any(|t| t == &norm) {
        cfg.blocked_tags.push(norm);
        cfg.save(&state.data_dir).map_err(|e| e.to_string())?;
    }
    Ok(cfg.clone())
}

#[tauri::command]
async fn unblock_tag(state: State<'_, AppState>, tag: String) -> Result<AppConfig, String> {
    let norm = tag.trim().trim_start_matches('#').to_lowercase();
    let mut cfg = state.config.write().await;
    cfg.blocked_tags.retain(|t| t != &norm);
    cfg.save(&state.data_dir).map_err(|e| e.to_string())?;
    Ok(cfg.clone())
}

#[tauri::command]
async fn get_top_tags(
    state: State<'_, AppState>,
    chat_id: i64,
    kind: Option<String>,
    prefix: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<TagStat>, String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        db.get_top_tags(
            chat_id,
            kind.as_deref(),
            prefix.as_deref(),
            limit.unwrap_or(40),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn toggle_favorite(
    state: State<'_, AppState>,
    chat_id: i64,
    msg_id: i32,
) -> Result<bool, String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || db.toggle_favorite(chat_id, msg_id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn mark_messages_viewed(
    state: State<'_, AppState>,
    chat_id: i64,
    msg_ids: Vec<i32>,
) -> Result<usize, String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || db.mark_messages_viewed(chat_id, &msg_ids))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_message_viewed(
    state: State<'_, AppState>,
    chat_id: i64,
    msg_id: i32,
    viewed: bool,
) -> Result<bool, String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || db.set_message_viewed(chat_id, msg_id, viewed))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn reset_viewed_messages(
    state: State<'_, AppState>,
    chat_id: i64,
) -> Result<usize, String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || db.reset_viewed_messages(chat_id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_viewed_count(state: State<'_, AppState>, chat_id: i64) -> Result<i64, String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || db.get_viewed_count(chat_id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_cache_stats(state: State<'_, AppState>) -> Result<CacheStats, String> {
    let limit = state.config.read().await.cache_limit_mb;
    Ok(state.cache.stats(limit))
}

#[tauri::command]
async fn clear_image_cache(state: State<'_, AppState>) -> Result<(), String> {
    state.cache.clear_all().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn clear_chat_index(state: State<'_, AppState>, chat_id: i64) -> Result<(), String> {
    state.tg.stop_sync();
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || db.clear_chat_messages(chat_id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_image_to_gallery(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: i64,
    msg_id: i32,
) -> Result<String, String> {
    let (bytes, mime) = state.tg.get_image_bytes(chat_id, msg_id, "full").await?;
    let ext = if mime.contains("png") {
        "png"
    } else if mime.contains("webp") {
        "webp"
    } else {
        "jpg"
    };
    let filename = format!("TgVault_{chat_id}_{msg_id}.{ext}");
    let export_dir = state.cache_dir.join("exports");
    tokio::fs::create_dir_all(&export_dir)
        .await
        .map_err(|e| e.to_string())?;
    let path = export_dir.join(&filename);
    tokio::fs::write(&path, &bytes)
        .await
        .map_err(|e| e.to_string())?;

    #[cfg(target_os = "android")]
    {
        android_installer::save_to_gallery(
            &app,
            path.to_string_lossy().to_string(),
            filename.clone(),
            mime,
        )?;
        let _ = tokio::fs::remove_file(&path).await;
        return Ok(format!("Збережено в галерею: {filename}"));
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(format!("Збережено: {}", path.display()))
    }
}

#[tauri::command]
async fn set_immersive_mode(app: AppHandle, enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return android_installer::set_immersive_mode(&app, enabled);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, enabled);
        Ok(())
    }
}

#[tauri::command]
async fn set_screen_orientation(app: AppHandle, mode: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return android_installer::set_screen_orientation(&app, mode);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, mode);
        Ok(())
    }
}

#[tauri::command]
async fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return android_installer::open_external_url(&app, url);
    }
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(any(target_os = "android", target_os = "windows")))]
    {
        let _ = (app, url);
        Ok(())
    }
}

#[tauri::command]
async fn check_for_updates(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<UpdateInfo, String> {
    let repo = state.config.read().await.update_repo.clone();
    let current = app.package_info().version.to_string();
    updater::check_github_update(&repo, &current)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn download_and_install_update(
    app: AppHandle,
    state: State<'_, AppState>,
    apk_url: String,
) -> Result<UpdateInstallResult, String> {
    let updates_dir = state.cache_dir.join("updates");
    let (apk_path, sha256) = updater::download_apk(&app, &apk_url, &updates_dir)
        .await
        .map_err(|e| e.to_string())?;

    let path_str = apk_path.to_string_lossy().to_string();

    #[cfg(target_os = "android")]
    {
        android_installer::install_apk(&app, path_str.clone())?;
        return Ok(UpdateInstallResult {
            apk_path: path_str,
            sha256,
            installer_launched: true,
        });
    }

    #[cfg(not(target_os = "android"))]
    {
        Ok(UpdateInstallResult {
            apk_path: path_str,
            sha256,
            installer_launched: false,
        })
    }
}

/// Parses `tgimg://localhost/{chat_id}/{msg_id}/{variant}` or `http://tgimg.localhost/...`
fn parse_tgimg_uri(uri: &str) -> Option<(i64, i32, String)> {
    let stripped = uri
        .strip_prefix("tgimg://localhost/")
        .or_else(|| uri.strip_prefix("http://tgimg.localhost/"))
        .or_else(|| uri.strip_prefix("https://tgimg.localhost/"))
        .or_else(|| uri.strip_prefix("tgimg://"))?;
    let path_only = stripped.split('?').next().unwrap_or(stripped);
    let parts: Vec<&str> = path_only.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    let chat_id: i64 = parts[0].parse().ok()?;
    let msg_id: i32 = parts[1].parse().ok()?;
    let variant = parts.get(2).copied().unwrap_or("thumb").to_string();
    Some((chat_id, msg_id, variant))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("tg_vault_lib=info,grammers_client=warn")
        .try_init();

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();

    #[cfg(target_os = "android")]
    {
        builder = builder.plugin(android_installer::init());
    }

    builder
        .register_asynchronous_uri_scheme_protocol("tgimg", |ctx, request, responder| {
            let uri = request.uri().to_string();
            let app = ctx.app_handle().clone();

            tauri::async_runtime::spawn(async move {
                let Some((chat_id, msg_id, variant)) = parse_tgimg_uri(&uri) else {
                    let resp = tauri::http::Response::builder()
                        .status(400)
                        .body(b"invalid tgimg uri".to_vec())
                        .unwrap();
                    responder.respond(resp);
                    return;
                };

                let state = app.state::<AppState>();
                match state.tg.get_image_bytes(chat_id, msg_id, &variant).await {
                    Ok((bytes, mime)) => {
                        let resp = tauri::http::Response::builder()
                            .status(200)
                            .header("Content-Type", mime)
                            .header("Cache-Control", "public, max-age=31536000, immutable")
                            .header("Access-Control-Allow-Origin", "*")
                            .body(bytes)
                            .unwrap();
                        responder.respond(resp);
                    }
                    Err(err) => {
                        let resp = tauri::http::Response::builder()
                            .status(404)
                            .header("Content-Type", "text/plain")
                            .header("Access-Control-Allow-Origin", "*")
                            .body(err.into_bytes())
                            .unwrap();
                        responder.respond(resp);
                    }
                }
            });
        })
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .or_else(|_| app.path().app_local_data_dir())
                .or_else(|_| app.path().data_dir())
                .unwrap_or_else(|_| {
                    #[cfg(target_os = "android")]
                    {
                        PathBuf::from("/data/user/0/dev.deku.tgvault/files")
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        std::env::temp_dir().join("tg-vault")
                    }
                });
            let cache_dir = app
                .path()
                .app_cache_dir()
                .unwrap_or_else(|_| data_dir.join("cache"));

            let _ = std::fs::create_dir_all(&data_dir);
            let _ = std::fs::create_dir_all(&cache_dir);

            let loaded_cfg = AppConfig::load(&data_dir);
            let initial_chat_id = loaded_cfg.selected_chat.as_ref().map(|c| c.id);
            let config = Arc::new(RwLock::new(loaded_cfg));
            let db_path = data_dir.join("vault.sqlite3");
            let db = Arc::new(Database::open(&db_path)?);
            let cache = Arc::new(ImageCache::new(cache_dir.join("images"), Arc::clone(&db)));
            let tg = Arc::new(TelegramManager::new(
                data_dir.clone(),
                Arc::clone(&db),
                Arc::clone(&cache),
                Arc::clone(&config),
            ));

            let db_for_idx = Arc::clone(&db);
            tauri::async_runtime::spawn_blocking(move || {
                // Give the initial card query & cached thumbnail reads 100% uncontested flash I/O
                // during the first 700ms of cold startup before warming the 60k-tag cache & indexes.
                std::thread::sleep(std::time::Duration::from_millis(700));
                db_for_idx.ensure_background_indexes_and_warm(initial_chat_id);
            });

            app.manage(AppState {
                data_dir,
                cache_dir,
                config,
                db,
                cache,
                tg,
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            update_config,
            auth_status,
            request_login_code,
            submit_login_code,
            submit_2fa_password,
            logout,
            list_dialogs,
            resolve_chat,
            select_chat,
            start_sync,
            stop_sync,
            get_sync_status,
            search_cards,
            block_tag,
            unblock_tag,
            get_top_tags,
            toggle_favorite,
            mark_messages_viewed,
            set_message_viewed,
            reset_viewed_messages,
            get_viewed_count,
            get_cache_stats,
            clear_image_cache,
            clear_chat_index,
            save_image_to_gallery,
            set_immersive_mode,
            set_screen_orientation,
            open_external_url,
            check_for_updates,
            download_and_install_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TgVault");
}
