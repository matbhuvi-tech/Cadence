# src

## Overview
Application source root for the Cadence Remote PWA. Composes the root `App` shell, React entry point (`main.tsx`), voice/natural-language music request experience (`MusicRequest.tsx`), and guided voice benchmark runner (`GuidedVoiceTest.tsx`) on top of modular components, hooks, platform bridge, services, and shared types.

## Subdirectories & Boundaries
- [`./components/README.md`](./components/README.md): UI views (`Catalog`, `Connection`, `Home`, `Navigation`, `NowPlaying`, `Queue`, `Search`).
- [`./hooks/README.md`](./hooks/README.md): State orchestration, WebSocket/Core RPC sync, catalog paging, MediaSession, recommendation pairing, and hold-to-talk voice capture.
- [`./platform/README.md`](./platform/README.md): Capacitor native Android bridge (`cadenceBridge.ts`) and browser fallbacks.
- [`./services/README.md`](./services/README.md): REST/Core clients, profile persistence, artwork versioning, cached mixes, recommendation settings, and mobile diagnostics.
- [`./types/README.md`](./types/README.md): Shared TypeScript protocol, playback, catalog, and diagnostics contracts.
- Non-code asset directory: `styles/` (`styles/globals.css`, imported by `main.tsx`).

## Interface
- `main.tsx`: Mounts `<App />` in `React.StrictMode` (or standalone `<MusicRequest />` when `import.meta.env.MODE === 'voice-test'`).
- `App` (`App.tsx`): Root component orchestrating navigation (`home` and `library`; selecting `search` switches to `library` and focuses `#remote-library-search`), overlays (Now Playing, Queue, More Like This, Diagnostics, Library Folders, Pairing/Switch, Saved Mixes, `AlbumModal`, `showLeaveCorePrompt`, `deviceUnavailableEvent`), Core catalog projection (`projectCoreCatalogToReleases`), recommendation availability, and toast notifications.
- `MusicRequest` / `SavedMixesPanel` / `shouldAutoExecutePreview` / `VoiceAction` / `ConfidenceTier` / `ResolutionMode` / `RecTrack` / `Preview` (`MusicRequest.tsx`): Voice and natural-language music search/curation overlay communicating with the paired recommendation service and managing saved mixes.
- `GuidedVoiceTest` (`GuidedVoiceTest.tsx`): Prompt-by-prompt voice recording and benchmarking harness (`personal`, `films`, `original` suites) saving takes and scoring recognition against the voice-test server.

## Invariants
- `shouldAutoExecutePreview` returns `false` when `action === 'find'`, `choose_one` is true, `confidence_tier !== 'high'`, or `results` is empty.
- When `recAvailability.paired` becomes false, `App` automatically clears any active `moreLikeThisSeed` overlay.
- `GuidedVoiceTest` aborts active fetch/score requests on exit/suite change and revokes created audio object URLs on cleanup.
- `App` maintains refs mirroring modal/overlay states so Android hardware back handling observes current UI state without re-subscribing listeners.

## Side Effects
- Connects to local desktop WebSocket/REST endpoints or Core HTTP RPC via `useRemoteSocket`.
- Captures microphone audio (`MediaRecorder` / `OfflineAudioContext`) and posts audio/text queries to the paired recommendation engine or local voice-test proxy.
- Manages `localStorage`, browser MediaSession / Android native media session, and `CapApp` back-button listeners.

## Verification
- Run: `npm test`
