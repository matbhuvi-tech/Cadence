# Enrichment (`src-tauri/src/core_runtime/enrichment`)

## Overview
Background metadata, artwork, soundtrack-credit, and forensic enrichment subsystem for the headless `core_runtime`. Coordinates idle-gated external provider lookups (MusicBrainz, Apple Music, AcoustID, Wikimedia/Wikipedia, Gemini, Qwen), content-addressed artwork storage, overlay/lock provenance, and read-only enrichment diagnostics over `cadence.db`.

Note: Because this directory contains 25 source files (~1.6 MiB / 1.67 MB total), this contract prioritizes `mod.rs`, `schema.rs`, `worker.rs`, `image_store.rs`, and the entry headers of the production submodules (`artwork_worker.rs`, `batch.rs`, `batch_recovery.rs`, `decisions.rs`, `discovery.rs`, `field_research.rs`, `flow.rs`, `forensics.rs`, `gate.rs`), skipping `tests.rs`.

## Interface
- `mod.rs`: Public modules `artwork_worker`, `forensics`, `gate`, `image_store`, `matcher`, `providers`, `schema`, `worker` (plus private `decisions`, `grounded`, `schedule`, `flow`, `outcomes`, `field_research`, `lifecycle`, `qwen`, `discovery`, `wikimedia`, `listening`, `reconciliation`, `soundtrack`) and `handle_enrichment_request(db, gate, op, req, track_db_ids)` handling `enrichment.flow`, `enrichment.status`, `enrichment.audit`, `enrichment.control` (`pause`, `resume`, `set_enabled`, `set_acoustid_key`, `rerun_root`, `rerun_album`, `rerun_missing`, `rerun_duplicates`, `rerun_all`), `enrichment.review.list`, `enrichment.albums.list`, `enrichment.artists.list`, `enrichment.album.detail`, `enrichment.decisions.save`, `enrichment.decisions.undo`, `enrichment.restore.preview`, and `enrichment.album.action` (`save_overlay`, `accept_proposal`, `revert_to_file`, `lock_file_tags`, `unlock_auto`).
- `worker.rs`: `EnrichmentIdleGate` (atomic transport-active, cooldown `COOLDOWN_MS = 30_000`, user-pause, enable, shutdown, catalog-dirty, curate-prep coordination, cancel `Notify`, permit watch channel, bounded SSE event ring `MAX_SSE_EVENTS = 64`, and provider gate snapshot).
- `schema.rs`: Persistent overlay/audit/status types (`OverlayRecord`, `UserActionRecord`, `RootEnrichmentProgress`, `ProviderGateSnapshot`, `EnrichmentStatusResponse`, `EnrichmentArtistPortraitSummary`, `EnrichmentAlbumSummary`, `RawTrackSummary`).
- `gate.rs`: `GateOutcome` and per-provider circuit breaker (`BREAKER_THRESHOLD = 5`, `BREAKER_PROBE_AFTER = 60s`, `BREAKER_RECOVERIES = 3`, backoff `[60, 300, 900, 1800]s`, unknown-dispatch quarantine windows, `RAW_RESPONSE_RETENTION_SECS = 365 days`).
- `image_store.rs`: `ImageStore` content-addressed 16-hex-SHA256 image cache (`MAX_IMAGE_BYTES = 24 MB`, `MAX_IMAGE_PIXELS = 64M`, `MAX_SERVING_JPEG_BYTES = 1 MB`).
- `artwork_worker.rs`: Album/artist artwork resolution (`ArtworkTraceStep`, `ArtworkProcessOutcome`, `GIVE_UP_AFTER_SECS = 12h`, backoff `5s..1800s`, sidecar/folder cover ranking).
- `batch.rs` & `batch_recovery.rs`: Gemini soundtrack batch queue schema (`enrichment_batches`, `enrichment_batch_evaluation`, `enrichment_recovery_history`), `CADENCE_GEMINI_SEARCH` policy (`never` default, `auto`, `always`), source-index validation, and local replay verification without treating model text as its own corroboration.
- `decisions.rs`, `discovery.rs`, `field_research.rs`: Revision-snapshotted field decisions/locks, soundtrack title/composer normalization, and evidence-corroborated Qwen research plans (`Plan`, `ALLOWED_EXCERPT_DOMAINS`).
- `flow.rs` & `forensics.rs`: Aggregate queue/evaluation snapshot (`snapshot`) and read-only forensic analyzer (`ForensicsQuery`, `analyze_enrichment_and_genres`, `MAX_FORENSICS_LIMIT = 20`) shared by live diagnostics and `cadence-headless --analyze-db`.

## Invariants
- **Playback quiescence & 30s cooldown**: `COOLDOWN_MS = 30_000`; `enrichment.flow`, `enrichment.audit`, `enrichment.review.list`, and `rerun_*` control actions check `EnrichmentIdleGate` (`is_transport_storage_idle()` / `provider_transport_eligible()`) before acquiring the DB mutex and again after lock contention.
- **No self-corroborated AI output**: `batch.rs` validates supplied Wikipedia rows by zero-based `sourceIndex` (never model-generated URLs); `batch_recovery.rs` replays responses locally against Wikipedia/Apple anchors; `field_research.rs` restricts Qwen to corroborated options and `ALLOWED_EXCERPT_DOMAINS`.
- **Bounded image & review reads**: `ImageStore` enforces 16-char lowercase hex hashes and payload/pixel caps; `enrichment.review.list` clamps `limit` to `200` and tracks `ReviewWindow` revisions via `total_changes()` and `pragma_data_version`.
- **Privacy in flow snapshots**: `flow.rs` aggregates queue counts only and does not load request bodies, provider account IDs, or song metadata.
- **External rate protection**: Per-provider breakers in `gate.rs` quarantine interrupted/unknown dispatches and exponentially back off failing providers.

## Side Effects
- Reads and writes enrichment tables, overlays, job leases, batch queues, and user action history in `cadence.db`.
- Reads local sidecar JSON and folder cover images (capped at `MAX_IMAGE_BYTES + 1` bytes) and persists validated images under `ImageStore`'s sharded directory tree.
- Coordinates outbound HTTP requests to external metadata/artwork/AI providers (`MusicBrainz`, `Apple Music`, `AcoustID`, `Wikimedia`, `Gemini`, `Qwen`) exclusively when `EnrichmentIdleGate` permits.
- Emits `enrichment.updated` events into the bounded SSE queue and diagnostic log entries (`DiagCategory::Enrichment`).

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- For Linux headless builds: `cargo test --locked --no-default-features --features bundled-sqlite --manifest-path src-tauri/Cargo.toml`
