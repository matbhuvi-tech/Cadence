# Mobile experience review and verification — issue #78

## Changes and scope

- Catalog: mobile offers era, composer, performer, mastering, format, language, genre, compilation and favorites. Track-level composer, performer, dynamic range and format data are projected from each engine; combined track facets require one matching track. Era choices include older and undated releases. Album cards are keyboard-accessible and rendered in batches of 100.
- The local catalog is requested in pages of 200. The database limits release and facet results to each page and uses a stable title/ID order. Loading shows progress and stops requesting more pages when the app is hidden. Reopening or refreshing after a pause retries the catalog.
- Selecting an album track uses single-track playback; active UPnP/Core playback does not show a renderer selector.
- Consecutive album tracks can be removed in one revision-checked queue command while retaining the current entry. Removal shows pending and failure feedback. Since local queue entries lack release IDs, grouping is based on consecutive album titles.
- Playback UI no longer runs decorative disc/equalizer animations continuously. Its progress timer is suspended while the phone is hidden.

## Verification and limitations

- Targeted PWA tests cover selection, track-level filter combinations, a catalog of 2,051 albums, output controls, queue feedback and Core queue commands. Cross-platform QA uses a simulated renderer.
- Native tests cover stable release page ordering and bulk-removal queue invariants. Local HTTP integration and actual audio hardware remain unverified.
- A synthetic desktop Node measurement on 20,000 release objects averaged 4.6 ms over ten performer/mastering filter and sort operations; no prior baseline or physical handset measurement was available. This does not measure catalog download, rendering, playback CPU/GPU, audio integrity or network contention.
- Performer options derive from track artist strings. They do not yet include every separate artist-credit authority, and composer canonicalization is less complete than desktop. Albums with the same consecutive title are treated as one queue group. Offset-based pagination can reflect catalog changes made during a load; the backend does not provide a catalog snapshot revision for this endpoint.
- Full device accessibility, large-library network/CPU profiling, physical Android and UPnP hardware checks remain user/hardware verification items.
