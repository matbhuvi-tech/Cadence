# src

## Overview
Root of Cadence's React and TypeScript frontend application. Mounts the React tree inside `StrictMode` and `ErrorBoundary`, initializes `AudioPlayerProvider` and `EngineControllerProvider`, orchestrates top-level workspace modes (Library, Curate, Maintain), keyboard shortcuts, modals, and the persistent playback transport bar.

## Interface
- `main.tsx`: Entry point locating `#root`, importing `./index.css`, mounting `<StrictMode><ErrorBoundary><App /></ErrorBoundary></StrictMode>`, and rendering a styled startup-failure fallback on uncaught mount exceptions.
- `App.tsx`: Exports `AppContent` (wrapping `AppContentView` in `EngineControllerProvider`), named `export function App()`, and the default `App` root component coordinating catalog state, view modes, Core Engine synchronization, playback/queue controls, curation commit row projection (`areCurateCommitRowsEqual`), recommendations, tutorial hooks, and modal dialogs.
- `App.css`, `index.css`: Application and global stylesheet definitions.

## Subdirectories
- [components](./components/README.md): UI component packages (`Agent`, `AudioPlayer`, `CenterStage`, `CommandBar`, `common`, `Curate`, `Engine`, `LeftRail`, `Maintain`, `Modals`, `Queue`, `RightPanel`, `Tutorial`) plus `ErrorBoundary` and `GeminiSetupScreen`.
- [config](./config/README.md): Immutable client-side feature flags (`FEATURES`).
- [context](./context/README.md): `AudioPlayerContext` and `EngineControllerContext` React providers.
- [core](./core/README.md): Domain models, Core Engine v1/v2 control-plane contracts, relational graph, transaction engine, endpoint routing, curation safety, and pure helpers.
- [hooks](./hooks/README.md): Custom React hooks for container breakpoints, idle-gated health audits, Core playback clock interpolation, curation traces, voice capture, maintenance worker status, recommendation pairing, and staged changes.
- [services](./services/README.md): Tauri IPC bridge (`tauriBridge`), Core Engine RPC client/transport, external metadata/fingerprint resolvers, agent dispatcher, artwork services, and SQLite/importer layers.
- [tutorial](./tutorial/README.md): Ordered onboarding walkthrough steps (`TUTORIAL_STEPS`) and headless agent protocol definitions.
- [types](./types/README.md): Two-Phase Commit contracts and container header padding analysis (`analyzeHeaderPadding`).
- [utils](./utils/README.md): Engine/SMB display path formatting helpers (`enginePathDisplay.ts`).
- Non-code asset directory: `assets/` (`cadence-logo.svg`, `hero.png`, `react.svg`, `vite.svg`).

## Invariants
- State mutations crossing subsystem boundaries route through domain services or context providers rather than mutating unrelated component state directly.
- Audio playback purity rules are honored across the UI: high-frequency progress ticks stay isolated (`useAudioProgress` / `useCorePlaybackClock`), and background metadata/maintenance/audit work suspends during active/paused playback and post-playback cooldown.
- Metadata writes preserve non-destructive preview and Two-Phase Commit verification before modifying audio files on disk.
- Root mounting always wraps `<App />` in `<ErrorBoundary>` (`main.tsx`).

## Side Effects
- Renders into the browser/WebView2 DOM (`document.getElementById('root')`), subscribes to Tauri and Core Engine event streams, invokes native IPC commands via `tauriBridge` / `@tauri-apps/api/core`, and persists UI/connection preferences through `storagePersistence` and context providers.

## Verification
- Run: `npm test`
- Full frontend verification: `npm run lint && npm run build && npm run typecheck:tests`
