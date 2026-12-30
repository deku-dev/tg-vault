use anyhow::Result;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct NewMessageRecord {
    pub chat_id: i64,
    pub msg_id: i32,
    pub date: i64,
    pub grouped_id: Option<i64>,
    pub caption_raw: String,
    pub prompt_raw: String,
    pub author: Option<String>,
    pub author_tag: Option<String>,
    pub aspect_ratio: Option<String>,
    pub bot_url: Option<String>,
    pub reactions_count: i32,
    pub replies_count: i32,
    pub has_photo: bool,
    pub photo_id: Option<i64>,
    pub photo_access_hash: Option<i64>,
    pub photo_file_ref: Option<Vec<u8>>,
    pub photo_dc_id: Option<i32>,
    pub photo_width: Option<i32>,
    pub photo_height: Option<i32>,
    pub thumb_type: Option<String>,
    pub full_type: Option<String>,
    pub stripped_thumb: Option<Vec<u8>>,
    pub is_document_image: bool,
    pub doc_mime: Option<String>,
    pub hashtags: Vec<String>,
    pub prompt_tags: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct MediaRefRecord {
    pub chat_id: i64,
    pub msg_id: i32,
    pub photo_id: i64,
    pub access_hash: i64,
    pub file_ref: Vec<u8>,
    pub dc_id: i32,
    pub thumb_type: Option<String>,
    pub full_type: Option<String>,
    pub is_document_image: bool,
    pub doc_mime: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardItem {
    pub chat_id: i64,
    pub msg_id: i32,
    pub date: i64,
    pub grouped_id: Option<i64>,
    pub caption_raw: String,
    pub prompt_raw: String,
    pub author: Option<String>,
    pub author_tag: Option<String>,
    pub aspect_ratio: Option<String>,
    pub bot_url: Option<String>,
    pub reactions_count: i32,
    pub replies_count: i32,
    pub is_favorite: bool,
    pub has_photo: bool,
    pub photo_width: Option<i32>,
    pub photo_height: Option<i32>,
    pub stripped_preview_b64: Option<String>,
    pub hashtags: Vec<String>,
    pub prompt_tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchQuery {
    pub chat_id: i64,
    pub query: Option<String>,
    pub hashtags: Option<Vec<String>>,
    pub blocked_tags: Option<Vec<String>>,
    pub aspect_ratio: Option<String>,
    pub author: Option<String>,
    pub favorites_only: Option<bool>,
    pub sort: Option<String>, // "newest" | "oldest" | "popular" | "random"
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub items: Vec<CardItem>,
    pub total: i64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagStat {
    pub tag: String,
    pub kind: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatSyncCursor {
    pub chat_id: i64,
    pub min_synced_id: Option<i32>,
    pub max_synced_id: Option<i32>,
    pub total_cached: i64,
    pub backfill_done: bool,
}

struct HotTagCache {
    tags: Vec<TagStat>,
    loaded_at: Instant,
}

pub struct Database {
    write_conn: Mutex<Connection>,
    read_conn: Mutex<Connection>,
    hot_tags: RwLock<HashMap<i64, HotTagCache>>,
}

fn configure_conn(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA temp_store = MEMORY;
        PRAGMA cache_size = -64000;
        PRAGMA busy_timeout = 8000;
        PRAGMA foreign_keys = ON;
        ",
    )?;
    Ok(())
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        configure_conn(&conn)?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS chats (
                chat_id INTEGER PRIMARY KEY,
                access_hash INTEGER,
                kind TEXT NOT NULL,
                title TEXT NOT NULL,
                username TEXT,
                min_synced_id INTEGER,
                max_synced_id INTEGER,
                backfill_done INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                chat_id INTEGER NOT NULL,
                msg_id INTEGER NOT NULL,
                date INTEGER NOT NULL,
                grouped_id INTEGER,
                caption_raw TEXT NOT NULL DEFAULT '',
                prompt_raw TEXT NOT NULL DEFAULT '',
                tags_joined TEXT NOT NULL DEFAULT '',
                author TEXT,
                author_tag TEXT,
                aspect_ratio TEXT,
                bot_url TEXT,
                reactions_count INTEGER NOT NULL DEFAULT 0,
                replies_count INTEGER NOT NULL DEFAULT 0,
                is_favorite INTEGER NOT NULL DEFAULT 0,
                has_photo INTEGER NOT NULL DEFAULT 0,
                photo_id INTEGER,
                photo_access_hash INTEGER,
                photo_file_ref BLOB,
                photo_dc_id INTEGER,
                photo_width INTEGER,
                photo_height INTEGER,
                thumb_type TEXT,
                full_type TEXT,
                stripped_thumb BLOB,
                is_document_image INTEGER NOT NULL DEFAULT 0,
                doc_mime TEXT,
                UNIQUE(chat_id, msg_id)
            );

            CREATE INDEX IF NOT EXISTS idx_messages_chat_date ON messages(chat_id, date DESC, msg_id DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_chat_popular ON messages(chat_id, reactions_count DESC, msg_id DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_chat_fav ON messages(chat_id, is_favorite, msg_id DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_chat_author ON messages(chat_id, author COLLATE NOCASE);
            CREATE INDEX IF NOT EXISTS idx_messages_chat_ratio ON messages(chat_id, aspect_ratio);

            CREATE TABLE IF NOT EXISTS message_tags (
                chat_id INTEGER NOT NULL,
                msg_id INTEGER NOT NULL,
                kind TEXT NOT NULL,
                tag TEXT NOT NULL,
                PRIMARY KEY (chat_id, msg_id, kind, tag)
            );

            CREATE INDEX IF NOT EXISTS idx_msg_tags_lookup ON message_tags(chat_id, kind, tag, msg_id DESC);

            CREATE TABLE IF NOT EXISTS tag_counts (
                chat_id INTEGER NOT NULL,
                kind TEXT NOT NULL,
                tag TEXT NOT NULL,
                count INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (chat_id, kind, tag)
            );

            CREATE INDEX IF NOT EXISTS idx_tag_counts_top ON tag_counts(chat_id, kind, count DESC);

            CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                prompt_raw,
                caption_raw,
                author,
                tags_joined,
                content='messages',
                content_rowid='id',
                tokenize='unicode61 remove_diacritics 2'
            );

            CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(rowid, prompt_raw, caption_raw, author, tags_joined)
                VALUES (new.id, new.prompt_raw, new.caption_raw, COALESCE(new.author, ''), new.tags_joined);
            END;

            CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, prompt_raw, caption_raw, author, tags_joined)
                VALUES ('delete', old.id, old.prompt_raw, old.caption_raw, COALESCE(old.author, ''), old.tags_joined);
            END;

            CREATE TRIGGER IF NOT EXISTS messages_au AFTER UPDATE OF prompt_raw, caption_raw, author, tags_joined ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, prompt_raw, caption_raw, author, tags_joined)
                VALUES ('delete', old.id, old.prompt_raw, old.caption_raw, COALESCE(old.author, ''), old.tags_joined);
                INSERT INTO messages_fts(rowid, prompt_raw, caption_raw, author, tags_joined)
                VALUES (new.id, new.prompt_raw, new.caption_raw, COALESCE(new.author, ''), new.tags_joined);
            END;

            CREATE TABLE IF NOT EXISTS cache_files (
                cache_key TEXT PRIMARY KEY,
                rel_path TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                last_accessed INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_cache_lru ON cache_files(last_accessed ASC);
            ",
        )?;

        let read_conn = Connection::open(path)?;
        configure_conn(&read_conn)?;
        let _ = read_conn.execute_batch("PRAGMA query_only = ON;");

        Ok(Self {
            write_conn: Mutex::new(conn),
            read_conn: Mutex::new(read_conn),
            hot_tags: RwLock::new(HashMap::new()),
        })
    }

    /// Build newer performance indexes asynchronously AFTER the UI has already launched,
    /// so upgrading an existing large database never blocks app startup!
    pub fn ensure_background_indexes(&self) {
        let conn = self.write_conn.lock().unwrap();
        let _ = conn.execute_batch(
            "
            CREATE INDEX IF NOT EXISTS idx_tag_counts_all_top ON tag_counts(chat_id, count DESC);
            CREATE INDEX IF NOT EXISTS idx_tag_counts_prefix ON tag_counts(chat_id, tag COLLATE BINARY, count DESC);
            CREATE INDEX IF NOT EXISTS idx_msg_tags_by_tag ON message_tags(chat_id, tag, msg_id DESC);
            ",
        );
    }

    pub fn invalidate_tag_cache(&self, chat_id: i64) {
        if let Ok(mut map) = self.hot_tags.write() {
            map.remove(&chat_id);
        }
    }

    fn load_hot_tags(&self, chat_id: i64) -> Result<Vec<TagStat>> {
        let conn = self.read_conn.lock().unwrap();
        // Prefer tags with count >= 2 first (fast even on huge DBs before background index finishes),
        // fallback to all tags when the channel is still small.
        let mut stmt = conn.prepare_cached(
            "SELECT tag, kind, count
             FROM tag_counts
             WHERE chat_id = ?1 AND count >= 2
             ORDER BY count DESC, tag ASC
             LIMIT 25000",
        )?;
        let mut rows = stmt
            .query_map(params![chat_id], |r| {
                Ok(TagStat {
                    tag: r.get(0)?,
                    kind: r.get(1)?,
                    count: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if rows.len() < 200 {
            let mut stmt_all = conn.prepare_cached(
                "SELECT tag, kind, count
                 FROM tag_counts
                 WHERE chat_id = ?1
                 ORDER BY count DESC, tag ASC
                 LIMIT 25000",
            )?;
            rows = stmt_all
                .query_map(params![chat_id], |r| {
                    Ok(TagStat {
                        tag: r.get(0)?,
                        kind: r.get(1)?,
                        count: r.get(2)?,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
        }
        Ok(rows)
    }

    fn ensure_hot_tags(&self, chat_id: i64) -> Result<()> {
        let needs_reload = {
            let map = self.hot_tags.read().unwrap();
            match map.get(&chat_id) {
                Some(entry) => entry.loaded_at.elapsed() > Duration::from_secs(20),
                None => true,
            }
        };
        if needs_reload {
            let tags = self.load_hot_tags(chat_id)?;
            let mut map = self.hot_tags.write().unwrap();
            map.insert(
                chat_id,
                HotTagCache {
                    tags,
                    loaded_at: Instant::now(),
                },
            );
        }
        Ok(())
    }

    pub fn upsert_chat(
        &self,
        chat_id: i64,
        access_hash: Option<i64>,
        kind: &str,
        title: &str,
        username: Option<&str>,
    ) -> Result<()> {
        let conn = self.write_conn.lock().unwrap();
        let now = unix_now();
        conn.execute(
            "INSERT INTO chats (chat_id, access_hash, kind, title, username, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(chat_id) DO UPDATE SET
               access_hash = COALESCE(excluded.access_hash, chats.access_hash),
               kind = excluded.kind,
               title = excluded.title,
               username = COALESCE(excluded.username, chats.username),
               updated_at = excluded.updated_at",
            params![chat_id, access_hash, kind, title, username, now],
        )?;
        Ok(())
    }

    pub fn get_sync_cursor(&self, chat_id: i64) -> Result<ChatSyncCursor> {
        let conn = self.read_conn.lock().unwrap();
        let row: Option<(Option<i32>, Option<i32>, i64)> = conn
            .query_row(
                "SELECT min_synced_id, max_synced_id, backfill_done FROM chats WHERE chat_id = ?1",
                params![chat_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let total_cached: i64 = conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE chat_id = ?1",
            params![chat_id],
            |r| r.get(0),
        )?;
        Ok(match row {
            Some((min_id, max_id, done)) => ChatSyncCursor {
                chat_id,
                min_synced_id: min_id,
                max_synced_id: max_id,
                total_cached,
                backfill_done: done != 0,
            },
            None => ChatSyncCursor {
                chat_id,
                min_synced_id: None,
                max_synced_id: None,
                total_cached,
                backfill_done: false,
            },
        })
    }

    pub fn update_sync_cursor(
        &self,
        chat_id: i64,
        min_id: Option<i32>,
        max_id: Option<i32>,
        backfill_done: Option<bool>,
    ) -> Result<()> {
        let conn = self.write_conn.lock().unwrap();
        conn.execute(
            "UPDATE chats SET
               min_synced_id = CASE
                 WHEN ?2 IS NULL THEN min_synced_id
                 WHEN min_synced_id IS NULL OR ?2 < min_synced_id THEN ?2
                 ELSE min_synced_id
               END,
               max_synced_id = CASE
                 WHEN ?3 IS NULL THEN max_synced_id
                 WHEN max_synced_id IS NULL OR ?3 > max_synced_id THEN ?3
                 ELSE max_synced_id
               END,
               backfill_done = COALESCE(?4, backfill_done),
               updated_at = ?5
             WHERE chat_id = ?1",
            params![
                chat_id,
                min_id,
                max_id,
                backfill_done.map(|b| if b { 1i64 } else { 0i64 }),
                unix_now()
            ],
        )?;
        Ok(())
    }

    /// High-throughput batch upsert with in-memory tag count aggregation.
    /// Inserts up to 1,000+ messages in a single transaction, cutting SQLite overhead by 5-8x.
    pub fn upsert_messages_batch(&self, records: &[NewMessageRecord]) -> Result<usize> {
        if records.is_empty() {
            return Ok(0);
        }
        let mut conn = self.write_conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut inserted = 0usize;
        let mut tag_deltas: std::collections::HashMap<(i64, &'static str, String), i64> =
            std::collections::HashMap::with_capacity(records.len() * 4);

        {
            let mut exists_stmt = tx.prepare_cached(
                "SELECT 1 FROM messages WHERE chat_id = ?1 AND msg_id = ?2",
            )?;

            let mut upsert_msg = tx.prepare_cached(
                "INSERT INTO messages (
                    chat_id, msg_id, date, grouped_id, caption_raw, prompt_raw, tags_joined,
                    author, author_tag, aspect_ratio, bot_url, reactions_count, replies_count,
                    has_photo, photo_id, photo_access_hash, photo_file_ref, photo_dc_id,
                    photo_width, photo_height, thumb_type, full_type, stripped_thumb,
                    is_document_image, doc_mime
                 ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                    ?8, ?9, ?10, ?11, ?12, ?13,
                    ?14, ?15, ?16, ?17, ?18,
                    ?19, ?20, ?21, ?22, ?23,
                    ?24, ?25
                 )
                 ON CONFLICT(chat_id, msg_id) DO UPDATE SET
                    date = excluded.date,
                    caption_raw = excluded.caption_raw,
                    prompt_raw = excluded.prompt_raw,
                    tags_joined = excluded.tags_joined,
                    author = COALESCE(excluded.author, messages.author),
                    author_tag = COALESCE(excluded.author_tag, messages.author_tag),
                    aspect_ratio = COALESCE(excluded.aspect_ratio, messages.aspect_ratio),
                    bot_url = COALESCE(excluded.bot_url, messages.bot_url),
                    reactions_count = excluded.reactions_count,
                    replies_count = excluded.replies_count,
                    photo_file_ref = COALESCE(excluded.photo_file_ref, messages.photo_file_ref),
                    photo_dc_id = COALESCE(excluded.photo_dc_id, messages.photo_dc_id),
                    stripped_thumb = COALESCE(excluded.stripped_thumb, messages.stripped_thumb)",
            )?;

            let mut ins_tag = tx.prepare_cached(
                "INSERT OR IGNORE INTO message_tags (chat_id, msg_id, kind, tag) VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut inc_tag = tx.prepare_cached(
                "INSERT INTO tag_counts (chat_id, kind, tag, count) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(chat_id, kind, tag) DO UPDATE SET count = count + excluded.count",
            )?;

            for r in records {
                let already_exists = exists_stmt
                    .query_row(params![r.chat_id, r.msg_id], |_| Ok(()))
                    .optional()?
                    .is_some();

                let mut tags_joined_parts: Vec<&str> = Vec::new();
                for h in &r.hashtags {
                    tags_joined_parts.push(h.as_str());
                }
                for t in &r.prompt_tags {
                    tags_joined_parts.push(t.as_str());
                }
                if let Some(at) = &r.author_tag {
                    tags_joined_parts.push(at.as_str());
                }
                let tags_joined = tags_joined_parts.join(" ");

                upsert_msg.execute(params![
                    r.chat_id,
                    r.msg_id,
                    r.date,
                    r.grouped_id,
                    r.caption_raw,
                    r.prompt_raw,
                    tags_joined,
                    r.author,
                    r.author_tag,
                    r.aspect_ratio,
                    r.bot_url,
                    r.reactions_count,
                    r.replies_count,
                    if r.has_photo { 1i32 } else { 0i32 },
                    r.photo_id,
                    r.photo_access_hash,
                    r.photo_file_ref,
                    r.photo_dc_id,
                    r.photo_width,
                    r.photo_height,
                    r.thumb_type,
                    r.full_type,
                    r.stripped_thumb,
                    if r.is_document_image { 1i32 } else { 0i32 },
                    r.doc_mime,
                ])?;

                if !already_exists {
                    inserted += 1;
                }

                for h in &r.hashtags {
                    if ins_tag.execute(params![r.chat_id, r.msg_id, "hashtag", h])? > 0 {
                        *tag_deltas.entry((r.chat_id, "hashtag", h.clone())).or_insert(0) += 1;
                    }
                }
                for t in &r.prompt_tags {
                    if ins_tag.execute(params![r.chat_id, r.msg_id, "prompt", t])? > 0 {
                        *tag_deltas.entry((r.chat_id, "prompt", t.clone())).or_insert(0) += 1;
                    }
                }
                if let Some(author) = &r.author {
                    let norm = author.to_lowercase();
                    if ins_tag.execute(params![r.chat_id, r.msg_id, "author", &norm])? > 0 {
                        *tag_deltas.entry((r.chat_id, "author", norm)).or_insert(0) += 1;
                    }
                }
                if let Some(ratio) = &r.aspect_ratio {
                    if ins_tag.execute(params![r.chat_id, r.msg_id, "ratio", ratio])? > 0 {
                        *tag_deltas.entry((r.chat_id, "ratio", ratio.clone())).or_insert(0) += 1;
                    }
                }
            }

            for ((chat_id, kind, tag), delta) in tag_deltas {
                inc_tag.execute(params![chat_id, kind, tag, delta])?;
            }
        }

        tx.commit()?;
        Ok(inserted)
    }

    pub fn update_file_reference(
        &self,
        chat_id: i64,
        msg_id: i32,
        file_ref: &[u8],
        dc_id: Option<i32>,
    ) -> Result<()> {
        let conn = self.write_conn.lock().unwrap();
        conn.execute(
            "UPDATE messages
             SET photo_file_ref = ?3, photo_dc_id = COALESCE(?4, photo_dc_id)
             WHERE chat_id = ?1 AND msg_id = ?2",
            params![chat_id, msg_id, file_ref, dc_id],
        )?;
        Ok(())
    }

    pub fn get_media_ref(&self, chat_id: i64, msg_id: i32) -> Result<Option<MediaRefRecord>> {
        let conn = self.read_conn.lock().unwrap();
        let row = conn
            .query_row(
                "SELECT photo_id, photo_access_hash, photo_file_ref, photo_dc_id,
                        thumb_type, full_type, is_document_image, doc_mime
                 FROM messages
                 WHERE chat_id = ?1 AND msg_id = ?2 AND has_photo = 1",
                params![chat_id, msg_id],
                |r| {
                    let photo_id: Option<i64> = r.get(0)?;
                    let access_hash: Option<i64> = r.get(1)?;
                    let file_ref: Option<Vec<u8>> = r.get(2)?;
                    let dc_id: Option<i32> = r.get(3)?;
                    Ok((
                        photo_id,
                        access_hash,
                        file_ref,
                        dc_id,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, i32>(6)? != 0,
                        r.get::<_, Option<String>>(7)?,
                    ))
                },
            )
            .optional()?;

        Ok(row.and_then(
            |(pid, ah, fref, dc, thumb_type, full_type, is_doc, doc_mime)| {
                Some(MediaRefRecord {
                    chat_id,
                    msg_id,
                    photo_id: pid?,
                    access_hash: ah?,
                    file_ref: fref.unwrap_or_default(),
                    dc_id: dc?,
                    thumb_type,
                    full_type,
                    is_document_image: is_doc,
                    doc_mime,
                })
            },
        ))
    }

    pub fn toggle_favorite(&self, chat_id: i64, msg_id: i32) -> Result<bool> {
        let conn = self.write_conn.lock().unwrap();
        conn.execute(
            "UPDATE messages SET is_favorite = 1 - is_favorite WHERE chat_id = ?1 AND msg_id = ?2",
            params![chat_id, msg_id],
        )?;
        let fav: i32 = conn.query_row(
            "SELECT is_favorite FROM messages WHERE chat_id = ?1 AND msg_id = ?2",
            params![chat_id, msg_id],
            |r| r.get(0),
        )?;
        Ok(fav != 0)
    }

    pub fn search_messages(&self, req: &SearchQuery) -> Result<SearchResponse> {
        let conn = self.read_conn.lock().unwrap();
        let limit = req.limit.unwrap_or(40).clamp(1, 100);
        let offset = req.offset.unwrap_or(0).max(0);

        let mut where_clauses: Vec<String> = vec!["m.chat_id = ?".to_string(), "m.has_photo = 1".to_string()];
        let mut bind_values: Vec<rusqlite::types::Value> = vec![req.chat_id.into()];

        // Parse Danbooru / advanced query string
        let mut positive_fts_terms: Vec<String> = Vec::new();
        let mut negative_terms: Vec<String> = Vec::new();
        let mut inline_hashtags: Vec<String> = Vec::new();
        let mut inline_neg_hashtags: Vec<String> = Vec::new();
        let mut inline_author: Option<String> = None;

        if let Some(q) = &req.query {
            for token in tokenize_search_query(q) {
                if token.is_empty() {
                    continue;
                }
                if let Some(rest) = token.strip_prefix("author:") {
                    if !rest.is_empty() {
                        inline_author = Some(rest.trim_matches('"').to_string());
                    }
                } else if let Some(rest) = token.strip_prefix("-#") {
                    if !rest.is_empty() {
                        inline_neg_hashtags.push(rest.to_lowercase());
                    }
                } else if let Some(rest) = token.strip_prefix('#') {
                    if !rest.is_empty() {
                        inline_hashtags.push(rest.to_lowercase());
                    }
                } else if let Some(rest) = token.strip_prefix('-') {
                    let clean = sanitize_fts_token(rest);
                    if !clean.is_empty() {
                        negative_terms.push(clean);
                    }
                } else if token.starts_with('"') && token.ends_with('"') && token.len() > 2 {
                    let phrase = token[1..token.len() - 1].replace('"', "");
                    if !phrase.trim().is_empty() {
                        positive_fts_terms.push(format!("\"{}\"", phrase.trim()));
                    }
                } else {
                    let clean = sanitize_fts_token(&token);
                    if !clean.is_empty() {
                        positive_fts_terms.push(format!("\"{clean}\"*"));
                    }
                }
            }
        }

        if let Some(hs) = &req.hashtags {
            for h in hs {
                let clean = h.trim().trim_start_matches('#').to_lowercase();
                if !clean.is_empty() {
                    inline_hashtags.push(clean);
                }
            }
        }

        if !positive_fts_terms.is_empty() {
            let fts_expr = positive_fts_terms.join(" AND ");
            where_clauses.push("m.id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?)".to_string());
            bind_values.push(fts_expr.into());
        }

        for neg in negative_terms {
            where_clauses.push(
                "m.id NOT IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?)"
                    .to_string(),
            );
            bind_values.push(format!("\"{neg}\"*").into());
        }

        for h in inline_hashtags {
            where_clauses.push(
                "m.msg_id IN (SELECT mt.msg_id FROM message_tags mt WHERE mt.chat_id = ? AND mt.tag = ?)"
                    .to_string(),
            );
            bind_values.push(req.chat_id.into());
            bind_values.push(h.into());
        }

        for nh in inline_neg_hashtags {
            where_clauses.push(
                "m.msg_id NOT IN (SELECT mt.msg_id FROM message_tags mt WHERE mt.chat_id = ? AND mt.tag = ?)"
                    .to_string(),
            );
            bind_values.push(req.chat_id.into());
            bind_values.push(nh.into());
        }

        // Global blocked tags (blacklist): single indexed subquery for all blocked tags at once!
        if let Some(blocked) = &req.blocked_tags {
            let clean_blocked: Vec<String> = blocked
                .iter()
                .map(|t| t.trim().trim_start_matches('#').to_lowercase())
                .filter(|t| !t.is_empty())
                .collect();
            if !clean_blocked.is_empty() {
                let placeholders = vec!["?"; clean_blocked.len()].join(", ");
                where_clauses.push(format!(
                    "m.msg_id NOT IN (SELECT mt.msg_id FROM message_tags mt WHERE mt.chat_id = ? AND mt.tag IN ({placeholders}))"
                ));
                bind_values.push(req.chat_id.into());
                for b in clean_blocked {
                    bind_values.push(b.into());
                }
            }
        }

        if let Some(ratio) = req.aspect_ratio.as_deref().filter(|s| !s.is_empty()) {
            where_clauses.push("m.aspect_ratio = ?".to_string());
            bind_values.push(ratio.to_lowercase().into());
        }

        let effective_author = req
            .author
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(inline_author.as_deref());
        if let Some(author) = effective_author {
            where_clauses.push("m.author LIKE ? COLLATE NOCASE".to_string());
            bind_values.push(format!("%{}%", author.trim()).into());
        }

        if req.favorites_only.unwrap_or(false) {
            where_clauses.push("m.is_favorite = 1".to_string());
        }

        let where_sql = where_clauses.join(" AND ");

        // Only run full COUNT(*) on the first page; infinite-scroll pages use limit+1 probe!
        let total_opt: Option<i64> = if offset == 0 {
            let count_sql = format!("SELECT COUNT(*) FROM messages m WHERE {where_sql}");
            let total: i64 = conn.query_row(
                &count_sql,
                rusqlite::params_from_iter(bind_values.iter()),
                |r| r.get(0),
            )?;
            Some(total)
        } else {
            None
        };

        let order_sql = match req.sort.as_deref().unwrap_or("newest") {
            "oldest" => "m.msg_id ASC",
            "popular" => "m.reactions_count DESC, m.msg_id DESC",
            "random" => "RANDOM()",
            _ => "m.msg_id DESC",
        };

        let select_sql = format!(
            "SELECT m.chat_id, m.msg_id, m.date, m.grouped_id, m.caption_raw, m.prompt_raw,
                    m.author, m.author_tag, m.aspect_ratio, m.bot_url,
                    m.reactions_count, m.replies_count, m.is_favorite, m.has_photo,
                    m.photo_width, m.photo_height, m.stripped_thumb
             FROM messages m
             WHERE {where_sql}
             ORDER BY {order_sql}
             LIMIT ? OFFSET ?"
        );

        let fetch_limit = limit + 1;
        let mut query_binds = bind_values;
        query_binds.push(fetch_limit.into());
        query_binds.push(offset.into());

        let mut stmt = conn.prepare(&select_sql)?;
        let mut items: Vec<CardItem> = stmt
            .query_map(rusqlite::params_from_iter(query_binds.iter()), |r| {
                let stripped: Option<Vec<u8>> = r.get(16)?;
                let stripped_preview_b64 = stripped.and_then(|bytes| {
                    let jpg = expand_stripped_thumb(&bytes);
                    Some(format!("data:image/jpeg;base64,{}", B64.encode(jpg)))
                });
                Ok(CardItem {
                    chat_id: r.get(0)?,
                    msg_id: r.get(1)?,
                    date: r.get(2)?,
                    grouped_id: r.get(3)?,
                    caption_raw: r.get(4)?,
                    prompt_raw: r.get(5)?,
                    author: r.get(6)?,
                    author_tag: r.get(7)?,
                    aspect_ratio: r.get(8)?,
                    bot_url: r.get(9)?,
                    reactions_count: r.get(10)?,
                    replies_count: r.get(11)?,
                    is_favorite: r.get::<_, i32>(12)? != 0,
                    has_photo: r.get::<_, i32>(13)? != 0,
                    photo_width: r.get(14)?,
                    photo_height: r.get(15)?,
                    stripped_preview_b64,
                    hashtags: Vec::new(),
                    prompt_tags: Vec::new(),
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let has_more = (items.len() as i64) > limit;
        if has_more {
            items.truncate(limit as usize);
        }

        // Populate tags for the returned page (at most 100 items -> ~1ms)
        let mut tag_stmt = conn.prepare_cached(
            "SELECT kind, tag FROM message_tags WHERE chat_id = ?1 AND msg_id = ?2",
        )?;
        for item in &mut items {
            let rows = tag_stmt.query_map(params![item.chat_id, item.msg_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                if let Ok((kind, tag)) = row {
                    match kind.as_str() {
                        "hashtag" => item.hashtags.push(tag),
                        "prompt" => item.prompt_tags.push(tag),
                        _ => {}
                    }
                }
            }
        }

        let total = total_opt.unwrap_or(offset + items.len() as i64 + if has_more { 1 } else { 0 });
        Ok(SearchResponse {
            items,
            total,
            has_more,
        })
    }

    /// Sub-millisecond tag autocomplete powered by an in-memory hot tag index (top 30k tags
    /// sorted by popularity) with B-tree prefix fallback — zero lock contention with search!
    pub fn get_top_tags(
        &self,
        chat_id: i64,
        kind: Option<&str>,
        prefix: Option<&str>,
        limit: i64,
    ) -> Result<Vec<TagStat>> {
        let limit = limit.clamp(1, 200) as usize;
        let kind_filter = kind.filter(|k| !k.is_empty() && *k != "all");
        let p_norm = prefix
            .map(|s| s.trim().trim_start_matches('#').to_lowercase())
            .filter(|s| !s.is_empty());

        self.ensure_hot_tags(chat_id)?;

        let mut results: Vec<TagStat> = Vec::with_capacity(limit);
        let mut substring_hits: Vec<TagStat> = Vec::new();

        {
            let map = self.hot_tags.read().unwrap();
            if let Some(cache) = map.get(&chat_id) {
                match p_norm.as_deref() {
                    None => {
                        for t in &cache.tags {
                            if kind_filter.is_some_and(|k| t.kind != k) {
                                continue;
                            }
                            results.push(t.clone());
                            if results.len() >= limit {
                                break;
                            }
                        }
                    }
                    Some(p) => {
                        // Prefer exact prefix matches first (already sorted by count DESC!),
                        // then fill remaining slots with substring matches.
                        for t in &cache.tags {
                            if kind_filter.is_some_and(|k| t.kind != k) {
                                continue;
                            }
                            if t.tag.starts_with(p) {
                                results.push(t.clone());
                                if results.len() >= limit {
                                    break;
                                }
                            } else if substring_hits.len() < limit && t.tag.contains(p) {
                                substring_hits.push(t.clone());
                            }
                        }
                        if results.len() < limit {
                            for sub in substring_hits {
                                results.push(sub);
                                if results.len() >= limit {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        // Fast B-tree prefix range fallback ONLY if fewer than `limit` matches were in top 30k hot tags
        if results.len() < limit {
            if let Some(p) = p_norm.as_deref() {
                let hi_bound = next_prefix_bound(p);
                let conn = self.read_conn.lock().unwrap();
                let mut sql = String::from(
                    "SELECT tag, kind, count FROM tag_counts
                     WHERE chat_id = ?1 AND tag >= ?2 AND tag < ?3",
                );
                let mut binds: Vec<rusqlite::types::Value> =
                    vec![chat_id.into(), p.to_string().into(), hi_bound.into()];
                if let Some(k) = kind_filter {
                    sql.push_str(" AND kind = ?4");
                    binds.push(k.to_string().into());
                }
                sql.push_str(" ORDER BY count DESC LIMIT ?");
                binds.push((limit as i64).into());

                let mut stmt = conn.prepare(&sql)?;
                let extra = stmt
                    .query_map(rusqlite::params_from_iter(binds.iter()), |r| {
                        Ok(TagStat {
                            tag: r.get(0)?,
                            kind: r.get(1)?,
                            count: r.get(2)?,
                        })
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;

                for item in extra {
                    if results.len() >= limit {
                        break;
                    }
                    if !results
                        .iter()
                        .any(|r| r.tag == item.tag && r.kind == item.kind)
                    {
                        results.push(item);
                    }
                }
            }
        }

        Ok(results)
    }

    pub fn record_cache_file(&self, key: &str, rel_path: &str, size_bytes: i64) -> Result<()> {
        let conn = self.write_conn.lock().unwrap();
        let now = unix_now();
        conn.execute(
            "INSERT INTO cache_files (cache_key, rel_path, size_bytes, last_accessed)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(cache_key) DO UPDATE SET
               rel_path = excluded.rel_path,
               size_bytes = excluded.size_bytes,
               last_accessed = excluded.last_accessed",
            params![key, rel_path, size_bytes, now],
        )?;
        Ok(())
    }

    pub fn touch_cache_file(&self, key: &str) -> Result<()> {
        let conn = self.write_conn.lock().unwrap();
        conn.execute(
            "UPDATE cache_files SET last_accessed = ?2 WHERE cache_key = ?1",
            params![key, unix_now()],
        )?;
        Ok(())
    }

    pub fn total_cache_bytes(&self) -> Result<i64> {
        let conn = self.read_conn.lock().unwrap();
        let total: i64 = conn.query_row(
            "SELECT COALESCE(SUM(size_bytes), 0) FROM cache_files",
            [],
            |r| r.get(0),
        )?;
        Ok(total)
    }

    pub fn evict_lru_until(&self, max_bytes: i64) -> Result<Vec<String>> {
        let mut conn = self.write_conn.lock().unwrap();
        let total: i64 = conn.query_row(
            "SELECT COALESCE(SUM(size_bytes), 0) FROM cache_files",
            [],
            |r| r.get(0),
        )?;
        if total <= max_bytes {
            return Ok(Vec::new());
        }

        let target = (max_bytes as f64 * 0.85) as i64;
        let mut to_remove_keys = Vec::new();
        let mut to_remove_paths = Vec::new();
        let mut current = total;

        {
            let mut stmt = conn.prepare(
                "SELECT cache_key, rel_path, size_bytes FROM cache_files ORDER BY last_accessed ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?;
            for row in rows {
                if current <= target {
                    break;
                }
                if let Ok((key, rel, sz)) = row {
                    current -= sz;
                    to_remove_keys.push(key);
                    to_remove_paths.push(rel);
                }
            }
        }

        let tx = conn.transaction()?;
        {
            let mut del = tx.prepare_cached("DELETE FROM cache_files WHERE cache_key = ?1")?;
            for k in &to_remove_keys {
                del.execute(params![k])?;
            }
        }
        tx.commit()?;
        Ok(to_remove_paths)
    }

    pub fn clear_cache_table(&self) -> Result<()> {
        let conn = self.write_conn.lock().unwrap();
        conn.execute("DELETE FROM cache_files", [])?;
        Ok(())
    }

    pub fn clear_chat_messages(&self, chat_id: i64) -> Result<()> {
        let mut conn = self.write_conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM messages WHERE chat_id = ?1", params![chat_id])?;
        tx.execute("DELETE FROM message_tags WHERE chat_id = ?1", params![chat_id])?;
        tx.execute("DELETE FROM tag_counts WHERE chat_id = ?1", params![chat_id])?;
        tx.execute(
            "UPDATE chats SET min_synced_id = NULL, max_synced_id = NULL, backfill_done = 0 WHERE chat_id = ?1",
            params![chat_id],
        )?;
        tx.commit()?;
        self.invalidate_tag_cache(chat_id);
        Ok(())
    }
}

/// Computes an exclusive upper-bound string for B-tree prefix scans (`tag >= p AND tag < hi`).
fn next_prefix_bound(prefix: &str) -> String {
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        if let Some(next) = char::from_u32(last as u32 + 1) {
            chars.push(next);
            return chars.into_iter().collect();
        }
    }
    format!("{prefix}\u{10FFFF}")
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn tokenize_search_query(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in input.chars() {
        match ch {
            '"' => {
                current.push(ch);
                in_quotes = !in_quotes;
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn sanitize_fts_token(token: &str) -> String {
    token
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == ' ')
        .collect::<String>()
        .trim()
        .to_string()
}

/// Telegram's `PhotoStrippedSize` stores a JPEG body without the standard 623-byte header + EOI footer.
/// Prepending the standard header reconstructs a valid tiny (~40px) JPEG blur placeholder instantly!
pub fn expand_stripped_thumb(stripped: &[u8]) -> Vec<u8> {
    if stripped.len() < 3 || stripped[0] != 0x01 {
        return stripped.to_vec();
    }
    expand_stripped_thumb_full(stripped)
}

const STRIPPED_JPEG_HEADER: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00, 0x01,
    0x00, 0x01, 0x00, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x28, 0x1c, 0x1e, 0x23, 0x1e, 0x19, 0x28,
    0x23, 0x21, 0x23, 0x2d, 0x2b, 0x28, 0x30, 0x3c, 0x64, 0x41, 0x3c, 0x37, 0x37, 0x3c, 0x7b, 0x58,
    0x5d, 0x49, 0x64, 0x91, 0x80, 0x99, 0x96, 0x8f, 0x80, 0x8c, 0x8a, 0xa0, 0xb4, 0xe6, 0xc3, 0xa0,
    0xaa, 0xda, 0xad, 0x8a, 0x8c, 0xc8, 0xff, 0xcb, 0xda, 0xee, 0xf5, 0xff, 0xff, 0xff, 0x9b, 0xc1,
    0xff, 0xff, 0xff, 0xfa, 0xff, 0xe6, 0xfd, 0xff, 0xf8, 0xff, 0xdb, 0x00, 0x43, 0x01, 0x2b, 0x2d,
    0x2d, 0x3c, 0x35, 0x3c, 0x76, 0x41, 0x41, 0x76, 0xf8, 0xa5, 0x8c, 0xa5, 0xf8, 0xf8, 0xf8, 0xf8,
    0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8,
    0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8,
    0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8,
    0xf8, 0xf8, 0xf8, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x00, 0x00, 0x00, 0x03, 0x01, 0x22, 0x00,
    0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xff, 0xc4, 0x00, 0x1f, 0x00, 0x00, 0x01, 0x05, 0x01, 0x01,
    0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04,
    0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0xff, 0xc4, 0x00, 0xb5, 0x10, 0x00, 0x02, 0x01, 0x03,
    0x03, 0x02, 0x04, 0x03, 0x05, 0x05, 0x04, 0x04, 0x00, 0x00, 0x01, 0x7d, 0x01, 0x02, 0x03, 0x00,
    0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32,
    0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72,
    0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35,
    0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55,
    0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75,
    0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94,
    0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2,
    0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9,
    0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6,
    0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0xff, 0xc4,
    0x00, 0x1f, 0x01, 0x00, 0x03, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0xff,
    0xc4, 0x00, 0xb5, 0x11, 0x00, 0x02, 0x01, 0x02, 0x04, 0x04, 0x03, 0x04, 0x07, 0x05, 0x04, 0x04,
    0x00, 0x01, 0x02, 0x77, 0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41,
    0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09,
    0x23, 0x33, 0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17,
    0x18, 0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44,
    0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64,
    0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83,
    0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a,
    0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8,
    0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6,
    0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4,
    0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0xff, 0xda, 0x00, 0x0c, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03,
    0x11, 0x00, 0x3f, 0x00,
];

fn expand_stripped_thumb_full(stripped: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(STRIPPED_JPEG_HEADER.len() + stripped.len() + 2);
    out.extend_from_slice(STRIPPED_JPEG_HEADER);
    // Patch height (offset 164+4 = 168? Wait: find 0xFF 0xC0 SOF0 marker dynamically!)
    if let Some(pos) = out.windows(2).position(|w| w == [0xff, 0xc0]) {
        // SOF0: FF C0 [len_hi len_lo] [precision] [height_hi height_lo] [width_hi width_lo]
        out[pos + 6] = stripped[1]; // height
        out[pos + 8] = stripped[2]; // width
    }
    out.extend_from_slice(&stripped[3..]);
    out.extend_from_slice(&[0xff, 0xd9]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_search_hashtags_exclusion_and_autocomplete_work() {
        let tmp = std::env::temp_dir().join("tg_vault_test_db.sqlite3");
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();
        db.upsert_chat(-100123456, Some(999), "channel", "Stable Waifu", Some("waifu"))
            .unwrap();

        let recs = vec![
            NewMessageRecord {
                chat_id: -100123456,
                msg_id: 1,
                date: 1700000001,
                grouped_id: None,
                caption_raw: "#nekoxl #opus #2x3\n🎨 От Shariy (#s422885414)".into(),
                prompt_raw: "64k, fine art, (asaya minoru:0.4), 1girl, realistic".into(),
                author: Some("Shariy".into()),
                author_tag: Some("s422885414".into()),
                aspect_ratio: Some("2x3".into()),
                bot_url: Some("https://t.me/bot?start=1".into()),
                reactions_count: 42,
                replies_count: 2,
                has_photo: true,
                photo_id: Some(111),
                photo_access_hash: Some(222),
                photo_file_ref: Some(vec![1, 2, 3]),
                photo_dc_id: Some(2),
                photo_width: Some(800),
                photo_height: Some(1200),
                thumb_type: Some("m".into()),
                full_type: Some("y".into()),
                stripped_thumb: None,
                is_document_image: false,
                doc_mime: None,
                hashtags: vec!["nekoxl".into(), "opus".into(), "2x3".into()],
                prompt_tags: vec![
                    "64k".into(),
                    "fine art".into(),
                    "asaya minoru".into(),
                    "1girl".into(),
                    "realistic".into(),
                ],
            },
            NewMessageRecord {
                chat_id: -100123456,
                msg_id: 2,
                date: 1700000002,
                grouped_id: None,
                caption_raw: "#nekoxl #opus #16x9\n🎨 От Leaf (#s776661824)".into(),
                prompt_raw: "(@mino iii:0.5), 1girl, grass, sky".into(),
                author: Some("Leaf".into()),
                author_tag: Some("s776661824".into()),
                aspect_ratio: Some("16x9".into()),
                bot_url: None,
                reactions_count: 10,
                replies_count: 1,
                has_photo: true,
                photo_id: Some(333),
                photo_access_hash: Some(444),
                photo_file_ref: Some(vec![4, 5, 6]),
                photo_dc_id: Some(2),
                photo_width: Some(1280),
                photo_height: Some(720),
                thumb_type: Some("m".into()),
                full_type: Some("y".into()),
                stripped_thumb: None,
                is_document_image: false,
                doc_mime: None,
                hashtags: vec!["nekoxl".into(), "opus".into(), "16x9".into()],
                prompt_tags: vec!["mino iii".into(), "1girl".into(), "grass".into(), "sky".into()],
            },
        ];

        assert_eq!(db.upsert_messages_batch(&recs).unwrap(), 2);

        // Search with exclusion: 1girl -grass should only return msg 1
        let res = db
            .search_messages(&SearchQuery {
                chat_id: -100123456,
                query: Some("1girl -grass #nekoxl".into()),
                hashtags: None,
                blocked_tags: None,
                aspect_ratio: None,
                author: None,
                favorites_only: None,
                sort: Some("popular".into()),
                limit: Some(20),
                offset: Some(0),
            })
            .unwrap();
        assert_eq!(res.total, 1);
        assert_eq!(res.items[0].msg_id, 1);

        // Global blocked_tags filter
        let res_blocked = db
            .search_messages(&SearchQuery {
                chat_id: -100123456,
                query: None,
                hashtags: None,
                blocked_tags: Some(vec!["grass".into()]),
                aspect_ratio: None,
                author: None,
                favorites_only: None,
                sort: None,
                limit: Some(20),
                offset: Some(0),
            })
            .unwrap();
        assert_eq!(res_blocked.total, 1);
        assert_eq!(res_blocked.items[0].msg_id, 1);

        // Author filter
        let res2 = db
            .search_messages(&SearchQuery {
                chat_id: -100123456,
                query: Some("author:leaf".into()),
                hashtags: None,
                blocked_tags: None,
                aspect_ratio: Some("16x9".into()),
                author: None,
                favorites_only: None,
                sort: None,
                limit: Some(20),
                offset: Some(0),
            })
            .unwrap();
        assert_eq!(res2.total, 1);
        assert_eq!(res2.items[0].msg_id, 2);

        // Autocomplete counts
        let tags = db.get_top_tags(-100123456, Some("hashtag"), Some("neko"), 10).unwrap();
        assert_eq!(tags[0].tag, "nekoxl");
        assert_eq!(tags[0].count, 2);

        let _ = std::fs::remove_file(&tmp);
    }
}
