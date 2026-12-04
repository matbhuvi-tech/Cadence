# Cadence Mobile Audit & Redesign Verification Report

- **Branch:** `feat/mobile-catalog-completeness`
- **Date:** 2026-12-04
- **Scope:** Cadence Mobile PWA & Companion Shell (`pwa/src/`, `src-tauri/src/remote/dist/`, `tests/e2e/core-and-pwa.spec.ts`)

## Completed Phases Summary

1. **Queue & Playback Integrity (Merged earlier to `main` at `1afca31`, Issue #80):**
   - Preserves upcoming queue entries when playing an album on Core and Desktop, preserves disc/track ordering, and confirms queue mutations cleanly.
2. **Catalog Completeness & Loading (`feat/mobile-catalog-completeness`):**
   - Core protocol `v2` negotiation (`core.hello`, `session.snapshot`, `catalog.page`) with `v1` fallback, sequential validated continuation pages (up to 1,000 pages, matching revision, non-empty/non-cyclic cursors, foreground/scope cancellation), and preserving the complete `v2` projection across `v1` command responses (`pwa/src/services/coreRemoteClient.ts`).
   - Exposes Core's first confirmed catalog page during loading and blocks album-wide playback/queue actions until loading finishes (`pwa/src/hooks/useRemoteSocket.ts`, `pwa/src/App.tsx`).
   - Desktop progressive catalog paging with partial-result visibility, retry preservation on error, engine-switch cancellation, and distinct disconnected/loading/incomplete/empty/no-match states (`pwa/src/hooks/useCatalogData.ts`, `pwa/src/components/Catalog/CatalogView.tsx`).
3. **Navigation, Library, Search, Home & Adaptive Master-Detail (`Phases 7, 9, 10`):**
   - Replaced 2-tab Catalog/Queue navigation with **Home**, **Library**, and **Search** destinations (`pwa/src/components/Navigation/TabBar.tsx`: bottom bar on `< lg`, left navigation rail on `>= lg`) plus an always-accessible **Up Next** button in `TopHeader.tsx` (`QueueView.tsx` overlay with `Done` and `Escape` dismissal).
   - Shared single catalog projection (`useCatalogData.ts`) across Home, Library, and Search with destination state and scroll preservation (`App.tsx`), ensuring zero duplicate catalog fetches and zero unsolicited playback/queue commands on navigation or detail open.
   - Built data-backed `HomeView.tsx` (`Now Playing / Up Next`, `Recently Opened` persisted per profile up to 12 items, `Favorites`, `More from <active artist>`, `Library Highlights`) and `SearchView.tsx` (`All`, `Songs`, `Albums`, `Artists` scopes; Core track search with `Play`, `Play next`, `Add to end`, and `Go to album`).
   - Added `Albums | Artists | Composers | Performers` browse-by pills and `>= lg` inline `AlbumDetailPane` master-detail layout (`CatalogView.tsx`, `AlbumModal.tsx`) plus `Disc N` multi-disc headings (`DbTrack.discNumber` mapped from Core).
4. **Player, Security Labels & Accessibility (`Phases 8, 9`):**
   - Fixed TLS/HTTP badge derivation in `DiagnosticsSheet.tsx` so `http://` profiles always show `Local HTTP` (never `Pinned TLS`), and added dialog ARIA + `Escape` dismissal.
   - Added `aria-label="Playback position"`, `aria-valuetext`, `Escape` dismissal, and short-landscape (`max-height: 540px`) 2-column layout in `NowPlayingView.tsx`.
   - Added `role="dialog"`, `aria-modal="true"`, `Escape` dismissal, and `>= 44px` touch targets across detail/modal controls.

## Audiophile Compliance (Tier 2 — PWA UI Only)

- **Zero backend Rust / audio-thread / SQLite / WebSocket heartbeat changes:** All changes live in `pwa/src/`, `src-tauri/src/remote/dist/`, `tests/e2e/core-and-pwa.spec.ts`, and reports.
- **No new polling or continuous decorative animations:** `HomeView`, `SearchView`, and `CatalogView` share one `useCatalogData` projection; `NowPlayingView` preserves visibility-gated 1 Hz progress updates.
- **No unsolicited transport commands:** Verified by `pwa/src/App.test.tsx` across tab switches, searches, and album detail opens.

## Automated Verification Results

| Check | Command | Result |
|---|---|---|
| PWA TypeScript + Vite Build | `npm run --prefix pwa build` | **Passed** (`338ms`; synced `src-tauri/src/remote/dist/`) |
| PWA & Core Controller Unit/UI Suite | `npx vitest run pwa/src src/test/testPwaCoreController.test.ts src/test/testPwaServerProfiles.test.ts` | **Passed** (`13` test files, `52` tests in `3.19s`) |
| PWA Static Lint | `npx oxlint pwa/src` | **Passed** (`0` errors, `16` pre-existing/hook warnings across `37` files) |
| Playwright Core + PWA E2E | `npm run test:e2e:core` | **Blocked / Unverified in environment** (`Error: Python 3 is required to seed the E2E SQLite catalog fixture` at `tests/e2e/fixtures/cadenceHarness.ts:244`) |

## Remaining Manual / Hardware Verification Items

- Playwright Cross-Platform E2E (`npm run test:e2e:core`) on a host with Python 3 installed.
- Physical Android APK release build (`build-release.ps1` / `cap:sync`) and live pairing/QR/camera recovery checks on Android/iOS devices.
- Physical tablet (`>= 1024px`) master-detail split view, compact short-landscape player, VoiceOver / TalkBack focus traversal, and live Desktop + Core PCM/DSD hardware playback.
