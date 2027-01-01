# Curate

## Overview
Master-detail Curation Workbench and Unified Curate Cockpit (`⌘2`) combining priority-ordered defect triage, multi-provider metadata reconciliation (local tags, Apple Music, MusicBrainz, Wikimedia, Gemini AI), artwork inspection, Engine auto-enrichment review, evidence tracing, and Two-Phase Commit staging.

## Interface
- `UnifiedCurateCockpit`, `UnifiedCurateCockpitProps`, `AlbumWorkItem`, `SelectedTrackArtistDisplay`, `applyProposalToTrack` (`UnifiedCurateCockpit.tsx`, `journey.css`): Primary cockpit integrating problem prioritization (`core/curatePriorities`), queue dispositions (`core/curateQueue`), sparse decision saves (`services/curateSparseSave`), draft/baseline tracking (`core/curateDraft`), commit preview, and Engine enrichment sync.
- `AlbumReview` (`AlbumReview.tsx`): Focused review surface presenting album/track choices (`Choice`, `Provider`), artwork thumbnails, folder path display, and save/apply/reset controls.
- `albumChoices`, `adopt`, `fields`, `sources`, `Choice`, `Provider` (`albumChoices.ts`): Builds normalized provider comparison rows against effective release/track overlays.
- `AutoEnrichmentPanel` (`AutoEnrichmentPanel.tsx`): Exports `AutoEnrichmentHeaderStrip`, `AutoEnrichmentHeaderStripProps`, `AutoEnrichmentInspectorCard`, `AutoEnrichmentInspectorCardProps`, `extractCachedEnrichmentProposal`, `formatEnrichmentAlbumStatusBadge`, `formatStripStatusBadge`, `formatProviderDisplayName`, `formatArtworkSourcePlainEnglish`, `formatEnrichmentUserAction`, `translateVetoToPlainEnglish`, and `CachedEnrichmentProposal` / `CachedEnrichmentTrackProposal`.
- `CurateFilterBar`, `CurateAlbumSearch`, `buildCurateFilterBarModel` (`CurateFilterBar.tsx`): Priority-tier (`P0`–`P3`) and problem-category filter sidebar.
- `CuratePriorityPopover`, `CuratePrioritySettingsForm`, `updatePrioritySettingsDraft` (`CuratePriorityPopover.tsx`): Editable priority-tier mapping form across problem categories.
- `curateProblemLabels` (`curateProblemLabels.ts`): Exports `tiers`, `labels`, and `categoryIds`.
- `CurateCommitPreviewModal`, `buildCommitPreviewSummary`, `CommitPreviewAlbumInput` (`CurateCommitPreviewModal.tsx`): Native `<dialog>` preview summarizing eligible staged albums/tracks and transport idle/busy state before committing.
- `CurateCommitOutcomes` (`CurateCommitOutcomes.tsx`): Per-track write outcome breakdown comparing catalog, effective confirmed, and draft values.
- `CurationDecisionTraceDrawer`, `humanizeConsensusRule`, `humanizeDecisionExplanation` (`CurationDecisionTraceDrawer.tsx`): Slide-out trace drawer showing Engine automatic match details and historical evidence runs (`listUiCurationEvidence`, `getUiCurationEvidence`).
- `CurateEvidenceAttempt` (`CurateEvidenceAttempt.tsx`): Renders per-provider evidence lookup timing, HTTP status, model used, and returned track candidates.
- `CurateArtworkThumbnail`, `CurateArtworkThumbnailProps` (`CurateArtworkThumbnail.tsx`): Artwork thumbnail using `useResolvedMediaUrl` with resilient fallback reset on `src` changes.
- `SelectedOutputCard` (`SelectedOutputCard.tsx`): Live summary bar (`aria-live="polite"`) of changed album fields and tracks with optional `Accept Suggestions` action.
- `SteerProgressBar` (`SteerProgressBar.tsx`): Compact progress/outcome badge (`matched_applied`, `evaluated_unchanged`, `incomplete`, `paused_playback`, `failed`) with cancel and rationale triggers.
- `CurationWorkbench`, `CurationWorkbenchProps` (`CurationWorkbench.tsx`): Classic master-detail workbench pairing `CurationQueueRail` and `CurationReconciliationStage`.
- `CurationQueueRail`, `CurationQueueRailProps`, `CurationFilter` (`CurationQueueRail.tsx`): 280px left album queue rail (`'all' | 'soundtracks' | 'artwork' | 'staged'`).
- `CurationReconciliationStage`, `CurationReconciliationStageProps` (`CurationReconciliationStage.tsx`): 4-way metadata reconciliation stage with multi-film compilation cluster handling (`isCaseB`) and `CompilationProvenanceModal` integration.

## Invariants
- Staged edits are captured in `CurateDraft` / `saveCurateSelection` / `submitCurateItemsToEngine` (and `Map<string, Partial<Track>>` via `onStageAndNext` in `CurationReconciliationStage.tsx`) and verified via `CurateCommitPreviewModal` / `buildSparseDecisionChanges` before overwriting audio file tags.
- `CurateCommitPreviewModal` blocks committing stale drafts when `lineageChanged || draft.baseline !== currentBaseline`.
- External provider fetches respect playback-idle/cooldown gating and cancel/abort on navigation (`SteerProgressBar`, `CurationReconciliationStage`).
- `CurateArtworkThumbnail` resets `hasError` during render whenever `src` or `effectiveSrc` changes.

## Side Effects
- Reads/writes Engine enrichment state, drafts, and curation evidence via `services/engineCurateBridge`, `services/curateSparseSave`, `services/enrichmentReview`, and `services/engineClient`.
- Invokes `federatedResolversService`, `compilationCanonicalizerService`, `behavioralLearningService`, and `core/curateQueueState` / `core/curatePriorities` persistence helpers.
- Opens native `<dialog>` modals (`CurateCommitPreviewModal.showModal()`).

## Verification
- Run: `npm test`
