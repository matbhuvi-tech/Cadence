# Queue

## Overview
Interactive playback queue view for the Cadence Remote PWA displaying queued items grouped by contiguous album runs, conflict warnings, stopped-state resume prompt, per-track/album removal, track jumping, and queue clearing.

## Interface
- `QueueView` (`QueueView.tsx`): React component consuming `queue` (`RemoteQueue`), `status` (`PlaybackStatus`), optional `conflictMessage`, `pendingEntryId`, `isLoadingTrack`, and callbacks (`onClose`, `onClearConflict`, `onResumePlayback`, `onJumpToIndex`, `onRemoveFromQueue`, `onRemoveAlbum`, `onClearQueue`).

## Invariants
- Computes `upcomingCount` as `queue.items.length - 1` when playback is active/loading with a current file, and groups contiguous items sharing the same `album` string when run length > 1.
- Pending removal state clears when `conflictMessage` appears or `queue.revision` advances without the removed key; otherwise times out after `10000ms` and displays a confirmation-failure alert.
- Pressing `Escape` invokes `onClose` when provided.
- Displays total queue duration formatted as `m:ss`.

## Side Effects
- Registers a `window` `keydown` (`Escape`) listener and a 10-second `setTimeout` safety timer during active removals.
- Dispatches queue mutations via parent callbacks (`onJumpToIndex`, `onRemoveFromQueue`, `onRemoveAlbum`, `onClearQueue`, `onResumePlayback`, `onClearConflict`).

## Verification
- Run: `npm test`
