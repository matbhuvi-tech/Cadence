# types

## Overview
Shared TypeScript contract definitions (`remote.ts`) for playback telemetry, remote queues, WebSocket events, library catalog entities, engine profiles, discovery records, probe results, and network diagnostics used across the Cadence Remote PWA.

## Interface
- Playback & queue models: `AudioStreamInfo`, `PlaybackStatus`, `RemoteTrackItem`, `RemoteQueue`.
- Event union: `RemoteEvent` (`'STATE_CHANGE' | 'HEARTBEAT' | 'QUEUE_UPDATED' | 'QUEUE_CONFLICT' | 'DEVICE_UNAVAILABLE'`).
- Catalog models: `AlbumVersionSummary`, `DbRelease`, `DbTrack`.
- Engine & connection models: `EngineKind` (`'local' | 'core'`), `ServerProfile`, `DiscoveredServer`, `DiagnosticErrorKind`, `ProbeResult`, `NetworkDiagnostics`, `ConnectionDiagnostic`.

## Invariants
- Zero runtime code or side effects; `remote.ts` contains strictly compile-time TypeScript types and interfaces.
- `RemoteEvent` mirrors desktop backend JSON event tags (`snake_case` payload fields), except `QUEUE_UPDATED` and `QUEUE_CONFLICT` carry `items: RemoteTrackItem[]` using `camelCase` fields (`queueEntryId`, `filePath`, `durationSecs`, `sampleRate`, `bitDepth`, `drScore`, `isHighRes`), matching UI state interfaces (`PlaybackStatus`, `RemoteQueue`, `DbRelease`, `DbTrack`).

## Side Effects
- None (type-only module).

## Verification
- Run: `npm test`
