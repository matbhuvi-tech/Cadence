# components

## Overview
All React UI component packages for the Cadence desktop application, plus root application-shell components (`ErrorBoundary` and `GeminiSetupScreen`).

## Interface
- `ErrorBoundary` (`ErrorBoundary.tsx`): Class-based React error boundary catching uncaught runtime exceptions with reload, expandable diagnostic stack trace, and localStorage reset recovery.
- `GeminiSetupScreen`, `GeminiConfigForm` (`GeminiSetupScreen.tsx`): First-run and settings form for validating, saving, replacing, or removing Windows-encrypted Gemini API keys and model names via Tauri `invoke`.

## Subdirectories
- [Agent](./Agent/README.md): Embedded AI Copilot drawer, catalog pulse metrics, dry-run batch proposal sheet, micro-diff rollback cards, and Markdown renderer.
- [AudioPlayer](./AudioPlayer/README.md): Persistent Now Playing transport dock, typed endpoint device selector, Sanctuary Listening Lounge, "More Like This" panel, and UPnP delivery inspector pill.
- [CenterStage](./CenterStage/README.md): Multi-view catalog canvas, album/artist grids, virtualized track table, variant stacks, classical work/movement view, folder tree, playlist view, focused workbench, and multi-edit modal.
- [CommandBar](./CommandBar/README.md): Global omnibar search/command dialog, background activity pill/popover, commit queue status pill/drawer, and debug diagnostics/support bundle panel.
- [common](./common/README.md): Engine/local artwork image loaders, fallback tiles, hover previews, genre filter tree, atmospheric backdrops, startup splash screen, and concentric-C vector logo.
- [Curate](./Curate/README.md): Unified Curate Cockpit (`⌘2`), album review surface, priority filters, commit preview/outcomes, evidence trace drawer, and classic master-detail curation workbench.
- [Engine](./Engine/README.md): Remote/local Playback Engine connection gate and Engine-side storage folder browser.
- [LeftRail](./LeftRail/README.md): Primary left navigation rail, faceted metadata filters, health triage queue, storage mount monitors, and ambient curation capsule.
- [Maintain](./Maintain/README.md): Library maintenance cockpit coordinating audits, normalization, artwork enrichment status, storage mounts, and pending sidecar changes.
- [Modals](./Modals/README.md): Two-Phase Commit, batch diff/rules/provenance, settings, Playback Engine, storage/SMB share, playlist, mobile QR pairing, recommendation, quarantine, and sidecar export modals.
- [Queue](./Queue/README.md): Playback queue and Engine playlists slide-over drawer with drag-and-drop reordering and transition settings.
- [RightPanel](./RightPanel/README.md): Contextual track/release inspector (credits, federated diff, artwork tray, integrity card) and unified queue/now-playing sidebar.
- [Tutorial](./Tutorial/README.md): Interactive guided onboarding spotlight overlay and `window.__CADENCE_TUTORIAL__` headless bridge.

## Invariants
- Root application trees mount inside `ErrorBoundary` so UI exceptions never crash the entire shell silently.
- `GeminiConfigForm` requires a Tauri desktop runtime (`tauriBridge.isTauri()`) to encrypt/store API keys and refuses to persist keys in plain browser mode.

## Side Effects
- `ErrorBoundary.handleReset` removes `cadence_library_state`, `cadence_view_mode`, and `cadence:active_device` from `localStorage` before reloading the page.
- `GeminiConfigForm` invokes Tauri commands `get_gemini_config`, `save_gemini_api_key`, `save_gemini_model`, and `remove_gemini_api_key`.

## Verification
- Run: `npm test`
