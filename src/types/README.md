# types

## Overview
Specialized TypeScript contracts and pure container-padding analysis for Cadence's Two-Phase Commit tag-writing protocol.

## Interface
- `CommitUnitMetrics`, `PreflightCheckResult`, `HeaderPaddingAnalysis`, `CommitBatchOptions`, `CommitExecutionResult`, `CommitTelemetryPayload`, `CommitQueueSummary`, `NewCommitItemPayload`, `EnqueueBatchPayload` (`commit.ts`): Contracts describing commit batches, preflight safety gates, execution results, queue summaries, and telemetry payloads.
- `analyzeHeaderPadding(track, newArtworkBytes?)` (`commit.ts`): Predicts whether pending tag/artwork growth fits in-place within container padding (`dsf`, `flac`, `m4a`/`alac`, `mp3`) or requires a full rewrite.

## Invariants
- `PreflightCheckResult.canProceed` must remain `false` whenever playback is not idle or the post-playback cooldown has not elapsed.
- `analyzeHeaderPadding` always returns `requiresFullRewrite: false` for `.dsf` files because Sony DSF places ID3v2 metadata at the file tail.

## Side Effects
- None (pure types and deterministic padding estimation function).

## Verification
- Run: `npm test`
