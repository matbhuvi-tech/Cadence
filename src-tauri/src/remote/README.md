# Remote Server (`src-tauri/src/remote`)

## Overview
Embedded HTTPS/WebSocket server serving the Cadence mobile remote PWA on the local LAN. Provides token-authenticated playback control, library browsing, event-driven state broadcasts, LAN/mDNS discovery with QR pairing URL generation, and playback-guarded artwork thumbnail caching.

## Interface
- `mod.rs`: Re-exports `build_enriched_qr_url`, `discover_lan_interfaces`, `generate_pairing_token`, `load_or_create_pairing_token`, `register_mdns_service`, `save_pairing_token`, `LanInterfaceInfo`, `RemoteDiscoveryInfo`, `start_remote_server`, `RemoteEvent`, `RemoteQueue`, `RemoteState`, `RemoteTrackItem`, `get_connected_client_count`, `remove_queue_entries`, and `replace_queue_preserving_upcoming`.
- `server.rs`: `start_remote_server(state, preferred_port)` binding ports `preferred_port..=(preferred_port + 10)` over TLS (`axum_server` + `rustls`), serving embedded PWA assets (`fallback(serve_embedded_pwa)`), REST routes under `/api/remote` (`/api/remote/ping`, `/api/remote/status`, `/api/remote/playback/:action`, `/api/remote/command`, `/api/remote/devices`, `/api/remote/queue`, `/api/remote/library/releases`, `/api/remote/library/search`, `/api/remote/library/tracks`, `/api/remote/ws`), and concurrency-capped artwork (`/api/remote/library/artwork/:id` with `ConcurrencyLimitLayer::new(3)`).
- `ws.rs`: WebSocket handler (`ClientCommand`, `WsAuthQuery`, `CONNECTED_CLIENTS`), queue auto-advance monitor (`monitor_queue_completion`, 1 s tick), and queue replacement/removal helpers.
- `state.rs`: `RemoteState`, `RemoteQueue`, `RemoteTrackItem`, `RemoteEvent` (`StateChange`, `Heartbeat`, `QueueUpdated`, `QueueConflict`, `DeviceUnavailable`).
- `artwork_cache.rs`: `ArtworkCache` serving 300×300 JPEG thumbnails from AppData cache (`get_cached_only`, `get_or_create_thumbnail`) with native DSF tail extraction fallback.
- `net_discovery.rs`: LAN IPv4 interface enumeration, 4-digit pairing token persistence, and `build_enriched_qr_url` (attaching `mdns`, SPKI SHA-256 `fp`, and fallback LAN IPs for the Android companion app).
- `pwa_assets.rs`: Embedded PWA static asset bundle (`rust-embed`).

## Invariants
- **Network burst control**: `/api/remote/library/artwork/:id` is wrapped in `ConcurrencyLimitLayer::new(3)`. WebSocket updates are event-driven via `tokio::sync::broadcast` plus optional slow heartbeat.
- **Storage bus silence for uncached artwork**: `ArtworkCache::get_or_create_thumbnail` serves AppData cache hits anytime, but checks `(self.is_playing_fn)()` — wired to `!matches!(eng_clone.hygiene_state(), crate::diagnostics::HygieneState::Idle)` in `state.rs` — before touching audio files and emits `hygiene_artwork_blocked` during playing, paused, loading, or cooldown states.
- **Revision-checked queue coordination**: `RemoteQueue` tracks monotonic `revision` and `queue_entry_id`; `monitor_queue_completion` rejects advances for stale/non-current items and checks duplicate-path re-arming.
- **Token & TLS pairing**: Generates/persists a 4-digit numeric pairing token and TLS certificate with SPKI SHA-256 fingerprint encoded into the QR pairing URL.

## Side Effects
- Binds a TCP TLS listener on `0.0.0.0:<preferred_port..=(preferred_port + 10)>` (`4040..4050` when `preferred_port == 4040`), registers mDNS discovery records, and writes TLS cert/key and pairing token files.
- Reads and writes 300×300 JPEG thumbnails in the AppData artwork cache directory; reads audio files for embedded artwork only when idle.
- Queries SQLite (`AppDb`) and dispatches transport commands to `AudioEngine`.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
