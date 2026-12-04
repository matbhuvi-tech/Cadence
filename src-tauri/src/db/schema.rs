use rusqlite::{params, Connection, Result};

pub fn initialize_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;

        CREATE TABLE IF NOT EXISTS curation_drafts (
            album_id TEXT PRIMARY KEY,
            draft_json TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS curation_draft_revisions (
            sequence INTEGER PRIMARY KEY AUTOINCREMENT,
            album_id TEXT NOT NULL,
            revision TEXT NOT NULL,
            UNIQUE (album_id, revision)
        );

        CREATE TABLE IF NOT EXISTS curation_evidence_runs (
            id TEXT PRIMARY KEY,
            album_id TEXT NOT NULL,
            requested_at TEXT NOT NULL,
            completed_at TEXT NOT NULL,
            trigger TEXT NOT NULL,
            outcome TEXT NOT NULL,
            payload_json TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_curation_evidence_album
            ON curation_evidence_runs(album_id, requested_at DESC);
        CREATE TABLE IF NOT EXISTS curation_current_evidence (
            album_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES curation_evidence_runs(id)
        );

        CREATE TABLE IF NOT EXISTS storage_mounts (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            mount_path TEXT NOT NULL UNIQUE,
            mount_type TEXT NOT NULL,
            file_system TEXT NOT NULL,
            total_bytes INTEGER NOT NULL DEFAULT 0,
            used_bytes INTEGER NOT NULL DEFAULT 0,
            is_readonly_locked INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'online',
            health_score TEXT NOT NULL DEFAULT 'healthy',
            smart_ok INTEGER NOT NULL DEFAULT 1,
            temp_celsius REAL NOT NULL DEFAULT 35.0,
            last_seen_timestamp TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS watched_folders (
            id TEXT PRIMARY KEY,
            mount_id TEXT NOT NULL,
            folder_path TEXT NOT NULL UNIQUE,
            display_name TEXT NOT NULL,
            scan_mode TEXT NOT NULL DEFAULT 'realtime',
            ignore_patterns TEXT,
            is_enabled INTEGER NOT NULL DEFAULT 1,
            last_scanned_timestamp TEXT,
            FOREIGN KEY(mount_id) REFERENCES storage_mounts(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS master_albums (
            id TEXT PRIMARY KEY,
            canonical_title TEXT NOT NULL,
            canonical_artist TEXT NOT NULL,
            default_release_id TEXT REFERENCES releases(id) ON DELETE SET NULL,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS releases (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            folder_path TEXT NOT NULL,
            folder_name TEXT NOT NULL,
            artist_credit TEXT NOT NULL,
            composer_name TEXT,
            release_year INTEGER,
            genre_tags TEXT,
            front_cover_url TEXT,
            backdrop_url TEXT,
            target_folder_path TEXT,
            is_compilation INTEGER NOT NULL DEFAULT 0,
            physical_combo_title TEXT,
            master_album_id TEXT REFERENCES master_albums(id) ON DELETE SET NULL,
            is_favorite INTEGER NOT NULL DEFAULT 0,
            scan_cover_hash TEXT,
            scan_cover_source TEXT,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS tracks (
            id TEXT PRIMARY KEY,
            release_id TEXT NOT NULL,
            mount_id TEXT NOT NULL,
            folder_path TEXT NOT NULL,
            folder_name TEXT NOT NULL,
            file_path TEXT NOT NULL UNIQUE,
            file_name TEXT NOT NULL,
            file_size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            title TEXT NOT NULL,
            artist_credit TEXT NOT NULL,
            album_title TEXT NOT NULL,
            release_year INTEGER,
            track_number INTEGER,
            genre TEXT,
            composer TEXT,
            duration_secs REAL NOT NULL DEFAULT 0.0,
            format TEXT NOT NULL,
            sample_rate INTEGER,
            bit_depth INTEGER,
            channels INTEGER,
            dr_score INTEGER,
            has_embedded_art INTEGER NOT NULL DEFAULT 0,
            sidecar_status TEXT NOT NULL DEFAULT 'in_sync',
            sidecar_edits_json TEXT,
            is_online INTEGER NOT NULL DEFAULT 1,
            work_title TEXT,
            movement_number TEXT,
            movement_title TEXT,
            is_compilation INTEGER NOT NULL DEFAULT 0,
            album_artist TEXT,
            original_album TEXT,
            original_year INTEGER,
            acoustid_fingerprint TEXT,
            musicbrainz_recording_id TEXT,
            created_at TEXT NOT NULL,
            FOREIGN KEY(release_id) REFERENCES releases(id) ON DELETE CASCADE,
            FOREIGN KEY(mount_id) REFERENCES storage_mounts(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS skipped_files (
            id TEXT PRIMARY KEY,
            file_path TEXT NOT NULL UNIQUE,
            file_name TEXT NOT NULL,
            category TEXT NOT NULL,
            diagnostic_error TEXT NOT NULL,
            timestamp TEXT NOT NULL,
            is_ignored INTEGER NOT NULL DEFAULT 0,
            mtime INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS scan_history (
            id TEXT PRIMARY KEY,
            folder_path TEXT NOT NULL,
            start_timestamp TEXT NOT NULL,
            end_timestamp TEXT,
            total_discovered INTEGER NOT NULL DEFAULT 0,
            imported_count INTEGER NOT NULL DEFAULT 0,
            updated_count INTEGER NOT NULL DEFAULT 0,
            skipped_count INTEGER NOT NULL DEFAULT 0,
            duration_secs REAL NOT NULL DEFAULT 0.0,
            status TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS artwork_cache_state (
            id TEXT PRIMARY KEY,
            entity_type TEXT NOT NULL,
            source_path TEXT NOT NULL,
            cache_path TEXT,
            status TEXT NOT NULL,
            source_mtime INTEGER NOT NULL DEFAULT 0,
            file_size INTEGER,
            width INTEGER,
            height INTEGER,
            checked_at TEXT NOT NULL
        );

        -- 1. Canonical Artist Entities (1 row per real human/ensemble)
        CREATE TABLE IF NOT EXISTS canonical_artists (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            sort_name TEXT,
            mbid TEXT,
            apple_artist_id TEXT,
            portrait_url TEXT,
            portrait_status TEXT NOT NULL DEFAULT 'pending',
            portrait_checked_at INTEGER,
            bio_summary TEXT,
            era_active TEXT,
            primary_role TEXT NOT NULL DEFAULT 'Performer',
            created_at TEXT NOT NULL
        );

        -- 2. Artist Aliases (Prevents duplicates like 'A.R. Rahman' vs 'A. R. Rahman')
        CREATE TABLE IF NOT EXISTS artist_aliases (
            alias_norm TEXT PRIMARY KEY,
            canonical_artist_id TEXT NOT NULL REFERENCES canonical_artists(id) ON DELETE CASCADE
        );

        -- 3. Track-to-Artist Credits Junction (Many-to-Many with Role)
        CREATE TABLE IF NOT EXISTS track_artist_credits (
            track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
            canonical_artist_id TEXT NOT NULL REFERENCES canonical_artists(id) ON DELETE CASCADE,
            role TEXT NOT NULL DEFAULT 'Performer',
            join_phrase TEXT,
            credit_order INTEGER NOT NULL DEFAULT 0,
            origin TEXT NOT NULL DEFAULT 'file_tag',
            provider TEXT,
            locked INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            PRIMARY KEY (track_id, canonical_artist_id, role)
        );

        -- 4. Playlists and Curated Archival Stacks
        CREATE TABLE IF NOT EXISTS playlists (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            description TEXT,
            cover_art_url TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            tags TEXT,
            listening_notes TEXT
        );

        CREATE TABLE IF NOT EXISTS playlist_tracks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            added_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS acoustid_cache (
            fingerprint TEXT PRIMARY KEY,
            duration INTEGER NOT NULL,
            mbid TEXT,
            canonical_title TEXT,
            canonical_year INTEGER,
            score REAL,
            resolved_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_tracks_file_path ON tracks(file_path);
        CREATE INDEX IF NOT EXISTS idx_tracks_mount_id ON tracks(mount_id);
        CREATE INDEX IF NOT EXISTS idx_tracks_release_id ON tracks(release_id);
        CREATE INDEX IF NOT EXISTS idx_tracks_mtime ON tracks(mtime);
        CREATE INDEX IF NOT EXISTS idx_releases_folder_path ON releases(folder_path);
        CREATE INDEX IF NOT EXISTS idx_watched_folders_mount ON watched_folders(mount_id);
        CREATE INDEX IF NOT EXISTS idx_artwork_cache_state_status ON artwork_cache_state(status);
        CREATE INDEX IF NOT EXISTS idx_track_artist_credits_track ON track_artist_credits(track_id);
        CREATE INDEX IF NOT EXISTS idx_track_artist_credits_artist ON track_artist_credits(canonical_artist_id);
        CREATE INDEX IF NOT EXISTS idx_track_artist_credits_role ON track_artist_credits(role);
        CREATE INDEX IF NOT EXISTS idx_artist_aliases_artist ON artist_aliases(canonical_artist_id);
        CREATE INDEX IF NOT EXISTS idx_canonical_artists_name ON canonical_artists(name);
        CREATE INDEX IF NOT EXISTS idx_canonical_artists_portrait_status ON canonical_artists(portrait_status);
        CREATE INDEX IF NOT EXISTS idx_playlist_tracks_playlist ON playlist_tracks(playlist_id);
        CREATE INDEX IF NOT EXISTS idx_playlist_tracks_track ON playlist_tracks(track_id);

        CREATE TABLE IF NOT EXISTS user_split_releases (
            release_id TEXT PRIMARY KEY,
            created_at INTEGER NOT NULL
        );

        -- 5. Asynchronous Background Commit Queue
        CREATE TABLE IF NOT EXISTS commit_queue_batches (
            id TEXT PRIMARY KEY,
            description TEXT NOT NULL,
            total_tracks INTEGER NOT NULL,
            destination TEXT NOT NULL CHECK(destination IN ('embedded', 'sidecar')),
            force_override INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL CHECK(status IN ('pending', 'processing', 'paused_playback', 'paused_mount_offline', 'completed', 'failed', 'cancelled')),
            created_at TEXT NOT NULL,
            completed_at TEXT
        );

        CREATE TABLE IF NOT EXISTS commit_artwork_results (
            id TEXT PRIMARY KEY,
            thumbnail_url TEXT NOT NULL,
            jpeg BLOB
        );

        CREATE TABLE IF NOT EXISTS commit_queue_items (
            id TEXT PRIMARY KEY,
            batch_id TEXT NOT NULL REFERENCES commit_queue_batches(id) ON DELETE CASCADE,
            track_id TEXT NOT NULL,
            file_path TEXT NOT NULL,
            mount_id TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            backup_json TEXT NOT NULL,
            expected_crc TEXT,
            status TEXT NOT NULL CHECK(status IN ('pending', 'in_flight', 'completed', 'failed', 'cancelled')),
            retry_count INTEGER NOT NULL DEFAULT 0,
            error_message TEXT,
            written_bytes INTEGER DEFAULT 0,
            started_at TEXT,
            completed_at TEXT,
            artwork_result_id TEXT REFERENCES commit_artwork_results(id)
        );

        CREATE INDEX IF NOT EXISTS idx_commit_queue_status ON commit_queue_items(status, batch_id);
        CREATE INDEX IF NOT EXISTS idx_commit_queue_mount ON commit_queue_items(mount_id, status);
        CREATE INDEX IF NOT EXISTS idx_commit_queue_track ON commit_queue_items(track_id);
        CREATE UNIQUE INDEX IF NOT EXISTS idx_commit_queue_unique_pending ON commit_queue_items(track_id) WHERE status = 'pending';

        -- 6. Compilation Provenance Cache
        CREATE TABLE IF NOT EXISTS compilation_provenance_cache (
            hash_key TEXT PRIMARY KEY,
            album_id TEXT NOT NULL,
            album_title TEXT NOT NULL,
            input_params_json TEXT NOT NULL,
            response_json TEXT NOT NULL,
            model_version TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_compilation_cache_created_at ON compilation_provenance_cache(created_at);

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
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            PRIMARY KEY (entity_type, entity_id, field_name)
        );
        CREATE INDEX IF NOT EXISTS idx_metadata_overlays_entity
            ON metadata_overlays(entity_type, entity_id);
        "
    )?;

    // Non-destructive column additions for existing databases
    let _ = conn.execute(
        "CREATE TABLE IF NOT EXISTS master_albums (
            id TEXT PRIMARY KEY,
            canonical_title TEXT NOT NULL,
            canonical_artist TEXT NOT NULL,
            default_release_id TEXT REFERENCES releases(id) ON DELETE SET NULL,
            created_at INTEGER NOT NULL
        )",
        [],
    );
    let has_master_album_id = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('releases') WHERE name = 'master_album_id')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_master_album_id {
        let _ = conn.execute("ALTER TABLE releases ADD COLUMN master_album_id TEXT REFERENCES master_albums(id) ON DELETE SET NULL", []);
    }
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_releases_master_album ON releases(master_album_id)", []);

    let _ = conn.execute("ALTER TABLE canonical_artists ADD COLUMN portrait_status TEXT NOT NULL DEFAULT 'pending'", []);
    let _ = conn.execute("ALTER TABLE canonical_artists ADD COLUMN portrait_checked_at INTEGER", []);
    let _ = conn.execute("ALTER TABLE skipped_files ADD COLUMN mtime INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE releases ADD COLUMN is_compilation INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE releases ADD COLUMN physical_combo_title TEXT", []);
    let _ = conn.execute("ALTER TABLE releases ADD COLUMN is_favorite INTEGER NOT NULL DEFAULT 0", []);
    let has_scan_cover_hash = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('releases') WHERE name = 'scan_cover_hash')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_scan_cover_hash {
        let _ = conn.execute("ALTER TABLE releases ADD COLUMN scan_cover_hash TEXT", []);
    }
    let has_scan_cover_source = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('releases') WHERE name = 'scan_cover_source')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_scan_cover_source {
        let _ = conn.execute("ALTER TABLE releases ADD COLUMN scan_cover_source TEXT", []);
    }
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_releases_scan_cover_hash ON releases(scan_cover_hash)", []);
    let _ = conn.execute("ALTER TABLE tracks ADD COLUMN is_compilation INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE tracks ADD COLUMN album_artist TEXT", []);
    let _ = conn.execute("ALTER TABLE tracks ADD COLUMN original_album TEXT", []);
    let _ = conn.execute("ALTER TABLE tracks ADD COLUMN original_year INTEGER", []);
    let _ = conn.execute("ALTER TABLE tracks ADD COLUMN acoustid_fingerprint TEXT", []);
    let _ = conn.execute("ALTER TABLE tracks ADD COLUMN musicbrainz_recording_id TEXT", []);

    // Create indices on migrated columns safely
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_tracks_acoustid ON tracks(acoustid_fingerprint)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_tracks_mbid ON tracks(musicbrainz_recording_id)", []);

    // Ensure user_split_releases exists on upgraded databases
    let _ = conn.execute(
        "CREATE TABLE IF NOT EXISTS user_split_releases (
            release_id TEXT PRIMARY KEY,
            created_at INTEGER NOT NULL
        )",
        [],
    );

    // Ensure commit queue tables and indexes exist on upgraded databases
    let _ = conn.execute(
        "CREATE TABLE IF NOT EXISTS commit_queue_batches (
            id TEXT PRIMARY KEY,
            description TEXT NOT NULL,
            total_tracks INTEGER NOT NULL,
            destination TEXT NOT NULL CHECK(destination IN ('embedded', 'sidecar')),
            force_override INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL CHECK(status IN ('pending', 'processing', 'paused_playback', 'paused_mount_offline', 'completed', 'failed', 'cancelled')),
            created_at TEXT NOT NULL,
            completed_at TEXT
        )",
        [],
    );
    let _ = conn.execute(
        "CREATE TABLE IF NOT EXISTS commit_queue_items (
            id TEXT PRIMARY KEY,
            batch_id TEXT NOT NULL REFERENCES commit_queue_batches(id) ON DELETE CASCADE,
            track_id TEXT NOT NULL,
            file_path TEXT NOT NULL,
            mount_id TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            backup_json TEXT NOT NULL,
            expected_crc TEXT,
            status TEXT NOT NULL CHECK(status IN ('pending', 'in_flight', 'completed', 'failed', 'cancelled')),
            retry_count INTEGER NOT NULL DEFAULT 0,
            error_message TEXT,
            written_bytes INTEGER DEFAULT 0,
            started_at TEXT,
            completed_at TEXT
        )",
        [],
    );
    let _ = conn.execute("ALTER TABLE commit_queue_items ADD COLUMN expected_crc TEXT", []);
    let has_artwork_result: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('commit_queue_items') WHERE name = 'artwork_result_id')",
        [],
        |row| row.get(0),
    )?;
    if !has_artwork_result {
        conn.execute("ALTER TABLE commit_queue_items ADD COLUMN artwork_result_id TEXT REFERENCES commit_artwork_results(id)", [])?;
    }
    let has_artwork_jpeg: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('commit_artwork_results') WHERE name = 'jpeg')",
        [],
        |row| row.get(0),
    )?;
    if !has_artwork_jpeg {
        conn.execute("ALTER TABLE commit_artwork_results ADD COLUMN jpeg BLOB", [])?;
    }
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_commit_queue_status ON commit_queue_items(status, batch_id)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_commit_queue_mount ON commit_queue_items(mount_id, status)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_commit_queue_track ON commit_queue_items(track_id)", []);
    let _ = conn.execute("CREATE UNIQUE INDEX IF NOT EXISTS idx_commit_queue_unique_pending ON commit_queue_items(track_id) WHERE status = 'pending'", []);

    // Ensure compilation_provenance_cache exists on upgraded databases
    let _ = conn.execute(
        "CREATE TABLE IF NOT EXISTS compilation_provenance_cache (
            hash_key TEXT PRIMARY KEY,
            album_id TEXT NOT NULL,
            album_title TEXT NOT NULL,
            input_params_json TEXT NOT NULL,
            response_json TEXT NOT NULL,
            model_version TEXT NOT NULL,
            created_at INTEGER NOT NULL
        )",
        [],
    );
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_compilation_cache_created_at ON compilation_provenance_cache(created_at)", []);

    // Ensure curation_decision_traces exists on upgraded databases
    let _ = conn.execute(
        "CREATE TABLE IF NOT EXISTS curation_decision_traces (
            album_id TEXT PRIMARY KEY,
            album_hash TEXT,
            matched_release_id TEXT,
            outcome_status TEXT NOT NULL,
            headline_summary TEXT NOT NULL,
            field_traces_json TEXT NOT NULL,
            candidate_telemetry_json TEXT NOT NULL,
            duration_ms INTEGER,
            engine_version TEXT,
            updated_at TEXT NOT NULL
        )",
        [],
    );
    let _ = conn.execute("ALTER TABLE curation_decision_traces ADD COLUMN album_hash TEXT", []);
    let _ = conn.execute("ALTER TABLE curation_decision_traces ADD COLUMN headline_summary TEXT", []);
    let _ = conn.execute("ALTER TABLE curation_decision_traces ADD COLUMN field_traces_json TEXT", []);
    let _ = conn.execute("ALTER TABLE curation_decision_traces ADD COLUMN candidate_telemetry_json TEXT", []);
    let _ = conn.execute("ALTER TABLE curation_decision_traces ADD COLUMN duration_ms INTEGER", []);
    let _ = conn.execute("ALTER TABLE curation_decision_traces ADD COLUMN engine_version TEXT", []);
    let _ = conn.execute("ALTER TABLE curation_decision_traces ADD COLUMN updated_at TEXT", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_curation_traces_status ON curation_decision_traces(outcome_status)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_curation_traces_updated_at ON curation_decision_traces(updated_at)", []);

    let has_disc_number = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('tracks') WHERE name = 'disc_number')",
        [], |row| row.get::<_, bool>(0),
    )?;
    if !has_disc_number {
        conn.execute("ALTER TABLE tracks ADD COLUMN disc_number INTEGER", [])?;
    }
    conn.execute(
        "CREATE TABLE IF NOT EXISTS renderer_pacing_settings (
            renderer_id TEXT PRIMARY KEY,
            config_json TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        )",
        [],
    )?;
    upgrade_artist_credits_and_canonical_indexes(conn)?;
    super::curate_identity::initialize(conn)?;
    Ok(())
}

fn schema_table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        params![table],
        |r| r.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

fn schema_column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
        params![table, column],
        |r| r.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

fn deduplicate_canonical_artists_by_column(conn: &Connection, col: &str) -> Result<()> {
    let dup_keys: Vec<String> = {
        let sql = format!(
            "SELECT {col} FROM canonical_artists
             WHERE {col} IS NOT NULL AND TRIM({col}) != ''
             GROUP BY {col}
             HAVING COUNT(*) > 1"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows
    };
    if dup_keys.is_empty() {
        return Ok(());
    }

    let has_aliases = schema_table_exists(conn, "artist_aliases");
    let has_credits = schema_table_exists(conn, "track_artist_credits");
    let has_artwork_items = schema_table_exists(conn, "artwork_items");
    let has_artwork_queue = schema_table_exists(conn, "artwork_queue");

    for key_val in dup_keys {
        let candidates: Vec<(
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        )> = {
            let sql = format!(
                "SELECT id, sort_name, mbid, apple_artist_id, portrait_url, bio_summary, era_active
                 FROM canonical_artists
                 WHERE {col} = ?1
                 ORDER BY CASE WHEN portrait_status = 'enriched' THEN 0 ELSE 1 END ASC,
                          CASE WHEN portrait_url IS NOT NULL AND TRIM(portrait_url) != '' THEN 0 ELSE 1 END ASC,
                          created_at ASC,
                          rowid ASC"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt
                .query_map(params![key_val], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows
        };

        if candidates.len() <= 1 {
            continue;
        }

        let keeper_id = candidates[0].0.clone();
        let mut merged_sort = candidates[0].1.clone().filter(|s| !s.trim().is_empty());
        let mut merged_mbid = candidates[0].2.clone().filter(|s| !s.trim().is_empty());
        let mut merged_apple = candidates[0].3.clone().filter(|s| !s.trim().is_empty());
        let mut merged_portrait = candidates[0].4.clone().filter(|s| !s.trim().is_empty());
        let mut merged_bio = candidates[0].5.clone().filter(|s| !s.trim().is_empty());
        let mut merged_era = candidates[0].6.clone().filter(|s| !s.trim().is_empty());

        for (dup_id, sort_name, mbid, apple_id, portrait_url, bio_summary, era_active) in
            candidates.into_iter().skip(1)
        {
            if merged_sort.is_none() {
                merged_sort = sort_name.filter(|s| !s.trim().is_empty());
            }
            if merged_mbid.is_none() {
                merged_mbid = mbid.filter(|s| !s.trim().is_empty());
            }
            if merged_apple.is_none() {
                merged_apple = apple_id.filter(|s| !s.trim().is_empty());
            }
            if merged_portrait.is_none() {
                merged_portrait = portrait_url.filter(|s| !s.trim().is_empty());
            }
            if merged_bio.is_none() {
                merged_bio = bio_summary.filter(|s| !s.trim().is_empty());
            }
            if merged_era.is_none() {
                merged_era = era_active.filter(|s| !s.trim().is_empty());
            }

            if has_aliases {
                conn.execute(
                    "UPDATE OR IGNORE artist_aliases
                     SET canonical_artist_id = ?1
                     WHERE canonical_artist_id = ?2",
                    params![keeper_id, dup_id],
                )?;
                conn.execute(
                    "DELETE FROM artist_aliases WHERE canonical_artist_id = ?1",
                    params![dup_id],
                )?;
            }

            if has_credits {
                conn.execute(
                    "INSERT OR IGNORE INTO track_artist_credits
                        (track_id, canonical_artist_id, role, join_phrase, credit_order, origin, provider, locked, updated_at)
                     SELECT track_id, ?1, role, join_phrase, credit_order, origin, provider, locked, updated_at
                     FROM track_artist_credits
                     WHERE canonical_artist_id = ?2",
                    params![keeper_id, dup_id],
                )?;
                conn.execute(
                    "DELETE FROM track_artist_credits WHERE canonical_artist_id = ?1",
                    params![dup_id],
                )?;
            }

            if has_artwork_items {
                conn.execute(
                    "INSERT OR IGNORE INTO artwork_items
                        (entity_kind, entity_id, status, image_hash, mime, width, height, size_bytes, source, source_path, ref_mtime, trace_json, updated_at)
                     SELECT entity_kind, ?1, status, image_hash, mime, width, height, size_bytes, source, source_path, ref_mtime, trace_json, updated_at
                     FROM artwork_items
                     WHERE entity_kind = 'artist' AND entity_id = ?2",
                    params![keeper_id, dup_id],
                )?;
                conn.execute(
                    "DELETE FROM artwork_items WHERE entity_kind = 'artist' AND entity_id = ?1",
                    params![dup_id],
                )?;
            }

            if has_artwork_queue {
                conn.execute(
                    "DELETE FROM artwork_queue WHERE entity_kind = 'artist' AND entity_id = ?1",
                    params![dup_id],
                )?;
            }

            conn.execute(
                "DELETE FROM canonical_artists WHERE id = ?1",
                params![dup_id],
            )?;
        }

        conn.execute(
            "UPDATE canonical_artists
             SET sort_name = COALESCE(NULLIF(TRIM(sort_name), ''), ?2),
                 mbid = COALESCE(NULLIF(TRIM(mbid), ''), ?3),
                 apple_artist_id = COALESCE(NULLIF(TRIM(apple_artist_id), ''), ?4),
                 portrait_url = COALESCE(NULLIF(TRIM(portrait_url), ''), ?5),
                 bio_summary = COALESCE(NULLIF(TRIM(bio_summary), ''), ?6),
                 era_active = COALESCE(NULLIF(TRIM(era_active), ''), ?7)
             WHERE id = ?1",
            params![
                keeper_id,
                merged_sort,
                merged_mbid,
                merged_apple,
                merged_portrait,
                merged_bio,
                merged_era,
            ],
        )?;
    }

    Ok(())
}

/// Idempotently upgrades `track_artist_credits` provenance columns and deduplicates
/// `canonical_artists` provider ID collisions before creating partial unique indexes.
pub fn upgrade_artist_credits_and_canonical_indexes(conn: &Connection) -> Result<()> {
    if schema_table_exists(conn, "track_artist_credits") {
        for (col_name, col_def) in [
            ("origin", "TEXT NOT NULL DEFAULT 'file_tag'"),
            ("provider", "TEXT"),
            ("locked", "INTEGER NOT NULL DEFAULT 0"),
            ("updated_at", "TEXT NOT NULL DEFAULT ''"),
        ] {
            if !schema_column_exists(conn, "track_artist_credits", col_name) {
                conn.execute(
                    &format!("ALTER TABLE track_artist_credits ADD COLUMN {col_name} {col_def}"),
                    [],
                )?;
                if col_name == "updated_at" {
                    conn.execute(
                        "UPDATE track_artist_credits SET updated_at = CURRENT_TIMESTAMP WHERE updated_at = ''",
                        [],
                    )?;
                }
            }
        }
    }

    if schema_table_exists(conn, "canonical_artists")
        && schema_column_exists(conn, "canonical_artists", "mbid")
        && schema_column_exists(conn, "canonical_artists", "apple_artist_id")
    {
        conn.execute_batch("SAVEPOINT upgrade_canonical_artists_sp")?;
        let res = (|| -> Result<()> {
            deduplicate_canonical_artists_by_column(conn, "mbid")?;
            deduplicate_canonical_artists_by_column(conn, "apple_artist_id")?;
            conn.execute_batch(
                "CREATE UNIQUE INDEX IF NOT EXISTS idx_canonical_artists_mbid
                    ON canonical_artists(mbid)
                    WHERE mbid IS NOT NULL AND TRIM(mbid) != '';
                 CREATE UNIQUE INDEX IF NOT EXISTS idx_canonical_artists_apple_id
                    ON canonical_artists(apple_artist_id)
                    WHERE apple_artist_id IS NOT NULL AND TRIM(apple_artist_id) != '';",
            )?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                conn.execute_batch("RELEASE SAVEPOINT upgrade_canonical_artists_sp")?;
            }
            Err(err) => {
                let _ = conn.execute_batch(
                    "ROLLBACK TO SAVEPOINT upgrade_canonical_artists_sp;
                     RELEASE SAVEPOINT upgrade_canonical_artists_sp;",
                );
                return Err(err);
            }
        }
    }

    Ok(())
}
