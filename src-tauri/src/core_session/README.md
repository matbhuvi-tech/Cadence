# Core Session (`src-tauri/src/core_session`)

## Overview
Pure, Tauri-independent Core v1 control-plane session and queue coordinator (`SessionOwner`). Serializes transport commands, queue mutations, idempotent command deduplication, shuffle/repeat ordering, and renderer lifecycle events with zero filesystem, database, socket, timer, or worker dependencies.

## Interface
- `mod.rs`:
  - `SessionOwner<R: Renderer>` and `SessionConfig` (`engine_id`, `library_id`, `label`, `output`).
  - `RunToken`: Owner-private UUID minted freshly on play, repeat, seek, and resume to correlate renderer events with the exact active media session.
  - `Renderer` trait (`apply(&mut self, action: &RendererAction)`), `RendererAction` (`Play`, `Pause`, `Resume`, `Seek`, `Stop`), `RendererError` (`NotSelected`, `DispatchFailed`), `RendererEvent` (`Started`, `Completed`, `Failed`, `ExternalTakeover`).
  - `PlaybackOwner` (`None`, `Core`, `External`) and `ExternalPlaybackInfo`.
  - `RECENT_COMMAND_LIMIT = 256`.
- `protocol.rs`:
  - Re-exported types: `CatalogTrack`, `CatalogTrackCredit`, `ErrorCode` (`InvalidPayload`, `IncompatibleProtocol`, `IdentityMismatch`, `StaleRevision`, `NotReady`, `RendererNotSelected`, `TakeoverRequired`, `Unavailable`), `Output`, `QueueEntry`.
  - Protocol bounds: `MAX_MESSAGE_BYTES = 1_048_576`, `MAX_QUEUE_ENTRIES = 4096`, `MAX_PAGE_TRACKS = 200`, `MAX_REVISION = 9_007_199_254_740_991` (JS safe integer ceiling).
  - Strict JSON parser validating `protocolVersion == 1.0`, `engineId`/`libraryId` tokens, exact field sets, UTF-16 string length `<= 1024`, and no control characters.

## Invariants
- **Control-plane isolation**: Never called from audio or pacer threads; performs no disk I/O, DB queries, network I/O, timers, or background threads.
- **Non-reentrant mailbox contract**: `Renderer::apply` must perform exactly one bounded control submission without calling back into `SessionOwner` or sharing its lock with media delivery.
- **Qualified completion**: `RunToken` ensures completion is driven by explicit renderer events tied to the exact session, never HTTP EOF, bytes sent, or unqualified `STOPPED` events.
- **Strict schema & identity**: `CatalogTrack`, `CatalogTrackCredit`, `Output`, and `QueueEntry` use `deny_unknown_fields`; mismatched `protocolVersion`, `engineId`, or `libraryId` are rejected.

## Side Effects
- Purely in-memory state transitions under an internal `Mutex`; dispatches control actions through the injected `Renderer` trait.

## Verification
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- For Linux headless builds: `cargo test --locked --no-default-features --features bundled-sqlite --manifest-path src-tauri/Cargo.toml`
