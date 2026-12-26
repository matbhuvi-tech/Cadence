# Recommendation Engine Architecture

The **Cadence Recommendation Engine** is designed so AI indexing, natural-language understanding, and voice transcription never contend with bit-perfect audio playback or compromise Playback Engine authority.

For installation, AI capability packs, and pairing steps, see the [Recommendation Engine guide](/docs/usage/recommendation-engine).

## 1. Ownership & Data Flow

Cadence splits responsibilities across three distinct roles. Windows never mounts or polls the NAS music share, and the Playback Engine never depends on Windows to browse or play music.

| From | To | Responsibility |
| :--- | :--- | :--- |
| **Playback Engine** *(NAS / Linux / Windows)* | **Recommendation Engine** *(Windows)* | Pushes paged catalogue snapshots, incremental changes, listening events, and (when opted in) rate-limited audio excerpts strictly during idle windows. Remains authoritative for track identity, availability, and playback. |
| **Desktop / Mobile Remote** | **Recommendation Engine** *(Windows)* | Sends typed/voice queries and **More Like This** requests with the current seed track and queued exclusions. |
| **Recommendation Engine** *(Windows)* | **Desktop / Mobile Remote** | Returns ordered Playback Engine track IDs, display metadata, evidence-backed reasons, interpreted constraints, and sync freshness. |
| **Desktop / Mobile Remote** | **Playback Engine** *(NAS / Linux / Windows)* | Only after explicit user confirmation, submits selected track IDs via the revision-checked queue control API. |

## 2. Audiophile Isolation & Playback Safety

### Playback Engine Idle-Only Sync (`rec_sync.rs`, `audio_export.rs`)

- **Strict idle gate:** Both metadata/history sync and audio export require confirmed idle state and `EnrichmentIdleGate::is_transport_storage_idle()`. Work is blocked during `Loading`, `Playing`, `Paused`, shutdown, and the full **30-second post-playback cooldown**.
- **Opt-in audio export:** Controlled independently via `CADENCE_ENABLE_AUDIO_EXPORT=1` (separate from `CADENCE_DISABLE_REC_SYNC`). Defaults to **off**.
- **Revocable single-permit cancellation:** Playback intent immediately invalidates the active export permit and wakes `cancel_notify()`, aborting in-flight pacing waits and HTTP POSTs so playback never waits on export disk reads, worker locks, or Windows acknowledgements.
- **Bounded, unbursty transfers:** Allows **one chunk in flight** (default `256 KiB`, max `512 KiB`) with no prefetch. Reads and network sends are paced separately at `CADENCE_AUDIO_EXPORT_MAX_BPS` (default `2 MiB/s`) with no catch-up bursts.

### Windows Host & GPU Scheduling (`cadence_recommendation.rs`, `gpu_coord.py`, `audio_worker.py`)

- **CPU isolation:** On startup, `cadence-recommendation.exe` computes a safe CPU affinity mask that excludes logical CPUs `0` and `1` (and any reserved audio cores) and applies it to the Python server. Background installer jobs run with `BELOW_NORMAL_PRIORITY_CLASS` and `CREATE_NO_WINDOW`.
- **Out-of-process extraction:** `audio_worker.py` runs Essentia (WSL2/CPU), MERT, and CLAP sequentially **outside** `server.py`'s async event loop so interactive HTTP requests remain responsive.
- **GPU priority hierarchy (`GpuCoordinator`):**
  1. **Interactive Whisper** (`large-v3` voice transcription) — highest priority
  2. **Interactive Ollama (`qwen2.5:7b`)** — natural-language intent fallback
  3. **Offline acoustic extraction** (MERT + CLAP) — yields between bounded jobs and unloads extractor VRAM whenever interactive work is active or free VRAM drops below headroom

## 3. Ingestion, Resumable Staging & Atomic Indexing

- **Atomic catalogue snapshots:** `/v1/catalogue/batches` stages paged snapshots, validates counts, and publishes a complete revision atomically — readers never observe partial snapshots. Incremental upserts and deletions advance the revision sequentially.
- **History tracking:** `/v1/history/batches` accepts ordered playback events and coverage gap records so rediscovery distinguishes genuinely neglected tracks from unobserved history.
- **Resumable, quota-bounded audio staging:** `/v1/audio/needed` lets the Playback Engine query which tracks need analysis. `/v1/audio/chunks` accepts contiguous chunks up to `512 KiB` authenticated with the ingest token, verifies chunk and final SHA-256 digests, enforces a local disk quota (default `4096 MiB`, configurable via `audio_stage_quota_mib`), and supports crash-safe resumption from the committed `acked_offset`.
- **Atomic similarity index:** `audio_worker.py` writes extracted features and vectors, rebuilds a versioned `audio_index.sqlite3` (storing ranked candidates and component scores per seed), and publishes it via atomic swap so `more_like_this.py` serves fast in-memory lookups with rollback safety.

## 4. Security & Trust Boundaries

- **Separate revocable credentials:** The Playback Engine authenticates ingestion routes with the **Ingest Token** (`ingest.key`), while optional controller authentication uses a separate **Query Token** (`query.key`). Only SHA-256 hashes are stored on disk. Tokens can be rotated from the Setup Dashboard.
- **Origin allow-listing & HTTPS:** Port `8443` serves TLS using a generated local certificate (`server.pem` / `server.key`) and enforces an exact HTTPS `Origin` allow-list (no trailing slash).
- **Loopback-only Setup UI:** The Setup & AI Models Dashboard (`http://127.0.0.1:8444/`) binds strictly to loopback so configuration, token management, and AI pack installs are accessible only from the local Windows machine.
- **No public endpoints & zero request retention:** Keep TCP `8443` restricted to your private LAN via Windows Defender Firewall. Ordinary typed/voice requests do not persist audio recordings or transcripts.

## Enrichment boundary

The Playback Engine owns enrichment and the authoritative catalogue. Ordinary recommendation queries consume its synced metadata and do not write tags or automatically correct the library. Better source-backed credits and dates improve filters and explanations after a subsequent idle sync.

A separate optional integration lets the Playback Engine request local Qwen assistance for unresolved soundtrack track-artist credits. After conventional providers and Wikimedia have been considered, the worker sends bounded album/track context and explicit credit evidence to the Recommendation Engine using its configured origin, ingest token, and trusted certificate. The endpoint requires a configured local model. Qwen selects an evidence-row index or abstains; the Playback Engine validates the index and retains source evidence. Existing matching and safety rules determine whether the result is eligible for a catalogue overlay or remains a review proposal. File-tag commits still follow the separate user-approved commit workflow.

This integration is idle-gated and cancellable. Without the service, model, connection, or usable source evidence, the model step cannot contribute; other configured enrichment paths remain independent. Online metadata providers have their own network and privacy boundaries and are not made local by the Recommendation Engine.

## 5. HTTP API Reference (`server.py`)

| Endpoint | Auth | Purpose |
| :--- | :--- | :--- |
| `POST /v1/pair` | Origin (+ Query key if enabled) | Verify controller pairing and report snapshot/engine readiness. |
| `POST /v1/query` | Origin (+ Query key if enabled) | Run typed search, structured filters, rediscovery, timed mixes, or **More Like This** previews. |
| `POST /v1/transcribe` | Origin (+ Query key if enabled) | Transcribe up to 15 s of mono 16 kHz PCM (`application/octet-stream`, optional `X-Language: ta|en`). |
| `POST /v1/feedback` | Origin (+ Query key if enabled) | Record explicit reversible recommendation feedback. |
| `POST /v1/enrichment/credit-review` | Bearer `ingest.key` | Select or abstain from supplied source evidence for soundtrack credit review, when a local model is configured. |
| `POST /v1/catalogue/batches` | Bearer `ingest.key` | Ingest paged catalogue snapshots, upserts, and deletions. |
| `POST /v1/history/batches` | Bearer `ingest.key` | Ingest ordered listening history events and coverage gaps. |
| `POST /v1/audio/needed` | Bearer `ingest.key` | Query which track IDs still require staged audio extraction. |
| `POST /v1/audio/chunks` | Bearer `ingest.key` | Upload resumable audio chunks (≤ `512 KiB`) for SHA-256-verified staging. |

When `--voice-test-dir` is explicitly enabled for local benchmarking, the server also exposes `/v1/test`, `/v1/test/save`, and `/v1/test/score`.

## Implementation References

- **Native Windows launcher & service:** `src-tauri/src/bin/cadence_recommendation.rs`
- **Playback Engine sync & audio export:** `src-tauri/src/core_runtime/rec_sync.rs`, `src-tauri/src/core_runtime/audio_export.rs`
- **HTTPS API & runtime server:** `recommendation/server.py`
- **Deterministic query & More Like This ranking:** `recommendation/engine.py`, `recommendation/intent.py`, `recommendation/more_like_this.py`, `recommendation/reconcile.py`
- **Offline audio worker & GPU coordination:** `recommendation/audio_worker.py`, `recommendation/audio_stage.py`, `recommendation/audio_embed.py`, `recommendation/audio_index.py`, `recommendation/gpu_coord.py`
- **Setup UI & AI pack installer:** `recommendation/setup_ui.py`, `recommendation/addon_installer.py`
- **Windows installer & host scripts:** `deploy/windows-recommendation/cadence-recommendation.nsi`, `deploy/windows-recommendation/Configure-CadenceRecommendationFirewall.ps1`, `deploy/windows-recommendation/Configure-CadenceRecommendationHost.ps1`
