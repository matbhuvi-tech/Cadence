# Navigation

## Overview
Persistent navigation chrome for the Cadence Remote PWA: top brand/status header with queue and diagnostics actions, responsive bottom tab bar / desktop left rail (`home`, `library`, `search`), and collapsible mini-player bar.

## Interface
- `TopHeader` (`TopHeader.tsx`): Displays `CADENCE` branding, live connection indicator (`Connected`/active output label, `Connecting…`, or `Disconnected`), optional `Up Next` queue button with item count badge, and connection diagnostics button.
- `TabBar` / `TabId` (`TabBar.tsx`): Navigation component with `TabId = 'home' | 'library' | 'search'` and `variant?: 'bottom' | 'rail'` (bottom bar below `lg`, left rail at `lg+`).
- `MiniPlayer` (`MiniPlayer.tsx`): Expandable bar displaying active track title/artist, `DSD` or `HI-RES` badge when `streamInfo.isHighRes` is true, play/pause button, and expand button.

## Invariants
- `MiniPlayer` is visible only when `(status.isPlaying || status.isPaused || isLoadingTrack) && Boolean(status.currentFile)` and disables play/pause while `isLoadingTrack` is true.
- `TabBar` marks the active route with `aria-current="page"` and respects minimum touch targets (`min-h-[48px]` bottom, `min-h-[64px]` rail).
- `TopHeader` uses `role="status"` / `aria-live="polite"` for connection state announcements and safe-area padding (`--sat`, `--sab`).

## Side Effects
- Dispatches navigation and control callbacks (`onSelectTab`, `onToggleQueue`, `onOpenDiagnostics`, `onExpand`, `onPlayPause`).

## Verification
- Run: `npm test`
