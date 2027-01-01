# Search

## Overview
Client-side multi-scope search view for the Cadence Remote PWA covering songs (from preloaded Core tracks), albums, and artists/composers/performers with scoped filtering and inline track play/queue actions. Note: `SearchView.tsx` is currently unmounted/unreferenced in `pwa/src/` (`App.tsx` routes the `search` tab to `library` and focuses `#remote-library-search`).

## Interface
- `SearchView` / `SearchScope` (`SearchView.tsx`): Exports `SearchScope = 'all' | 'songs' | 'albums' | 'artists'` and `SearchView` consuming `releases`, optional `coreTracksByRelease`, `query`/`onChangeQuery`, `scope`/`onChangeScope`, catalog state flags, and action callbacks (`onRetry`, `onOpenRelease`, `onOpenArtistInLibrary`, `onPlayTrack`, `onQueueTrack`, `onTriggerToast`, `getLastCommandError`).

## Invariants
- Matching runs case-insensitively with capped result lists: up to `60` songs, `60` albums, and `40` artists (deduplicating artist hits per release before counting `albumCount`).
- Song matching reads only `coreTracksByRelease` when supplied; returns `[]` if absent or when `query` is blank.
- `handleSongAction` reports `getLastCommandError?.() || failureMessage` when an action explicitly returns `false`.

## Side Effects
- Loads release artwork via `getArtworkUrl`.
- Dispatches playback, queue, navigation, retry, and toast callbacks.

## Verification
- Run: `npm test`
