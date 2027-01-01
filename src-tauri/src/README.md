# Native Backend Source (`src-tauri/src`)

## Overview
Rust backend source root for `cadence_core_lib` (`cadence-core` desktop shell plus headless/engine/recommendation binaries). Exports the shared Core runtime, session state machine, SQLite layer, curation engine, container parser, diagnostics, desktop artwork store, Gemini client, fingerprinting, and support bundle builder, alongside feature-gated desktop Tauri modules (`audio`, `commands`, `maintenance`, `remote`).

## Subdirectories
- [audio](./audio/README.md): Windows WASAPI Exclusive RAM-preloaded PCM transport, `VirtualLock` buffering, adaptive UPnP pacing, and DSF header parsing (features: `desktop`, `engine-audio`).
- [bin](./bin-docs/README.md): Standalone executables `cadence-engine`, `cadence-headless`, and `cadence-recommendation`.
- [commands](./commands/README.md): Active Tauri IPC handlers bridging the UI to pinned-TLS Core endpoints, desktop artwork cache, diagnostics/support bundles, DPAPI Gemini config, and metadata/portrait providers (feature: `desktop`).
- [core_runtime](./core_runtime/README.md): Tauri-independent headless Core runtime, locked-RAM admission, zero-alloc UPnP pacing, TrueNAS Dragonfish & Windows Engine daemons, library/curate/migration/SMB/rec_sync/audio_export, and [enrichment](./core_runtime/enrichment/README.md).
- [core_session](./core_session/README.md): Pure Core v1 control-plane session and queue coordinator (`SessionOwner`, `RunToken`, `Renderer`).
- [curation](./curation/README.md): Playback-guarded curation trace storage, evidence runs, drafts, and payload-verified embedded tag writer.
- [db](./db/README.md): SQLite connection wrapper (`AppDb`), schema migrations, edition-identity lineage, and curation queue projection.
- [maintenance](./maintenance/README.md): Low-priority background maintenance, artist portrait sync, Chromaprint wrapper, and tag/artwork commit worker (feature: `desktop`).
- [remote](./remote/README.md): Embedded TLS HTTP/WebSocket mobile remote server, PWA assets, and playback-guarded thumbnail cache (feature: `desktop`).
- [scanner](./scanner/README.md): Native DSD/PCM container parser (`dsd.rs`, `media.rs`) and desktop filesystem scanner (`engine.rs`).

## Interface
- `lib.rs`: Feature-gated module exports and desktop entry point `run()` initializing single-instance file-open forwarding (`PendingOpenFilesState`, `take_pending_open_files`), `CoreEventStreamState`, `DesktopArtworkStoreState`, diagnostics persistence & panic hook, system tray icon, and Tauri `invoke_handler` commands.
- `main.rs`: Desktop binary entry point installing a `panic.log` hook and calling `cadence_core_lib::run()`.
- `build_info.rs` & `build_format.rs`: `CORE_PROTOCOL_V2_REVISION = 2`, `BuildInfo`, `current_build_info()`, `format_build_display`, and commit summary formatting helpers.
- `desktop_artwork_store.rs`: Bounded WAL SQLite artwork cache (`DesktopArtworkStore`, `CacheLimits`, `Cursor`, `ArtworkChange`, `Entry`, `Lookup`) with LRU eviction tracked via triggers (`cache_totals`, `cache_serial`).
- `diagnostics.rs`: Non-blocking lock-free MPSC ring-buffer logger (`DEFAULT_RING_CAPACITY = 2048`, `MAX_LOG_FILE_BYTES = 5 MiB`, `COOLDOWN_DURATION = 30s`, `CaptureMode::{Off, Debug, DiagnosticCapture}`, `DiagCategory`) with a dedicated low-priority writer thread (`cadence-diag-writer`).
- `fingerprint.rs` (`#[cfg(feature = "bundled-sqlite")]`): Cancellable Chromaprint fingerprinting (`FingerprintError`, `generate_fingerprint_cancellable`) skipping native DSD files before opening.
- `gemini.rs`: Gemini REST client (`DEFAULT_MODEL = "gemini-3.5-flash-lite"`, `GroundingMode`, `PACING_MS = 4_000`) with serialized turn lock and quota/cooldown tracking.
- `pwa_assets.rs`: `PwaAssets` embedding `src/remote/dist/` via `rust-embed`.
- `support_bundle.rs`: Consent-first diagnostic support bundle builder, scenario catalog (`support_scenarios`), redactor, self-diagnosis engine, and ZIP writer (`SUPPORT_EMAIL`, `DEFAULT_SUPPORT_WEBHOOK_URL`).

## Invariants
- **Thin desktop shell**: `lib.rs::run()` manages `PendingOpenFilesState`, `CoreEventStreamState`, `DesktopArtworkStoreState`, and diagnostics; playback and catalog authority live in the standalone engine (`cadence-engine` / `cadence-headless`) reached over pinned-TLS Core Protocol v2 IPC commands.
- **Zero-overhead diagnostics when Off**: In `CaptureMode::Off`, `diagnostics.rs` performs only a relaxed atomic load; in `Debug`, `cadence-diag-writer` checks the injected `HygieneState` callback before flushing (`DiagnosticCapture` relaxes disk silence to capture hangs). Note: in the desktop shell (`lib.rs:195`), `diagnostics::configure_persistence` currently passes `|| diagnostics::HygieneState::Idle`, so the idle/30s-cooldown persistence gate is not wired up there.
- **Caller-enforced playback protection**: `desktop_artwork_store.rs` does not spawn workers; callers enforce playback quiescence before invoking cache operations.
- **Feature-gated compilation**: `audio`, `commands`, `maintenance`, and `remote` require `desktop` (or `engine-audio` for `audio`), keeping headless Linux builds free of Tauri/GUI/`cpal`/`rodio`.

## Side Effects
- `main.rs` appends panics to `panic.log` in the working directory; `lib.rs` registers a panic hook, system tray icon, single-instance lock, and initializes `desktop_artwork_cache.db` and diagnostics persistence under app data/cache directories.
- `gemini.rs` issues paced outbound HTTPS requests to Gemini APIs.
- `support_bundle.rs` reads diagnostic logs/SQLite DBs (read-only) and writes redacted support ZIP bundles.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- For Linux headless builds: `cargo test --locked --no-default-features --features bundled-sqlite --manifest-path src-tauri/Cargo.toml`
