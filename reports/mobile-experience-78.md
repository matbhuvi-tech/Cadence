# Mobile experience review and verification — issue #78

## Scope and findings

- Catalog: the mobile shelf offers era, format, language, genre, compilation and favorites; composer was added from release metadata. Desktop performer and mastering facets depend on track-level credit and dynamic range data that the mobile release projection does not yet provide. Mobile composer matching uses the release's single composer value and is not full desktop track-credit parity.
- Catalog completeness: the local remote fetches up to 2,000 releases. The server currently constructs a full release projection before slicing, so simply requesting multiple pages would repeat expensive database work. Larger libraries remain incomplete; design a bounded paginated projection before expanding this limit.
- Playback: selecting an album track now uses single-track playback. The local remote preserves the existing upcoming queue when selecting an unqueued catalog track. Core uses its existing single-track command.
- Now Playing: hide the unavailable UPnP output selector during active streaming; retain signal-chain output information and the existing device-safety rules.
- Queue: a consecutive album group can be removed in one revision-checked command, excluding the current entry. The queue shows pending and failure feedback. Grouping uses consecutive album titles because local queue entries do not carry release IDs; separate nonconsecutive groups are removed separately.
- Responsiveness: grouping is linear in queue size. The removal feedback uses one bounded 10-second timeout, active only while a removal awaits confirmation. No new polling or audio delivery changes were introduced.

## Evidence and limitations

- `npm test -- pwa/src/components/Queue/QueueView.test.tsx pwa/src/hooks/useRemoteSocket.test.ts pwa/src/components/Catalog/AlbumModal.test.tsx pwa/src/components/Catalog/catalogFilters.test.ts pwa/src/components/NowPlaying/NowPlayingView.test.tsx`: 13 tests passed. The new interaction tests first failed before implementation.
- `npm run --prefix pwa build`: passed, with Vite's existing ineffective dynamic import warning.
- `npm run typecheck:tests`: passed.
- `npm run lint`: passed with repository warnings.
- `cargo check --locked --manifest-path src-tauri/Cargo.toml`: passed with existing warnings.
- Cross-platform Playwright QA was run with bundled Python and a simulated renderer. Physical Android, network latency, playback resource measurements and a real UPnP renderer were not verified. Existing cross-platform QA does not directly cover every new removal or filter behavior.
- No approved performance baseline was available; no claim is made about actual device latency or audio resource impact. The local backend single-track and bulk-removal paths need dedicated behavioral integration tests.
- Full desktop filter parity, catalog pagination, mobile accessibility and device performance review remain open. This is not a complete mobile audit.
