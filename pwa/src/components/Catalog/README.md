# Catalog

## Overview
Album, track, and artist/composer/performer catalog browsing package for the Cadence Remote PWA. Provides faceted filtering, sorting, release-edition switching, natural/AI-matched track results, and album detail inspection in both modal and split-pane layouts.

## Interface
- `CatalogView` (`CatalogView.tsx`): Main catalog view supporting `BrowseBy` modes (`'tracks' | 'albums' | 'artists' | 'composers' | 'performers'`), controlled/uncontrolled search and sort, shared or local `useCatalogData` state, AI-matched track filters, and responsive wide-layout detection (`min-width: 1024px`).
- `AlbumDetailPane` / `AlbumModal` / `AlbumDetailPaneProps` (`AlbumModal.tsx`): Displays release artwork, multi-edition selector (`release.versions`), tracklist with durations, and play/play-next/queue actions (accepts `preloadedTracks` in Core mode or calls `fetchTracks`).
- `FacetShelf` (`FacetShelf.tsx`): Collapsible filter shelf for favorites, era, format, language, genre (reusing desktop `GenreFilterTree`), composer, performer, mastering, compilations, and sort selection.
- `MobileTracks` / `AiFallbackTrack` / `SearchPage` (`MobileTracks.tsx`): Windowed track search/results view (via `useTrackWindow`) supporting paginated remote track queries (`searchPage` or `searchLocalTracks`), AI-matched track groupings, and batch play/queue actions (`resultSelection`).
- `catalogFilters.ts`:
  - Types & constants: `SortBy`, `SORT_OPTIONS`, `ERA_OPTIONS`, `FORMAT_OPTIONS`, `CatalogFacets`.
  - Functions: `detectReleaseLanguage`, `getAvailableLanguages`, `getAvailableGenres`, `matchesReleaseEra`, `matchesReleaseFormat`, `filterAndSortReleases`.

## Invariants
- Language, genre, era, and format filtering (`catalogFilters.ts`) mirrors desktop filter heuristics (`genreOptions`, `matchesGenre` from `../../../../src/core/genreFacet`) and checks release metadata/Unicode scripts/folder paths.
- `AlbumDetailPane` uses `preloadedTracks` when `engineKind === 'core'` and cleans up pending feedback timers on unmount; edition switching defaults to the version flagged `isDefault`.
- `MobileTracks` debounces non-empty remote search queries by `220ms`, skips fetching while `document.hidden` is true, and discards stale responses via a cancellation flag.
- Remote artwork URLs are built through `getArtworkUrl` with token, baseUrl, engineKind, and optional artwork version cache-busting.

## Side Effects
- Issues HTTP requests via `fetchTracks`, `searchLocalTracks`, and `getArtworkUrl` (or caller-provided `searchPage`) against the paired engine.
- Uses `window.matchMedia` listeners, `window.setTimeout` debounce/feedback timers, and invokes parent callbacks (`onPlayRelease`, `onQueueRelease`, `onPlayTrack`, `onPlayTrackInRelease`, `onQueueTrack`, `resultSelection`, `onTriggerToast`).

## Verification
- Run: `npm test`
