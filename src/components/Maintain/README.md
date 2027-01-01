# Maintain

## Overview
Library maintenance cockpit coordinating catalog health auditing, tag normalization rules, background artwork enrichment status, AcoustID/metadata matching, storage mount management, and pending sidecar review.

## Interface
- `MaintainCockpit` (`MaintainCockpit.tsx`): Full-stage maintenance workbench supporting sub-tabs (`MaintainSubTab`: `'needs_attention' | 'organize_files' | 'metadata_matching' | 'storage_mounts' | 'pending_changes'`).
- `getIssueCanonicalTarget` (`MaintainCockpit.tsx`, re-exported from `core/scopeUtils`): Resolves canonical artist/composer target for an `AuditIssue`.
- `getIssueDetectedValue` (`MaintainCockpit.tsx`): Extracts human-readable detected/variant value from an `AuditIssue` and optional `Track[]`.
- `getIssueProposedAction` (`MaintainCockpit.tsx`): Formats the proposed tag or remediation action string for an `AuditIssue`.
- `getIssueTagBadge` (`MaintainCockpit.tsx`): Returns badge styling/label metadata for an `AuditIssue` tag.

## Invariants
- Bulk fixes triggered from the cockpit stage metadata changes for Two-Phase Commit review rather than overwriting audio files directly.
- Heavy maintenance and background artwork tasks respect playback purity (idle/cooldown gating via `AudioPlayerContext` and `useMaintenanceWorker`).

## Side Effects
- Calls `useMaintenanceWorker`, `useCatalogHealth`, `normalizationService`, `auditService`, `backgroundArtworkService`, and `tauriBridge` maintenance stats/actions.
- Reads playback state from `AudioPlayerContext` and `graphEngine` catalog state.

## Verification
- Run: `npm test`
