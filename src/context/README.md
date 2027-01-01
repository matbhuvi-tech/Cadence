# context

## Overview
React context providers bridging the React UI to both local WASAPI/UPnP audio playback (`AudioPlayerContext`) and remote or standalone Cadence Playback Engines (`EngineControllerContext`).

## Interface
- `AudioPlayerContext.tsx`: Exports `AudioPlayerProvider`, `useAudioPlayer`, `useOptionalAudioPlayer`, `useAudioProgress`, `AudioProgressContextType`, `ExternalPlaybackDelegate`, `RightSidebarTab`, and `computeSampleRateTransition(current, next, settlingDelayMs?)`. Exposes playback transport controls, queue state, volume/mute, Purity Mode, typed endpoint routing (`createEndpointRoutingController`), pending-play states, and isolated high-frequency progress updates (`useAudioProgress`).
- `EngineControllerContext.tsx`: Exports `EngineControllerProvider`, `useEngineController`, `useOptionalEngineController`, `useEffectiveQueueControl`, `CoreQueueEntryProjection`, `EngineControllerContextValue`, `cleanEditionLabel`, `selectCatalogTracksForUi`, and `mapCoreCatalogToUi`. Manages Core Engine discovery/probing/activation/switching, catalog projection, artwork caching & change synchronization (`synchronizeArtworkChanges`), event subscriptions, remote transport/queue commands, and UPnP/RS130 takeover prompts.

## Invariants
- `computeSampleRateTransition` enforces minimum 500ms relay settling on PCM/DSD cross-domain switches and distinguishes same-family (44.1k / 48k multiplier) from cross-family clock switches.
- High-frequency playback progress updates are split into `useAudioProgress` to prevent full-application re-renders on every tick.
- `AudioPlayerContext` guards redundant telemetry state updates via `isSameStreamTelemetry` and deduplicates pending plays via `isDuplicatePendingPlay`.
- `EngineControllerContext` gates Core/local switching by exposing `requestSwitchToLocal`, `dismissSwitchPrompt`, and `switchPrompt` state consumed by `src/components/Modals/EngineSwitchPromptModal.tsx` (it does not import or render the modal directly).

## Side Effects
- Invokes local Tauri IPC via `tauriBridge` (`AudioPlayerContext`) and authenticated HTTP/Tauri Core Engine RPCs via `coreControllerTransport` and `engineClient` (`EngineControllerContext`).
- Reads/writes `localStorage` via safe storage wrappers (`createSafeLocalStorage` and playback preferences) and emits diagnostics via `core/diagnostics`.
- Synchronizes artwork blob/object URL caches (`createEngineArtworkCache`, `synchronizeArtworkChanges`) and manages pending-play timers.

## Verification
- Run: `npm test`
