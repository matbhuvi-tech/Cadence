pub mod artwork_worker;
mod decisions;
pub mod forensics;
pub mod gate;
mod grounded;
pub mod image_store;
pub mod matcher;
pub mod providers;
pub mod schema;
mod schedule;
mod flow;
mod outcomes;
mod field_research;
mod lifecycle;
mod qwen;
mod discovery;
mod wikimedia;
mod listening;
mod reconciliation;
mod soundtrack;
pub mod worker;

#[cfg(test)]
mod tests;

use crate::db::AppDb;
use image_store::ImageStore;
use rusqlite::{params, OptionalExtension};
use schema::{
    accept_album_proposal, apply_user_overlay, build_enrichment_support_audit,
    compute_enrichment_status, enqueue_duplicate_hash_folder_enrichment, enqueue_rerun,
    enqueue_rerun_all, enqueue_rerun_with_options, get_enrichment_album_detail,
    get_enrichment_config, list_enrichment_albums, list_enrichment_artist_portraits,
    lock_album_file_tags, revert_album_to_file_tags, seed_pending_albums_and_artwork,
    set_acoustid_api_key, set_enrichment_config, strip_core_release_prefix,
    unlock_album_for_enrichment, UserTrackOverlayEdit,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use worker::EnrichmentIdleGate;

// One bounded read window per runtime. The database mutex is always acquired first.
struct ReviewWindow {
    version: (i64, i64),
    token: String,
    start: i64,
    rows: Vec<Value>,
    last: bool,
}

fn review_version(conn: &rusqlite::Connection) -> rusqlite::Result<(i64, i64)> {
    // Local writes change total_changes. Other connections advance data_version.
    conn.query_row("SELECT total_changes(), data_version FROM pragma_data_version", [],
        |row| Ok((row.get(0)?, row.get(1)?)))
}

pub fn handle_enrichment_request(
    db: &AppDb,
    gate: &Arc<EnrichmentIdleGate>,
    op: &str,
    req: &Value,
    track_db_ids: &HashMap<String, String>,
) -> (Value, bool) {
    let fail = |code: &str, msg: String| -> (Value, bool) {
        (
            json!({ "ok": false, "error": { "code": code, "message": msg } }),
            false,
        )
    };

    match op {
        "enrichment.flow" => {
            let busy = || (json!({"ok":true,"data":null}),false);
            if !gate.provider_transport_eligible() { return busy(); }
            let conn = db.conn.lock();
            if !gate.provider_transport_eligible() { return busy(); }
            match flow::snapshot(&conn, schema::epoch_secs()) {
                Ok(data) if gate.provider_transport_eligible() => (json!({"ok":true,"data":data}),false),
                Ok(_) => busy(),
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        "enrichment.status" => {
            let conn = db.conn.lock();
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }
            let (rt_state, cooldown_secs) = gate.runtime_state();
            let current = gate.current_album();
            let gates = gate.provider_gates_snapshot();
            match compute_enrichment_status(
                &conn,
                rt_state,
                cooldown_secs,
                current.as_ref().map(|(id, _)| id.clone()),
                current.map(|(_, title)| title),
                gates,
            ) {
                Ok(mut status) => {
                    status.seed_error = gate.seed_error.lock().unwrap().clone();
                    (json!({ "ok": true, "data": status }), false)
                },
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        "enrichment.audit" => {
            let include_scheduler = req.get("includeScheduler").and_then(Value::as_bool).unwrap_or(false);
            if !gate.is_transport_storage_idle() || (include_scheduler && !gate.provider_transport_eligible()) {
                return fail("transport_busy", "Enrichment audit requires idle transport and cooldown".into());
            }
            let conn = db.conn.lock();
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }
            match build_enrichment_support_audit(&conn) {
                Ok(audit) => {
                    let mut data = json!(audit);
                    if include_scheduler {
                        if !gate.provider_transport_eligible() { return fail("transport_busy", "Scheduler audit requires idle transport and cooldown".into()); }
                        match schedule::scheduler_audit(&conn, schema::epoch_secs()) {
                            Ok(mut scheduler) => { scheduler["providerGates"] = json!(gate.provider_gates_snapshot()); data["scheduler"] = scheduler; }
                            Err(e) => return fail("invalid_payload", e.to_string()),
                        }
                    }
                    (json!({ "ok": true, "data": data }), false)
                },
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        "enrichment.control" => {
            let action = req
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let route_opt = req.get("route").and_then(Value::as_str);
            if action.starts_with("rerun_") && !gate.is_transport_storage_idle() {
                return fail("transport_busy", "Enrichment rerun requires idle transport and cooldown".into());
            }
            let mut conn = db.conn.lock();
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }
            match action {
                "pause" => {
                    if let Err(e) = set_enrichment_config(&conn, None, Some(true)) {
                        return fail("invalid_payload", e.to_string());
                    }
                    if let Ok((enabled, paused, _)) = get_enrichment_config(&conn) {
                        gate.sync_config(enabled, paused);
                    }
                }
                "resume" => {
                    if let Err(e) = set_enrichment_config(&conn, None, Some(false)) {
                        return fail("invalid_payload", e.to_string());
                    }
                    if let Ok((enabled, paused, _)) = get_enrichment_config(&conn) {
                        gate.sync_config(enabled, paused);
                    }
                }
                "set_enabled" => {
                    let enabled = req.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                    if let Err(e) = set_enrichment_config(&conn, Some(enabled), None) {
                        return fail("invalid_payload", e.to_string());
                    }
                    if let Ok((en, paused, _)) = get_enrichment_config(&conn) {
                        gate.sync_config(en, paused);
                    }
                }
                "set_acoustid_key" => {
                    let key_opt = match req.get("acoustidApiKey") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(s)) => Some(s.as_str()),
                        _ => {
                            return fail(
                                "invalid_payload",
                                "acoustidApiKey must be a string or null".into(),
                            )
                        }
                    };
                    if let Err(e) = set_acoustid_api_key(&conn, key_opt) {
                        return fail("invalid_payload", e.to_string());
                    }
                    gate.wake();
                }
                "rerun_root" => {
                    let Some(fid) = req.get("folderId").and_then(Value::as_str) else {
                        return fail("invalid_payload", "Missing folderId".into());
                    };
                    let res = match route_opt {
                        Some(route) => enqueue_rerun_with_options(&mut conn, None, Some(fid), false, route),
                        None => enqueue_rerun(&mut conn, None, Some(fid), false),
                    };
                    if let Err(e) = res {
                        return fail("invalid_payload", e.to_string());
                    }
                    gate.wake();
                }
                "rerun_album" => {
                    let Some(rid) = req.get("releaseId").and_then(Value::as_str) else {
                        return fail("invalid_payload", "Missing releaseId".into());
                    };
                    let res = match route_opt {
                        Some(route) => enqueue_rerun_with_options(&mut conn, Some(rid), None, false, route),
                        None => enqueue_rerun(&mut conn, Some(rid), None, false),
                    };
                    if let Err(e) = res {
                        return fail("invalid_payload", e.to_string());
                    }
                    gate.wake();
                }
                "rerun_missing" => {
                    if let Err(error) = seed_pending_albums_and_artwork(&conn) {
                        return fail("enrichment_seed_failed", error.to_string());
                    }
                    let res = match route_opt {
                        Some(route) => enqueue_rerun_with_options(&mut conn, None, None, true, route),
                        None => enqueue_rerun(&mut conn, None, None, true),
                    };
                    if let Err(e) = res {
                        return fail("invalid_payload", e.to_string());
                    }
                    gate.wake();
                }
                "rerun_duplicates" => {
                    if let Err(error) = seed_pending_albums_and_artwork(&conn) {
                        return fail("enrichment_seed_failed", error.to_string());
                    }
                    let only_missing = req
                        .get("onlyMissing")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if let Err(e) = enqueue_duplicate_hash_folder_enrichment(&mut conn, true, only_missing) {
                        return fail("invalid_payload", e.to_string());
                    }
                    gate.wake();
                }
                "rerun_all" => {
                    if let Err(error) = seed_pending_albums_and_artwork(&conn) {
                        return fail("enrichment_seed_failed", error.to_string());
                    }
                    let only_dups = req
                        .get("onlyDuplicates")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if let Err(e) =
                        enqueue_rerun_all(&mut conn, only_dups, route_opt.unwrap_or("auto"))
                    {
                        return fail("invalid_payload", e.to_string());
                    }
                    gate.wake();
                }
                _ => return fail("invalid_payload", "Unsupported enrichment.control action".into()),
            }

            let (rt_state, cooldown_secs) = gate.runtime_state();
            let current = gate.current_album();
            let gates = gate.provider_gates_snapshot();
            match compute_enrichment_status(
                &conn,
                rt_state,
                cooldown_secs,
                current.as_ref().map(|(id, _)| id.clone()),
                current.map(|(_, title)| title),
                gates,
            ) {
                Ok(status) => {
                    crate::diag_log!(
                        crate::diagnostics::DiagCategory::Enrichment,
                        0,
                        0,
                        0,
                        "enrichment_control",
                        "action={} state={} pending={} art_pending={}",
                        action,
                        status.state,
                        status.pending_albums,
                        status.artwork_pending_items
                    );
                    gate.push_event("enrichment.updated", json!({ "action": action }));
                    (json!({ "ok": true, "data": status }), false)
                }
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        "enrichment.review.list" => {
            // Check before acquiring the database mutex, and again after a contended lock.
            if !gate.is_transport_storage_idle() {
                return fail("transport_busy", "Enrichment review requires idle transport and cooldown".into());
            }
            let (Some(offset), Some(limit)) = (req.get("offset").and_then(Value::as_i64), req.get("limit").and_then(Value::as_u64)) else {
                return fail("invalid_payload", "Expected non-negative offset and positive limit".into());
            };
            if offset < 0 || limit == 0 {
                return fail("invalid_payload", "Expected non-negative offset and positive limit".into());
            }
            let limit = limit.min(200);
            let conn = db.conn.lock();
            if !gate.is_transport_storage_idle() {
                return fail("transport_busy", "Enrichment review requires idle transport and cooldown".into());
            }
            let mut cache = gate.review_window.lock().unwrap_or_else(|e| e.into_inner());
            let Ok(version) = review_version(&conn) else {
                return fail("not_ready", "Review version unavailable".into());
            };
            let current = cache.as_ref().filter(|w| w.version == version);
            if let Some(expected) = req.get("snapshotId") {
                if !current.is_some_and(|w| Some(w.token.as_str()) == expected.as_str()) {
                    return fail("not_ready", "Review changed. Reload from the first page.".into());
                }
            }
            const WINDOW: u64 = 2000;
            if !current.is_some_and(|w| offset >= w.start &&
                (w.last || offset - w.start <= (WINDOW - limit) as i64)) {
                let token = current.map(|w| w.token.clone())
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let rows = match schema::list_enrichment_review_items(&conn, WINDOW, offset) {
                    Ok(rows) => rows,
                    Err(e) => return fail("invalid_payload", e.to_string()),
                };
                if !gate.is_transport_storage_idle() {
                    return fail("transport_busy", "Review deferred during playback".into());
                }
                if review_version(&conn).ok() != Some(version) {
                    return fail("not_ready", "Review changed during read".into());
                }
                *cache = Some(ReviewWindow { version, token, start: offset,
                    last: rows.len() <= WINDOW as usize, rows });
            }
            let window = cache.as_ref().expect("review window initialized");
            let start = ((offset - window.start) as usize).min(window.rows.len());
            let end = (start + limit as usize).min(window.rows.len());
            let next_offset = (end < window.rows.len()).then(|| offset + limit as i64);
            (json!({ "ok": true, "data": { "items": &window.rows[start..end],
                "snapshotId": window.token, "nextOffset": next_offset } }), false)
        }
        "enrichment.albums.list" => {
            let status_filter = req.get("status").and_then(Value::as_str);
            let folder_id = req.get("folderId").and_then(Value::as_str);
            let limit = req
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(200)
                .clamp(1, 2000) as usize;
            let offset = req.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let conn = db.conn.lock();
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }
            match list_enrichment_albums(&conn, status_filter, folder_id, limit, offset) {
                Ok(albums) => (json!({ "ok": true, "data": { "albums": albums } }), false),
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        "enrichment.artists.list" => {
            let conn = db.conn.lock();
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }
            match list_enrichment_artist_portraits(&conn) {
                Ok(artists) => (json!({ "ok": true, "data": { "artists": artists } }), false),
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        "enrichment.album.detail" => {
            let Some(rid) = req.get("releaseId").and_then(Value::as_str) else {
                return fail("invalid_payload", "Missing releaseId".into());
            };
            let conn = db.conn.lock();
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }
            match get_enrichment_album_detail(&conn, rid) {
                Ok(Some(detail)) => {
                    let mut detail_json = match serde_json::to_value(detail) {
                        Ok(v) => v,
                        Err(e) => return fail("invalid_payload", e.to_string()),
                    };
                    if let Err(e) = decisions::decorate(&conn, rid, &mut detail_json) {
                        return fail("invalid_payload", e);
                    }
                    (json!({ "ok": true, "data": detail_json }), false)
                }
                Ok(None) => fail("not_found", "Release not found".into()),
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        "enrichment.decisions.save" => {
            if !gate.is_transport_storage_idle() {
                return fail("transport_busy", "Saving decisions requires idle transport and cooldown".into());
            }
            let Some(raw_rid) = req.get("releaseId").and_then(Value::as_str) else {
                return fail("invalid_payload", "Missing releaseId".into());
            };
            let rid = strip_core_release_prefix(raw_rid).to_string();
            let mut conn = db.conn.lock();
            if !gate.is_transport_storage_idle() {
                return fail("transport_busy", "Saving decisions requires idle transport and cooldown".into());
            }
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }
            if let Err(e) = decisions::save(&mut conn, &rid, req, track_db_ids) {
                return fail("invalid_payload", e);
            }
            gate.push_event(
                "enrichment.updated",
                json!({ "releaseId": rid, "action": "decisions_save" }),
            );
            match get_enrichment_album_detail(&conn, &rid) {
                Ok(Some(detail)) => {
                    let mut detail_json = match serde_json::to_value(detail) {
                        Ok(v) => v,
                        Err(e) => return fail("invalid_payload", e.to_string()),
                    };
                    if let Err(e) = decisions::decorate(&conn, &rid, &mut detail_json) {
                        return fail("invalid_payload", e);
                    }
                    (json!({ "ok": true, "data": detail_json }), true)
                }
                Ok(None) => fail("not_found", "Release not found".into()),
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        "enrichment.decisions.undo" => {
            if !gate.is_transport_storage_idle() {
                return fail("transport_busy", "Undoing decisions requires idle transport and cooldown".into());
            }
            let Some(raw_rid) = req.get("releaseId").and_then(Value::as_str) else {
                return fail("invalid_payload", "Missing releaseId".into());
            };
            let rid = strip_core_release_prefix(raw_rid).to_string();
            let mut conn = db.conn.lock();
            if !gate.is_transport_storage_idle() {
                return fail("transport_busy", "Undoing decisions requires idle transport and cooldown".into());
            }
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }
            let decision_id = match decisions::undo(&mut conn, &rid, req) {
                Ok(id) => id,
                Err(e) => return fail("invalid_payload", e),
            };
            gate.push_event(
                "enrichment.updated",
                json!({ "releaseId": rid, "action": "decisions_undo", "decisionId": decision_id }),
            );
            match get_enrichment_album_detail(&conn, &rid) {
                Ok(Some(detail)) => {
                    let mut detail_json = match serde_json::to_value(detail) {
                        Ok(v) => v,
                        Err(e) => return fail("invalid_payload", e.to_string()),
                    };
                    if let Err(e) = decisions::decorate(&conn, &rid, &mut detail_json) {
                        return fail("invalid_payload", e);
                    }
                    (json!({ "ok": true, "data": detail_json }), true)
                }
                Ok(None) => fail("not_found", "Release not found".into()),
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        "enrichment.restore.preview" => {
            if !gate.is_transport_storage_idle() {
                return fail("transport_busy", "Restore preview requires idle transport and cooldown".into());
            }
            let Some(raw_rid) = req.get("releaseId").and_then(Value::as_str) else {
                return fail("invalid_payload", "Missing releaseId".into());
            };
            let rid = strip_core_release_prefix(raw_rid).to_string();
            let conn = db.conn.lock();
            if !gate.is_transport_storage_idle() {
                return fail("transport_busy", "Restore preview requires idle transport and cooldown".into());
            }
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }
            match decisions::restore_preview(&conn, &rid, req, track_db_ids) {
                Ok(preview) => (json!({ "ok": true, "data": preview }), false),
                Err(e) => fail("invalid_payload", e),
            }
        }
        "enrichment.album.action" => {
            let Some(raw_rid) = req.get("releaseId").and_then(Value::as_str) else {
                return fail("invalid_payload", "Missing releaseId".into());
            };
            let Some(action) = req.get("action").and_then(Value::as_str) else {
                return fail("invalid_payload", "Missing action".into());
            };
            let rid = strip_core_release_prefix(raw_rid).to_string();
            let mut conn = db.conn.lock();
            if let Err(e) = schema::ensure_schema(&conn) {
                return fail("invalid_payload", e.to_string());
            }

            let res: Result<(), String> = match action {
                "save_overlay" => {
                    let fields = req
                        .get("fields")
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    let raw_tracks: Vec<UserTrackOverlayEdit> = req
                        .get("tracks")
                        .cloned()
                        .map(serde_json::from_value)
                        .transpose()
                        .map_err(|e| e.to_string())
                        .unwrap_or(None)
                        .unwrap_or_default();
                    let resolved_tracks: Vec<UserTrackOverlayEdit> = raw_tracks
                        .into_iter()
                        .map(|mut t| {
                            if let Some(raw_id) = track_db_ids.get(&t.track_id) {
                                t.track_id = raw_id.clone();
                            }
                            t
                        })
                        .collect();
                    let cover_art_url = req
                        .get("coverArtUrl")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let r = apply_user_overlay(
                        &mut conn,
                        &rid,
                        &fields,
                        &resolved_tracks,
                        "manual_edit",
                        cover_art_url,
                    );
                    if r.is_ok() && cover_art_url.is_some() {
                        gate.wake();
                    }
                    r
                }
                "accept_proposal" => {
                    let r = accept_album_proposal(&mut conn, &rid);
                    if r.is_ok() {
                        gate.wake();
                    }
                    r
                }
                "revert_to_file" => {
                    let r = revert_album_to_file_tags(&mut conn, &rid);
                    if r.is_ok() {
                        gate.wake();
                    }
                    r
                }
                "lock_file_tags" => lock_album_file_tags(&mut conn, &rid),
                "unlock_auto" => {
                    let r = unlock_album_for_enrichment(&mut conn, &rid);
                    if r.is_ok() {
                        gate.wake();
                    }
                    r
                }
                _ => Err("Unsupported enrichment.album.action".into()),
            };

            if let Err(e) = res {
                return fail("invalid_payload", e);
            }

            gate.push_event(
                "enrichment.updated",
                json!({ "releaseId": rid, "action": action }),
            );
            match get_enrichment_album_detail(&conn, &rid) {
                Ok(Some(detail)) => (json!({ "ok": true, "data": detail }), true),
                Ok(None) => fail("not_found", "Release not found".into()),
                Err(e) => fail("invalid_payload", e.to_string()),
            }
        }
        _ => fail("unsupported_capability", "Unsupported enrichment op".into()),
    }
}

pub fn serve_artist_artwork(
    db: &AppDb,
    artwork_dir: &Path,
    artist_id: &str,
) -> Result<(String, String, Vec<u8>), String> {
    if artist_id.len() > 128
        || !artist_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Invalid artist ID".into());
    }
    let row: Option<(String, String)> = {
        let conn = db.conn.try_lock().ok_or("deferred_until_idle")?;
        conn.query_row(
            "SELECT image_hash, mime FROM artwork_items
             WHERE entity_kind = 'artist' AND entity_id = ?1
               AND status IN ('found', 'found_stale', 'user_override')
               AND image_hash IS NOT NULL AND mime IS NOT NULL",
            params![artist_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    };
    let Some((hash, mime)) = row else {
        return Err("Artwork not found".into());
    };
    let store = ImageStore::new(artwork_dir.to_path_buf());
    let bytes = store.open_bytes(&hash, &mime)?;
    Ok((hash, mime, bytes))
}
