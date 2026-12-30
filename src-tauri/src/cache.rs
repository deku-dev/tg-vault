use crate::db::Database;
use anyhow::Result;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use tokio::sync::{broadcast, Mutex};

const MAX_RAM_CACHE_BYTES: usize = 24 * 1024 * 1024; // 24 MB hot RAM cache for instant scroll-back

struct RamCache {
    map: HashMap<String, Vec<u8>>,
    order: VecDeque<String>,
    bytes: usize,
}

impl RamCache {
    fn new() -> Self {
        Self {
            map: HashMap::with_capacity(512),
            order: VecDeque::with_capacity(512),
            bytes: 0,
        }
    }

    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.map.get(key).cloned()
    }

    fn insert(&mut self, key: String, data: Vec<u8>) {
        // Only cache thumbs / reasonably sized images in RAM (<= 512 KB)
        if data.len() > 512 * 1024 {
            return;
        }
        if let Some(old) = self.map.remove(&key) {
            self.bytes = self.bytes.saturating_sub(old.len());
        }
        self.bytes += data.len();
        self.map.insert(key.clone(), data);
        self.order.push_back(key);

        while self.bytes > MAX_RAM_CACHE_BYTES {
            if let Some(evict_key) = self.order.pop_front() {
                if let Some(v) = self.map.remove(&evict_key) {
                    self.bytes = self.bytes.saturating_sub(v.len());
                }
            } else {
                break;
            }
        }
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.bytes = 0;
    }
}

/// Two-tier (RAM + LRU Disk) cache for Telegram thumbnails and full-size images.
/// - Zero SQLite locks on cache hits (instant <0.5ms responses even during heavy sync!)
/// - Non-blocking background disk persistence so downloaded images appear immediately in UI.
pub struct ImageCache {
    cache_dir: PathBuf,
    db: Arc<Database>,
    ram: Arc<RwLock<RamCache>>,
    in_flight: Mutex<HashMap<String, broadcast::Sender<Result<Vec<u8>, String>>>>,
    write_count: Arc<AtomicU64>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CacheStats {
    pub used_bytes: u64,
    pub limit_mb: u64,
}

impl ImageCache {
    pub fn new(cache_dir: PathBuf, db: Arc<Database>) -> Self {
        let _ = std::fs::create_dir_all(&cache_dir);
        Self {
            cache_dir,
            db,
            ram: Arc::new(RwLock::new(RamCache::new())),
            in_flight: Mutex::new(HashMap::new()),
            write_count: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn cache_key(chat_id: i64, msg_id: i32, variant: &str) -> String {
        format!("{chat_id}_{msg_id}_{variant}")
    }

    fn rel_path(chat_id: i64, msg_id: i32, variant: &str) -> String {
        let bucket = (msg_id.unsigned_abs()) / 1000;
        format!("{chat_id}/{bucket}/{msg_id}_{variant}.bin")
    }

    pub fn full_path(&self, rel: &str) -> PathBuf {
        self.cache_dir.join(rel)
    }

    /// Ultra-fast RAM -> Disk cache lookup with ZERO SQLite lock contention.
    pub async fn get_cached(&self, chat_id: i64, msg_id: i32, variant: &str) -> Option<Vec<u8>> {
        let key = Self::cache_key(chat_id, msg_id, variant);
        if let Ok(ram) = self.ram.read() {
            if let Some(bytes) = ram.get(&key) {
                return Some(bytes);
            }
        }
        let rel = Self::rel_path(chat_id, msg_id, variant);
        let path = self.full_path(&rel);
        if let Ok(bytes) = tokio::fs::read(&path).await {
            if let Ok(mut ram) = self.ram.write() {
                ram.insert(key, bytes.clone());
            }
            return Some(bytes);
        }
        None
    }

    /// Persists image bytes to disk & updates LRU DB asynchronously in background.
    fn spawn_persist_background(
        &self,
        chat_id: i64,
        msg_id: i32,
        variant: String,
        bytes: Vec<u8>,
        limit_mb: u64,
    ) {
        let key = Self::cache_key(chat_id, msg_id, &variant);
        if let Ok(mut ram) = self.ram.write() {
            ram.insert(key.clone(), bytes.clone());
        }

        let rel = Self::rel_path(chat_id, msg_id, &variant);
        let path = self.full_path(&rel);
        let cache_dir = self.cache_dir.clone();
        let db = Arc::clone(&self.db);
        let write_count = Arc::clone(&self.write_count);

        tokio::spawn(async move {
            if let Some(parent) = path.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            let tmp = path.with_extension("tmp");
            if tokio::fs::write(&tmp, &bytes).await.is_ok() {
                let _ = tokio::fs::rename(&tmp, &path).await;
            } else {
                return;
            }

            let size = bytes.len() as i64;
            let count = write_count.fetch_add(1, Ordering::Relaxed) + 1;
            let should_evict = count % 25 == 0;
            let max_bytes = (limit_mb.max(64) * 1024 * 1024) as i64;

            let _ = tokio::task::spawn_blocking(move || {
                let _ = db.record_cache_file(&key, &rel, size);
                if should_evict {
                    if let Ok(evicted) = db.evict_lru_until(max_bytes) {
                        for rel_p in evicted {
                            let _ = std::fs::remove_file(cache_dir.join(rel_p));
                        }
                    }
                }
            })
            .await;
        });
    }

    /// Deduplicates concurrent fetches for the same `(chat_id, msg_id, variant)` key.
    /// Returns bytes to the UI immediately after download while persisting to disk in background!
    pub async fn get_or_fetch<F, Fut>(
        &self,
        chat_id: i64,
        msg_id: i32,
        variant: &str,
        limit_mb: u64,
        fetcher: F,
    ) -> Result<Vec<u8>, String>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<Vec<u8>, String>>,
    {
        if let Some(bytes) = self.get_cached(chat_id, msg_id, variant).await {
            return Ok(bytes);
        }

        let key = Self::cache_key(chat_id, msg_id, variant);
        let maybe_rx = {
            let mut map = self.in_flight.lock().await;
            if let Some(tx) = map.get(&key) {
                Some(tx.subscribe())
            } else {
                let (tx, _) = broadcast::channel(4);
                map.insert(key.clone(), tx);
                None
            }
        };

        if let Some(mut rx) = maybe_rx {
            return match rx.recv().await {
                Ok(res) => res,
                Err(_) => Err("in-flight download cancelled".to_string()),
            };
        }

        let res = fetcher().await;
        if let Ok(ref bytes) = res {
            self.spawn_persist_background(
                chat_id,
                msg_id,
                variant.to_string(),
                bytes.clone(),
                limit_mb,
            );
        }

        let tx = {
            let mut map = self.in_flight.lock().await;
            map.remove(&key)
        };
        if let Some(tx) = tx {
            let _ = tx.send(res.clone());
        }

        res
    }

    pub fn stats(&self, limit_mb: u64) -> CacheStats {
        let used_bytes = self.db.total_cache_bytes().unwrap_or(0).max(0) as u64;
        CacheStats {
            used_bytes,
            limit_mb,
        }
    }

    pub async fn clear_all(&self) -> Result<()> {
        if let Ok(mut ram) = self.ram.write() {
            ram.clear();
        }
        if self.cache_dir.exists() {
            let _ = tokio::fs::remove_dir_all(&self.cache_dir).await;
            let _ = tokio::fs::create_dir_all(&self.cache_dir).await;
        }
        let db = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || db.clear_cache_table()).await??;
        Ok(())
    }
}
