# Commands (`src-tauri/src/commands`)

## Overview
Tauri IPC command handler modules exposed to the TypeScript frontend. Bridges web UI actions to the native `AudioEngine`, remote Core Protocol v2 endpoints (with pinned TLS), SQLite-backed desktop artwork cache, diagnostics/support bundles, DPAPI-protected Gemini configuration, maintenance/fingerprinting, and external metadata/portrait providers.

## Interface
Active modules compiled under `mod.rs` (note: only a subset of handlers is registered in `src-tauri/src/lib.rs`'s `tauri::generate_handler![]` because desktop playback and catalog authority live in `cadence-engine` / Core Protocol v2):
- `audio.rs`: Registered in `lib.rs`: `get_upnp_pacer_enabled`, `set_upnp_pacer_enabled`. Legacy/unregistered handlers present in file: `play_track`, `pause_audio`, `resume_audio`, `stop_audio`, `seek_audio`, `set_audio_volume`, `set_audio_device`, `set_audio_endpoint`, `get_playback_status`, `list_audio_devices`, `list_audio_endpoints`, `set_purity_mode`, `get_purity_mode`, `discover_upnp_devices`, `get_stream_buffer_info`, `get_upnp_pacing_stats`, `set_stream_buffer_limit`, `prepare_next_track`, `invalidate_next_track`, `set_settling_delay_ms`, `get_wasapi_exclusive_telemetry`, `set_wasapi_virtual_lock`, `set_wasapi_max_preload_bytes` plus Windows Engine UPnP pacer sync helper.
- `artist_portrait.rs`: `search_artist_portraits` querying Apple Music OpenGraph, Deezer artist API, and MusicBrainz → Wikidata → Wikimedia Commons (6 s timeout).
- `artwork_cache.rs`: `DesktopArtworkStoreState` (`DEFAULT_CACHE_LIMITS`: 4096 entries, 256 MB total, 8 MB per image) and registered async commands `desktop_artwork_get`, `desktop_artwork_put`, `desktop_artwork_mark_fresh`, `desktop_artwork_read_cursor`, and `desktop_artwork_apply_page` running SQLite access via `tokio::task::spawn_blocking`.
- `diagnostics.rs`: Registered debug capture & support bundle commands: `get_debug_log_state`, `set_debug_logging`, `get_recent_debug_logs`, `clear_debug_logs`, `flush_debug_logs_if_idle`, `open_debug_log_folder`, `log_frontend_debug_batch`, `get_support_scenarios`, `preview_support_diagnostics`, `generate_support_bundle`, `submit_support_bundle`, `get_support_webhook_config`, `set_support_webhook_url`, and `reveal_support_bundle_in_folder`.
- `gemini_config.rs`: DPAPI-encrypted Gemini key/model storage (`gemini-key.dpapi` in app config dir) and registered commands (`get_gemini_config`, `save_gemini_api_key`, `save_gemini_model`, `remove_gemini_api_key`, `gemini_resolve`, `cancel_gemini_request`, `get_gemini_quota`; `GeminiConfigStatus`).
- `maintenance.rs`: Compiled module, **none** of its handlers are currently registered in `lib.rs` (`get_maintenance_stats`, `get_portrait_sync_stats`, `toggle_maintenance_pause`, `notify_artist_portrait_resolved`, `force_enrich_now`, `get_track_fingerprint` [idle-guarded via `get_track_fingerprint_with_idle`], `db_update_track_provenance`, `db_get_cached_acoustid`).
- `metadata_providers.rs`: Registered cancellable Apple iTunes and MusicBrainz HTTP search handlers (`search_itunes_metadata`, `search_musicbrainz_metadata`, `cancel_provider_request`, `ItunesSearchParams`, `MusicBrainzSearchParams`) with `MB_MIN_INTERVAL = 1100 ms` rate limiting and redirect policy controls.
- `remote.rs`: Core Protocol v2 HTTPS/SSE bridge with registered commands (`core_probe_endpoint`, `core_control_request`, `core_fetch_artwork`, `rec_proxy_request`, `rec_setup_request`, `core_connect_events`, `core_disconnect_events`, `discover_core_nodes`, `local_core_pairing_endpoint`), types (`CoreEndpointBridgeTarget`, `DiscoveredCoreEndpoint`, `CoreArtworkResponse`, `CoreEventStreamState`), SHA-256 certificate pinning (`PinnedServerCertVerifier`, constant-time comparison), `MAX_ARTWORK_BYTES = 4 MB`, `MAX_SSE_EVENT_BYTES = 256 KB`, and operation timeouts (`CORE_CONTROL_DEFAULT_TIMEOUT_MS = 15_000`, `CORE_CONTROL_CURATE_TIMEOUT_MS = 90_000`, `CORE_CONTROL_ADMIT_TRACK_TIMEOUT_MS = 180_000`).

Note: `curation.rs`, `library.rs`, and `scanner.rs` are present in this directory on disk but are **not** currently declared in `mod.rs` (desktop UI talks to `cadence-engine` / Core Protocol v2 rather than invoking legacy direct DB/scanner/curation modules from `commands/mod.rs`).

## Invariants
- **Idle-guarded fingerprinting & flushing**: `get_track_fingerprint_with_idle` returns cached fingerprints if valid, and otherwise checks `engine.hygiene_state() == HygieneState::Idle` before decoding audio. `flush_debug_logs_if_idle` respects idle state.
- **Pinned TLS & bounded payloads**: `remote.rs` verifies server certificate SHA-256 digests in constant time and caps artwork (`4 MB`), SSE events (`256 KB`), and `CoreSession` messages (`MAX_MESSAGE_BYTES`).
- **Rate limiting & cancellation**: `metadata_providers.rs` enforces MusicBrainz `>= 1100 ms` spacing and supports `oneshot` cancellation by `request_id`.
- **Bounded frontend log ingestion**: `log_frontend_debug_batch` drops events when diagnostics are inactive and processes at most 64 events per call.

## Side Effects
- Mutates `AudioEngine`, `MaintenanceWorker`, `DesktopArtworkStore`, diagnostics state, and SQLite records.
- Reads/writes DPAPI-encrypted `gemini-key.dpapi` and opens OS file explorer for the diagnostics folder (`open_debug_log_folder`).
- Makes outbound HTTPS requests to Apple Music, Deezer, MusicBrainz, Wikidata/Wikimedia, Gemini, and paired Core Engine endpoints.
- Runs blocking artwork-cache SQLite reads/writes on Tokio's blocking thread pool.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
