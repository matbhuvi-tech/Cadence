# Home

## Overview
Landing view for the Cadence Remote PWA surfacing horizontal release shelves (recently opened, favorites, more by the active artist, etc.), playback/queue entry actions, saved mixes count, and catalog loading/error/incomplete states.

## Interface
- `HomeView` (`HomeView.tsx`): React component receiving `releases`, `recentReleaseIds`, `status`, `queue`, connection/auth context (`token`, `baseUrl`, `engineKind`, `getArtworkVersion`), catalog flags (`loading`, `loadError`, `catalogAvailable`, `catalogIncomplete`), `savedMixesCount`, and navigation/retry callbacks (`onRetry`, `onOpenRelease`, `onOpenNowPlaying`, `onOpenQueue`, `onOpenLibrary`, `onOpenSavedMixes`, `onManageFolders`).

## Invariants
- Builds a `Map` index of `releases` by ID to resolve `recentReleaseIds` in order, skipping any IDs no longer present in the catalog.
- Omits empty shelves (`items.length === 0`) and hides artwork URLs when `release.hasCoverArt === false`.
- Displays up to 12 favorite releases per shelf slice and appends edition count when `release.versions.length > 1`.

## Side Effects
- Loads cover artwork lazily (`loading="lazy"`) via `getArtworkUrl` and hides broken `<img>` elements on error.
- Dispatches navigation/action callbacks (`onOpenRelease`, `onOpenNowPlaying`, `onOpenQueue`, `onOpenLibrary`, `onOpenSavedMixes`, `onManageFolders`, `onRetry`).

## Verification
- Run: `npm test`
