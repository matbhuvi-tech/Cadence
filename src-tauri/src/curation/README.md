# Curation (`src-tauri/src/curation`)

## Overview
Album metadata curation storage, identity snapshotting, decision traces, and conservative embedded tag writer with bit-exact audio payload verification. Guards disk I/O during playback via an in-memory trace buffer and fails closed for unsupported audio container formats.

## Interface
- `mod.rs`: Re-exports `models` and `storage`, exposes `tag_writer`, and defines `PlaybackProtection` (`protects_storage(&self) -> bool`), implemented for `AudioEngine` and `tauri::State<'_, AudioEngine>` under `#[cfg(feature = "desktop")]` (`is_playing() || is_paused()`).
- `models.rs`: `FieldDecision`, `CandidateTelemetry`, `CurationDecisionTrace`.
- `storage.rs`: `CurationStorage` (`get_identity`, `save_evidence`, `list_evidence`, `get_evidence`, `save_draft`, `get_draft`, `list_drafts`, `save_trace`, `get_trace`, `clear_trace`) backed by `MEMORY_BUFFER` (`LazyLock<Mutex<HashMap<String, CurationDecisionTrace>>>`) and SQLite tables (`curation_evidence_runs`, `curation_current_evidence`, `curation_drafts`, `curate_identity_mappings`, `curation_decision_traces`).
- `tag_writer.rs`: Conservative RAM-verified embedded tag writer (`writable`, `key`, `prepare`, `payload_digest`) supporting `Flac`, `Wav`, `Mpeg`, `Mp4`, and `Aiff`.

## Invariants
- **Storage silence during playback**: `CurationStorage::save_trace` checks `PlaybackProtection::protects_storage()`; when active, traces are buffered in `MEMORY_BUFFER` in RAM without SQLite/disk I/O until flushed when idle.
- **Evidence applicability & ordering**: `save_evidence` rejects mismatched `album_id` decisions, checks `curate_identity::matching_snapshot_ids` and latest confirmed commit queue item IDs, marks out-of-date runs as `"superseded"`, and advances `curation_current_evidence` only for equal-or-newer `(requested_at, id)` completed runs.
- **Bit-exact payload verification**: `tag_writer::prepare` prepares and rereads edits in RAM before replacing any file, updates alternate tag families (e.g., WAV RIFF INFO + ID3v2) for consistency, asserts unchanged `sample_rate`/`bit_depth`/`channels`, verifies identical SHA-256 `payload_digest` over immutable codec/audio chunks, and rereads every modified tag field. Formats without a qualified verifier fail closed.

## Side Effects
- Holds buffered decision traces in the process-wide static `MEMORY_BUFFER`.
- Reads and mutates `curation_evidence_runs`, `curation_current_evidence`, `curation_drafts`, `curate_identity_*`, and `curation_decision_traces` tables in SQLite.
- `tag_writer::prepare` operates purely on in-memory byte slices; callers perform disk replacement.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
