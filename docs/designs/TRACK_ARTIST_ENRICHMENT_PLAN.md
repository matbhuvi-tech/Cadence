# Track Artist Enrichment Implementation Plan

- **Issue:** [#79](https://github.com/matbhuvi-tech/cadence/issues/79)
- **Branch:** `feat/track-artist-enrichment`
- **Goal:** Recover trustworthy track performer credits across Desktop and Headless/TrueNAS Playback Engines, surface missing track artists accurately in status reporting and P1 Curate, and persist role-aware relational credits and provider IDs to power future track and album recommendations—without modifying source audio files outside user-approved commits and without violating audiophile playback purity.

---

## 1. Shared Definitions & Invariants

### 1.1 Canonical Missing/Placeholder Track-Artist Predicate
One identical rule is shared across Rust (`enrichment::matcher::is_missing_track_artist`), SQLite reporting, and TypeScript (`src/core/taxonomyUtils.ts::isMissingTrackArtist`):
- Trimmed value is empty (`""`), **or**
- Case-insensitively equals any of: `"unknown"`, `"unknown artist"`, `"unknown album"`, `"unknown title"`, `"unknown performer"`, `"untitled"`, `"[untitled]"`, `"untitled album"`, `"none"`, `"n/a"`, `"na"`, `"null"`, `"undefined"`, `"blank"`, `"artist"`, `"album"`, `"various"`, `"various artists"`, `"va"`, `"v.a."`, `"v/a"`, `"untagged"`, `"0000"`, **or**
- Consists solely of `'?'`, or solely of ASCII digits / `'-'` / `' '`, **or**
- Matches `(track | track_ | audiotrack | cd | disc)\s*\d+`.

### 1.2 Effective Track Artist Projection
`effective_track_artist(t) = COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), TRIM(t.artist_credit))`
- **No album-artist or composer fallback:** A blank or placeholder `artist_credit` is **never** masked by `album_artist`, `releases.artist_credit`, or `composer` when reporting track-artist coverage or queueing P1 Curate issues.
- Both Desktop SQLite (`DbOperations::get_tracks`, `get_releases_page`, `search_catalog`, `get_playlist_details`) and `/v1/core` (`load_catalog_projection`) join `metadata_overlays` consistently.

### 1.3 Non-Destructive Source Audio Guarantee
All enrichment state, overlays, fingerprints, AcoustID caches, and reconciled artist credits live exclusively in SQLite. Source audio files on music library drives are **never** written unless the user explicitly approves a Two-Phase Commit.

---

## 2. Core Contracts & Schema Extensions

### 2.1 `CreditProvenance` & `StructuredArtistCredit`
```rust
pub enum CreditProvenance {
    ExplicitRecording,     // Explicit MusicBrainz recording artist-credit (or AcoustID->MB)
    ExplicitTrack,         // Explicit medium track credit or Apple track artist != collection artist
    ExplicitSameAsRelease, // Provider track artist present and normalized-equal to release artist
    ReleaseInferred,       // Track/recording credit absent in provider; release artist only a hint
    Missing,               // No usable credit
}

pub struct StructuredArtistCredit {
    pub name: String,
    pub sort_name: Option<String>,
    pub mbid: Option<String>,
    pub apple_artist_id: Option<String>,
    pub role: String,       // "Primary" | "Featured" | "Composer"
    pub join_phrase: String,
    pub order: u32,
}
```

### 2.2 Idempotent Schema Migrations (`ensure_schema`)
1. `metadata_overlays`: add `credit_provenance TEXT`, `structured_credits_json TEXT`.
2. `enrichment_config`: add `acoustid_api_key TEXT`, `strict_track_auto_apply INTEGER NOT NULL DEFAULT 1`.
3. `enrichment_track_state`: per-track resolution state (`track_id PK`, `release_id`, `status` in `'pending' | 'resolved_auto' | 'needs_review' | 'no_match' | 'unsupported_format' | 'user_locked' | 'failed'`, `resolution_route` in `'album_pair' | 'mb_recording_id' | 'track_search' | 'acoustid'`, `reason_code`, `provider`, `matched_recording_id`, `confidence`, `proposal_json`, `attempt_count`, `next_retry_at`, `last_error`, `updated_at`).
4. `acoustid_cache`: add `status TEXT NOT NULL DEFAULT 'matched'`, `recordings_json TEXT`, `expires_at INTEGER NOT NULL DEFAULT 0` (30-day positive TTL, 7-day negative TTL).
5. `track_artist_credits`: add `origin TEXT NOT NULL DEFAULT 'file_tag'`, `provider TEXT`, `locked INTEGER NOT NULL DEFAULT 0`, `updated_at TEXT`.
6. `canonical_artists`: deduplicate `mbid` / `apple_artist_id` collisions and add partial unique indexes (`idx_canonical_artists_mbid`, `idx_canonical_artists_apple_id`).
7. `enrichment_migration_checkpoints`: track restart-safe cursor (`migration_key PK`, `cursor_track_id`, `processed_tracks`, `requeued_tracks`, `cleaned_inferred_overlays`, `baseline_missing_tracks`, `completed_at`, `updated_at`).

---

## 3. Acceptance Criteria & Phased Implementation

### Phase 1: Track-Artist Coverage Visibility, Overlay Parity & P1 Curate
- Report `totalTracks`, `knownTrackArtists`, `missingTrackArtists`, `trackArtistCoveragePercent`, `trackArtistsPending`, `trackArtistsNeedsReview`, `trackArtistsAutoApplied`, and `performerArtistsCount` separately from `totalArtists` / `artistArtworkCovered` portrait metrics on both `EnrichmentStatusResponse` and per-root `RootEnrichmentProgress`.
- Bucket tracks into watched roots directly by `(t.folder_path, t.mount_id)` via `path_under_root` (with single-mount fallback), rather than indirectly by `release_id`.
- Keep `effective_state` non-complete while `track_artists_pending > 0`.
- Surface `missing_track_artist` cleanly in P1 Curate (`curatePriorities.ts`, `UnifiedCurateCockpit.tsx` empty/placeholder warning state, `AutoEnrichmentPanel.tsx` track-artist coverage bar), and enforce `rejectForbiddenKeys` on all `enrichment.*` `/v1/core` responses.

### Phase 2: Explicit vs. Release-Inferred Credit Provenance & Granular User Locks
- MusicBrainz (`parse_mb_release` & `commands/metadata_providers.rs`) and Apple Music (`lookup_collection`) must **never** copy release artist into `CandidateTrack.artist` when track/recording credit is absent; mark `ReleaseInferred` instead.
- `ReleaseInferred` / `Missing` credits are **never** auto-applied. `ExplicitSameAsRelease` auto-applies only when the album has no compilation/VA/OST/distinct-vocalist cues; otherwise routes to `needs_review` (`soundtrack_composer_as_track_artist_suspect`).
- `apply_user_overlay` locks only edited tracks/fields rather than forcing `enrichment_album_state.status = 'user_locked'` across sibling unedited tracks; `accept_album_proposal` and `applyProposalIntoSelected` skip overwriting user-locked fields.

### Phase 3: Individual Recording Resolution Independent of Album Track-Count Mismatch
- Extract canonical 36-char UUID `MUSICBRAINZ_TRACKID` / `ItemKey::MusicBrainzRecordingId` in both Desktop (`scanner/`) and Headless (`core_runtime/library.rs`) scanners (`COALESCE(excluded.musicbrainz_recording_id, tracks.musicbrainz_recording_id)`), leaving container audio/DSD metrics untouched.
- Allow Hungarian-paired tracks with missing local artist and explicit provider provenance to auto-apply despite `VetoCode::TrackCountMismatch` when title (`<= 0.08`), album (`<= 0.18` or MBID match), duration (`<= 4.0s`), unambiguous sibling check (no duplicate/reprise title within `0.15`), and runner-up artist agreement all pass.
- Add `MusicBrainzProvider::lookup_recording_by_id` and `search_recordings_by_evidence`, plus `EnrichmentWorker` Step B2 (`1 track per idle tick`) for unresolved tracks. Ambiguous, drifted, or divergent cases remain `needs_review` with explicit `reason_code`.

### Phase 4: Portable, Bounded, Cancellable, Idle-Only Chromaprint & AcoustID Recovery
- Enable pure-Rust `symphonia`, `rusty-chromaprint`, and `base64` under `bundled-sqlite` so `cadence-headless` (Linux/TrueNAS) and Windows Desktop share `crate::fingerprint::generate_fingerprint_cancellable`.
- Abort decoding immediately on DSD before `File::open` and check `should_abort()` (`!gate.is_idle_now()`) before open, probe, codec init, and **every decoded packet**. Enforce the same idle+cooldown guard on `commands/maintenance.rs::get_track_fingerprint` and `GranularCreditMatrix.tsx`. Fix `library.rs` so `"UNSUPPORTED_DSD"` and `"ERROR_UNREADABLE"` are not reported as `"INDEXED"`.
- Resolve AcoustID key from `CADENCE_ACOUSTID_API_KEY` -> `CADENCE_ACOUSTID_API_KEY_FILE` / `{data_dir}/acoustid-api-key` -> `enrichment_config.acoustid_api_key` (never returned raw over `/v1/core`). If unconfigured, **skip file fingerprinting entirely** (`reason_code = 'acoustid_unconfigured'`).
- Rate-pace AcoustID via `GateRegistry("acoustid")` (`350ms` interval + circuit breaker), cache results (`30d` positive / `7d` negative TTL), and require MB recording artist-credit corroboration + high score (`>= 0.95` when `strict_track_auto_apply = 1`) before auto-applying.

### Phase 5: Transactional Role-Aware Artist Credit & Provider ID Reconciliation
- Implement `reconcile_track_effective_credits` inside the caller's SQLite transaction across all overlay, proposal-accept, revert, lock/unlock, commit (`CommitQueueWorker` + `CurateJobWorker`), and scan/rescan paths.
- Resolve `Primary`/`Featured` (preferring `structured_credits_json` so compound bands like `"Simon & Garfunkel"` and MBIDs survive intact), `Composer`, and `AlbumArtist` independently; delete stale `track_artist_credits` rows atomically inside the same transaction; invalidate stale `origin='auto'` overlays when `raw_signature` changes on rescan while preserving `origin='user'` / `locked=1`.
- Project bounded `credits` + `artistProvenance` on `CoreCatalogTrack`, exclude placeholders (`Unknown Artist`, `Various Artists`) from `ArtistsView`, and replace `.includes()` substring matching with exact `artistId` / normalized-token matching.

### Phase 6: Checkpointed Incremental Requeue & Rollout Verification
- Run `run_incremental_track_artist_requeue_step(conn, 100)` under `gate.is_idle_now()`, recording `baseline_missing_tracks`, cleaning unverified legacy `origin='auto' AND locked=0 AND credit_provenance IS NULL` release-fallback overlays (preserving user locks), reconciling credits, and enqueueing unresolved tracks regardless of parent album status.
- Extend `enrichment.audit` (`build_enrichment_support_audit`) with `trackArtistAudit` metrics and up to 25 redacted `sampleResolutions` (no `filePath`). Keep `strict_track_auto_apply = 1` default until live representative review validates precision.

---

## 4. `[AUDIOPHILE IMPACT ASSESSMENT]`
- **Disk I/O:** Zero music-drive reads/writes during `Playing`, `Paused`, `Loading`, or 30s cooldown. Packet-level cancellation closes audio file descriptors immediately upon playback start; unconfigured AcoustID skips file reads; DSD files exit before `File::open`; SQLite checkpointing is capped at `100` rows per idle tick.
- **Network / NIC:** All provider HTTP calls (MusicBrainz, Apple Music, AcoustID) use `GateRegistry` pacing, circuit breakers, and `tokio::select!` cancellation on `gate.cancel_notify()`. SSE/WS notifications stay coalesced.
- **CPU / Threading:** All work runs on the existing background `cadence-enrichment` thread (`THREAD_MODE_BACKGROUND_BEGIN`, Core `0/1` excluded on Windows; `nice +10` on Unix) with a `current_thread` Tokio runtime. Zero changes to `cadence-paced-stream` or `PlatformThreadGuard`.
- **Memory:** Single reused `SampleBuffer<i16>` (`<= 64 KB`), 120s fingerprint cap, bounded candidate/audit payloads. Zero changes to `VirtualLock` or `stream_tuning.rs`.
- **Validation Tier:** **Tier 2 — Application Hygiene Validation** (escalating to Tier 3 if any playback-gate regression detects drive/network activity while playing).

---

## 5. Verification & TrueNAS Integration Test Protocol
- **Automated Suites (Offline Synthetic Fixtures + Mocked HTTP):**
  - `cargo test --locked --manifest-path src-tauri/Cargo.toml`
  - `cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite`
  - `npm run lint && npm run build && npm run typecheck:tests && npm test`
- **Live TrueNAS Before/After Integration Validation:**
  - Record pre-deployment baseline (`totalTracks`, `missingTrackArtists`, breakdown of `"Unknown Artist"` / blank / `"Various Artists"`).
  - Deploy `cadence-core-src.tar` to TrueNAS (`192.168.1.6:4040`), trigger `enrichment.control`, and compare `enrichment.status` + `enrichment.audit` (`trackArtistAudit`) before/after missing-artist counts and sample resolutions.
  - Hardware DAC/UPnP playback remains explicitly recorded as unverified unless tested on physical hardware.
