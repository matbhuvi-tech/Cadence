# Database (`src-tauri/src/db`)

## Overview
Persistent SQLite storage engine, schema definitions, edition-identity lineage, and curation queue projection for Cadence. Manages catalog tables (`storage_mounts`, `watched_folders`, `master_albums`, `releases`, `tracks`, `skipped_files`, `scan_history`), curation tables (`curation_drafts`, `curation_evidence_runs`, `curation_current_evidence`, `curate_identity_*`, `curate_queue_projection`), and connection initialization for both primary and dedicated background-worker handles.

## Interface
- `mod.rs`: Re-exports `operations::*`, exposes `curate_queue`, `operations`, `schema` (plus `pub(crate) mod curate_identity`), and defines `AppDb` (`conn: Arc<Mutex<Connection>>`) with `AppDb::new(db_path)` and `AppDb::open_dedicated(&db_path)`.
- `schema.rs`: `initialize_schema(&Connection)` configuring WAL mode, `synchronous = NORMAL`, `foreign_keys = ON`, `busy_timeout = 5000`, and creating/migrating core tables and indexes.
- `operations.rs`: Data transfer structs (`DbProvenanceCacheEntry`, `DbStorageMount`, `DbWatchedFolder`, `DbRelease`, `DbMasterAlbum`, `AlbumVersionSummary`, `DbTrack`, etc.) and catalog, playlist, health, provenance, and commit-queue query/update operations (`DbOperations`).
- `curate_identity.rs` & `curate_identity.sql`: Edition/disc/track/source lineage tables (`curate_identity_editions`, `curate_identity_discs`, `curate_identity_tracks`, `curate_identity_source_groups`, `curate_identity_sources`, `curate_identity_mappings`, `curate_identity_metadata`), SQLite triggers (`curate_identity_track_reordered`, `curate_identity_track_detached`), and snapshot/revision helpers (`snapshot`, `matching_snapshot_ids`, `record_source`, `revise_metadata`, `record_draft_edits`).
- `curate_queue.rs` & `curate_queue.sql`: Persisted edition classification projection (`Classification::{NeedsAttention, InProgress, NeedsReview, Completed, NoActionRequired}`, `Reason`, `Projection`, `classify`, `get`) and invalidation trigger (`curate_queue_edition_changed`).

## Invariants
- **Connection PRAGMAs**: Both `AppDb::new` and `AppDb::open_dedicated` enable `WAL`, `synchronous = NORMAL`, `foreign_keys = ON`, `busy_timeout = 5000`, `temp_store = MEMORY`, and `cache_size = -16384`.
- **Detached-track lineage isolation**: `curate_identity.sql` keeps detached `curate_identity_tracks` rows (`lineage_status = 'unresolved'`) and resets associated rows in place via `curate_identity_track_detached` (`curate_identity_sources`: `group_id = NULL, status = 'unmapped'`; `curate_identity_mappings`: `status = 'unmapped', release_id = NULL, provider_track_id = NULL, provider_position = NULL, method = 'detached', positional = 0, revision = revision + 1`) so removed tracks cannot leak associations to replacement IDs.
- **Transactional projection invalidation**: `curate_queue_edition_changed` marks `curate_queue_projection.stale = 1` inside the identity transaction whenever an edition's `revision` advances.
- **Caller-enforced playback silence**: `db` itself does not hold an `AudioEngine` reference; callers must guard batch queries/writes against active playback and cooldown.

## Side Effects
- Creates parent directories, opens/creates `cadence.db` (and WAL/SHM sidecars), runs DDL/migrations, and executes reads/writes on disk.
- Acquires `parking_lot::Mutex<Connection>` locks per `AppDb` handle.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- For Linux headless builds: `cargo test --locked --no-default-features --features bundled-sqlite --manifest-path src-tauri/Cargo.toml`
