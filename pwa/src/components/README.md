# components

## Overview
Presentation component layer for the Cadence Remote PWA, grouping views for home shelves, library/catalog browsing, search, playback deck, queue management, navigation chrome, and engine pairing/diagnostics.

## Subdirectories & Boundaries
- [`./Catalog/README.md`](./Catalog/README.md): Release/track browsing, faceted filtering (`catalogFilters.ts`), edition modal (`AlbumModal.tsx`), filter shelf (`FacetShelf.tsx`), and windowed track search (`MobileTracks.tsx`).
- [`./Connection/README.md`](./Connection/README.md): Engine pairing (`PairingView.tsx`), diagnostics/support sheet (`DiagnosticsSheet.tsx`), Core watched-folder manager (`LibraryFoldersSheet.tsx`), and UPnP pacing settings (`PacingSettings.tsx`).
- [`./Home/README.md`](./Home/README.md): Landing release shelves and catalog status/entry view (`HomeView.tsx`).
- [`./Navigation/README.md`](./Navigation/README.md): Persistent header (`TopHeader.tsx`), responsive bottom bar / desktop rail (`TabBar.tsx`), and collapsible mini-player (`MiniPlayer.tsx`).
- [`./NowPlaying/README.md`](./NowPlaying/README.md): Full-screen playback deck (`NowPlayingView.tsx`), bit-perfect volume lock (`VolumeGuard.tsx`), and similar-tracks view (`MoreLikeThisView.tsx`).
- [`./Queue/README.md`](./Queue/README.md): Ordered playback queue view with album grouping, conflict banner, and track/album removal (`QueueView.tsx`).
- [`./Search/README.md`](./Search/README.md): Scoped client-side search across songs, albums, and artists (`SearchView.tsx`; currently unmounted — `App.tsx` routes the `search` tab to `library` and focuses `#remote-library-search`).
