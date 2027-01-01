# Scanner (`src-tauri/src/scanner`)

## Overview
Music library filesystem scanner and native container metadata parser. Resolves DSD (`.dsf`/`.dff`/`.dsdiff`) and PCM container properties/tags directly from headers, handles album/track sidecar JSON overrides, locates local cover art, and coordinates batch SQLite ingestion with playback-aware pausing.

## Interface
- `mod.rs`: Exposes `dsd`, `media`, and (`#[cfg(feature = "desktop")]`) `engine`; re-exports `find_local_cover_art`, `ScanCompletePayload`, `ScanProgressPayload`, `ScannerController`, and defines `EngineProgressSink` (implemented for `tauri::AppHandle` under `desktop`).
- `dsd.rs`: `DsdProbeResult`, `is_dsd_path`, `probe_dsd_file`, `probe_dsd_as`, `pub(crate) probe_dsd_reader` (parsing DSF/DFF properties and embedded ID3v2 tags without reading full audio payloads; `MAX_ID3_TAG_BYTES = 64 MiB`, `MAX_DFF_CHUNKS = 128`, `MAX_DFF_PROP_BYTES = 64 KiB`), plus `extract_original_year` (`TDOR` / `ORIGINALYEAR`) and `extract_original_album` (`TOAL` / `ORIGINALALBUM`).
- `media.rs`: Shared headless/desktop container inspection (`MediaMetadata`, `inspect`, `text`, `is_valid_uuid`) using `dsd::probe_dsd_as` for DSD and `lofty` (`BestAttempt` → `Relaxed` → headers-only fallback) for PCM/lossy containers, plus picture selection and cover filename ranking helpers.
- `engine.rs` (`#[cfg(feature = "desktop")]`): `ScannerController`, `ScanProgressPayload`, `ScanCompletePayload`, `ScanChunkPayload`, `AlbumSidecar` (`read_album_sidecar` for `cadence-album.sidecar.json`), `TrackSidecar` (`read_track_sidecar` for `<audio>.sidecar.json`), and recursive filesystem scanning.

## Invariants
- **Ground-truth DSD header parsing**: `dsd.rs` reads container chunks directly and seeks to embedded ID3v2 metadata without reading multi-hundred-MB DSD audio payloads; caps ID3v2 reads at `64 MiB`, DFF chunks at `128`, and DFF prop chunks at `64 KiB`.
- **UI-decoupled progress**: `EngineProgressSink` abstracts event emission so `media.rs` and `dsd.rs` remain free of Tauri dependencies (used by headless `core_runtime::library`).
- **Playback coordination**: `ScannerController` holds an `AudioEngine` reference to gate/pause scanning against active playback.
- **UUID validation**: `media::is_valid_uuid` strictly validates canonical 36-char hyphenated hex UUIDs (`8-4-4-4-12`).

## Side Effects
- Traverses filesystem directories and reads audio container headers, trailing ID3v2 tags, local cover images, and `*.sidecar.json` files.
- Performs batch inserts/updates into SQLite `tracks`, `releases`, and `skipped_files` tables (`engine.rs`).
- Emits scan progress/completion events via `EngineProgressSink`.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- For Linux headless builds (excludes `engine.rs`): `cargo test --locked --no-default-features --features bundled-sqlite --manifest-path src-tauri/Cargo.toml`
