# Maintenance (`src-tauri/src/maintenance`)

## Overview
Background catalog maintenance, Chromaprint acoustic fingerprinting, artist portrait synchronization, and audio file tag/artwork commit queue execution. Enforces playback-time storage-bus silence, low OS scheduling/IO priority, and staged WAV ID3 date repair.

## Interface
- `mod.rs`: Exposes `commit_worker`, `fingerprint`, and `worker` (plus private `wav_date_repair`), and re-exports `CommitQueueWorker`, `CommitTelemetryPayload`, `generate_fingerprint_for_file`, `MaintenanceStats`, `MaintenanceWorker`, and `PortraitSyncProgressEvent`.
- `commit_worker.rs`: `CommitQueueWorker` executing queued audio-file tag and embedded cover art commits (capping cover payloads at `MAX_COVER_BYTES = 8 MiB`, JPEG/PNG only), emitting `CommitTelemetryPayload` (`idle`, `writing`, `paused_playback`, `paused_mount_offline`, `user_paused`; `"cooldown"` is defined in the schema/docs but never emitted by `run_loop`), and classifying OS/network mount-unavailable errors (`CommitWriteError::storage` / `CommitWriteError::tag`).
- `worker.rs`: `MaintenanceWorker` managing low-priority background portrait sync and artwork caching (`MaintenanceStats`, `PortraitSyncProgressEvent`).
- `fingerprint.rs`: `generate_fingerprint_for_file(path, max_duration_secs)` delegating to `crate::fingerprint::generate_fingerprint_cancellable` and rejecting native DSD formats (`.dsf`, `.dff`, `.dsdiff`) before opening files.
- `wav_date_repair.rs`: `remove_malformed_dates` repairing malformed `TDRC`/`TYER`/`TDOR`/`TORY` ID3v2.3/v2.4 frames inside simple RIFF/WAVE `id3 ` chunks on staged copies (`MAX_ID3_BYTES = 16 MiB`).

## Invariants
- **Low-priority & core-isolated workers**: On Windows, `cadence-maintenance` (`worker.rs`) sets `THREAD_MODE_BACKGROUND_BEGIN` (falling back to `THREAD_PRIORITY_BELOW_NORMAL`), whereas `CommitQueueWorker` (`commit_worker.rs`) intentionally avoids `THREAD_MODE_BACKGROUND_BEGIN` (to prevent `MemoryPriorityVeryLow` / SQLite mutex priority-inversion deadlocks) and sets `THREAD_PRIORITY_BELOW_NORMAL` only. Both pin affinity away from Core 0 and Core 1 (`all & !0b11` when `cores >= 4`).
- **Playback quiescence**: `MaintenanceWorker` shares `AudioEngine` state to suspend work during playback/pause/loading and cooldown. `CommitQueueWorker` (`commit_worker.rs:171`) currently gates solely on `engine.is_playing() || engine.is_paused()` — it does not check `is_loading()` or observe the 30-second cooldown (`cooldown_remaining_secs` is always `None`), and `run_loop` may still call `DbOperations::get_commit_queue_summary` on SQLite while `playback_active()` is `true` when `queue_dirty`, `!checked_summary`, or `prev_state_needs_sync`.
- **Cover & WAV repair bounds**: `load_cover_bytes` enforces `MAX_COVER_BYTES = 8 MiB` and rejects URLs with embedded credentials; `wav_date_repair.rs` only modifies staged RIFF/WAVE copies with simple ID3v2.3/v2.4 headers (no extended headers, unsynchronization, or footers) and caps chunk reads at `16 MiB`.
- **Early DSD skip**: `generate_fingerprint_for_file` rejects DSD extensions before file open or Symphonia probing.

## Side Effects
- Spawns background OS threads (`cadence-maintenance`, commit worker) performing file decoding, HTTP cover fetches, and image resizing.
- Writes modified embedded tags/artwork and repaired WAV ID3 chunks to audio files on disk during commit execution.
- Writes cached artist portraits/assets to `cache_dir` and updates SQLite commit/artwork status tables.
- Emits Tauri telemetry and portrait-sync events.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
