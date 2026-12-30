use crate::cache::ImageCache;
use crate::config::{AppConfig, SelectedChat};
use crate::db::{Database, MediaRefRecord, NewMessageRecord};
use crate::parser::parse_message_text;
use crate::session::JsonFileSession;
use anyhow::{anyhow, Result};
use grammers_client::client::{LoginToken, PasswordToken};
use grammers_client::{Client, SignInError};
use grammers_mtsender::{InvocationError, SenderPool};
use grammers_session::Session;
use grammers_session::types::{PeerAuth, PeerId, PeerKind, PeerRef};
use grammers_tl_types as tl;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, Mutex, RwLock, Semaphore};
use tracing::{error, info, warn};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthStatus {
    pub connected: bool,
    pub authorized: bool,
    pub has_api_credentials: bool,
    pub api_id: Option<i32>,
    pub user_name: Option<String>,
    pub username: Option<String>,
    pub phone: Option<String>,
    pub needs_password: bool,
    pub password_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogInfo {
    pub id: i64,
    pub access_hash: Option<String>,
    pub kind: String,
    pub title: String,
    pub username: Option<String>,
    pub last_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncProgress {
    pub running: bool,
    pub phase: String, // "idle" | "catching_up" | "backfilling" | "rate_limited" | "done" | "error"
    pub chat_id: i64,
    pub total_cached: i64,
    pub new_in_session: u64,
    pub backfill_done: bool,
    pub detail: String,
}

struct ConnectedClient {
    client: Client,
    api_id: i32,
    runner_task: tokio::task::JoinHandle<()>,
}

pub struct TelegramManager {
    data_dir: PathBuf,
    session: Arc<JsonFileSession>,
    db: Arc<Database>,
    cache: Arc<ImageCache>,
    config: Arc<RwLock<AppConfig>>,
    conn: Mutex<Option<ConnectedClient>>,
    login_token: Mutex<Option<LoginToken>>,
    password_token: Mutex<Option<PasswordToken>>,
    download_sem: Arc<Semaphore>,
    authed_media_dcs: Arc<Mutex<HashSet<i32>>>,
    media_refresh_lock: Arc<Mutex<()>>,
    sync_running: Arc<AtomicBool>,
    sync_stop: Arc<AtomicBool>,
    sync_state: Arc<RwLock<SyncProgress>>,
}

impl TelegramManager {
    pub fn new(
        data_dir: PathBuf,
        db: Arc<Database>,
        cache: Arc<ImageCache>,
        config: Arc<RwLock<AppConfig>>,
    ) -> Self {
        let session = Arc::new(JsonFileSession::open(data_dir.join("tg_session.json")));
        Self {
            data_dir,
            session,
            db,
            cache,
            config,
            conn: Mutex::new(None),
            login_token: Mutex::new(None),
            password_token: Mutex::new(None),
            download_sem: Arc::new(Semaphore::new(16)),
            authed_media_dcs: Arc::new(Mutex::new(HashSet::new())),
            media_refresh_lock: Arc::new(Mutex::new(())),
            sync_running: Arc::new(AtomicBool::new(false)),
            sync_stop: Arc::new(AtomicBool::new(false)),
            sync_state: Arc::new(RwLock::new(SyncProgress {
                running: false,
                phase: "idle".to_string(),
                chat_id: 0,
                total_cached: 0,
                new_in_session: 0,
                backfill_done: false,
                detail: String::new(),
            })),
        }
    }

    pub async fn ensure_client(&self) -> Result<Client> {
        let api_id = {
            let cfg = self.config.read().await;
            cfg.api_id
                .ok_or_else(|| anyhow!("API ID не налаштовано. Введіть API ID та API Hash."))?
        };

        let mut guard = self.conn.lock().await;
        if let Some(existing) = guard.as_ref() {
            if existing.api_id == api_id && !existing.runner_task.is_finished() {
                return Ok(existing.client.clone());
            }
            existing.client.disconnect();
            existing.runner_task.abort();
        }

        let pool = SenderPool::new(Arc::clone(&self.session), api_id);
        let client = Client::new(pool.handle);
        let runner = pool.runner;
        let mut updates = pool.updates;

        let runner_task = tokio::spawn(async move {
            // Drain updates channel so SenderPool never logs channel-full warnings
            let drain = tokio::spawn(async move {
                while updates.recv().await.is_some() {}
            });
            runner.run().await;
            drain.abort();
        });

        *guard = Some(ConnectedClient {
            client: client.clone(),
            api_id,
            runner_task,
        });

        Ok(client)
    }

    /// Instant local-only auth check for fast (<50ms) cold app startup, even offline.
    pub async fn auth_status_local(&self) -> AuthStatus {
        let cfg = self.config.read().await.clone();
        let has_creds = cfg.api_id.is_some()
            && cfg
                .api_hash
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
        let pw_hint = {
            let pw = self.password_token.lock().await;
            pw.as_ref()
                .map(|t| t.hint().unwrap_or_default().to_string())
        };
        let has_login = has_creds && self.session.has_saved_login();
        AuthStatus {
            connected: false,
            authorized: has_login,
            has_api_credentials: has_creds,
            api_id: cfg.api_id,
            user_name: None,
            username: None,
            phone: None,
            needs_password: pw_hint.is_some(),
            password_hint: pw_hint,
        }
    }

    pub async fn auth_status(&self) -> AuthStatus {
        let cfg = self.config.read().await.clone();
        let has_creds = cfg.api_id.is_some()
            && cfg
                .api_hash
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);

        let pw_hint = {
            let pw = self.password_token.lock().await;
            pw.as_ref()
                .map(|t| t.hint().unwrap_or_default().to_string())
        };

        if !has_creds {
            return AuthStatus {
                connected: false,
                authorized: false,
                has_api_credentials: false,
                api_id: cfg.api_id,
                user_name: None,
                username: None,
                phone: None,
                needs_password: pw_hint.is_some(),
                password_hint: pw_hint,
            };
        }

        match self.ensure_client().await {
            Ok(client) => match client.is_authorized().await {
                Ok(true) => {
                    let me = client.get_me().await.ok();
                    AuthStatus {
                        connected: true,
                        authorized: true,
                        has_api_credentials: true,
                        api_id: cfg.api_id,
                        user_name: me.as_ref().and_then(|u| u.first_name().map(str::to_string)),
                        username: me.as_ref().and_then(|u| u.username().map(str::to_string)),
                        phone: me.as_ref().and_then(|u| u.phone().map(str::to_string)),
                        needs_password: false,
                        password_hint: None,
                    }
                }
                Ok(false) => AuthStatus {
                    connected: true,
                    authorized: false,
                    has_api_credentials: true,
                    api_id: cfg.api_id,
                    user_name: None,
                    username: None,
                    phone: None,
                    needs_password: pw_hint.is_some(),
                    password_hint: pw_hint,
                },
                Err(e) => {
                    warn!("is_authorized error (offline/network): {e}");
                    AuthStatus {
                        connected: false,
                        authorized: self.session.has_saved_login(),
                        has_api_credentials: true,
                        api_id: cfg.api_id,
                        user_name: None,
                        username: None,
                        phone: None,
                        needs_password: pw_hint.is_some(),
                        password_hint: pw_hint,
                    }
                }
            },
            Err(_) => AuthStatus {
                connected: false,
                authorized: self.session.has_saved_login(),
                has_api_credentials: true,
                api_id: cfg.api_id,
                user_name: None,
                username: None,
                phone: None,
                needs_password: pw_hint.is_some(),
                password_hint: pw_hint,
            },
        }
    }

    pub async fn request_login_code(
        &self,
        api_id: i32,
        api_hash: String,
        phone: String,
    ) -> Result<()> {
        let api_hash = api_hash.trim().to_string();
        let phone = phone.trim().to_string();
        if api_id <= 0 || api_hash.is_empty() {
            return Err(anyhow!("Введіть коректні API ID та API Hash з my.telegram.org"));
        }
        if phone.len() < 7 {
            return Err(anyhow!("Введіть номер телефону у міжнародному форматі (напр. +380...)"));
        }

        {
            let mut cfg = self.config.write().await;
            cfg.api_id = Some(api_id);
            cfg.api_hash = Some(api_hash.clone());
            cfg.save(&self.data_dir)?;
        }

        let client = self.ensure_client().await?;
        let token = client
            .request_login_code(&phone, &api_hash)
            .await
            .map_err(|e| anyhow!("Помилка відправки коду: {e}"))?;

        *self.login_token.lock().await = Some(token);
        *self.password_token.lock().await = None;
        Ok(())
    }

    pub async fn submit_login_code(&self, code: String) -> Result<AuthStatus> {
        let client = self.ensure_client().await?;
        let token = {
            let guard = self.login_token.lock().await;
            if guard.is_none() {
                return Err(anyhow!("Спочатку запросіть код підтвердження"));
            }
            // Borrow inside lock would block async; take and restore on retryable error
            drop(guard);
            self.login_token.lock().await.take().unwrap()
        };

        match client.sign_in(&token, code.trim()).await {
            Ok(_user) => {
                *self.password_token.lock().await = None;
                Ok(self.auth_status().await)
            }
            Err(SignInError::PasswordRequired(pw_token)) => {
                let hint = pw_token.hint().map(str::to_string);
                *self.password_token.lock().await = Some(pw_token);
                let mut status = self.auth_status().await;
                status.needs_password = true;
                status.password_hint = hint;
                Ok(status)
            }
            Err(SignInError::InvalidCode) => {
                // Keep token so user can retry typing the code
                *self.login_token.lock().await = Some(token);
                Err(anyhow!("Невірний код підтвердження. Спробуйте ще раз."))
            }
            Err(SignInError::SignUpRequired) => {
                Err(anyhow!("Цей номер не зареєстровано в Telegram. Спершу створіть акаунт в офіційному клієнті."))
            }
            Err(SignInError::Other(e)) => {
                *self.login_token.lock().await = Some(token);
                Err(anyhow!("Помилка входу: {e}"))
            }
            Err(SignInError::InvalidPassword(pw_token)) => {
                let hint = pw_token.hint().map(str::to_string);
                *self.password_token.lock().await = Some(pw_token);
                let mut status = self.auth_status().await;
                status.needs_password = true;
                status.password_hint = hint;
                Ok(status)
            }
        }
    }

    pub async fn submit_2fa_password(&self, password: String) -> Result<AuthStatus> {
        let client = self.ensure_client().await?;
        let pw_token = self
            .password_token
            .lock()
            .await
            .take()
            .ok_or_else(|| anyhow!("Сесія 2FA не активна. Запросіть код ще раз."))?;

        match client.check_password(pw_token, password.as_bytes()).await {
            Ok(_user) => Ok(self.auth_status().await),
            Err(SignInError::InvalidPassword(retry_token)) => {
                *self.password_token.lock().await = Some(retry_token);
                Err(anyhow!("Невірний хмарний пароль (2FA). Спробуйте ще раз."))
            }
            Err(e) => Err(anyhow!("Помилка 2FA: {e}")),
        }
    }

    pub async fn logout(&self) -> Result<()> {
        self.stop_sync();
        if let Some(existing) = self.conn.lock().await.take() {
            let _ = existing.client.sign_out().await;
            existing.client.disconnect();
            existing.runner_task.abort();
        }
        let _ = self.session.clear();
        *self.login_token.lock().await = None;
        *self.password_token.lock().await = None;
        Ok(())
    }

    pub async fn list_dialogs(&self, limit: usize) -> Result<Vec<DialogInfo>> {
        let client = self.ensure_client().await?;
        let mut iter = client.iter_dialogs();
        let mut out = Vec::new();

        while let Some(dialog) = iter.next().await.map_err(|e| anyhow!("{e}"))? {
            let peer = dialog.peer();
            let peer_ref = dialog.peer_ref();
            let kind = match peer {
                grammers_client::peer::Peer::Channel(_) => "channel",
                grammers_client::peer::Peer::Group(_) => "group",
                grammers_client::peer::Peer::Community(_) => "channel",
                grammers_client::peer::Peer::User(_) => "user",
            };
            // Focus on channels and groups (where media galleries live), but include supergroups
            if kind == "user" {
                continue;
            }
            let Some(id) = peer_ref.id.bot_api_dialog_id() else {
                continue;
            };
            let title = peer.name().unwrap_or("Без назви").to_string();
            let username = peer.username().map(str::to_string);
            let last_message = dialog
                .last_message
                .as_ref()
                .map(|m| m.text().chars().take(80).collect::<String>());

            out.push(DialogInfo {
                id,
                access_hash: Some(peer_ref.auth.hash().to_string()),
                kind: kind.to_string(),
                title,
                username,
                last_message,
            });
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    pub async fn resolve_chat(&self, input: &str) -> Result<SelectedChat> {
        let client = self.ensure_client().await?;
        let cleaned = input
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("t.me/")
            .trim_start_matches("telegram.me/")
            .trim_start_matches('@')
            .split('/')
            .next()
            .unwrap_or("")
            .trim();

        if cleaned.is_empty() {
            return Err(anyhow!("Введіть @username або посилання на канал/групу"));
        }

        let peer = client
            .resolve_username(cleaned)
            .await
            .map_err(|e| anyhow!("Не вдалося знайти чат: {e}"))?
            .ok_or_else(|| anyhow!("Канал або групу '@{cleaned}' не знайдено"))?;

        let peer_ref = peer
            .to_ref()
            .await
            .map_err(|e| anyhow!("{e}"))?
            .ok_or_else(|| anyhow!("Не вдалося отримати доступ до чату"))?;

        let id = peer_ref
            .id
            .bot_api_dialog_id()
            .ok_or_else(|| anyhow!("Некоректний ID чату"))?;

        let kind = match peer {
            grammers_client::peer::Peer::Channel(_) | grammers_client::peer::Peer::Community(_) => {
                "channel"
            }
            grammers_client::peer::Peer::Group(_) => "group",
            grammers_client::peer::Peer::User(_) => "user",
        };

        let chat = SelectedChat {
            id,
            access_hash: Some(peer_ref.auth.hash().to_string()),
            kind: kind.to_string(),
            title: peer.name().unwrap_or(cleaned).to_string(),
            username: peer.username().map(str::to_string),
        };
        Ok(chat)
    }

    pub async fn select_chat(&self, mut chat: SelectedChat) -> Result<()> {
        self.stop_sync();
        // Prefer exact uncorrupted access_hash from Rust session cache if present
        if let Some(peer_id) = PeerId::from_bot_api_dialog_id(chat.id) {
            if let Ok(Some(pr)) = self.session.peer_ref(peer_id).await {
                if pr.auth.hash() != 0 {
                    chat.access_hash = Some(pr.auth.hash().to_string());
                }
            }
        }
        self.db.upsert_chat(
            chat.id,
            chat.access_hash_i64(),
            &chat.kind,
            &chat.title,
            chat.username.as_deref(),
        )?;
        let selected_id = chat.id;
        let mut cfg = self.config.write().await;
        cfg.selected_chat = Some(chat);
        cfg.save(&self.data_dir)?;
        drop(cfg);

        let db_warm = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || {
            let _ = db_warm.refresh_hot_tags(selected_id);
        });
        Ok(())
    }

    pub async fn get_sync_status(&self) -> SyncProgress {
        let mut state = self.sync_state.read().await.clone();
        let chat_id = self.config.read().await.selected_chat.as_ref().map(|c| c.id);
        if let Some(cid) = chat_id {
            state.chat_id = cid;
            let db = Arc::clone(&self.db);
            if let Ok(Ok(cur)) =
                tokio::task::spawn_blocking(move || db.get_sync_cursor(cid)).await
            {
                state.total_cached = cur.total_cached;
                state.backfill_done = cur.backfill_done;
            }
        }
        state
    }

    pub fn stop_sync(&self) {
        self.sync_stop.store(true, Ordering::SeqCst);
    }

    /// Starts resilient two-phase background sync (catch-up newest + historical backfill).
    /// Handles 100,000+ messages with FLOOD_WAIT backoff and resumable cursors.
    pub async fn start_sync(self: &Arc<Self>, app: AppHandle, include_backfill: bool) -> Result<()> {
        if self
            .sync_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(());
        }
        self.sync_stop.store(false, Ordering::SeqCst);

        let chat = self
            .config
            .read()
            .await
            .selected_chat
            .clone()
            .ok_or_else(|| {
                self.sync_running.store(false, Ordering::SeqCst);
                anyhow!("Спочатку оберіть канал або групу")
            })?;

        let mgr = Arc::clone(self);
        tokio::spawn(async move {
            let res = mgr.run_sync_loop(app.clone(), chat.clone(), include_backfill).await;
            mgr.sync_running.store(false, Ordering::SeqCst);
            if let Err(e) = res {
                error!("Sync error: {e}");
                let cur = mgr.db.get_sync_cursor(chat.id).ok();
                mgr.emit_sync(
                    &app,
                    SyncProgress {
                        running: false,
                        phase: "error".to_string(),
                        chat_id: chat.id,
                        total_cached: cur.as_ref().map(|c| c.total_cached).unwrap_or(0),
                        new_in_session: 0,
                        backfill_done: cur.as_ref().map(|c| c.backfill_done).unwrap_or(false),
                        detail: e.to_string(),
                    },
                )
                .await;
            }
        });

        Ok(())
    }

    async fn emit_sync(&self, app: &AppHandle, state: SyncProgress) {
        *self.sync_state.write().await = state.clone();
        let _ = app.emit("sync-progress", state);
    }

    async fn resolve_peer_ref(&self, client: &Client, chat: &SelectedChat) -> Result<PeerRef> {
        let peer_id = PeerId::from_bot_api_dialog_id(chat.id)
            .ok_or_else(|| anyhow!("Невірний ID чату"))?;
        // 1. Always prefer the exact 64-bit access_hash stored directly in Rust session cache
        if let Ok(Some(pr)) = self.session.peer_ref(peer_id).await {
            if pr.auth.hash() != 0 {
                return Ok(pr);
            }
        }
        // 2. Fallback to stringified access_hash from config
        if let Some(ah) = chat.access_hash_i64() {
            if ah != 0 {
                return Ok(PeerRef {
                    id: peer_id,
                    auth: PeerAuth::from_hash(ah),
                });
            }
        }
        // 3. Resolve by username
        if let Some(uname) = chat.username.as_deref() {
            if let Ok(Some(peer)) = client.resolve_username(uname).await {
                if let Ok(Some(pr)) = peer.to_ref().await {
                    return Ok(pr);
                }
            }
        }
        // 4. Refresh dialogs from Telegram to recover exact access_hash
        if let Ok(Some(pr)) = self.refresh_peer_ref_from_dialogs(client, peer_id).await {
            return Ok(pr);
        }
        Ok(peer_id.to_ambient_ref())
    }

    async fn refresh_peer_ref_from_dialogs(
        &self,
        client: &Client,
        target_id: PeerId,
    ) -> Result<Option<PeerRef>> {
        let mut iter = client.iter_dialogs();
        let mut scanned = 0usize;
        while let Some(dialog) = iter.next().await.map_err(|e| anyhow!("{e}"))? {
            let pr = dialog.peer_ref();
            if pr.id == target_id {
                // Persist recovered exact access_hash to config
                let hash_str = pr.auth.hash().to_string();
                let mut cfg = self.config.write().await;
                if let Some(ref mut sc) = cfg.selected_chat {
                    if sc.id == target_id.bot_api_dialog_id().unwrap_or(0) {
                        sc.access_hash = Some(hash_str);
                        let _ = cfg.save(&self.data_dir);
                    }
                }
                return Ok(Some(pr));
            }
            scanned += 1;
            if scanned >= 300 {
                break;
            }
        }
        Ok(None)
    }

    async fn run_sync_loop(
        &self,
        app: AppHandle,
        chat: SelectedChat,
        include_backfill: bool,
    ) -> Result<()> {
        let client = self.ensure_client().await?;
        if !client.is_authorized().await.unwrap_or(false) {
            return Err(anyhow!("Акаунт Telegram не авторизований"));
        }

        self.db.upsert_chat(
            chat.id,
            chat.access_hash_i64(),
            &chat.kind,
            &chat.title,
            chat.username.as_deref(),
        )?;
        let mut peer_ref = self.resolve_peer_ref(&client, &chat).await?;
        let mut cursor = self.db.get_sync_cursor(chat.id)?;
        let mut new_in_session = 0u64;

        self.emit_sync(
            &app,
            SyncProgress {
                running: true,
                phase: "catching_up".to_string(),
                chat_id: chat.id,
                total_cached: cursor.total_cached,
                new_in_session,
                backfill_done: cursor.backfill_done,
                detail: "Аналіз каналу та пошук фото...".to_string(),
            },
        )
        .await;

        // Probe photo filter first: returns ONLY photo posts (zero chatter/deleted waste)
        // AND gives us exact total photo count + photo density in 1 single RPC!
        let mut filter = tl::enums::MessagesFilter::InputMessagesFilterPhotos;
        let (probe_msgs, mut total_photos_est) = self
            .fetch_photo_search_batch(
                &client,
                &mut peer_ref,
                &filter,
                0,
                0,
                100,
                &app,
                chat.id,
                cursor.total_cached,
                0,
                cursor.backfill_done,
                &mut 200u64,
            )
            .await?;

        // Fallback to Document filter if channel posts uncompressed image files instead of Photos
        let probe_msgs = if probe_msgs.is_empty() && total_photos_est == 0 {
            filter = tl::enums::MessagesFilter::InputMessagesFilterDocument;
            let (doc_msgs, doc_count) = self
                .fetch_photo_search_batch(
                    &client,
                    &mut peer_ref,
                    &filter,
                    0,
                    0,
                    100,
                    &app,
                    chat.id,
                    cursor.total_cached,
                    0,
                    cursor.backfill_done,
                    &mut 200u64,
                )
                .await?;
            total_photos_est = doc_count;
            doc_msgs
        } else {
            probe_msgs
        };

        if probe_msgs.is_empty() {
            self.db.update_sync_cursor(chat.id, None, None, Some(true))?;
        } else {
            // Compute photo density in this chat:
            // If >= 65% of sequential IDs are photos (pure art channel), channels.GetMessages(200 IDs)
            // fetches ~170-200 photos per SINGLE RPC (half as many requests as Search's 100 cap!).
            // Otherwise (supergroup with chatter/replies), messages.Search(Photos) fetches 100 pure
            // photos per RPC, skipping all text/deleted IDs on Telegram's server!
            let probe_max = probe_msgs.iter().map(|m| m.id()).max().unwrap_or(0);
            let probe_min = probe_msgs.iter().map(|m| m.id()).min().unwrap_or(0);
            let span = (probe_max - probe_min + 1).max(1) as f64;
            let density = probe_msgs.len() as f64 / span;
            let use_dense_200_mode =
                peer_ref.id.kind() == PeerKind::Channel && density >= 0.65 && probe_msgs.len() >= 50;

            info!(
                "Sync strategy for chat {}: total_photos≈{}, density={:.2}, mode={}",
                chat.id,
                total_photos_est,
                density,
                if use_dense_200_mode {
                    "channels.GetMessages(200/rpc)"
                } else {
                    "messages.Search(Photos,100/rpc)"
                }
            );

            // Immediately persist the probe batch so cards appear right away without wasting that RPC!
            let prev_max = cursor.max_synced_id.unwrap_or(0);
            let mut probe_records = Vec::with_capacity(probe_msgs.len());
            let mut probe_reached_prev = false;
            for m in &probe_msgs {
                if prev_max > 0 && m.id() <= prev_max {
                    probe_reached_prev = true;
                    continue;
                }
                if let Some(rec) = extract_message_record(chat.id, m) {
                    probe_records.push(rec);
                }
            }
            if !probe_records.is_empty() {
                let db = Arc::clone(&self.db);
                let ins = tokio::task::spawn_blocking(move || db.upsert_messages_batch(&probe_records))
                    .await?? as u64;
                new_in_session += ins;
            }
            if probe_max > 0 {
                let min_upd = if prev_max == 0 { Some(probe_min) } else { None };
                self.db
                    .update_sync_cursor(chat.id, min_upd, Some(probe_max), None)?;
            }

            // Spawn pipelined background DB writer so SQLite commits overlap 100% with network RTT
            struct WriteBatch {
                records: Vec<NewMessageRecord>,
                min_id: Option<i32>,
                max_id: Option<i32>,
            }
            let (tx, mut rx) = mpsc::channel::<WriteBatch>(16);
            let db_writer = Arc::clone(&self.db);
            let written_counter = Arc::new(std::sync::atomic::AtomicU64::new(0));
            let written_counter_task = Arc::clone(&written_counter);

            let writer_handle = tokio::spawn(async move {
                let mut buf: Vec<NewMessageRecord> = Vec::with_capacity(600);
                let mut pending_min: Option<i32> = None;
                let mut pending_max: Option<i32> = None;
                let mut last_flush = Instant::now();
                let mut last_tag_refresh = Instant::now();

                while let Some(wb) = rx.recv().await {
                    buf.extend(wb.records);
                    if let Some(lo) = wb.min_id {
                        pending_min = Some(pending_min.map_or(lo, |p| p.min(lo)));
                    }
                    if let Some(hi) = wb.max_id {
                        pending_max = Some(pending_max.map_or(hi, |p| p.max(hi)));
                    }

                    if buf.len() >= 500 || last_flush.elapsed() >= Duration::from_millis(800) {
                        let to_write = std::mem::take(&mut buf);
                        let db = Arc::clone(&db_writer);
                        if let Ok(Ok(ins)) =
                            tokio::task::spawn_blocking(move || db.upsert_messages_batch(&to_write))
                                .await
                        {
                            written_counter_task.fetch_add(ins as u64, Ordering::Relaxed);
                        }
                        if pending_min.is_some() || pending_max.is_some() {
                            let _ = db_writer.update_sync_cursor(
                                chat.id,
                                pending_min.take(),
                                pending_max.take(),
                                None,
                            );
                        }
                        db_writer.invalidate_tag_cache(chat.id);
                        if last_tag_refresh.elapsed() >= Duration::from_secs(6) {
                            let db_tags = Arc::clone(&db_writer);
                            let cid = chat.id;
                            let _ = tokio::task::spawn_blocking(move || {
                                let _ = db_tags.refresh_hot_tags(cid);
                            })
                            .await;
                            last_tag_refresh = Instant::now();
                        }
                        last_flush = Instant::now();
                    }
                }

                // Final flush on completion/pause
                if !buf.is_empty() {
                    let db = Arc::clone(&db_writer);
                    if let Ok(Ok(ins)) =
                        tokio::task::spawn_blocking(move || db.upsert_messages_batch(&buf)).await
                    {
                        written_counter_task.fetch_add(ins as u64, Ordering::Relaxed);
                    }
                }
                if pending_min.is_some() || pending_max.is_some() {
                    let _ = db_writer.update_sync_cursor(chat.id, pending_min, pending_max, None);
                }
                let db_tags = Arc::clone(&db_writer);
                let cid = chat.id;
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = db_tags.refresh_hot_tags(cid);
                })
                .await;
            });

            // Adaptive AIMD pacing: maximizes photos/minute while staying just below FLOOD_WAIT
            let mut pacing_ms: u64 = 160;
            let mut clean_streak: u32 = 0;
            let started_at = Instant::now();
            let base_cached = cursor.total_cached + new_in_session as i64;
            let mut fetched_in_loop: u64 = 0;
            let mut rpc_count: u64 = 1;

            // PHASE 1: Catch up remaining newest photos above prev_max
            if prev_max > 0 && !probe_reached_prev && !self.sync_stop.load(Ordering::SeqCst) {
                let mut offset_id = probe_min;
                while offset_id > prev_max && !self.sync_stop.load(Ordering::SeqCst) {
                    if pacing_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(pacing_ms)).await;
                    }
                    let before_pace = pacing_ms;
                    let (msgs, _) = self
                        .fetch_photo_search_batch(
                            &client,
                            &mut peer_ref,
                            &filter,
                            offset_id,
                            prev_max,
                            100,
                            &app,
                            chat.id,
                            base_cached + fetched_in_loop as i64,
                            new_in_session + fetched_in_loop,
                            cursor.backfill_done,
                            &mut pacing_ms,
                        )
                        .await?;
                    rpc_count += 1;
                    if pacing_ms == before_pace {
                        clean_streak += 1;
                        if clean_streak >= 15 {
                            pacing_ms = pacing_ms.saturating_sub(20).max(80);
                            clean_streak = 0;
                        }
                    } else {
                        clean_streak = 0;
                    }

                    if msgs.is_empty() {
                        break;
                    }
                    let mut bmin = i32::MAX;
                    let mut bmax = i32::MIN;
                    let mut recs = Vec::with_capacity(msgs.len());
                    for m in &msgs {
                        bmin = bmin.min(m.id());
                        bmax = bmax.max(m.id());
                        if let Some(rec) = extract_message_record(chat.id, m) {
                            recs.push(rec);
                        }
                    }
                    fetched_in_loop += recs.len() as u64;
                    let _ = tx
                        .send(WriteBatch {
                            records: recs,
                            min_id: None,
                            max_id: Some(bmax),
                        })
                        .await;
                    if bmin >= offset_id || bmin <= prev_max + 1 {
                        break;
                    }
                    offset_id = bmin;
                }
            }

            // PHASE 2: Historical Backfill (100% photos per RPC, or 200 IDs/RPC if dense photo channel)
            cursor = self.db.get_sync_cursor(chat.id)?;
            if include_backfill
                && !cursor.backfill_done
                && !self.sync_stop.load(Ordering::SeqCst)
            {
                let mut offset_id = cursor.min_synced_id.unwrap_or(probe_min);
                let mut dense_mode = use_dense_200_mode;
                let mut low_yield_streak = 0u32;
                let earliest_id = if dense_mode {
                    self.fetch_earliest_message_id(&client, peer_ref)
                        .await
                        .unwrap_or(1)
                        .max(1)
                } else {
                    1
                };
                let input_channel: Option<tl::enums::InputChannel> =
                    if peer_ref.id.kind() == PeerKind::Channel {
                        Some(peer_ref.into())
                    } else {
                        None
                    };

                while offset_id > earliest_id && !self.sync_stop.load(Ordering::SeqCst) {
                    if pacing_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(pacing_ms)).await;
                    }
                    let before_pace = pacing_ms;

                    let (msgs, next_offset) = if dense_mode && input_channel.is_some() {
                        // Dense photo channel: 200 IDs in 1 single RPC!
                        let hi = offset_id - 1;
                        let lo = (hi - 199).max(earliest_id);
                        let raw = self
                            .fetch_channel_ids_batch(
                                &client,
                                input_channel.as_ref().unwrap(),
                                lo,
                                hi,
                                &app,
                                chat.id,
                                base_cached + fetched_in_loop as i64,
                                new_in_session + fetched_in_loop,
                                &mut pacing_ms,
                            )
                            .await?;
                        (raw, lo)
                    } else {
                        // Supergroup / mixed chat: server-side photo filter (100 pure photos per RPC!)
                        let (raw, cnt) = self
                            .fetch_photo_search_batch(
                                &client,
                                &mut peer_ref,
                                &filter,
                                offset_id,
                                0,
                                100,
                                &app,
                                chat.id,
                                base_cached + fetched_in_loop as i64,
                                new_in_session + fetched_in_loop,
                                false,
                                &mut pacing_ms,
                            )
                            .await?;
                        if cnt > total_photos_est {
                            total_photos_est = cnt;
                        }
                        let next_off = raw.iter().map(|m| m.id()).min().unwrap_or(0);
                        (raw, next_off)
                    };

                    rpc_count += 1;
                    if pacing_ms == before_pace {
                        clean_streak += 1;
                        if clean_streak >= 15 {
                            pacing_ms = pacing_ms.saturating_sub(20).max(80);
                            clean_streak = 0;
                        }
                    } else {
                        clean_streak = 0;
                    }

                    if !dense_mode && msgs.is_empty() {
                        self.db.update_sync_cursor(chat.id, None, None, Some(true))?;
                        break;
                    }

                    let mut recs = Vec::with_capacity(msgs.len());
                    for m in &msgs {
                        if let Some(rec) = extract_message_record(chat.id, m) {
                            recs.push(rec);
                        }
                    }

                    // If dense 200-ID mode hits a noisy/deleted stretch (<65 photos/RPC),
                    // switch seamlessly to server-side photo filter so we never waste RPCs!
                    if dense_mode {
                        if recs.len() < 65 {
                            low_yield_streak += 1;
                            if low_yield_streak >= 3 {
                                dense_mode = false;
                                info!("Switching to messages.Search(Photos) due to low photo density");
                            }
                        } else {
                            low_yield_streak = 0;
                        }
                    }

                    let batch_count = recs.len() as u64;
                    fetched_in_loop += batch_count;

                    let _ = tx
                        .send(WriteBatch {
                            records: recs,
                            min_id: Some(next_offset),
                            max_id: None,
                        })
                        .await;

                    let approx_total = base_cached + fetched_in_loop as i64;
                    let elapsed = started_at.elapsed().as_secs_f64().max(0.2);
                    let rate = (fetched_in_loop as f64 / elapsed) as u64;
                    let pct_str = if total_photos_est > 0 {
                        let pct = ((approx_total as f64 / total_photos_est as f64) * 100.0)
                            .clamp(0.0, 100.0);
                        format!(
                            "{approx_total} / {total_photos_est} фото ({pct:.0}%) • ~{rate}/с • {rpc_count} зап."
                        )
                    } else {
                        format!("{approx_total} фото • ~{rate}/с • {rpc_count} зап.")
                    };

                    self.emit_sync(
                        &app,
                        SyncProgress {
                            running: true,
                            phase: "backfilling".to_string(),
                            chat_id: chat.id,
                            total_cached: approx_total,
                            new_in_session: new_in_session + fetched_in_loop,
                            backfill_done: false,
                            detail: pct_str,
                        },
                    )
                    .await;

                    if next_offset <= earliest_id || next_offset >= offset_id {
                        self.db.update_sync_cursor(chat.id, None, None, Some(true))?;
                        break;
                    }
                    offset_id = next_offset;
                }
            }

            // Close writer channel and wait for final SQLite flush
            drop(tx);
            let _ = writer_handle.await;
            self.db.invalidate_tag_cache(chat.id);
            new_in_session += written_counter.load(Ordering::Relaxed);
        }

        cursor = self.db.get_sync_cursor(chat.id)?;
        let stopped = self.sync_stop.load(Ordering::SeqCst);
        self.emit_sync(
            &app,
            SyncProgress {
                running: false,
                phase: if stopped { "idle" } else { "done" }.to_string(),
                chat_id: chat.id,
                total_cached: cursor.total_cached,
                new_in_session,
                backfill_done: cursor.backfill_done,
                detail: if stopped {
                    format!("Призупинено ({} фото в кеші)", cursor.total_cached)
                } else if cursor.backfill_done {
                    format!("Всю історію синхронізовано ({} фото)", cursor.total_cached)
                } else {
                    format!("Синхронізовано {} фото", cursor.total_cached)
                },
            },
        )
        .await;

        Ok(())
    }

    async fn fetch_earliest_message_id(&self, client: &Client, peer_ref: PeerRef) -> Option<i32> {
        let req = tl::functions::messages::GetHistory {
            peer: peer_ref.into(),
            offset_id: 1,
            offset_date: 0,
            add_offset: -1,
            limit: 1,
            max_id: 0,
            min_id: 0,
            hash: 0,
        };
        let res = client.invoke(&req).await.ok()?;
        let msgs = match res {
            tl::enums::messages::Messages::Messages(m) => m.messages,
            tl::enums::messages::Messages::Slice(m) => m.messages,
            tl::enums::messages::Messages::ChannelMessages(m) => m.messages,
            tl::enums::messages::Messages::NotModified(_) => Vec::new(),
        };
        msgs.first().map(|m| m.id()).filter(|&id| id > 0)
    }

    /// Server-side filtered photo search: returns ONLY photo posts (up to 100 per RPC)
    /// skipping all text chatter, replies, stickers, and deleted IDs on Telegram's server!
    #[allow(clippy::too_many_arguments)]
    async fn fetch_photo_search_batch(
        &self,
        client: &Client,
        peer_ref: &mut PeerRef,
        filter: &tl::enums::MessagesFilter,
        offset_id: i32,
        min_id: i32,
        limit: i32,
        app: &AppHandle,
        chat_id: i64,
        total_cached: i64,
        new_in_session: u64,
        backfill_done: bool,
        pacing_ms: &mut u64,
    ) -> Result<(Vec<tl::enums::Message>, i32)> {
        let mut retries = 0u32;
        let mut refreshed_peer = false;
        loop {
            let req = tl::functions::messages::Search {
                peer: (*peer_ref).into(),
                q: String::new(),
                from_id: None,
                saved_peer_id: None,
                saved_reaction: None,
                top_msg_id: None,
                filter: filter.clone(),
                min_date: 0,
                max_date: 0,
                offset_id,
                add_offset: 0,
                limit,
                max_id: 0,
                min_id,
                hash: 0,
            };

            match client.invoke(&req).await {
                Ok(res) => {
                    let (msgs, count) = match res {
                        tl::enums::messages::Messages::Messages(m) => {
                            let c = m.messages.len() as i32;
                            (m.messages, c)
                        }
                        tl::enums::messages::Messages::Slice(m) => (m.messages, m.count),
                        tl::enums::messages::Messages::ChannelMessages(m) => (m.messages, m.count),
                        tl::enums::messages::Messages::NotModified(m) => (Vec::new(), m.count),
                    };
                    return Ok((msgs, count));
                }
                Err(InvocationError::Rpc(err))
                    if !refreshed_peer
                        && (err.name == "CHANNEL_INVALID" || err.name == "PEER_ID_INVALID") =>
                {
                    refreshed_peer = true;
                    if let Ok(Some(fresh)) =
                        self.refresh_peer_ref_from_dialogs(client, peer_ref.id).await
                    {
                        *peer_ref = fresh;
                        continue;
                    }
                    return Err(anyhow!("Помилка Telegram API: {err}"));
                }
                Err(InvocationError::Rpc(err)) if err.name == "FLOOD_WAIT" => {
                    let wait_secs = err.value.unwrap_or(5) as u64 + 1;
                    // Back off AIMD pacing so we stay cleanly below Telegram's flood ceiling
                    *pacing_ms = (*pacing_ms + 150).min(1200);
                    info!("Search FLOOD_WAIT {wait_secs}s (new pacing={}ms)", *pacing_ms);
                    self.emit_sync(
                        app,
                        SyncProgress {
                            running: true,
                            phase: "rate_limited".to_string(),
                            chat_id,
                            total_cached,
                            new_in_session,
                            backfill_done,
                            detail: format!("Ліміт Telegram, пауза {wait_secs}с..."),
                        },
                    )
                    .await;
                    for _ in 0..wait_secs {
                        if self.sync_stop.load(Ordering::SeqCst) {
                            return Ok((Vec::new(), 0));
                        }
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
                Err(e) => {
                    retries += 1;
                    if retries >= 4 || self.sync_stop.load(Ordering::SeqCst) {
                        return Err(anyhow!("Помилка Telegram API: {e}"));
                    }
                    tokio::time::sleep(Duration::from_secs(2 * retries as u64)).await;
                }
            }
        }
    }

    /// Dense photo channel fast-path: fetches up to 200 messages in 1 single RPC!
    #[allow(clippy::too_many_arguments)]
    async fn fetch_channel_ids_batch(
        &self,
        client: &Client,
        input_channel: &tl::enums::InputChannel,
        lo: i32,
        hi: i32,
        app: &AppHandle,
        chat_id: i64,
        total_cached: i64,
        new_in_session: u64,
        pacing_ms: &mut u64,
    ) -> Result<Vec<tl::enums::Message>> {
        let ids: Vec<tl::enums::InputMessage> = (lo..=hi)
            .map(|id| tl::enums::InputMessage::Id(tl::types::InputMessageId { id }))
            .collect();
        let mut retries = 0u32;
        loop {
            let req = tl::functions::channels::GetMessages {
                channel: input_channel.clone(),
                id: ids.clone(),
            };
            match client.invoke(&req).await {
                Ok(res) => {
                    let msgs = match res {
                        tl::enums::messages::Messages::Messages(m) => m.messages,
                        tl::enums::messages::Messages::Slice(m) => m.messages,
                        tl::enums::messages::Messages::ChannelMessages(m) => m.messages,
                        tl::enums::messages::Messages::NotModified(_) => Vec::new(),
                    };
                    return Ok(msgs);
                }
                Err(InvocationError::Rpc(err)) if err.name == "FLOOD_WAIT" => {
                    let wait_secs = err.value.unwrap_or(5) as u64 + 1;
                    *pacing_ms = (*pacing_ms + 150).min(1200);
                    info!("GetMessages FLOOD_WAIT {wait_secs}s (new pacing={}ms)", *pacing_ms);
                    self.emit_sync(
                        app,
                        SyncProgress {
                            running: true,
                            phase: "rate_limited".to_string(),
                            chat_id,
                            total_cached,
                            new_in_session,
                            backfill_done: false,
                            detail: format!("Ліміт Telegram, пауза {wait_secs}с..."),
                        },
                    )
                    .await;
                    for _ in 0..wait_secs {
                        if self.sync_stop.load(Ordering::SeqCst) {
                            return Ok(Vec::new());
                        }
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
                Err(e) => {
                    retries += 1;
                    if retries >= 4 || self.sync_stop.load(Ordering::SeqCst) {
                        return Err(anyhow!("Помилка Telegram API: {e}"));
                    }
                    tokio::time::sleep(Duration::from_secs(2 * retries as u64)).await;
                }
            }
        }
    }

    /// Fetch image bytes (thumb or full) with RAM -> Disk fast-path (ZERO SQLite queries on cache hit!),
    /// 320px compact thumbnails, 512KB chunks, and automatic file_reference refresh.
    pub async fn get_image_bytes(
        &self,
        chat_id: i64,
        msg_id: i32,
        variant: &str, // "thumb" | "full"
    ) -> Result<(Vec<u8>, String), String> {
        let variant = if variant == "full" { "full" } else { "thumb" };

        // FAST PATH: RAM / Disk hit skips SQLite completely (<0.5ms!)
        if let Some(bytes) = self.cache.get_cached(chat_id, msg_id, variant).await {
            let mime = detect_image_mime(&bytes).to_string();
            return Ok((bytes, mime));
        }

        let limit_mb = self.config.read().await.cache_limit_mb;
        let db = Arc::clone(&self.db);
        let media_ref = tokio::task::spawn_blocking(move || db.get_media_ref(chat_id, msg_id))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Медіа не знайдено в базі".to_string())?;

        let bytes = self
            .cache
            .get_or_fetch(chat_id, msg_id, variant, limit_mb, || async {
                let _permit = self
                    .download_sem
                    .acquire()
                    .await
                    .map_err(|e| e.to_string())?;
                self.download_from_telegram(&media_ref, variant).await
            })
            .await?;

        let mime = if media_ref.is_document_image {
            media_ref
                .doc_mime
                .clone()
                .unwrap_or_else(|| detect_image_mime(&bytes).to_string())
        } else {
            detect_image_mime(&bytes).to_string()
        };

        Ok((bytes, mime))
    }

    async fn download_from_telegram(
        &self,
        media: &MediaRefRecord,
        variant: &str,
    ) -> Result<Vec<u8>, String> {
        let client = self.ensure_client().await.map_err(|e| e.to_string())?;
        let mut current = media.clone();
        let mut prefer_compact_m = variant == "thumb" && !current.is_document_image;

        for attempt in 0..3 {
            let location = build_input_location(&current, variant, prefer_compact_m);
            match download_location(&client, location, current.dc_id, &self.authed_media_dcs).await {
                Ok(bytes) if !bytes.is_empty() => return Ok(bytes),
                Ok(_) if prefer_compact_m => {
                    prefer_compact_m = false;
                    continue;
                }
                Ok(bytes) => return Ok(bytes),
                Err(InvocationError::Rpc(err))
                    if prefer_compact_m && (err.name == "LOCATION_INVALID" || err.name == "FILE_PARTS_INVALID") =>
                {
                    prefer_compact_m = false;
                    continue;
                }
                Err(InvocationError::Rpc(err))
                    if attempt < 2
                        && (err.name.contains("FILE_REFERENCE")
                            || err.name == "LOCATION_INVALID") =>
                {
                    if let Ok(Some(fresh)) =
                        self.refresh_message_media_batched(&client, &current).await
                    {
                        current = fresh;
                        continue;
                    }
                    return Err(format!("Помилка оновлення file_reference: {}", err.name));
                }
                Err(InvocationError::Rpc(err)) if err.name == "FLOOD_WAIT" => {
                    let secs = (err.value.unwrap_or(2) as u64).min(15);
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                }
                Err(e) if attempt < 2 => {
                    // Retry transient cold-connect / socket hiccups smoothly
                    tokio::time::sleep(Duration::from_millis(350 * (attempt as u64 + 1))).await;
                    let _ = e;
                }
                Err(e) => return Err(format!("Помилка завантаження медіа: {e}")),
            }
        }
        Err("Не вдалося завантажити зображення після повторної спроби".to_string())
    }

    /// Batched `file_reference` refresh: refreshes up to 30 surrounding messages in 1 single RPC
    /// so an entire screen of 24 expired thumbnails recovers in ~150ms instead of 24 separate RPCs!
    async fn refresh_message_media_batched(
        &self,
        client: &Client,
        stale: &MediaRefRecord,
    ) -> Result<Option<MediaRefRecord>> {
        let _guard = self.media_refresh_lock.lock().await;

        // 1. Check if a sibling thumbnail task already refreshed this msg_id!
        {
            let db = Arc::clone(&self.db);
            let (cid, mid) = (stale.chat_id, stale.msg_id);
            if let Ok(Ok(Some(existing))) =
                tokio::task::spawn_blocking(move || db.get_media_ref(cid, mid)).await
            {
                if existing.file_ref != stale.file_ref {
                    return Ok(Some(existing));
                }
            }
        }

        // 2. Gather up to 30 neighboring cached msg_ids to refresh together in 1 single RPC
        let neighbor_ids: Vec<i32> = {
            let db = Arc::clone(&self.db);
            let (cid, mid) = (stale.chat_id, stale.msg_id);
            tokio::task::spawn_blocking(move || db.get_neighbor_msg_ids(cid, mid, 30))
                .await
                .ok()
                .and_then(|r| r.ok())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| vec![stale.msg_id])
        };

        let chat = self
            .config
            .read()
            .await
            .selected_chat
            .clone()
            .ok_or_else(|| anyhow!("No chat selected"))?;
        let peer_ref = self.resolve_peer_ref(client, &chat).await?;

        let ids: Vec<tl::enums::InputMessage> = neighbor_ids
            .iter()
            .map(|&id| tl::enums::InputMessage::Id(tl::types::InputMessageId { id }))
            .collect();

        let res = if peer_ref.id.kind() == PeerKind::Channel {
            client
                .invoke(&tl::functions::channels::GetMessages {
                    channel: peer_ref.into(),
                    id: ids,
                })
                .await?
        } else {
            client
                .invoke(&tl::functions::messages::GetMessages { id: ids })
                .await?
        };

        let msgs = match res {
            tl::enums::messages::Messages::Messages(m) => m.messages,
            tl::enums::messages::Messages::Slice(m) => m.messages,
            tl::enums::messages::Messages::ChannelMessages(m) => m.messages,
            tl::enums::messages::Messages::NotModified(_) => Vec::new(),
        };

        let mut updates: Vec<(i64, i32, Vec<u8>, Option<i32>)> = Vec::with_capacity(msgs.len());
        for m in &msgs {
            if let Some(rec) = extract_message_record(stale.chat_id, m) {
                if let Some(fref) = rec.photo_file_ref {
                    updates.push((stale.chat_id, rec.msg_id, fref, rec.photo_dc_id));
                }
            }
        }

        let db = Arc::clone(&self.db);
        let (cid, mid) = (stale.chat_id, stale.msg_id);
        tokio::task::spawn_blocking(move || -> Result<Option<MediaRefRecord>> {
            db.update_file_references_batch(&updates)?;
            db.get_media_ref(cid, mid)
        })
        .await?
    }
}

fn detect_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47]) {
        "image/png"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else {
        "image/jpeg"
    }
}

fn build_input_location(
    media: &MediaRefRecord,
    variant: &str,
    prefer_compact_m: bool,
) -> tl::enums::InputFileLocation {
    if media.is_document_image {
        let thumb_size = if variant == "thumb" {
            media.thumb_type.clone().unwrap_or_default()
        } else {
            String::new()
        };
        tl::enums::InputFileLocation::InputDocumentFileLocation(
            tl::types::InputDocumentFileLocation {
                id: media.photo_id,
                access_hash: media.access_hash,
                file_reference: media.file_ref.clone(),
                thumb_size,
            },
        )
    } else {
        let thumb_size = if variant == "full" {
            media
                .full_type
                .clone()
                .or_else(|| media.thumb_type.clone())
                .unwrap_or_else(|| "x".to_string())
        } else if prefer_compact_m {
            // "m" (320px, ~20KB) is 6-10x faster than "x" (800px) on mobile card grids!
            "m".to_string()
        } else {
            media
                .thumb_type
                .clone()
                .or_else(|| media.full_type.clone())
                .unwrap_or_else(|| "m".to_string())
        };
        tl::enums::InputFileLocation::InputPhotoFileLocation(
            tl::types::InputPhotoFileLocation {
                id: media.photo_id,
                access_hash: media.access_hash,
                file_reference: media.file_ref.clone(),
                thumb_size,
            },
        )
    }
}

async fn download_location(
    client: &Client,
    location: tl::enums::InputFileLocation,
    initial_dc: i32,
    authed_media_dcs: &Mutex<HashSet<i32>>,
) -> Result<Vec<u8>, InvocationError> {
    let mut dc = initial_dc;
    let mut offset: i64 = 0;
    let limit: i32 = 512 * 1024; // 512 KB Telegram max chunk -> 1 packet per thumb, 1-2 per full
    let mut data = Vec::new();

    loop {
        let req = tl::functions::upload::GetFile {
            precise: false,
            cdn_supported: false,
            location: location.clone(),
            offset,
            limit,
        };

        match client.invoke_in_dc(dc, &req).await {
            Ok(tl::enums::upload::File::File(f)) => {
                let len = f.bytes.len();
                data.extend_from_slice(&f.bytes);
                if len < limit as usize {
                    break;
                }
                offset += len as i64;
                if data.len() > 25 * 1024 * 1024 {
                    break;
                }
            }
            Ok(tl::enums::upload::File::CdnRedirect(_)) => {
                break;
            }
            Err(InvocationError::Rpc(err)) if err.code == 303 => {
                dc = err.value.unwrap_or(dc as u32) as i32;
                continue;
            }
            Err(InvocationError::Rpc(err)) if err.name == "AUTH_KEY_UNREGISTERED" => {
                // Serialize DC auth export so 16 parallel thumbs don't spam ExportAuthorization
                let mut guard = authed_media_dcs.lock().await;
                if !guard.contains(&dc) {
                    let tl::enums::auth::ExportedAuthorization::Authorization(exp) = client
                        .invoke(&tl::functions::auth::ExportAuthorization { dc_id: dc })
                        .await?;
                    client
                        .invoke_in_dc(
                            dc,
                            &tl::functions::auth::ImportAuthorization {
                                id: exp.id,
                                bytes: exp.bytes,
                            },
                        )
                        .await?;
                    guard.insert(dc);
                }
                continue;
            }
            Err(e) => return Err(e),
        }
    }

    Ok(data)
}

pub fn extract_message_record(chat_id: i64, raw: &tl::enums::Message) -> Option<NewMessageRecord> {
    let tl::enums::Message::Message(msg) = raw else {
        return None;
    };

    let mut has_photo = false;
    let mut photo_id = None;
    let mut photo_access_hash = None;
    let mut photo_file_ref = None;
    let mut photo_dc_id = None;
    let mut photo_width = None;
    let mut photo_height = None;
    let mut thumb_type = None;
    let mut full_type = None;
    let mut stripped_thumb = None;
    let mut is_document_image = false;
    let mut doc_mime = None;

    if let Some(media) = &msg.media {
        match media {
            tl::enums::MessageMedia::Photo(mp) => {
                if let Some(tl::enums::Photo::Photo(p)) = &mp.photo {
                    has_photo = true;
                    photo_id = Some(p.id);
                    photo_access_hash = Some(p.access_hash);
                    photo_file_ref = Some(p.file_reference.clone());
                    photo_dc_id = Some(p.dc_id);

                    let mut best_thumb: Option<(String, i32)> = None;
                    let mut best_full: Option<(String, i32, i32, i32)> = None;

                    for sz in &p.sizes {
                        match sz {
                            tl::enums::PhotoSize::PhotoStrippedSize(st) => {
                                stripped_thumb = Some(st.bytes.clone());
                            }
                            tl::enums::PhotoSize::Size(s) => {
                                let area = s.w * s.h;
                                // Prefer compact "m" (~320px, ~20KB) for blazing-fast mobile grid cards
                                if s.r#type == "m"
                                    || (best_thumb.as_ref().is_none_or(|(t, _)| t != "m")
                                        && (s.r#type == "x" || s.w <= 600)
                                        && best_thumb
                                            .as_ref()
                                            .map(|(_, prev_w)| {
                                                (s.w - 320).abs() < (prev_w - 320).abs()
                                            })
                                            .unwrap_or(true))
                                {
                                    best_thumb = Some((s.r#type.clone(), s.w));
                                }
                                if best_full
                                    .as_ref()
                                    .map(|(_, prev_area, _, _)| area > *prev_area)
                                    .unwrap_or(true)
                                {
                                    best_full = Some((s.r#type.clone(), area, s.w, s.h));
                                }
                            }
                            tl::enums::PhotoSize::Progressive(s) => {
                                let area = s.w * s.h;
                                if s.r#type == "m"
                                    || (best_thumb.as_ref().is_none_or(|(t, _)| t != "m")
                                        && (s.r#type == "x" || s.w <= 600)
                                        && best_thumb
                                            .as_ref()
                                            .map(|(_, prev_w)| {
                                                (s.w - 320).abs() < (prev_w - 320).abs()
                                            })
                                            .unwrap_or(true))
                                {
                                    best_thumb = Some((s.r#type.clone(), s.w));
                                }
                                if best_full
                                    .as_ref()
                                    .map(|(_, prev_area, _, _)| area > *prev_area)
                                    .unwrap_or(true)
                                {
                                    best_full = Some((s.r#type.clone(), area, s.w, s.h));
                                }
                            }
                            _ => {}
                        }
                    }

                    thumb_type = best_thumb.map(|(t, _)| t);
                    if let Some((ft, _, w, h)) = best_full {
                        full_type = Some(ft);
                        photo_width = Some(w);
                        photo_height = Some(h);
                    }
                    if thumb_type.is_none() {
                        thumb_type = full_type.clone();
                    }
                }
            }
            tl::enums::MessageMedia::Document(md) => {
                if let Some(tl::enums::Document::Document(d)) = &md.document {
                    if d.mime_type.starts_with("image/") {
                        has_photo = true;
                        is_document_image = true;
                        doc_mime = Some(d.mime_type.clone());
                        photo_id = Some(d.id);
                        photo_access_hash = Some(d.access_hash);
                        photo_file_ref = Some(d.file_reference.clone());
                        photo_dc_id = Some(d.dc_id);

                        for attr in &d.attributes {
                            if let tl::enums::DocumentAttribute::ImageSize(sz) = attr {
                                photo_width = Some(sz.w);
                                photo_height = Some(sz.h);
                            }
                        }
                        if let Some(thumbs) = &d.thumbs {
                            for sz in thumbs {
                                match sz {
                                    tl::enums::PhotoSize::PhotoStrippedSize(st) => {
                                        stripped_thumb = Some(st.bytes.clone());
                                    }
                                    tl::enums::PhotoSize::Size(s) => {
                                        thumb_type = Some(s.r#type.clone());
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // Ignore non-photo service/chatter messages unless they have photo media
    if !has_photo {
        return None;
    }

    let dims = photo_width.zip(photo_height);
    let parsed = parse_message_text(&msg.message, msg.entities.as_deref(), dims);

    let reactions_count: i32 = msg
        .reactions
        .as_ref()
        .map(|r| {
            let tl::enums::MessageReactions::Reactions(rx) = r;
            rx.results
                .iter()
                .map(|rc| {
                    let tl::enums::ReactionCount::Count(c) = rc;
                    c.count
                })
                .sum()
        })
        .unwrap_or(0);

    let replies_count: i32 = msg
        .replies
        .as_ref()
        .map(|r| {
            let tl::enums::MessageReplies::Replies(rep) = r;
            rep.replies
        })
        .unwrap_or(0);

    Some(NewMessageRecord {
        chat_id,
        msg_id: msg.id,
        date: msg.date as i64,
        grouped_id: msg.grouped_id,
        caption_raw: parsed.caption_raw,
        prompt_raw: parsed.prompt_raw,
        author: parsed.author,
        author_tag: parsed.author_tag,
        aspect_ratio: parsed.aspect_ratio,
        bot_url: parsed.bot_url,
        reactions_count,
        replies_count,
        has_photo,
        photo_id,
        photo_access_hash,
        photo_file_ref,
        photo_dc_id,
        photo_width,
        photo_height,
        thumb_type,
        full_type,
        stripped_thumb,
        is_document_image,
        doc_mime,
        hashtags: parsed.hashtags,
        prompt_tags: parsed.prompt_tags,
    })
}
