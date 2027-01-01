# services

## Overview
Business logic, Tauri v2 desktop IPC bridge, remote/standalone Core Engine HTTP/RPC client and transport controller, external metadata/fingerprint API integrations, AI agent dispatching, artwork analysis/caching, SQLite persistence, and recommendation engine helpers.

## Interface
- **Primary transport & IPC entry points**:
  - `tauriBridge.ts`: Desktop IPC bridge (`@tauri-apps/api/core`, `@tauri-apps/plugin-dialog`) with browser fallbacks; exports `AudioStreamTelemetry`, `UpnpDevice`, `StreamBufferInfo`, `PlaybackStatePayload`, `StorageAccessibilityReport`, `SupportScenarioInfo`, `DatabaseLineageEntry`, and re-exported endpoint/diagnostic types.
  - `engineClient.ts`: Core Engine RPC client interface (`EngineClient`), `EngineRpcTarget`, `EngineClientProfile`, `EnginePostFn`, `EngineArtworkFetchFn`, `EngineArtworkFetchResult`, `RendererPacingValues`, `RendererPacingSettings`, `EnrichmentStep`, `FieldWindow`, `FieldCounts`, `EnrichmentFlow`.
  - `coreControllerTransport.ts`: Core discovery, probing, staging, activation, and switching state contracts (`SavedCoreProfile`, `CoreHealthMetadata`, `DiscoveredCoreNode`, `StagedCoreCandidate`, `CoreSwitchPrompt`, `CoreControllerState`).
  - `artworkChangeSync.ts`: Finite event-driven artwork cache catch-up (`ArtworkChange`, `ArtworkChangePage`, `ArtworkSyncCursor`, `DesktopArtworkEntry`, `DesktopArtworkLookup`, `ArtworkSyncStore`, `synchronizeArtworkChanges`).
- **Agent & curation services**:
  - `agentTypes.ts`: Tool schema types (`AgentToolName`, `RemediationActionType`, `SupportedModalName`, `ToolArgumentMap`).
  - `agentToolRegistry.ts`: `AgentToolDefinition`, `AGENT_TOOL_DEFINITIONS`.
  - `agentActionDispatcher.ts`: `AgentActionCommand`, `AgentPipelineStepResult`, `AgentPipelineResult`, `AgentDispatcherContext`, `AgentActionDispatcher`.
  - `agentPipelineEngine.ts`: `PipelineProgressCallback`, `StagedCheckpoint`, `AgentPipelineEngine` (keeps up to 10 in-memory checkpoints for rollback).
  - `agentSnapshotService.ts`: `CatalogStatistics`, `AgentRecommendation`, `AgentSnapshotService`.
- **Metadata, audio & background services (read)**:
  - `acoustidService.ts`: `AcoustIdResolution`, `AcoustIdService` (idle-gated AcoustID/MusicBrainz lookup using `cadence_acoustid_api_key`).
  - `albumGroupingService.ts`: `GroupedReleaseCard`, `DiscInfo`, `jaroWinklerSimilarity`, `cleanRipNoise`.
  - `ambientCurationService.ts`: `AmbientCurationState`, `AmbientCurationService` (portrait curation telemetry with no backend IPC polling; runs a 1s local cooldown countdown `setInterval`).
  - `appleQuota.ts`: `fetchAppleWithQuota` (429 / 503 `Retry-After` handling with 60s default delay and `AbortSignal` support).
  - `auditService.ts`: `AuditDeduction`, `AuditEvaluationResult`, `AuditService`.
  - `backdropAnalyzer.ts`: `BackdropIssueReason`, `BackdropAnalysis`, `INLAY_SCAN_PATTERNS`, `BackdropAnalyzerService`.
  - `backgroundArtworkService.ts`: `BackgroundArtworkStatus`, `BackgroundArtworkState` (playback-idle-gated background artwork enrichment with 30s cooldown and `pacingDelayMs` defaulting to `500`ms; `setPacingDelayForTesting(ms)` assigns without enforcing a 500ms clamp).
- **Additional production modules in this directory**: `behavioralLearningService.ts`, `chromaprint.ts`, `compilationCanonicalizerService.ts`, `creditInferenceService.ts`, `curateEvidenceService.ts`, `curateSparseSave.ts`, `curationQueueService.ts`, `engineCurateBridge.ts`, `engineOutputs.ts`, `enginePlaylistService.ts`, `engineService.ts`, `engineServiceController.ts`, `enrichmentReview.ts`, `federatedResolvers.ts`, `geminiClient.ts`, `integrityScanner.ts`, `libraryImporter.ts`, `moreLikeThisService.ts`, `normalizationService.ts`, `panoramicBackdropGenerator.ts`, `provenanceCacheService.ts`, `recommendationSettings.ts`, `recommendationSetupService.ts`, `sqliteLibraryService.ts`, `upnpDeliveryCapture.ts`.

## Invariants
- Disk reads, metadata lookups, AcoustID checks, and background artwork enrichment must respect playback-idle guards and post-playback cooldown (`acoustidService`, `backgroundArtworkService`, `ambientCurationService`).
- `fetchAppleWithQuota` aborts wait timers cleanly on `AbortSignal` and refuses HTTP redirects (`redirect: 'error'`).
- `agentPipelineEngine` bounds in-memory checkpoint history to 10 snapshots.
- `synchronizeArtworkChanges` expects the store to apply stale marks and cursor updates atomically in one transaction.

## Side Effects
- Invokes native Tauri IPC commands and file dialogs (`tauriBridge`).
- Performs HTTP/HTTPS requests to Core Engines, AcoustID, Apple Music, MusicBrainz, Gemini, and related providers.
- Reads/writes `localStorage` (e.g., `cadence_acoustid_api_key`), manages timers and event listeners, and updates in-memory `graphEngine` state during background curation/agent actions.

## Verification
- Run: `npm test`
