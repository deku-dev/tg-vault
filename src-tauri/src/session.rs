use grammers_session::types::{ChannelState, DcOption, PeerId, PeerInfo, UpdateState, UpdatesState};
use grammers_session::{BoxFuture, Session, SessionData};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug)]
pub enum FileSessionError {
    Poisoned,
    Io(String),
}

impl std::error::Error for FileSessionError {}

impl fmt::Display for FileSessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileSessionError::Poisoned => write!(f, "session lock poisoned"),
            FileSessionError::Io(e) => write!(f, "session io error: {e}"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredSessionData {
    home_dc: i32,
    dc_options: Vec<(i32, DcOption)>,
    peer_infos: Vec<(PeerId, PeerInfo)>,
    updates_state: UpdatesState,
}

impl From<&SessionData> for StoredSessionData {
    fn from(d: &SessionData) -> Self {
        Self {
            home_dc: d.home_dc,
            dc_options: d.dc_options.iter().map(|(k, v)| (*k, v.clone())).collect(),
            peer_infos: d.peer_infos.iter().map(|(k, v)| (*k, v.clone())).collect(),
            updates_state: d.updates_state.clone(),
        }
    }
}

impl From<StoredSessionData> for SessionData {
    fn from(s: StoredSessionData) -> Self {
        let mut base = SessionData::default();
        base.home_dc = s.home_dc;
        for (k, v) in s.dc_options {
            base.dc_options.insert(k, v);
        }
        for (k, v) in s.peer_infos {
            base.peer_infos.insert(k, v);
        }
        base.updates_state = s.updates_state;
        base
    }
}

/// Pure-Rust persistent Telegram session stored atomically as JSON.
/// Avoids native C/libsql dependencies on Android while remaining fast and crash-safe.
pub struct JsonFileSession {
    path: PathBuf,
    data: Mutex<SessionData>,
}

impl JsonFileSession {
    pub fn open(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref().to_path_buf();
        let data = match std::fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<StoredSessionData>(&raw)
                .map(SessionData::from)
                .unwrap_or_default(),
            Err(_) => SessionData::default(),
        };
        Self {
            path,
            data: Mutex::new(data),
        }
    }

    pub fn clear(&self) -> Result<(), FileSessionError> {
        let mut guard = self.data.lock().map_err(|_| FileSessionError::Poisoned)?;
        *guard = SessionData::default();
        if self.path.exists() {
            let _ = std::fs::remove_file(&self.path);
        }
        Ok(())
    }

    /// Instant local check (0ms, no network) whether a logged-in Telegram session is already saved.
    pub fn has_saved_login(&self) -> bool {
        let Ok(guard) = self.data.lock() else {
            return false;
        };
        guard.peer_infos.values().any(|p| {
            matches!(
                p,
                PeerInfo::User {
                    is_self: Some(true),
                    ..
                }
            )
        })
    }

    fn persist(&self, data: &SessionData) -> Result<(), FileSessionError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| FileSessionError::Io(e.to_string()))?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let stored = StoredSessionData::from(data);
        let serialized =
            serde_json::to_string(&stored).map_err(|e| FileSessionError::Io(e.to_string()))?;
        std::fs::write(&tmp, serialized).map_err(|e| FileSessionError::Io(e.to_string()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| FileSessionError::Io(e.to_string()))?;
        Ok(())
    }
}

impl Session for JsonFileSession {
    type Error = FileSessionError;

    fn home_dc_id(&self) -> Result<i32, Self::Error> {
        Ok(self
            .data
            .lock()
            .map_err(|_| FileSessionError::Poisoned)?
            .home_dc)
    }

    fn set_home_dc_id(&self, dc_id: i32) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut guard = self.data.lock().map_err(|_| FileSessionError::Poisoned)?;
            guard.home_dc = dc_id;
            self.persist(&guard)
        })
    }

    fn dc_option(&self, dc_id: i32) -> Result<Option<DcOption>, Self::Error> {
        Ok(self
            .data
            .lock()
            .map_err(|_| FileSessionError::Poisoned)?
            .dc_options
            .get(&dc_id)
            .cloned())
    }

    fn set_dc_option(&self, dc_option: &DcOption) -> BoxFuture<'_, Result<(), Self::Error>> {
        let dc_option = dc_option.clone();
        Box::pin(async move {
            let mut guard = self.data.lock().map_err(|_| FileSessionError::Poisoned)?;
            guard.dc_options.insert(dc_option.id, dc_option);
            self.persist(&guard)
        })
    }

    fn peer(&self, peer: PeerId) -> BoxFuture<'_, Result<Option<PeerInfo>, Self::Error>> {
        Box::pin(async move {
            let guard = self.data.lock().map_err(|_| FileSessionError::Poisoned)?;
            Ok(guard.peer_infos.get(&peer).cloned())
        })
    }

    fn cache_peer(&self, peer: PeerInfo) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut guard = self.data.lock().map_err(|_| FileSessionError::Poisoned)?;
            guard
                .peer_infos
                .entry(peer.id())
                .or_insert_with(|| peer.clone())
                .extend_info(&peer);
            self.persist(&guard)
        })
    }

    fn cache_peers(&self, peers: Vec<PeerInfo>) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            if peers.is_empty() {
                return Ok(());
            }
            let mut guard = self.data.lock().map_err(|_| FileSessionError::Poisoned)?;
            for peer in peers {
                guard
                    .peer_infos
                    .entry(peer.id())
                    .or_insert_with(|| peer.clone())
                    .extend_info(&peer);
            }
            self.persist(&guard)
        })
    }

    fn updates_state(&self) -> BoxFuture<'_, Result<UpdatesState, Self::Error>> {
        Box::pin(async move {
            let guard = self.data.lock().map_err(|_| FileSessionError::Poisoned)?;
            Ok(guard.updates_state.clone())
        })
    }

    fn set_update_state(&self, update: UpdateState) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut guard = self.data.lock().map_err(|_| FileSessionError::Poisoned)?;
            match update {
                UpdateState::All(updates_state) => {
                    guard.updates_state = updates_state;
                }
                UpdateState::Primary { pts, date, seq } => {
                    guard.updates_state.pts = pts;
                    guard.updates_state.date = date;
                    guard.updates_state.seq = seq;
                }
                UpdateState::Secondary { qts } => {
                    guard.updates_state.qts = qts;
                }
                UpdateState::Channel { id, pts } => {
                    guard.updates_state.channels.retain(|c| c.id != id);
                    guard.updates_state.channels.push(ChannelState { id, pts });
                }
            }
            self.persist(&guard)
        })
    }
}
