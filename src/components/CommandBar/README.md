# CommandBar

## Overview
Global omnibar navigation, background task telemetry pills, commit-queue inspection drawer, and support diagnostics UI components.

## Interface
- `OmniCommandBar`, `OmniCommandBarProps`, `CommandItem` (`OmniCommandBar.tsx`): Keyboard-driven search and action dialog with 25ms debounced input backed by `core/searchIntentClassifier` and `graphEngine`, supporting entity search, facet filtering, inline play/inspect/enrich triggers, and Copilot handoff.
- `ActivityPill` (`ActivityPill.tsx`): Compact status pill summarizing active library scan telemetry and background artwork maintenance progress.
- `ActivityCenterPopover` (`ActivityCenterPopover.tsx`): Floating popover showing library scan controls, maintenance worker stats, background artwork state, Gemini quota telemetry, debug log state, and the embedded `DebugDiagnosticsPanel`.
- `CommitStatusPill`, `deriveExternalEngineCommitTelemetry`, `buildCommitQueueDrawerModel`, `CommitQueueDrawerModel` (`CommitStatusPill.tsx`): Live Two-Phase Commit queue pill deriving telemetry either from local Tauri state or external Core Engine `CurateCommitRow[]`.
- `CommitQueueDrawer`, `CommitQueueTrackIdentity`, `CommitQueueRecentAlbum`, `CommitQueueDrawerModel`, `buildCommitQueueDrawerModel` (`CommitQueueDrawer.tsx`): Detailed queue drawer grouping active and recently completed/failed tag writes by album.
- `DebugDiagnosticsPanel` (`DebugDiagnosticsPanel.tsx`): Diagnostic log capture controls, scenario selector, support bundle generator, and webhook submission panel backed by `tauriBridge` and `EngineControllerContext`.

## Invariants
- `OmniCommandBar` mounts `OmniCommandBarDialog` only when `props.isOpen` is true and applies a 25ms debounce before classifying queries.
- `CommitStatusPill` switches to `deriveExternalEngineCommitTelemetry` when `isExternalEngine` is true or `!tauriBridge.hasLocalEngine()`.
- `ActivityPill` returns `null` when idle with no scan completion/skipped files and no active maintenance work.
- `ActivityCenterPopover` dismisses on `Escape` or outside `mousedown` (ignoring clicks inside the Activity Center trigger).

## Side Effects
- Subscribes to `backgroundArtworkService`, `tauriBridge.subscribeDebugLogState`, and `subscribeGeminiQuota` only while `ActivityCenterPopover` is open.
- Registers/removes `window` `keydown` / `mousedown` listeners and manages short debounce/listener-delay timers (`OmniCommandBar`, `ActivityCenterPopover`).
- Invokes `AudioPlayerContext.playTrack` for entity play actions and `tauriBridge` support/diagnostic commands.

## Verification
- Run: `npm test`
