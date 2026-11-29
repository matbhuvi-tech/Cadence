# Folder-Evidence Enrichment, Duplicate Cover-Art Recovery, and MCP-Ready Support APIs

- **Status:** Implemented (Phase 1) & Verified on Live TrueNAS Playback Engine
- **Issue:** [#70](https://github.com/matbhuvi-tech/cadence/issues/70)
- **Branch:** `fix/70-folder-evidence-enrichment`
- **Scope:** Standalone Playback Engine (`src-tauri/src/core_runtime/`), Library Scanner & SQLite Schema (`src-tauri/src/scanner/`, `src-tauri/src/db/`), Support Bundle Export (`src-tauri/src/support_bundle.rs`), Core Protocol (`src/core/coreProtocol.ts`), and TrueNAS Local Deployment (`deploy/truenas-dragonfish/install-local.sh`)

---

## 1. Problem Statement

An earlier Curate bug committed a single album's metadata and embedded cover art (for example, *Alaigal Oyivathillai*) across 131 unrelated albums on disk. Because the corrupted tags and artwork were written directly into the audio files, standard tag-driven enrichment could not recover them:

1. **Polluted tags poisoned queries:** Standard enrichment queries used the embedded `album` / `album_artist` tags, repeatedly matching the wrong album.
2. **Embedded art hid missing external covers:** When an online cover lookup returned `NotFound`, the artwork worker fell back to the corrupted embedded cover art, leaving dozens of unrelated albums displaying the same wrong cover.
3. **No diagnostic visibility or targeted recovery control:** Support exports did not surface duplicate cover-art clusters or per-route enrichment status, and operators had no API to audit or re-enqueue only affected clusters.

---

## 2. Architecture Overview

Phase 1 introduces a **zero-migration, idempotent** recovery pipeline that detects polluted duplicate-cover clusters automatically and routes them through a **folder-evidence** enrichment path while preserving audiophile playback quiescence.

```mermaid
flowchart TD
    Scan["Scanner / Startup Backfill"] --> Hash["Persist 16-char SHA-256 scan_cover_hash"]
    Hash --> Detect["detect_corrupted_duplicate_releases()"]
    Detect -->|Excludes Multi-CD, split compilations, same-stem editions| Route["Route: folder_evidence"]
    Route --> Vocab["Dynamic CatalogueFolderVocabulary (from user DB)"]
    Vocab --> Parse["Folder Path + Filenames + Track Durations (ignore polluted tags)"]
    Parse --> Providers["Apple Music + MusicBrainz (phonetic + song-search fallback)"]
    Providers --> Eval["Evaluate Candidates (bounded transient retry cap)"]
    Eval -->|AutoApply / NeedsReview / NoMatch| Overlay["Release Overlay (or folder_evidence fallback)"]
    Overlay --> Art["Artwork Worker (suppress polluted local cover if external NotFound)"]
```

---

## 3. Core Components Implemented

### 3.1 Cover-Art Hashing & Idempotent Schema Upgrades
- **Files:** `src-tauri/src/db/schema.rs`, `src-tauri/src/db/operations.rs`, `src-tauri/src/scanner/engine.rs`, `src-tauri/src/core_runtime/enrichment/schema.rs`
- Persists `scan_cover_hash` (16-char SHA-256 via `ImageStore::hash_bytes`) and `scan_cover_source` (`embedded` / `folder`) on `releases` during library scan.
- Adds `enrichment_route` (`standard` | `folder_evidence`) and `folder_evidence_json` on `enrichment_album_state` via idempotent `ALTER TABLE` guards in `ensure_schema` — no manual database migration required.
- Automatically backfills `scan_cover_hash` for existing libraries on startup while respecting idle guards.

### 3.2 Safe Duplicate-Cluster Detection (Conflict Prevention)
- **File:** `src-tauri/src/core_runtime/enrichment/schema.rs` (`detect_corrupted_duplicate_releases`)
- Flags releases sharing identical `scan_cover_hash` (or polluted duplicate titles) **only** when they represent genuinely distinct albums.
- **Explicit safety exclusions:**
  - **Multi-CD albums / box sets:** Excludes sibling folders matching disc/OST markers (`CD1`, `CD2`, `Disc 1`, `OST`, etc.) under the same parent album.
  - **Split-compilation folders:** Excludes `>= 3` distinct releases residing in the exact same `folder_path`.
  - **Multi-version albums:** Excludes releases sharing the same normalized title stem or matching edition markers (e.g., FLAC vs. WAV or Remastered vs. Original editions of the same album).

### 3.3 Universal `CatalogueFolderVocabulary` & `folder_evidence` Route
- **Files:** `src-tauri/src/core_runtime/enrichment/matcher.rs`, `src-tauri/src/core_runtime/enrichment/worker.rs`
- Builds a dynamic, user-specific vocabulary from each installation's own SQLite database (zero hardcoded personal folder paths), prioritizing `canonical_artists` (weight `500`) over folder-frequency heuristics so canonical spellings (e.g., `Ilaiyaraaja` over `Ilayaraja`) win automatically.
- **Primary evidence:** Folder path hierarchy (`parse_folder_path_evidence`), stripping copy suffixes such as `- 2` / `- 3` (`clean_folder_album_title`).
- **Verification evidence:** Audio filenames (`parse_filename_evidence`) and track durations — completely ignoring polluted embedded tags.
- **Indic phonetic folding:** Normalizes common South Asian transliteration variants (`d->t`, `g->k`, `b->p`, `w->v`, leading `ye->e`) during candidate matching.
- **Same-edition runner-up suppression:** Prevents near-identical reissues from blocking high-confidence matches.
- **Folder-evidence fallback overlays:** Even when external providers return `needs_review` or `no_match`, `folder_evidence` writes `'auto'` overlays (`provider = 'folder_evidence'`) for non-locked release `album` and `album_artist` so polluted titles never survive in the UI.

### 3.4 Provider Search Resilience & Bounded Transient Retries
- **Files:** `src-tauri/src/core_runtime/enrichment/providers.rs`, `src-tauri/src/core_runtime/enrichment/gate.rs`, `src-tauri/src/core_runtime/enrichment/worker.rs`
- Added title-only fallback and track-filename song-search fallback (`entity=song` on Apple Music, `recording:` on MusicBrainz) for regional catalogues.
- Separated `apple_music` API pacing (`min_interval = 2500ms`) from `itunes_cdn` image downloads (`350ms`) to avoid tripping iTunes search rate limits during artwork fetches.
- Added bounded transient deferral (`compute_transient_defer_secs` in `worker.rs`): caps retries at **2 attempts** (`10s -> 20s`) when another provider already responded cleanly, or **3 attempts** (`30s -> 60s -> 120s`) when all providers errored transiently, preventing infinite `pending` loops when MusicBrainz returns `503`/`RetryLater`.

### 3.5 Polluted Local Cover-Art Suppression
- **Files:** `src-tauri/src/core_runtime/enrichment/artwork_worker.rs`, `src-tauri/src/core_runtime/library.rs`
- Resolves external artwork queries using the active overlay / `folder_evidence_json` title and artist rather than polluted raw tags.
- When a release is in a corrupted duplicate cluster and its resolved title diverges from the polluted raw title (`polluted_local_cover`):
  - Defers on local-only pass (`allow_external = false`) instead of persisting the wrong embedded image.
  - On external `NotFound`, deletes any stale `engine_artwork` row, clears `has_embedded_art` / `front_cover_url`, and sets `artwork_items.status = 'absent'`.
  - `library.rs` suppresses `/artwork` serving and reports `hasCoverArt: false` whenever `artwork_items.status = 'absent'`.

### 3.6 MCP-Ready `/v1/core` APIs & Support Bundle Export
- **Files:** `src-tauri/src/core_runtime/mod.rs`, `src-tauri/src/core_runtime/enrichment/mod.rs`, `src-tauri/src/support_bundle.rs`, `src/core/coreProtocol.ts`
- All new operations follow `/v1/core` (`protocolVersion: 2`) wire-safety rules (no raw `filePath`, `sql`, `password`, or `token` fields) to serve as the foundation for future MCP tool bindings:
  - `enrichment.audit` — Summarizes duplicate cover clusters, flagged releases, route breakdown, and artwork status.
  - `enrichment.control` — Adds `rerun_duplicates` (with `onlyMissing` filter), `rerun_all`, and route-aware `rerun_root` / `rerun_album` / `rerun_missing`.
  - `diagnostics.snapshot` — Exposes `enrichmentAudit` alongside provider gate states and recent album errors.
  - `diagnostics.support.scenarios`, `diagnostics.support.preview`, `diagnostics.support.bundle` — Exposes "Contact Support" workflows over `/v1/core`, embedding `enrichment-audit.json` and flagging `DUPLICATE_COVER_ART_CLUSTERS_DETECTED` in redacted ZIP support bundles.

### 3.7 Local TrueNAS Dragonfish Installer
- **File:** `deploy/truenas-dragonfish/install-local.sh`
- Extracts a local source tarball (`cadence-core-src.tar`), builds the `cadence-playback-engine` Docker image with BuildKit, recreates the existing TrueNAS Compose stack (`--force-recreate --pull never`), and verifies `/healthz` before exiting.

---

## 4. Verification Summary

### Automated Unit & Contract Tests
- `cargo test --locked --manifest-path src-tauri/Cargo.toml enrichment`: **24 passed, 0 failed** (including duplicate detection exclusions, universal folder parser, Indic phonetic folding, `- 2` copy-suffix stripping, polluted cover suppression, and bounded transient retry deferral).
- `cargo test --locked --manifest-path src-tauri/Cargo.toml support_bundle`: **7 passed, 0 failed**.
- `cargo test --locked --manifest-path src-tauri/Cargo.toml --test db_operations_contract_test --test versions_schema_test`: **4 passed, 0 failed**.
- `cargo check --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite --bin cadence-headless`: **passed**.
- `npm run lint`, `npm run build`, `npm run typecheck:tests`: **passed**.

### Live TrueNAS Integration Testing (`192.168.1.6:4040`)
Tested end-to-end against a 5,540-track / 861-album library containing a 131-album *Alaigal Oyivathillai* corruption cluster (`scanCoverHash = b749c9e2c7983800`):
- **Album titles recovered:** **127 / 131 (96.9%)** corrected (only the authentic *Alaigal Oyvatillai (OST)* and 3 `user_locked` releases retain *Alaigal*).
- **Cover art recovered / cleaned:** **118 / 131 (90.1%)** replaced with authentic external covers (`114` Apple Music + `4` CoverArtArchive); **13 / 131** cleanly suppressed (`absent`); **0 / 131** displaying wrong embedded art.
- **Queue stability:** Bounded transient retry cap resolved MusicBrainz `503` stall loops and drained the queue cleanly with `0` failed albums.
- **Support & Re-enrich APIs:** Verified live `enrichment.audit`, `enrichment.control`, and `diagnostics.support.bundle` ZIP generation containing `enrichment-audit.json`.

---

## 5. Audiophile Hygiene Compliance
- All backfill, duplicate detection, text enrichment, and artwork workers remain gated behind `EnrichmentIdleGate` (strictly suspended during `Playing`, `Paused`, `Loading`, and the 30-second post-playback cooldown).
- Zero changes to WASAPI Exclusive/UPnP audio delivery, `stream_tuning.rs`, or the `cadence-paced-stream` thread.

---

## 6. Phase 2 Roadmap (Deferred)
- Optional AI / web-grounding fallback (Wikipedia, Apple Music, MusicBrainz URL verification) for the remaining ~10% of regional/obscure albums that return `NotFound` from standard search APIs.
- Exposing the `/v1/core` support and enrichment operations via a dedicated Cadence MCP server.