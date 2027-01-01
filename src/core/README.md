# core

## Overview
Foundational domain models, Core Engine control-plane protocol contracts (v1/v2), relational catalog graph, typed audio endpoint routing, curation draft/commit/decision safety models, UPnP delivery telemetry schemas, two-phase transaction engine, sidecar serialization, and pure helper modules.

## Interface
- **Primary read modules**:
  - `types.ts`: Core entity contracts (`CreditRole`, `Person`, `Credit`, `ArtistSummary`, `ArtistCreditItem`, `ArtistDetail`, `Movement`, `Work`, `AudioFormat`, `Recording`, `ArtworkMeta`, and re-exported endpoint types `AudioEndpoint`, `AudioEndpointInfo`, `EndpointTransport`, `SignalPathMode`).
  - `coreProtocol.ts`: Control-plane v1/v2 protocol constants (`CORE_PROTOCOL_VERSION`, `CORE_PROTOCOL_VERSION_V2`, `CORE_PROTOCOL_V2_REVISION`, `CORE_SUPPORTED_PROTOCOL_VERSIONS`, `CORE_MAX_MESSAGE_BYTES`, `CORE_MAX_QUEUE_ENTRIES`, `CORE_MAX_PAGE_TRACKS`, `CORE_REQUIRED_CAPABILITIES`) and contracts (`CoreDescriptor`, `CoreTrackArtistCredit`, `CoreCatalogTrack`, `EngineFsEntry`, `EngineFsBrowseResult`, `EngineFolderRecord`, `EngineScanStatus`, `EngineScanError`, `EnginePlaylistSummary`, `EnginePlaylistDetail`, `EngineCurateDraftSummary`, `EngineEventRecord`, `CoreCatalogPage`, `CoreQueueEntry`, `PlaybackOwner`, `ExternalPlaybackInfo`, `CoreSnapshot`).
  - `graphEngine.ts`: `RelationalGraphEngine`, `LibraryStats`, `FacetFilterState` — in-memory relational index across tracks, releases, works, recordings, persons, storage mounts, and audit issues (seeded from `mockCatalog`).
  - `transactionEngine.ts`: `TransactionEngine`, `CommitStepProgress`, `DetailedCommitProgress` — preflight checks (`runPreflightChecks` for playback idle, 30s cooldown, read-only/offline mounts), backup manifests, and transaction history.
  - `endpointRouting.ts`: Typed endpoint model (`AudioEndpoint`, `AudioEndpointInfo`, `EndpointTransport`, `SignalPathMode`, `SignalPathDescription`, `UpnpDeviceInfo`, `StreamInfoSummary`, `EndpointPlaybackStatusLike`, `SYSTEM_DEFAULT_ENDPOINT`, `SELECTED_ENDPOINT_STORAGE_KEY`, `LEGACY_ACTIVE_DEVICE_STORAGE_KEY`, `normalizeBackendEndpoint`).
  - `buildInfo.ts`: Build & catalog health contracts (`CoreBuildInfo`, `CatalogDegradationCause`, `CatalogHealth`, `EngineCompatibilityWarning`, `describeCatalogDegradation`).
  - `audioPropertyFilters.ts`: `AudioPropertySelection`, `matchesAudioProperties` (PCM/DSD/bit-depth/sample-rate filtering).
  - `curateCommit.ts`: `CurateValueChange`, `CurateCommitRow`, `CurateReviewState`, `getCurateChange`, `curateReviewKeys`, `reconcileCurateReviewState`.
  - `curateDecisionSafety.ts`: `SparseDecisionAlbumInput`, `buildSparseDecisionChanges` (emits strictly sparse explicit user-overridden patches).
  - `curateDraft.ts`: `CurateDraft`, `CurateDraftTrack`, `CurateTrackField` (versioned draft selection schema).
  - `engineSession.ts`: `EngineContext`, `EngineActivity`, `EngineSession`, `EngineSwitchResult`, `createEngineSession` (pure optional-Core switching state machine).
  - `pendingPlayState.ts`: `PendingPlayTarget`, `PENDING_SPINNER_DELAY_MS` (150ms), `PENDING_SLOW_STORAGE_MS` (5000ms), `isDuplicatePendingPlay`, `formatTrackSizeLabel`.
  - `scanStatus.ts`: `formatEngineScanSummary`.
  - `upnpDelivery.ts`: `DeliveryBin`, `DeliveryCapture`, `DeliverySnapshot` (sender-side observations only).
  - `sidecarManager.ts`: `SidecarPayload`, `SidecarManager.getSidecarPath`.
  - `diagnostics.ts`: `CaptureMode`, `DiagCategory`, `DebugLogState`, `SupportWebhookConfig`.
- **Additional production modules in this directory**: `curatePriorities.ts`, `curateQueue.ts`, `curateQueueState.ts`, `curateWorkflow.ts`, `genreFacet.ts`, `genreTree.ts`, `libraryProjection.ts`, `mockCatalog.ts`, `remoteCurate.ts`, `scopeUtils.ts`, `searchIntentClassifier.ts`, `snapshotImport.ts`, `storagePersistence.ts`, `taxonomyUtils.ts`, `templateEngine.ts`, `trackWindow.ts`.

## Invariants
- `buildSparseDecisionChanges` emits only explicitly user-overridden fields so automatic overlays, origins, and locks for untouched fields are preserved by the Engine.
- `runPreflightChecks` blocks disk tag writes whenever playback is active, the 30-second cooldown has not elapsed, or target mounts are read-only/offline.
- `curateReviewKeys` keys review state by both `releaseId` and sorted normalized `filePath` lists so reviews survive rescans that regenerate IDs.
- `engineSession.ts` stays pure: pairing/discovery never auto-activates an Engine, and completion never auto-starts playback.
- `upnpDelivery.ts` models sender-side observations only, never NIC departure timing or renderer buffers.
- `CORE_MAX_MESSAGE_BYTES` (1 MiB), `CORE_MAX_QUEUE_ENTRIES` (4096), and `CORE_MAX_PAGE_TRACKS` (200) bound control-plane protocol messages.

## Side Effects
- `graphEngine` mutates its in-memory `Map` indices and pulls normalization rules from `services/normalizationService`.
- `transactionEngine` reads mount lock/online state from `graphEngine`, delegates commit/padding checks to `types/commit` and `services/tauriBridge`, and falls back to `fetch('/api/commit-tags', ...)` in browser mode.
- `curatePriorities.ts`, `curateQueueState.ts`, and `libraryProjection.ts` read/write `localStorage`; `storagePersistence.ts` uses `window.indexedDB`; `diagnostics.ts` delegates batch flushing to an injected `FrontendDebugBatchSender` with a `flushTimer`. Most remaining modules are pure data models, parsers, and formatters.

## Verification
- Run: `npm test`
