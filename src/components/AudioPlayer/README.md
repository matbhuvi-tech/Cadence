# AudioPlayer

## Overview
Audiophile playback interface components: the persistent bottom transport bar, output device selector modal, full-screen Sanctuary Listening Lounge, Engine-backed "More Like This" recommendation panel, and UPnP sender delivery inspector pill.

## Interface
- `NowPlayingBar` (`NowPlayingBar.tsx`): Persistent transport dock with play/pause/stop/skip, seek scrubber, volume/mute, repeat/shuffle, signal-path/purity indicators, and modal triggers. Accepts `onOpenSanctuary`, `onOpenRemoteModal`, `onOpenEngineSettings`, `topMode?: 'library' | 'curate' | 'maintain'`, `isArtworkDockExpanded`, and `onExpandArtworkDock`. Isolates progress updates via memoized `NowPlayingScrubber`, `NowPlayingElapsedTime`, `NowPlayingTotalTime`, `CoreScrubberBar`, and `CoreElapsedTime`.
- `AudioDeviceSelectorModal` (`AudioDeviceSelectorModal.tsx`): Modal separating hardware (`WASAPI Shared`) and network (`upnp`) endpoints via typed `transport` fields, plus Engine outputs loaded via `createEngineOutputsClient` when a Core Engine is active.
- `SanctuaryListeningLounge` (`SanctuaryListeningLounge.tsx`): Full-screen immersive listening view backed by `useEffectiveQueueControl`, `useCorePlaybackClock`, `PanoramicAtmosphericBackdrop`, and optional `SanctuaryMoreLikeThisPanel`.
- `SanctuaryMoreLikeThisPanel`, `SanctuaryMoreLikeThisPanelProps` (`SanctuaryMoreLikeThisPanel.tsx`): Queries the Recommendation Engine (`fetchMoreLikeThis`) for up to 5 similar tracks excluding queued/seen tracks and lets users append single or all tracks to the queue.
- `UpnpPacerPill` (`UpnpPacerPill.tsx`): Memoized status pill and dialog (`UPnP Delivery Inspector`) rendering a static SVG 60s sender timing-deviation graph, gap indicators, and a UPnP Pacer toggle switch.

## Invariants
- Playback commands and seeks route through `AudioPlayerContext` / `useEffectiveQueueControl`; volume attenuation reflects Purity Mode / Bit-Perfect bypass state.
- High-frequency progress ticks stay isolated inside memoized scrubber/elapsed-time subcomponents (`useAudioProgress` / `useCorePlaybackClock`) to prevent broad re-renders.
- `NowPlayingBar` hides (`return null`) when `!effectiveTrack && !isCoreActive && (topMode === 'curate' || topMode === 'maintain') && !isDeviceModalOpen && !isSignalPopoverOpen`.
- `AudioDeviceSelectorModal` segregates endpoints strictly by typed `ep.transport === 'upnp'` rather than friendly-name substrings, and disables local endpoint selection while a remote Core Engine is active.
- `UpnpPacerPill` uses a static SVG (no animation loop or chart library) and pauses live capture when the dialog closes, playback stops, the document is hidden, or the stream disconnects.

## Side Effects
- Dispatches local/remote playback, seek, device-selection, and UPnP pacer toggle requests through `AudioPlayerContext`, `EngineControllerContext`, `engineOutputs`, `engineClient`, and `tauriBridge`.
- Subscribes to `upnp.delivery` and `stream.disconnected` engine events, `visibilitychange`, `keydown`, and `pointerdown` listeners (`UpnpPacerPill`), and fetches `moreLikeThisService` with `AbortController`.

## Verification
- Run: `npm test`
