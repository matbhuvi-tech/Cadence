# hooks

## Overview
Reactive state orchestration, real-time WebSocket/Core RPC synchronization, catalog caching, recommendation pairing checks, hold-to-talk voice capture, and browser MediaSession integration for the Cadence Remote PWA.

## Interface
- `useRemoteSocket` (`useRemoteSocket.ts`): Manages local WebSocket and Core HTTP/RPC sessions, playback/queue state, output devices, Core watched-folder operations, renderer pacing settings, artwork sync versions, diagnostics/endpoint probing, and command dispatchers (`playPause`, `nextTrack`, `prevTrack`, `seek`, `setVolume`, `togglePurity`, `playTrack`, `playRelease`, `playTrackInRelease`, `queueTrack`, `queuePreview`, `queueSession`, `queueRelease`, `reorderQueue`, `jumpToQueueIndex`, `removeFromQueue`, `removeAlbum`, `clearQueue`).
  - Exported helpers & types: `QueueSessionMode`, `QueueSessionOptions`, `QueueSessionResult`, `hasCoreSnapshotChanged`, `buildConnectionDiagnostic`, `DiagnosticsRunResult`.
- `useCatalogData` (`useCatalogData.ts`): Paginated local release fetcher with in-memory `releaseCache`, Core release passthrough, and persisted `recentReleaseIds` (`localStorage` key prefix `cadence_recent_releases:`). Exports `SharedCatalogState`.
- `useMediaSession` (`useMediaSession.ts`): Web `navigator.mediaSession` bridge for non-native mobile browsers using a synthesized ~1s silent 8-bit mono PCM WAV loop to retain lock-screen controls.
- `useRecommendationAvailability` (`useRecommendationAvailability.ts`): Event-driven pairing check against the recommendation service (`POST /v1/pair`). Exports `RecommendationPairStatus`, `RecommendationAvailability`.
- `useHoldToTalkVoice` / `UseHoldToTalkVoiceOptions` / `encodePcm16k` / `HOLD_THRESHOLD_MS` (`350`) / `MAX_RECORDING_MS` (`15_000`) / `VoiceRecordingMode` (`useHoldToTalkVoice.ts`): Shared hold-to-talk primary + quick-tap toggle fallback microphone capture encoding 16 kHz mono Int16 PCM (capped at `240_000` samples / `2_000_000` input bytes).

## Invariants
- `useMediaSession` returns early on native Android (`isNativeAndroid()`), deferring lock-screen controls to native `CadenceMediaService` (`MediaSessionCompat`).
- `useRecommendationAvailability` uses zero polling timers; it re-checks only when `enabled`, `coreLibraryId`, `RECOMMENDATION_HOST_CHANGED_EVENT`, or manual `recheck()` triggers.
- `useCatalogData` pauses/aborts local catalog paging while `document.hidden` is true, discards stale generations via `loadGeneration`, and caps `recentReleaseIds` at `MAX_RECENT_RELEASES` (`12`).
- `useHoldToTalkVoice` maintains zero continuous `AudioContext`, VAD, or `rAF` timers while idle or recording, and aborts/stops all media tracks on unmount or `cancel()`.
- `useRemoteSocket.queueSession` rejects submissions if `engineId`/`libraryId`/`revision` drifts from the live Core snapshot or if requested track IDs are stale or (in `append` mode) already queued.
- `useRemoteSocket` uses bounded backoff delays (`RECONNECT_DELAYS_MS`), `CORE_PASSIVE_SYNC_INTERVAL_MS` (`5000`), and `MAX_CORE_LOADING_SETTLE_ATTEMPTS` (`8`).

## Side Effects
- Opens WebSockets and HTTP/Core RPC requests via `services/api`, `services/coreRemoteClient`, and `platform/cadenceBridge`.
- Reads/writes `localStorage` (`cadence_recent_releases:*`, active profile, lock-screen preference, artwork sync state) and logs events to `mobileDiagnostics`.
- Allocates Blob URLs / `<audio>` loops (`useMediaSession`), invokes `navigator.mediaDevices.getUserMedia` / `MediaRecorder` / `OfflineAudioContext` (`useHoldToTalkVoice`), and registers global `window`/`document`/`navigator.mediaSession` listeners.

## Verification
- Run: `npm test`
