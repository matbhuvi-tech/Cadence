# RightPanel

## Overview
Contextual inspection and metadata editing sidebar components: granular credits matrix, side-by-side federated metadata diffing, artwork/media sleeve tray, audio stream integrity diagnostics, and the unified queue/now-playing sidebar.

## Interface
- `UnifiedRightSidebar` (`UnifiedRightSidebar.tsx`): Collapsible right sidebar for playback/queue/playlists, isolating progress updates via memoized `SidebarTrackDuration`, `SidebarScrubber`, and `SidebarRemainingTime` subcomponents (`useAudioProgress` / `useCorePlaybackClock`).
- `RightPanel`, `RightPanelTab` (`RightPanel.tsx`): Contextual track/release inspector with `'credits' | 'diff' | 'artwork' | 'integrity'` tabs, multi-track batch action banner, and Full Workbench trigger.
- `GranularCreditMatrix`, `DEFERRED_FINGERPRINT_MESSAGE` (`GranularCreditMatrix.tsx`): Displays and edits composer/performer/engineer credits and runs playback-idle-gated AcoustID verification.
- `SideBySideDiff` (`SideBySideDiff.tsx`): Fetches federated metadata candidates (iTunes, MusicBrainz, cached AI) via `federatedResolversService`, consolidates field candidates, and applies merged edits.
- `ArtworkMediaTray` (`ArtworkMediaTray.tsx`): Segmented preview tray (`Front`, `Back`, `Booklet`, `Matrix`) with archival/low-res badges and `LocalArtworkImage` front-cover loading.
- `IntegrityCard` (`IntegrityCard.tsx`): Displays FLAC stream MD5, AccurateRip status, DR badge (`IntegrityScanner.getDrBadgeClass`), copy-to-clipboard feedback, and checksum re-verify trigger.

## Invariants
- `GranularCreditMatrix` aborts in-flight AcoustID/network resolution (`resolveAbortRef`) immediately when playback or cooldown engages and resets transient verification state whenever the selected track changes.
- `SideBySideDiff` guards async candidate updates with `isCancelled` on track/effect changes.
- `UnifiedRightSidebar` isolates high-frequency playback time ticks inside memoized child components so queue rows do not re-render per tick.

## Side Effects
- Calls `federatedResolversService`, `acoustIdService`, `tauriBridge.getPlaybackStatus`, `ambientCurationService`, `enginePlaylistService`, `generatePanoramicBackdrop`, and `navigator.clipboard`.
- Reads `AudioPlayerContext` and `EngineControllerContext` and invokes parent edit/batch/modal callbacks.

## Verification
- Run: `npm test`
