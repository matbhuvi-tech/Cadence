//! Phase 3 NAS-to-Windows recommendation sync & listening history capture.
//!
//! Audiophile invariants enforced by construction:
//! - Event capture is O(1) in-memory on the serialized control dispatcher (never on
//!   `cadence-paced-stream`, zero disk I/O, zero progress polling).
//! - SQLite persistence and HTTPS push run ONLY on a dedicated background thread
//!   (`configure_background_thread()`) when `EnrichmentIdleGate::is_transport_storage_idle()`
//!   is true (not Loading/Playing/Paused and 30-second post-stop cooldown elapsed).
//! - Every batch checks idle eligibility before dispatch and races network I/O against
//!   `EnrichmentIdleGate::cancel_notify()` so playback intent aborts sync immediately.

use super::enrichment::worker::{configure_background_thread, EnrichmentIdleGate};
use crate::db::AppDb;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const MAX_PENDING_EVENTS: usize = 512;
pub const CATALOGUE_PAGE_SIZE: usize = 200;
pub const HISTORY_BATCH_SIZE: usize = 100;
pub const PAUSE_SYNC_COOLDOWN: Duration = Duration::from_secs(30);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListeningEventType {
    PlayStart,
    ExplicitSkip,
    Stop,
    Completed,
    Replay,
}

impl ListeningEventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PlayStart => "play_start",
            Self::ExplicitSkip => "explicit_skip",
            Self::Stop => "stop",
            Self::Completed => "completed",
            Self::Replay => "replay",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ListeningEvent {
    pub event_id: String,
    pub session_id: String,
    pub track_id: String,
    pub event_type: ListeningEventType,
    pub utc_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listened_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug)]
struct ActiveTrack {
    track_id: String,
    started_at: Instant,
    accumulated_secs: f64,
    paused: bool,
}

impl ActiveTrack {
    fn listened_seconds(&self, now: Instant) -> f64 {
        let extra = if self.paused {
            0.0
        } else {
            now.saturating_duration_since(self.started_at).as_secs_f64()
        };
        ((self.accumulated_secs + extra) * 10.0).round() / 10.0
    }
}

#[derive(Default)]
struct BufferState {
    session_id: String,
    active: Option<ActiveTrack>,
    last_track_id: Option<String>,
    paused_since: Option<Instant>,
    pending: VecDeque<ListeningEvent>,
    overflow_drops: u64,
}

/// Bounded in-memory listening-event buffer. Safe to call during active playback:
/// performs zero disk I/O and zero network I/O.
pub struct ListeningEventBuffer {
    inner: Mutex<BufferState>,
    capacity: usize,
    resume_notify: tokio::sync::Notify,
}

impl ListeningEventBuffer {
    pub fn new() -> Self {
        Self::with_capacity(MAX_PENDING_EVENTS)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(BufferState {
                session_id: uuid::Uuid::new_v4().to_string(),
                ..Default::default()
            }),
            capacity: capacity.max(1),
            resume_notify: tokio::sync::Notify::new(),
        }
    }

    pub fn resume_notify(&self) -> &tokio::sync::Notify {
        &self.resume_notify
    }

    pub fn is_paused_cooldown_elapsed(&self, now: Instant) -> bool {
        let Ok(state) = self.inner.lock() else {
            return false;
        };
        state
            .paused_since
            .map(|since| now.saturating_duration_since(since) >= PAUSE_SYNC_COOLDOWN)
            .unwrap_or(false)
    }

    pub fn can_sync_now(&self, idle_gate: &EnrichmentIdleGate, now: Instant) -> bool {
        if idle_gate.is_shutdown() {
            return false;
        }
        idle_gate.is_transport_storage_idle() || self.is_paused_cooldown_elapsed(now)
    }

    fn push_event(state: &mut BufferState, capacity: usize, ev: ListeningEvent) {
        if state.pending.len() >= capacity {
            state.pending.pop_front();
            state.overflow_drops = state.overflow_drops.saturating_add(1);
        }
        state.pending.push_back(ev);
    }

    /// Record a user-initiated play / jump / next / previous transition to `new_track_id`.
    pub fn on_track_started(
        &self,
        new_track_id: &str,
        source: &str,
        reason: &str,
        now: Instant,
    ) {
        let Ok(mut state) = self.inner.lock() else {
            return;
        };
        let utc = now_epoch_ms();
        let session_id = state.session_id.clone();

        // If another track was actively playing/paused, record an explicit skip.
        if let Some(prev) = state.active.take() {
            if prev.track_id != new_track_id {
                let listened = prev.listened_seconds(now);
                Self::push_event(
                    &mut state,
                    self.capacity,
                    ListeningEvent {
                        event_id: uuid::Uuid::new_v4().to_string(),
                        session_id: session_id.clone(),
                        track_id: prev.track_id,
                        event_type: ListeningEventType::ExplicitSkip,
                        utc_ms: utc,
                        listened_seconds: Some(listened),
                        source: Some(source.to_string()),
                        reason: Some(reason.to_string()),
                    },
                );
            }
        }

        let is_replay = state.last_track_id.as_deref() == Some(new_track_id);
        state.last_track_id = Some(new_track_id.to_string());
        state.paused_since = None;
        state.active = Some(ActiveTrack {
            track_id: new_track_id.to_string(),
            started_at: now,
            accumulated_secs: 0.0,
            paused: false,
        });
        drop(state);
        self.resume_notify.notify_waiters();
        let Ok(mut state) = self.inner.lock() else {
            return;
        };

        Self::push_event(
            &mut state,
            self.capacity,
            ListeningEvent {
                event_id: uuid::Uuid::new_v4().to_string(),
                session_id,
                track_id: new_track_id.to_string(),
                event_type: if is_replay {
                    ListeningEventType::Replay
                } else {
                    ListeningEventType::PlayStart
                },
                utc_ms: utc,
                listened_seconds: Some(0.0),
                source: Some(source.to_string()),
                reason: Some(reason.to_string()),
            },
        );
    }

    pub fn on_paused(&self, now: Instant) {
        if let Ok(mut state) = self.inner.lock() {
            state.paused_since = Some(now);
            if let Some(active) = state.active.as_mut() {
                if !active.paused {
                    active.accumulated_secs += now
                        .saturating_duration_since(active.started_at)
                        .as_secs_f64();
                    active.paused = true;
                }
            }
        }
    }

    pub fn on_resumed(&self, now: Instant) {
        if let Ok(mut state) = self.inner.lock() {
            state.paused_since = None;
            if let Some(active) = state.active.as_mut() {
                if active.paused {
                    active.started_at = now;
                    active.paused = false;
                }
            }
        }
        self.resume_notify.notify_waiters();
    }

    pub fn on_stopped(&self, source: &str, reason: &str, now: Instant) {
        let Ok(mut state) = self.inner.lock() else {
            return;
        };
        state.paused_since = None;
        if let Some(prev) = state.active.take() {
            let listened = prev.listened_seconds(now);
            let session_id = state.session_id.clone();
            Self::push_event(
                &mut state,
                self.capacity,
                ListeningEvent {
                    event_id: uuid::Uuid::new_v4().to_string(),
                    session_id,
                    track_id: prev.track_id,
                    event_type: ListeningEventType::Stop,
                    utc_ms: now_epoch_ms(),
                    listened_seconds: Some(listened),
                    source: Some(source.to_string()),
                    reason: Some(reason.to_string()),
                },
            );
        }
    }

    pub fn on_completed(&self, now: Instant) {
        let Ok(mut state) = self.inner.lock() else {
            return;
        };
        state.paused_since = None;
        if let Some(prev) = state.active.take() {
            let listened = prev.listened_seconds(now);
            let session_id = state.session_id.clone();
            Self::push_event(
                &mut state,
                self.capacity,
                ListeningEvent {
                    event_id: uuid::Uuid::new_v4().to_string(),
                    session_id,
                    track_id: prev.track_id,
                    event_type: ListeningEventType::Completed,
                    utc_ms: now_epoch_ms(),
                    listened_seconds: Some(listened),
                    source: Some("core".to_string()),
                    reason: Some("natural_end".to_string()),
                },
            );
        }
    }

    /// Ignore technical failures, disconnects, and external takeovers as negative feedback.
    pub fn on_non_feedback_abort(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.paused_since = None;
            state.active = None;
        }
    }

    pub fn drain(&self) -> (Vec<ListeningEvent>, u64) {
        let Ok(mut state) = self.inner.lock() else {
            return (Vec::new(), 0);
        };
        let events = state.pending.drain(..).collect();
        let drops = state.overflow_drops;
        state.overflow_drops = 0;
        (events, drops)
    }

    pub fn pending_len(&self) -> usize {
        self.inner.lock().map(|s| s.pending.len()).unwrap_or(0)
    }
}

impl Default for ListeningEventBuffer {
    fn default() -> Self {
        Self::new()
    }
}

/// Ensure Phase 3 sync tables exist in NAS SQLite.
pub fn ensure_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS rec_history_events (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            event_id TEXT NOT NULL UNIQUE,
            session_id TEXT,
            track_id TEXT NOT NULL,
            event_type TEXT NOT NULL,
            utc_ms INTEGER NOT NULL,
            listened_seconds REAL,
            source TEXT,
            reason TEXT
        );
        CREATE TABLE IF NOT EXISTS rec_history_gaps (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            gap_json TEXT NOT NULL,
            acked INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS rec_sync_state (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            library_id TEXT NOT NULL,
            generation TEXT NOT NULL,
            last_acked_catalogue_rev INTEGER NOT NULL DEFAULT 0,
            last_acked_history_seq INTEGER NOT NULL DEFAULT 0,
            needs_snapshot INTEGER NOT NULL DEFAULT 1,
            unclean_shutdown INTEGER NOT NULL DEFAULT 0
        );",
    )
    .map_err(|e| e.to_string())
}

/// Flush pending in-memory events to NAS SQLite. Must only be called when idle!
pub fn flush_buffer_to_db(
    conn: &mut Connection,
    library_id: &str,
    generation: &str,
    buffer: &ListeningEventBuffer,
    mark_unclean_shutdown: bool,
) -> Result<usize, String> {
    ensure_schema(conn)?;
    let (events, overflow_drops) = buffer.drain();
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT OR IGNORE INTO rec_sync_state(id, library_id, generation, last_acked_catalogue_rev, last_acked_history_seq, needs_snapshot, unclean_shutdown)
         VALUES (1, ?1, ?2, 0, 0, 1, ?3)",
        params![library_id, generation, i64::from(mark_unclean_shutdown)],
    )
    .map_err(|e| e.to_string())?;
    if mark_unclean_shutdown {
        tx.execute(
            "UPDATE rec_sync_state SET unclean_shutdown = 1 WHERE id = 1",
            [],
        )
        .map_err(|e| e.to_string())?;
    }
    if overflow_drops > 0 {
        let gap = json!({
            "kind": "buffer_overflow",
            "dropped_events": overflow_drops,
            "recorded_at_ms": now_epoch_ms(),
        });
        tx.execute(
            "INSERT INTO rec_history_gaps(gap_json, acked) VALUES (?1, 0)",
            params![gap.to_string()],
        )
        .map_err(|e| e.to_string())?;
    }
    let mut inserted = 0usize;
    for ev in &events {
        let n = tx
            .execute(
                "INSERT OR IGNORE INTO rec_history_events(event_id, session_id, track_id, event_type, utc_ms, listened_seconds, source, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    ev.event_id,
                    ev.session_id,
                    ev.track_id,
                    ev.event_type.as_str(),
                    ev.utc_ms as i64,
                    ev.listened_seconds,
                    ev.source,
                    ev.reason,
                ],
            )
            .map_err(|e| e.to_string())?;
        inserted += n;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(inserted)
}

fn normalize_slash_path(raw: &str) -> String {
    raw.trim().replace('\\', "/").trim_end_matches('/').to_string()
}

fn sha256_rel_v1(rel: &str) -> Option<String> {
    let clean = rel.trim().replace('\\', "/");
    let clean = clean.trim_matches('/');
    if clean.is_empty() {
        return None;
    }
    let mut hasher = Sha256::new();
    hasher.update(b"rel_v1:");
    hasher.update(clean.to_lowercase().as_bytes());
    Some(format!("{:x}", hasher.finalize()))
}

/// Compute privacy-preserving versioned relative-path digests without exposing absolute paths.
/// Returns `(rel_path_sha256, collection_rel_sha256)`.
pub fn compute_rel_path_digests(file_path: &str, roots: &[String]) -> (Option<String>, Option<String>) {
    let norm_path = normalize_slash_path(file_path);
    let lower_path = norm_path.to_lowercase();

    let mut best_rel: Option<&str> = None;
    let mut best_root_len = 0usize;
    for root in roots {
        let norm_root = normalize_slash_path(root);
        if norm_root.is_empty() {
            continue;
        }
        let lower_root = norm_root.to_lowercase();
        if lower_path.starts_with(&lower_root)
            && norm_path.len() > norm_root.len()
            && norm_path.as_bytes()[norm_root.len()] == b'/'
            && norm_root.len() > best_root_len
        {
            best_root_len = norm_root.len();
            best_rel = Some(&norm_path[norm_root.len() + 1..]);
        }
    }
    let rel_digest = best_rel.and_then(sha256_rel_v1);

    let collection_digest = lower_path
        .find("/tamil/")
        .map(|idx| &norm_path[idx + "/tamil/".len()..])
        .and_then(sha256_rel_v1)
        .or_else(|| {
            best_rel.and_then(|r| {
                let rl = r.to_lowercase();
                if rl.starts_with("tamil/") {
                    sha256_rel_v1(&r["tamil/".len()..])
                } else {
                    None
                }
            })
        });

    (rel_digest, collection_digest)
}

/// Build v1 recommendation catalogue track objects from NAS SQLite (idle-only).
pub fn export_catalogue_tracks(conn: &Connection) -> Result<Vec<Value>, String> {
    let mut rel_roots: Vec<String> = Vec::new();
    if let Ok(env_root) = std::env::var("CADENCE_REC_REL_ROOT") {
        let trimmed = env_root.trim();
        if !trimmed.is_empty() {
            rel_roots.push(trimmed.to_string());
        }
    }
    if let Ok(mut wf_stmt) = conn.prepare("SELECT folder_path FROM watched_folders WHERE is_enabled != 0") {
        if let Ok(wf_rows) = wf_stmt.query_map([], |r| r.get::<_, String>(0)) {
            for r in wf_rows.flatten() {
                if !r.trim().is_empty() {
                    rel_roots.push(r);
                }
            }
        }
    }

    let mut credits_by_track: HashMap<String, (Option<String>, Vec<String>)> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT tac.track_id, ca.name, LOWER(TRIM(tac.role))
                 FROM track_artist_credits tac
                 JOIN canonical_artists ca ON ca.id = tac.canonical_artist_id
                 JOIN tracks t ON t.id = tac.track_id
                 WHERE t.is_online != 0
                 ORDER BY tac.track_id ASC, tac.credit_order ASC, tac.rowid ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (tid, name, role) = row.map_err(|e| e.to_string())?;
            let clean = name.trim();
            if clean.is_empty() {
                continue;
            }
            let entry = credits_by_track.entry(tid).or_default();
            if role == "composer" {
                if entry.0.is_none() {
                    entry.0 = Some(clean.to_string());
                }
            } else if !entry.1.iter().any(|s| s.eq_ignore_ascii_case(clean)) {
                entry.1.push(clean.to_string());
            }
        }
    }

    let has_language_col: bool = conn
        .prepare("PRAGMA table_info(tracks)")
        .and_then(|mut s| {
            let names: Vec<String> = s
                .query_map([], |r| r.get::<_, String>(1))?
                .filter_map(Result::ok)
                .collect();
            Ok(names.iter().any(|n| n.eq_ignore_ascii_case("language")))
        })
        .unwrap_or(false);
    let language_expr = if has_language_col { "t.language" } else { "NULL" };

    let query_sql = format!(
        "SELECT t.id,
                    COALESCE(NULLIF(TRIM(ov_trk_title.value_text), ''), t.title),
                    COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), t.artist_credit),
                    COALESCE(NULLIF(TRIM(ov_album.value_text), ''), t.album_title),
                    t.original_album,
                    t.original_year,
                    COALESCE(
                        CAST(NULLIF(TRIM(ov_trk_year.value_text), '') AS INTEGER),
                        CAST(NULLIF(TRIM(ov_rel_year.value_text), '') AS INTEGER),
                        t.release_year,
                        r.release_year
                    ),
                    COALESCE(NULLIF(TRIM(t.composer), ''), NULLIF(TRIM(r.composer_name), '')),
                    {language_expr},
                    t.duration_secs,
                    t.release_id,
                    t.musicbrainz_recording_id,
                    t.acoustid_fingerprint,
                    t.format,
                    t.sample_rate,
                    t.bit_depth,
                    t.file_path,
                    t.folder_name,
                    r.master_album_id,
                    CASE WHEN NULLIF(TRIM(ov_album.value_text), '') IS NOT NULL THEN 1 ELSE 0 END
             FROM tracks t
             LEFT JOIN releases r ON t.release_id = r.id
             LEFT JOIN metadata_overlays ov_album
                 ON ov_album.entity_type = 'release' AND ov_album.entity_id = t.release_id AND ov_album.field_name = 'album'
             LEFT JOIN metadata_overlays ov_rel_year
                 ON ov_rel_year.entity_type = 'release' AND ov_rel_year.entity_id = t.release_id AND ov_rel_year.field_name = 'year'
             LEFT JOIN metadata_overlays ov_trk_title
                 ON ov_trk_title.entity_type = 'track' AND ov_trk_title.entity_id = t.id AND ov_trk_title.field_name = 'track_title'
             LEFT JOIN metadata_overlays ov_trk_artist
                 ON ov_trk_artist.entity_type = 'track' AND ov_trk_artist.entity_id = t.id AND ov_trk_artist.field_name = 'track_artist'
             LEFT JOIN metadata_overlays ov_trk_year
                 ON ov_trk_year.entity_type = 'track' AND ov_trk_year.entity_id = t.id AND ov_trk_year.field_name = 'year'
             WHERE t.is_online != 0
             ORDER BY COALESCE(NULLIF(TRIM(ov_album.value_text), ''), t.album_title) ASC,
                      t.release_id ASC,
                      COALESCE(t.disc_number, 1) ASC,
                      COALESCE(t.track_number, 0) ASC,
                      COALESCE(NULLIF(TRIM(ov_trk_title.value_text), ''), t.title) ASC,
                      t.id ASC"
    );
    let mut stmt = conn.prepare(&query_sql).map_err(|e| e.to_string())?;

    let mut used_ids = HashSet::new();
    let mut tracks = Vec::new();
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<i64>>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, f64>(9)?,
                row.get::<_, String>(10)?,
                row.get::<_, Option<String>>(11)?,
                row.get::<_, Option<String>>(12)?,
                row.get::<_, Option<String>>(13)?,
                row.get::<_, Option<i64>>(14)?,
                row.get::<_, Option<i64>>(15)?,
                row.get::<_, Option<String>>(16)?,
                row.get::<_, Option<String>>(17)?,
                row.get::<_, Option<String>>(18)?,
                row.get::<_, i64>(19)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    for row in rows {
        let (
            raw_id,
            title,
            artist_credit,
            album,
            original_album,
            original_year,
            release_year,
            raw_composer,
            language,
            duration_secs,
            release_id,
            mb_recording_id,
            acoustid_fp,
            raw_format,
            sample_rate,
            bit_depth,
            file_path,
            folder_name,
            master_album_id,
            has_album_overlay,
        ) = row.map_err(|e| e.to_string())?;

        let public_id = super::sanitize_or_hash_token(&raw_id, &mut used_ids);
        let clean_title = title.trim();
        if clean_title.is_empty() {
            continue;
        }
        let recording = mb_recording_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("mb:{s}"))
            .or_else(|| {
                acoustid_fp
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("fp:{s}"))
            })
            .unwrap_or_else(|| format!("{release_id}:{clean_title}"));

        let (credit_composer, credit_singers) = credits_by_track
            .remove(&raw_id)
            .unwrap_or((None, Vec::new()));
        let composer = credit_composer.or_else(|| {
            raw_composer
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        });
        let singers: Vec<String> = if !credit_singers.is_empty() {
            credit_singers
        } else {
            artist_credit
                .split(&[',', ';', '&'][..])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect()
        };
        let film = original_album
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .or_else(|| {
                let a = album.trim();
                (!a.is_empty()).then(|| a.to_string())
            });
        let secs = if duration_secs.is_finite() && duration_secs >= 1.0 {
            Some(duration_secs.round() as i64)
        } else {
            None
        };
        let mut obj = serde_json::Map::new();
        obj.insert("id".into(), json!(public_id));
        obj.insert("recording".into(), json!(recording));
        obj.insert("title".into(), json!(clean_title));
        if !album.trim().is_empty() {
            obj.insert("album".into(), json!(album.trim()));
        }
        if let Some(f) = film {
            obj.insert("film".into(), json!(f));
        }
        if let Some(y) = original_year.filter(|&v| v > 0) {
            obj.insert("year".into(), json!(y));
        }
        if let Some(ry) = release_year.filter(|&v| v > 0) {
            obj.insert("release_year".into(), json!(ry));
        }
        if let Some(s) = secs {
            obj.insert("seconds".into(), json!(s));
        }
        if let Some(c) = composer {
            obj.insert("composer".into(), json!(c));
        }
        if !singers.is_empty() {
            obj.insert("singers".into(), json!(singers));
        }
        if let Some(lang) = language.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("language".into(), json!(lang));
        }
        if !release_id.trim().is_empty() {
            obj.insert("release_id".into(), json!(release_id.trim()));
        }
        if let Some(fmt) = raw_format
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_uppercase())
        {
            obj.insert("format".into(), json!(fmt));
        }
        if let Some(sr) = sample_rate.filter(|&v| v > 0) {
            obj.insert("sample_rate".into(), json!(sr));
        }
        if let Some(bd) = bit_depth.filter(|&v| v > 0) {
            obj.insert("bit_depth".into(), json!(bd));
        }
        if let Some(ed) = super::derive_clean_edition(
            folder_name.as_deref(),
            album.trim(),
            has_album_overlay != 0,
        ) {
            obj.insert("edition".into(), json!(ed));
        }
        if let Some(ma) = master_album_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("master_album_id".into(), json!(ma));
        }
        if let Some(fp) = file_path.as_deref() {
            let (rel_digest, col_digest) = compute_rel_path_digests(fp, &rel_roots);
            if let Some(d) = rel_digest {
                obj.insert("rel_path_sha256".into(), json!(d));
            }
            if let Some(d) = col_digest {
                obj.insert("collection_rel_sha256".into(), json!(d));
            }
        }
        tracks.push(Value::Object(obj));
    }

    Ok(tracks)
}

#[derive(Clone, Debug)]
pub struct RecSyncConfig {
    pub windows_url: String,
    pub ingest_token: String,
    pub cert_pem_path: Option<PathBuf>,
    pub library_id: String,
    pub generation: String,
}

impl RecSyncConfig {
    /// Opt-in configuration from environment variables. Returns `None` when disabled
    /// or not configured so NAS behavior is completely unchanged by default.
    pub fn from_env(library_id: String, generation: String) -> Option<Self> {
        if std::env::var("CADENCE_DISABLE_REC_SYNC").as_deref() == Ok("1") {
            return None;
        }
        let windows_url = std::env::var("CADENCE_REC_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())?;
        let ingest_token = std::env::var("CADENCE_REC_INGEST_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;
        let cert_pem_path = std::env::var_os("CADENCE_REC_CERT")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());
        Some(Self {
            windows_url,
            ingest_token,
            cert_pem_path,
            library_id,
            generation,
        })
    }
}

fn build_http_client(cert_pem_path: Option<&PathBuf>) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(5));
    if let Some(path) = cert_pem_path {
        let pem = std::fs::read(path)
            .map_err(|e| format!("Failed to read Windows rec cert {}: {e}", path.display()))?;
        let cert = reqwest::Certificate::from_pem(&pem)
            .map_err(|e| format!("Invalid Windows rec cert PEM: {e}"))?;
        builder = builder.add_root_certificate(cert);
    }
    builder.build().map_err(|e| e.to_string())
}

async fn post_cancellable(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    body: &Value,
    buffer: &ListeningEventBuffer,
    idle_gate: &EnrichmentIdleGate,
) -> Result<Option<(reqwest::StatusCode, Value)>, String> {
    if !buffer.can_sync_now(idle_gate, Instant::now()) {
        return Ok(None);
    }
    let req = client
        .post(url)
        .bearer_auth(token)
        .json(body)
        .send();
    tokio::select! {
        biased;
        _ = idle_gate.cancel_notify().notified() => Ok(None),
        _ = buffer.resume_notify().notified() => Ok(None),
        res = req => {
            let resp = res.map_err(|e| e.to_string())?;
            let status = resp.status();
            let parsed = resp.json::<Value>().await.unwrap_or_else(|_| json!({}));
            Ok(Some((status, parsed)))
        }
    }
}

/// Execute one bounded idle-gated sync pass (flush buffer → push catalogue if changed → push history).
/// Returns `Ok(true)` if all pending work was synced, `Ok(false)` if preempted by playback or cooldown.
pub async fn sync_once(
    db: &AppDb,
    buffer: &ListeningEventBuffer,
    idle_gate: &EnrichmentIdleGate,
    config: &RecSyncConfig,
    client: &reqwest::Client,
    unclean_shutdown_flag: &mut bool,
) -> Result<bool, String> {
    if !buffer.can_sync_now(idle_gate, Instant::now()) {
        return Ok(false);
    }

    // 1. Flush in-memory listening events to NAS SQLite while idle.
    let (current_lib_rev, last_cat_rev, needs_snapshot, last_hist_seq, unclean_flag) = {
        let mut conn = db.conn.lock();
        let mark_unclean = *unclean_shutdown_flag;
        flush_buffer_to_db(
            &mut conn,
            &config.library_id,
            &config.generation,
            buffer,
            mark_unclean,
        )?;
        *unclean_shutdown_flag = false;

        let lib_rev: u64 = conn
            .query_row(
                "SELECT revision FROM engine_library_state WHERE id = 1",
                [],
                |r| r.get::<_, u64>(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or(1)
            .max(1);

        let (cat_rev, needs_snap, hist_seq, unclean): (u64, i64, i64, i64) = conn
            .query_row(
                "SELECT last_acked_catalogue_rev, needs_snapshot, last_acked_history_seq, unclean_shutdown
                 FROM rec_sync_state WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(|e| e.to_string())?;
        (lib_rev, cat_rev, needs_snap != 0, hist_seq, unclean != 0)
    };

    // 2. Push paged catalogue snapshot if revision advanced or resync requested.
    if needs_snapshot || current_lib_rev > last_cat_rev {
        if !buffer.can_sync_now(idle_gate, Instant::now()) {
            return Ok(false);
        }
        let tracks = {
            let conn = db.conn.lock();
            export_catalogue_tracks(&conn)?
        };
        let total_tracks = tracks.len();
        let pages: Vec<&[Value]> = if tracks.is_empty() {
            vec![&[]]
        } else {
            tracks.chunks(CATALOGUE_PAGE_SIZE).collect()
        };
        let total_pages = pages.len();
        let url = format!("{}/v1/catalogue/batches", config.windows_url);

        for (page_index, page) in pages.iter().enumerate() {
            if !buffer.can_sync_now(idle_gate, Instant::now()) {
                return Ok(false);
            }
            let batch_id = format!(
                "snap-{}-{}-r{}-p{}",
                config.library_id, config.generation, current_lib_rev, page_index
            );
            let payload = json!({
                "version": 1,
                "library": config.library_id,
                "generation": config.generation,
                "revision": current_lib_rev,
                "batch_id": batch_id,
                "mode": "snapshot",
                "page_index": page_index,
                "total_pages": total_pages,
                "total_tracks": total_tracks,
                "tracks": page,
            });
            let Some((status, resp)) =
                post_cancellable(client, &url, &config.ingest_token, &payload, buffer, idle_gate).await?
            else {
                return Ok(false);
            };
            if !status.is_success() {
                return Err(format!("Catalogue sync failed ({status}): {resp}"));
            }
            if resp.get("published").and_then(Value::as_bool) == Some(true)
                || resp.get("status").and_then(Value::as_str) == Some("ignored_stale")
            {
                let committed = resp
                    .get("committed_revision")
                    .and_then(Value::as_u64)
                    .unwrap_or(current_lib_rev);
                let conn = db.conn.lock();
                conn.execute(
                    "UPDATE rec_sync_state SET last_acked_catalogue_rev = ?1, needs_snapshot = 0 WHERE id = 1",
                    params![committed as i64],
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }

    // 3. Push unacknowledged listening history events & coverage gaps in bounded batches.
    let (events, gap_rows) = {
        let conn = db.conn.lock();
        let mut ev_stmt = conn
            .prepare(
                "SELECT seq, event_id, session_id, track_id, event_type, utc_ms, listened_seconds, source, reason
                 FROM rec_history_events WHERE seq > ?1 ORDER BY seq ASC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let evs = ev_stmt
            .query_map(params![last_hist_seq, HISTORY_BATCH_SIZE as i64], |r| {
                let seq: i64 = r.get(0)?;
                Ok((
                    seq,
                    json!({
                        "seq": seq,
                        "event_id": r.get::<_, String>(1)?,
                        "session_id": r.get::<_, Option<String>>(2)?,
                        "track_id": r.get::<_, String>(3)?,
                        "event_type": r.get::<_, String>(4)?,
                        "utc_ms": r.get::<_, i64>(5)?,
                        "listened_seconds": r.get::<_, Option<f64>>(6)?,
                        "source": r.get::<_, Option<String>>(7)?,
                        "reason": r.get::<_, Option<String>>(8)?,
                    }),
                ))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        let mut gap_stmt = conn
            .prepare("SELECT id, gap_json FROM rec_history_gaps WHERE acked = 0 ORDER BY id ASC LIMIT 32")
            .map_err(|e| e.to_string())?;
        let gaps = gap_stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        (evs, gaps)
    };

    if !events.is_empty() || !gap_rows.is_empty() || unclean_flag {
        if !buffer.can_sync_now(idle_gate, Instant::now()) {
            return Ok(false);
        }
        let seq_start = events
            .first()
            .map(|(s, _)| *s)
            .unwrap_or(last_hist_seq);
        let seq_end = events
            .last()
            .map(|(s, _)| *s)
            .unwrap_or(last_hist_seq);
        let gap_vals: Vec<Value> = gap_rows
            .iter()
            .filter_map(|(_, raw)| serde_json::from_str::<Value>(raw).ok())
            .collect();
        let batch_id = format!(
            "hist-{}-{}-{}-{}-g{}",
            config.library_id,
            config.generation,
            seq_start,
            seq_end,
            gap_rows.last().map(|(id, _)| *id).unwrap_or(0)
        );
        let payload = json!({
            "version": 1,
            "library": config.library_id,
            "generation": config.generation,
            "batch_id": batch_id,
            "seq_start": seq_start,
            "seq_end": seq_end,
            "events": events.iter().map(|(_, v)| v).collect::<Vec<_>>(),
            "coverage_gaps": gap_vals,
            "unclean_shutdown": unclean_flag,
        });
        let url = format!("{}/v1/history/batches", config.windows_url);
        let Some((status, resp)) =
            post_cancellable(client, &url, &config.ingest_token, &payload, buffer, idle_gate).await?
        else {
            return Ok(false);
        };
        if !status.is_success() {
            return Err(format!("History sync failed ({status}): {resp}"));
        }
        let conn = db.conn.lock();
        conn.execute(
            "UPDATE rec_sync_state SET last_acked_history_seq = ?1, unclean_shutdown = 0 WHERE id = 1",
            params![seq_end],
        )
        .map_err(|e| e.to_string())?;
        for (gid, _) in &gap_rows {
            conn.execute("UPDATE rec_history_gaps SET acked = 1 WHERE id = ?1", params![gid])
                .map_err(|e| e.to_string())?;
        }
    }

    Ok(true)
}

/// Independently disableable background sync worker running strictly during idle windows.
pub struct RecSyncWorker {
    handle: Option<JoinHandle<()>>,
    idle_gate: Arc<EnrichmentIdleGate>,
    sync_runs: Arc<AtomicU64>,
}

impl RecSyncWorker {
    pub fn start(
        db: AppDb,
        buffer: Arc<ListeningEventBuffer>,
        idle_gate: Arc<EnrichmentIdleGate>,
        config: RecSyncConfig,
        unclean_shutdown_detected: bool,
    ) -> Result<Self, String> {
        let client = build_http_client(config.cert_pem_path.as_ref())?;
        let gate_clone = Arc::clone(&idle_gate);
        let sync_runs = Arc::new(AtomicU64::new(0));
        let runs_clone = Arc::clone(&sync_runs);

        let handle = thread::Builder::new()
            .name("cadence-rec-sync".into())
            .spawn(move || {
                configure_background_thread();
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                let mut unclean = unclean_shutdown_detected;
                let mut backoff_secs = 15u64;
                eprintln!("[rec-sync] worker started targeting {}", config.windows_url);
                while !gate_clone.is_shutdown() {
                    if !buffer.can_sync_now(&gate_clone, Instant::now()) {
                        gate_clone.wait_curate(Duration::from_secs(10));
                        continue;
                    }
                    match rt.block_on(sync_once(
                        &db,
                        &buffer,
                        &gate_clone,
                        &config,
                        &client,
                        &mut unclean,
                    )) {
                        Ok(true) => {
                            let n = runs_clone.fetch_add(1, Ordering::Relaxed) + 1;
                            if n == 1 {
                                eprintln!("[rec-sync] initial sync completed with {}", config.windows_url);
                            }
                            backoff_secs = 15;
                            gate_clone.wait_curate(Duration::from_secs(30));
                        }
                        Ok(false) => {
                            // Preempted by playback; wait until idle again.
                            gate_clone.wait_curate(Duration::from_secs(5));
                        }
                        Err(err) => {
                            eprintln!("[rec-sync] sync deferred (retry in {}s): {}", backoff_secs, err);
                            // Windows offline/unreachable; back off up to 5 minutes without affecting NAS.
                            backoff_secs = (backoff_secs * 2).min(300);
                            gate_clone.wait_curate(Duration::from_secs(backoff_secs));
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        Ok(Self {
            handle: Some(handle),
            idle_gate,
            sync_runs,
        })
    }

    pub fn sync_runs(&self) -> u64 {
        self.sync_runs.load(Ordering::Relaxed)
    }
}

impl Drop for RecSyncWorker {
    fn drop(&mut self) {
        self.idle_gate.shutdown();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_runtime::enrichment::gate::GateRegistry;

    #[test]
    fn event_capture_transitions_and_non_feedback_exclusions() {
        let buf = ListeningEventBuffer::new();
        let t0 = Instant::now();
        buf.on_track_started("t1", "remote", "play", t0);
        buf.on_paused(t0 + Duration::from_secs(10));
        buf.on_resumed(t0 + Duration::from_secs(40));
        // Explicit skip to t2 after 15s of actual listening (30s pause excluded)
        buf.on_track_started("t2", "remote", "next", t0 + Duration::from_secs(45));
        // Natural completion of t2
        buf.on_completed(t0 + Duration::from_secs(245));
        // Replay of t2
        buf.on_track_started("t2", "remote", "play", t0 + Duration::from_secs(250));
        // Technical failure / external takeover must NOT emit explicit_skip or stop
        buf.on_non_feedback_abort();

        let (events, drops) = buf.drain();
        assert_eq!(drops, 0);
        let types: Vec<(&str, ListeningEventType)> = events
            .iter()
            .map(|e| (e.track_id.as_str(), e.event_type))
            .collect();
        assert_eq!(
            types,
            vec![
                ("t1", ListeningEventType::PlayStart),
                ("t1", ListeningEventType::ExplicitSkip),
                ("t2", ListeningEventType::PlayStart),
                ("t2", ListeningEventType::Completed),
                ("t2", ListeningEventType::Replay),
            ]
        );
        assert_eq!(events[1].listened_seconds, Some(15.0));
        assert_eq!(events[3].listened_seconds, Some(200.0));
    }

    #[test]
    fn bounded_ring_buffer_records_overflow_drops() {
        let buf = ListeningEventBuffer::with_capacity(3);
        let t0 = Instant::now();
        for i in 0..5 {
            buf.on_track_started(&format!("t{i}"), "remote", "play", t0);
        }
        let (events, drops) = buf.drain();
        assert_eq!(events.len(), 3);
        assert!(drops > 0);
    }

    #[test]
    fn sync_once_refuses_to_run_while_playing_or_in_cooldown() {
        let dir = std::env::temp_dir().join(format!("cadence-recsync-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = AppDb::new(dir.join("test.db")).unwrap();
        let buf = ListeningEventBuffer::new();
        buf.on_track_started("t1", "remote", "play", Instant::now());

        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        gate.set_transport_active(true);

        let cfg = RecSyncConfig {
            windows_url: "http://127.0.0.1:9".into(),
            ingest_token: "tok".into(),
            cert_pem_path: None,
            library_id: "lib1".into(),
            generation: "g1".into(),
        };
        let client = build_http_client(None).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut unclean = false;

        // While playing: must return Ok(false) and leave buffer untouched (zero SQLite I/O)
        let ran = rt
            .block_on(sync_once(&db, &buf, &gate, &cfg, &client, &mut unclean))
            .unwrap();
        assert!(!ran);
        assert_eq!(buf.pending_len(), 1);

        // Immediately after stop (inside 30s cooldown): still must NOT flush or sync
        gate.set_transport_active(false);
        let ran_cooldown = rt
            .block_on(sync_once(&db, &buf, &gate, &cfg, &client, &mut unclean))
            .unwrap();
        assert!(!ran_cooldown);
        assert_eq!(buf.pending_len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paused_cooldown_allows_sync_after_30s_and_cancels_on_resume() {
        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        gate.set_transport_active(true);
        let buf = ListeningEventBuffer::new();
        let t0 = Instant::now();
        buf.on_track_started("t1", "remote", "play", t0);
        assert!(!buf.can_sync_now(&gate, t0));

        // Paused for 29s: still blocked
        buf.on_paused(t0 + Duration::from_secs(5));
        assert!(!buf.can_sync_now(&gate, t0 + Duration::from_secs(34)));

        // Paused for >= 30s: eligible for RecSyncWorker
        assert!(buf.can_sync_now(&gate, t0 + Duration::from_secs(35)));

        // Resumed: immediately blocked again
        buf.on_resumed(t0 + Duration::from_secs(36));
        assert!(!buf.can_sync_now(&gate, t0 + Duration::from_secs(36)));
    }

    #[test]
    fn compute_rel_path_digests_matches_cross_platform_separators_and_hides_paths() {
        let roots = vec!["/mnt/music/Master/Tamil".to_string()];
        let (rel_linux, col_linux) = compute_rel_path_digests(
            "/mnt/music/Master/Tamil/2010s/Angadi Theru/01 Aval Appadi Ondrum.wav",
            &roots,
        );
        let (rel_win, col_win) = compute_rel_path_digests(
            r"\\nas.local\Music\Master\Tamil\2010s\Angadi Theru\01 Aval Appadi Ondrum.wav",
            &[r"\\nas.local\Music\Master\Tamil".to_string()],
        );
        assert!(rel_linux.is_some());
        assert_eq!(rel_linux, rel_win);
        assert_eq!(col_linux, col_win);
        assert_eq!(rel_linux, col_linux);
        assert_eq!(rel_linux.as_ref().unwrap().len(), 64);
    }

    #[test]
    fn export_catalogue_tracks_includes_format_release_and_private_path_digests() {
        let dir = std::env::temp_dir().join(format!("cadence-recexport-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = AppDb::new(dir.join("test.db")).unwrap();
        {
            let conn = db.conn.lock();
            conn.execute(
                "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp) VALUES ('m1', 'NAS', '/mnt/music', 'local', 'zfs', '2026-01-01T00:00:00Z')",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO watched_folders(id, mount_id, folder_path, display_name) VALUES ('wf1', 'm1', '/mnt/music/Master/Tamil', 'Tamil')",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, composer_name, created_at) VALUES ('rel_1', 'Angadi Theru', '/mnt/music/Master/Tamil/Angadi Theru', 'Angadi Theru (PGGB)', 'G.V. Prakash Kumar', 'G.V. Prakash Kumar', '2026-01-01T00:00:00Z')",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, composer, duration_secs, format, sample_rate, bit_depth, is_online, created_at) VALUES ('track_1', 'rel_1', 'm1', '/mnt/music/Master/Tamil/Angadi Theru', 'Angadi Theru (PGGB)', '/mnt/music/Master/Tamil/Angadi Theru/01 Aval.dsf', '01 Aval.dsf', 1000, 1, 'Aval Appadi Ondrum', 'Vineeth Sreenivasan', 'Angadi Theru', 'G.V. Prakash Kumar', 240.0, 'dsf', 11289600, 1, 1, '2026-01-01T00:00:00Z')",
                [],
            ).unwrap();
        }
        let exported = {
            let conn = db.conn.lock();
            export_catalogue_tracks(&conn).unwrap()
        };
        assert_eq!(exported.len(), 1);
        let obj = exported[0].as_object().unwrap();
        assert_eq!(obj.get("format").and_then(Value::as_str), Some("DSF"));
        assert_eq!(obj.get("sample_rate").and_then(Value::as_i64), Some(11289600));
        assert_eq!(obj.get("bit_depth").and_then(Value::as_i64), Some(1));
        assert_eq!(obj.get("release_id").and_then(Value::as_str), Some("rel_1"));
        assert!(obj.get("rel_path_sha256").and_then(Value::as_str).is_some());
        assert!(obj.get("collection_rel_sha256").and_then(Value::as_str).is_some());
        let serialized = serde_json::to_string(&exported[0]).unwrap();
        assert!(!serialized.contains("/mnt/music"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
