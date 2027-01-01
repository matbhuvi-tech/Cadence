# Core Runtime (`src-tauri/src/core_runtime`)

## Overview
Tauri-independent headless Cadence Core runtime powering both TrueNAS SCALE Dragonfish (Linux) and standalone Windows Playback Engine deployments. Enforces strict locked-RAM track admission (`mlock`/`VirtualLock`), 30-second post-playback storage-bus silence, zero-allocation UPnP pacing, read-only renderer discovery, durable curation drafts, SQLite snapshot migration, optional SMB mounting, and idle-gated metadata enrichment and recommendation sync.

## Subdirectories
- [enrichment](./enrichment/README.md): Idle-gated background metadata, artwork, soundtrack-credit, and forensic enrichment subsystem (`EnrichmentIdleGate`, provider circuit breakers, `ImageStore`, Gemini batch replay, and Qwen research plans).

## Interface
- `mod.rs`: `HeadlessCoreRuntime<R, P, L>`, `HeadlessConfig`, `RuntimeError`, `DiagnosticsSnapshotOptions`, `COOLDOWN_DURATION = 30s`, and re-exports from `platform` (`LockedBytesArena`, `LockedTrack`, `MemoryLocker`, `PlatformProbe`, `AdmissionError`, `CpuPartition`, `DEFAULT_CONTAINER_HEADROOM_BYTES`, and Linux socket/cgroup/meminfo/`CAP_IPC_LOCK`/ZFS ARC parsers).
- `platform.rs`: Cross-platform memory locking (`mlock`/`VirtualLock` with 4 KiB page pre-faulting), cgroup v2 & host memory probing, `DEFAULT_CONTAINER_HEADROOM_BYTES = 64 MiB`, `cpuset` partitioning, and Linux `SO_SNDBUF` normalization.
- `upnp_session.rs`: Tauri-free UPnP HTTP server & renderer coordinator (`MAX_CORE_PREROLL_BYTES = 512 KiB`, `MIN/MAX_CORE_STEADY_SNDBUF_BYTES = 16..=32 KiB`, `CORE_FAST_START_SNDBUF_BYTES = 256 KiB`, `MIN/MAX_CORE_CHUNK_BYTES = 4..=16 KiB`, `DsfHeaderInfo`, `parse_dsf_header_bytes`).
- `upnp_delivery.rs`: Opt-in lock-free sender delivery capture (`DeliveryHistory`, `DeliveryCapture`, `DeliveryBin`, `DeliveryDeviation`, 100 ms bins over 60 s, `MAX_DEVIATION_SAMPLES = 131_072`).
- `dragonfish.rs`: TrueNAS SCALE Dragonfish 24.04 daemon/bootstrap (`DragonfishConfig`, `DEFAULT_CONTROL_PORT = 4040`, `DEFAULT_MEDIA_PORT = 18890`, `DRAGONFISH_SCHEMA_VERSION = 1`, `DEFAULT_TRUENAS_APPS_UID/GID = 568`, identity/TLS persistence, backup/rollback, recipe validation).
- `windows_engine.rs` (`#[cfg(feature = "engine-audio")]`): Standalone Windows Playback Engine (`WindowsEngineConfig`, `WINDOWS_SERVICE_NAME = "CadencePlaybackEngine"`, HTTPS/TLS control listener, mDNS `_cadence-core._tcp.local.` discovery, Windows drive/UNC `fs.browse` roots, legacy desktop DB migration).
- `library.rs`: Serialized headless library authority (`Library`, `token`, bounded RAM browse/art caches: `MAX_LIST = 4096`, `MAX_ART_BYTES = 24 MB`, `MAX_ART_CACHE_BYTES = 32 MB`, token-bucket artwork throttling).
- `curate.rs`: Remote curation drafts, dry-run validation, immutable approval hashes, idle/cooldown-gated tag application, post-write payload verification, and root writer leases (`CurateJobStatus`, `CurateDraftRecord`, `CurateDryRunReport`, `CurateApprovalReceipt`, `RootWriterLease`, `RemoteCurateError`).
- `artwork_changes.rs`: Durable SQLite-trigger-backed artwork invalidation log (`engine_artwork_changes`, `ensure_schema`, `page`, `Page`, `Change`).
- `migration.rs`: Live-WAL-consistent snapshot export via `VACUUM INTO`, case-sensitive root mapping preview/import, pending tag-write suppression, and rollback (`RootMapping`, `SnapshotImportPreview`, `SnapshotImportOptions`, `SnapshotImportResult`, `MigrationError`).
- `doctor.rs`: Read-only health diagnostics (`run_engine_doctor`, `run_engine_doctor_fast`, `DoctorReport`, `DoctorCheck`, `DoctorStatus`).
- `renderer_discovery.rs`: Explicit, bounded, read-only UPnP MediaRenderer SSDP discovery and `GetProtocolInfo` inspection (`DiscoveryLimits`, `DestinationPolicy`, `Reject`, `MIN_DISCOVERY_INTERVAL = 5s`, no AVTransport action builders).
- `smb.rs`: Opt-in Linux runtime SMB/CIFS mounting under `/tmp/cadence-mounts` requiring root + `CAP_SYS_ADMIN` + `CAP_DAC_READ_SEARCH` + `mount.cifs` (`SmbSupportStatus`, `NetworkShareRecord`, `AddShareInput`, `SUPPORTED_SMB_VERSIONS`).
- `rec_sync.rs`: Idle-gated recommendation sync & in-memory O(1) listening-event capture (`ListeningEventType`, `ListeningEvent`, `MAX_PENDING_EVENTS = 512`, `CATALOGUE_PAGE_SIZE = 200`, `HISTORY_BATCH_SIZE = 100`, `PAUSE_SYNC_COOLDOWN = 30s`).
- `audio_export.rs`: Opt-in (`CADENCE_ENABLE_AUDIO_EXPORT=1`) fail-closed NAS-to-Windows audio export (`AudioExportConfig`, `DEFAULT_CHUNK_BYTES = 256 KiB`, `MAX_CHUNK_BYTES = 512 KiB`, `DEFAULT_MAX_BPS = 2 MiB/s`, `compute_file_rev`).

## Invariants
- **Storage bus silence & 30s cooldown**: `COOLDOWN_DURATION = 30s`. Playback serves strictly from pre-admitted `Arc<LockedTrack>` slices in `LockedBytesArena` (no windowed or pageable fallback in `upnp_session.rs`). `library.rs`, `curate.rs`, `rec_sync.rs`, and `audio_export.rs` enforce idle + cooldown gates; `audio_export.rs` is strictly fail-closed including `Paused` and unknown startup states.
- **Zero-alloc streaming & core isolation**: `stream_paced_slice_no_alloc` runs on a dedicated thread (`cadence-core-pacer`) pinned to `CpuPartition::pacer_core` with `clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME)` and zero heap allocations, locks, or formatting in the chunk loop. `upnp_delivery.rs` uses only relaxed atomic loads/stores on writes.
- **Network PHY quietness**: `upnp_session.rs` sets `TCP_NODELAY = true`, caps pre-roll at `512 KiB`, clamps steady-state `SO_SNDBUF` to `16..=32 KiB` (halving on Linux for `sk_sndbuf` 2x accounting), and skips repeated pre-roll on sequential `Range` continuations. Opaque `/media/cap_<uuid>.<ext>` URLs expire immediately when superseded.
- **Ground-truth DSF & renderer reconciliation**: `parse_dsf_header_bytes` reads the 80-byte DSF header from locked RAM. HTTP EOF never implies track completion; only renderer-reported `STOPPED` on the active session URI after full payload delivery emits `RendererEvent::Completed(RunToken)`.
- **Security & mount hygiene**: `dragonfish.rs` rejects loopback/link-local/multicast/CGNAT advertised IPs (unless `allow_loopback_for_tests`), enforces fixed ports `4040`/`18890`, and keeps `/music` read-only by default. `renderer_discovery.rs` rejects redirects, `DOCTYPE`/`ENTITY`, and mismatched `LOCATION` hosts. `smb.rs` passes credentials via `PASSWD` env var and never returns passwords via API.

## Side Effects
- Pins physical RAM via `mlock` / `VirtualLock` and queries `/proc`, cgroup v2, and host memory limits.
- Binds TCP HTTPS control (`4040`), HTTP UPnP media (`18890`), and UDP SSDP multicast sockets; registers mDNS `_cadence-core._tcp.local.` (Windows Engine).
- Reads/writes `cadence.db`, TLS certificates, `node-identity.json`, backups, and snapshots; installs SQLite artwork-change triggers.
- Optionally mounts CIFS shares under `/tmp/cadence-mounts` (Linux root + caps) and spawns background threads for enrichment, `rec_sync`, `audio_export`, and `curate`.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- For Linux headless builds: `cargo test --locked --no-default-features --features bundled-sqlite --manifest-path src-tauri/Cargo.toml`
