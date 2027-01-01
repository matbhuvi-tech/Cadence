# Queue

## Overview
Playback queue and Engine playlists slide-over drawer. Displays the active track, upcoming sequence with sample-rate transition indicators, drag-and-drop reordering, gapless/settling-delay settings, and playlist browsing/launching.

## Interface
- `QueuePlaylistDrawer` (`QueuePlaylistDrawer.tsx`): Slide-over drawer wired to `useEffectiveQueueControl` and `useOptionalEngineController`, exposing queue manipulation (`playTrack`, `togglePlayPause`, `addToQueue`, `playNext`, `removeFromQueue`, `reorderQueue`, `clearQueue`, `saveQueueAsPlaylist`), audio transition settings (`isGapless`, `toggleGapless`, `settlingDelayMs`, `setSettlingDelay`), and Engine playlist management (`listEnginePlaylists`, `getEnginePlaylistDetails`).

## Invariants
- Queue operations delegate directly to `useEffectiveQueueControl` so local WASAPI and remote Core Engine queues stay synchronized.
- Drag-and-drop reordering tracks the dragged index in a `useRef` (`dragSourceIndexRef`) rather than React state to avoid cancelling Chromium native drags via mid-drag re-renders.
- Returns `null` when `!isOpen`.

## Side Effects
- Loads Engine playlists via `services/enginePlaylistService` when opened on the `'playlists'` tab or when `engine.engineClient` changes.
- Mutates queue state, playback position, gapless/settling settings, and invokes parent modal callbacks (`onOpenCreatePlaylist`, `onOpenEditPlaylist`, `onOpenAddTracksModal`, `onSelectPlaylistDetail`, `showToast`).

## Verification
- Run: `npm test`
