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
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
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
            download_sem: Arc::new(Semaphore::new(10)),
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
                    warn!("is_authorized error: {e}");
                    AuthStatus {
                        connected: false,
                        authorized: false,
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
                authorized: false,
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
        let mut cfg = self.config.write().await;
        cfg.selected_chat = Some(chat);
        cfg.save(&self.data_dir)?;
        Ok(())
    }

    pub async fn get_sync_status(&self) -> SyncProgress {
        let mut state = self.sync_state.read().await.clone();
        if let Some(chat) = self.config.read().await.selected_chat.as_ref() {
            state.chat_id = chat.id;
            if let Ok(cur) = self.db.get_sync_cursor(chat.id) {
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
                detail: "Визначення меж каналу...".to_string(),
            },
        )
        .await;

        // Fast parallel path for broadcast channels & supergroups (PeerKind::Channel)
        if peer_ref.id.kind() == PeerKind::Channel {
            let latest_batch = self
                .fetch_history_batch_resilient(
                    &client,
                    &mut peer_ref,
                    0,
                    1,
                    &app,
                    chat.id,
                    cursor.total_cached,
                    0,
                    cursor.backfill_done,
                )
                .await?;
            let latest_id = latest_batch.first().map(|m| m.id()).unwrap_or(0);
            if latest_id <= 0 {
                self.db.update_sync_cursor(chat.id, None, None, Some(true))?;
            } else {
                // Find earliest existing message ID in 1 RPC so we skip deleted leading ranges
                let earliest_id = self
                    .fetch_earliest_message_id(&client, peer_ref)
                    .await
                    .unwrap_or(1)
                    .max(1);

                // PHASE 1: Catch up newest messages above max_synced_id
                let prev_max = cursor.max_synced_id.unwrap_or(0);
                if latest_id > prev_max && !self.sync_stop.load(Ordering::SeqCst) {
                    let catchup_low = if prev_max > 0 {
                        prev_max + 1
                    } else if include_backfill {
                        earliest_id
                    } else {
                        (latest_id - 1000).max(earliest_id)
                    };
                    let added = self
                        .sync_channel_range_parallel(
                            &app,
                            &client,
                            peer_ref,
                            chat.id,
                            catchup_low,
                            latest_id,
                            if prev_max == 0 && include_backfill {
                                "backfilling"
                            } else {
                                "catching_up"
                            },
                            cursor.total_cached,
                            &mut new_in_session,
                            prev_max == 0 && include_backfill,
                        )
                        .await?;
                    let _ = added;
                    if prev_max == 0 && include_backfill && !self.sync_stop.load(Ordering::SeqCst) {
                        self.db.update_sync_cursor(chat.id, None, None, Some(true))?;
                    }
                }

                // PHASE 2: Backfill older history below min_synced_id
                cursor = self.db.get_sync_cursor(chat.id)?;
                if include_backfill
                    && !cursor.backfill_done
                    && !self.sync_stop.load(Ordering::SeqCst)
                {
                    let cur_min = cursor.min_synced_id.unwrap_or(latest_id + 1);
                    if cur_min > earliest_id {
                        let _ = self
                            .sync_channel_range_parallel(
                                &app,
                                &client,
                                peer_ref,
                                chat.id,
                                earliest_id,
                                cur_min - 1,
                                "backfilling",
                                cursor.total_cached,
                                &mut new_in_session,
                                true,
                            )
                            .await?;
                    }
                    if !self.sync_stop.load(Ordering::SeqCst) {
                        self.db.update_sync_cursor(chat.id, None, None, Some(true))?;
                    }
                }
            }
        } else {
            // Legacy small group fallback: fast unthrottled GetHistory with batched DB writes
            let stop_at_id = cursor.max_synced_id.unwrap_or(0);
            let mut offset_id = 0i32;
            let mut pending: Vec<NewMessageRecord> = Vec::with_capacity(600);
            let mut pending_min = i32::MAX;
            let mut pending_max = i32::MIN;

            loop {
                if self.sync_stop.load(Ordering::SeqCst) {
                    break;
                }
                let batch = self
                    .fetch_history_batch_resilient(
                        &client,
                        &mut peer_ref,
                        offset_id,
                        100,
                        &app,
                        chat.id,
                        cursor.total_cached + new_in_session as i64,
                        new_in_session,
                        cursor.backfill_done,
                    )
                    .await?;
                if batch.is_empty() {
                    self.db.update_sync_cursor(chat.id, None, None, Some(true))?;
                    break;
                }

                let mut reached_existing = false;
                let mut batch_min = i32::MAX;
                for raw_msg in batch {
                    let id = raw_msg.id();
                    if id <= stop_at_id && stop_at_id > 0 {
                        reached_existing = true;
                        continue;
                    }
                    batch_min = batch_min.min(id);
                    pending_min = pending_min.min(id);
                    pending_max = pending_max.max(id);
                    if let Some(rec) = extract_message_record(chat.id, &raw_msg) {
                        pending.push(rec);
                    }
                }

                if batch_min != i32::MAX {
                    offset_id = batch_min;
                }

                if pending.len() >= 500 || reached_existing || offset_id <= 1 {
                    let to_write = std::mem::take(&mut pending);
                    if !to_write.is_empty() {
                        let db = Arc::clone(&self.db);
                        let inserted = tokio::task::spawn_blocking(move || {
                            db.upsert_messages_batch(&to_write)
                        })
                        .await??;
                        new_in_session += inserted as u64;
                    }
                    if pending_min != i32::MAX {
                        self.db.update_sync_cursor(
                            chat.id,
                            Some(pending_min),
                            Some(pending_max),
                            None,
                        )?;
                        pending_min = i32::MAX;
                        pending_max = i32::MIN;
                    }
                    cursor = self.db.get_sync_cursor(chat.id)?;
                    self.emit_sync(
                        &app,
                        SyncProgress {
                            running: true,
                            phase: "backfilling".to_string(),
                            chat_id: chat.id,
                            total_cached: cursor.total_cached,
                            new_in_session,
                            backfill_done: cursor.backfill_done,
                            detail: format!(
                                "Індексація: {} постів (ID #{})",
                                cursor.total_cached, offset_id
                            ),
                        },
                    )
                    .await;
                }

                if reached_existing || offset_id <= 1 {
                    if offset_id <= 1 {
                        self.db.update_sync_cursor(chat.id, None, None, Some(true))?;
                    }
                    break;
                }
            }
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
                    format!("Призупинено ({} в кеші)", cursor.total_cached)
                } else if cursor.backfill_done {
                    format!("Всю історію синхронізовано ({} постів)", cursor.total_cached)
                } else {
                    format!("Синхронізовано {} постів", cursor.total_cached)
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

    /// Ultra-fast 6-worker parallel channel sync using `channels.GetMessages` (200 IDs per RPC)
    /// decoupled from SQLite via an async producer-consumer mega-batch writer.
    #[allow(clippy::too_many_arguments)]
    async fn sync_channel_range_parallel(
        &self,
        app: &AppHandle,
        client: &Client,
        peer_ref: PeerRef,
        chat_id: i64,
        low_id: i32,
        high_id: i32,
        phase: &str,
        initial_cached: i64,
        new_in_session: &mut u64,
        update_min_watermark: bool,
    ) -> Result<u64> {
        if high_id < low_id {
            return Ok(0);
        }

        const CHUNK_SIZE: i32 = 200;
        const WORKERS: usize = 6;

        // Build descending chunks so newest posts are indexed & visible FIRST!
        let mut chunks: Vec<(i32, i32)> = Vec::new();
        let mut cur_hi = high_id;
        while cur_hi >= low_id {
            let cur_lo = (cur_hi - CHUNK_SIZE + 1).max(low_id);
            chunks.push((cur_lo, cur_hi));
            cur_hi = cur_lo - 1;
        }
        let total_chunks = chunks.len();
        let chunks = Arc::new(chunks);
        let next_idx = Arc::new(AtomicUsize::new(0));
        let flood_until_ms = Arc::new(AtomicU64::new(0));
        let pacing_ms = Arc::new(AtomicU64::new(0));

        struct ChunkResult {
            idx: usize,
            lo: i32,
            hi: i32,
            records: Vec<NewMessageRecord>,
        }

        let (tx, mut rx) = mpsc::channel::<ChunkResult>(32);

        // Spawn 6 parallel MTProto workers
        let mut worker_handles = Vec::with_capacity(WORKERS);
        for _ in 0..WORKERS {
            let client = client.clone();
            let chunks = Arc::clone(&chunks);
            let next_idx = Arc::clone(&next_idx);
            let stop_flag = Arc::clone(&self.sync_stop);
            let flood_until_ms = Arc::clone(&flood_until_ms);
            let pacing_ms = Arc::clone(&pacing_ms);
            let tx = tx.clone();

            worker_handles.push(tokio::spawn(async move {
                let input_channel: tl::enums::InputChannel = peer_ref.into();
                loop {
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= chunks.len() {
                        break;
                    }
                    let (lo, hi) = chunks[idx];
                    let ids: Vec<tl::enums::InputMessage> = (lo..=hi)
                        .map(|id| tl::enums::InputMessage::Id(tl::types::InputMessageId { id }))
                        .collect();

                    let mut retries = 0u32;
                    let raw_msgs = loop {
                        if stop_flag.load(Ordering::SeqCst) {
                            return;
                        }
                        // Respect shared flood-wait backoff across all workers
                        let now = now_ms();
                        let wait_until = flood_until_ms.load(Ordering::Relaxed);
                        if wait_until > now {
                            let sleep_ms = (wait_until - now).min(1000);
                            tokio::time::sleep(Duration::from_millis(sleep_ms)).await;
                            continue;
                        }
                        let pace = pacing_ms.load(Ordering::Relaxed);
                        if pace > 0 {
                            tokio::time::sleep(Duration::from_millis(pace)).await;
                        }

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
                                break msgs;
                            }
                            Err(InvocationError::Rpc(err)) if err.name == "FLOOD_WAIT" => {
                                let wait_s = err.value.unwrap_or(3) as u64 + 1;
                                let target = now_ms() + wait_s * 1000;
                                flood_until_ms.fetch_max(target, Ordering::SeqCst);
                                let cur_p = pacing_ms.load(Ordering::Relaxed);
                                pacing_ms.store((cur_p + 25).min(150), Ordering::Relaxed);
                                info!("Parallel sync FLOOD_WAIT {wait_s}s");
                            }
                            Err(e) => {
                                retries += 1;
                                if retries >= 4 {
                                    warn!("Chunk {lo}..={hi} failed after retries: {e}");
                                    break Vec::new();
                                }
                                tokio::time::sleep(Duration::from_millis(400 * retries as u64))
                                    .await;
                            }
                        }
                    };

                    let mut records = Vec::with_capacity(raw_msgs.len());
                    for raw_msg in &raw_msgs {
                        if let Some(rec) = extract_message_record(chat_id, raw_msg) {
                            records.push(rec);
                        }
                    }

                    if tx
                        .send(ChunkResult {
                            idx,
                            lo,
                            hi,
                            records,
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        drop(tx);

        // Consumer: mega-batch SQLite writes + contiguous watermark tracking + throttled UI updates
        let started_at = Instant::now();
        let mut last_flush = Instant::now();
        let mut last_emit = Instant::now();
        let mut pending: Vec<NewMessageRecord> = Vec::with_capacity(1024);
        let mut completed_set: BTreeSet<usize> = BTreeSet::new();
        let mut contiguous_done = 0usize;
        let mut scanned_ids = 0u64;
        let mut range_inserted = 0u64;
        let total_span = (high_id - low_id + 1).max(1) as f64;
        let mut highest_seen = high_id;

        while let Some(res) = rx.recv().await {
            scanned_ids += (res.hi - res.lo + 1) as u64;
            completed_set.insert(res.idx);
            while completed_set.remove(&contiguous_done) {
                contiguous_done += 1;
            }
            if !res.records.is_empty() {
                pending.extend(res.records);
            }

            let should_flush = pending.len() >= 600
                || last_flush.elapsed() >= Duration::from_millis(650)
                || contiguous_done == total_chunks;

            if should_flush {
                if !pending.is_empty() {
                    let to_write = std::mem::take(&mut pending);
                    let db = Arc::clone(&self.db);
                    let inserted = tokio::task::spawn_blocking(move || {
                        db.upsert_messages_batch(&to_write)
                    })
                    .await?? as u64;
                    range_inserted += inserted;
                    *new_in_session += inserted;
                }

                // Advance persistent cursor ONLY up to the contiguous watermark (100% crash/pause safe!)
                if contiguous_done > 0 {
                    let (wm_lo, _) = chunks[contiguous_done - 1];
                    let min_opt = if update_min_watermark {
                        Some(wm_lo)
                    } else {
                        None
                    };
                    let _ = self
                        .db
                        .update_sync_cursor(chat_id, min_opt, Some(highest_seen), None);
                    highest_seen = high_id;
                }
                last_flush = Instant::now();
            }

            if last_emit.elapsed() >= Duration::from_millis(350) || contiguous_done == total_chunks {
                let elapsed = started_at.elapsed().as_secs_f64().max(0.1);
                let ids_per_sec = (scanned_ids as f64 / elapsed) as u64;
                let pct = ((scanned_ids as f64 / total_span) * 100.0).min(100.0);
                let flood_rem = flood_until_ms
                    .load(Ordering::Relaxed)
                    .saturating_sub(now_ms())
                    / 1000;
                let detail = if flood_rem > 0 {
                    format!("Ліміт Telegram, пауза {flood_rem}с... ({pct:.0}%)")
                } else {
                    format!(
                        "Швидка синхронізація: {pct:.0}% • {} постів (~{ids_per_sec} ID/с)",
                        initial_cached + range_inserted as i64
                    )
                };
                self.emit_sync(
                    app,
                    SyncProgress {
                        running: true,
                        phase: if flood_rem > 0 {
                            "rate_limited".to_string()
                        } else {
                            phase.to_string()
                        },
                        chat_id,
                        total_cached: initial_cached + range_inserted as i64,
                        new_in_session: *new_in_session,
                        backfill_done: false,
                        detail,
                    },
                )
                .await;
                last_emit = Instant::now();
            }
        }

        // Flush any remaining records
        if !pending.is_empty() {
            let db = Arc::clone(&self.db);
            let inserted =
                tokio::task::spawn_blocking(move || db.upsert_messages_batch(&pending)).await??
                    as u64;
            range_inserted += inserted;
            *new_in_session += inserted;
        }
        if contiguous_done > 0 {
            let (wm_lo, _) = chunks[contiguous_done - 1];
            let min_opt = if update_min_watermark {
                Some(wm_lo)
            } else {
                None
            };
            let _ = self
                .db
                .update_sync_cursor(chat_id, min_opt, Some(high_id), None);
        }

        for h in worker_handles {
            let _ = h.await;
        }

        Ok(range_inserted)
    }

    #[allow(clippy::too_many_arguments)]
    async fn fetch_history_batch_resilient(
        &self,
        client: &Client,
        peer_ref: &mut PeerRef,
        offset_id: i32,
        limit: i32,
        app: &AppHandle,
        chat_id: i64,
        total_cached: i64,
        new_in_session: u64,
        backfill_done: bool,
    ) -> Result<Vec<tl::enums::Message>> {
        let mut retries = 0u32;
        let mut refreshed_peer = false;
        loop {
            let req = tl::functions::messages::GetHistory {
                peer: (*peer_ref).into(),
                offset_id,
                offset_date: 0,
                add_offset: 0,
                limit,
                max_id: 0,
                min_id: 0,
                hash: 0,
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
                Err(InvocationError::Rpc(err))
                    if !refreshed_peer
                        && (err.name == "CHANNEL_INVALID" || err.name == "PEER_ID_INVALID") =>
                {
                    refreshed_peer = true;
                    info!("Refreshing peer access_hash after {}", err.name);
                    if let Ok(Some(fresh)) = self.refresh_peer_ref_from_dialogs(client, peer_ref.id).await {
                        *peer_ref = fresh;
                        continue;
                    }
                    return Err(anyhow!("Помилка Telegram API: {err}"));
                }
                Err(InvocationError::Rpc(err)) if err.name == "FLOOD_WAIT" => {
                    let wait_secs = err.value.unwrap_or(5) as u64 + 1;
                    info!("FLOOD_WAIT {wait_secs}s while syncing chat {chat_id}");
                    self.emit_sync(
                        app,
                        SyncProgress {
                            running: true,
                            phase: "rate_limited".to_string(),
                            chat_id,
                            total_cached,
                            new_in_session,
                            backfill_done,
                            detail: format!("Ліміт Telegram, чекаємо {wait_secs}с..."),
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

    /// Fetch image bytes (thumb or full) using LRU disk cache + lazy Telegram download + auto file_reference refresh.
    pub async fn get_image_bytes(
        &self,
        chat_id: i64,
        msg_id: i32,
        variant: &str, // "thumb" | "full"
    ) -> Result<(Vec<u8>, String), String> {
        let variant = if variant == "full" { "full" } else { "thumb" };
        let limit_mb = self.config.read().await.cache_limit_mb;

        let db = Arc::clone(&self.db);
        let media_ref = tokio::task::spawn_blocking(move || db.get_media_ref(chat_id, msg_id))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Медіа не знайдено в базі".to_string())?;

        let mime = if media_ref.is_document_image {
            media_ref
                .doc_mime
                .clone()
                .unwrap_or_else(|| "image/jpeg".to_string())
        } else {
            "image/jpeg".to_string()
        };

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

        Ok((bytes, mime))
    }

    async fn download_from_telegram(
        &self,
        media: &MediaRefRecord,
        variant: &str,
    ) -> Result<Vec<u8>, String> {
        let client = self.ensure_client().await.map_err(|e| e.to_string())?;
        let mut current = media.clone();

        for attempt in 0..2 {
            let location = build_input_location(&current, variant);
            match download_location(&client, location, current.dc_id).await {
                Ok(bytes) => return Ok(bytes),
                Err(InvocationError::Rpc(err))
                    if attempt == 0
                        && (err.name.contains("FILE_REFERENCE")
                            || err.name == "LOCATION_INVALID") =>
                {
                    // Refresh expired file_reference by fetching just this message ID!
                    if let Ok(Some(fresh)) = self.refresh_message_media(&client, current.chat_id, current.msg_id).await {
                        current = fresh;
                        continue;
                    }
                    return Err(format!("Помилка оновлення file_reference: {}", err.name));
                }
                Err(InvocationError::Rpc(err)) if err.name == "FLOOD_WAIT" => {
                    let secs = (err.value.unwrap_or(2) as u64).min(15);
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                }
                Err(e) => return Err(format!("Помилка завантаження медіа: {e}")),
            }
        }
        Err("Не вдалося завантажити зображення після повторної спроби".to_string())
    }

    async fn refresh_message_media(
        &self,
        client: &Client,
        chat_id: i64,
        msg_id: i32,
    ) -> Result<Option<MediaRefRecord>> {
        let chat = self
            .config
            .read()
            .await
            .selected_chat
            .clone()
            .ok_or_else(|| anyhow!("No chat selected"))?;
        let peer_ref = self.resolve_peer_ref(client, &chat).await?;

        let id = vec![tl::enums::InputMessage::Id(tl::types::InputMessageId {
            id: msg_id,
        })];
        let res = if peer_ref.id.kind() == PeerKind::Channel {
            client
                .invoke(&tl::functions::channels::GetMessages {
                    channel: peer_ref.into(),
                    id,
                })
                .await?
        } else {
            client
                .invoke(&tl::functions::messages::GetMessages { id })
                .await?
        };

        let msgs = match res {
            tl::enums::messages::Messages::Messages(m) => m.messages,
            tl::enums::messages::Messages::Slice(m) => m.messages,
            tl::enums::messages::Messages::ChannelMessages(m) => m.messages,
            tl::enums::messages::Messages::NotModified(_) => Vec::new(),
        };

        for m in msgs {
            if m.id() == msg_id {
                if let Some(rec) = extract_message_record(chat_id, &m) {
                    if let Some(ref fref) = rec.photo_file_ref {
                        self.db
                            .update_file_reference(chat_id, msg_id, fref, rec.photo_dc_id)?;
                    }
                    return self.db.get_media_ref(chat_id, msg_id);
                }
            }
        }
        Ok(None)
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn build_input_location(media: &MediaRefRecord, variant: &str) -> tl::enums::InputFileLocation {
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
) -> Result<Vec<u8>, InvocationError> {
    let mut dc = initial_dc;
    let mut offset: i64 = 0;
    let limit: i32 = 256 * 1024; // 256 KB chunks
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
                // Safety guard: max 25 MB image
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
                // Export auth from home DC to media DC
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
                                // Prefer medium thumbnail around 320-800px wide for sharp fast cards
                                if (s.r#type == "m" || s.r#type == "x" || s.w <= 800)
                                    && best_thumb
                                        .as_ref()
                                        .map(|(_, prev_w)| {
                                            (s.w - 480).abs() < (prev_w - 480).abs()
                                        })
                                        .unwrap_or(true)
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
                                if (s.r#type == "m" || s.r#type == "x" || s.w <= 800)
                                    && best_thumb
                                        .as_ref()
                                        .map(|(_, prev_w)| {
                                            (s.w - 480).abs() < (prev_w - 480).abs()
                                        })
                                        .unwrap_or(true)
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
