# NowPlaying

## Overview
Full-screen playback deck, bit-perfect volume guard, and recommendation-powered "More Like This" view for the Cadence Remote PWA. Mirrors remote desktop/Core playback telemetry with artwork, signal-source formatting, 1 Hz interpolated progress scrubbing, output device switching, and queue submission of similar tracks.

## Interface
- `NowPlayingView` (`NowPlayingView.tsx`): Full-screen playback deck with transport controls, signal format formatter (DSD MHz / PCM kHz/bit), scrubbing slider, output device selector, purity toggle, queue/similar triggers, and dismiss handling.
- `VolumeGuard` (`VolumeGuard.tsx`): Volume slider control that locks output to unity gain (`100%`) when `isBitPerfect` is active until the user explicitly toggles unlock (`OVERRIDDEN`).
- `MoreLikeThisView` / `SimilarTrackItem` / `MoreLikeThisViewProps` (`MoreLikeThisView.tsx`): Queries the paired recommendation service (`postRecommendation`) for tracks similar to `seedTrackId`, validates cached mixes against the live Core snapshot (`validateCachedMix`), and queues individual or all tracks via `enqueue` / `submitSession`.

## Invariants
- `VolumeGuard` enforces unity-gain lock whenever `isBitPerfect && !isUnlocked`.
- `NowPlayingView` advances its local `displayPosition` with a 1 Hz interval anchored to `performance.now()` and authoritative server `positionSecs`, suspending the timer when `document.visibilityState !== 'visible'`, paused, or scrubbing.
- `MoreLikeThisView` isolates the 1 Hz progress tick inside `IsolatedMiniProgress` so playback progress updates never re-render the recommendation list, and guards duplicate queue submissions via `submittingKeysRef` and `commandIdsRef`.
- `NowPlayingView` pushes a history state (`{ modal: 'now-playing' }`) and listens for `popstate` and `Escape` so Android back / iOS edge swipe dismisses the deck cleanly.

## Side Effects
- Dispatches playback/device callbacks (`onPlayPause`, `onNextTrack`, `onPrevTrack`, `onSeek`, `onVolumeChange`, `onTogglePurity`, `onChangeOutputDevice`, `onRefreshOutputDevices`, `submitSession`, `enqueue`, `onTriggerToast`).
- Mutates `window.history` when opened with `onClose`, registers `popstate`, `keydown`, and `visibilitychange` listeners, and runs 1 Hz `setInterval` timers while visible and playing.
- Fetches album artwork via `getArtworkUrl` and posts recommendation requests via `postRecommendation`.

## Verification
- Run: `npm test`
