# Audio Engine (`src-tauri/src/audio`)

## Overview
Windows audio output and UPnP/DLNA network streaming engine for Cadence. Manages bit-perfect WASAPI Exclusive RAM-preloaded PCM playback, `rodio`/`cpal` endpoint routing, `VirtualLock` page-locked track buffering, adaptive receiver-backpressure UPnP pacing, and native Sony DSF header parsing.

## Interface
- `mod.rs`: Re-exports `AudioEndpoint`, `AudioEndpointInfo`, `AudioEngine`, `AudioStreamInfo`, `EndpointTransport`, `PlaybackStatus`, `StreamBufferInfo`, `UpnpDevice`, `UpnpManager`, `UpnpPacingSnapshot`, `NativePcmFormat`, `PreloadAdmissionConfig`, `WasapiExclusiveTelemetrySnapshot`, and `WasapiPreloadError`.
- `player.rs`: `AudioEngine`, endpoint inventory & exact-ID resolution (`EndpointTransport::{SystemDefault, Wasapi, Upnp}`, `AudioEndpoint::from_legacy_string`), and Windows COM MTA anchor thread (`cadence-com-mta-anchor`) keeping `cpal`'s process-wide `IMMDeviceEnumerator` alive.
- `wasapi_exclusive.rs`: Lossless integer RAM-preloaded WASAPI Exclusive transport (`NativePcmFormat::{I16, I24Packed, I24InI32Msb, I32}`, `PreloadAdmissionConfig`, `PreloadedPcmTrack`, `WasapiPreloadError`, `DEFAULT_MAX_PRELOAD_TRACK_BYTES = 512 MB`, `MIN_FREE_PHYSICAL_RAM_RESERVE_BYTES = 1.5 GB`, `MAX_FRACTION_OF_AVAILABLE_RAM = 0.40`).
- `upnp.rs`: UPnP/DLNA HTTP streamer (`UpnpManager`, `StreamBufferInfo`, plus private `StreamSource` and `BufferMode::{WholeTrack, AdmittedTrack, Windowed}`) serving untouched file bytes with DSF header sniffing and sequential Range continuation awareness.
- `upnp_pacer.rs` (private module; only `UpnpPacingSnapshot` is re-exported publicly via `upnp.rs` / `mod.rs`): Adaptive receiver-backpressure-driven pacing controller (`PacerConfig`, `TcpSocketSample`, `DeliveryCertainty`, `StallCause`, `PacingState`, `SynchronousPacer`, `UpnpPacingMetrics`, `UpnpPacingSnapshot`) using non-blocking `SIO_TCP_INFO` polling (~5 Hz) and `1.080x` start / `1.120x` max overfeed with `0.995x` drain holdoff.
- `stream_tuning.rs`: Tuning constants and OS primitives: `CHUNK_BYTES = 16 KB`, `MIN_PACING_CHUNK_BYTES = 4 KB`, `MIN_SOCKET_SNDBUF_BYTES = 16 KB`, `MAX_SOCKET_SNDBUF_BYTES = 512 KB`, `SOCKET_FAST_START_SNDBUF = 256 KB`, `MAX_PREROLL_BYTES = 1 MB`, `BACKPRESSURE_SLOP_MS = 25 ms`, `calculate_audio_bitrate`, `parse_dsf_header` / `parse_dsf_header_bytes`, `effective_budget_bytes`, `window_bytes_for_budget`, `LockedBuffer`, and `StreamingThreadGuard`.

## Invariants
- **Bit-perfect signal path**: `upnp.rs` serves untouched container bytes; `wasapi_exclusive.rs` decodes FLAC/ALAC/WAV/AIFF via `symphonia` directly into native integer PCM (`I16`/`I24Packed`/`I24InI32Msb`/`I32`) with zero `f32` conversion, zero resampling, zero digital volume attenuation, and explicit rejection of lossy/DSD formats on the WASAPI Exclusive path.
- **Storage silence & locked memory**: Active tracks are pre-loaded into RAM via `LockedBuffer` (page-locked with Win32 `VirtualLock` where available) or `Arc<LockedTrack>`, or streamed in page-locked read-ahead windows (`16 MB..256 MB`) when exceeding the RAM budget (`25%` auto / `60%` max user share of available RAM, `64 MB` floor). `wasapi_exclusive.rs` pre-faults all 4 KB pages during `Loading` before `IAudioClient::Start()` and keeps `VirtualLock` opt-in via `virtual_lock_enabled`.
- **Thread & core isolation**: `cadence-wasapi-excl` and UPnP pacing threads use `StreamingThreadGuard` (MMCSS `"Pro Audio"`, CPU affinity away from Core 0/1 when `cores >= 4` — `pin_off_core_zero()` returns early on `< 4` cores, 1 ms timer resolution on Windows; no-ops on non-Windows). The WASAPI render loop performs zero disk I/O, zero heap allocations, and zero diagnostic logging.
- **Network pacing**: `stream_tuning.rs` defines `calculate_sndbuf_bytes` targeting 100 ms in flight, aligned to 16 KB boundaries and clamped to `[16 KB, 512 KB]` (note: docstring references `32 KB` for low-bitrate PCM, while the code constant `MAX_SOCKET_SNDBUF_BYTES` is `512 * 1024`), and `calculate_pacing_chunk_bytes` currently returns `CHUNK_BYTES` (16 KB). `MAX_PREROLL_BYTES` caps unpaced fast-start at `1 MB`.
- **Ground-truth DSF parsing**: `parse_dsf_header` / `parse_dsf_header_bytes` reads the fixed 80-byte DSF header (`DSD ` + `fmt `) to compute 1-bit DSD bitrate `(sample_rate * channels) / 8`, true duration, and `metadata_offset`.

## Side Effects
- Allocates and optionally page-locks physical RAM (`VirtualLock` / `SetProcessWorkingSetSize` on Windows).
- Spawns a persistent COM MTA anchor thread (`cadence-com-mta-anchor`) on Windows and dedicated real-time rendering/pacing threads (`cadence-wasapi-excl`, UPnP stream threads).
- Opens TCP sockets, binds HTTP streaming listeners, issues `SIO_TCP_INFO` socket queries, and sends/receives SSDP multicast UDP traffic.
- Configures Windows MMCSS `"Pro Audio"` registration and 1 ms system timer resolution via `StreamingThreadGuard`.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
