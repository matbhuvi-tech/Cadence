use rusqlite::{params, Connection, OptionalExtension, Result, Transaction};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayRecord {
    pub entity_type: String,
    pub entity_id: String,
    pub field_name: String,
    pub value_text: Option<String>,
    pub origin: String,
    pub provider: Option<String>,
    pub confidence: Option<f64>,
    pub distance: Option<f64>,
    pub locked: bool,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserActionRecord {
    pub id: i64,
    pub entity_type: String,
    pub entity_id: String,
    pub field_name: String,
    pub action: String,
    pub previous_value: Option<String>,
    pub new_value: Option<String>,
    pub actor: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RootEnrichmentProgress {
    pub folder_id: String,
    pub display_name: String,
    pub path: String,
    pub total_albums: usize,
    pub covered_albums: usize,
    pub coverage_percent: u8,
    pub auto_applied_albums: usize,
    pub needs_review_albums: usize,
    pub no_match_albums: usize,
    pub user_locked_albums: usize,
    pub pending_albums: usize,
    pub failed_albums: usize,
    pub artwork_covered_albums: usize,
    pub artwork_coverage_percent: u8,
    pub total_artists: usize,
    pub artist_artwork_covered: usize,
    pub artist_artwork_coverage_percent: u8,
    pub artist_artwork_pending: usize,
    #[serde(default)]
    pub total_tracks: usize,
    #[serde(default)]
    pub known_track_artists: usize,
    #[serde(default)]
    pub missing_track_artists: usize,
    #[serde(default)]
    pub track_artist_coverage_percent: u8,
    #[serde(default)]
    pub track_artists_pending: usize,
    #[serde(default)]
    pub track_artists_needs_review: usize,
    #[serde(default)]
    pub track_artists_auto_applied: usize,
    #[serde(default)]
    pub performer_artists_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderGateSnapshot {
    pub provider: String,
    pub circuit: String,
    pub consecutive_failures: u32,
    #[serde(default)]
    pub cooldown_reason: Option<String>,
    #[serde(default)]
    pub retry_at: Option<i64>,
    pub retry_after_secs: Option<u64>,
    #[serde(default)]
    pub dispatched_requests: u64,
    #[serde(default)]
    pub local_deferrals: u64,
    #[serde(default)]
    pub completed_requests: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrichmentStatusResponse {
    pub seed_error: Option<String>,
    pub state: String, // "active" | "cooldown" | "paused_playback" | "user_paused" | "disabled" | "complete"
    pub enabled: bool,
    pub user_paused: bool,
    pub cooldown_remaining_secs: Option<u64>,
    pub current_release_id: Option<String>,
    pub current_album_title: Option<String>,
    pub total_albums: usize,
    pub covered_albums: usize,
    pub coverage_percent: u8,
    pub auto_applied_albums: usize,
    pub needs_review_albums: usize,
    pub no_match_albums: usize,
    pub user_locked_albums: usize,
    pub pending_albums: usize,
    pub failed_albums: usize,
    pub artwork_covered_albums: usize,
    pub artwork_coverage_percent: u8,
    pub artwork_pending_items: usize,
    pub total_artists: usize,
    pub artist_artwork_covered: usize,
    pub artist_artwork_coverage_percent: u8,
    pub artist_artwork_pending: usize,
    #[serde(default)]
    pub total_tracks: usize,
    #[serde(default)]
    pub known_track_artists: usize,
    #[serde(default)]
    pub missing_track_artists: usize,
    #[serde(default)]
    pub track_artist_coverage_percent: u8,
    #[serde(default)]
    pub track_artists_pending: usize,
    #[serde(default)]
    pub track_artists_needs_review: usize,
    #[serde(default)]
    pub track_artists_auto_applied: usize,
    #[serde(default)]
    pub performer_artists_count: usize,
    #[serde(default)]
    pub acoustid_configured: bool,
    pub provider_gates: Vec<ProviderGateSnapshot>,
    pub roots: Vec<RootEnrichmentProgress>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnrichmentArtistPortraitSummary {
    pub id: String,
    pub name: String,
    pub alias_norm: String,
    pub portrait_status: String,
    pub has_artwork: bool,
    pub artwork_url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrichmentAlbumSummary {
    pub release_id: String,
    pub title: String,
    pub artist: String,
    pub status: String,
    pub provider: Option<String>,
    pub external_release_id: Option<String>,
    pub distance: Option<f64>,
    pub runner_up_distance: Option<f64>,
    pub vetoes: Vec<serde_json::Value>,
    pub has_user_overlay: bool,
    pub has_auto_overlay: bool,
    pub artwork_status: Option<String>,
    pub artwork_source: Option<String>,
    pub artwork_width: Option<u32>,
    pub artwork_height: Option<u32>,
    pub updated_at: String,
    #[serde(default)]
    pub enrichment_route: String,
    #[serde(default)]
    pub scan_cover_hash: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawTrackSummary {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub duration_secs: f64,
    pub release_year: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wikimedia_credit: Option<super::wikimedia::SoundtrackCredit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qwen_credit: Option<super::wikimedia::SoundtrackCredit>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrichmentAlbumDetail {
    pub release_id: String,
    pub raw_title: String,
    pub raw_artist: String,
    pub raw_album_artist: Option<String>,
    pub raw_year: Option<i64>,
    pub raw_composer: Option<String>,
    pub raw_genre: Option<String>,
    pub status: String,
    pub provider: Option<String>,
    pub external_release_id: Option<String>,
    pub distance: Option<f64>,
    pub runner_up_distance: Option<f64>,
    pub vetoes: Vec<serde_json::Value>,
    pub proposal: Option<serde_json::Value>,
    pub overlays: Vec<OverlayRecord>,
    pub tracks: Vec<RawTrackSummary>,
    pub artwork_status: Option<String>,
    pub artwork_source: Option<String>,
    pub artwork_width: Option<u32>,
    pub artwork_height: Option<u32>,
    pub artwork_trace: Vec<serde_json::Value>,
    pub pending_artwork_url: Option<String>,
    pub pending_artwork_attempts: Option<u32>,
    pub pending_artwork_error: Option<String>,
    pub user_actions: Vec<UserActionRecord>,
    #[serde(default)]
    pub enrichment_route: String,
    #[serde(default)]
    pub folder_evidence: Option<serde_json::Value>,
    #[serde(default)]
    pub scan_cover_hash: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserTrackOverlayEdit {
    pub track_id: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub year: Option<String>,
}

pub fn strip_core_release_prefix(release_id: &str) -> &str {
    release_id.strip_prefix("core_rel_").unwrap_or(release_id)
}

pub fn ensure_schema(conn: &Connection) -> Result<()> {
    super::grounded::batch::schema(conn)?;
    super::outcomes::schema(conn)?;
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS metadata_overlays (
            entity_type TEXT NOT NULL CHECK(entity_type IN ('release', 'track')),
            entity_id TEXT NOT NULL,
            field_name TEXT NOT NULL,
            value_text TEXT,
            origin TEXT NOT NULL CHECK(origin IN ('user', 'auto')),
            provider TEXT,
            confidence REAL,
            distance REAL,
            locked INTEGER NOT NULL DEFAULT 0,
            source_signature TEXT,
            credit_provenance TEXT,
            structured_credits_json TEXT,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            PRIMARY KEY (entity_type, entity_id, field_name)
        );
        CREATE INDEX IF NOT EXISTS idx_metadata_overlays_entity
            ON metadata_overlays(entity_type, entity_id);

        CREATE TABLE IF NOT EXISTS metadata_user_actions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            entity_type TEXT NOT NULL CHECK(entity_type IN ('release', 'track')),
            entity_id TEXT NOT NULL,
            field_name TEXT NOT NULL,
            action TEXT NOT NULL,
            previous_value TEXT,
            new_value TEXT,
            actor TEXT NOT NULL DEFAULT 'user',
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX IF NOT EXISTS idx_metadata_user_actions_entity
            ON metadata_user_actions(entity_type, entity_id, created_at DESC, id DESC);

        CREATE TABLE IF NOT EXISTS enrichment_album_state (
            release_id TEXT PRIMARY KEY,
            status TEXT NOT NULL CHECK(status IN ('pending', 'auto_applied', 'needs_review', 'no_match', 'user_locked', 'failed')),
            provider TEXT,
            external_release_id TEXT,
            distance REAL,
            runner_up_distance REAL,
            vetoes_json TEXT NOT NULL DEFAULT '[]',
            proposal_json TEXT,
            raw_signature TEXT NOT NULL DEFAULT '',
            attempt_count INTEGER NOT NULL DEFAULT 0,
            next_retry_at INTEGER NOT NULL DEFAULT 0,
            last_error TEXT,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX IF NOT EXISTS idx_enrichment_album_status
            ON enrichment_album_state(status, next_retry_at);

        CREATE TABLE IF NOT EXISTS enrichment_jobs (
            job_id INTEGER PRIMARY KEY,
            release_id TEXT NOT NULL,
            track_id TEXT NOT NULL DEFAULT '',
            field TEXT NOT NULL,
            pass TEXT NOT NULL,
            strategy TEXT NOT NULL,
            provider TEXT NOT NULL DEFAULT '',
            priority INTEGER NOT NULL,
            status TEXT NOT NULL,
            dispatched_attempts INTEGER NOT NULL DEFAULT 0,
            deferrals INTEGER NOT NULL DEFAULT 0,
            next_attempt_at INTEGER NOT NULL,
            last_error TEXT,
            evidence_signature TEXT NOT NULL,
            strategy_version INTEGER NOT NULL,
            lease_expiry INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL,
            UNIQUE(release_id,track_id,field,pass,strategy,provider,evidence_signature,strategy_version)
        );
        CREATE INDEX IF NOT EXISTS idx_enrichment_jobs_due ON enrichment_jobs(status,next_attempt_at,priority);
        CREATE INDEX IF NOT EXISTS idx_enrichment_jobs_provider_recovery
            ON enrichment_jobs(provider,status,last_error,next_attempt_at,job_id);
        CREATE TABLE IF NOT EXISTS enrichment_stage_cache (
            release_id TEXT NOT NULL, provider TEXT NOT NULL, strategy TEXT NOT NULL,
            signature TEXT NOT NULL, version INTEGER NOT NULL, payload TEXT NOT NULL,
            saved INTEGER NOT NULL, PRIMARY KEY(release_id,provider,strategy)
        );
        CREATE TABLE IF NOT EXISTS enrichment_steps (
            channel TEXT NOT NULL, step TEXT NOT NULL, release_id TEXT NOT NULL,
            item TEXT NOT NULL, outcome TEXT NOT NULL, updated INTEGER NOT NULL,
            PRIMARY KEY(channel,step,release_id,item)
        );
        CREATE INDEX IF NOT EXISTS enrichment_steps_time ON enrichment_steps(updated);
        CREATE TABLE IF NOT EXISTS enrichment_job_evidence (
            job_id INTEGER PRIMARY KEY REFERENCES enrichment_jobs(job_id) ON DELETE CASCADE,
            candidates_json TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_album_request_evidence (
            release_id TEXT NOT NULL, provider TEXT NOT NULL, evidence_signature TEXT NOT NULL,
            request_key TEXT NOT NULL, not_found INTEGER NOT NULL, response_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY(release_id,provider,evidence_signature,request_key)
        );
        CREATE INDEX IF NOT EXISTS idx_enrichment_wiki_request ON enrichment_album_request_evidence(request_key,updated_at)
            WHERE provider='wikimedia' AND not_found=0;
        CREATE INDEX IF NOT EXISTS idx_enrichment_album_request_age ON enrichment_album_request_evidence(updated_at);
        CREATE TABLE IF NOT EXISTS enrichment_transient_recovery (
            track_id TEXT PRIMARY KEY,
            disposition TEXT NOT NULL,
            checked_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_fingerprint_input (
            track_id TEXT PRIMARY KEY,
            fingerprint_digest TEXT NOT NULL,
            duration_secs INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_credential_rejection (
            provider TEXT PRIMARY KEY,
            credential_digest TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_cycles(
            release_id TEXT PRIMARY KEY, raw TEXT NOT NULL, algorithm INTEGER NOT NULL,
            model TEXT NOT NULL, researched INTEGER NOT NULL, finished INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_failures(
            job_id INTEGER PRIMARY KEY REFERENCES enrichment_jobs(job_id) ON DELETE CASCADE,
            failures INTEGER NOT NULL DEFAULT 0
        );
        CREATE TRIGGER IF NOT EXISTS enrichment_explicit_requeue
        AFTER UPDATE OF status ON enrichment_album_state
        WHEN NEW.status='pending' AND OLD.status IN ('needs_review','auto_applied','no_match','failed')
        BEGIN
          DELETE FROM enrichment_cycles WHERE release_id=NEW.release_id;
          UPDATE enrichment_batches SET state='stale' WHERE release_id=NEW.release_id AND state='failed' AND remote IS NOT NULL;
          DELETE FROM enrichment_failures WHERE job_id IN (SELECT job_id FROM enrichment_jobs WHERE release_id=NEW.release_id AND status='blocked');
          UPDATE enrichment_jobs SET status='superseded',last_error=NULL,lease_expiry=0
            WHERE release_id=NEW.release_id AND status='blocked';
          DELETE FROM enrichment_jobs WHERE release_id=NEW.release_id AND strategy='album_lookup' AND status IN ('completed','superseded');
        END;
        CREATE TABLE IF NOT EXISTS enrichment_album_miss_recheck (
            job_id INTEGER PRIMARY KEY,
            checked_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_miss_recheck (
            track_id TEXT PRIMARY KEY,
            checked_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_provider_dispatch_fence (
            provider TEXT PRIMARY KEY,
            unknown_until INTEGER NOT NULL,
            dispatched INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_album_transitions(
            id INTEGER PRIMARY KEY,release_id TEXT NOT NULL,previous_status TEXT,status TEXT,
            provider TEXT,reason TEXT,changed_at TEXT DEFAULT CURRENT_TIMESTAMP);
        CREATE TRIGGER IF NOT EXISTS enrichment_transition_v7 AFTER UPDATE OF status ON enrichment_album_state
        WHEN OLD.status<>NEW.status BEGIN
            INSERT INTO enrichment_album_transitions(release_id,previous_status,status,provider,reason)
            VALUES(NEW.release_id,OLD.status,NEW.status,NEW.provider,
              CASE WHEN NEW.status='auto_applied' AND json_valid(NEW.proposal_json) AND json_extract(NEW.proposal_json,'$.reconciled')=1 THEN 'reconciled'
               ELSE COALESCE(NEW.last_error,NULLIF(NEW.vetoes_json,'[]'),
                  CASE WHEN json_valid(NEW.proposal_json) THEN (SELECT group_concat(DISTINCT json_extract(value,'$.reviewReason')) FROM json_each(NEW.proposal_json,'$.tracks')) END,
                  'status_change') END);
            DELETE FROM enrichment_album_transitions WHERE id<=last_insert_rowid()-10000;
        END;
        CREATE TABLE IF NOT EXISTS enrichment_gemini_audit (
            id INTEGER PRIMARY KEY, release_id TEXT NOT NULL, dispatched_at INTEGER NOT NULL,
            model TEXT NOT NULL, result TEXT NOT NULL, usage_json TEXT, searches INTEGER,
            estimated_token_usd REAL, response_json TEXT
        );
        CREATE TABLE IF NOT EXISTS enrichment_provider_cooldown (
            provider TEXT PRIMARY KEY, reason TEXT NOT NULL, deadline INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_provider_state (
            provider TEXT PRIMARY KEY,
            deadline INTEGER NOT NULL,
            failures INTEGER NOT NULL,
            recoveries INTEGER NOT NULL,
            dispatched INTEGER NOT NULL,
            deferrals INTEGER NOT NULL,
            completed INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS enrichment_config (
            id INTEGER PRIMARY KEY CHECK(id = 1),
            enabled INTEGER NOT NULL DEFAULT 1,
            user_paused INTEGER NOT NULL DEFAULT 0,
            min_local_artwork_px INTEGER NOT NULL DEFAULT 500,
            acoustid_api_key TEXT,
            strict_track_auto_apply INTEGER NOT NULL DEFAULT 1,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        INSERT OR IGNORE INTO enrichment_config(id) VALUES(1);

        CREATE TABLE IF NOT EXISTS acoustid_cache (
            fingerprint TEXT PRIMARY KEY,
            duration INTEGER NOT NULL,
            mbid TEXT,
            canonical_title TEXT,
            canonical_year INTEGER,
            score REAL,
            status TEXT NOT NULL DEFAULT 'matched',
            recordings_json TEXT,
            expires_at INTEGER NOT NULL DEFAULT 0,
            resolved_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );

        CREATE TABLE IF NOT EXISTS artwork_queue (
            entity_kind TEXT NOT NULL CHECK(entity_kind IN ('album', 'artist')),
            entity_id TEXT NOT NULL,
            priority INTEGER NOT NULL DEFAULT 10,
            attempts INTEGER NOT NULL DEFAULT 0,
            next_retry_at INTEGER NOT NULL DEFAULT 0,
            enqueued_at INTEGER NOT NULL DEFAULT 0,
            last_error TEXT,
            override_url TEXT,
            PRIMARY KEY (entity_kind, entity_id)
        );
        CREATE INDEX IF NOT EXISTS idx_artwork_queue_drain
            ON artwork_queue(entity_kind, next_retry_at, priority, enqueued_at);

        CREATE TABLE IF NOT EXISTS artwork_items (
            entity_kind TEXT NOT NULL CHECK(entity_kind IN ('album', 'artist')),
            entity_id TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('found', 'found_stale', 'absent', 'user_override')),
            image_hash TEXT,
            mime TEXT,
            width INTEGER,
            height INTEGER,
            size_bytes INTEGER,
            source TEXT,
            source_path TEXT,
            ref_mtime INTEGER NOT NULL DEFAULT 0,
            trace_json TEXT NOT NULL DEFAULT '[]',
            updated_at INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (entity_kind, entity_id)
        );
        CREATE INDEX IF NOT EXISTS idx_artwork_items_status
            ON artwork_items(entity_kind, status);

        CREATE TABLE IF NOT EXISTS engine_artwork (
            release_id TEXT PRIMARY KEY,
            etag TEXT NOT NULL,
            jpeg BLOB NOT NULL
        );

        CREATE TABLE IF NOT EXISTS enrichment_track_state (
            track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
            release_id TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN (
                'pending', 'resolved_auto', 'needs_review', 'no_match',
                'unsupported_format', 'user_locked', 'failed'
            )),
            resolution_route TEXT NOT NULL DEFAULT 'album_pair',
            reason_code TEXT,
            provider TEXT,
            matched_recording_id TEXT,
            confidence REAL,
            proposal_json TEXT,
            attempt_count INTEGER NOT NULL DEFAULT 0,
            next_retry_at INTEGER NOT NULL DEFAULT 0,
            last_error TEXT,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX IF NOT EXISTS idx_enrichment_track_status
            ON enrichment_track_state(status, next_retry_at);
        CREATE INDEX IF NOT EXISTS idx_enrichment_track_release
            ON enrichment_track_state(release_id, status);

        CREATE TABLE IF NOT EXISTS enrichment_migration_checkpoints (
            migration_key TEXT PRIMARY KEY,
            cursor_track_id TEXT NOT NULL DEFAULT '',
            processed_tracks INTEGER NOT NULL DEFAULT 0,
            requeued_tracks INTEGER NOT NULL DEFAULT 0,
            cleaned_inferred_overlays INTEGER NOT NULL DEFAULT 0,
            baseline_missing_tracks INTEGER,
            completed_at TEXT,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );

        CREATE TABLE IF NOT EXISTS enrichment_decisions (
            id TEXT PRIMARY KEY,
            release_id TEXT NOT NULL,
            request_json TEXT NOT NULL,
            before_json TEXT NOT NULL,
            after_revision TEXT NOT NULL DEFAULT '',
            undone_at TEXT,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX IF NOT EXISTS idx_enrichment_decisions_release
            ON enrichment_decisions(release_id, created_at DESC, id DESC);

        CREATE TABLE IF NOT EXISTS enrichment_field_rejections (
            release_id TEXT NOT NULL,
            entity_type TEXT NOT NULL CHECK(entity_type IN ('release', 'track')),
            entity_id TEXT NOT NULL,
            field_name TEXT NOT NULL,
            evidence_signature TEXT NOT NULL DEFAULT '',
            rejected_value TEXT,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            PRIMARY KEY (release_id, entity_type, entity_id, field_name)
        );
        ",
    )?;
    for (col_name, col_type) in [
        ("after_revision", "TEXT NOT NULL DEFAULT ''"),
        ("undone_at", "TEXT"),
    ] {
        let has_col: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('enrichment_decisions') WHERE name = ?1)",
                params![col_name],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_col {
            conn.execute(
                &format!("ALTER TABLE enrichment_decisions ADD COLUMN {col_name} {col_type}"),
                [],
            )?;
        }
    }
    let has_override_url: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('artwork_queue') WHERE name = 'override_url')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_override_url {
        conn.execute("ALTER TABLE artwork_queue ADD COLUMN override_url TEXT", [])?;
    }

    for (name, ty) in [("lease_expiry","INTEGER NOT NULL DEFAULT 0"),("lease_token","TEXT")] {
        let exists:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('artwork_queue') WHERE name=?1)",[name],|r|r.get(0))?;
        if !exists {conn.execute(&format!("ALTER TABLE artwork_queue ADD COLUMN {name} {ty}"),[])?;}
    }
    conn.execute_batch("CREATE TRIGGER IF NOT EXISTS enrichment_artwork_reenqueue_lease AFTER UPDATE OF enqueued_at,override_url ON artwork_queue BEGIN UPDATE artwork_queue SET lease_expiry=0,lease_token=NULL WHERE entity_kind=NEW.entity_kind AND entity_id=NEW.entity_id; END;")?;

    let has_scan_cover_hash: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('releases') WHERE name = 'scan_cover_hash')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_scan_cover_hash {
        let _ = conn.execute("ALTER TABLE releases ADD COLUMN scan_cover_hash TEXT", []);
    }
    let has_scan_cover_source: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('releases') WHERE name = 'scan_cover_source')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_scan_cover_source {
        let _ = conn.execute("ALTER TABLE releases ADD COLUMN scan_cover_source TEXT", []);
    }
    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_releases_scan_cover_hash ON releases(scan_cover_hash)",
        [],
    );

    let has_enrichment_route: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('enrichment_album_state') WHERE name = 'enrichment_route')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_enrichment_route {
        conn.execute(
            "ALTER TABLE enrichment_album_state ADD COLUMN enrichment_route TEXT NOT NULL DEFAULT 'standard'",
            [],
        )?;
    }
    let has_folder_evidence_json: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('enrichment_album_state') WHERE name = 'folder_evidence_json')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_folder_evidence_json {
        conn.execute(
            "ALTER TABLE enrichment_album_state ADD COLUMN folder_evidence_json TEXT",
            [],
        )?;
    }

    for (col_name, col_type) in [
        ("credit_provenance", "TEXT"),
        ("structured_credits_json", "TEXT"),
    ] {
        let has_col: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('metadata_overlays') WHERE name = ?1)",
                params![col_name],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_col {
            conn.execute(
                &format!("ALTER TABLE metadata_overlays ADD COLUMN {col_name} {col_type}"),
                [],
            )?;
        }
    }

    let has_strict_track_auto_apply: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('enrichment_config') WHERE name = 'strict_track_auto_apply')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_strict_track_auto_apply {
        conn.execute(
            "ALTER TABLE enrichment_config ADD COLUMN strict_track_auto_apply INTEGER NOT NULL DEFAULT 1",
            [],
        )?;
    }

    let has_acoustid_api_key: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('enrichment_config') WHERE name = 'acoustid_api_key')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_acoustid_api_key {
        conn.execute(
            "ALTER TABLE enrichment_config ADD COLUMN acoustid_api_key TEXT",
            [],
        )?;
    }

    for (col_name, col_def) in [
        ("status", "TEXT NOT NULL DEFAULT 'matched'"),
        ("recordings_json", "TEXT"),
        ("expires_at", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        let has_col: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('acoustid_cache') WHERE name = ?1)",
                params![col_name],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_col {
            conn.execute(
                &format!("ALTER TABLE acoustid_cache ADD COLUMN {col_name} {col_def}"),
                [],
            )?;
        }
    }

    crate::db::schema::upgrade_artist_credits_and_canonical_indexes(conn)?;
    backfill_scan_cover_hashes(conn)?;
    Ok(())
}

pub fn backfill_scan_cover_hashes(conn: &Connection) -> Result<()> {
    let has_releases_col: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('releases') WHERE name = 'scan_cover_hash')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_releases_col {
        return Ok(());
    }

    let _ = conn.execute(
        "UPDATE releases
         SET scan_cover_hash = (
                 SELECT ai.image_hash FROM artwork_items ai
                 WHERE ai.entity_kind = 'album' AND ai.entity_id = releases.id
                   AND ai.source IN ('embedded', 'folder', 'sidecar')
                   AND ai.image_hash IS NOT NULL AND TRIM(ai.image_hash) != ''
             ),
             scan_cover_source = (
                 SELECT ai.source FROM artwork_items ai
                 WHERE ai.entity_kind = 'album' AND ai.entity_id = releases.id
                   AND ai.source IN ('embedded', 'folder', 'sidecar')
                   AND ai.image_hash IS NOT NULL AND TRIM(ai.image_hash) != ''
             )
         WHERE scan_cover_hash IS NULL
           AND EXISTS (
               SELECT 1 FROM artwork_items ai
               WHERE ai.entity_kind = 'album' AND ai.entity_id = releases.id
                 AND ai.source IN ('embedded', 'folder', 'sidecar')
                 AND ai.image_hash IS NOT NULL AND TRIM(ai.image_hash) != ''
           )",
        [],
    );

    let has_engine_artwork: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='engine_artwork')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if has_engine_artwork {
        let _ = conn.execute(
            "UPDATE releases
             SET scan_cover_hash = (
                     SELECT ea.etag FROM engine_artwork ea WHERE ea.release_id = releases.id
                 ),
                 scan_cover_source = COALESCE(scan_cover_source, 'scan_etag')
             WHERE scan_cover_hash IS NULL
               AND EXISTS (SELECT 1 FROM engine_artwork ea WHERE ea.release_id = releases.id)
               AND NOT EXISTS (
                   SELECT 1 FROM artwork_items ai
                   WHERE ai.entity_kind = 'album' AND ai.entity_id = releases.id
                     AND (ai.source LIKE 'external:%' OR ai.source = 'user_override')
               )",
            [],
        );
    }
    Ok(())
}

pub fn epoch_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn normalize_path_for_prefix(raw: &str) -> String {
    let mut s = raw.trim().replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/UNC/") {
        s = format!("//{rest}");
    } else if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    #[cfg(windows)]
    {
        s = s.to_ascii_lowercase();
    }
    s
}

pub fn path_under_root(track_folder: &str, root_folder: &str) -> bool {
    let tf = normalize_path_for_prefix(track_folder);
    let rf = normalize_path_for_prefix(root_folder);
    if tf.is_empty() || rf.is_empty() {
        return false;
    }
    if tf == rf {
        return true;
    }
    if rf == "/" {
        return tf.starts_with('/');
    }
    tf.starts_with(&format!("{rf}/"))
}

pub fn get_enrichment_config(conn: &Connection) -> Result<(bool, bool, u32)> {
    conn.query_row(
        "SELECT enabled, user_paused, min_local_artwork_px FROM enrichment_config WHERE id = 1",
        [],
        |r| {
            Ok((
                r.get::<_, i64>(0)? != 0,
                r.get::<_, i64>(1)? != 0,
                r.get::<_, i64>(2)?.max(64) as u32,
            ))
        },
    )
    .optional()
    .map(|opt| opt.unwrap_or((true, false, 500)))
}

pub fn get_strict_track_auto_apply(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT strict_track_auto_apply FROM enrichment_config WHERE id = 1",
        [],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .ok()
    .flatten()
    .map(|v| v != 0)
    .unwrap_or(true)
}

pub fn set_enrichment_config(
    conn: &Connection,
    enabled: Option<bool>,
    user_paused: Option<bool>,
) -> Result<()> {
    let (cur_enabled, cur_paused, _) = get_enrichment_config(conn)?;
    let next_enabled = enabled.unwrap_or(cur_enabled);
    let next_paused = user_paused.unwrap_or(cur_paused);
    conn.execute(
        "UPDATE enrichment_config
         SET enabled = ?1, user_paused = ?2, updated_at = CURRENT_TIMESTAMP
         WHERE id = 1",
        params![i64::from(next_enabled), i64::from(next_paused)],
    )?;
    Ok(())
}

fn normalize_acoustid_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 256
        || trimmed.chars().any(|c| c.is_control())
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn read_bounded_acoustid_key_file(path: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let mut raw = String::new();
    file.take(513).read_to_string(&mut raw).ok()?;
    normalize_acoustid_key(&raw)
}

pub fn resolve_acoustid_api_key(
    conn: &Connection,
    data_dir: Option<&std::path::Path>,
) -> Option<String> {
    if let Ok(env_val) = std::env::var("CADENCE_ACOUSTID_API_KEY") {
        if let Some(key) = normalize_acoustid_key(&env_val) {
            return Some(key);
        }
    }
    if let Some(file_path) = std::env::var_os("CADENCE_ACOUSTID_API_KEY_FILE") {
        if let Some(key) = read_bounded_acoustid_key_file(std::path::Path::new(&file_path)) {
            return Some(key);
        }
    }
    if let Some(dir) = data_dir {
        if let Some(key) = read_bounded_acoustid_key_file(&dir.join("acoustid-api-key")) {
            return Some(key);
        }
    }
    let db_val: Option<String> = conn
        .query_row(
            "SELECT acoustid_api_key FROM enrichment_config WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .flatten();
    db_val.as_deref().and_then(normalize_acoustid_key)
}

pub fn set_acoustid_api_key(conn: &Connection, raw_key: Option<&str>) -> Result<()> {
    let normalized = raw_key.map(str::trim).filter(|s| !s.is_empty());
    if let Some(key) = normalized {
        if key.len() > 256 || key.chars().any(|c| c.is_control()) {
            return Err(rusqlite::Error::InvalidParameterName(
                "Invalid AcoustID API key".to_string(),
            ));
        }
    }
    conn.execute(
        "UPDATE enrichment_config
         SET acoustid_api_key = ?1, updated_at = CURRENT_TIMESTAMP
         WHERE id = 1",
        params![normalized],
    )?;
    Ok(())
}

pub fn record_user_action(
    tx: &Transaction,
    entity_type: &str,
    entity_id: &str,
    field_name: &str,
    action: &str,
    previous_value: Option<&str>,
    new_value: Option<&str>,
    actor: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO metadata_user_actions
            (entity_type, entity_id, field_name, action, previous_value, new_value, actor)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            entity_type,
            entity_id,
            field_name,
            action,
            previous_value,
            new_value,
            actor
        ],
    )?;
    Ok(())
}

pub fn is_entity_or_field_user_locked(
    conn: &Connection,
    entity_type: &str,
    entity_id: &str,
    field_name: &str,
) -> Result<bool> {
    let overlay_locked: bool = conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM metadata_overlays
            WHERE entity_type = ?1 AND entity_id = ?2
              AND (field_name = ?3 OR field_name = '*')
              AND (origin = 'user' OR locked = 1)
        )",
        params![entity_type, entity_id, field_name],
        |r| r.get(0),
    )?;
    if overlay_locked {
        return Ok(true);
    }

    let latest_action: Option<String> = conn
        .query_row(
            "SELECT action FROM metadata_user_actions
             WHERE entity_type = ?1 AND entity_id = ?2
               AND (field_name = ?3 OR field_name = '*')
             ORDER BY id DESC LIMIT 1",
            params![entity_type, entity_id, field_name],
            |r| r.get(0),
        )
        .optional()?;
    Ok(matches!(
        latest_action.as_deref(),
        Some("manual_edit" | "revert_to_file" | "lock_file_tags" | "reject_auto" | "commit_to_file")
    ))
}

pub fn mark_curate_queue_projection_stale(tx: &Transaction, release_id: &str) -> Result<()> {
    let has_tables: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='curate_queue_projection')
            AND EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='curate_identity_tracks')
            AND EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='curate_identity_discs')",
        [],
        |r| r.get(0),
    )?;
    if !has_tables {
        return Ok(());
    }
    tx.execute(
        "UPDATE curate_queue_projection
         SET stale = 1
         WHERE edition_id IN (
            SELECT DISTINCT d.edition_id
            FROM curate_identity_tracks cit
            JOIN curate_identity_discs d ON d.id = cit.disc_id
            JOIN tracks t ON t.id = cit.local_track_id
            WHERE t.release_id = ?1
         )",
        params![release_id],
    )?;
    Ok(())
}

pub fn compute_release_raw_signature(conn: &Connection, release_id: &str) -> Result<Option<String>> {
    let rel: Option<(String, String, Option<i64>)> = conn
        .query_row(
            "SELECT title, artist_credit, release_year FROM releases WHERE id = ?1",
            params![release_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((rel_title, rel_artist, rel_year)) = rel else {
        return Ok(None);
    };
    let mut stmt = conn.prepare(
        "SELECT id, title, artist_credit, COALESCE(album_artist, ''), COALESCE(track_number, 0),
                COALESCE(disc_number, 1), ROUND(duration_secs, 1), COALESCE(release_year, 0)
         FROM tracks
         WHERE release_id = ?1 AND is_online != 0
         ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![release_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, f64>(6)?,
            r.get::<_, i64>(7)?,
        ))
    })?;
    let mut hasher = Sha256::new();
    hasher.update(rel_title.as_bytes());
    hasher.update(b"\0");
    hasher.update(rel_artist.as_bytes());
    hasher.update(b"\0");
    hasher.update(rel_year.unwrap_or(0).to_le_bytes());
    let mut track_count = 0usize;
    for row in rows {
        let (id, title, artist, album_artist, trk, disc, dur, year) = row?;
        track_count += 1;
        hasher.update(id.as_bytes());
        hasher.update(b"\0");
        hasher.update(title.as_bytes());
        hasher.update(b"\0");
        hasher.update(artist.as_bytes());
        hasher.update(b"\0");
        hasher.update(album_artist.as_bytes());
        hasher.update(trk.to_le_bytes());
        hasher.update(disc.to_le_bytes());
        hasher.update(dur.to_le_bytes());
        hasher.update(year.to_le_bytes());
    }
    if track_count == 0 {
        return Ok(None);
    }
    Ok(Some(format!("{:x}", hasher.finalize())))
}

fn is_ignored_artist_name(name: &str) -> bool {
    super::matcher::is_missing_track_artist(name)
        || name.trim().eq_ignore_ascii_case("unknown composer")
}

fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        params![table],
        |r| r.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

pub(super) fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
        params![table, column],
        |r| r.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

struct ActiveCreditOverlay {
    value_text: Option<String>,
    origin: String,
    provider: Option<String>,
    locked: bool,
    structured_credits_json: Option<String>,
}

fn load_active_credit_overlay(
    conn: &Connection,
    entity_type: &str,
    entity_id: &str,
    field_name: &str,
    has_structured_col: bool,
) -> Result<Option<ActiveCreditOverlay>> {
    let sql = if has_structured_col {
        "SELECT value_text, origin, provider, locked, structured_credits_json
         FROM metadata_overlays
         WHERE entity_type = ?1 AND entity_id = ?2 AND field_name = ?3
         LIMIT 1"
    } else {
        "SELECT value_text, origin, provider, locked, NULL
         FROM metadata_overlays
         WHERE entity_type = ?1 AND entity_id = ?2 AND field_name = ?3
         LIMIT 1"
    };
    conn.query_row(sql, params![entity_type, entity_id, field_name], |r| {
        Ok(ActiveCreditOverlay {
            value_text: r.get(0)?,
            origin: r.get(1)?,
            provider: r.get(2)?,
            locked: r.get::<_, i64>(3)? != 0,
            structured_credits_json: r.get(4)?,
        })
    })
    .optional()
}

fn resolve_or_upsert_canonical_artist(
    conn: &Connection,
    credit: &super::matcher::StructuredArtistCredit,
) -> Result<Option<(String, bool)>> {
    let trimmed_name = credit.name.trim();
    if trimmed_name.is_empty() || is_ignored_artist_name(trimmed_name) {
        return Ok(None);
    }

    let mbid_clean = credit.mbid.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let apple_clean = credit
        .apple_artist_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let sort_clean = credit
        .sort_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let alias_norm = crate::db::DbOperations::normalize_artist_alias(trimmed_name);

    let mut matched_id: Option<String> = None;
    if let Some(mbid) = mbid_clean {
        matched_id = conn
            .query_row(
                "SELECT id FROM canonical_artists WHERE mbid = ?1 LIMIT 1",
                params![mbid],
                |r| r.get(0),
            )
            .optional()?;
    }
    if matched_id.is_none() {
        if let Some(apple_id) = apple_clean {
            matched_id = conn
                .query_row(
                    "SELECT id FROM canonical_artists WHERE apple_artist_id = ?1 LIMIT 1",
                    params![apple_id],
                    |r| r.get(0),
                )
                .optional()?;
        }
    }
    if matched_id.is_none() && !alias_norm.is_empty() {
        matched_id = conn
            .query_row(
                "SELECT canonical_artist_id FROM artist_aliases WHERE alias_norm = ?1 LIMIT 1",
                params![alias_norm],
                |r| r.get(0),
            )
            .optional()?;
    }
    if matched_id.is_none() {
        matched_id = conn
            .query_row(
                "SELECT id FROM canonical_artists WHERE LOWER(TRIM(name)) = LOWER(TRIM(?1)) LIMIT 1",
                params![trimmed_name],
                |r| r.get(0),
            )
            .optional()?;
    }

    if let Some(existing_id) = matched_id {
        if let Some(mbid) = mbid_clean {
            conn.execute(
                "UPDATE canonical_artists
                 SET mbid = ?2
                 WHERE id = ?1
                   AND (mbid IS NULL OR TRIM(mbid) = '')
                   AND NOT EXISTS (
                       SELECT 1 FROM canonical_artists other
                       WHERE other.mbid = ?2 AND other.id != ?1
                   )",
                params![existing_id, mbid],
            )?;
        }
        if let Some(apple_id) = apple_clean {
            conn.execute(
                "UPDATE canonical_artists
                 SET apple_artist_id = ?2
                 WHERE id = ?1
                   AND (apple_artist_id IS NULL OR TRIM(apple_artist_id) = '')
                   AND NOT EXISTS (
                       SELECT 1 FROM canonical_artists other
                       WHERE other.apple_artist_id = ?2 AND other.id != ?1
                   )",
                params![existing_id, apple_id],
            )?;
        }
        if let Some(sort_name) = sort_clean {
            conn.execute(
                "UPDATE canonical_artists
                 SET sort_name = ?2
                 WHERE id = ?1
                   AND (sort_name IS NULL OR TRIM(sort_name) = '')",
                params![existing_id, sort_name],
            )?;
        }
        if !alias_norm.is_empty() {
            conn.execute(
                "INSERT OR IGNORE INTO artist_aliases (alias_norm, canonical_artist_id) VALUES (?1, ?2)",
                params![alias_norm, existing_id],
            )?;
        }
        return Ok(Some((existing_id, false)));
    }

    let new_id = format!("art-{}", uuid::Uuid::new_v4().simple());
    let now = chrono::Utc::now().to_rfc3339();
    let primary_role = if credit.role.trim().is_empty() {
        "Performer"
    } else {
        credit.role.trim()
    };
    let sort_val = sort_clean.unwrap_or(trimmed_name);
    let inserted = conn.execute(
        "INSERT INTO canonical_artists
            (id, name, sort_name, mbid, apple_artist_id, primary_role, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(name) DO NOTHING",
        params![
            new_id,
            trimmed_name,
            sort_val,
            mbid_clean,
            apple_clean,
            primary_role,
            now
        ],
    )?;

    let (final_id, was_created) = if inserted > 0 {
        (new_id, true)
    } else {
        let existing_id: String = conn.query_row(
            "SELECT id FROM canonical_artists WHERE name = ?1 LIMIT 1",
            params![trimmed_name],
            |r| r.get(0),
        )?;
        (existing_id, false)
    };

    if !alias_norm.is_empty() {
        conn.execute(
            "INSERT OR IGNORE INTO artist_aliases (alias_norm, canonical_artist_id) VALUES (?1, ?2)",
            params![alias_norm, final_id],
        )?;
    }

    Ok(Some((final_id, was_created)))
}

struct DesiredTrackCredit {
    credit: super::matcher::StructuredArtistCredit,
    origin: &'static str,
    provider: Option<String>,
    locked: bool,
}

fn overlay_provenance(ov: &ActiveCreditOverlay) -> (&'static str, Option<String>, bool) {
    let is_user_locked = ov.origin == "user" || ov.locked;
    let origin = if is_user_locked {
        "user_overlay"
    } else {
        "auto_overlay"
    };
    let provider = ov
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (origin, provider, is_user_locked)
}

/// Reconciles `track_artist_credits` and `canonical_artists` for a single track from raw tags +
/// active `metadata_overlays`, inside the caller's active transaction or connection.
pub fn reconcile_track_effective_credits(conn: &Connection, track_id: &str) -> Result<Vec<String>> {
    // A top-level SAVEPOINT starts as DEFERRED. Under WAL a concurrent writer
    // can invalidate the read snapshot before our first write (BUSY_SNAPSHOT).
    // Reserve the writer before reading; nested callers retain their transaction.
    if conn.is_autocommit() {
        let tx = Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        let result = reconcile_track_effective_credits(&tx, track_id)?;
        tx.commit()?;
        return Ok(result);
    }
    if !table_exists(conn, "tracks")
        || !table_exists(conn, "canonical_artists")
        || !table_exists(conn, "track_artist_credits")
    {
        return Ok(Vec::new());
    }

    conn.execute_batch("SAVEPOINT reconcile_track_credits_sp")?;
    let res = (|| -> Result<Vec<String>> {
        let raw_row: Option<(
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        )> = conn
            .query_row(
                "SELECT t.artist_credit, t.album_artist, t.composer, t.release_id, t.musicbrainz_recording_id,
                        r.artist_credit, r.composer_name
                 FROM tracks t
                 LEFT JOIN releases r ON r.id = t.release_id
                 WHERE t.id = ?1",
                params![track_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()?;

        let Some((
            raw_t_artist,
            raw_t_album_artist,
            raw_t_composer,
            raw_release_id,
            _raw_mb_rec_id,
            raw_r_artist,
            raw_r_composer,
        )) = raw_row
        else {
            return Ok(Vec::new());
        };

        let has_overlays = table_exists(conn, "metadata_overlays");
        let has_structured_col =
            has_overlays && column_exists(conn, "metadata_overlays", "structured_credits_json");

        let ov_trk_artist = if has_overlays {
            load_active_credit_overlay(conn, "track", track_id, "track_artist", has_structured_col)?
        } else {
            None
        };
        let release_id_clean = raw_release_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (ov_album_artist, ov_composer) = if has_overlays {
            if let Some(rid) = release_id_clean {
                (
                    load_active_credit_overlay(conn, "release", rid, "album_artist", false)?,
                    load_active_credit_overlay(conn, "release", rid, "composer", false)?,
                )
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        let mut desired: Vec<DesiredTrackCredit> = Vec::new();
        let mut next_order = 0u32;

        // 1. Performers (Primary / Featured)
        let winning_ov_trk = ov_trk_artist.as_ref().filter(|ov| {
            ov.value_text
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
                || ov
                    .structured_credits_json
                    .as_deref()
                    .is_some_and(|j| !j.trim().is_empty())
        });

        let (perf_val, perf_structured_json, perf_origin, perf_provider, perf_locked) =
            if let Some(ov) = winning_ov_trk {
                let (origin, provider, locked) = overlay_provenance(ov);
                (
                    ov.value_text
                        .as_deref()
                        .map(str::trim)
                        .unwrap_or_default()
                        .to_string(),
                    ov.structured_credits_json.as_deref(),
                    origin,
                    provider,
                    locked,
                )
            } else {
                (
                    raw_t_artist.trim().to_string(),
                    None,
                    "file_tag",
                    None,
                    false,
                )
            };

        let parsed_structured: Option<Vec<super::matcher::StructuredArtistCredit>> =
            perf_structured_json
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|json_str| {
                    serde_json::from_str::<Vec<super::matcher::StructuredArtistCredit>>(json_str).ok()
                })
                .map(|vec| {
                    vec.into_iter()
                        .filter(|c| !c.name.trim().is_empty() && !is_ignored_artist_name(&c.name))
                        .collect::<Vec<_>>()
                })
                .filter(|vec| !vec.is_empty());

        if let Some(structured_list) = parsed_structured {
            for mut sc in structured_list {
                sc.name = sc.name.trim().to_string();
                if sc.role.trim().is_empty() {
                    sc.role = "Primary".to_string();
                }
                sc.order = next_order;
                next_order += 1;
                desired.push(DesiredTrackCredit {
                    credit: sc,
                    origin: perf_origin,
                    provider: perf_provider.clone(),
                    locked: perf_locked,
                });
            }
        } else {
            for (name, role, join_phrase, _) in
                crate::db::DbOperations::split_multi_artist_credits(&perf_val, None)
            {
                if is_ignored_artist_name(&name) {
                    continue;
                }
                desired.push(DesiredTrackCredit {
                    credit: super::matcher::StructuredArtistCredit {
                        name: name.trim().to_string(),
                        sort_name: None,
                        mbid: None,
                        apple_artist_id: None,
                        role,
                        join_phrase,
                        order: next_order,
                    },
                    origin: perf_origin,
                    provider: perf_provider.clone(),
                    locked: perf_locked,
                });
                next_order += 1;
            }
        }

        // 2. Composer
        let winning_ov_comp = ov_composer.as_ref().filter(|ov| {
            ov.value_text
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
        });
        let raw_comp_fallback = raw_t_composer
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                raw_r_composer
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });
        let (comp_val_opt, comp_origin, comp_provider, comp_locked) =
            if let Some(ov) = winning_ov_comp {
                let (origin, provider, locked) = overlay_provenance(ov);
                (
                    ov.value_text
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                    origin,
                    provider,
                    locked,
                )
            } else {
                (
                    raw_comp_fallback.map(str::to_string),
                    "file_tag",
                    None,
                    false,
                )
            };
        if let Some(ref comp_str) = comp_val_opt {
            for (name, role, join_phrase, _) in
                crate::db::DbOperations::split_multi_artist_credits("", Some(comp_str))
            {
                if is_ignored_artist_name(&name) {
                    continue;
                }
                desired.push(DesiredTrackCredit {
                    credit: super::matcher::StructuredArtistCredit {
                        name: name.trim().to_string(),
                        sort_name: None,
                        mbid: None,
                        apple_artist_id: None,
                        role,
                        join_phrase,
                        order: next_order,
                    },
                    origin: comp_origin,
                    provider: comp_provider.clone(),
                    locked: comp_locked,
                });
                next_order += 1;
            }
        }

        // 3. AlbumArtist
        let winning_ov_aa = ov_album_artist.as_ref().filter(|ov| {
            ov.value_text
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
        });
        let raw_aa_fallback = raw_t_album_artist
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                raw_r_artist
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });
        let (aa_val_opt, aa_origin, aa_provider, aa_locked) = if let Some(ov) = winning_ov_aa {
            let (origin, provider, locked) = overlay_provenance(ov);
            (
                ov.value_text
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                origin,
                provider,
                locked,
            )
        } else {
            (raw_aa_fallback.map(str::to_string), "file_tag", None, false)
        };
        if let Some(ref aa_str) = aa_val_opt {
            if !is_ignored_artist_name(aa_str) && !super::matcher::is_va_artist(aa_str) {
                for (name, _, join_phrase, _) in
                    crate::db::DbOperations::split_multi_artist_credits(aa_str, None)
                {
                    let trimmed = name.trim();
                    if is_ignored_artist_name(trimmed) || super::matcher::is_va_artist(trimmed) {
                        continue;
                    }
                    let norm_tok = crate::db::DbOperations::normalize_artist_alias(trimmed);
                    let already_primary_or_composer = desired.iter().any(|existing| {
                        matches!(existing.credit.role.as_str(), "Primary" | "Composer")
                            && (existing.credit.name.eq_ignore_ascii_case(trimmed)
                                || (!norm_tok.is_empty()
                                    && crate::db::DbOperations::normalize_artist_alias(
                                        &existing.credit.name,
                                    ) == norm_tok))
                    });
                    if already_primary_or_composer {
                        continue;
                    }
                    desired.push(DesiredTrackCredit {
                        credit: super::matcher::StructuredArtistCredit {
                            name: trimmed.to_string(),
                            sort_name: None,
                            mbid: None,
                            apple_artist_id: None,
                            role: "AlbumArtist".to_string(),
                            join_phrase,
                            order: next_order,
                        },
                        origin: aa_origin,
                        provider: aa_provider.clone(),
                        locked: aa_locked,
                    });
                    next_order += 1;
                }
            }
        }

        let previous_artist_ids: HashSet<String> = {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT canonical_artist_id FROM track_artist_credits WHERE track_id = ?1",
            )?;
            let rows = stmt
                .query_map(params![track_id], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<HashSet<_>, _>>()?;
            rows
        };

        let mut resolved_rows: Vec<(
            String,
            String,
            String,
            i32,
            &'static str,
            Option<String>,
            bool,
        )> = Vec::new();
        let mut seen_pk: HashSet<(String, String)> = HashSet::new();
        let mut newly_linked_or_created: Vec<String> = Vec::new();
        let mut seen_newly_linked: HashSet<String> = HashSet::new();
        let mut all_linked_ids: Vec<String> = Vec::new();
        let mut seen_all_linked: HashSet<String> = HashSet::new();

        for item in desired {
            let Some((artist_id, was_created)) =
                resolve_or_upsert_canonical_artist(conn, &item.credit)?
            else {
                continue;
            };
            if seen_all_linked.insert(artist_id.clone()) {
                all_linked_ids.push(artist_id.clone());
            }
            if (was_created || !previous_artist_ids.contains(&artist_id))
                && seen_newly_linked.insert(artist_id.clone())
            {
                newly_linked_or_created.push(artist_id.clone());
            }
            if seen_pk.insert((artist_id.clone(), item.credit.role.clone())) {
                let order = resolved_rows.len() as i32;
                resolved_rows.push((
                    artist_id,
                    item.credit.role,
                    item.credit.join_phrase,
                    order,
                    item.origin,
                    item.provider,
                    item.locked,
                ));
            }
        }

        conn.execute(
            "DELETE FROM track_artist_credits WHERE track_id = ?1",
            params![track_id],
        )?;

        {
            let mut stmt = conn.prepare(
                "INSERT INTO track_artist_credits
                    (track_id, canonical_artist_id, role, join_phrase, credit_order, origin, provider, locked, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, CURRENT_TIMESTAMP)",
            )?;
            for (artist_id, role, join_phrase, order, origin, provider, locked) in resolved_rows {
                stmt.execute(params![
                    track_id,
                    artist_id,
                    role,
                    join_phrase,
                    order,
                    origin,
                    provider,
                    i64::from(locked)
                ])?;
            }
        }

        if table_exists(conn, "artwork_items") && table_exists(conn, "artwork_queue") {
            let now = epoch_secs();
            for artist_id in all_linked_ids {
                conn.execute(
                    "INSERT OR IGNORE INTO artwork_queue
                        (entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error)
                     SELECT 'artist', ?1, 30, 0, 0, ?2, NULL
                     WHERE NOT EXISTS (
                         SELECT 1 FROM artwork_items WHERE entity_kind = 'artist' AND entity_id = ?1
                     )
                       AND NOT EXISTS (
                         SELECT 1 FROM artwork_queue WHERE entity_kind = 'artist' AND entity_id = ?1
                     )",
                    params![artist_id, now],
                )?;
            }
        }

        Ok(newly_linked_or_created)
    })();

    match res {
        Ok(ids) => {
            conn.execute_batch("RELEASE SAVEPOINT reconcile_track_credits_sp")?;
            Ok(ids)
        }
        Err(err) => {
            let _ = conn.execute_batch(
                "ROLLBACK TO SAVEPOINT reconcile_track_credits_sp;
                 RELEASE SAVEPOINT reconcile_track_credits_sp;",
            );
            Err(err)
        }
    }
}

/// Reconciles `track_artist_credits` and `canonical_artists` for every track in a release,
/// inside the caller's active transaction or connection.
pub fn reconcile_release_effective_credits(
    conn: &Connection,
    release_id: &str,
) -> Result<Vec<String>> {
    if conn.is_autocommit() {
        let tx = Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        let result = reconcile_release_effective_credits(&tx, release_id)?;
        tx.commit()?;
        return Ok(result);
    }
    if !table_exists(conn, "tracks") {
        return Ok(Vec::new());
    }
    let rid = strip_core_release_prefix(release_id);
    conn.execute_batch("SAVEPOINT reconcile_release_credits_sp")?;
    let res = (|| -> Result<Vec<String>> {
        let track_ids: Vec<String> = {
            let mut stmt = conn.prepare(
                "SELECT id FROM tracks
                 WHERE release_id = ?1
                 ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC, id ASC",
            )?;
            let rows = stmt
                .query_map(params![rid], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows
        };

        let mut all_new = Vec::new();
        let mut seen = HashSet::new();
        for tid in track_ids {
            for aid in reconcile_track_effective_credits(conn, &tid)? {
                if seen.insert(aid.clone()) {
                    all_new.push(aid);
                }
            }
        }
        Ok(all_new)
    })();

    match res {
        Ok(ids) => {
            conn.execute_batch("RELEASE SAVEPOINT reconcile_release_credits_sp")?;
            Ok(ids)
        }
        Err(err) => {
            let _ = conn.execute_batch(
                "ROLLBACK TO SAVEPOINT reconcile_release_credits_sp;
                 RELEASE SAVEPOINT reconcile_release_credits_sp;",
            );
            Err(err)
        }
    }
}

pub fn sync_canonical_artists_from_tracks(conn: &Connection) -> Result<usize> {
    let track_ids: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT t.id
             FROM tracks t
             WHERE t.is_online != 0
               AND NOT EXISTS (
                   SELECT 1 FROM track_artist_credits tac WHERE tac.track_id = t.id
               )",
        )?;
        let mapped = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        mapped
    };

    let mut linked = 0usize;
    for track_id in track_ids {
        linked += reconcile_track_effective_credits(conn, &track_id)?.len();
    }

    Ok(linked)
}

pub fn seed_pending_albums_and_artwork(conn: &Connection) -> Result<(usize, usize)> {
    let artist_queue_before: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM artwork_queue WHERE entity_kind = 'artist'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let _ = sync_canonical_artists_from_tracks(conn)?;
    let artist_queue_after: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM artwork_queue WHERE entity_kind = 'artist'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(artist_queue_before);

    let release_ids: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT t.release_id
             FROM tracks t
             WHERE t.is_online != 0 AND t.release_id IS NOT NULL AND TRIM(t.release_id) != ''
             ORDER BY t.release_id",
        )?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows
    };

    let now = epoch_secs();
    let mut seeded_albums = 0usize;
    let mut seeded_artwork = artist_queue_after.saturating_sub(artist_queue_before) as usize;

    for release_id in release_ids {
        let Some(sig) = compute_release_raw_signature(conn, &release_id)? else {
            continue;
        };
        let existing: Option<(String, String)> = conn
            .query_row(
                "SELECT status, raw_signature FROM enrichment_album_state WHERE release_id = ?1",
                params![release_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let locked = is_entity_or_field_user_locked(conn, "release", &release_id, "*")?;
        match existing {
            None => {
                let status = if locked { "user_locked" } else { "pending" };
                conn.execute(
                    "INSERT INTO enrichment_album_state(release_id, status, raw_signature, next_retry_at)
                     VALUES (?1, ?2, ?3, 0)",
                    params![release_id, status, sig],
                )?;
                seeded_albums += 1;
            }
            Some((cur_status, cur_sig)) => {
                if cur_sig != sig && cur_status != "user_locked" && !locked {
                    conn.execute(
                        "DELETE FROM metadata_overlays
                         WHERE origin = 'auto'
                           AND locked = 0
                           AND (
                               (entity_type = 'release' AND entity_id = ?1)
                               OR (entity_type = 'track' AND entity_id IN (SELECT id FROM tracks WHERE release_id = ?1))
                           )
                           AND COALESCE(source_signature, '') != ?2",
                        params![release_id, sig],
                    )?;
                    let _ = reconcile_release_effective_credits(conn, &release_id)?;
                    conn.execute(
                        "UPDATE enrichment_album_state
                         SET status = 'pending', raw_signature = ?2, attempt_count = 0,
                             next_retry_at = 0, last_error = NULL, updated_at = CURRENT_TIMESTAMP
                         WHERE release_id = ?1",
                        params![release_id, sig],
                    )?;
                    seeded_albums += 1;
                }
            }
        }

        let needs_art: bool = conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM artwork_items WHERE entity_kind='album' AND entity_id=?1 AND status IN ('found', 'absent', 'user_override'))
                AND NOT EXISTS(SELECT 1 FROM artwork_queue WHERE entity_kind='album' AND entity_id=?1)",
            params![release_id],
            |r| r.get(0),
        )?;
        if needs_art {
            let has_local_cached: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM engine_artwork WHERE release_id=?1)",
                params![release_id],
                |r| r.get(0),
            )?;
            let priority = if has_local_cached { 30 } else { 10 };
            conn.execute(
                "INSERT OR IGNORE INTO artwork_queue(entity_kind, entity_id, priority, enqueued_at, next_retry_at)
                 VALUES('album', ?1, ?2, ?3, 0)",
                params![release_id, priority, now],
            )?;
            seeded_artwork += 1;
        }
    }

    // Seed artist artwork queue for canonical artists without resolved artwork yet.
    // Prioritize composers and album artists ahead of secondary performers.
    let artist_rows: Vec<(String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, COALESCE(primary_role, 'Performer'), name FROM canonical_artists
             WHERE COALESCE(TRIM(name), '') != ''
               AND (portrait_status IS NULL OR portrait_status = 'pending')",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .filter(|(_, _, name)| !is_ignored_artist_name(name))
            .map(|(id, role, _)| (id, role))
            .collect()
    };
    for (artist_id, primary_role) in artist_rows {
        let needs: bool = conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM artwork_items WHERE entity_kind='artist' AND entity_id=?1 AND status IN ('found', 'absent', 'user_override'))
                AND NOT EXISTS(SELECT 1 FROM artwork_queue WHERE entity_kind='artist' AND entity_id=?1)",
            params![artist_id],
            |r| r.get(0),
        )?;
        if needs {
            let priority = if matches!(primary_role.as_str(), "Composer" | "AlbumArtist") {
                40
            } else {
                50
            };
            conn.execute(
                "INSERT OR IGNORE INTO artwork_queue(entity_kind, entity_id, priority, enqueued_at, next_retry_at)
                 VALUES('artist', ?1, ?2, ?3, 0)",
                params![artist_id, priority, now],
            )?;
            seeded_artwork += 1;
        }
    }

    Ok((seeded_albums, seeded_artwork))
}

#[derive(Default)]
struct BucketCounts {
    releases: HashSet<String>,
    auto_applied: usize,
    needs_review: usize,
    no_match: usize,
    user_locked: usize,
    pending: usize,
    failed: usize,
    artwork_covered: usize,
}

#[derive(Default, Clone)]
struct TrackArtistBucketCounts {
    total_tracks: usize,
    known_track_artists: usize,
    missing_track_artists: usize,
    pending: usize,
    needs_review: usize,
    auto_applied: usize,
}

impl TrackArtistBucketCounts {
    fn record(&mut self, is_missing: bool, ets_status: Option<&str>) {
        self.total_tracks += 1;
        if is_missing {
            self.missing_track_artists += 1;
        } else {
            self.known_track_artists += 1;
        }
        match ets_status {
            Some("pending") => self.pending += 1,
            Some("needs_review") => self.needs_review += 1,
            Some("resolved_auto") => self.auto_applied += 1,
            _ => {}
        }
    }
}

fn pct(part: usize, total: usize) -> u8 {
    if total == 0 {
        return 0;
    }
    ((part * 100) / total).min(100) as u8
}

pub fn compute_enrichment_status(
    conn: &Connection,
    runtime_state: &str,
    cooldown_remaining_secs: Option<u64>,
    current_release_id: Option<String>,
    current_album_title: Option<String>,
    provider_gates: Vec<ProviderGateSnapshot>,
) -> Result<EnrichmentStatusResponse> {
    let (enabled, user_paused, _) = get_enrichment_config(conn)?;

    let mut roots_meta: Vec<(String, String, String, String)> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, mount_id, folder_path, display_name FROM watched_folders ORDER BY folder_path ASC",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })? {
            roots_meta.push(row?);
        }
    }

    let mut mount_counts: HashMap<String, usize> = HashMap::new();
    for (_, mount_id, _, _) in &roots_meta {
        *mount_counts.entry(mount_id.clone()).or_insert(0) += 1;
    }

    let matching_roots_for = |mount_id: &str, folder_path: &str| -> Vec<String> {
        let mut matched = Vec::new();
        for (folder_id, _, root_path, _) in &roots_meta {
            if path_under_root(folder_path, root_path) {
                matched.push(folder_id.clone());
            }
        }
        if matched.is_empty() {
            for (folder_id, root_mount_id, _, _) in &roots_meta {
                if root_mount_id == mount_id && mount_counts.get(root_mount_id) == Some(&1) {
                    matched.push(folder_id.clone());
                }
            }
        }
        matched
    };

    // Map each release to enrichment status & artwork covered flag
    let mut release_status: HashMap<String, String> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT release_id, CASE WHEN status='needs_review' AND next_retry_at>0
            AND proposal_json IS NULL AND last_error IS NOT NULL
            THEN 'pending' ELSE status END FROM enrichment_album_state")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (rid, st) = row?;
            release_status.insert(rid, st);
        }
    }

    let mut artwork_covered: HashSet<String> = HashSet::new();
    {
        let mut stmt = conn.prepare(
            "SELECT entity_id FROM artwork_items
             WHERE entity_kind = 'album' AND status IN ('found', 'found_stale', 'user_override')
             UNION
             SELECT release_id FROM engine_artwork",
        )?;
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            artwork_covered.insert(row?);
        }
    }

    let mut root_buckets: BTreeMap<String, HashSet<String>> = BTreeMap::new();
    let mut global_releases: HashSet<String> = HashSet::new();
    {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT release_id, mount_id, folder_path
             FROM tracks
             WHERE is_online != 0 AND release_id IS NOT NULL AND TRIM(release_id) != ''",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (release_id, mount_id, folder_path) = row?;
            global_releases.insert(release_id.clone());

            for folder_id in matching_roots_for(&mount_id, &folder_path) {
                root_buckets
                    .entry(folder_id)
                    .or_default()
                    .insert(release_id.clone());
            }
        }
    }

    let mut global_track_counts = TrackArtistBucketCounts::default();
    let mut root_track_counts: BTreeMap<String, TrackArtistBucketCounts> = BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT t.mount_id,
                    t.folder_path,
                    COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), TRIM(t.artist_credit), ''),
                    ets.status
             FROM tracks t
             LEFT JOIN metadata_overlays ov_trk_artist
                 ON ov_trk_artist.entity_type = 'track'
                AND ov_trk_artist.entity_id = t.id
                AND ov_trk_artist.field_name = 'track_artist'
             LEFT JOIN enrichment_track_state ets
                 ON ets.track_id = t.id
             WHERE t.is_online != 0",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })? {
            let (mount_id, folder_path, eff_artist, ets_status) = row?;
            let is_missing = super::matcher::is_missing_track_artist(&eff_artist);
            global_track_counts.record(is_missing, ets_status.as_deref());
            for folder_id in matching_roots_for(&mount_id, &folder_path) {
                root_track_counts
                    .entry(folder_id)
                    .or_default()
                    .record(is_missing, ets_status.as_deref());
            }
        }
    }

    let tally = |releases: &HashSet<String>| -> BucketCounts {
        let mut c = BucketCounts::default();
        c.releases = releases.clone();
        for rid in releases {
            match release_status.get(rid).map(String::as_str) {
                Some("auto_applied") => c.auto_applied += 1,
                Some("needs_review") => c.needs_review += 1,
                Some("no_match") => c.no_match += 1,
                Some("user_locked") => c.user_locked += 1,
                Some("failed") => c.failed += 1,
                _ => c.pending += 1,
            }
            if artwork_covered.contains(rid) {
                c.artwork_covered += 1;
            }
        }
        c
    };

    let mut artist_covered: HashSet<String> = HashSet::new();
    {
        let mut stmt = conn.prepare(
            "SELECT entity_id FROM artwork_items
             WHERE entity_kind = 'artist' AND status IN ('found', 'found_stale', 'user_override')
             UNION
             SELECT id FROM canonical_artists
             WHERE portrait_status IN ('enriched', 'manual_override')
               AND portrait_url IS NOT NULL AND TRIM(portrait_url) != ''",
        )?;
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            artist_covered.insert(row?);
        }
    }

    let mut artist_pending: HashSet<String> = HashSet::new();
    {
        let mut stmt = conn.prepare(
            "SELECT entity_id FROM artwork_queue WHERE entity_kind = 'artist'",
        )?;
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            artist_pending.insert(row?);
        }
    }

    let mut global_artists: HashSet<String> = HashSet::new();
    let mut root_artists: BTreeMap<String, HashSet<String>> = BTreeMap::new();
    let mut global_performer_artists: HashSet<String> = HashSet::new();
    let mut root_performer_artists: BTreeMap<String, HashSet<String>> = BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT tac.canonical_artist_id, ca.name, tac.role, t.mount_id, t.folder_path
             FROM track_artist_credits tac
             JOIN tracks t ON t.id = tac.track_id
             JOIN canonical_artists ca ON ca.id = tac.canonical_artist_id
             WHERE t.is_online != 0",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })? {
            let (artist_id, artist_name, role, mount_id, folder_path) = row?;
            if is_ignored_artist_name(&artist_name) {
                continue;
            }
            let is_performer = matches!(role.as_str(), "Primary" | "Featured" | "Performer");
            global_artists.insert(artist_id.clone());
            if is_performer {
                global_performer_artists.insert(artist_id.clone());
            }
            for fid in matching_roots_for(&mount_id, &folder_path) {
                root_artists
                    .entry(fid.clone())
                    .or_default()
                    .insert(artist_id.clone());
                if is_performer {
                    root_performer_artists
                        .entry(fid)
                        .or_default()
                        .insert(artist_id.clone());
                }
            }
        }
    }

    let tally_artists = |artists: &HashSet<String>| -> (usize, usize, u8, usize) {
        let total = artists.len();
        let covered = artists.iter().filter(|id| artist_covered.contains(*id)).count();
        let pending = artists.iter().filter(|id| artist_pending.contains(*id)).count();
        (total, covered, pct(covered, total), pending)
    };

    let (global_total_artists, global_artist_covered, global_artist_pct, global_artist_pending) =
        tally_artists(&global_artists);

    let global = tally(&global_releases);
    let global_total = global.releases.len();
    let global_covered =
        global.auto_applied + global.needs_review + global.no_match + global.user_locked;

    let mut roots = Vec::with_capacity(roots_meta.len());
    for (folder_id, _, path, display_name) in roots_meta {
        let set = root_buckets.get(&folder_id).cloned().unwrap_or_default();
        let b = tally(&set);
        let total = b.releases.len();
        let covered = b.auto_applied + b.needs_review + b.no_match + b.user_locked;
        let artist_set = root_artists.get(&folder_id).cloned().unwrap_or_default();
        let (root_total_artists, root_artist_covered, root_artist_pct, root_artist_pending) =
            tally_artists(&artist_set);
        let trk = root_track_counts
            .get(&folder_id)
            .cloned()
            .unwrap_or_default();
        let root_performers = root_performer_artists
            .get(&folder_id)
            .map_or(0, |s| s.len());
        roots.push(RootEnrichmentProgress {
            folder_id,
            display_name,
            path,
            total_albums: total,
            covered_albums: covered,
            coverage_percent: pct(covered, total),
            auto_applied_albums: b.auto_applied,
            needs_review_albums: b.needs_review,
            no_match_albums: b.no_match,
            user_locked_albums: b.user_locked,
            pending_albums: b.pending,
            failed_albums: b.failed,
            artwork_covered_albums: b.artwork_covered,
            artwork_coverage_percent: pct(b.artwork_covered, total),
            total_artists: root_total_artists,
            artist_artwork_covered: root_artist_covered,
            artist_artwork_coverage_percent: root_artist_pct,
            artist_artwork_pending: root_artist_pending,
            total_tracks: trk.total_tracks,
            known_track_artists: trk.known_track_artists,
            missing_track_artists: trk.missing_track_artists,
            track_artist_coverage_percent: pct(trk.known_track_artists, trk.total_tracks),
            track_artists_pending: trk.pending,
            track_artists_needs_review: trk.needs_review,
            track_artists_auto_applied: trk.auto_applied,
            performer_artists_count: root_performers,
        });
    }

    let artwork_pending_items: usize = conn
        .query_row("SELECT COUNT(*) FROM artwork_queue", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0)
        .max(0) as usize;

    let acoustid_configured = resolve_acoustid_api_key(conn, None).is_some();

    let effective_state = if !enabled {
        "disabled".to_string()
    } else if user_paused {
        "user_paused".to_string()
    } else if global.pending == 0
        && artwork_pending_items == 0
        && global_track_counts.pending == 0
    {
        "complete".to_string()
    } else {
        runtime_state.to_string()
    };

    Ok(EnrichmentStatusResponse {
        seed_error: None,
        state: effective_state,
        enabled,
        user_paused,
        cooldown_remaining_secs,
        current_release_id,
        current_album_title,
        total_albums: global_total,
        covered_albums: global_covered,
        coverage_percent: pct(global_covered, global_total),
        auto_applied_albums: global.auto_applied,
        needs_review_albums: global.needs_review,
        no_match_albums: global.no_match,
        user_locked_albums: global.user_locked,
        pending_albums: global.pending,
        failed_albums: global.failed,
        artwork_covered_albums: global.artwork_covered,
        artwork_coverage_percent: pct(global.artwork_covered, global_total),
        artwork_pending_items,
        total_artists: global_total_artists,
        artist_artwork_covered: global_artist_covered,
        artist_artwork_coverage_percent: global_artist_pct,
        artist_artwork_pending: global_artist_pending,
        total_tracks: global_track_counts.total_tracks,
        known_track_artists: global_track_counts.known_track_artists,
        missing_track_artists: global_track_counts.missing_track_artists,
        track_artist_coverage_percent: pct(
            global_track_counts.known_track_artists,
            global_track_counts.total_tracks,
        ),
        track_artists_pending: global_track_counts.pending,
        track_artists_needs_review: global_track_counts.needs_review,
        track_artists_auto_applied: global_track_counts.auto_applied,
        performer_artists_count: global_performer_artists.len(),
        acoustid_configured,
        provider_gates,
        roots,
    })
}

/// Read the persisted enrichment dispositions for online catalog entities.
/// Return one extra item so the caller can detect the final page without a count query.
pub fn list_enrichment_review_items(
    conn: &Connection,
    limit: u64,
    offset: i64,
) -> Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare(
        "WITH albums AS (
             SELECT e.release_id, CASE WHEN e.status='needs_review' AND e.next_retry_at>0 AND e.proposal_json IS NULL AND e.last_error IS NOT NULL THEN 'pending' ELSE e.status END AS status,
                    COALESCE(CASE WHEN json_valid(e.vetoes_json)
                         THEN json_extract(e.vetoes_json, '$[0].code') END,
                         CASE WHEN e.status IN ('failed','no_match') THEN e.status END) AS reason,
                    CASE WHEN e.status IN ('auto_applied','needs_review') AND json_valid(e.proposal_json)
                         THEN e.proposal_json END AS proposal
             FROM enrichment_album_state e
             WHERE EXISTS (SELECT 1 FROM tracks t WHERE t.release_id=e.release_id AND t.is_online != 0)
         )
         SELECT release_id, track_id, field, status, MIN(reason) AS reason
         FROM (
             SELECT release_id, NULL AS track_id, 'album' AS field, status, reason FROM albums
             UNION ALL
             SELECT t.release_id, t.id, 'track_artist', e.status,
                    COALESCE(e.reason_code, CASE WHEN e.status IN ('failed','no_match') THEN e.status END)
             FROM enrichment_track_state e JOIN tracks t ON t.id=e.track_id
             WHERE t.is_online != 0
             UNION
             SELECT a.release_id, NULL, field.value, 'needs_review', COALESCE(a.reason, 'field_review')
             FROM albums a, json_each(a.proposal, '$.reviewReleaseFields') field
             WHERE field.value IN ('album_artist','year','composer','genre')
             UNION
             SELECT a.release_id, t.id, field.value, 'needs_review',
                    COALESCE(CASE WHEN field.value='track_artist' THEN json_extract(p.value, '$.reviewReason') END,
                             a.reason, 'field_review')
             FROM albums a, json_each(a.proposal, '$.tracks') p
             JOIN tracks t ON t.id=json_extract(CASE WHEN p.type='object' THEN p.value ELSE '{}' END, '$.localTrackId') AND t.release_id=a.release_id
             JOIN json_each(CASE WHEN p.type='object' THEN p.value ELSE '{}' END, '$.reviewFields') field
             WHERE t.is_online != 0 AND field.value IN ('track_title','track_artist')
               AND (field.value!='track_artist' OR NOT EXISTS (SELECT 1 FROM enrichment_track_state e WHERE e.track_id=t.id))
         ) GROUP BY release_id, track_id, field, status ORDER BY release_id, field, track_id LIMIT ?1 OFFSET ?2",
    )?;
    let rows = stmt.query_map(params![limit + 1, offset], |row| {
        Ok(serde_json::json!({
            "releaseId": row.get::<_, String>(0)?,
            "trackId": row.get::<_, Option<String>>(1)?,
            "field": row.get::<_, String>(2)?,
            "status": row.get::<_, String>(3)?,
            "reason": row.get::<_, Option<String>>(4)?
        }))
    })?;
    rows.collect()
}

pub fn list_enrichment_albums(
    conn: &Connection,
    status_filter: Option<&str>,
    folder_id: Option<&str>,
    limit: usize,
    offset: usize,
) -> Result<Vec<EnrichmentAlbumSummary>> {
    let root_filter: Option<(String, String)> = if let Some(fid) = folder_id {
        conn.query_row(
            "SELECT mount_id, folder_path FROM watched_folders WHERE id = ?1",
            params![fid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
    } else {
        None
    };

    let mut stmt = conn.prepare(
        "SELECT r.id,
                COALESCE(ov_alb.value_text, r.title),
                COALESCE(ov_art.value_text, r.artist_credit),
                CASE WHEN e.status='needs_review' AND e.next_retry_at>0 AND e.proposal_json IS NULL AND e.last_error IS NOT NULL THEN 'pending' ELSE COALESCE(e.status, 'pending') END,
                e.provider,
                e.external_release_id,
                e.distance,
                e.runner_up_distance,
                COALESCE(e.vetoes_json, '[]'),
                EXISTS(SELECT 1 FROM metadata_overlays mo WHERE mo.entity_type='release' AND mo.entity_id=r.id AND mo.origin='user'),
                EXISTS(SELECT 1 FROM metadata_overlays mo WHERE mo.entity_type='release' AND mo.entity_id=r.id AND mo.origin='auto'),
                ai.status,
                ai.source,
                ai.width,
                ai.height,
                COALESCE(e.updated_at, r.created_at),
                r.folder_path,
                COALESCE(e.enrichment_route, 'standard'),
                r.scan_cover_hash
         FROM releases r
         LEFT JOIN enrichment_album_state e ON e.release_id = r.id
         LEFT JOIN metadata_overlays ov_alb ON ov_alb.entity_type='release' AND ov_alb.entity_id=r.id AND ov_alb.field_name='album'
         LEFT JOIN metadata_overlays ov_art ON ov_art.entity_type='release' AND ov_art.entity_id=r.id AND ov_art.field_name='album_artist'
         LEFT JOIN artwork_items ai ON ai.entity_kind='album' AND ai.entity_id=r.id
         WHERE EXISTS(SELECT 1 FROM tracks t WHERE t.release_id = r.id AND t.is_online != 0)
         ORDER BY COALESCE(e.updated_at, r.created_at) DESC, r.title ASC",
    )?;

    let mut out = Vec::new();
    let mut skipped = 0usize;
    let rows = stmt.query_map([], |r| {
        let vetoes_raw: String = r.get(8)?;
        let vetoes = serde_json::from_str::<Vec<serde_json::Value>>(&vetoes_raw).unwrap_or_default();
        Ok((
            EnrichmentAlbumSummary {
                release_id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                status: r.get(3)?,
                provider: r.get(4)?,
                external_release_id: r.get(5)?,
                distance: r.get(6)?,
                runner_up_distance: r.get(7)?,
                vetoes,
                has_user_overlay: r.get::<_, i64>(9)? != 0,
                has_auto_overlay: r.get::<_, i64>(10)? != 0,
                artwork_status: r.get(11)?,
                artwork_source: r.get(12)?,
                artwork_width: r.get::<_, Option<i64>>(13)?.map(|v| v.max(0) as u32),
                artwork_height: r.get::<_, Option<i64>>(14)?.map(|v| v.max(0) as u32),
                updated_at: r.get(15)?,
                enrichment_route: r.get(17)?,
                scan_cover_hash: r.get(18)?,
            },
            r.get::<_, String>(16)?,
        ))
    })?;

    for row in rows {
        let (item, folder_path) = row?;
        if let Some(st) = status_filter {
            if st == "user_overlay" {
                if !item.has_user_overlay && item.status != "user_locked" {
                    continue;
                }
            } else if item.status != st {
                continue;
            }
        }
        if let Some((_, ref root_path)) = root_filter {
            if !path_under_root(&folder_path, root_path) {
                continue;
            }
        }
        if skipped < offset {
            skipped += 1;
            continue;
        }
        out.push(item);
        if out.len() >= limit {
            break;
        }
    }

    Ok(out)
}

struct RawReleaseBaseline {
    raw_title: String,
    raw_artist: String,
    raw_album_artist: Option<String>,
    raw_year: Option<i64>,
    raw_composer: Option<String>,
    raw_genre: Option<String>,
}

fn clean_raw_genre(trk_genre: Option<String>, rel_genre_tags: Option<String>) -> Option<String> {
    if let Some(g) = trk_genre.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return Some(g);
    }
    let raw = rel_genre_tags?.trim().to_string();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with('[') {
        if let Ok(arr) = serde_json::from_str::<Vec<String>>(&raw) {
            return arr.into_iter().map(|s| s.trim().to_string()).find(|s| !s.is_empty());
        }
    }
    Some(raw)
}

fn load_raw_release_baseline(conn: &Connection, rid: &str) -> Result<Option<RawReleaseBaseline>> {
    let rel: Option<(String, String, Option<i64>, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT title, artist_credit, release_year, composer_name, genre_tags FROM releases WHERE id = ?1",
            params![rid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((rel_title, rel_artist, rel_year, rel_composer, rel_genre)) = rel else {
        return Ok(None);
    };
    let trk: (Option<String>, Option<String>, Option<String>, Option<String>, Option<i64>) = conn.query_row(
        "SELECT
            (SELECT album_title FROM tracks WHERE release_id = ?1 AND is_online != 0 AND TRIM(COALESCE(album_title, '')) != '' ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC LIMIT 1),
            (SELECT album_artist FROM tracks WHERE release_id = ?1 AND is_online != 0 AND TRIM(COALESCE(album_artist, '')) != '' ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC LIMIT 1),
            (SELECT composer FROM tracks WHERE release_id = ?1 AND is_online != 0 AND TRIM(COALESCE(composer, '')) != '' ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC LIMIT 1),
            (SELECT genre FROM tracks WHERE release_id = ?1 AND is_online != 0 AND TRIM(COALESCE(genre, '')) != '' ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC LIMIT 1),
            (SELECT release_year FROM tracks WHERE release_id = ?1 AND is_online != 0 AND release_year IS NOT NULL ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC LIMIT 1)",
        params![rid],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let raw_title = trk
        .0
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(rel_title);
    let raw_album_artist = trk
        .1
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let trimmed = rel_artist.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        });
    let raw_composer = trk
        .2
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| rel_composer.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
    let raw_genre = clean_raw_genre(trk.3, rel_genre);
    let raw_year = trk.4.or(rel_year);
    Ok(Some(RawReleaseBaseline {
        raw_title,
        raw_artist: rel_artist,
        raw_album_artist,
        raw_year,
        raw_composer,
        raw_genre,
    }))
}

pub fn get_enrichment_album_detail(
    conn: &Connection,
    release_id: &str,
) -> Result<Option<EnrichmentAlbumDetail>> {
    let rid = strip_core_release_prefix(release_id);
    let Some(raw) = load_raw_release_baseline(conn, rid)? else {
        return Ok(None);
    };
    let RawReleaseBaseline {
        raw_title,
        raw_artist,
        raw_album_artist,
        raw_year,
        raw_composer,
        raw_genre,
    } = raw;

    let state_row: Option<(
        String,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<f64>,
        String,
        Option<String>,
        String,
        Option<String>,
    )> = conn
        .query_row(
            "SELECT status, provider, external_release_id, distance, runner_up_distance, vetoes_json, proposal_json, COALESCE(enrichment_route, 'standard'), folder_evidence_json
             FROM enrichment_album_state WHERE release_id = ?1",
            params![rid],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            },
        )
        .optional()?;

    let scan_cover_hash: Option<String> = conn
        .query_row(
            "SELECT scan_cover_hash FROM releases WHERE id = ?1",
            params![rid],
            |r| r.get(0),
        )
        .optional()?
        .flatten();

    let (
        status,
        provider,
        external_release_id,
        distance,
        runner_up_distance,
        vetoes,
        proposal,
        enrichment_route,
        folder_evidence,
    ) = if let Some((st, prov, ext, d, r_d, vetoes_s, prop_s, route_s, fe_s)) = state_row {
        (
            st,
            prov,
            ext,
            d,
            r_d,
            serde_json::from_str::<Vec<serde_json::Value>>(&vetoes_s).unwrap_or_default(),
            prop_s.and_then(|p| serde_json::from_str::<serde_json::Value>(&p).ok()),
            route_s,
            fe_s.and_then(|f| serde_json::from_str::<serde_json::Value>(&f).ok()),
        )
    } else {
        (
            "pending".into(),
            None,
            None,
            None,
            None,
            Vec::new(),
            None,
            "standard".into(),
            None,
        )
    };

    let mut tracks = Vec::new();
    let mut track_ids = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT t.id, t.title, t.artist_credit, t.album_artist, t.track_number, t.disc_number, t.duration_secs, t.release_year,
                    CASE WHEN e.status IN ('needs_review', 'resolved_auto') AND json_valid(e.proposal_json)
                         THEN json_extract(e.proposal_json, '$.wikimediaCredit') END,
                    CASE WHEN e.status IN ('needs_review', 'resolved_auto') AND json_valid(e.proposal_json)
                         THEN json_extract(e.proposal_json, '$.qwenCredit') END
             FROM tracks t LEFT JOIN enrichment_track_state e ON e.track_id=t.id
             WHERE t.release_id = ?1 AND t.is_online != 0
             ORDER BY COALESCE(t.disc_number, 1) ASC, COALESCE(t.track_number, 0) ASC, t.title ASC",
        )?;
        for row in stmt.query_map(params![rid], |r| {
            Ok(RawTrackSummary {
                track_id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                album_artist: r.get(3)?,
                track_number: r.get::<_, Option<i64>>(4)?.map(|v| v.max(0) as u32),
                disc_number: r.get::<_, Option<i64>>(5)?.map(|v| v.max(0) as u32),
                duration_secs: r.get(6)?,
                release_year: r.get(7)?,
                wikimedia_credit: r.get::<_, Option<String>>(8)?.and_then(|json| serde_json::from_str(&json).ok()),
                qwen_credit: r.get::<_, Option<String>>(9)?.and_then(|json| serde_json::from_str(&json).ok()),
            })
        })? {
            let t = row?;
            track_ids.push(t.track_id.clone());
            tracks.push(t);
        }
    }

    let mut overlays = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, updated_at
             FROM metadata_overlays
             WHERE (entity_type = 'release' AND entity_id = ?1)
                OR (entity_type = 'track' AND entity_id IN (SELECT id FROM tracks WHERE release_id = ?1))
             ORDER BY entity_type ASC, entity_id ASC, field_name ASC",
        )?;
        for row in stmt.query_map(params![rid], |r| {
            Ok(OverlayRecord {
                entity_type: r.get(0)?,
                entity_id: r.get(1)?,
                field_name: r.get(2)?,
                value_text: r.get(3)?,
                origin: r.get(4)?,
                provider: r.get(5)?,
                confidence: r.get(6)?,
                distance: r.get(7)?,
                locked: r.get::<_, i64>(8)? != 0,
                updated_at: r.get(9)?,
            })
        })? {
            overlays.push(row?);
        }
    }

    let art_row: Option<(String, Option<String>, Option<i64>, Option<i64>, String)> = conn
        .query_row(
            "SELECT status, source, width, height, trace_json
             FROM artwork_items WHERE entity_kind = 'album' AND entity_id = ?1",
            params![rid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let (artwork_status, artwork_source, artwork_width, artwork_height, artwork_trace) =
        if let Some((st, src, w, h, trace_s)) = art_row {
            (
                Some(st),
                src,
                w.map(|v| v.max(0) as u32),
                h.map(|v| v.max(0) as u32),
                serde_json::from_str::<Vec<serde_json::Value>>(&trace_s).unwrap_or_default(),
            )
        } else {
            (None, None, None, None, Vec::new())
        };

    let pending_art_row: Option<(Option<String>, i64, Option<String>)> = conn
        .query_row(
            "SELECT override_url, attempts, last_error
             FROM artwork_queue WHERE entity_kind = 'album' AND entity_id = ?1",
            params![rid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (pending_artwork_url, pending_artwork_attempts, pending_artwork_error) =
        match pending_art_row {
            Some((Some(url), attempts, last_err)) if !url.trim().is_empty() => (
                Some(url.trim().to_string()),
                Some(attempts.max(0) as u32),
                last_err.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            ),
            _ => (None, None, None),
        };

    let mut user_actions = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, entity_type, entity_id, field_name, action, previous_value, new_value, actor, created_at
             FROM metadata_user_actions
             WHERE (entity_type = 'release' AND entity_id = ?1)
                OR (entity_type = 'track' AND entity_id IN (SELECT id FROM tracks WHERE release_id = ?1))
             ORDER BY id DESC LIMIT 100",
        )?;
        for row in stmt.query_map(params![rid], |r| {
            Ok(UserActionRecord {
                id: r.get(0)?,
                entity_type: r.get(1)?,
                entity_id: r.get(2)?,
                field_name: r.get(3)?,
                action: r.get(4)?,
                previous_value: r.get(5)?,
                new_value: r.get(6)?,
                actor: r.get(7)?,
                created_at: r.get(8)?,
            })
        })? {
            user_actions.push(row?);
        }
    }

    Ok(Some(EnrichmentAlbumDetail {
        release_id: rid.to_string(),
        raw_title,
        raw_artist,
        raw_album_artist,
        raw_year,
        raw_composer,
        raw_genre,
        status,
        provider,
        external_release_id,
        distance,
        runner_up_distance,
        vetoes,
        proposal,
        overlays,
        tracks,
        artwork_status,
        artwork_source,
        artwork_width,
        artwork_height,
        artwork_trace,
        pending_artwork_url,
        pending_artwork_attempts,
        pending_artwork_error,
        user_actions,
        enrichment_route,
        folder_evidence,
        scan_cover_hash,
    }))
}

fn clear_auto_populated_recording_mbid_if_unlocked(tx: &Transaction, track_id: &str) -> Result<()> {
    if !table_exists(tx, "enrichment_track_state") {
        return Ok(());
    }
    tx.execute(
        "UPDATE tracks
         SET musicbrainz_recording_id = NULL
         WHERE id = ?1
           AND musicbrainz_recording_id IS NOT NULL
           AND EXISTS (
               SELECT 1 FROM enrichment_track_state ets
               WHERE ets.track_id = tracks.id
                 AND ets.matched_recording_id = tracks.musicbrainz_recording_id
                 AND ets.resolution_route != 'mb_recording_id'
                 AND ets.status != 'user_locked'
           )",
        params![track_id],
    )?;
    Ok(())
}

pub fn apply_user_overlay(
    conn: &mut Connection,
    release_id: &str,
    release_fields: &serde_json::Map<String, serde_json::Value>,
    track_edits: &[UserTrackOverlayEdit],
    action_kind: &str,
    cover_art_url: Option<&str>,
) -> std::result::Result<(), String> {
    let rid = strip_core_release_prefix(release_id);
    let cover_url_clean = cover_art_url.map(str::trim).filter(|s| !s.is_empty());
    if let Some(url) = cover_url_clean {
        let valid_http =
            (url.starts_with("http://") || url.starts_with("https://")) && url.len() <= 2048;
        let valid_data =
            url.starts_with("data:image/") && url.contains(";base64,") && url.len() <= 22_000_000;
        if !valid_http && !valid_data {
            return Err(
                "Cover art URL must be HTTP(S) or a JPEG/PNG/WebP data URL".into(),
            );
        }
    }

    let raw_baseline = load_raw_release_baseline(conn, rid).map_err(|e| e.to_string())?;
    let sig = compute_release_raw_signature(conn, rid)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;

    let allowed_release_fields = ["album", "album_artist", "year", "composer", "genre"];
    for (k, v) in release_fields {
        let canonical_field = match k.as_str() {
            "album" | "albumTitle" => "album",
            "albumArtist" | "album_artist" => "album_artist",
            "year" | "releaseYear" => "year",
            "composer" | "composerName" => "composer",
            "genre" => "genre",
            other if allowed_release_fields.contains(&other) => other,
            _ => continue,
        };
        let new_val = v
            .as_str()
            .map(str::trim)
            .map(str::to_string)
            .or_else(|| v.as_i64().map(|n| n.to_string()))
            .filter(|s| !s.is_empty());
        let raw_val: Option<String> = raw_baseline.as_ref().and_then(|raw| match canonical_field {
            "album" => (!raw.raw_title.trim().is_empty()).then(|| raw.raw_title.trim().to_string()),
            "album_artist" => raw.raw_album_artist.clone(),
            "year" => raw.raw_year.map(|y| y.to_string()),
            "composer" => raw.raw_composer.clone(),
            "genre" => raw.raw_genre.clone(),
            _ => None,
        });
        let prev_val: Option<String> = tx
            .query_row(
                "SELECT value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name=?2",
                params![rid, canonical_field],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .flatten();

        let differs_from_raw = match (&new_val, &raw_val) {
            (Some(nv), Some(rv)) => nv != rv,
            (Some(_), None) => true,
            (None, _) => false,
        };

        if let Some(ref val) = new_val {
            if differs_from_raw {
                tx.execute(
                    "INSERT INTO metadata_overlays
                        (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, updated_at)
                     VALUES ('release', ?1, ?2, ?3, 'user', 'user_manual', 1.0, 0.0, 1, ?4, CURRENT_TIMESTAMP)
                     ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                        value_text = excluded.value_text,
                        origin = 'user',
                        provider = 'user_manual',
                        confidence = 1.0,
                        distance = 0.0,
                        locked = 1,
                        source_signature = excluded.source_signature,
                        updated_at = CURRENT_TIMESTAMP",
                    params![rid, canonical_field, val, sig],
                )
                .map_err(|e| e.to_string())?;
            } else {
                tx.execute(
                    "DELETE FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name=?2",
                    params![rid, canonical_field],
                )
                .map_err(|e| e.to_string())?;
            }
        } else {
            tx.execute(
                "DELETE FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name=?2",
                params![rid, canonical_field],
            )
            .map_err(|e| e.to_string())?;
        }

        let effective_before = prev_val.as_deref().or(raw_val.as_deref());
        let effective_after = new_val.as_deref().or(raw_val.as_deref());
        if effective_before != effective_after {
            record_user_action(
                &tx,
                "release",
                rid,
                canonical_field,
                action_kind,
                effective_before,
                effective_after,
                "user",
            )
            .map_err(|e| e.to_string())?;
        }
    }

    for tr in track_edits {
        let raw_track: Option<(String, String, Option<i64>)> = tx
            .query_row(
                "SELECT title, artist_credit, release_year FROM tracks WHERE id = ?1 AND release_id = ?2",
                params![tr.track_id, rid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((raw_t_title, raw_t_artist, raw_t_year)) = raw_track else {
            continue;
        };
        let raw_t_year_str = raw_t_year.map(|y| y.to_string());
        for (field_name, opt_val, raw_t_val) in [
            ("track_title", tr.title.as_deref(), Some(raw_t_title.trim())),
            ("track_artist", tr.artist.as_deref(), Some(raw_t_artist.trim())),
            ("year", tr.year.as_deref(), raw_t_year_str.as_deref()),
        ] {
            let Some(raw_val_in) = opt_val else { continue };
            let trimmed = raw_val_in.trim();
            let was_user_locked = if field_name == "track_artist" {
                is_entity_or_field_user_locked(&tx, "track", &tr.track_id, "track_artist")
                    .unwrap_or(false)
            } else {
                false
            };
            let prev_val: Option<String> = tx
                .query_row(
                    "SELECT value_text FROM metadata_overlays WHERE entity_type='track' AND entity_id=?1 AND field_name=?2",
                    params![tr.track_id, field_name],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
                .flatten();
            let differs_from_raw = !trimmed.is_empty() && Some(trimmed) != raw_t_val;
            if differs_from_raw {
                tx.execute(
                    "INSERT INTO metadata_overlays
                        (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, credit_provenance, structured_credits_json, updated_at)
                     VALUES ('track', ?1, ?2, ?3, 'user', 'user_manual', 1.0, 0.0, 1, ?4, NULL, NULL, CURRENT_TIMESTAMP)
                     ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                        value_text = excluded.value_text,
                        origin = 'user',
                        provider = 'user_manual',
                        confidence = 1.0,
                        distance = 0.0,
                        locked = 1,
                        source_signature = excluded.source_signature,
                        credit_provenance = NULL,
                        structured_credits_json = NULL,
                        updated_at = CURRENT_TIMESTAMP",
                    params![tr.track_id, field_name, trimmed, sig],
                )
                .map_err(|e| e.to_string())?;
            } else {
                tx.execute(
                    "DELETE FROM metadata_overlays WHERE entity_type='track' AND entity_id=?1 AND field_name=?2",
                    params![tr.track_id, field_name],
                )
                .map_err(|e| e.to_string())?;
            }
            if field_name == "track_artist" {
                if !was_user_locked {
                    clear_auto_populated_recording_mbid_if_unlocked(&tx, &tr.track_id)
                        .map_err(|e| e.to_string())?;
                }
                if table_exists(&tx, "enrichment_track_state") {
                    tx.execute(
                        "UPDATE enrichment_track_state
                         SET status = 'user_locked', updated_at = CURRENT_TIMESTAMP
                         WHERE track_id = ?1",
                        params![tr.track_id],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            let effective_before = prev_val.as_deref().or(raw_t_val);
            let effective_after = (!trimmed.is_empty()).then_some(trimmed).or(raw_t_val);
            if effective_before != effective_after {
                record_user_action(
                    &tx,
                    "track",
                    &tr.track_id,
                    field_name,
                    action_kind,
                    effective_before,
                    effective_after,
                    "user",
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }

    if let Some(art_url) = cover_url_clean {
        let now = epoch_secs();
        tx.execute(
            "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error, override_url)
             VALUES('album', ?1, 0, 0, 0, ?2, NULL, ?3)
             ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
                priority = 0,
                attempts = 0,
                next_retry_at = 0,
                enqueued_at = excluded.enqueued_at,
                last_error = NULL,
                override_url = excluded.override_url",
            params![rid, now, art_url],
        )
        .map_err(|e| e.to_string())?;
        let display_val = if art_url.starts_with("data:") {
            "uploaded image"
        } else {
            art_url
        };
        record_user_action(
            &tx,
            "release",
            rid,
            "cover_art",
            "stage_artwork",
            None,
            Some(display_val),
            "user",
        )
        .map_err(|e| e.to_string())?;
    }

    let should_lock_album = if is_entity_or_field_user_locked(&tx, "release", rid, "*")
        .map_err(|e| e.to_string())?
    {
        true
    } else {
        let release_core_locked =
            is_entity_or_field_user_locked(&tx, "release", rid, "album")
                .map_err(|e| e.to_string())?
                && is_entity_or_field_user_locked(&tx, "release", rid, "album_artist")
                    .map_err(|e| e.to_string())?;
        if release_core_locked {
            let mut stmt = tx
                .prepare("SELECT id FROM tracks WHERE release_id = ?1 AND is_online != 0")
                .map_err(|e| e.to_string())?;
            let track_ids: Vec<String> = stmt
                .query_map(params![rid], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            !track_ids.is_empty()
                && track_ids.iter().all(|tid| {
                    is_entity_or_field_user_locked(&tx, "track", tid, "track_artist")
                        .unwrap_or(false)
                })
        } else {
            false
        }
    };

    if should_lock_album {
        tx.execute(
            "INSERT INTO enrichment_album_state(release_id, status, raw_signature, updated_at)
             VALUES(?1, 'user_locked', ?2, CURRENT_TIMESTAMP)
             ON CONFLICT(release_id) DO UPDATE SET
                status = 'user_locked',
                raw_signature = excluded.raw_signature,
                updated_at = CURRENT_TIMESTAMP",
            params![rid, sig],
        )
        .map_err(|e| e.to_string())?;
    } else {
        tx.execute(
            "INSERT INTO enrichment_album_state(release_id, status, raw_signature, updated_at)
             VALUES(?1, 'pending', ?2, CURRENT_TIMESTAMP)
             ON CONFLICT(release_id) DO UPDATE SET
                raw_signature = excluded.raw_signature,
                updated_at = CURRENT_TIMESTAMP",
            params![rid, sig],
        )
        .map_err(|e| e.to_string())?;
    }

    reconcile_release_effective_credits(&tx, rid).map_err(|e| e.to_string())?;
    mark_curate_queue_projection_stale(&tx, rid).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn accept_album_proposal(conn: &mut Connection, release_id: &str) -> std::result::Result<(), String> {
    let rid = strip_core_release_prefix(release_id);
    let proposal_str: Option<(Option<String>, Option<String>, Option<f64>)> = conn
        .query_row(
            "SELECT proposal_json, provider, distance FROM enrichment_album_state WHERE release_id = ?1",
            params![rid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((Some(raw_json), provider, distance)) = proposal_str else {
        return Err("No enrichment proposal available for this album".into());
    };
    let proposal: serde_json::Value = serde_json::from_str(&raw_json).map_err(|e| e.to_string())?;
    let sig = compute_release_raw_signature(conn, rid)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();

    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let prov = provider.as_deref().unwrap_or("enrichment");
    let dist = distance.unwrap_or(0.0);
    let conf = (1.0 - dist).clamp(0.0, 1.0);

    for (json_key, field_name) in [
        ("album", "album"),
        ("albumArtist", "album_artist"),
        ("year", "year"),
        ("composer", "composer"),
        ("genre", "genre"),
    ] {
        if is_entity_or_field_user_locked(&tx, "release", rid, field_name)
            .map_err(|e| e.to_string())?
        {
            continue;
        }
        let val = proposal
            .get(json_key)
            .and_then(|v| {
                v.as_str()
                    .map(|s| s.trim().to_string())
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .filter(|s| !s.is_empty());
        let Some(val) = val else { continue };
        let prev: Option<String> = tx
            .query_row(
                "SELECT value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name=?2",
                params![rid, field_name],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .flatten();
        tx.execute(
            "INSERT INTO metadata_overlays
                (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, updated_at)
             VALUES ('release', ?1, ?2, ?3, 'user', ?4, ?5, ?6, 1, ?7, CURRENT_TIMESTAMP)
             ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                value_text = excluded.value_text,
                origin = 'user',
                provider = excluded.provider,
                confidence = excluded.confidence,
                distance = excluded.distance,
                locked = 1,
                source_signature = excluded.source_signature,
                updated_at = CURRENT_TIMESTAMP",
            params![rid, field_name, val, prov, conf, dist, sig],
        )
        .map_err(|e| e.to_string())?;
        record_user_action(
            &tx,
            "release",
            rid,
            field_name,
            "accept_auto",
            prev.as_deref(),
            Some(&val),
            "user",
        )
        .map_err(|e| e.to_string())?;
    }

    if let Some(tracks) = proposal.get("tracks").and_then(|v| v.as_array()) {
        for tr in tracks {
            let Some(tid) = tr.get("localTrackId").and_then(|v| v.as_str()) else {
                continue;
            };
            let provenance = tr
                .get("artistProvenance")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let structured_credits_json: Option<String> = tr
                .get("structuredCredits")
                .filter(|v| v.as_array().is_some_and(|a| !a.is_empty()))
                .and_then(|v| serde_json::to_string(v).ok());
            for (k, field_name) in [
                ("proposedArtist", "track_artist"),
                ("proposedTitle", "track_title"),
            ] {
                if is_entity_or_field_user_locked(&tx, "track", tid, field_name)
                    .map_err(|e| e.to_string())?
                {
                    continue;
                }
                let Some(val) = tr.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) else {
                    continue;
                };
                if field_name == "track_artist"
                    && (super::matcher::is_missing_track_artist(val)
                        || matches!(provenance, Some("release_inferred" | "missing")))
                {
                    continue;
                }
                let prev: Option<String> = tx
                    .query_row(
                        "SELECT value_text FROM metadata_overlays WHERE entity_type='track' AND entity_id=?1 AND field_name=?2",
                        params![tid, field_name],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?
                    .flatten();
                let (prov_col, credits_col) = if field_name == "track_artist" {
                    (provenance, structured_credits_json.as_deref())
                } else {
                    (None, None)
                };
                let matched_recording_id = tr
                    .get("matchedRecordingId")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                tx.execute(
                    "INSERT INTO metadata_overlays
                        (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, credit_provenance, structured_credits_json, updated_at)
                     VALUES ('track', ?1, ?2, ?3, 'user', ?4, ?5, ?6, 1, ?7, ?8, ?9, CURRENT_TIMESTAMP)
                     ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                        value_text = excluded.value_text,
                        origin = 'user',
                        provider = excluded.provider,
                        confidence = excluded.confidence,
                        distance = excluded.distance,
                        locked = 1,
                        source_signature = excluded.source_signature,
                        credit_provenance = excluded.credit_provenance,
                        structured_credits_json = excluded.structured_credits_json,
                        updated_at = CURRENT_TIMESTAMP",
                    params![tid, field_name, val, prov, conf, dist, sig, prov_col, credits_col],
                )
                .map_err(|e| e.to_string())?;
                if field_name == "track_artist" {
                    if let Some(rec_id) = matched_recording_id {
                        if matches!(prov, "musicbrainz" | "acoustid")
                            && crate::scanner::media::is_valid_uuid(rec_id)
                        {
                            tx.execute(
                                "UPDATE tracks
                                 SET musicbrainz_recording_id = COALESCE(NULLIF(TRIM(musicbrainz_recording_id), ''), ?2)
                                 WHERE id = ?1",
                                params![tid, rec_id.to_ascii_lowercase()],
                            )
                            .map_err(|e| e.to_string())?;
                        }
                    }
                    if table_exists(&tx, "enrichment_track_state") {
                        tx.execute(
                            "UPDATE enrichment_track_state
                             SET status = 'user_locked', updated_at = CURRENT_TIMESTAMP
                             WHERE track_id = ?1",
                            params![tid],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                }
                record_user_action(
                    &tx,
                    "track",
                    tid,
                    field_name,
                    "accept_auto",
                    prev.as_deref(),
                    Some(val),
                    "user",
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }

    if let Some(art_url) = proposal
        .get("artworkUrl")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let existing_art_status: Option<String> = tx
            .query_row(
                "SELECT status FROM artwork_items WHERE entity_kind='album' AND entity_id=?1",
                params![rid],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if existing_art_status.as_deref() != Some("user_override") {
            let now = epoch_secs();
            tx.execute(
                "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error, override_url)
                 VALUES('album', ?1, 0, 0, 0, ?2, NULL, ?3)
                 ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
                    priority = 0,
                    attempts = 0,
                    next_retry_at = 0,
                    enqueued_at = excluded.enqueued_at,
                    last_error = NULL,
                    override_url = excluded.override_url",
                params![rid, now, art_url],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    tx.execute(
        "UPDATE enrichment_album_state
         SET status = 'auto_applied', raw_signature = ?2, updated_at = CURRENT_TIMESTAMP
         WHERE release_id = ?1",
        params![rid, sig],
    )
    .map_err(|e| e.to_string())?;

    reconcile_release_effective_credits(&tx, rid).map_err(|e| e.to_string())?;
    mark_curate_queue_projection_stale(&tx, rid).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn revert_album_to_file_tags(conn: &mut Connection, release_id: &str) -> std::result::Result<(), String> {
    let rid = strip_core_release_prefix(release_id);
    let sig = compute_release_raw_signature(conn, rid)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;

    let track_ids_in_release: Vec<String> = {
        let mut stmt = tx
            .prepare("SELECT id FROM tracks WHERE release_id = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![rid], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    for tid in &track_ids_in_release {
        clear_auto_populated_recording_mbid_if_unlocked(&tx, tid).map_err(|e| e.to_string())?;
        if table_exists(&tx, "enrichment_track_state") {
            tx.execute(
                "UPDATE enrichment_track_state
                 SET status = 'user_locked', updated_at = CURRENT_TIMESTAMP
                 WHERE track_id = ?1",
                params![tid],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    tx.execute(
        "DELETE FROM metadata_overlays WHERE entity_type = 'release' AND entity_id = ?1",
        params![rid],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM metadata_overlays
         WHERE entity_type = 'track' AND entity_id IN (SELECT id FROM tracks WHERE release_id = ?1)",
        params![rid],
    )
    .map_err(|e| e.to_string())?;

    record_user_action(
        &tx,
        "release",
        rid,
        "*",
        "revert_to_file",
        None,
        None,
        "user",
    )
    .map_err(|e| e.to_string())?;

    let has_user_art: bool = tx
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM artwork_items
                WHERE entity_kind = 'album' AND entity_id = ?1 AND status = 'user_override'
            ) OR EXISTS(
                SELECT 1 FROM artwork_queue
                WHERE entity_kind = 'album' AND entity_id = ?1 AND override_url IS NOT NULL AND TRIM(override_url) != ''
            )",
            params![rid],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if has_user_art {
        let now = epoch_secs();
        tx.execute(
            "DELETE FROM artwork_items WHERE entity_kind = 'album' AND entity_id = ?1",
            params![rid],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM engine_artwork WHERE release_id = ?1",
            params![rid],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error, override_url)
             VALUES('album', ?1, 5, 0, 0, ?2, NULL, NULL)
             ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
                priority = 5,
                attempts = 0,
                next_retry_at = 0,
                enqueued_at = excluded.enqueued_at,
                last_error = NULL,
                override_url = NULL",
            params![rid, now],
        )
        .map_err(|e| e.to_string())?;
    }

    tx.execute(
        "INSERT INTO enrichment_album_state(release_id, status, raw_signature, updated_at)
         VALUES(?1, 'user_locked', ?2, CURRENT_TIMESTAMP)
         ON CONFLICT(release_id) DO UPDATE SET
            status = 'user_locked',
            raw_signature = excluded.raw_signature,
            updated_at = CURRENT_TIMESTAMP",
        params![rid, sig],
    )
    .map_err(|e| e.to_string())?;

    reconcile_release_effective_credits(&tx, rid).map_err(|e| e.to_string())?;
    mark_curate_queue_projection_stale(&tx, rid).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn lock_album_file_tags(conn: &mut Connection, release_id: &str) -> std::result::Result<(), String> {
    let rid = strip_core_release_prefix(release_id);
    let sig = compute_release_raw_signature(conn, rid)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND origin='auto'",
        params![rid],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM metadata_overlays
         WHERE entity_type='track' AND origin='auto'
           AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1)",
        params![rid],
    )
    .map_err(|e| e.to_string())?;
    let track_ids_in_release: Vec<String> = {
        let mut stmt = tx
            .prepare("SELECT id FROM tracks WHERE release_id = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![rid], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    for tid in &track_ids_in_release {
        if !is_entity_or_field_user_locked(&tx, "track", tid, "track_artist").unwrap_or(false) {
            clear_auto_populated_recording_mbid_if_unlocked(&tx, tid)
                .map_err(|e| e.to_string())?;
        }
        if table_exists(&tx, "enrichment_track_state") {
            tx.execute(
                "UPDATE enrichment_track_state
                 SET status = 'user_locked', updated_at = CURRENT_TIMESTAMP
                 WHERE track_id = ?1",
                params![tid],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    record_user_action(&tx, "release", rid, "*", "lock_file_tags", None, None, "user")
        .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO enrichment_album_state(release_id, status, raw_signature, updated_at)
         VALUES(?1, 'user_locked', ?2, CURRENT_TIMESTAMP)
         ON CONFLICT(release_id) DO UPDATE SET
            status = 'user_locked',
            raw_signature = excluded.raw_signature,
            updated_at = CURRENT_TIMESTAMP",
        params![rid, sig],
    )
    .map_err(|e| e.to_string())?;
    reconcile_release_effective_credits(&tx, rid).map_err(|e| e.to_string())?;
    mark_curate_queue_projection_stale(&tx, rid).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn unlock_album_for_enrichment(conn: &mut Connection, release_id: &str) -> std::result::Result<(), String> {
    let rid = strip_core_release_prefix(release_id);
    let now = epoch_secs();
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE metadata_overlays SET locked = 0 WHERE entity_type='release' AND entity_id=?1 AND origin='auto'",
        params![rid],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE metadata_overlays SET locked = 0
         WHERE entity_type='track' AND origin='auto'
           AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1)",
        params![rid],
    )
    .map_err(|e| e.to_string())?;
    record_user_action(&tx, "release", rid, "*", "unlock_auto", None, None, "user")
        .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO enrichment_album_state(release_id, status, attempt_count, next_retry_at, last_error, updated_at)
         VALUES(?1, 'pending', 0, 0, NULL, CURRENT_TIMESTAMP)
         ON CONFLICT(release_id) DO UPDATE SET
            status = 'pending',
            attempt_count = 0,
            next_retry_at = 0,
            last_error = NULL,
            updated_at = CURRENT_TIMESTAMP",
        params![rid],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error)
         VALUES('album', ?1, 5, 0, 0, ?2, NULL)
         ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
            priority = 5,
            attempts = 0,
            next_retry_at = 0,
            last_error = NULL",
        params![rid, now],
    )
    .map_err(|e| e.to_string())?;
    reconcile_release_effective_credits(&tx, rid).map_err(|e| e.to_string())?;
    mark_curate_queue_projection_stale(&tx, rid).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn record_file_commit_for_tracks_in_tx(
    tx: &Transaction,
    track_changes: &[(String, String, String)], // (track_id, field, after_value)
) -> Result<()> {
    if track_changes.is_empty() {
        return Ok(());
    }
    let has_overlays = table_exists(tx, "metadata_overlays");
    let has_user_actions = table_exists(tx, "metadata_user_actions");
    let has_album_state = table_exists(tx, "enrichment_album_state");
    let has_track_state = table_exists(tx, "enrichment_track_state");
    let mut touched_releases = HashSet::new();
    let mut orphan_tracks = HashSet::new();

    for (track_id, raw_field, after_val) in track_changes {
        let release_id: Option<String> = tx
            .query_row(
                "SELECT release_id FROM tracks WHERE id = ?1",
                params![track_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(ref rid) = release_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            touched_releases.insert((*rid).to_string());
        } else {
            orphan_tracks.insert(track_id.clone());
        }
        let field_name = match raw_field.as_str() {
            "title" => "track_title",
            "artist" | "artistCredit" => "track_artist",
            "album" | "albumTitle" => "album",
            "albumArtist" => "album_artist",
            "composer" | "composerName" => "composer",
            "genre" => "genre",
            other => other,
        };
        if matches!(field_name, "track_title" | "track_artist") {
            if has_overlays {
                tx.execute(
                    "DELETE FROM metadata_overlays WHERE entity_type='track' AND entity_id=?1 AND field_name=?2",
                    params![track_id, field_name],
                )?;
            }
            if field_name == "track_artist" {
                clear_auto_populated_recording_mbid_if_unlocked(tx, track_id)?;
                if has_track_state {
                    tx.execute(
                        "UPDATE enrichment_track_state
                         SET status = 'user_locked', updated_at = CURRENT_TIMESTAMP
                         WHERE track_id = ?1",
                        params![track_id],
                    )?;
                }
            }
            if has_user_actions {
                record_user_action(
                    tx,
                    "track",
                    track_id,
                    field_name,
                    "commit_to_file",
                    None,
                    Some(after_val),
                    "user",
                )?;
            }
        } else if let Some(ref rid) = release_id {
            if has_overlays {
                tx.execute(
                    "DELETE FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name=?2",
                    params![rid, field_name],
                )?;
            }
            if has_user_actions {
                record_user_action(
                    tx,
                    "release",
                    rid,
                    field_name,
                    "commit_to_file",
                    None,
                    Some(after_val),
                    "user",
                )?;
            }
        }
    }
    for rid in touched_releases {
        if has_album_state {
            let sig = compute_release_raw_signature(tx, &rid)?.unwrap_or_default();
            tx.execute(
                "INSERT INTO enrichment_album_state(release_id, status, raw_signature, updated_at)
                 VALUES(?1, 'user_locked', ?2, CURRENT_TIMESTAMP)
                 ON CONFLICT(release_id) DO UPDATE SET
                    status = 'user_locked',
                    raw_signature = excluded.raw_signature,
                    updated_at = CURRENT_TIMESTAMP",
                params![rid, sig],
            )?;
        }
        reconcile_release_effective_credits(tx, &rid)?;
        mark_curate_queue_projection_stale(tx, &rid)?;
    }
    for tid in orphan_tracks {
        reconcile_track_effective_credits(tx, &tid)?;
    }
    Ok(())
}

pub fn record_file_commit_for_tracks(
    conn: &mut Connection,
    track_changes: &[(String, String, String)], // (track_id, field, after_value)
) -> Result<()> {
    if track_changes.is_empty() {
        return Ok(());
    }
    if !table_exists(conn, "enrichment_album_state") || !table_exists(conn, "metadata_user_actions") {
        ensure_schema(conn)?;
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    record_file_commit_for_tracks_in_tx(&tx, track_changes)?;
    tx.commit()?;
    Ok(())
}

pub const TRACK_ARTIST_MIGRATION_KEY: &str = "track_artist_enrichment_v1";

/// Inspect or requeue only historical exhausted transient track failures. Keep the
/// original outcome for excluded tracks and leave music files/overlays untouched.
/// The caller must be idle. Each committed audit row checkpoints one candidate.
pub(crate) fn recover_historical_transients(
    conn: &mut Connection, limit: usize, now: i64, dry_run: bool,
) -> Result<BTreeMap<String, usize>> {
    let corrupt = detect_corrupted_duplicate_releases(conn)?.flagged_release_ids;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let rows = {
        let mut stmt = tx.prepare("SELECT e.track_id,e.release_id,t.is_online,
            COALESCE(NULLIF(TRIM(o.value_text),''),TRIM(t.artist_credit),''),
            (SELECT COUNT(DISTINCT x.folder_path)>=10 FROM releases x WHERE LOWER(TRIM(x.title))=LOWER(TRIM(r.title))), COALESCE(a.status,'')
            FROM enrichment_track_state e JOIN tracks t ON t.id=e.track_id
            JOIN releases r ON r.id=e.release_id
            LEFT JOIN enrichment_album_state a ON a.release_id=e.release_id
            LEFT JOIN metadata_overlays o ON o.entity_type='track' AND o.entity_id=e.track_id AND o.field_name='track_artist'
            WHERE e.status='no_match' AND e.reason_code='transient_exhausted'
              AND NOT EXISTS(SELECT 1 FROM enrichment_transient_recovery m WHERE m.track_id=e.track_id AND (m.disposition='eligible' OR m.checked_at>?2-86400))
            ORDER BY e.track_id LIMIT ?1")?;
        let rows = stmt.query_map(params![limit.clamp(1,100) as i64,now], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?,r.get::<_,String>(3)?,r.get::<_,bool>(4)?,r.get::<_,String>(5)?)))?.collect::<Result<Vec<_>>>()?;
        rows
    };
    let mut counts = BTreeMap::<String, usize>::new();
    for (tid,rid,online,artist,duplicate_title_cluster,album_status) in rows {
        let rejected: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_field_rejections WHERE entity_type='track' AND entity_id=?1 AND field_name IN ('track_artist','*'))", [&tid], |r|r.get(0))?;
        let disposition = if !online { "offline" }
            else if album_status == "user_locked" || rejected || is_entity_or_field_user_locked(&tx,"release",&rid,"*")? || is_entity_or_field_user_locked(&tx,"track",&tid,"track_artist")? { "protected" }
            else if !super::matcher::is_missing_track_artist(&artist) { "already_known" }
            else if corrupt.contains(&rid) || duplicate_title_cluster { "corruption_review" }
            else { "eligible" };
        *counts.entry(disposition.into()).or_default() += 1;
        if !dry_run {
            if disposition == "eligible" {
                // Stable spreading avoids a catch-up burst; all work is eventually due.
                let spread = tid.bytes().fold(0u64, |a,b| a.wrapping_mul(31).wrapping_add(b as u64)) % 3600;
                tx.execute("UPDATE enrichment_track_state SET status='pending',attempt_count=0,next_retry_at=?2,reason_code='historical_transient_recovery',updated_at=CURRENT_TIMESTAMP WHERE track_id=?1 AND status='no_match' AND reason_code='transient_exhausted'", params![tid,now+spread as i64])?;
            }
            tx.execute("INSERT INTO enrichment_transient_recovery(track_id,disposition,checked_at) VALUES(?1,?2,?3) ON CONFLICT(track_id) DO UPDATE SET disposition=excluded.disposition,checked_at=excluded.checked_at",params![tid,disposition,now])?;
        }
    }
    tx.commit()?;
    Ok(counts)
}

/// Bounded periodic reconsideration, not a blanket reset of factual outcomes.
/// Separate audit preserves the original historical recovery disposition.
fn acoustid_credential_digest(key: &str) -> String {
    format!("{:x}", Sha256::digest(format!("cadence-acoustid-credential-v1:{}", key.trim()).as_bytes()))
}
pub(crate) fn acoustid_credential_rejected(conn: &Connection, key: &str) -> Result<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_credential_rejection WHERE provider='acoustid' AND credential_digest=?1)", [acoustid_credential_digest(key)], |r|r.get(0))
}
pub(crate) fn reject_acoustid_credential(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("INSERT INTO enrichment_credential_rejection(provider,credential_digest) VALUES('acoustid',?1) ON CONFLICT(provider) DO UPDATE SET credential_digest=excluded.credential_digest",[acoustid_credential_digest(key)])?;
    Ok(())
}
pub(crate) fn reconsider_track_misses(conn: &mut Connection, now: i64, acoustid_configured: bool) -> Result<usize> {
    let corrupt = detect_corrupted_duplicate_releases(conn)?.flagged_release_ids;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let rows = {
        let mut stmt = tx.prepare("SELECT e.track_id,e.release_id,
          COALESCE(NULLIF(TRIM(o.value_text),''),TRIM(t.artist_credit),''),
          COALESCE(a.status,''), (SELECT COUNT(DISTINCT x.folder_path)>=10 FROM releases x WHERE LOWER(TRIM(x.title))=LOWER(TRIM(r.title)))
          FROM enrichment_track_state e JOIN tracks t ON t.id=e.track_id
          JOIN releases r ON r.id=e.release_id
          LEFT JOIN enrichment_album_state a ON a.release_id=e.release_id
          LEFT JOIN metadata_overlays o ON o.entity_type='track' AND o.entity_id=e.track_id AND o.field_name='track_artist'
          WHERE t.is_online!=0
            AND ((e.status='no_match' AND e.reason_code='acoustid_no_match' AND unixepoch(e.updated_at)<=?1-2592000)
              OR (e.status='no_match' AND e.reason_code='acoustid_unconfigured' AND ?2)
              OR (e.status='needs_review' AND e.reason_code='acoustid_invalid_credentials' AND ?2))
            AND NOT EXISTS(SELECT 1 FROM enrichment_miss_recheck m WHERE m.track_id=e.track_id AND m.checked_at>?1-86400)
          ORDER BY e.track_id LIMIT 100")?;
        let rows=stmt.query_map(params![now,acoustid_configured],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,bool>(4)?)))?.collect::<Result<Vec<_>>>()?;
        rows
    };
    for (tid,rid,artist,status,dup) in &rows {
        let rejected: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_field_rejections WHERE entity_type='track' AND entity_id=?1 AND field_name IN ('track_artist','*'))",[tid],|r|r.get(0))?;
        if status!="user_locked" && !rejected && !dup && !corrupt.contains(rid)
          && super::matcher::is_missing_track_artist(artist)
          && !is_entity_or_field_user_locked(&tx,"release",rid,"*")?
          && !is_entity_or_field_user_locked(&tx,"track",tid,"track_artist")? {
            let spread=tid.bytes().fold(0u64,|a,b|a.wrapping_mul(31).wrapping_add(b as u64))%3600;
            tx.execute("UPDATE enrichment_track_state SET status='pending',attempt_count=0,next_retry_at=?2,reason_code='periodic_reconsideration',last_error=NULL,updated_at=CURRENT_TIMESTAMP WHERE track_id=?1",params![tid,now+spread as i64])?;
        }
        tx.execute("INSERT INTO enrichment_miss_recheck(track_id,checked_at) VALUES(?1,?2) ON CONFLICT(track_id) DO UPDATE SET checked_at=excluded.checked_at",params![tid,now])?;
    }
    tx.commit()?;
    Ok(rows.len())
}

fn requeue_missing_tracks_for_rerun(
    conn: &Connection,
    scoped_release_ids: Option<&[String]>,
) -> Result<usize> {
    if !table_exists(conn, "enrichment_track_state") {
        return Ok(0);
    }
    let scoped_set: Option<HashSet<&str>> =
        scoped_release_ids.map(|rids| rids.iter().map(String::as_str).collect());
    let mut requeued = 0usize;

    let mut existing_targets: Vec<(String, String)> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT ets.track_id, ets.release_id
             FROM enrichment_track_state ets
             JOIN tracks t ON t.id = ets.track_id
             WHERE t.is_online != 0
               AND ets.status IN ('no_match', 'failed', 'needs_review')",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (tid, rid) = row?;
            if scoped_set
                .as_ref()
                .is_some_and(|set| !set.contains(rid.as_str()))
            {
                continue;
            }
            existing_targets.push((tid, rid));
        }
    }
    for (tid, rid) in existing_targets {
        if is_entity_or_field_user_locked(conn, "track", &tid, "track_artist")?
            || (!rid.is_empty() && is_entity_or_field_user_locked(conn, "release", &rid, "*")?)
        {
            continue;
        }
        requeued += conn.execute(
            "UPDATE enrichment_track_state
             SET status = 'pending',
                 attempt_count = 0,
                 next_retry_at = 0,
                 last_error = NULL,
                 updated_at = CURRENT_TIMESTAMP
             WHERE track_id = ?1
               AND status IN ('no_match', 'failed', 'needs_review')",
            params![tid],
        )?;
    }

    let mut missing_untracked: Vec<(String, String)> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT t.id,
                    COALESCE(t.release_id, ''),
                    COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), TRIM(t.artist_credit), '')
             FROM tracks t
             LEFT JOIN metadata_overlays ov_trk_artist
               ON ov_trk_artist.entity_type = 'track'
              AND ov_trk_artist.entity_id = t.id
              AND ov_trk_artist.field_name = 'track_artist'
             LEFT JOIN enrichment_track_state ets
               ON ets.track_id = t.id
             WHERE t.is_online != 0
               AND ets.track_id IS NULL",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (tid, rid, eff_artist) = row?;
            if scoped_set
                .as_ref()
                .is_some_and(|set| !set.contains(rid.as_str()))
            {
                continue;
            }
            if super::matcher::is_missing_track_artist(&eff_artist) {
                missing_untracked.push((tid, rid));
            }
        }
    }
    for (tid, rid) in missing_untracked {
        if is_entity_or_field_user_locked(conn, "track", &tid, "track_artist")?
            || (!rid.is_empty() && is_entity_or_field_user_locked(conn, "release", &rid, "*")?)
        {
            continue;
        }
        requeued += conn.execute(
            "INSERT OR IGNORE INTO enrichment_track_state
                (track_id, release_id, status, resolution_route, next_retry_at, updated_at)
             VALUES (?1, ?2, 'pending', 'album_pair', 0, CURRENT_TIMESTAMP)",
            params![tid, rid],
        )?;
    }

    Ok(requeued)
}

pub(crate) fn run_incremental_track_artist_requeue_step_with_stats(
    conn: &mut Connection,
    batch_limit: usize,
) -> Result<(bool, usize, usize)> {
    if !table_exists(conn, "enrichment_migration_checkpoints") {
        ensure_schema(conn)?;
    }

    conn.execute(
        "INSERT OR IGNORE INTO enrichment_migration_checkpoints(migration_key) VALUES(?1)",
        params![TRACK_ARTIST_MIGRATION_KEY],
    )?;

    let (cursor_track_id, baseline_missing, completed_at): (String, Option<i64>, Option<String>) =
        conn.query_row(
            "SELECT cursor_track_id, baseline_missing_tracks, completed_at
             FROM enrichment_migration_checkpoints
             WHERE migration_key = ?1",
            params![TRACK_ARTIST_MIGRATION_KEY],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
    if completed_at.is_some() {
        return Ok((false, 0, 0));
    }

    let limit = batch_limit.max(1);
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    if baseline_missing.is_none() {
        let mut count_stmt = tx.prepare(
            "SELECT COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), TRIM(t.artist_credit), '')
             FROM tracks t
             LEFT JOIN metadata_overlays ov_trk_artist
               ON ov_trk_artist.entity_type = 'track'
              AND ov_trk_artist.entity_id = t.id
              AND ov_trk_artist.field_name = 'track_artist'
             WHERE t.is_online != 0",
        )?;
        let mut missing_count = 0i64;
        for row in count_stmt.query_map([], |r| r.get::<_, String>(0))? {
            if super::matcher::is_missing_track_artist(&row?) {
                missing_count += 1;
            }
        }
        drop(count_stmt);
        tx.execute(
            "UPDATE enrichment_migration_checkpoints
             SET baseline_missing_tracks = ?2, updated_at = CURRENT_TIMESTAMP
             WHERE migration_key = ?1 AND baseline_missing_tracks IS NULL",
            params![TRACK_ARTIST_MIGRATION_KEY, missing_count],
        )?;
    }

    let batch: Vec<(String, String, String, String, String, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT t.id,
                    COALESCE(t.release_id, ''),
                    COALESCE(t.artist_credit, ''),
                    COALESCE(r.artist_credit, ''),
                    COALESCE(r.composer_name, ''),
                    CASE WHEN COALESCE(r.is_compilation, 0) != 0 OR COALESCE(t.is_compilation, 0) != 0 THEN 1 ELSE 0 END
             FROM tracks t
             LEFT JOIN releases r ON r.id = t.release_id
             WHERE t.is_online != 0 AND t.id > ?1
             ORDER BY t.id ASC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![cursor_track_id, limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?
            .collect::<Result<Vec<_>>>()?;
        rows
    };

    let mut requeued_tracks = 0usize;
    let mut cleaned_inferred_overlays = 0usize;

    for (track_id, release_id, _raw_artist, rel_artist, rel_composer, is_comp) in &batch {
        let legacy_ov: Option<(Option<String>, Option<String>, String, i64)> = tx
            .query_row(
                "SELECT value_text, credit_provenance, origin, locked
                 FROM metadata_overlays
                 WHERE entity_type = 'track'
                   AND entity_id = ?1
                   AND field_name = 'track_artist'",
                params![track_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;

        if let Some((value_text, credit_provenance, origin, locked)) = legacy_ov {
            let prov_missing = credit_provenance
                .as_deref()
                .map(str::trim)
                .is_none_or(|s| s.is_empty());
            if origin == "auto" && locked == 0 && prov_missing {
                let val = value_text.as_deref().unwrap_or("").trim();
                let norm_val = crate::db::DbOperations::normalize_artist_alias(val);
                let norm_rel_artist =
                    crate::db::DbOperations::normalize_artist_alias(rel_artist);
                let norm_rel_comp =
                    crate::db::DbOperations::normalize_artist_alias(rel_composer);
                let should_clean = super::matcher::is_missing_track_artist(val)
                    || *is_comp != 0
                    || (!norm_val.is_empty()
                        && !norm_rel_artist.is_empty()
                        && norm_val == norm_rel_artist)
                    || (!norm_val.is_empty()
                        && !norm_rel_comp.is_empty()
                        && norm_val == norm_rel_comp);
                if should_clean {
                    cleaned_inferred_overlays += tx.execute(
                        "DELETE FROM metadata_overlays
                         WHERE entity_type = 'track'
                           AND entity_id = ?1
                           AND field_name = 'track_artist'
                           AND origin = 'auto'
                           AND locked = 0",
                        params![track_id],
                    )?;
                }
            }
        }

        reconcile_track_effective_credits(&tx, track_id)?;

        let eff_artist: String = tx.query_row(
            "SELECT COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), TRIM(t.artist_credit), '')
             FROM tracks t
             LEFT JOIN metadata_overlays ov_trk_artist
               ON ov_trk_artist.entity_type = 'track'
              AND ov_trk_artist.entity_id = t.id
              AND ov_trk_artist.field_name = 'track_artist'
             WHERE t.id = ?1",
            params![track_id],
            |r| r.get(0),
        )?;

        if super::matcher::is_missing_track_artist(&eff_artist)
            && !is_entity_or_field_user_locked(&tx, "track", track_id, "track_artist")?
            && !(!release_id.is_empty()
                && is_entity_or_field_user_locked(&tx, "release", release_id, "*")?)
        {
            let changed = tx.execute(
                "INSERT INTO enrichment_track_state
                    (track_id, release_id, status, resolution_route, next_retry_at, updated_at)
                 VALUES (?1, ?2, 'pending', 'album_pair', 0, CURRENT_TIMESTAMP)
                 ON CONFLICT(track_id) DO UPDATE SET
                    status = CASE
                        WHEN enrichment_track_state.status IN ('user_locked', 'unsupported_format')
                        THEN enrichment_track_state.status
                        ELSE 'pending'
                    END,
                    next_retry_at = 0,
                    last_error = NULL,
                    updated_at = CURRENT_TIMESTAMP
                 WHERE enrichment_track_state.status NOT IN ('user_locked', 'unsupported_format')",
                params![track_id, release_id],
            )?;
            requeued_tracks += changed;
        }
    }

    let last_track_id = batch.last().map(|row| row.0.as_str());
    let processed_count = batch.len();
    let completed = processed_count < limit;

    tx.execute(
        "UPDATE enrichment_migration_checkpoints
         SET cursor_track_id = COALESCE(?2, cursor_track_id),
             processed_tracks = processed_tracks + ?3,
             requeued_tracks = requeued_tracks + ?4,
             cleaned_inferred_overlays = cleaned_inferred_overlays + ?5,
             completed_at = CASE
                 WHEN ?6 != 0 THEN COALESCE(completed_at, CURRENT_TIMESTAMP)
                 ELSE completed_at
             END,
             updated_at = CURRENT_TIMESTAMP
         WHERE migration_key = ?1",
        params![
            TRACK_ARTIST_MIGRATION_KEY,
            last_track_id,
            processed_count as i64,
            requeued_tracks as i64,
            cleaned_inferred_overlays as i64,
            i64::from(completed),
        ],
    )?;

    tx.commit()?;
    Ok((
        processed_count == limit,
        requeued_tracks,
        cleaned_inferred_overlays,
    ))
}

pub fn run_incremental_track_artist_requeue_step(
    conn: &mut Connection,
    batch_limit: usize,
) -> Result<bool> {
    let (more_remain, _, _) =
        run_incremental_track_artist_requeue_step_with_stats(conn, batch_limit)?;
    Ok(more_remain)
}

pub fn enqueue_rerun(
    conn: &mut Connection,
    release_id: Option<&str>,
    folder_id: Option<&str>,
    only_missing_or_failed: bool,
) -> Result<usize> {
    enqueue_rerun_with_options(conn, release_id, folder_id, only_missing_or_failed, "auto")
}

pub fn enqueue_rerun_with_options(
    conn: &mut Connection,
    release_id: Option<&str>,
    folder_id: Option<&str>,
    only_missing_or_failed: bool,
    route_mode: &str,
) -> Result<usize> {
    let now = epoch_secs();
    let normalized_route = match route_mode.trim().to_ascii_lowercase().as_str() {
        "folder_evidence" | "standard" => route_mode.trim().to_ascii_lowercase(),
        _ => "auto".to_string(),
    };
    let duplicate_report = if normalized_route == "auto" {
        detect_corrupted_duplicate_releases(conn).ok()
    } else {
        None
    };

    let resolve_route_for = |rid: &str| -> &'static str {
        match normalized_route.as_str() {
            "folder_evidence" => "folder_evidence",
            "standard" => "standard",
            _ => {
                if duplicate_report
                    .as_ref()
                    .is_some_and(|rep| rep.flagged_release_ids.contains(rid)
                        || rep.coverless_release_ids.contains(rid)
                        || rep.missing_title_release_ids.contains(rid))
                {
                    "folder_evidence"
                } else {
                    "standard"
                }
            }
        }
    };

    if let Some(raw_rid) = release_id {
        let rid = strip_core_release_prefix(raw_rid);
        let route = resolve_route_for(rid);
        let mut changed = conn.execute(
            "INSERT INTO enrichment_album_state(release_id, status, attempt_count, next_retry_at, last_error, enrichment_route, updated_at)
             VALUES(?1, 'pending', 0, 0, NULL, ?2, CURRENT_TIMESTAMP)
             ON CONFLICT(release_id) DO UPDATE SET
                status = CASE WHEN enrichment_album_state.status = 'user_locked' THEN 'user_locked' ELSE 'pending' END,
                attempt_count = 0,
                next_retry_at = 0,
                last_error = NULL,
                enrichment_route = ?2,
                updated_at = CURRENT_TIMESTAMP",
            params![rid, route],
        )?;
        let _ = conn.execute(
            "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error)
             VALUES('album', ?1, 5, 0, 0, ?2, NULL)
             ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
                priority = 5, attempts = 0, next_retry_at = 0, last_error = NULL",
            params![rid, now],
        );
        if only_missing_or_failed {
            changed += requeue_missing_tracks_for_rerun(conn, Some(&[rid.to_string()]))?;
        }
        return Ok(changed);
    }

    let target_rids: Vec<String> = if let Some(fid) = folder_id {
        let root: Option<(String, String)> = conn
            .query_row(
                "SELECT mount_id, folder_path FROM watched_folders WHERE id = ?1",
                params![fid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((mount_id, root_path)) = root else {
            return Ok(0);
        };
        let mut stmt = conn.prepare(
            "SELECT DISTINCT release_id, mount_id, folder_path FROM tracks WHERE is_online != 0",
        )?;
        let mut matched = HashSet::new();
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (rid, mid, fp) = row?;
            if path_under_root(&fp, &root_path) || mid == mount_id {
                matched.insert(rid);
            }
        }
        matched.into_iter().collect()
    } else {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT release_id FROM tracks WHERE is_online != 0",
        )?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows
    };

    let mut queued = 0usize;
    for rid in &target_rids {
        let cur_status: Option<String> = conn
            .query_row(
                "SELECT status FROM enrichment_album_state WHERE release_id = ?1",
                params![rid],
                |r| r.get(0),
            )
            .optional()?;
        if cur_status.as_deref() == Some("user_locked") || is_entity_or_field_user_locked(conn, "release", rid, "*")? {
            continue;
        }
        if only_missing_or_failed
            && !matches!(cur_status.as_deref(), None | Some("pending" | "failed" | "no_match"))
            && !duplicate_report.as_ref().is_some_and(|rep| rep.coverless_release_ids.contains(rid)
                || rep.missing_title_release_ids.contains(rid))
        {
            continue;
        }
        let route = resolve_route_for(rid);
        conn.execute(
            "INSERT INTO enrichment_album_state(release_id, status, attempt_count, next_retry_at, last_error, enrichment_route, updated_at)
             VALUES(?1, 'pending', 0, 0, NULL, ?2, CURRENT_TIMESTAMP)
             ON CONFLICT(release_id) DO UPDATE SET
                status = 'pending', attempt_count = 0, next_retry_at = 0, last_error = NULL, enrichment_route = ?2, updated_at = CURRENT_TIMESTAMP",
            params![rid, route],
        )?;
        conn.execute(
            "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error)
             VALUES('album', ?1, 10, 0, 0, ?2, NULL)
             ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
                attempts = 0, next_retry_at = 0, last_error = NULL",
            params![rid, now],
        )?;
        queued += 1;
    }

    if only_missing_or_failed {
        let scope = if folder_id.is_some() {
            Some(target_rids.as_slice())
        } else {
            None
        };
        queued += requeue_missing_tracks_for_rerun(conn, scope)?;
    }

    // Re-queue artists/composers associated with target releases when rerunning a root or missing items.
    let _ = sync_canonical_artists_from_tracks(conn);
    if !target_rids.is_empty() {
        let mut artist_ids = HashSet::new();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT tac.canonical_artist_id, ca.name, COALESCE(ca.portrait_status, 'pending'), ca.portrait_url,
                             COALESCE(ai.status, '')
             FROM track_artist_credits tac
             JOIN tracks t ON t.id = tac.track_id
             JOIN canonical_artists ca ON ca.id = tac.canonical_artist_id
             LEFT JOIN artwork_items ai ON ai.entity_kind = 'artist' AND ai.entity_id = ca.id
             WHERE t.release_id = ?1
               AND t.is_online != 0",
        )?;
        for rid in &target_rids {
            let rows = stmt.query_map(params![rid], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?;
            for row in rows {
                let (aid, ca_name, p_status, p_url, art_status) = row?;
                if is_ignored_artist_name(&ca_name) {
                    continue;
                }
                if p_status == "manual_override" || art_status == "user_override" {
                    continue;
                }
                if only_missing_or_failed {
                    let has_art = matches!(art_status.as_str(), "found" | "found_stale")
                        || (p_status == "enriched" && p_url.as_deref().is_some_and(|u| !u.trim().is_empty()));
                    if has_art {
                        continue;
                    }
                }
                artist_ids.insert(aid);
            }
        }
        for aid in artist_ids {
            conn.execute(
                "UPDATE canonical_artists
                 SET portrait_status = CASE
                     WHEN portrait_status IN ('manual_override', 'enriched') THEN portrait_status
                     ELSE 'pending'
                 END
                 WHERE id = ?1",
                params![aid],
            )?;
            conn.execute(
                "DELETE FROM artwork_items WHERE entity_kind = 'artist' AND entity_id = ?1 AND status = 'absent'",
                params![aid],
            )?;
            conn.execute(
                "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error)
                 VALUES('artist', ?1, 40, 0, 0, ?2, NULL)
                 ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
                    attempts = 0, next_retry_at = 0, last_error = NULL",
                params![aid, now],
            )?;
        }
    }

    Ok(queued)
}

pub fn list_enrichment_artist_portraits(
    conn: &Connection,
) -> Result<Vec<EnrichmentArtistPortraitSummary>> {
    let mut stmt = conn.prepare(
        "SELECT ca.id, ca.name, COALESCE(ca.portrait_status, 'pending')
         FROM canonical_artists ca
         JOIN artwork_items ai ON ai.entity_kind = 'artist' AND ai.entity_id = ca.id
         WHERE ai.status IN ('found', 'found_stale', 'user_override')
           AND ai.image_hash IS NOT NULL
           AND ai.mime IS NOT NULL
           AND COALESCE(TRIM(ca.name), '') != ''
         ORDER BY ca.name ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let id: String = r.get(0)?;
        let name: String = r.get(1)?;
        let portrait_status: String = r.get(2)?;
        let alias_norm = crate::db::DbOperations::normalize_artist_alias(&name);
        Ok(EnrichmentArtistPortraitSummary {
            artwork_url: Some(format!("cadence-artist-art://{id}")),
            id,
            name,
            alias_norm,
            portrait_status,
            has_artwork: true,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateCoverCluster {
    pub cover_hash: String,
    pub release_count: usize,
    pub canonical_folder_count: usize,
    pub excluded_multi_disc_count: usize,
    pub distinct_artists: Vec<String>,
    pub distinct_canonical_folders: Vec<String>,
    pub sample_titles: Vec<String>,
    pub release_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateTitleCluster {
    pub normalized_title: String,
    pub display_title: String,
    pub release_count: usize,
    pub divergent_folder_count: usize,
    pub cover_hashes: Vec<String>,
    pub distinct_canonical_folders: Vec<String>,
    pub release_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorruptedDuplicateReport {
    pub total_online_releases: usize,
    pub releases_with_cover_hash: usize,
    pub duplicate_cover_clusters: Vec<DuplicateCoverCluster>,
    pub duplicate_title_clusters: Vec<DuplicateTitleCluster>,
    #[serde(skip)]
    pub flagged_release_ids: HashSet<String>,
    #[serde(skip)]
    pub coverless_release_ids: HashSet<String>,
    #[serde(skip)]
    pub missing_title_release_ids: HashSet<String>,
    #[serde(skip)]
    pub split_compilation_release_ids: HashSet<String>,
    pub flagged_release_count: usize,
    pub split_compilation_excluded_count: usize,
    pub multi_disc_collapsed_count: usize,
    pub safe_edition_excluded_count: usize,
}

pub fn list_watched_root_paths(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT folder_path FROM watched_folders ORDER BY length(folder_path) DESC")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn build_catalogue_folder_vocabulary(
    conn: &Connection,
) -> Result<super::matcher::CatalogueFolderVocabulary> {
    let mut vocab = super::matcher::CatalogueFolderVocabulary::default();

    // 1. Existing DB genre & language values (languages are extracted from genres/genre_tags & folder segments)
    {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT TRIM(genre) FROM tracks WHERE is_online != 0 AND COALESCE(TRIM(genre), '') != ''",
        )?;
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            let g_raw = row?;
            for lang in super::matcher::extract_language_tokens_from_text(&g_raw) {
                vocab.add_language(lang);
            }
            for part in g_raw.split([',', ';', '/']) {
                vocab.add_genre(part);
            }
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT genre_tags FROM releases WHERE COALESCE(TRIM(genre_tags), '') != ''",
        )?;
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            let s = row?;
            for lang in super::matcher::extract_language_tokens_from_text(&s) {
                vocab.add_language(lang);
            }
            if let Ok(arr) = serde_json::from_str::<Vec<String>>(&s) {
                for g in arr {
                    vocab.add_genre(&g);
                }
            } else {
                for part in s.split([',', ';', '/']) {
                    vocab.add_genre(part);
                }
            }
        }
    }

    // 2. Folder ancestor language discovery across online release folders (handles unpopulated language tags too)
    let watched_roots = list_watched_root_paths(conn).unwrap_or_default();
    let mut folder_paths = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT folder_path FROM releases r
             WHERE COALESCE(TRIM(r.folder_path), '') != ''
               AND EXISTS(SELECT 1 FROM tracks t WHERE t.release_id = r.id AND t.is_online != 0)",
        )?;
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            folder_paths.push(row?);
        }
    }
    for fp in &folder_paths {
        for seg in super::matcher::split_normalized_path_segments(fp) {
            if let Some(lang) = super::matcher::standard_language_token(&seg.to_ascii_lowercase()) {
                vocab.add_language(lang);
            }
        }
    }

    // 3. Canonical artists, aliases, track album_artist/composer, release artist_credit/composer
    {
        let mut stmt = conn.prepare("SELECT name FROM canonical_artists WHERE COALESCE(TRIM(name), '') != ''")?;
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            vocab.add_artist(&row?, 500);
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT ca.name, aa.alias_norm
             FROM artist_aliases aa
             JOIN canonical_artists ca ON ca.id = aa.canonical_artist_id",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (canon, alias_norm) = row?;
            vocab.add_artist_alias(&alias_norm, &canon, 8);
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT TRIM(artist_credit), COUNT(*) FROM releases
             WHERE COALESCE(TRIM(artist_credit), '') != ''
             GROUP BY TRIM(artist_credit)",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (name, cnt) = row?;
            vocab.add_artist(&name, (cnt.max(1) as usize).saturating_mul(2));
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT TRIM(composer_name), COUNT(*) FROM releases
             WHERE COALESCE(TRIM(composer_name), '') != ''
             GROUP BY TRIM(composer_name)",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (name, cnt) = row?;
            vocab.add_artist(&name, (cnt.max(1) as usize).saturating_mul(2));
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT TRIM(album_artist), COUNT(*) FROM tracks
             WHERE is_online != 0 AND COALESCE(TRIM(album_artist), '') != ''
             GROUP BY TRIM(album_artist)",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (name, cnt) = row?;
            vocab.add_artist(&name, cnt.max(1) as usize);
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT TRIM(composer), COUNT(*) FROM tracks
             WHERE is_online != 0 AND COALESCE(TRIM(composer), '') != ''
             GROUP BY TRIM(composer)",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (name, cnt) = row?;
            vocab.add_artist(&name, cnt.max(1) as usize);
        }
    }

    // 4. Universal folder-hierarchy reinforcement: if a non-structural ancestor immediately parents >= 3 distinct
    //    canonical album folders and is not a language or genre, add it as a low-weight candidate artist folder name.
    let mut parent_child_albums: HashMap<String, HashSet<String>> = HashMap::new();
    for fp in &folder_paths {
        let canon_album = super::matcher::canonical_album_folder(fp);
        let mut segs = super::matcher::split_normalized_path_segments(&canon_album);
        // Strip watched_root prefixes before inspecting parent segments
        let mut best_prefix = 0usize;
        for root in &watched_roots {
            let root_segs = super::matcher::split_normalized_path_segments(root);
            if !root_segs.is_empty()
                && segs.len() > root_segs.len()
                && segs[..root_segs.len()]
                    .iter()
                    .zip(root_segs.iter())
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
                && root_segs.len() > best_prefix
            {
                best_prefix = root_segs.len();
            }
        }
        if best_prefix > 0 {
            segs.drain(0..best_prefix);
        }
        if segs.len() >= 2 {
            let parent = segs[segs.len() - 2].trim().to_string();
            let leaf = segs[segs.len() - 1].trim().to_string();
            if !super::matcher::is_structural_bucket_name(&parent)
                && vocab.match_language(&parent).is_none()
                && vocab.match_genre(&parent).is_none()
            {
                parent_child_albums.entry(parent).or_default().insert(leaf);
            }
        }
    }
    for (parent, children) in parent_child_albums {
        if children.len() >= 3 {
            vocab.add_artist(&parent, 2);
        }
    }

    Ok(vocab)
}

fn is_missing_album_title(title: &str) -> bool {
    super::matcher::is_placeholder_value(title)
        || title.trim_start().get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("unknown"))
}

pub fn detect_corrupted_duplicate_releases(conn: &Connection) -> Result<CorruptedDuplicateReport> {
    let watched_roots = list_watched_root_paths(conn).unwrap_or_default();
    let vocab = build_catalogue_folder_vocabulary(conn).unwrap_or_default();

    struct ReleaseScanRow {
        release_id: String,
        title: String,
        artist: String,
        _folder_path: String,
        canonical_folder: String,
        exact_folder_norm: String,
        cover_hash: Option<String>,
        folder_evidence: super::matcher::ParsedFolderEvidence,
    }

    let mut stmt = conn.prepare(
        "SELECT r.id, r.title, r.artist_credit, r.folder_path,
                COALESCE(
                    NULLIF(TRIM(r.scan_cover_hash), ''),
                    CASE WHEN ai.source IN ('embedded', 'folder', 'sidecar') THEN NULLIF(TRIM(ai.image_hash), '') ELSE NULL END
                ) AS effective_hash,
                (NULLIF(TRIM(r.scan_cover_hash), '') IS NOT NULL OR
                 (ai.status IN ('found', 'user_override') AND NULLIF(TRIM(ai.image_hash), '') IS NOT NULL)) AS has_cover
         FROM releases r
         LEFT JOIN artwork_items ai ON ai.entity_kind = 'album' AND ai.entity_id = r.id
         WHERE EXISTS(SELECT 1 FROM tracks t WHERE t.release_id = r.id AND t.is_online != 0)",
    )?;

    let mut coverless_ids = HashSet::new();
    let mut rows_out: Vec<ReleaseScanRow> = Vec::new();
    let mut exact_folder_counts: HashMap<String, usize> = HashMap::new();
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, bool>(5)?,
        ))
    })? {
        let (release_id, title, artist, folder_path, cover_hash, has_cover) = row?;
        if !has_cover { coverless_ids.insert(release_id.clone()); }
        let exact_folder_norm = super::matcher::split_normalized_path_segments(&folder_path).join("/");
        *exact_folder_counts.entry(exact_folder_norm.clone()).or_insert(0) += 1;
        let canonical_folder = super::matcher::canonical_album_folder(&folder_path);
        let folder_evidence =
            super::matcher::parse_folder_path_evidence(&folder_path, &watched_roots, &vocab);
        rows_out.push(ReleaseScanRow {
            release_id,
            title,
            artist,
            _folder_path: folder_path,
            canonical_folder,
            exact_folder_norm,
            cover_hash: cover_hash.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            folder_evidence,
        });
    }

    let mut report = CorruptedDuplicateReport {
        missing_title_release_ids: rows_out.iter()
            .filter(|row| is_missing_album_title(&row.title)
                && !is_missing_album_title(&row.folder_evidence.album_title)
                && exact_folder_counts.get(&row.exact_folder_norm).copied().unwrap_or(0) < 3)
            .map(|row| row.release_id.clone())
            .collect(),
        coverless_release_ids: coverless_ids,
        total_online_releases: rows_out.len(),
        releases_with_cover_hash: rows_out.iter().filter(|r| r.cover_hash.is_some()).count(),
        ..Default::default()
    };

    // Split-compilation exclusion: an exact folder containing >= 3 distinct releases is treated as a split-compilation folder.
    for row in &rows_out {
        if exact_folder_counts
            .get(&row.exact_folder_norm)
            .copied()
            .unwrap_or(0)
            >= 3
        {
            report
                .split_compilation_release_ids
                .insert(row.release_id.clone());
        }
    }
    report.split_compilation_excluded_count = report.split_compilation_release_ids.len();

    // Group non-split-comp releases by cover hash
    let mut by_hash: HashMap<String, Vec<&ReleaseScanRow>> = HashMap::new();
    for row in &rows_out {
        if report.split_compilation_release_ids.contains(&row.release_id) {
            continue;
        }
        if let Some(ref h) = row.cover_hash {
            by_hash.entry(h.clone()).or_default().push(row);
        }
    }

    for (cover_hash, members) in by_hash {
        let mut by_canon: HashMap<String, Vec<&ReleaseScanRow>> = HashMap::new();
        for m in &members {
            by_canon
                .entry(m.canonical_folder.clone())
                .or_default()
                .push(*m);
        }
        let canon_count = by_canon.len();
        let excluded_multi_disc = members.len().saturating_sub(canon_count);
        if canon_count <= 1 {
            if excluded_multi_disc > 0 {
                report.multi_disc_collapsed_count += excluded_multi_disc;
            }
            continue;
        }

        // Check same-stem multi-version exclusion: if all canonical folders share the same base stem AND match their DB titles
        let base_stems: HashSet<String> = members
            .iter()
            .map(|m| super::matcher::strip_semantic_edition_suffix_for_clustering(&m.folder_evidence.album_title))
            .filter(|s| !s.is_empty())
            .collect();
        let all_titles_match_folders = members.iter().all(|m| {
            !super::matcher::is_placeholder_value(&m.title)
                && super::matcher::flexible_text_dist(&m.folder_evidence.album_title, &m.title) <= 0.30
        });
        if base_stems.len() == 1 && all_titles_match_folders {
            report.safe_edition_excluded_count += members.len();
            continue;
        }

        let mut distinct_artists: Vec<String> = members
            .iter()
            .filter_map(|m| m.folder_evidence.album_artist.clone().or_else(|| Some(m.artist.clone())))
            .filter(|a| !a.trim().is_empty())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        distinct_artists.sort();

        let mut distinct_canonical_folders: Vec<String> = by_canon.keys().cloned().collect();
        distinct_canonical_folders.sort();

        let mut sample_titles: Vec<String> = members
            .iter()
            .map(|m| m.title.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        sample_titles.sort();
        sample_titles.truncate(12);

        let release_ids: Vec<String> = members.iter().map(|m| m.release_id.clone()).collect();
        for rid in &release_ids {
            report.flagged_release_ids.insert(rid.clone());
        }

        report.duplicate_cover_clusters.push(DuplicateCoverCluster {
            cover_hash,
            release_count: members.len(),
            canonical_folder_count: canon_count,
            excluded_multi_disc_count: excluded_multi_disc,
            distinct_artists,
            distinct_canonical_folders,
            sample_titles,
            release_ids,
        });
    }
    report
        .duplicate_cover_clusters
        .sort_by(|a, b| b.canonical_folder_count.cmp(&a.canonical_folder_count).then_with(|| a.cover_hash.cmp(&b.cover_hash)));

    // Also detect corrupted duplicate titles (even without shared artwork, e.g. coverless albums stamped "Alaigal Oyivathillai")
    let mut by_norm_title: HashMap<String, Vec<&ReleaseScanRow>> = HashMap::new();
    for row in &rows_out {
        if report.split_compilation_release_ids.contains(&row.release_id)
            || is_missing_album_title(&row.title)
        {
            continue;
        }
        let stem = super::matcher::strip_semantic_edition_suffix_for_clustering(&row.title);
        if stem.len() < 4
            || matches!(
                stem.as_str(),
                "greatesthits" | "bestof" | "originals" | "gold" | "essential" | "collection" | "singles" | "live"
            )
        {
            continue;
        }
        by_norm_title.entry(stem).or_default().push(row);
    }
    for (norm_title, members) in by_norm_title {
        let distinct_canon: HashSet<String> = members.iter().map(|m| m.canonical_folder.clone()).collect();
        if distinct_canon.len() < 2 {
            continue;
        }
        let divergent_members: Vec<&ReleaseScanRow> = members
            .iter()
            .copied()
            .filter(|m| {
                !m.folder_evidence.album_title.trim().is_empty()
                    && super::matcher::flexible_text_dist(&m.folder_evidence.album_title, &m.title) > 0.35
            })
            .collect();
        if divergent_members.len() < 2
            && !(divergent_members.len() == 1
                && (distinct_canon.len() >= 3
                    || members
                        .iter()
                        .any(|m| report.flagged_release_ids.contains(&m.release_id))))
        {
            continue;
        }
        for m in &divergent_members {
            report.flagged_release_ids.insert(m.release_id.clone());
        }
        let mut distinct_canonical_folders: Vec<String> = distinct_canon.into_iter().collect();
        distinct_canonical_folders.sort();
        let mut cover_hashes: Vec<String> = members
            .iter()
            .filter_map(|m| m.cover_hash.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        cover_hashes.sort();
        let display_title = members
            .first()
            .map(|m| m.title.clone())
            .unwrap_or_else(|| norm_title.clone());
        let release_ids: Vec<String> = members.iter().map(|m| m.release_id.clone()).collect();
        report.duplicate_title_clusters.push(DuplicateTitleCluster {
            normalized_title: norm_title,
            display_title,
            release_count: members.len(),
            divergent_folder_count: divergent_members.len(),
            cover_hashes,
            distinct_canonical_folders,
            release_ids,
        });
    }
    report
        .duplicate_title_clusters
        .sort_by(|a, b| b.divergent_folder_count.cmp(&a.divergent_folder_count).then_with(|| b.release_count.cmp(&a.release_count)));

    report.flagged_release_count = report.flagged_release_ids.len();
    Ok(report)
}

pub fn is_release_in_corrupted_duplicate_cluster(conn: &Connection, release_id: &str) -> bool {
    let rid = strip_core_release_prefix(release_id);
    detect_corrupted_duplicate_releases(conn)
        .map(|rep| rep.flagged_release_ids.contains(rid))
        .unwrap_or(false)
}

pub fn enqueue_duplicate_hash_folder_enrichment(
    conn: &mut Connection,
    force_requeue_already_routed: bool,
    only_missing_or_stale: bool,
) -> Result<usize> {
    let report = detect_corrupted_duplicate_releases(conn)?;
    enqueue_corrupted_folder_evidence(conn, &report, force_requeue_already_routed, only_missing_or_stale)
}

fn enqueue_corrupted_folder_evidence(
    conn: &mut Connection,
    report: &CorruptedDuplicateReport,
    force_requeue_already_routed: bool,
    only_missing_or_stale: bool,
) -> Result<usize> {
    if report.flagged_release_ids.is_empty() {
        return Ok(0);
    }
    let now = epoch_secs();
    let mut queued = 0usize;
    for rid in &report.flagged_release_ids {
        if is_entity_or_field_user_locked(conn, "release", rid, "*")? { continue; }
        let cur: Option<(String, String)> = conn
            .query_row(
                "SELECT status, COALESCE(enrichment_route, 'standard')
                 FROM enrichment_album_state WHERE release_id = ?1",
                params![rid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((ref status, ref route)) = cur {
            if status == "user_locked" {
                continue;
            }
            if !force_requeue_already_routed && route == "folder_evidence" {
                continue;
            }
            if only_missing_or_stale {
                let art_state: Option<(String, Option<String>)> = conn
                    .query_row(
                        "SELECT status, source FROM artwork_items WHERE entity_kind='album' AND entity_id=?1",
                        params![rid],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let art_missing_or_stale = match art_state {
                    None => true,
                    Some((ref ast, ref asrc)) => {
                        matches!(ast.as_str(), "absent" | "found_stale")
                            || matches!(asrc.as_deref(), Some("embedded" | "folder" | "sidecar") | None)
                    }
                };
                let text_missing = matches!(status.as_str(), "no_match" | "pending" | "failed");
                if !text_missing && !art_missing_or_stale {
                    continue;
                }
            }
        }
        conn.execute(
            "INSERT INTO enrichment_album_state(release_id, status, attempt_count, next_retry_at, last_error, enrichment_route, updated_at)
             VALUES(?1, 'pending', 0, 0, NULL, 'folder_evidence', CURRENT_TIMESTAMP)
             ON CONFLICT(release_id) DO UPDATE SET
                status = 'pending',
                attempt_count = 0,
                next_retry_at = 0,
                last_error = NULL,
                enrichment_route = 'folder_evidence',
                updated_at = CURRENT_TIMESTAMP",
            params![rid],
        )?;
        // Also demote any polluted local cover so artwork worker fetches authentic artwork once match succeeds
        let _ = conn.execute(
            "UPDATE artwork_items SET status = 'found_stale'
             WHERE entity_kind = 'album' AND entity_id = ?1
               AND source IN ('embedded', 'folder', 'sidecar')
               AND status = 'found'",
            params![rid],
        );
        let _ = conn.execute(
            "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error)
             VALUES('album', ?1, 20, 0, 0, ?2, NULL)
             ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
                attempts = 0, next_retry_at = 0, last_error = NULL",
            params![rid, now],
        );
        queued += 1;
    }
    Ok(queued)
}

/// Seed folder evidence for missing titles or covers independently of corruption detection.
pub fn enqueue_folder_evidence_candidates(conn: &mut Connection) -> Result<usize> {
    let report = detect_corrupted_duplicate_releases(conn)?;
    let mut queued = enqueue_corrupted_folder_evidence(conn, &report, false, false)?;
    for rid in report.coverless_release_ids.union(&report.missing_title_release_ids) {
        if report.flagged_release_ids.contains(rid)
            || is_entity_or_field_user_locked(conn, "release", rid, "*")? {
            continue;
        }
        queued += conn.execute(
            "INSERT INTO enrichment_album_state(release_id, status, enrichment_route, next_retry_at)
             VALUES(?1, 'pending', 'folder_evidence', 0)
             ON CONFLICT(release_id) DO UPDATE SET status='pending', enrichment_route='folder_evidence',
                 attempt_count=0, next_retry_at=0, last_error=NULL, updated_at=CURRENT_TIMESTAMP
             WHERE enrichment_album_state.status != 'user_locked'
               AND COALESCE(enrichment_album_state.enrichment_route, 'standard') != 'folder_evidence'",
            params![rid],
        )?;
    }
    Ok(queued)
}

pub fn enqueue_rerun_all(
    conn: &mut Connection,
    only_duplicates: bool,
    route_mode: &str,
) -> Result<usize> {
    if only_duplicates {
        return enqueue_duplicate_hash_folder_enrichment(conn, true, false);
    }
    enqueue_rerun_with_options(conn, None, None, false, route_mode)
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SampleTrackResolution {
    pub release_id: String,
    pub track_id: String,
    pub route: String,
    pub provider: Option<String>,
    pub provenance: Option<String>,
    pub confidence: Option<f64>,
    pub status: String,
    pub reason_code: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackArtistAudit {
    pub migration_completed: bool,
    pub processed_tracks: usize,
    pub requeued_tracks: usize,
    pub cleaned_inferred_overlays: usize,
    pub baseline_missing_tracks: Option<usize>,
    pub current_missing_tracks: usize,
    pub known_track_artists: usize,
    pub resolved_by_route: BTreeMap<String, usize>,
    pub needs_review_by_reason: BTreeMap<String, usize>,
    pub unsupported_format_tracks: usize,
    pub strict_holdout_enabled: bool,
    pub sample_resolutions: Vec<SampleTrackResolution>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EnrichmentSupportAudit {
    pub summary: serde_json::Value,
    pub duplicate_cover_clusters: Vec<serde_json::Value>,
    pub duplicate_title_clusters: Vec<serde_json::Value>,
    pub flagged_samples: Vec<serde_json::Value>,
    #[serde(default)]
    pub track_artist_audit: TrackArtistAudit,
}

fn build_track_artist_audit(conn: &Connection) -> Result<TrackArtistAudit> {
    let checkpoint_row: Option<(i64, i64, i64, Option<i64>, Option<String>)> =
        if table_exists(conn, "enrichment_migration_checkpoints") {
            conn.query_row(
                "SELECT processed_tracks, requeued_tracks, cleaned_inferred_overlays,
                        baseline_missing_tracks, completed_at
                 FROM enrichment_migration_checkpoints
                 WHERE migration_key = ?1",
                params![TRACK_ARTIST_MIGRATION_KEY],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?
        } else {
            None
        };

    let (
        processed_tracks,
        requeued_tracks,
        cleaned_inferred_overlays,
        baseline_missing_tracks,
        migration_completed,
    ) = match checkpoint_row {
        Some((proc_t, req_t, cleaned, base_missing, completed_at)) => (
            proc_t.max(0) as usize,
            req_t.max(0) as usize,
            cleaned.max(0) as usize,
            base_missing.map(|v| v.max(0) as usize),
            completed_at.is_some(),
        ),
        None => (0, 0, 0, None, false),
    };

    let mut current_missing_tracks = 0usize;
    let mut known_track_artists = 0usize;
    {
        let mut stmt = conn.prepare(
            "SELECT COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), TRIM(t.artist_credit), '')
             FROM tracks t
             LEFT JOIN metadata_overlays ov_trk_artist
               ON ov_trk_artist.entity_type = 'track'
              AND ov_trk_artist.entity_id = t.id
              AND ov_trk_artist.field_name = 'track_artist'
             WHERE t.is_online != 0",
        )?;
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            if super::matcher::is_missing_track_artist(&row?) {
                current_missing_tracks += 1;
            } else {
                known_track_artists += 1;
            }
        }
    }

    let mut resolved_by_route: BTreeMap<String, usize> = BTreeMap::new();
    let mut needs_review_by_reason: BTreeMap<String, usize> = BTreeMap::new();
    let mut unsupported_format_tracks = 0usize;
    let mut sample_resolutions: Vec<SampleTrackResolution> = Vec::new();

    if table_exists(conn, "enrichment_track_state") {
        let mut stmt = conn.prepare(
            "SELECT ets.status, ets.resolution_route, ets.reason_code
             FROM enrichment_track_state ets
             JOIN tracks t ON t.id = ets.track_id
             WHERE t.is_online != 0",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })? {
            let (status, route, reason_code) = row?;
            match status.as_str() {
                "resolved_auto" => {
                    let key = if route.trim().is_empty() {
                        "unknown".to_string()
                    } else {
                        route
                    };
                    *resolved_by_route.entry(key).or_insert(0) += 1;
                }
                "needs_review" => {
                    let key = reason_code
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("unspecified")
                        .to_string();
                    *needs_review_by_reason.entry(key).or_insert(0) += 1;
                }
                "unsupported_format" => {
                    unsupported_format_tracks += 1;
                }
                _ => {}
            }
        }

        let has_prov_col = column_exists(conn, "metadata_overlays", "credit_provenance");
        let sample_sql = if has_prov_col {
            "SELECT ets.release_id, ets.track_id, ets.resolution_route, ets.provider,
                    ov_trk_artist.credit_provenance, ets.confidence, ets.status, ets.reason_code
             FROM enrichment_track_state ets
             JOIN tracks t ON t.id = ets.track_id
             LEFT JOIN metadata_overlays ov_trk_artist
               ON ov_trk_artist.entity_type = 'track'
              AND ov_trk_artist.entity_id = ets.track_id
              AND ov_trk_artist.field_name = 'track_artist'
             WHERE t.is_online != 0
             ORDER BY ets.updated_at DESC, ets.track_id ASC
             LIMIT 25"
        } else {
            "SELECT ets.release_id, ets.track_id, ets.resolution_route, ets.provider,
                    NULL, ets.confidence, ets.status, ets.reason_code
             FROM enrichment_track_state ets
             JOIN tracks t ON t.id = ets.track_id
             WHERE t.is_online != 0
             ORDER BY ets.updated_at DESC, ets.track_id ASC
             LIMIT 25"
        };
        let mut s_stmt = conn.prepare(sample_sql)?;
        for row in s_stmt.query_map([], |r| {
            Ok(SampleTrackResolution {
                release_id: r.get(0)?,
                track_id: r.get(1)?,
                route: r.get(2)?,
                provider: r.get(3)?,
                provenance: r.get(4)?,
                confidence: r.get(5)?,
                status: r.get(6)?,
                reason_code: r.get(7)?,
            })
        })? {
            sample_resolutions.push(row?);
        }
    }

    Ok(TrackArtistAudit {
        migration_completed,
        processed_tracks,
        requeued_tracks,
        cleaned_inferred_overlays,
        baseline_missing_tracks,
        current_missing_tracks,
        known_track_artists,
        resolved_by_route,
        needs_review_by_reason,
        unsupported_format_tracks,
        strict_holdout_enabled: get_strict_track_auto_apply(conn),
        sample_resolutions,
    })
}

pub fn build_enrichment_support_audit(conn: &Connection) -> Result<serde_json::Value> {
    let report = detect_corrupted_duplicate_releases(conn)?;
    let watched_roots = list_watched_root_paths(conn).unwrap_or_default();
    let vocab = build_catalogue_folder_vocabulary(conn).unwrap_or_default();

    let mut route_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut status_counts: BTreeMap<String, usize> = BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT COALESCE(e.enrichment_route, 'standard'), COALESCE(e.status, 'pending')
             FROM releases r
             LEFT JOIN enrichment_album_state e ON e.release_id = r.id
             WHERE EXISTS(SELECT 1 FROM tracks t WHERE t.release_id = r.id AND t.is_online != 0)",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (route, st) = row?;
            *route_counts.entry(route).or_insert(0) += 1;
            *status_counts.entry(st).or_insert(0) += 1;
        }
    }

    // Compact duplicate cover clusters & sample parsed folder evidence (capped to keep support/IPC payloads small)
    let cover_clusters: Vec<serde_json::Value> = report
        .duplicate_cover_clusters
        .iter()
        .take(50)
        .map(|c| {
            serde_json::json!({
                "coverHash": c.cover_hash,
                "releaseCount": c.release_count,
                "canonicalFolderCount": c.canonical_folder_count,
                "excludedMultiDiscCount": c.excluded_multi_disc_count,
                "distinctArtists": c.distinct_artists.iter().take(12).collect::<Vec<_>>(),
                "sampleTitles": c.sample_titles.iter().take(12).collect::<Vec<_>>(),
                "sampleCanonicalFolders": c.distinct_canonical_folders.iter().take(12).collect::<Vec<_>>(),
                "sampleReleaseIds": c.release_ids.iter().take(20).collect::<Vec<_>>(),
            })
        })
        .collect();

    let title_clusters: Vec<serde_json::Value> = report
        .duplicate_title_clusters
        .iter()
        .take(50)
        .map(|c| {
            serde_json::json!({
                "normalizedTitle": c.normalized_title,
                "displayTitle": c.display_title,
                "releaseCount": c.release_count,
                "divergentFolderCount": c.divergent_folder_count,
                "coverHashes": c.cover_hashes,
                "sampleCanonicalFolders": c.distinct_canonical_folders.iter().take(12).collect::<Vec<_>>(),
                "sampleReleaseIds": c.release_ids.iter().take(20).collect::<Vec<_>>(),
            })
        })
        .collect();

    let mut flagged_samples = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT r.id, r.title, r.artist_credit, r.folder_path, r.scan_cover_hash,
                    COALESCE(e.status, 'pending'), COALESCE(e.enrichment_route, 'standard'),
                    e.provider, e.distance, e.folder_evidence_json
             FROM releases r
             LEFT JOIN enrichment_album_state e ON e.release_id = r.id
             WHERE EXISTS(SELECT 1 FROM tracks t WHERE t.release_id = r.id AND t.is_online != 0)
             ORDER BY r.title ASC, r.id ASC",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<f64>>(8)?,
                r.get::<_, Option<String>>(9)?,
            ))
        })? {
            let (rid, title, artist, folder_path, cover_hash, status, route, provider, dist, fe_json) = row?;
            if !report.flagged_release_ids.contains(&rid)
                && !report.coverless_release_ids.contains(&rid)
                && !report.missing_title_release_ids.contains(&rid)
                && route != "folder_evidence" {
                continue;
            }
            if flagged_samples.len() >= 100 {
                break;
            }
            let parsed = fe_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                .unwrap_or_else(|| {
                    serde_json::to_value(super::matcher::parse_folder_path_evidence(
                        &folder_path,
                        &watched_roots,
                        &vocab,
                    ))
                    .unwrap_or(serde_json::Value::Null)
                });
            let mut track_names = Vec::new();
            if let Ok(mut tstmt) = conn.prepare(
                "SELECT file_name FROM tracks WHERE release_id = ?1 AND is_online != 0 ORDER BY disc_number, track_number, file_name LIMIT 12",
            ) {
                if let Ok(trows) = tstmt.query_map(params![rid], |tr| tr.get::<_, String>(0)) {
                    for tr in trows.flatten() {
                        track_names.push(tr);
                    }
                }
            }
            flagged_samples.push(serde_json::json!({
                "routeReasons": {
                    "corruptedDuplicate": report.flagged_release_ids.contains(&rid),
                    "missingCover": report.coverless_release_ids.contains(&rid),
                    "missingTitle": report.missing_title_release_ids.contains(&rid)
                },
                "releaseId": rid,
                "dbTitle": title,
                "dbArtist": artist,
                "folder": super::matcher::canonical_album_folder(&folder_path),
                "scanCoverHash": cover_hash,
                "status": status,
                "route": route,
                "provider": provider,
                "distance": dist,
                "parsedFolderEvidence": parsed,
                "sampleTrackFiles": track_names,
            }));
        }
    }

    let track_artist_audit = build_track_artist_audit(conn)?;
    let audit = EnrichmentSupportAudit {
        summary: serde_json::json!({
            "totalOnlineReleases": report.total_online_releases,
            "releasesWithCoverHash": report.releases_with_cover_hash,
            "duplicateCoverClusterCount": report.duplicate_cover_clusters.len(),
            "duplicateTitleClusterCount": report.duplicate_title_clusters.len(),
            "flaggedReleaseCount": report.flagged_release_count,
            "coverlessReleaseCount": report.coverless_release_ids.len(),
            "missingTitleReleaseCount": report.missing_title_release_ids.len(),
            "splitCompilationExcludedCount": report.split_compilation_excluded_count,
            "multiDiscCollapsedCount": report.multi_disc_collapsed_count,
            "safeEditionExcludedCount": report.safe_edition_excluded_count,
            "routeCounts": route_counts,
            "statusCounts": status_counts,
            "vocabularyStats": {
                "languages": vocab.known_languages.len(),
                "genres": vocab.known_genres.len(),
                "artistAliases": vocab.known_artists.len(),
            }
        }),
        duplicate_cover_clusters: cover_clusters,
        duplicate_title_clusters: title_clusters,
        flagged_samples,
        track_artist_audit,
    };

    Ok(serde_json::to_value(audit).unwrap_or_else(|_| serde_json::json!({})))
}
