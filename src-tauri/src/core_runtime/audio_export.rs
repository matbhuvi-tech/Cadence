//! Phase 5 NAS-to-Windows idle-gated audio export for acoustic feature analysis.
//!
//! Audiophile invariants enforced by construction:
//! - Disabled by default; requires explicit `CADENCE_ENABLE_AUDIO_EXPORT=1` (independent of
//!   `CADENCE_DISABLE_REC_SYNC`).
//! - Strictly fail-closed: blocks Unknown startup state, Loading, Playing, Paused (never
//!   inherits Phase 3's long-pause exception), Shutdown, and the full 30s post-stop cooldown.
//! - Coordinated permit revocation: every queue update, file open, single-chunk read, pacing
//!   sleep, and HTTP POST is admitted under an `ExportPermit` tied to `EnrichmentIdleGate`'s
//!   atomic generation & level-triggered `watch` channel. Playback intent immediately revokes
//!   permits without ever waiting on disk, a worker lock, or a Windows acknowledgement.
//! - One bounded chunk in flight (default 256 KiB, max 512 KiB), zero prefetch, separate
//!   read and send pacing without catch-up bursts (`CADENCE_AUDIO_EXPORT_MAX_BPS`, default 2 MiB/s).
//! - On Linux, applies `POSIX_FADV_RANDOM` on open and `POSIX_FADV_DONTNEED` after reads as
//!   best-effort cache mitigations (verified empirically on target NAS).

use super::enrichment::worker::{configure_background_thread, EnrichmentIdleGate, ExportPermit};
use crate::db::AppDb;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_CHUNK_BYTES: usize = 256 * 1024;
pub const MAX_CHUNK_BYTES: usize = 512 * 1024;
pub const DEFAULT_MAX_BPS: u64 = 2 * 1024 * 1024;
pub const MAX_COMPLETED_REQUEUE_PER_REFRESH: usize = 32;
pub const MISSING_RETRY_COOLDOWN_MS: i64 = 3_600_000;

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Debug)]
pub struct AudioExportConfig {
    pub windows_url: String,
    pub ingest_token: String,
    pub cert_pem_path: Option<PathBuf>,
    pub library_id: String,
    pub generation: String,
    pub chunk_bytes: usize,
    pub max_bps: u64,
}

impl AudioExportConfig {
    /// Opt-in configuration from environment variables. Disabled by default unless
    /// `CADENCE_ENABLE_AUDIO_EXPORT=1` is explicitly set. Independent of `CADENCE_DISABLE_REC_SYNC`.
    pub fn from_env(library_id: String, generation: String) -> Option<Self> {
        if std::env::var("CADENCE_ENABLE_AUDIO_EXPORT").as_deref() != Ok("1") {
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
        let chunk_bytes = std::env::var("CADENCE_AUDIO_EXPORT_CHUNK_BYTES")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .map(|v| v.clamp(16 * 1024, MAX_CHUNK_BYTES))
            .unwrap_or(DEFAULT_CHUNK_BYTES);
        let max_bps = std::env::var("CADENCE_AUDIO_EXPORT_MAX_BPS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v >= 16 * 1024)
            .unwrap_or(DEFAULT_MAX_BPS);
        Some(Self {
            windows_url,
            ingest_token,
            cert_pem_path,
            library_id,
            generation,
            chunk_bytes,
            max_bps,
        })
    }
}

/// Derive a deterministic file revision from file identity, size, and high-res timestamps.
pub fn compute_file_rev(meta: &std::fs::Metadata) -> String {
    let size = meta.len();
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!(
            "u:{}:{}:{}:{}:{}",
            meta.dev(),
            meta.ino(),
            size,
            mtime_ns,
            meta.ctime_nsec()
        )
    }
    #[cfg(not(unix))]
    {
        format!("w:{}:{}", size, mtime_ns)
    }
}

#[cfg(target_os = "linux")]
fn advise_random(file: &File) {
    use std::os::unix::io::AsRawFd;
    unsafe {
        let _ = libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_RANDOM);
    }
}

#[cfg(not(target_os = "linux"))]
fn advise_random(_file: &File) {}

#[cfg(target_os = "linux")]
fn advise_dontneed(file: &File, offset: u64, len: usize) {
    use std::os::unix::io::AsRawFd;
    unsafe {
        let _ = libc::posix_fadvise(
            file.as_raw_fd(),
            offset as libc::off_t,
            len as libc::off_t,
            libc::POSIX_FADV_DONTNEED,
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn advise_dontneed(_file: &File, _offset: u64, _len: usize) {}

pub fn ensure_audio_export_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS rec_audio_export_queue (
            library_id TEXT NOT NULL,
            generation TEXT NOT NULL,
            track_id TEXT NOT NULL,
            file_path TEXT NOT NULL,
            file_rev TEXT NOT NULL,
            total_bytes INTEGER NOT NULL,
            acked_offset INTEGER NOT NULL DEFAULT 0,
            sha256_hex TEXT,
            status TEXT NOT NULL DEFAULT 'pending',
            retry_count INTEGER NOT NULL DEFAULT 0,
            updated_at_ms INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (library_id, generation, track_id)
        );
        CREATE INDEX IF NOT EXISTS idx_rec_audio_export_status
            ON rec_audio_export_queue(library_id, generation, status, updated_at_ms);",
    )
    .map_err(|e| e.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportQueueItem {
    pub track_id: String,
    pub file_path: String,
    pub file_rev: String,
    pub total_bytes: u64,
    pub acked_offset: u64,
    pub status: String,
    pub retry_count: i64,
}

/// Populate/refresh the export queue from online catalogue tracks strictly while idle.
/// Does NOT read or hash audio files — only syncs track IDs and paths from SQLite.
pub fn refresh_export_queue(
    conn: &Connection,
    library_id: &str,
    generation: &str,
    idle_gate: &Arc<EnrichmentIdleGate>,
) -> Result<usize, String> {
    refresh_export_queue_filtered(conn, library_id, generation, idle_gate, None)
}

/// Populate/refresh the export queue, optionally filtering to only `needed_ids` reported by Windows
/// and marking any already-covered pending/in-progress rows as completed.
pub fn refresh_export_queue_filtered(
    conn: &Connection,
    library_id: &str,
    generation: &str,
    idle_gate: &Arc<EnrichmentIdleGate>,
    needed_ids: Option<&HashSet<String>>,
) -> Result<usize, String> {
    let Some(permit) = idle_gate.try_acquire_export_permit() else {
        return Ok(0);
    };
    ensure_audio_export_schema(conn)?;

    let mut stmt = conn
        .prepare(
            "SELECT id, file_path FROM tracks
             WHERE is_online != 0 AND file_path IS NOT NULL AND TRIM(file_path) != ''
             ORDER BY id ASC",
        )
        .map_err(|e| e.to_string())?;
    let mut used_ids = HashSet::new();
    let rows: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    let mut active_ids = HashSet::with_capacity(rows.len());
    let now = now_epoch_ms() as i64;
    let mut enqueued = 0usize;
    let mut completed_requeued = 0usize;

    for (raw_id, file_path) in rows {
        if !permit.is_valid() {
            return Ok(enqueued);
        }
        let public_id = super::sanitize_or_hash_token(&raw_id, &mut used_ids);
        active_ids.insert(public_id.clone());
        let existing: Option<(String, String, i64)> = conn
            .query_row(
                "SELECT file_path, status, updated_at_ms FROM rec_audio_export_queue
                 WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                params![library_id, generation, &public_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(needed) = needed_ids {
            if !needed.contains(&public_id) {
                if matches!(existing.as_ref(), Some((_, status, _)) if status == "pending" || status == "in_progress")
                {
                    conn.execute(
                        "UPDATE rec_audio_export_queue
                         SET status = 'completed', updated_at_ms = ?4
                         WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                        params![library_id, generation, &public_id, now],
                    )
                    .map_err(|e| e.to_string())?;
                }
                continue;
            }
        }
        match existing {
            None => {
                conn.execute(
                    "INSERT INTO rec_audio_export_queue
                     (library_id, generation, track_id, file_path, file_rev, total_bytes, acked_offset, status, retry_count, updated_at_ms)
                     VALUES (?1, ?2, ?3, ?4, '', 0, 0, 'pending', 0, ?5)",
                    params![library_id, generation, &public_id, &file_path, now],
                )
                .map_err(|e| e.to_string())?;
                enqueued += 1;
            }
            Some((old_path, _status, _updated_at_ms)) if old_path != file_path => {
                // Path moved/changed: reset transfer cleanly.
                conn.execute(
                    "UPDATE rec_audio_export_queue
                     SET file_path = ?4, file_rev = '', total_bytes = 0, acked_offset = 0,
                         sha256_hex = NULL, status = 'pending', updated_at_ms = ?5
                     WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                    params![library_id, generation, &public_id, &file_path, now],
                )
                .map_err(|e| e.to_string())?;
                enqueued += 1;
            }
            Some((_, ref status, _))
                if status == "completed"
                    && needed_ids.is_some()
                    && completed_requeued < MAX_COMPLETED_REQUEUE_PER_REFRESH =>
            {
                // Bounded re-queue when the Recommendation Engine still reports a previously
                // completed track as missing (capped per refresh round to avoid upload storms).
                conn.execute(
                    "UPDATE rec_audio_export_queue
                     SET file_rev = '', total_bytes = 0, acked_offset = 0,
                         sha256_hex = NULL, status = 'pending', updated_at_ms = ?4
                     WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                    params![library_id, generation, &public_id, now],
                )
                .map_err(|e| e.to_string())?;
                completed_requeued += 1;
                enqueued += 1;
            }
            Some((_, ref status, updated_at_ms))
                if status == "missing"
                    && needed_ids.is_some()
                    && now.saturating_sub(updated_at_ms) >= MISSING_RETRY_COOLDOWN_MS =>
            {
                conn.execute(
                    "UPDATE rec_audio_export_queue
                     SET file_rev = '', total_bytes = 0, acked_offset = 0,
                         sha256_hex = NULL, status = 'pending', updated_at_ms = ?4
                     WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                    params![library_id, generation, &public_id, now],
                )
                .map_err(|e| e.to_string())?;
                enqueued += 1;
            }
            _ => {}
        }
    }

    // Remove tracks no longer present in the online catalogue.
    if permit.is_valid() {
        let mut q_stmt = conn
            .prepare(
                "SELECT track_id FROM rec_audio_export_queue WHERE library_id = ?1 AND generation = ?2",
            )
            .map_err(|e| e.to_string())?;
        let queued: Vec<String> = q_stmt
            .query_map(params![library_id, generation], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        for tid in queued {
            if !active_ids.contains(&tid) {
                conn.execute(
                    "DELETE FROM rec_audio_export_queue
                     WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                    params![library_id, generation, &tid],
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }

    Ok(enqueued)
}

fn next_pending_item(
    conn: &Connection,
    library_id: &str,
    generation: &str,
) -> Result<Option<ExportQueueItem>, String> {
    conn.query_row(
        "SELECT track_id, file_path, file_rev, total_bytes, acked_offset, status, retry_count
         FROM rec_audio_export_queue
         WHERE library_id = ?1 AND generation = ?2 AND status IN ('pending', 'in_progress')
         ORDER BY CASE status WHEN 'in_progress' THEN 0 ELSE 1 END, updated_at_ms ASC, track_id ASC
         LIMIT 1",
        params![library_id, generation],
        |r| {
            Ok(ExportQueueItem {
                track_id: r.get(0)?,
                file_path: r.get(1)?,
                file_rev: r.get(2)?,
                total_bytes: r.get::<_, i64>(3)?.max(0) as u64,
                acked_offset: r.get::<_, i64>(4)?.max(0) as u64,
                status: r.get(5)?,
                retry_count: r.get(6)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// Pace a single read or send of `bytes` against `max_bps` without catch-up bursts.
/// Returns `true` if pacing completed while permit remained valid, `false` if revoked.
async fn pace_without_burst(
    bytes: usize,
    elapsed: Duration,
    max_bps: u64,
    permit: &mut ExportPermit,
) -> bool {
    if bytes == 0 || max_bps == 0 {
        return permit.is_valid();
    }
    let target = Duration::from_secs_f64((bytes as f64) / (max_bps as f64));
    let Some(remaining) = target.checked_sub(elapsed) else {
        return permit.is_valid();
    };
    if remaining.is_zero() {
        return permit.is_valid();
    }
    tokio::select! {
        biased;
        _ = permit.cancelled() => false,
        _ = tokio::time::sleep(remaining) => permit.is_valid(),
    }
}

/// Reconstruct SHA-256 up to `target_offset` using bounded, paced, permit-gated reads.
/// Used only when resuming a partially transferred file after a crash or restart.
async fn reconstruct_hasher_to_offset(
    file: &mut File,
    target_offset: u64,
    chunk_bytes: usize,
    max_bps: u64,
    buf: &mut [u8],
    permit: &mut ExportPermit,
) -> Result<Option<Sha256>, String> {
    let mut hasher = Sha256::new();
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut pos = 0u64;
    while pos < target_offset {
        if !permit.is_valid() {
            return Ok(None);
        }
        let to_read = ((target_offset - pos) as usize).min(chunk_bytes).min(buf.len());
        let read_start = Instant::now();
        let n = file.read(&mut buf[..to_read]).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("File truncated while reconstructing SHA-256".into());
        }
        advise_dontneed(file, pos, n);
        hasher.update(&buf[..n]);
        pos += n as u64;
        if !pace_without_burst(n, read_start.elapsed(), max_bps, permit).await {
            return Ok(None);
        }
    }
    Ok(Some(hasher))
}

#[derive(Debug, PartialEq, Eq)]
pub enum ExportStepOutcome {
    /// No pending items remain.
    IdleEmpty,
    /// One chunk or track advanced cleanly.
    Progressed,
    /// Preempted by playback intent, cooldown, unknown state, or shutdown.
    Preempted,
    /// Windows staging quota full or rate-limited; back off.
    Backoff(String),
}

/// Active in-memory transfer handle kept only while strictly idle.
/// Dropped immediately on preemption so file descriptors are closed as soon as possible.
pub struct ActiveTransfer {
    track_id: String,
    file_rev: String,
    total_bytes: u64,
    file: File,
    hasher: Sha256,
    hashed_offset: u64,
}

fn build_http_client(cert_pem_path: Option<&PathBuf>) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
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

/// Query Windows `/v1/audio/needed` under an idle `ExportPermit` to fetch only uncovered track IDs.
/// Returns `Ok(None)` if preempted by playback intent, or `Err(...)` to fail closed and back off.
pub async fn fetch_needed_track_ids(
    client: &reqwest::Client,
    config: &AudioExportConfig,
    permit: &mut ExportPermit,
) -> Result<Option<HashSet<String>>, String> {
    if !permit.is_valid() {
        return Ok(None);
    }
    let url = format!("{}/v1/audio/needed", config.windows_url);
    let req_fut = client
        .post(&url)
        .bearer_auth(&config.ingest_token)
        .json(&serde_json::json!({
            "library": config.library_id,
            "generation": config.generation,
        }))
        .send();

    let resp = tokio::select! {
        biased;
        _ = permit.cancelled() => return Ok(None),
        res = req_fut => res.map_err(|e| e.to_string())?,
    };

    let status = resp.status();
    let parsed: Value = tokio::select! {
        biased;
        _ = permit.cancelled() => return Ok(None),
        body = resp.json::<Value>() => body.unwrap_or_else(|_| serde_json::json!({})),
    };

    if !permit.is_valid() {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(format!("Audio needed check failed ({status}): {parsed}"));
    }
    let Some(arr) = parsed.get("missing_track_ids").and_then(Value::as_array) else {
        return Err(format!("Audio needed response missing missing_track_ids: {parsed}"));
    };
    let mut out = HashSet::with_capacity(arr.len());
    for item in arr {
        if let Some(s) = item.as_str() {
            if !s.is_empty() {
                out.insert(s.to_string());
            }
        }
    }
    Ok(Some(out))
}

/// Execute one single-chunk bounded export step under a revocable `ExportPermit`.
/// Never prefetches; re-verifies file identity on open, resume, and before finalization.
pub async fn export_one_chunk(
    db: &AppDb,
    idle_gate: &Arc<EnrichmentIdleGate>,
    config: &AudioExportConfig,
    client: &reqwest::Client,
    active: &mut Option<ActiveTransfer>,
    chunk_buf: &mut Vec<u8>,
) -> Result<ExportStepOutcome, String> {
    let Some(mut permit) = idle_gate.try_acquire_export_permit() else {
        *active = None;
        return Ok(ExportStepOutcome::Preempted);
    };

    let item = {
        let conn = db.conn.lock();
        ensure_audio_export_schema(&conn)?;
        next_pending_item(&conn, &config.library_id, &config.generation)?
    };
    let Some(mut item) = item else {
        *active = None;
        return Ok(ExportStepOutcome::IdleEmpty);
    };

    if !permit.is_valid() {
        *active = None;
        return Ok(ExportStepOutcome::Preempted);
    }

    // Open or validate active file handle.
    let needs_open = match active.as_ref() {
        Some(t) => t.track_id != item.track_id || t.file_rev != item.file_rev,
        None => true,
    };

    if needs_open {
        *active = None;
        let path = Path::new(&item.file_path);
        let mut file = match File::open(path) {
            Ok(f) => f,
            Err(err) => {
                let parent_reachable = path
                    .parent()
                    .map(|p| p.as_os_str().is_empty() || p.is_dir())
                    .unwrap_or(false);
                if err.kind() == std::io::ErrorKind::NotFound && parent_reachable {
                    let conn = db.conn.lock();
                    conn.execute(
                        "UPDATE rec_audio_export_queue SET status = 'missing', updated_at_ms = ?4
                         WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                        params![&config.library_id, &config.generation, &item.track_id, now_epoch_ms() as i64],
                    )
                    .map_err(|e| e.to_string())?;
                    return Ok(ExportStepOutcome::Progressed);
                }
                return Ok(ExportStepOutcome::Backoff(format!(
                    "Storage path unavailable during audio export ({err}); deferring without marking missing"
                )));
            }
        };
        advise_random(&file);
        let meta = file.metadata().map_err(|e| e.to_string())?;
        let current_rev = compute_file_rev(&meta);
        let total_bytes = meta.len();

        if total_bytes == 0 {
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE rec_audio_export_queue SET status = 'invalid_empty', updated_at_ms = ?4
                 WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                params![&config.library_id, &config.generation, &item.track_id, now_epoch_ms() as i64],
            )
            .map_err(|e| e.to_string())?;
            return Ok(ExportStepOutcome::Progressed);
        }

        // If file changed on disk since last checkpoint, discard progress and restart at 0.
        if item.file_rev != current_rev || item.total_bytes != total_bytes || item.acked_offset > total_bytes {
            item.file_rev = current_rev.clone();
            item.total_bytes = total_bytes;
            item.acked_offset = 0;
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE rec_audio_export_queue
                 SET file_rev = ?4, total_bytes = ?5, acked_offset = 0, sha256_hex = NULL,
                     status = 'in_progress', updated_at_ms = ?6
                 WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                params![
                    &config.library_id,
                    &config.generation,
                    &item.track_id,
                    &current_rev,
                    total_bytes as i64,
                    now_epoch_ms() as i64
                ],
            )
            .map_err(|e| e.to_string())?;
        }

        if chunk_buf.len() < config.chunk_bytes {
            chunk_buf.resize(config.chunk_bytes, 0);
        }

        let hasher = if item.acked_offset == 0 {
            Sha256::new()
        } else {
            let Some(h) = reconstruct_hasher_to_offset(
                &mut file,
                item.acked_offset,
                config.chunk_bytes,
                config.max_bps,
                chunk_buf,
                &mut permit,
            )
            .await?
            else {
                return Ok(ExportStepOutcome::Preempted);
            };
            h
        };

        *active = Some(ActiveTransfer {
            track_id: item.track_id.clone(),
            file_rev: current_rev,
            total_bytes,
            file,
            hasher,
            hashed_offset: item.acked_offset,
        });
    }

    let transfer = active.as_mut().expect("active transfer initialized");
    // Re-check file identity before reading this chunk.
    let live_meta = transfer.file.metadata().map_err(|e| e.to_string())?;
    let live_rev = compute_file_rev(&live_meta);
    if live_rev != transfer.file_rev || live_meta.len() != transfer.total_bytes {
        *active = None;
        let conn = db.conn.lock();
        conn.execute(
            "UPDATE rec_audio_export_queue
             SET file_rev = '', total_bytes = 0, acked_offset = 0, sha256_hex = NULL,
                 status = 'pending', updated_at_ms = ?4
             WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
            params![&config.library_id, &config.generation, &item.track_id, now_epoch_ms() as i64],
        )
        .map_err(|e| e.to_string())?;
        return Ok(ExportStepOutcome::Progressed);
    }

    // Re-sync hasher if Windows reconciled acked_offset backwards/forwards.
    if transfer.hashed_offset != item.acked_offset {
        if chunk_buf.len() < config.chunk_bytes {
            chunk_buf.resize(config.chunk_bytes, 0);
        }
        let Some(h) = reconstruct_hasher_to_offset(
            &mut transfer.file,
            item.acked_offset,
            config.chunk_bytes,
            config.max_bps,
            chunk_buf,
            &mut permit,
        )
        .await?
        else {
            *active = None;
            return Ok(ExportStepOutcome::Preempted);
        };
        transfer.hasher = h;
        transfer.hashed_offset = item.acked_offset;
    }

    // Atomically re-check permit right before the single bounded disk read.
    if !permit.is_valid() {
        *active = None;
        return Ok(ExportStepOutcome::Preempted);
    }

    if chunk_buf.len() < config.chunk_bytes {
        chunk_buf.resize(config.chunk_bytes, 0);
    }
    let offset = item.acked_offset;
    let remaining_bytes = transfer.total_bytes.saturating_sub(offset);
    let to_read = (remaining_bytes as usize).min(config.chunk_bytes);

    let read_start = Instant::now();
    transfer
        .file
        .seek(SeekFrom::Start(offset))
        .map_err(|e| e.to_string())?;
    let n = transfer
        .file
        .read(&mut chunk_buf[..to_read])
        .map_err(|e| e.to_string())?;
    advise_dontneed(&transfer.file, offset, n);

    if n == 0 && remaining_bytes > 0 {
        *active = None;
        return Err("Unexpected EOF during audio export; will restart".into());
    }

    // Separate read pacing (without catch-up bursts), raced against permit revocation.
    if !pace_without_burst(n, read_start.elapsed(), config.max_bps, &mut permit).await {
        *active = None;
        return Ok(ExportStepOutcome::Preempted);
    }

    let next_offset = offset + (n as u64);
    let is_final = next_offset >= transfer.total_bytes;

    // Re-verify open file identity right before finalizing.
    if is_final {
        let final_meta = transfer.file.metadata().map_err(|e| e.to_string())?;
        if compute_file_rev(&final_meta) != transfer.file_rev || final_meta.len() != transfer.total_bytes {
            *active = None;
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE rec_audio_export_queue
                 SET file_rev = '', total_bytes = 0, acked_offset = 0, sha256_hex = NULL,
                     status = 'pending', updated_at_ms = ?4
                 WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                params![&config.library_id, &config.generation, &item.track_id, now_epoch_ms() as i64],
            )
            .map_err(|e| e.to_string())?;
            return Ok(ExportStepOutcome::Progressed);
        }
    }

    let chunk_slice = &chunk_buf[..n];
    let chunk_sha256 = format!("{:x}", Sha256::digest(chunk_slice));

    // Compute speculative next hasher state; commit only after Windows ACKs.
    let mut next_hasher = transfer.hasher.clone();
    next_hasher.update(chunk_slice);
    let final_sha256 = if is_final {
        Some(format!("{:x}", next_hasher.clone().finalize()))
    } else {
        None
    };

    // Atomically re-check permit right before network dispatch.
    if !permit.is_valid() {
        *active = None;
        return Ok(ExportStepOutcome::Preempted);
    }

    let url = format!("{}/v1/audio/chunks", config.windows_url);
    let file_ext = Path::new(&item.file_path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let send_start = Instant::now();
    let mut req = client
        .post(&url)
        .bearer_auth(&config.ingest_token)
        .header("Content-Type", "application/octet-stream")
        .header("X-Cadence-Library", &config.library_id)
        .header("X-Cadence-Generation", &config.generation)
        .header("X-Cadence-Track-Id", &item.track_id)
        .header("X-Cadence-File-Rev", &transfer.file_rev)
        .header("X-Cadence-File-Ext", &file_ext)
        .header("X-Cadence-Total-Bytes", transfer.total_bytes.to_string())
        .header("X-Cadence-Offset", offset.to_string())
        .header("X-Cadence-Chunk-Sha256", &chunk_sha256)
        .header("X-Cadence-Final", if is_final { "1" } else { "0" });
    if let Some(ref fsha) = final_sha256 {
        req = req.header("X-Cadence-Final-Sha256", fsha);
    }
    let req_fut = req.body(chunk_slice.to_vec()).send();

    let resp = tokio::select! {
        biased;
        _ = permit.cancelled() => {
            *active = None;
            return Ok(ExportStepOutcome::Preempted);
        }
        res = req_fut => res.map_err(|e| e.to_string())?,
    };

    let status = resp.status();
    let parsed: Value = tokio::select! {
        biased;
        _ = permit.cancelled() => {
            *active = None;
            return Ok(ExportStepOutcome::Preempted);
        }
        body = resp.json::<Value>() => body.unwrap_or_else(|_| serde_json::json!({})),
    };

    // Discard stale reply if playback started while awaiting ACK.
    if !permit.is_valid() {
        *active = None;
        return Ok(ExportStepOutcome::Preempted);
    }

    if status.is_success() {
        let acked = parsed
            .get("acked_offset")
            .and_then(Value::as_u64)
            .unwrap_or(next_offset);
        let verified = parsed
            .get("verified")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        if acked == next_offset {
            transfer.hasher = next_hasher;
            transfer.hashed_offset = next_offset;
        } else {
            // Windows already had a higher/different durable cursor; reconcile on next chunk.
            transfer.hashed_offset = u64::MAX;
        }

        let new_status = if is_final && verified {
            "completed"
        } else {
            "in_progress"
        };

        {
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE rec_audio_export_queue
                 SET acked_offset = ?4, sha256_hex = COALESCE(?5, sha256_hex),
                     status = ?6, retry_count = 0, updated_at_ms = ?7
                 WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
                params![
                    &config.library_id,
                    &config.generation,
                    &item.track_id,
                    acked as i64,
                    final_sha256.as_deref(),
                    new_status,
                    now_epoch_ms() as i64
                ],
            )
            .map_err(|e| e.to_string())?;
        }

        if new_status == "completed" {
            *active = None;
        }

        // Separate send pacing (without catch-up bursts).
        if !pace_without_burst(n, send_start.elapsed(), config.max_bps, &mut permit).await {
            *active = None;
            return Ok(ExportStepOutcome::Preempted);
        }
        return Ok(ExportStepOutcome::Progressed);
    }

    if status.as_u16() == 409 {
        // Reconcile expected offset or restart track cleanly.
        let action = parsed.get("action").and_then(Value::as_str).unwrap_or("restart_track");
        let expected_offset = parsed.get("acked_offset").and_then(Value::as_u64).unwrap_or(0);
        let new_offset = if action == "resume_from_offset" && expected_offset <= transfer.total_bytes {
            expected_offset
        } else {
            0
        };
        *active = None;
        let conn = db.conn.lock();
        conn.execute(
            "UPDATE rec_audio_export_queue
             SET acked_offset = ?4, status = 'in_progress', retry_count = retry_count + 1, updated_at_ms = ?5
             WHERE library_id = ?1 AND generation = ?2 AND track_id = ?3",
            params![
                &config.library_id,
                &config.generation,
                &item.track_id,
                new_offset as i64,
                now_epoch_ms() as i64
            ],
        )
        .map_err(|e| e.to_string())?;
        return Ok(ExportStepOutcome::Progressed);
    }

    if status.as_u16() == 507 || status.as_u16() == 429 {
        *active = None;
        return Ok(ExportStepOutcome::Backoff(format!(
            "Windows staging backpressure ({status}): {parsed}"
        )));
    }

    *active = None;
    Err(format!("Audio chunk export failed ({status}): {parsed}"))
}

fn wait_backoff_until_shutdown(gate: &EnrichmentIdleGate, duration: Duration) {
    let deadline = Instant::now() + duration;
    while !gate.is_shutdown() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        gate.wait_curate(remaining);
    }
}

/// Independently disableable Phase 5 background audio export worker.
pub struct AudioExportWorker {
    handle: Option<JoinHandle<()>>,
    idle_gate: Arc<EnrichmentIdleGate>,
    chunks_exported: Arc<AtomicU64>,
}

impl AudioExportWorker {
    pub fn start(
        db: AppDb,
        idle_gate: Arc<EnrichmentIdleGate>,
        config: AudioExportConfig,
    ) -> Result<Self, String> {
        let client = build_http_client(config.cert_pem_path.as_ref())?;
        let gate_clone = Arc::clone(&idle_gate);
        let chunks_exported = Arc::new(AtomicU64::new(0));
        let exported_clone = Arc::clone(&chunks_exported);

        let handle = thread::Builder::new()
            .name("cadence-audio-export".into())
            .spawn(move || {
                configure_background_thread();
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                let mut active: Option<ActiveTransfer> = None;
                let mut chunk_buf = vec![0u8; config.chunk_bytes];
                let mut backoff_secs = 15u64;
                let mut last_queue_refresh = Instant::now() - Duration::from_secs(600);
                eprintln!(
                    "[audio-export] worker started (max_bps={}, chunk={}B, target={})",
                    config.max_bps, config.chunk_bytes, config.windows_url
                );

                while !gate_clone.is_shutdown() {
                    if !gate_clone.is_audio_export_eligible() {
                        active = None;
                        gate_clone.wait_curate(Duration::from_secs(5));
                        continue;
                    }

                    if last_queue_refresh.elapsed() >= Duration::from_secs(120) {
                        let Some(mut permit) = gate_clone.try_acquire_export_permit() else {
                            active = None;
                            gate_clone.wait_curate(Duration::from_secs(5));
                            continue;
                        };
                        match rt.block_on(fetch_needed_track_ids(&client, &config, &mut permit)) {
                            Ok(Some(needed)) => {
                                let refresh_res = {
                                    let conn = db.conn.lock();
                                    refresh_export_queue_filtered(
                                        &conn,
                                        &config.library_id,
                                        &config.generation,
                                        &gate_clone,
                                        Some(&needed),
                                    )
                                };
                                match refresh_res {
                                    Ok(_) => {
                                        last_queue_refresh = Instant::now();
                                    }
                                    Err(err) => {
                                        let wait_secs = backoff_secs;
                                        backoff_secs = (backoff_secs * 2).min(300);
                                        eprintln!("[audio-export] queue refresh failed (retry in {wait_secs}s): {err}");
                                        wait_backoff_until_shutdown(&gate_clone, Duration::from_secs(wait_secs));
                                        continue;
                                    }
                                }
                            }
                            Ok(None) => {
                                active = None;
                                gate_clone.wait_curate(Duration::from_secs(5));
                                continue;
                            }
                            Err(err) => {
                                let wait_secs = backoff_secs;
                                backoff_secs = (backoff_secs * 2).min(300);
                                eprintln!("[audio-export] coverage check deferred (retry in {wait_secs}s): {err}");
                                wait_backoff_until_shutdown(&gate_clone, Duration::from_secs(wait_secs));
                                continue;
                            }
                        }
                    }

                    match rt.block_on(export_one_chunk(
                        &db,
                        &gate_clone,
                        &config,
                        &client,
                        &mut active,
                        &mut chunk_buf,
                    )) {
                        Ok(ExportStepOutcome::Progressed) => {
                            exported_clone.fetch_add(1, Ordering::Relaxed);
                            backoff_secs = 15;
                        }
                        Ok(ExportStepOutcome::IdleEmpty) => {
                            backoff_secs = 15;
                            gate_clone.wait_curate(Duration::from_secs(60));
                        }
                        Ok(ExportStepOutcome::Preempted) => {
                            active = None;
                            gate_clone.wait_curate(Duration::from_secs(5));
                        }
                        Ok(ExportStepOutcome::Backoff(msg)) => {
                            let wait_secs = backoff_secs;
                            backoff_secs = (backoff_secs * 2).min(300);
                            eprintln!("[audio-export] {msg} (retry in {wait_secs}s)");
                            wait_backoff_until_shutdown(&gate_clone, Duration::from_secs(wait_secs));
                        }
                        Err(err) => {
                            let wait_secs = backoff_secs;
                            backoff_secs = (backoff_secs * 2).min(300);
                            eprintln!("[audio-export] deferred (retry in {wait_secs}s): {err}");
                            wait_backoff_until_shutdown(&gate_clone, Duration::from_secs(wait_secs));
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        Ok(Self {
            handle: Some(handle),
            idle_gate,
            chunks_exported,
        })
    }

    pub fn chunks_exported(&self) -> u64 {
        self.chunks_exported.load(Ordering::Relaxed)
    }
}

impl Drop for AudioExportWorker {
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

    fn test_db_with_track(track_id: &str, file_path: &Path) -> AppDb {
        let dir = std::env::temp_dir().join(format!("cadence_audio_export_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.db");
        let db = AppDb::open_dedicated(&db_path).unwrap();
        {
            let conn = db.conn.lock();
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS tracks (
                    id TEXT PRIMARY KEY,
                    file_path TEXT,
                    is_online INTEGER DEFAULT 1
                );",
            )
            .unwrap();
            conn.execute(
                "INSERT OR REPLACE INTO tracks(id, file_path, is_online) VALUES (?1, ?2, 1)",
                params![track_id, file_path.to_string_lossy().to_string()],
            )
            .unwrap();
        }
        db
    }

    #[test]
    fn fail_closed_on_unknown_startup_and_active_or_cooldown_states() {
        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        // Unknown startup state must fail closed.
        assert!(!gate.is_audio_export_eligible());
        assert!(gate.try_acquire_export_permit().is_none());

        // Confirmed idle: eligible.
        gate.confirm_transport_idle();
        assert!(gate.is_audio_export_eligible());
        let permit = gate.try_acquire_export_permit().expect("permit when idle");
        assert!(permit.is_valid());

        // Playback intent immediately revokes existing permit.
        gate.set_transport_active(true);
        assert!(!permit.is_valid());
        assert!(!gate.is_audio_export_eligible());
        assert!(gate.try_acquire_export_permit().is_none());

        // Stopping enters 30s cooldown: still ineligible.
        gate.set_transport_active(false);
        assert!(!gate.is_audio_export_eligible());
        assert!(gate.try_acquire_export_permit().is_none());

        // After cooldown elapses: eligible again with new generation.
        gate.set_cooldown_ms(0);
        assert!(gate.is_audio_export_eligible());
        let permit2 = gate.try_acquire_export_permit().expect("permit after cooldown");
        assert!(permit2.generation() > permit.generation());
    }

    #[test]
    fn permit_cancellation_is_level_triggered_with_no_missed_wakeup() {
        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        gate.confirm_transport_idle();
        let mut permit = gate.try_acquire_export_permit().unwrap();
        // Revoke BEFORE awaiting cancelled() — level-triggered watch must resolve immediately.
        gate.set_transport_active(true);
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(100), permit.cancelled())
                .await
                .expect("revoked permit must resolve immediately without missed wakeup");
        });
    }

    #[test]
    fn refresh_queue_and_mutation_detection_respect_idle_gate() {
        let dir = std::env::temp_dir().join(format!("cadence_audio_mut_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("song.flac");
        std::fs::write(&audio, b"initial-audio-bytes-0123456789").unwrap();
        let db = test_db_with_track("trk-1", &audio);
        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));

        // Unknown startup state: queue refresh does nothing.
        {
            let conn = db.conn.lock();
            assert_eq!(refresh_export_queue(&conn, "lib1", "gen1", &gate).unwrap(), 0);
        }

        // Confirmed idle: track is enqueued.
        gate.confirm_transport_idle();
        {
            let conn = db.conn.lock();
            assert_eq!(refresh_export_queue(&conn, "lib1", "gen1", &gate).unwrap(), 1);
            let item = next_pending_item(&conn, "lib1", "gen1").unwrap().unwrap();
            assert_eq!(item.track_id, "trk-1");
            assert_eq!(item.acked_offset, 0);
        }

        // Modifying the file changes compute_file_rev.
        let rev1 = compute_file_rev(&std::fs::metadata(&audio).unwrap());
        std::fs::write(&audio, b"mutated-audio-bytes-different-length-9876543210").unwrap();
        let rev2 = compute_file_rev(&std::fs::metadata(&audio).unwrap());
        assert_ne!(rev1, rev2);
    }

    #[test]
    fn refresh_export_queue_filtered_skips_covered_and_completes_existing_pending() {
        let dir = std::env::temp_dir().join(format!("cadence_audio_filter_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let audio1 = dir.join("covered.flac");
        let audio2 = dir.join("missing.flac");
        std::fs::write(&audio1, b"covered-audio").unwrap();
        std::fs::write(&audio2, b"missing-audio").unwrap();

        let db = test_db_with_track("trk-covered", &audio1);
        {
            let conn = db.conn.lock();
            conn.execute(
                "INSERT OR REPLACE INTO tracks(id, file_path, is_online) VALUES (?1, ?2, 1)",
                params!["trk-missing", audio2.to_string_lossy().to_string()],
            )
            .unwrap();
        }
        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        gate.confirm_transport_idle();

        // Initially enqueue both without filter.
        {
            let conn = db.conn.lock();
            assert_eq!(refresh_export_queue(&conn, "lib1", "gen1", &gate).unwrap(), 2);
        }

        // Now apply Windows filter reporting only trk-missing as needed.
        let mut needed = HashSet::new();
        needed.insert("trk-missing".to_string());
        {
            let conn = db.conn.lock();
            assert_eq!(
                refresh_export_queue_filtered(&conn, "lib1", "gen1", &gate, Some(&needed)).unwrap(),
                0
            );
            let covered_status: String = conn
                .query_row(
                    "SELECT status FROM rec_audio_export_queue WHERE track_id = 'trk-covered'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(covered_status, "completed");

            let next = next_pending_item(&conn, "lib1", "gen1").unwrap().unwrap();
            assert_eq!(next.track_id, "trk-missing");
        }
    }

    #[test]
    fn wait_backoff_ignores_spurious_wake_curate() {
        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        let waker_gate = Arc::clone(&gate);
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let waker_done = Arc::clone(&done);
        let waker = thread::spawn(move || {
            while !waker_done.load(Ordering::Acquire) {
                waker_gate.wake_curate();
                thread::sleep(Duration::from_millis(10));
            }
        });

        let start = Instant::now();
        wait_backoff_until_shutdown(&gate, Duration::from_millis(120));
        let elapsed = start.elapsed();

        done.store(true, Ordering::Release);
        waker.join().unwrap();

        assert!(
            elapsed >= Duration::from_millis(100),
            "backoff returned early on wake_curate: elapsed={elapsed:?}"
        );
    }

    #[test]
    fn wait_backoff_exits_promptly_on_shutdown() {
        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        let stopper_gate = Arc::clone(&gate);
        let stopper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            stopper_gate.shutdown();
        });

        let start = Instant::now();
        wait_backoff_until_shutdown(&gate, Duration::from_secs(5));
        let elapsed = start.elapsed();

        stopper.join().unwrap();

        assert!(
            elapsed < Duration::from_millis(500),
            "backoff did not exit promptly on shutdown: elapsed={elapsed:?}"
        );
    }

    #[test]
    fn refresh_requeues_completed_tracks_with_per_refresh_cap() {
        let dir = std::env::temp_dir().join(format!("cadence_audio_cap_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.db");
        let db = AppDb::open_dedicated(&db_path).unwrap();
        let total = MAX_COMPLETED_REQUEUE_PER_REFRESH + 8;
        let mut needed = HashSet::new();
        {
            let conn = db.conn.lock();
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS tracks (
                    id TEXT PRIMARY KEY,
                    file_path TEXT,
                    is_online INTEGER DEFAULT 1
                );",
            )
            .unwrap();
            ensure_audio_export_schema(&conn).unwrap();
            let now = now_epoch_ms() as i64;
            for i in 0..total {
                let tid = format!("trk-{i:03}");
                let fp = dir.join(format!("{tid}.wav")).to_string_lossy().to_string();
                conn.execute(
                    "INSERT INTO tracks(id, file_path, is_online) VALUES (?1, ?2, 1)",
                    params![&tid, &fp],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO rec_audio_export_queue
                     (library_id, generation, track_id, file_path, file_rev, total_bytes, acked_offset, sha256_hex, status, retry_count, updated_at_ms)
                     VALUES ('lib1', 'gen1', ?1, ?2, 'rev1', 100, 100, 'abc', 'completed', 0, ?3)",
                    params![&tid, &fp, now],
                )
                .unwrap();
                needed.insert(tid);
            }
        }
        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        gate.confirm_transport_idle();
        let conn = db.conn.lock();
        let enqueued =
            refresh_export_queue_filtered(&conn, "lib1", "gen1", &gate, Some(&needed)).unwrap();
        assert_eq!(enqueued, MAX_COMPLETED_REQUEUE_PER_REFRESH);
        let pending_count: usize = conn
            .query_row(
                "SELECT COUNT(*) FROM rec_audio_export_queue WHERE status = 'pending'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let completed_count: usize = conn
            .query_row(
                "SELECT COUNT(*) FROM rec_audio_export_queue WHERE status = 'completed'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(pending_count, MAX_COMPLETED_REQUEUE_PER_REFRESH);
        assert_eq!(completed_count, total - MAX_COMPLETED_REQUEUE_PER_REFRESH);
    }

    #[test]
    fn refresh_requeues_missing_tracks_only_after_cooldown() {
        let dir = std::env::temp_dir().join(format!("cadence_audio_miss_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let fp_recent = dir.join("recent.wav");
        let fp_old = dir.join("old.wav");
        let db = test_db_with_track("trk-recent", &fp_recent);
        let mut needed = HashSet::new();
        needed.insert("trk-recent".to_string());
        needed.insert("trk-old".to_string());
        let now = now_epoch_ms() as i64;
        {
            let conn = db.conn.lock();
            ensure_audio_export_schema(&conn).unwrap();
            conn.execute(
                "INSERT INTO tracks(id, file_path, is_online) VALUES (?1, ?2, 1)",
                params!["trk-old", fp_old.to_string_lossy().to_string()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO rec_audio_export_queue
                 (library_id, generation, track_id, file_path, file_rev, total_bytes, acked_offset, status, retry_count, updated_at_ms)
                 VALUES ('lib1', 'gen1', 'trk-recent', ?1, '', 0, 0, 'missing', 0, ?2)",
                params![fp_recent.to_string_lossy().to_string(), now],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO rec_audio_export_queue
                 (library_id, generation, track_id, file_path, file_rev, total_bytes, acked_offset, status, retry_count, updated_at_ms)
                 VALUES ('lib1', 'gen1', 'trk-old', ?1, '', 0, 0, 'missing', 0, ?2)",
                params![
                    fp_old.to_string_lossy().to_string(),
                    now - MISSING_RETRY_COOLDOWN_MS - 1_000
                ],
            )
            .unwrap();
        }
        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        gate.confirm_transport_idle();
        let conn = db.conn.lock();
        let enqueued =
            refresh_export_queue_filtered(&conn, "lib1", "gen1", &gate, Some(&needed)).unwrap();
        assert_eq!(enqueued, 1);
        let recent_status: String = conn
            .query_row(
                "SELECT status FROM rec_audio_export_queue WHERE track_id = 'trk-recent'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let old_status: String = conn
            .query_row(
                "SELECT status FROM rec_audio_export_queue WHERE track_id = 'trk-old'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(recent_status, "missing");
        assert_eq!(old_status, "pending");
    }

    #[test]
    fn export_one_chunk_marks_missing_only_when_parent_dir_exists() {
        let dir = std::env::temp_dir().join(format!("cadence_audio_open_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let existing_parent_missing_file = dir.join("deleted.wav");
        let missing_parent_file = dir.join("unmounted_share").join("song.wav");

        let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
        gate.confirm_transport_idle();
        let cfg = AudioExportConfig {
            windows_url: "http://127.0.0.1:9".into(),
            ingest_token: "tok".into(),
            cert_pem_path: None,
            library_id: "lib1".into(),
            generation: "gen1".into(),
            chunk_bytes: 16 * 1024,
            max_bps: 1024 * 1024,
        };
        let client = build_http_client(None).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        // Case (a): parent directory exists, file does not -> marks 'missing', returns Progressed
        let db_a = test_db_with_track("trk-a", &existing_parent_missing_file);
        {
            let conn = db_a.conn.lock();
            refresh_export_queue(&conn, "lib1", "gen1", &gate).unwrap();
        }
        let mut active_a = None;
        let mut buf_a = vec![0u8; cfg.chunk_bytes];
        let out_a = rt
            .block_on(export_one_chunk(
                &db_a,
                &gate,
                &cfg,
                &client,
                &mut active_a,
                &mut buf_a,
            ))
            .unwrap();
        assert_eq!(out_a, ExportStepOutcome::Progressed);
        let status_a: String = db_a
            .conn
            .lock()
            .query_row(
                "SELECT status FROM rec_audio_export_queue WHERE track_id = 'trk-a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status_a, "missing");

        // Case (b): parent directory does not exist -> returns Backoff, stays 'pending'
        let db_b = test_db_with_track("trk-b", &missing_parent_file);
        {
            let conn = db_b.conn.lock();
            refresh_export_queue(&conn, "lib1", "gen1", &gate).unwrap();
        }
        let mut active_b = None;
        let mut buf_b = vec![0u8; cfg.chunk_bytes];
        let out_b = rt
            .block_on(export_one_chunk(
                &db_b,
                &gate,
                &cfg,
                &client,
                &mut active_b,
                &mut buf_b,
            ))
            .unwrap();
        assert!(matches!(out_b, ExportStepOutcome::Backoff(_)));
        let status_b: String = db_b
            .conn
            .lock()
            .query_row(
                "SELECT status FROM rec_audio_export_queue WHERE track_id = 'trk-b'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status_b, "pending");
    }
}
