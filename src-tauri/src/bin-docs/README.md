# Binaries (`src-tauri/src/bin`)

## Overview
Standalone non-GUI executable entry points packaged alongside the desktop Tauri binary (`cadence-core` in `src/main.rs`). Covers the headless Linux/TrueNAS Core daemon, the Windows standalone Playback Engine, and the Recommendation Engine launcher.

## Interface
- `cadence_engine.rs` (`cadence-engine`, feature `engine-audio`): Tauri-free Windows/cross-platform standalone Playback Engine hosting `AudioEngine` (WASAPI Exclusive, UPnP) over Cadence Core Protocol v2. Uses Windows single-instance named mutex (`Local\CadencePlaybackEngineSingleton`) and stop event (`Local\CadencePlaybackEngineStop`), GUI message-box fallback when launched without a console, legacy desktop DB detection/migration (`WindowsEngineNode`), and `doctor` diagnostics.
- `cadence_headless.rs` (`cadence-headless`): Tauri-independent headless Core executable without GUI, WebView, WASAPI, `cpal`, or `rodio`. Supports stdio mode, `--dragonfish` container daemon mode, `--healthcheck`, `--doctor`, `--analyze-db` (enrichment forensics), `--backup` / `--restore`, snapshot migration (`--export-snapshot`, `--preview-import`, `--import-snapshot`, `--rollback-import`), `--validate-dragonfish-recipe` / `--validate-dockerfile`, folder management (`--folders-list`, `--folders-add`, `--folders-remove`, `--folders-scan`, `--folders-scan-status`), and pacer preset/status CLI modes. Installs Unix `SIGTERM`/`SIGINT` handlers setting `SHUTDOWN_REQUESTED`.
- `cadence_recommendation.rs` (`cadence-recommendation`, feature `recommendation-launcher`): Windows/standalone launcher supervising the bundled Python recommendation runtime (`server.py`). Handles first-run bootstrap (`certs`, `logs`, `models`, `collection`, `audio_staging`, `config.json`, self-signed TLS cert via `rcgen`, SHA-256 ingest token), default ports `8443` / setup `8444`, safe CPU affinity mask calculation (`compute_safe_affinity_mask` masking out cores 0–1 via `!0x3u64`), Windows System Tray status, and optional Windows Service mode (`CadenceRecommendationEngine`).

## Invariants
- **Core 0/1 avoidance**: `cadence_recommendation.rs` computes `mask` with `!0x3u64` (falling back to `0x4u64` on 1–2 core VMs/CI runners) so Python/AI inference stays off Core 0 and Core 1.
- **Single-instance & clean shutdown**: `cadence_engine.rs` enforces a single running engine instance on Windows via named mutex and coordinates graceful stop via named event; `cadence_headless.rs` handles `SIGTERM`/`SIGINT` via an atomic flag.
- **Headless feature isolation**: `cadence_headless.rs` compiles without GUI, `cpal`, `rodio`, or `desktop` features.

## Side Effects
- Spawns long-running network/IPC daemons (`DragonfishNode`, `WindowsEngineNode`), binds local/LAN TCP control and media ports, and interacts with OS tray/service/console APIs.
- Creates data directories, TLS certificates, `config.json`, `ingest.key`, backups, and log files on disk.
- `cadence_recommendation.rs` spawns and supervises an external Python child process (`server.py`).
- `cadence_headless.rs` folder/pacer CLI modes send local Core Protocol v2 requests to a running daemon.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- Headless build/test (Linux): `cargo test --locked --no-default-features --features bundled-sqlite --manifest-path src-tauri/Cargo.toml`
