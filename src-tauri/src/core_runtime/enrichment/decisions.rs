use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::schema::{
    compute_release_raw_signature, ensure_schema, mark_curate_queue_projection_stale,
    reconcile_track_effective_credits, record_user_action,
};

const TRACK_ALLOWED_FIELDS: &[&str] = &[
    "track_title",
    "track_artist",
    "year",
    "genre",
    "original_album",
    "original_year",
];

const RELEASE_ALLOWED_FIELDS: &[&str] = &[
    "album",
    "album_artist",
    "year",
    "composer",
    "genre",
    "cover_art",
    "album_all",
];

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        params![name],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    conn.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('{table}') WHERE name=?1)"),
        params![column],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

fn decision_source_signature(conn: &Connection, rid: &str) -> Result<Option<String>, String> {
    let Some(base) = compute_release_raw_signature(conn, rid).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let mut hasher = Sha256::new();
    hasher.update(base.as_bytes());
    let mut stmt = conn
        .prepare("SELECT id, file_size, mtime FROM tracks WHERE release_id=?1 ORDER BY id ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([rid], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1).unwrap_or(0),
                r.get::<_, i64>(2).unwrap_or(0),
            ))
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (id, size, mtime) = row.map_err(|e| e.to_string())?;
        hasher.update(b"\0");
        hasher.update(id.as_bytes());
        hasher.update(size.to_le_bytes());
        hasher.update(mtime.to_le_bytes());
    }
    Ok(Some(format!("{:x}", hasher.finalize())))
}

// A revision incorporates every overlay, lock action, evidence row, and field rejection belonging to the release.
fn snapshot(conn: &Connection, rid: &str) -> Result<Value, String> {
    let raw = decision_source_signature(conn, rid)?
        .ok_or_else(|| "Release not found".to_string())?;

    let mut overlay_stmt = conn
        .prepare(
            "SELECT entity_type, entity_id, field_name, value_text, origin, provider,
                    confidence, distance, locked, source_signature, credit_provenance,
                    structured_credits_json, updated_at
             FROM metadata_overlays
             WHERE (entity_type='release' AND entity_id=?1)
                OR (entity_type='track' AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1))
             ORDER BY entity_type, entity_id, field_name",
        )
        .map_err(|e| e.to_string())?;
    let overlays = overlay_stmt
        .query_map([rid], |r| {
            Ok(json!({
                "entity_type": r.get::<_, String>(0)?,
                "entity_id": r.get::<_, String>(1)?,
                "field_name": r.get::<_, String>(2)?,
                "value_text": r.get::<_, Option<String>>(3)?,
                "origin": r.get::<_, String>(4)?,
                "provider": r.get::<_, Option<String>>(5)?,
                "confidence": r.get::<_, Option<f64>>(6)?,
                "distance": r.get::<_, Option<f64>>(7)?,
                "locked": r.get::<_, i64>(8)? != 0,
                "source_signature": r.get::<_, Option<String>>(9)?,
                "credit_provenance": r.get::<_, Option<String>>(10)?,
                "structured_credits_json": r.get::<_, Option<String>>(11)?,
                "updated_at": r.get::<_, Option<String>>(12)?,
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;

    let mut action_stmt = conn
        .prepare(
            "SELECT id, entity_type, entity_id, field_name, action, previous_value, new_value, actor
             FROM metadata_user_actions
             WHERE (entity_type='release' AND entity_id=?1)
                OR (entity_type='track' AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1))
             ORDER BY id",
        )
        .map_err(|e| e.to_string())?;
    let actions = action_stmt
        .query_map([rid], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "entity_type": r.get::<_, String>(1)?,
                "entity_id": r.get::<_, String>(2)?,
                "field_name": r.get::<_, String>(3)?,
                "action": r.get::<_, String>(4)?,
                "previous_value": r.get::<_, Option<String>>(5)?,
                "new_value": r.get::<_, Option<String>>(6)?,
                "actor": r.get::<_, String>(7)?,
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;

    let mut evidence_stmt = conn
        .prepare(
            "SELECT status, provider, external_release_id, distance, runner_up_distance,
                    vetoes_json, proposal_json, raw_signature, updated_at
             FROM enrichment_album_state
             WHERE release_id=?1",
        )
        .map_err(|e| e.to_string())?;
    let evidence = evidence_stmt
        .query_map([rid], |r| {
            Ok(json!({
                "status": r.get::<_, String>(0)?,
                "provider": r.get::<_, Option<String>>(1)?,
                "external_release_id": r.get::<_, Option<String>>(2)?,
                "distance": r.get::<_, Option<f64>>(3)?,
                "runner_up_distance": r.get::<_, Option<f64>>(4)?,
                "vetoes_json": r.get::<_, Option<String>>(5)?,
                "proposal_json": r.get::<_, Option<String>>(6)?,
                "raw_signature": r.get::<_, Option<String>>(7)?,
                "updated_at": r.get::<_, Option<String>>(8)?,
            }))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;

    let rejections = if table_exists(conn, "enrichment_field_rejections") {
        let mut rej_stmt = conn
            .prepare(
                "SELECT entity_type, entity_id, field_name, evidence_signature, rejected_value
                 FROM enrichment_field_rejections
                 WHERE release_id=?1
                 ORDER BY entity_type, entity_id, field_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = rej_stmt
            .query_map([rid], |r| {
                Ok(json!({
                    "entity_type": r.get::<_, String>(0)?,
                    "entity_id": r.get::<_, String>(1)?,
                    "field_name": r.get::<_, String>(2)?,
                    "evidence_signature": r.get::<_, String>(3)?,
                    "rejected_value": r.get::<_, Option<String>>(4)?,
                }))
            })
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        rows
    } else {
        Vec::new()
    };

    Ok(json!({
        "raw": raw,
        "overlays": overlays,
        "actions": actions,
        "evidence": evidence,
        "rejections": rejections,
    }))
}

fn revision(s: &Value) -> String {
    format!("{:x}", Sha256::digest(s.to_string().as_bytes()))
}

fn current_evidence_signature(state: &Value) -> String {
    if let Some(ev) = state["evidence"].as_array().and_then(|a| a.first()) {
        let parts = json!({
            "raw": ev.get("raw_signature"),
            "provider": ev.get("provider"),
            "external_release_id": ev.get("external_release_id"),
            "updated_at": ev.get("updated_at"),
        });
        format!("{:x}", Sha256::digest(parts.to_string().as_bytes()))
    } else {
        state["raw"].as_str().unwrap_or_default().to_string()
    }
}

fn read_raw_field_value(conn: &Connection, rid: &str, kind: &str, entity_id: &str, field: &str) -> Option<String> {
    if kind == "release" {
        match field {
            "album" => conn.query_row("SELECT title FROM releases WHERE id=?1", [rid], |r| r.get::<_, Option<String>>(0)).ok().flatten(),
            "album_artist" => conn.query_row("SELECT artist_credit FROM releases WHERE id=?1", [rid], |r| r.get::<_, Option<String>>(0)).ok().flatten(),
            "composer" => conn.query_row("SELECT composer_name FROM releases WHERE id=?1", [rid], |r| r.get::<_, Option<String>>(0)).ok().flatten(),
            "year" => conn.query_row("SELECT release_year FROM releases WHERE id=?1", [rid], |r| r.get::<_, Option<i64>>(0)).ok().flatten().map(|y| y.to_string()),
            "genre" => conn.query_row("SELECT genre_tags FROM releases WHERE id=?1", [rid], |r| r.get::<_, Option<String>>(0)).ok().flatten(),
            _ => None,
        }
    } else {
        match field {
            "track_title" => conn.query_row("SELECT title FROM tracks WHERE id=?1 AND release_id=?2", params![entity_id, rid], |r| r.get::<_, Option<String>>(0)).ok().flatten(),
            "track_artist" => conn.query_row("SELECT artist_credit FROM tracks WHERE id=?1 AND release_id=?2", params![entity_id, rid], |r| r.get::<_, Option<String>>(0)).ok().flatten(),
            "year" => {
                if column_exists(conn, "tracks", "release_year") {
                    conn.query_row("SELECT release_year FROM tracks WHERE id=?1 AND release_id=?2", params![entity_id, rid], |r| r.get::<_, Option<i64>>(0)).ok().flatten().map(|y| y.to_string())
                } else {
                    None
                }
            }
            "genre" => {
                if column_exists(conn, "tracks", "genre") {
                    conn.query_row("SELECT genre FROM tracks WHERE id=?1 AND release_id=?2", params![entity_id, rid], |r| r.get::<_, Option<String>>(0)).ok().flatten()
                } else {
                    None
                }
            }
            "original_album" => {
                if column_exists(conn, "tracks", "original_album") {
                    conn.query_row("SELECT original_album FROM tracks WHERE id=?1 AND release_id=?2", params![entity_id, rid], |r| r.get::<_, Option<String>>(0)).ok().flatten()
                } else {
                    None
                }
            }
            "original_year" => {
                if column_exists(conn, "tracks", "original_year") {
                    conn.query_row("SELECT original_year FROM tracks WHERE id=?1 AND release_id=?2", params![entity_id, rid], |r| r.get::<_, Option<i64>>(0)).ok().flatten().map(|y| y.to_string())
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

fn read_existing_overlay_value(conn: &Connection, kind: &str, entity_id: &str, field: &str) -> Option<String> {
    conn.query_row(
        "SELECT value_text FROM metadata_overlays WHERE entity_type=?1 AND entity_id=?2 AND field_name=?3",
        params![kind, entity_id, field],
        |r| r.get::<_, Option<String>>(0),
    )
    .optional()
    .ok()
    .flatten()
    .flatten()
}

pub(super) fn decorate(conn: &Connection, rid: &str, detail: &mut Value) -> Result<(), String> {
    let state = snapshot(conn, rid)?;
    let ev_sig = current_evidence_signature(&state);
    let object = detail.as_object_mut().ok_or("Invalid detail")?;
    object.insert("sourceSignature".into(), state["raw"].clone());
    object.insert("decisionRevision".into(), json!(revision(&state)));

    let last: Option<String> = if table_exists(conn, "enrichment_decisions") {
        conn.query_row(
            "SELECT id FROM enrichment_decisions WHERE release_id=?1 AND undone_at IS NULL ORDER BY rowid DESC LIMIT 1",
            [rid],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else {
        None
    };
    object.insert("lastDecisionId".into(), json!(last));

    let rejected_fields: Vec<Value> = state["rejections"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|row| row["evidence_signature"].as_str() == Some(ev_sig.as_str()))
                .map(|row| {
                    let is_track = row["entity_type"].as_str() == Some("track");
                    let mut obj = json!({
                        "entityType": row["entity_type"],
                        "fieldName": row["field_name"],
                        "evidenceSignature": row["evidence_signature"],
                        "rejectedValue": row["rejected_value"],
                    });
                    if is_track {
                        obj["trackId"] = row["entity_id"].clone();
                    }
                    obj
                })
                .collect()
        })
        .unwrap_or_default();
    object.insert("rejectedFields".into(), json!(rejected_fields));
    Ok(())
}

pub(super) fn save(
    conn: &mut Connection,
    rid: &str,
    req: &Value,
    track_db_ids: &HashMap<String, String>,
) -> Result<(), String> {
    ensure_schema(conn).map_err(|e| e.to_string())?;
    let key = req
        .get("idempotencyKey")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 256)
        .ok_or("Invalid idempotency key")?;
    let changes = req
        .get("changes")
        .and_then(Value::as_array)
        .filter(|v| !v.is_empty() && v.len() <= 256)
        .ok_or("Invalid changes")?;

    for c in changes {
        if !matches!(
            c.get("operation").and_then(Value::as_str),
            Some("set" | "clear" | "reject" | "protect" | "unlock" | "restore")
        ) {
            return Err("Unsupported decision operation".into());
        }
    }

    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;

    let payload = req.to_string();
    let previous: Option<(String, String)> = tx
        .query_row(
            "SELECT release_id, request_json FROM enrichment_decisions WHERE id=?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((release, request)) = previous {
        return if release == rid && request == payload {
            Ok(())
        } else {
            Err("Idempotency key reused with different request".into())
        };
    }

    let before = snapshot(&tx, rid)?;
    let before_rev = revision(&before);
    let raw_sig = before["raw"].as_str().unwrap_or_default().to_string();
    if req.get("expectedRevision").and_then(Value::as_str) != Some(before_rev.as_str())
        || req.get("sourceSignature").and_then(Value::as_str) != Some(raw_sig.as_str())
    {
        return Err("Revision or source signature conflict".into());
    }
    // A provider's combined recording must not replace distinct local movements.
    let mut targets = std::collections::HashMap::new();
    for c in changes {
        if c["operation"] != "set" || c["field"] != "track_title" || c["selectionSource"] == "manual" {
            continue;
        }
        if let (Some(tid), Some(value)) = (c["trackId"].as_str(), c["value"].as_str()) {
            let id = track_db_ids.get(tid).map(String::as_str).unwrap_or(tid);
            let original: String = tx.query_row(
                "SELECT lower(trim(coalesce(nullif(title,''), file_name))) FROM tracks WHERE id=?1 AND release_id=?2",
                params![id, rid], |r| r.get(0),
            ).map_err(|e| e.to_string())?;
            let key = value.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
            if targets.insert(key, original.clone()).is_some_and(|prior| prior != original) {
                return Err("Multiple distinct tracks would receive one title. Review the individual recordings.".into());
            }
        }
    }
    let ev_sig = current_evidence_signature(&before);
    let mut touched_tracks = false;
    let mut touched_all_tracks = false;

    for c in changes {
        let op = c["operation"].as_str().unwrap();
        let field = c
            .get("field")
            .and_then(Value::as_str)
            .ok_or("Missing field")?;
        let raw_track = c.get("trackId").and_then(Value::as_str);

        let (kind, id): (&str, String) = if let Some(tid) = raw_track {
            let resolved = track_db_ids
                .get(tid)
                .map(String::as_str)
                .unwrap_or(tid);
            let member: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1 AND release_id=?2)",
                    params![resolved, rid],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if !member || !TRACK_ALLOWED_FIELDS.contains(&field) {
                return Err("Invalid track or field".into());
            }
            ("track", resolved.to_string())
        } else {
            if !RELEASE_ALLOWED_FIELDS.contains(&field) {
                return Err("Invalid release field".into());
            }
            if field == "album_all" && !matches!(op, "protect" | "unlock" | "restore") {
                return Err("album_all only supports protect, unlock, or restore".into());
            }
            ("release", rid.to_string())
        };

        let prev_val = if field == "album_all" {
            None
        } else {
            read_existing_overlay_value(&tx, kind, &id, field)
                .or_else(|| read_raw_field_value(&tx, rid, kind, &id, field))
        };

        let selection_provider = match c["selectionSource"].as_str() {
                Some("apple") => "user_apple_music",
                Some("musicbrainz") => "user_musicbrainz",
                Some("wikimedia") => "user_wikimedia",
                Some("ai") => "user_ai",
                Some("filename") => "user_filename",
            Some("local") => "user_local",
                Some("manual") => "user_manual",
                _ => "user_selection",
            };
        match op {
            "set" => {
                let value = c
                    .get("value")
                    .and_then(Value::as_str)
                    .filter(|v| !v.trim().is_empty() && v.len() <= 4096)
                    .ok_or("Invalid value")?;
                tx.execute(
                    "INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,locked,source_signature)
                     VALUES(?1,?2,?3,?4,'user',?6,1,?5)
                     ON CONFLICT(entity_type,entity_id,field_name) DO UPDATE SET
                        value_text=excluded.value_text,
                        origin='user',
                        provider=excluded.provider,
                        confidence=NULL,
                        distance=NULL,
                        locked=1,
                        source_signature=excluded.source_signature,
                        credit_provenance=NULL,
                        structured_credits_json=NULL,
                        updated_at=CURRENT_TIMESTAMP",
                    params![kind, id, field, value, raw_sig, selection_provider],
                )
                .map_err(|e| e.to_string())?;
                tx.execute(
                    "DELETE FROM enrichment_field_rejections WHERE release_id=?1 AND entity_type=?2 AND entity_id=?3 AND field_name=?4",
                    params![rid, kind, id, field],
                )
                .map_err(|e| e.to_string())?;
                record_user_action(&tx, kind, &id, field, "set", prev_val.as_deref(), Some(value), "user")
                    .map_err(|e| e.to_string())?;
            }
            "clear" => {
                tx.execute(
                    "INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,locked,source_signature)
                     VALUES(?1,?2,?3,'','user',?5,1,?4)
                     ON CONFLICT(entity_type,entity_id,field_name) DO UPDATE SET
                        value_text='',
                        origin='user',
                        provider=excluded.provider,
                        confidence=NULL,
                        distance=NULL,
                        locked=1,
                        source_signature=excluded.source_signature,
                        credit_provenance=NULL,
                        structured_credits_json=NULL,
                        updated_at=CURRENT_TIMESTAMP",
                    params![kind, id, field, raw_sig, selection_provider],
                )
                .map_err(|e| e.to_string())?;
                record_user_action(&tx, kind, &id, field, "clear", prev_val.as_deref(), Some(""), "user")
                    .map_err(|e| e.to_string())?;
            }
            "reject" => {
                let rej_val = c
                    .get("value")
                    .and_then(Value::as_str)
                    .filter(|v| v.len() <= 4096);
                tx.execute(
                    "INSERT INTO enrichment_field_rejections(release_id,entity_type,entity_id,field_name,evidence_signature,rejected_value)
                     VALUES(?1,?2,?3,?4,?5,?6)
                     ON CONFLICT(release_id,entity_type,entity_id,field_name) DO UPDATE SET
                        evidence_signature=excluded.evidence_signature,
                        rejected_value=excluded.rejected_value,
                        created_at=CURRENT_TIMESTAMP",
                    params![rid, kind, id, field, ev_sig, rej_val],
                )
                .map_err(|e| e.to_string())?;
                record_user_action(&tx, kind, &id, field, "reject", prev_val.as_deref(), rej_val, "user")
                    .map_err(|e| e.to_string())?;
            }
            "protect" => {
                if field == "album_all" {
                    tx.execute(
                        "UPDATE enrichment_album_state SET status='user_locked', updated_at=CURRENT_TIMESTAMP WHERE release_id=?1",
                        [rid],
                    )
                    .map_err(|e| e.to_string())?;
                    tx.execute(
                        "UPDATE metadata_overlays SET locked=1, updated_at=CURRENT_TIMESTAMP
                         WHERE (entity_type='release' AND entity_id=?1)
                            OR (entity_type='track' AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1))",
                        [rid],
                    )
                    .map_err(|e| e.to_string())?;
                    record_user_action(&tx, "release", rid, "album_all", "protect", None, None, "user")
                        .map_err(|e| e.to_string())?;
                } else {
                    let updated = tx
                        .execute(
                            "UPDATE metadata_overlays SET locked=1, updated_at=CURRENT_TIMESTAMP
                             WHERE entity_type=?1 AND entity_id=?2 AND field_name=?3",
                            params![kind, id, field],
                        )
                        .map_err(|e| e.to_string())?;
                    if updated == 0 {
                        let preserved = prev_val.clone().unwrap_or_default();
                        tx.execute(
                            "INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,locked,source_signature)
                             VALUES(?1,?2,?3,?4,'user','user_manual',1,?5)",
                            params![kind, id, field, preserved, raw_sig],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    record_user_action(&tx, kind, &id, field, "protect", prev_val.as_deref(), prev_val.as_deref(), "user")
                        .map_err(|e| e.to_string())?;
                }
            }
            "unlock" => {
                if field == "album_all" {
                    tx.execute(
                        "UPDATE enrichment_album_state SET status='needs_review', updated_at=CURRENT_TIMESTAMP
                         WHERE release_id=?1 AND status='user_locked'",
                        [rid],
                    )
                    .map_err(|e| e.to_string())?;
                    tx.execute(
                        "UPDATE metadata_overlays SET locked=0, updated_at=CURRENT_TIMESTAMP
                         WHERE (entity_type='release' AND entity_id=?1)
                            OR (entity_type='track' AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1))",
                        [rid],
                    )
                    .map_err(|e| e.to_string())?;
                    record_user_action(&tx, "release", rid, "album_all", "unlock", None, None, "user")
                        .map_err(|e| e.to_string())?;
                } else {
                    tx.execute(
                        "UPDATE metadata_overlays SET locked=0, updated_at=CURRENT_TIMESTAMP
                         WHERE entity_type=?1 AND entity_id=?2 AND field_name=?3",
                        params![kind, id, field],
                    )
                    .map_err(|e| e.to_string())?;
                    record_user_action(&tx, kind, &id, field, "unlock", prev_val.as_deref(), prev_val.as_deref(), "user")
                        .map_err(|e| e.to_string())?;
                }
            }
            "restore" => {
                if field == "album_all" {
                    tx.execute(
                        "DELETE FROM metadata_overlays
                         WHERE (entity_type='release' AND entity_id=?1)
                            OR (entity_type='track' AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1))",
                        [rid],
                    )
                    .map_err(|e| e.to_string())?;
                    tx.execute(
                        "DELETE FROM enrichment_field_rejections WHERE release_id=?1",
                        [rid],
                    )
                    .map_err(|e| e.to_string())?;
                    tx.execute(
                        "UPDATE enrichment_album_state SET status='needs_review', updated_at=CURRENT_TIMESTAMP
                         WHERE release_id=?1 AND status='user_locked'",
                        [rid],
                    )
                    .map_err(|e| e.to_string())?;
                    record_user_action(&tx, "release", rid, "album_all", "restore", None, None, "user")
                        .map_err(|e| e.to_string())?;
                    touched_all_tracks = true;
                } else {
                    tx.execute(
                        "DELETE FROM metadata_overlays WHERE entity_type=?1 AND entity_id=?2 AND field_name=?3",
                        params![kind, id, field],
                    )
                    .map_err(|e| e.to_string())?;
                    tx.execute(
                        "DELETE FROM enrichment_field_rejections WHERE release_id=?1 AND entity_type=?2 AND entity_id=?3 AND field_name=?4",
                        params![rid, kind, id, field],
                    )
                    .map_err(|e| e.to_string())?;
                    record_user_action(&tx, kind, &id, field, "restore", prev_val.as_deref(), None, "user")
                        .map_err(|e| e.to_string())?;
                }
            }
            _ => unreachable!(),
        }

        if kind == "track" && field == "track_artist" && matches!(op, "set" | "clear" | "restore") {
            reconcile_track_effective_credits(&tx, &id).map_err(|e| e.to_string())?;
            touched_tracks = true;
        }
    }

    if touched_all_tracks {
        let track_ids: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT id FROM tracks WHERE release_id=?1")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([rid], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?;
            rows
        };
        for tid in track_ids {
            reconcile_track_effective_credits(&tx, &tid).map_err(|e| e.to_string())?;
        }
    } else if !touched_tracks {
        // Nothing else to reconcile.
    }

    mark_curate_queue_projection_stale(&tx, rid).map_err(|e| e.to_string())?;
    let after = snapshot(&tx, rid)?;
    let after_rev = revision(&after);
    tx.execute(
        "INSERT INTO enrichment_decisions(id, release_id, request_json, before_json, after_revision)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![key, rid, payload, before.to_string(), after_rev],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub(super) fn undo(conn: &mut Connection, rid: &str, req: &Value) -> Result<String, String> {
    ensure_schema(conn).map_err(|e| e.to_string())?;
    let expected_rev = req
        .get("expectedRevision")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or("Missing expectedRevision")?;
    let requested_id = req
        .get("decisionId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());

    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;

    let current = snapshot(&tx, rid)?;
    let current_rev = revision(&current);
    if current_rev != expected_rev {
        return Err("Revision conflict — cannot undo superseded decision".into());
    }

    let row: Option<(String, String, String, Option<String>)> = if let Some(id) = requested_id {
        tx.query_row(
            "SELECT id, before_json, after_revision, undone_at
             FROM enrichment_decisions WHERE id=?1 AND release_id=?2",
            params![id, rid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else {
        tx.query_row(
            "SELECT id, before_json, after_revision, undone_at
             FROM enrichment_decisions WHERE release_id=?1 AND undone_at IS NULL
             ORDER BY rowid DESC LIMIT 1",
            [rid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    };

    let Some((decision_id, before_json, after_rev, undone_at)) = row else {
        return Err("No undoable decision found".into());
    };
    if undone_at.is_some() || (!after_rev.is_empty() && after_rev != current_rev) {
        return Err("Revision conflict — cannot undo superseded decision".into());
    }

    let before: Value = serde_json::from_str(&before_json).map_err(|e| e.to_string())?;

    // Restore overlays exactly as captured before the decision.
    tx.execute(
        "DELETE FROM metadata_overlays
         WHERE (entity_type='release' AND entity_id=?1)
            OR (entity_type='track' AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1))",
        [rid],
    )
    .map_err(|e| e.to_string())?;
    if let Some(overlays) = before["overlays"].as_array() {
        for ov in overlays {
            tx.execute(
                "INSERT INTO metadata_overlays(
                    entity_type, entity_id, field_name, value_text, origin, provider,
                    confidence, distance, locked, source_signature, credit_provenance,
                    structured_credits_json, updated_at
                 ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,COALESCE(?13,CURRENT_TIMESTAMP))",
                params![
                    ov["entity_type"].as_str().unwrap_or("release"),
                    ov["entity_id"].as_str().unwrap_or(rid),
                    ov["field_name"].as_str().unwrap_or(""),
                    ov["value_text"].as_str(),
                    ov["origin"].as_str().unwrap_or("user"),
                    ov["provider"].as_str(),
                    ov["confidence"].as_f64(),
                    ov["distance"].as_f64(),
                    if ov["locked"].as_bool().unwrap_or(false) { 1 } else { 0 },
                    ov["source_signature"].as_str(),
                    ov["credit_provenance"].as_str(),
                    ov["structured_credits_json"].as_str(),
                    ov["updated_at"].as_str(),
                ],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    // Restore field rejections.
    tx.execute(
        "DELETE FROM enrichment_field_rejections WHERE release_id=?1",
        [rid],
    )
    .map_err(|e| e.to_string())?;
    if let Some(rejections) = before["rejections"].as_array() {
        for rej in rejections {
            tx.execute(
                "INSERT INTO enrichment_field_rejections(
                    release_id, entity_type, entity_id, field_name, evidence_signature, rejected_value
                 ) VALUES(?1,?2,?3,?4,?5,?6)",
                params![
                    rid,
                    rej["entity_type"].as_str().unwrap_or("release"),
                    rej["entity_id"].as_str().unwrap_or(rid),
                    rej["field_name"].as_str().unwrap_or(""),
                    rej["evidence_signature"].as_str().unwrap_or(""),
                    rej["rejected_value"].as_str(),
                ],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    // Restore album enrichment state status (e.g., user_locked -> prior status).
    if let Some(ev) = before["evidence"].as_array().and_then(|a| a.first()) {
        if let Some(status) = ev["status"].as_str() {
            tx.execute(
                "UPDATE enrichment_album_state SET status=?1, updated_at=COALESCE(?2, CURRENT_TIMESTAMP)
                 WHERE release_id=?3",
                params![status, ev["updated_at"].as_str(), rid],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    // Reconcile effective credits for all tracks in the release.
    let track_ids: Vec<String> = {
        let mut stmt = tx
            .prepare("SELECT id FROM tracks WHERE release_id=?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([rid], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    for tid in track_ids {
        reconcile_track_effective_credits(&tx, &tid).map_err(|e| e.to_string())?;
    }

    tx.execute(
        "UPDATE enrichment_decisions SET undone_at=CURRENT_TIMESTAMP WHERE id=?1",
        [&decision_id],
    )
    .map_err(|e| e.to_string())?;
    record_user_action(&tx, "release", rid, "decision", "undo", Some(&decision_id), None, "user")
        .map_err(|e| e.to_string())?;
    mark_curate_queue_projection_stale(&tx, rid).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(decision_id)
}

pub(super) fn restore_preview(
    conn: &Connection,
    rid: &str,
    req: &Value,
    track_db_ids: &HashMap<String, String>,
) -> Result<Value, String> {
    let state = snapshot(conn, rid)?;
    let scope = req.get("scope").and_then(Value::as_str).unwrap_or("album");
    if !matches!(scope, "album" | "field") {
        return Err("Invalid restore preview scope".into());
    }
    let filter_field = req.get("field").and_then(Value::as_str);
    let filter_track = req
        .get("trackId")
        .and_then(Value::as_str)
        .map(|tid| track_db_ids.get(tid).map(String::as_str).unwrap_or(tid));

    let mut items = Vec::new();
    let mut manual_count = 0usize;
    let mut auto_count = 0usize;
    let mut locked_count = 0usize;

    if let Some(overlays) = state["overlays"].as_array() {
        for ov in overlays {
            let kind = ov["entity_type"].as_str().unwrap_or("release");
            let eid = ov["entity_id"].as_str().unwrap_or("");
            let fname = ov["field_name"].as_str().unwrap_or("");

            if scope == "field" {
                if let Some(ff) = filter_field {
                    if fname != ff {
                        continue;
                    }
                }
                if let Some(ft) = filter_track {
                    if kind != "track" || eid != ft {
                        continue;
                    }
                } else if kind != "release" {
                    continue;
                }
            }

            let origin = ov["origin"].as_str().unwrap_or("user");
            let locked = ov["locked"].as_bool().unwrap_or(false);
            if origin == "user" {
                manual_count += 1;
            } else {
                auto_count += 1;
            }
            if locked {
                locked_count += 1;
            }

            let file_value = read_raw_field_value(conn, rid, kind, eid, fname);
            let mut item = json!({
                "entityType": kind,
                "fieldName": fname,
                "currentValue": ov["value_text"],
                "fileValue": file_value,
                "origin": origin,
                "locked": locked,
            });
            if kind == "track" {
                item["trackId"] = json!(eid);
            }
            items.push(item);
        }
    }

    Ok(json!({
        "releaseId": rid,
        "decisionRevision": revision(&state),
        "sourceSignature": state["raw"],
        "scope": scope,
        "affectedCount": items.len(),
        "manualOverlayCount": manual_count,
        "autoOverlayCount": auto_count,
        "lockedCount": locked_count,
        "items": items,
    }))
}
