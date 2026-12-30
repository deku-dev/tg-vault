use crate::db::Database;
use anyhow::Result;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex};

/// LRU disk cache for Telegram thumbnails and full-size images with in-flight request deduplication.
pub struct ImageCache {
    cache_dir: PathBuf,
    db: Arc<Database>,
    in_flight: Mutex<HashMap<String, broadcast::Sender<Result<Vec<u8>, String>>>>,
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
            in_flight: Mutex::new(HashMap::new()),
        }
    }

    pub fn cache_key(chat_id: i64, msg_id: i32, variant: &str) -> String {
        format!("{chat_id}_{msg_id}_{variant}")
    }

    fn rel_path(chat_id: i64, msg_id: i32, variant: &str) -> String {
        // Bucket files by msg_id / 1000 so a single directory never holds 100k+ files on Android FS
        let bucket = (msg_id.unsigned_abs()) / 1000;
        format!("{chat_id}/{bucket}/{msg_id}_{variant}.bin")
    }

    pub fn full_path(&self, rel: &str) -> PathBuf {
        self.cache_dir.join(rel)
    }

    pub async fn get_cached(&self, chat_id: i64, msg_id: i32, variant: &str) -> Option<Vec<u8>> {
        let key = Self::cache_key(chat_id, msg_id, variant);
        let rel = Self::rel_path(chat_id, msg_id, variant);
        let path = self.full_path(&rel);
        if let Ok(bytes) = tokio::fs::read(&path).await {
            let db = Arc::clone(&self.db);
            let k = key;
            tokio::task::spawn_blocking(move || {
                let _ = db.touch_cache_file(&k);
            });
            return Some(bytes);
        }
        None
    }

    pub async fn put_cached(
        &self,
        chat_id: i64,
        msg_id: i32,
        variant: &str,
        bytes: &[u8],
        limit_mb: u64,
    ) -> Result<()> {
        let key = Self::cache_key(chat_id, msg_id, variant);
        let rel = Self::rel_path(chat_id, msg_id, variant);
        let path = self.full_path(&rel);
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let tmp = path.with_extension("tmp");
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;

        let size = bytes.len() as i64;
        let db = Arc::clone(&self.db);
        let cache_dir = self.cache_dir.clone();
        let max_bytes = (limit_mb.max(64) * 1024 * 1024) as i64;

        tokio::task::spawn_blocking(move || {
            let _ = db.record_cache_file(&key, &rel, size);
            if let Ok(evicted) = db.evict_lru_until(max_bytes) {
                for rel_p in evicted {
                    let _ = std::fs::remove_file(cache_dir.join(rel_p));
                }
            }
        })
        .await?;

        Ok(())
    }

    /// Deduplicates concurrent fetches for the same `(chat_id, msg_id, variant)` key.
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
            let _ = self
                .put_cached(chat_id, msg_id, variant, bytes, limit_mb)
                .await;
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
        if self.cache_dir.exists() {
            let _ = tokio::fs::remove_dir_all(&self.cache_dir).await;
            let _ = tokio::fs::create_dir_all(&self.cache_dir).await;
        }
        let db = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || db.clear_cache_table()).await??;
        Ok(())
    }
}
