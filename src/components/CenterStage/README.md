# CenterStage

## Overview
Central data presentation and curation viewports for Cadence, orchestrating album grids, virtualized track tables, artist galleries, variant edition stacks, classical work/movement hierarchies, playlist details, folder tree browsing, focused release workbenches, and multi-track batch editing.

## Interface
- `DataCanvas`, `CanvasViewMode` (`DataCanvas.tsx`): Primary multi-view canvas container coordinating view modes, search/facet filtering (`GenreFilterTree`, `FacetedFilters`), triage banners, and the `SubToolbar` scope/control bar.
- `AlbumCoverGrid`, `EntityTab`, `SortBy`, `CardSize` (`AlbumCoverGrid.tsx`): Grouped album/artist/composer grid (`groupAlbumReleases`, `deriveCanonicalArtistsFromCatalog`) with audio quality badges, favorites/ratings, and release inspection triggers.
- `ArtistsView`, `CardSize`, `isPerformerRole`, `isComposerRole` (`ArtistsView.tsx`): Artist/composer gallery and detail view with role filtering, portrait candidate fetching (`federatedResolversService`), and client preference persistence.
- `VirtualDataTable` (`VirtualDataTable.tsx`): Windowed track/album table powered by `useTrackWindow` (`core/trackWindow`) with `PanoramicAtmosphericBackdrop` and sorting/selection controls.
- `VariantStackCard` (`VariantStackCard.tsx`): Expandable pressing/edition stack card with isolated `VariantStackScrubber` (`useAudioProgress`).
- `WorkMovementView` (`WorkMovementView.tsx`): Multi-movement classical works hierarchy view (falling back to auto-grouped releases when `works.length === 0`).
- `FolderTreeExplorer` (`FolderTreeExplorer.tsx`): Physical directory tree browser built from track paths with single-child path compaction (`getCompactedNode`) and playback controls.
- `PlaylistDetailView` (`PlaylistDetailView.tsx`): Engine-backed playlist viewer and drag-reorder UI using `enginePlaylistService` and `generatePlaylist4GridArtwork`.
- `FocusedWorkbench` (`FocusedWorkbench.tsx`): Focused single-release inspection/edit modal with multi-disc split toggle (`engineClient.toggleSplitRelease`).
- `SpreadsheetMultiEdit` (`SpreadsheetMultiEdit.tsx`): Bulk tag transformation modal (`REGEX_REPLACE`, `TITLE_CASE`, `SET_COMPOSER`, `PREFIX_MOVEMENT`) with live preview before applying edits.

## Subdirectories
- [SubToolbar](./SubToolbar/README.md): Decoupled `CatalogScopeBar` entity tabs and three-tier responsive `ViewControlCluster` (sort, cover density, popover).

## Invariants
- `VirtualDataTable` uses `useTrackWindow` windowing so large libraries do not bloat the DOM.
- `VariantStackCard` isolates playback progress ticks inside memoized `VariantStackScrubber` to prevent card-wide re-renders.
- Tag edits from `SpreadsheetMultiEdit` and `FocusedWorkbench` route through parent `onApplyEdits` / `onApplyBatchEdits` callbacks rather than mutating database rows directly.
- `FocusedWorkbench` dismisses on `Escape` and collapses the right inspector automatically when `window.innerWidth < 1600`.

## Side Effects
- Reads `AudioPlayerContext`, `EngineControllerContext`, and `graphEngine`; triggers Engine playlist/split operations via `enginePlaylistService` and `engineClient`.
- Invokes parent selection, filter, playback, edit, and modal callbacks; persists artist preferences (`saveClientArtistPreference`) and fetches artist portraits via `federatedResolversService`.

## Verification
- Run: `npm test`
