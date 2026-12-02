//! Read-only forensic analyzer for `cadence.db` album enrichment & genre classification.
//! Shared by live `diagnostics.enrichment.forensics` API and offline `cadence-headless --analyze-db`.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

use super::schema::strip_core_release_prefix;

pub const MAX_FORENSICS_LIMIT: usize = 20;
pub const DEFAULT_FORENSICS_LIMIT: usize = 10;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicsQuery {
    pub album_query: Option<String>,
    pub genre_query: Option<String>,
    pub release_id: Option<String>,
    pub limit: Option<usize>,
}

fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        params![table],
        |r| r.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

fn column_exists(conn: &Connection, table: &str, col: &str) -> bool {
    conn.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('{table}') WHERE name=?1)"),
        params![col],
        |r| r.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push_str("...[truncated]");
    }
    out
}

fn parse_json_or_string(raw: &str, max_chars: usize) -> Value {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Value::Null;
    }
    if trimmed.len() <= max_chars {
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            return v;
        }
    }
    Value::String(truncate_str(trimmed, max_chars))
}

fn like_pattern(raw: &str) -> String {
    let escaped = raw
        .trim()
        .to_ascii_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

fn push_unique_id(
    matched_ids: &mut Vec<String>,
    seen_ids: &mut BTreeSet<String>,
    limit: usize,
    id: String,
) {
    if matched_ids.len() < limit && seen_ids.insert(id.clone()) {
        matched_ids.push(id);
    }
}

pub fn analyze_enrichment_and_genres(
    conn: &Connection,
    req: &ForensicsQuery,
) -> Result<Value, String> {
    if !table_exists(conn, "releases") {
        return Err("Database does not contain a 'releases' table.".to_string());
    }

    let limit = req
        .limit
        .unwrap_or(DEFAULT_FORENSICS_LIMIT)
        .clamp(1, MAX_FORENSICS_LIMIT);
    let album_q = req
        .album_query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let genre_q = req
        .genre_query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let release_id_q = req
        .release_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(strip_core_release_prefix);

    let has_tracks = table_exists(conn, "tracks");
    let has_enrichment = table_exists(conn, "enrichment_album_state");
    let has_overlays = table_exists(conn, "metadata_overlays");
    let has_user_actions = table_exists(conn, "metadata_user_actions");
    let has_traces = table_exists(conn, "curation_decision_traces");
    let has_evidence = table_exists(conn, "curation_evidence_runs");
    let has_prov_cache = table_exists(conn, "compilation_provenance_cache");

    // 1. Library-wide genre distribution & mismatch summary
    let mut top_raw_release_genres: Vec<Value> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT TRIM(genre_tags) AS g, COUNT(*) AS cnt
         FROM releases
         WHERE genre_tags IS NOT NULL AND TRIM(genre_tags) != ''
         GROUP BY TRIM(genre_tags)
         ORDER BY cnt DESC, g ASC
         LIMIT 25",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(json!({ "genre": r.get::<_, String>(0)?, "releaseCount": r.get::<_, i64>(1)? }))
        }) {
            top_raw_release_genres.extend(rows.flatten());
        }
    }
    if top_raw_release_genres.is_empty() && has_tracks {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT TRIM(genre) AS g, COUNT(DISTINCT release_id) AS cnt
             FROM tracks
             WHERE genre IS NOT NULL AND TRIM(genre) != ''
             GROUP BY TRIM(genre)
             ORDER BY cnt DESC, g ASC
             LIMIT 25",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(json!({ "genre": r.get::<_, String>(0)?, "releaseCount": r.get::<_, i64>(1)? }))
            }) {
                top_raw_release_genres.extend(rows.flatten());
            }
        }
    }

    let raw_genre_expr = if has_tracks {
        "COALESCE(
            NULLIF(TRIM(r.genre_tags), ''),
            (SELECT TRIM(t.genre) FROM tracks t
             WHERE t.release_id = r.id AND t.genre IS NOT NULL AND TRIM(t.genre) != ''
             LIMIT 1)
         )"
    } else {
        "NULLIF(TRIM(r.genre_tags), '')"
    };

    let mut top_enriched_genres: Vec<Value> = Vec::new();
    let mut genre_mismatch_count: i64 = 0;
    let mut sample_genre_mismatches: Vec<Value> = Vec::new();

    if has_overlays {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT TRIM(value_text) AS g, COUNT(*) AS cnt
             FROM metadata_overlays
             WHERE entity_type = 'release' AND field_name = 'genre'
               AND value_text IS NOT NULL AND TRIM(value_text) != ''
             GROUP BY TRIM(value_text)
             ORDER BY cnt DESC, g ASC
             LIMIT 25",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(json!({ "genre": r.get::<_, String>(0)?, "releaseCount": r.get::<_, i64>(1)? }))
            }) {
                top_enriched_genres.extend(rows.flatten());
            }
        }

        let mismatch_count_sql = format!(
            "SELECT COUNT(*)
             FROM metadata_overlays mo
             JOIN releases r ON r.id = mo.entity_id
             WHERE mo.entity_type = 'release' AND mo.field_name = 'genre'
               AND mo.value_text IS NOT NULL AND TRIM(mo.value_text) != ''
               AND {raw_genre_expr} IS NOT NULL
               AND LOWER({raw_genre_expr}) != LOWER(TRIM(mo.value_text))"
        );
        genre_mismatch_count = conn
            .query_row(&mismatch_count_sql, [], |r| r.get(0))
            .unwrap_or(0);

        let sample_sql = format!(
            "SELECT r.id, r.title, r.artist_credit, {raw_genre_expr} AS raw_genre,
                    mo.value_text, mo.origin, mo.provider, mo.confidence, mo.distance
             FROM metadata_overlays mo
             JOIN releases r ON r.id = mo.entity_id
             WHERE mo.entity_type = 'release' AND mo.field_name = 'genre'
               AND mo.value_text IS NOT NULL AND TRIM(mo.value_text) != ''
               AND {raw_genre_expr} IS NOT NULL
               AND LOWER({raw_genre_expr}) != LOWER(TRIM(mo.value_text))
             ORDER BY mo.updated_at DESC
             LIMIT 15"
        );
        if let Ok(mut stmt) = conn.prepare(&sample_sql) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(json!({
                    "releaseId": r.get::<_, String>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "artistCredit": r.get::<_, String>(2)?,
                    "rawGenreTags": r.get::<_, Option<String>>(3)?,
                    "enrichedGenre": r.get::<_, String>(4)?,
                    "origin": r.get::<_, String>(5)?,
                    "provider": r.get::<_, Option<String>>(6)?,
                    "confidence": r.get::<_, Option<f64>>(7)?,
                    "distance": r.get::<_, Option<f64>>(8)?,
                }))
            }) {
                sample_genre_mismatches.extend(rows.flatten());
            }
        }
    }

    // 2. Find matching release IDs (bounded to <= MAX_FORENSICS_LIMIT)
    let mut matched_ids: Vec<String> = Vec::new();
    let mut seen_ids: BTreeSet<String> = BTreeSet::new();

    if let Some(rid) = release_id_q {
        if let Ok(Some(found)) = conn
            .query_row("SELECT id FROM releases WHERE id = ?1", params![rid], |r| {
                r.get::<_, String>(0)
            })
            .optional()
        {
            push_unique_id(&mut matched_ids, &mut seen_ids, limit, found);
        }
    } else if let Some(aq) = album_q {
        let pat = like_pattern(aq);
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id FROM releases
             WHERE LOWER(COALESCE(title, '')) LIKE ?1 ESCAPE '\\'
                OR LOWER(COALESCE(artist_credit, '')) LIKE ?1 ESCAPE '\\'
                OR LOWER(COALESCE(composer_name, '')) LIKE ?1 ESCAPE '\\'
                OR LOWER(COALESCE(folder_path, '')) LIKE ?1 ESCAPE '\\'
             ORDER BY title ASC
             LIMIT ?2",
        ) {
            if let Ok(rows) = stmt.query_map(params![pat, limit as i64], |r| r.get::<_, String>(0))
            {
                for id in rows.flatten() {
                    push_unique_id(&mut matched_ids, &mut seen_ids, limit, id);
                }
            }
        }
        if matched_ids.len() < limit && has_overlays {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT DISTINCT entity_id FROM metadata_overlays
                 WHERE entity_type = 'release'
                   AND LOWER(COALESCE(value_text, '')) LIKE ?1 ESCAPE '\\'
                 LIMIT ?2",
            ) {
                if let Ok(rows) =
                    stmt.query_map(params![pat, limit as i64], |r| r.get::<_, String>(0))
                {
                    for id in rows.flatten() {
                        push_unique_id(&mut matched_ids, &mut seen_ids, limit, id);
                    }
                }
            }
        }
    } else if let Some(gq) = genre_q {
        let pat = like_pattern(gq);
        if has_overlays {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT DISTINCT entity_id FROM metadata_overlays
                 WHERE entity_type = 'release' AND field_name = 'genre'
                   AND LOWER(COALESCE(value_text, '')) LIKE ?1 ESCAPE '\\'
                 LIMIT ?2",
            ) {
                if let Ok(rows) =
                    stmt.query_map(params![pat, limit as i64], |r| r.get::<_, String>(0))
                {
                    for id in rows.flatten() {
                        push_unique_id(&mut matched_ids, &mut seen_ids, limit, id);
                    }
                }
            }
        }
        if matched_ids.len() < limit {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id FROM releases
                 WHERE LOWER(COALESCE(genre_tags, '')) LIKE ?1 ESCAPE '\\'
                 LIMIT ?2",
            ) {
                if let Ok(rows) =
                    stmt.query_map(params![pat, limit as i64], |r| r.get::<_, String>(0))
                {
                    for id in rows.flatten() {
                        push_unique_id(&mut matched_ids, &mut seen_ids, limit, id);
                    }
                }
            }
        }
        if matched_ids.len() < limit && has_tracks {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT DISTINCT release_id FROM tracks
                 WHERE LOWER(COALESCE(genre, '')) LIKE ?1 ESCAPE '\\'
                 LIMIT ?2",
            ) {
                if let Ok(rows) =
                    stmt.query_map(params![pat, limit as i64], |r| r.get::<_, String>(0))
                {
                    for id in rows.flatten() {
                        push_unique_id(&mut matched_ids, &mut seen_ids, limit, id);
                    }
                }
            }
        }
    } else {
        // Default general forensic pass: prioritize true genre mismatches, needs_review/failed, then recent auto_applied
        if has_overlays {
            let default_mismatch_sql = format!(
                "SELECT r.id
                 FROM metadata_overlays mo
                 JOIN releases r ON r.id = mo.entity_id
                 WHERE mo.entity_type = 'release' AND mo.field_name = 'genre'
                   AND mo.value_text IS NOT NULL AND TRIM(mo.value_text) != ''
                   AND {raw_genre_expr} IS NOT NULL
                   AND LOWER({raw_genre_expr}) != LOWER(TRIM(mo.value_text))
                 ORDER BY mo.updated_at DESC
                 LIMIT ?1"
            );
            if let Ok(mut stmt) = conn.prepare(&default_mismatch_sql) {
                if let Ok(rows) = stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0))
                {
                    for id in rows.flatten() {
                        push_unique_id(&mut matched_ids, &mut seen_ids, limit, id);
                    }
                }
            }
        }
        if matched_ids.len() < limit && has_enrichment {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT release_id FROM enrichment_album_state
                 WHERE status IN ('needs_review', 'failed', 'auto_applied', 'user_locked')
                 ORDER BY CASE status
                     WHEN 'failed' THEN 0
                     WHEN 'needs_review' THEN 1
                     ELSE 2
                 END, updated_at DESC
                 LIMIT ?1",
            ) {
                if let Ok(rows) = stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0))
                {
                    for id in rows.flatten() {
                        push_unique_id(&mut matched_ids, &mut seen_ids, limit, id);
                    }
                }
            }
        }
    }

    // 3. Build rich raw-vs-enriched dossier per matched release
    let has_scan_cover_hash = column_exists(conn, "releases", "scan_cover_hash");
    let has_scan_cover_source = column_exists(conn, "releases", "scan_cover_source");
    let has_enr_route = has_enrichment && column_exists(conn, "enrichment_album_state", "enrichment_route");
    let has_enr_fe = has_enrichment && column_exists(conn, "enrichment_album_state", "folder_evidence_json");
    let has_disc_number = has_tracks && column_exists(conn, "tracks", "disc_number");

    let mut dossiers: Vec<Value> = Vec::with_capacity(matched_ids.len());
    for rid in &matched_ids {
        let release_sql = format!(
            "SELECT id, title, artist_credit, composer_name, release_year, genre_tags,
                    folder_path, folder_name, is_compilation, front_cover_url,
                    {}, {}
             FROM releases WHERE id = ?1",
            if has_scan_cover_hash { "scan_cover_hash" } else { "NULL" },
            if has_scan_cover_source { "scan_cover_source" } else { "NULL" },
        );
        let release_row = conn
            .query_row(&release_sql, params![rid], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8).unwrap_or(0) != 0,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                ))
            })
            .optional()
            .map_err(|e| format!("Failed reading release {rid}: {e}"))?;

        let Some((
            id,
            title,
            artist_credit,
            composer_name,
            release_year,
            genre_tags,
            folder_path,
            folder_name,
            is_compilation,
            front_cover_url,
            scan_cover_hash,
            scan_cover_source,
        )) = release_row
        else {
            continue;
        };

        let mut sample_tracks: Vec<Value> = Vec::new();
        let mut raw_track_genres: BTreeSet<String> = BTreeSet::new();
        if has_tracks {
            let track_sql = format!(
                "SELECT file_name, title, artist_credit, album_title, genre, release_year,
                        {}, track_number
                 FROM tracks
                 WHERE release_id = ?1
                 ORDER BY COALESCE({}, 1), COALESCE(track_number, 0), file_name
                 LIMIT 15",
                if has_disc_number { "disc_number" } else { "1" },
                if has_disc_number { "disc_number" } else { "1" },
            );
            if let Ok(mut tstmt) = conn.prepare(&track_sql) {
                if let Ok(rows) = tstmt.query_map(params![rid], |r| {
                    let g: Option<String> = r.get(4)?;
                    Ok((
                        json!({
                            "fileName": r.get::<_, String>(0)?,
                            "title": r.get::<_, String>(1)?,
                            "artistCredit": r.get::<_, String>(2)?,
                            "albumTitle": r.get::<_, String>(3)?,
                            "genre": g,
                            "releaseYear": r.get::<_, Option<i64>>(5)?,
                            "discNumber": r.get::<_, Option<i64>>(6)?,
                            "trackNumber": r.get::<_, Option<i64>>(7)?,
                        }),
                        g,
                    ))
                }) {
                    for (tv, g_opt) in rows.flatten() {
                        if let Some(g) = g_opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                            raw_track_genres.insert(g);
                        }
                        sample_tracks.push(tv);
                    }
                }
            }
        }

        let enrichment_state = if has_enrichment {
            let enr_sql = format!(
                "SELECT status, provider, external_release_id, distance, runner_up_distance,
                        vetoes_json, attempt_count, last_error, updated_at, {}, {}
                 FROM enrichment_album_state WHERE release_id = ?1",
                if has_enr_route { "enrichment_route" } else { "'standard'" },
                if has_enr_fe { "folder_evidence_json" } else { "NULL" },
            );
            conn.query_row(&enr_sql, params![rid], |r| {
                let vetoes_raw: String = r.get(5).unwrap_or_else(|_| "[]".into());
                let fe_raw: Option<String> = r.get(10)?;
                Ok(json!({
                    "status": r.get::<_, String>(0)?,
                    "provider": r.get::<_, Option<String>>(1)?,
                    "externalReleaseId": r.get::<_, Option<String>>(2)?,
                    "distance": r.get::<_, Option<f64>>(3)?,
                    "runnerUpDistance": r.get::<_, Option<f64>>(4)?,
                    "vetoes": parse_json_or_string(&vetoes_raw, 2000),
                    "attemptCount": r.get::<_, i64>(6)?,
                    "lastError": r.get::<_, Option<String>>(7)?,
                    "updatedAt": r.get::<_, String>(8)?,
                    "enrichmentRoute": r.get::<_, String>(9)?,
                    "folderEvidence": fe_raw.as_deref().map(|s| parse_json_or_string(s, 4000)).unwrap_or(Value::Null),
                }))
            })
            .optional()
            .unwrap_or(None)
            .unwrap_or(Value::Null)
        } else {
            Value::Null
        };

        let mut overlays: Vec<Value> = Vec::new();
        let mut enriched_genre_overlay: Option<String> = None;
        if has_overlays {
            if let Ok(mut ostmt) = conn.prepare(
                "SELECT field_name, value_text, origin, provider, confidence, distance, locked, updated_at
                 FROM metadata_overlays
                 WHERE entity_type = 'release' AND entity_id = ?1
                 ORDER BY field_name ASC",
            ) {
                if let Ok(rows) = ostmt.query_map(params![rid], |r| {
                    let fname: String = r.get(0)?;
                    let val: Option<String> = r.get(1)?;
                    let obj = json!({
                        "fieldName": fname,
                        "valueText": val,
                        "origin": r.get::<_, String>(2)?,
                        "provider": r.get::<_, Option<String>>(3)?,
                        "confidence": r.get::<_, Option<f64>>(4)?,
                        "distance": r.get::<_, Option<f64>>(5)?,
                        "locked": r.get::<_, i64>(6)? != 0,
                        "updatedAt": r.get::<_, String>(7)?,
                    });
                    Ok((fname, val, obj))
                }) {
                    for (fname, val, obj) in rows.flatten() {
                        if fname == "genre" {
                            enriched_genre_overlay = val;
                        }
                        overlays.push(obj);
                    }
                }
            }
        }

        let mut user_actions: Vec<Value> = Vec::new();
        if has_user_actions {
            if let Ok(mut ustmt) = conn.prepare(
                "SELECT field_name, action, previous_value, new_value, actor, created_at
                 FROM metadata_user_actions
                 WHERE entity_type = 'release' AND entity_id = ?1
                 ORDER BY created_at DESC, id DESC
                 LIMIT 15",
            ) {
                if let Ok(rows) = ustmt.query_map(params![rid], |r| {
                    Ok(json!({
                        "fieldName": r.get::<_, String>(0)?,
                        "action": r.get::<_, String>(1)?,
                        "previousValue": r.get::<_, Option<String>>(2)?,
                        "newValue": r.get::<_, Option<String>>(3)?,
                        "actor": r.get::<_, String>(4)?,
                        "createdAt": r.get::<_, String>(5)?,
                    }))
                }) {
                    user_actions.extend(rows.flatten());
                }
            }
        }

        let decision_trace = if has_traces {
            conn.query_row(
                "SELECT outcome_status, headline_summary, field_traces_json,
                        candidate_telemetry_json, engine_version, updated_at
                 FROM curation_decision_traces WHERE album_id = ?1",
                params![rid],
                |r| {
                    let ft_raw: String = r.get(2).unwrap_or_else(|_| "{}".into());
                    let ct_raw: String = r.get(3).unwrap_or_else(|_| "{}".into());
                    Ok(json!({
                        "outcomeStatus": r.get::<_, String>(0)?,
                        "headlineSummary": r.get::<_, String>(1)?,
                        "fieldTraces": parse_json_or_string(&ft_raw, 4000),
                        "candidateTelemetry": parse_json_or_string(&ct_raw, 4000),
                        "engineVersion": r.get::<_, Option<String>>(4)?,
                        "updatedAt": r.get::<_, String>(5)?,
                    }))
                },
            )
            .optional()
            .unwrap_or(None)
            .unwrap_or(Value::Null)
        } else {
            Value::Null
        };

        let latest_evidence_run = if has_evidence {
            conn.query_row(
                "SELECT id, trigger, outcome, requested_at, completed_at, payload_json
                 FROM curation_evidence_runs
                 WHERE album_id = ?1
                 ORDER BY requested_at DESC
                 LIMIT 1",
                params![rid],
                |r| {
                    let payload_raw: String = r.get(5).unwrap_or_default();
                    Ok(json!({
                        "id": r.get::<_, String>(0)?,
                        "trigger": r.get::<_, String>(1)?,
                        "outcome": r.get::<_, String>(2)?,
                        "requestedAt": r.get::<_, String>(3)?,
                        "completedAt": r.get::<_, String>(4)?,
                        "payload": parse_json_or_string(&payload_raw, 4000),
                    }))
                },
            )
            .optional()
            .unwrap_or(None)
            .unwrap_or(Value::Null)
        } else {
            Value::Null
        };

        let provenance_cache = if has_prov_cache {
            conn.query_row(
                "SELECT model_version, response_json, created_at
                 FROM compilation_provenance_cache
                 WHERE album_id = ?1
                 ORDER BY created_at DESC
                 LIMIT 1",
                params![rid],
                |r| {
                    let resp_raw: String = r.get(1).unwrap_or_default();
                    Ok(json!({
                        "modelVersion": r.get::<_, String>(0)?,
                        "response": parse_json_or_string(&resp_raw, 3000),
                        "createdAt": r.get::<_, i64>(2)?,
                    }))
                },
            )
            .optional()
            .unwrap_or(None)
            .unwrap_or(Value::Null)
        } else {
            Value::Null
        };

        let raw_norm = genre_tags
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let enr_norm = enriched_genre_overlay
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let effective_raw_genre = genre_tags
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| raw_track_genres.iter().next().cloned());
        let genre_overwritten = !enr_norm.is_empty()
            && match raw_norm {
                Some(ref r) => r != &enr_norm,
                None => {
                    !raw_track_genres.is_empty()
                        && !raw_track_genres
                            .iter()
                            .any(|g| g.trim().eq_ignore_ascii_case(&enr_norm))
                }
            };

        dossiers.push(json!({
            "release": {
                "id": id,
                "title": title,
                "artistCredit": artist_credit,
                "composerName": composer_name,
                "releaseYear": release_year,
                "genreTags": genre_tags,
                "folderPath": folder_path,
                "folderName": folder_name,
                "isCompilation": is_compilation,
                "frontCoverUrl": front_cover_url,
                "scanCoverHash": scan_cover_hash,
                "scanCoverSource": scan_cover_source,
            },
            "sampleTracks": sample_tracks,
            "enrichmentState": enrichment_state,
            "overlays": overlays,
            "userActions": user_actions,
            "decisionTrace": decision_trace,
            "latestEvidenceRun": latest_evidence_run,
            "provenanceCache": provenance_cache,
            "genreAnalysis": {
                "rawReleaseGenre": effective_raw_genre,
                "rawTrackGenres": raw_track_genres.into_iter().collect::<Vec<_>>(),
                "enrichedGenreOverlay": enriched_genre_overlay,
                "genreOverwrittenByEnrichment": genre_overwritten,
            },
        }));
    }

    Ok(json!({
        "query": {
            "albumQuery": album_q,
            "genreQuery": genre_q,
            "releaseId": req.release_id,
            "limit": limit,
        },
        "matchedCount": dossiers.len(),
        "matchedReleases": dossiers,
        "genreSummary": {
            "genreMismatchCount": genre_mismatch_count,
            "topRawReleaseGenres": top_raw_release_genres,
            "topEnrichedGenres": top_enriched_genres,
            "sampleGenreMismatches": sample_genre_mismatches,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_wrong_enrichment_and_genre_overwrites_on_cadence_db() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE releases (
                id TEXT PRIMARY KEY, title TEXT NOT NULL, folder_path TEXT NOT NULL,
                folder_name TEXT NOT NULL, artist_credit TEXT NOT NULL, composer_name TEXT,
                release_year INTEGER, genre_tags TEXT, front_cover_url TEXT,
                is_compilation INTEGER NOT NULL DEFAULT 0, scan_cover_hash TEXT, scan_cover_source TEXT
            );
            CREATE TABLE tracks (
                id TEXT PRIMARY KEY, release_id TEXT NOT NULL, file_name TEXT NOT NULL,
                title TEXT NOT NULL, artist_credit TEXT NOT NULL, album_title TEXT NOT NULL,
                genre TEXT, release_year INTEGER, disc_number INTEGER, track_number INTEGER
            );
            CREATE TABLE enrichment_album_state (
                release_id TEXT PRIMARY KEY, status TEXT NOT NULL, provider TEXT,
                external_release_id TEXT, distance REAL, runner_up_distance REAL,
                vetoes_json TEXT NOT NULL DEFAULT '[]', attempt_count INTEGER NOT NULL DEFAULT 0,
                last_error TEXT, updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                enrichment_route TEXT NOT NULL DEFAULT 'standard', folder_evidence_json TEXT
            );
            CREATE TABLE metadata_overlays (
                entity_type TEXT NOT NULL, entity_id TEXT NOT NULL, field_name TEXT NOT NULL,
                value_text TEXT, origin TEXT NOT NULL, provider TEXT, confidence REAL,
                distance REAL, locked INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY (entity_type, entity_id, field_name)
            );
            CREATE TABLE curation_decision_traces (
                album_id TEXT PRIMARY KEY, outcome_status TEXT NOT NULL, headline_summary TEXT NOT NULL,
                field_traces_json TEXT NOT NULL, candidate_telemetry_json TEXT NOT NULL,
                engine_version TEXT, updated_at TEXT NOT NULL
            );
            INSERT INTO releases VALUES (
                'rel_1', 'Kind of Blue', '/music/Miles Davis/Kind of Blue', 'Kind of Blue',
                'Miles Davis', NULL, 1959, 'Jazz', NULL, 0, 'hash1', 'embedded'
            );
            INSERT INTO tracks VALUES (
                't_1', 'rel_1', '01 So What.flac', 'So What', 'Miles Davis',
                'Kind of Blue', 'Jazz', 1959, 1, 1
            );
            INSERT INTO enrichment_album_state VALUES (
                'rel_1', 'auto_applied', 'musicbrainz', 'mb-wrong-1', 0.24, 0.29,
                '[]', 1, NULL, '2026-12-01T00:00:00Z', 'standard', NULL
            );
            INSERT INTO metadata_overlays VALUES (
                'release', 'rel_1', 'genre', 'Electronic', 'auto', 'musicbrainz', 0.72, 0.24, 0, '2026-12-01T00:00:00Z'
            );
            INSERT INTO curation_decision_traces VALUES (
                'rel_1', 'auto_applied', 'Matched via MusicBrainz', '{\"genre\":\"Electronic\"}', '{}', '0.1.0', '2026-12-01T00:00:00Z'
            );",
        )
        .unwrap();

        let by_album = analyze_enrichment_and_genres(
            &conn,
            &ForensicsQuery {
                album_query: Some("Kind of Blue".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(by_album["matchedCount"], 1);
        let rel = &by_album["matchedReleases"][0];
        assert_eq!(rel["genreAnalysis"]["rawReleaseGenre"], "Jazz");
        assert_eq!(rel["genreAnalysis"]["enrichedGenreOverlay"], "Electronic");
        assert_eq!(rel["genreAnalysis"]["genreOverwrittenByEnrichment"], true);
        assert_eq!(rel["enrichmentState"]["provider"], "musicbrainz");
        assert_eq!(by_album["genreSummary"]["genreMismatchCount"], 1);

        let by_genre = analyze_enrichment_and_genres(
            &conn,
            &ForensicsQuery {
                genre_query: Some("Electronic".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(by_genre["matchedCount"], 1);
    }

    #[test]
    fn tracks_genre_fallback_distinguishes_exact_match_from_real_overwrite() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE releases (
                id TEXT PRIMARY KEY, title TEXT NOT NULL, folder_path TEXT NOT NULL,
                folder_name TEXT NOT NULL, artist_credit TEXT NOT NULL, composer_name TEXT,
                release_year INTEGER, genre_tags TEXT, front_cover_url TEXT,
                is_compilation INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE tracks (
                id TEXT PRIMARY KEY, release_id TEXT NOT NULL, file_name TEXT NOT NULL,
                title TEXT NOT NULL, artist_credit TEXT NOT NULL, album_title TEXT NOT NULL,
                genre TEXT, release_year INTEGER, disc_number INTEGER, track_number INTEGER
            );
            CREATE TABLE metadata_overlays (
                entity_type TEXT NOT NULL, entity_id TEXT NOT NULL, field_name TEXT NOT NULL,
                value_text TEXT, origin TEXT NOT NULL, provider TEXT, confidence REAL,
                distance REAL, locked INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY (entity_type, entity_id, field_name)
            );
            INSERT INTO releases VALUES ('rel_same', 'A Love Supreme', '/music/coltrane', 'coltrane', 'John Coltrane', NULL, 1965, NULL, NULL, 0);
            INSERT INTO tracks VALUES ('t1', 'rel_same', '01.flac', 'Part 1', 'John Coltrane', 'A Love Supreme', 'Jazz', 1965, 1, 1);
            INSERT INTO metadata_overlays VALUES ('release', 'rel_same', 'genre', 'Jazz', 'auto', 'apple_music', 0.94, 0.05, 0, '2026-12-01T00:00:00Z');

            INSERT INTO releases VALUES ('rel_diff', 'Songs In The Key Of Life', '/music/stevie', 'stevie', 'Stevie Wonder', NULL, 1976, NULL, NULL, 0);
            INSERT INTO tracks VALUES ('t2', 'rel_diff', '01.flac', 'Sir Duke', 'Stevie Wonder', 'Songs In The Key Of Life', 'Soul', 1976, 1, 1);
            INSERT INTO metadata_overlays VALUES ('release', 'rel_diff', 'genre', 'Pop', 'auto', 'apple_music', 0.97, 0.02, 0, '2026-12-01T00:00:00Z');",
        )
        .unwrap();

        let report = analyze_enrichment_and_genres(&conn, &ForensicsQuery::default()).unwrap();
        assert_eq!(report["genreSummary"]["genreMismatchCount"], 1);
        assert_eq!(report["genreSummary"]["topRawReleaseGenres"].as_array().unwrap().len(), 2);
        assert_eq!(report["matchedReleases"][0]["release"]["id"], "rel_diff");
        assert_eq!(report["matchedReleases"][0]["genreAnalysis"]["rawReleaseGenre"], "Soul");
        assert_eq!(report["matchedReleases"][0]["genreAnalysis"]["genreOverwrittenByEnrichment"], true);

        let same_report = analyze_enrichment_and_genres(
            &conn,
            &ForensicsQuery {
                release_id: Some("rel_same".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(same_report["matchedReleases"][0]["genreAnalysis"]["rawReleaseGenre"], "Jazz");
        assert_eq!(same_report["matchedReleases"][0]["genreAnalysis"]["genreOverwrittenByEnrichment"], false);
    }
}
