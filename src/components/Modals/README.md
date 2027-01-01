# Modals

## Overview
Modal dialogs and full settings/review sheets covering Two-Phase Commit tag writing, batch metadata diffing, path templating, Engine pairing/switching, storage and SMB network-share management, playlist lifecycle, mobile remote QR pairing, recommendations, quarantine logs, and sidecar exports.

## Interface
- **Commit & Safety**: `TwoPhaseCommitModal` (`TwoPhaseCommitModal.tsx`), `SidecarExportModal` (`SidecarExportModal.tsx`), `QuarantineLogModal` (`QuarantineLogModal.tsx`).
- **Batch Curation & Rules**: `BatchDiffTracksModal`, `BatchDiffTracksModalProps` (`BatchDiffTracksModal.tsx`), `BatchAiTracksModal`, `BatchAiTracksModalProps` (`BatchAiTracksModal.tsx`, wrapper forwarding to `BatchDiffTracksModal`), `BatchRuleModal` (`BatchRuleModal.tsx`), `CompilationProvenanceModal`, `CompilationProvenanceModalProps`, `AppliedTrackDetail` (`CompilationProvenanceModal.tsx`), `NormalizationRulesModal` (`NormalizationRulesModal.tsx`).
- **Settings & Engine**: `CadenceSettingsModal`, `CadenceSettingsTab` (`CadenceSettingsModal.tsx`), `PlaybackEnginePanel` (`PlaybackEnginePanel.tsx`), `EngineSwitchPromptModal` (`EngineSwitchPromptModal.tsx`), `MobileRemoteModal` (`MobileRemoteModal.tsx`), `EnrichmentStatusPage`, `QueueMap` (`EnrichmentStatusPage.tsx`).
- **Storage & Library Import**: `StorageManagerModal`, `findRootEnrichmentProgress`, `humanizeScanError`, `RootScanState`, `getRootScanState`, `formatRootEnrichmentHeadline`, `formatEnrichmentStateLabel` (`StorageManagerModal.tsx`), `StorageFolderRow`, `StorageFolderRowProps`, `formatRelativeScanTime` (`StorageFolderRow.tsx`), `AddMusicFolderModal`, `AddMusicFolderModalProps` (`AddMusicFolderModal.tsx`), `NetworkConnectionsModal`, `NetworkConnectionsModalProps`, `findDependentFoldersForShare` (`NetworkConnectionsModal.tsx`), `ImportLibraryModal` (`ImportLibraryModal.tsx`).
- **Playlists**: `CreatePlaylistModal` (`CreatePlaylistModal.tsx`), `EditPlaylistModal` (`EditPlaylistModal.tsx`), `AddTracksToPlaylistModal` (`AddTracksToPlaylistModal.tsx`).
- **Recommendations & Voice**: `AskMusicModal`, `RecTrack`, `VoiceAction`, `ConfidenceTier`, `ResolutionMode`, `PreviewResponse`, `shouldAutoExecutePreview` (`AskMusicModal.tsx`), `LocalRecommendationManager`, `LocalRecommendationManagerProps` (`LocalRecommendationManager.tsx`).

## Invariants
- Physical audio tag writes route through `TwoPhaseCommitModal` and `transactionEngine` rather than mutating files directly.
- `CadenceSettingsModal` and `EngineSwitchPromptModal` use native `<dialog>` top-layer semantics (`showModal()` / `close()`).
- `BatchAiTracksModal` is strictly a backward-compatibility wrapper delegating to `BatchDiffTracksModal`.
- `MobileRemoteModal` avoids generating unusable loopback pairing URLs unless `activeEngineHealth.advertisedIp` supplies a non-loopback address.
- `QuarantineLogModal` skips native `showItemInFolder` when `!tauriBridge.hasLocalEngine()`.

## Side Effects
- Reads/writes Engine storage folders, SMB shares, playlists, enrichment controls, and renderer pacing settings via `EngineClient` / `EngineControllerContext` / `enginePlaylistService`.
- Invokes `tauriBridge`, `@tauri-apps/api/core` (`CadenceSettingsModal`), `recommendationSettings`, `recommendationSetupService`, `federatedResolversService`, `compilationCanonicalizerService`, `normalizationService`, `templateEngine`, `sidecarManager`, `qrcode` canvas rendering, and `navigator.clipboard`.

## Verification
- Run: `npm test`
