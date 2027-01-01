# hooks

## Overview
Custom React hooks encapsulating container breakpoints, playback-idle-gated catalog health audits, Core playback clock interpolation, curation decision trace execution, hold-to-talk voice capture, inspector persistence, maintenance worker telemetry, recommendation pairing checks, and staged change aggregation.

## Interface
- `useCatalogHealth`, `CatalogHealthState` (`useCatalogHealth.ts`): Debounced (500ms) catalog health scoring over `auditService.computeCatalogAudit`, suspended when `isAudioActive` is true.
- `useContainerBreakpoint`, `SubToolbarTier`, `ContainerBreakpointState` (`useContainerBreakpoint.ts`): `ResizeObserver` hook mapping container width to `'wide'` (>= 960px), `'compact'` (820–959px), or `'popover'` (< 820px) plus `isUltrawide`.
- `useCorePlaybackClock`, `computeCoreDisplayPosition`, `CorePlaybackClockInput` (`useCorePlaybackClock.ts`): Isolated 1 Hz display clock interpolating Core Engine playback position between >=5s heartbeats without re-rendering parent trees.
- `useCurationTrace`, `CurationTraceStatus` (`useCurationTrace.ts`): Loads/persists curation decision traces and executes abortable evidence fetches via `engineCurateBridge`.
- `useHoldToTalkVoice`, `UseHoldToTalkVoiceOptions`, `VoiceRecordingMode`, `HOLD_THRESHOLD_MS` (350), `MAX_RECORDING_MS` (15000), `encodePcm16k` (`useHoldToTalkVoice.ts`): Hold-to-talk / quick-tap `MediaRecorder` controller encoding 16 kHz mono PCM buffers.
- `useInspectorPersistence` (`useInspectorPersistence.ts`): Persists right-inspector collapse state under `cadence_curate_inspector_collapsed` (default collapsed below 1600px).
- `useMaintenanceWorker` (`useMaintenanceWorker.ts`): Subscribes to `portrait-sync-progress` Tauri events and conditionally polls `tauriBridge.getMaintenanceStats()` every 3s only when running, idle, and `pendingItems > 0`.
- `useRecommendationAvailability`, `RecommendationAvailability`, `RecommendationPairStatus` (`useRecommendationAvailability.ts`): Strictly event-driven `POST /v1/pair` pairing check with zero polling timers.
- `useStagedChanges`, `StagedChangesState` (`useStagedChanges.ts`): Pure memoized aggregation of staged track sidecar edits, inline `data:` release artwork, and triage album counts.

## Invariants
- `useCatalogHealth` skips recalculation during active or paused audio playback (`isAudioActive`).
- `useCorePlaybackClock` runs zero timers in local (`This PC`) mode or when paused/idle/disconnected.
- `useMaintenanceWorker` skips polling and listeners when `!enabled || !tauriBridge.hasLocalEngine()` and only polls when `cur.isRunning && cur.isIdle && cur.pendingItems > 0`.
- `useRecommendationAvailability` performs zero periodic polling; it runs only on input changes, `RECOMMENDATION_HOST_CHANGED_EVENT`, or manual `recheck()`.
- `useHoldToTalkVoice` enforces a 15s max recording cap and closes any temporary `AudioContext` immediately after mic probing.

## Side Effects
- Registers/removes `ResizeObserver`, `window` `keydown` (`Ctrl+I` / `Escape` in `useCurationTrace`), `RECOMMENDATION_HOST_CHANGED_EVENT`, `visibilitychange`, and Tauri `portrait-sync-progress` listeners.
- Manages timers (`setTimeout` / `setInterval`), `AbortController` cancellations, `MediaRecorder` / microphone streams (`useHoldToTalkVoice`), `localStorage` (`useInspectorPersistence`), and IPC/HTTP calls (`tauriBridge`, `engineCurateBridge`, `recommendationSettings`).

## Verification
- Run: `npm test`
