# Native Tauri Application (`src-tauri`)

## Overview
Native Rust workspace package (`cadence-core` / library `cadence_core_lib`) configured with Tauri v2. Builds the desktop controller shell as well as standalone headless (`cadence-headless`), Windows Playback Engine (`cadence-engine`), and Recommendation Engine launcher (`cadence-recommendation`) binaries.

Conventions in [AGENTS.md](./AGENTS.md) apply: Windows 10/11 x86_64 MSVC target compatibility and least-privilege native capabilities under `capabilities/default.json`.

## Subdirectories
- [src](./src/README.md): Native Rust library and binary sources covering the audio engine, headless Core runtime, session state machine, Tauri IPC commands, SQLite persistence, curation, maintenance, remote server, scanner, and diagnostics.

## Interface
- `Cargo.toml`: Defines package `cadence-core` (edition 2021), library `cadence_core_lib`, binaries (`cadence-core`, `cadence-headless`, `cadence-engine`, `cadence-recommendation`), 4 explicit `[[test]]` entries (`curate_identity`, `debug_off_zero_alloc`, `remote_queue_test`, `scanner_engine_contract_test`; `src-tauri/tests/` holds 21 integration test files total, with the remaining 17 auto-discovered), and feature sets:
  - `default = ["desktop", "bundled-sqlite"]`
  - `bundled-sqlite`: Bundles SQLite plus `symphonia`, `rusty-chromaprint`, `base64`.
  - `recommendation-launcher`: `bundled-sqlite` + `local-ip-address`.
  - `engine-audio`: `bundled-sqlite` + `socket2`, `rodio`, `cpal`, `symphonia`, `walkdir`, `rusty-chromaprint`, `local-ip-address`, `mdns-sd`, `windows`.
  - `desktop`: `engine-audio` + `bundled-sqlite` + `dep:futures-util`, Tauri v2 plugins (`shell`, `dialog`, `fs`, `window-state`, `single-instance`), `axum`/`axum-server` TLS remote server, and `tower`/`tower-http`.
- `build.rs`: Build script embedding Git/environment build metadata (`CADENCE_VERSION`, `CADENCE_BUILD_TAG`, `CADENCE_BUILD_COMMITS_SINCE_TAG`, `CADENCE_BUILD_SHA`, `CADENCE_BUILD_DATE`, `CADENCE_BUILD_SUMMARY`, `CADENCE_BUILD_DIRTY`, `CADENCE_BUILD_DISPLAY`) using `src/build_format.rs`, embedding `windows/cadence-engine.manifest` (`emit_windows_engine_manifest` via `/MANIFEST:EMBED`, `/MANIFESTUAC:NO`, `/MANIFESTINPUT:...`) when building `engine-audio` without `desktop` on Windows MSVC, and invoking `tauri_build::build()` behind `#[cfg(feature = "desktop")]`.
- `tauri.conf.json`: Tauri v2 config for product `Cadence Core` (`com.cadence.core`), window defaults (`1440x900`, min `1120x720`, dark theme), `assetProtocol` scoped to `["$APPDATA/**", "$LOCALAPPDATA/**"]`, and audio file associations (`flac`, `dsf`, `dff`, `wav`, `mp3`, `m4a`, `aac`, `aiff`, `aif`, `ogg`).

## Invariants
- **Audiophile transport purity**: Audio playback preserves storage-bus silence during `Playing`/`Paused`/`Loading` + 30s cooldown, MMCSS `"Pro Audio"` & Core 0/1 isolation, locked RAM (`VirtualLock`/`mlock`) zero-alloc streaming, paced quiet network delivery, bit-perfect signal path, and ground-truth DSD/PCM header parsing across the subsystems in `src/`.
- **Least-privilege capabilities**: Native Tauri permissions remain restricted via `capabilities/default.json` and `assetProtocol` stays scoped to `$APPDATA/**` and `$LOCALAPPDATA/**`.
- **Dual desktop/headless buildability**: Default features target Windows desktop (`desktop`, `bundled-sqlite`); `--no-default-features --features bundled-sqlite` builds headless targets on Linux without GUI, `cpal`, or `rodio`.
- **Release profile**: `strip = "symbols"` and `lto = "thin"`.

## Side Effects
- `build.rs` executes `git` against the repository root (read-only) and emits `cargo:rerun-if-changed` / `cargo:rerun-if-env-changed` directives for build metadata.
- Compiled desktop and engine binaries create SQLite databases, TLS certificates, artwork caches, and log files under OS app-data/cache directories, bind LAN TCP/UDP ports, and interact with native audio/OS APIs.

## Verification
- Desktop / full suite: `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- Linux headless suite: `cargo test --locked --no-default-features --features bundled-sqlite --manifest-path src-tauri/Cargo.toml`
