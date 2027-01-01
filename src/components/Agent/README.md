# Agent

## Overview
Embedded AI Copilot and assistant UI components for Cadence. Surfaces natural-language catalog diagnostics, health metrics, triage quick actions, dry-run batch mutation previews, and checkpointed undo cards inside a slide-out assistant drawer.

## Interface
- `EmbeddedAgentDrawer` (`EmbeddedAgentDrawer.tsx`): Slide-out conversational drawer supporting chat, recommendations, and stats tabs, dynamic scope resolution (`album`, `anomaly`, `filter`, `catalog`), Gemini/local engine selection, and action dispatch via `agentActionDispatcher`.
- `AgentChatMessage` (`EmbeddedAgentDrawer.tsx`): Message contract containing role, text, timestamp, optional `AgentActionCommand`, result, stats snapshot, recommendations, and suggested actions.
- `BatchProposalSheet` (`BatchProposalSheet.tsx`): Pre-flight dry-run modal listing before/after metadata diffs with text filtering before staging sidecars.
- `BatchProposalData`, `BatchProposalDiffRow` (`BatchProposalSheet.tsx`): Typed diff proposal contracts.
- `CatalogPulseCard` (`CatalogPulseCard.tsx`): Reactive 4-column catalog health/metrics summary card with album-scoped or catalog-wide quick actions.
- `MicroDiffCard`, `MutationDiffPreview` (`MicroDiffCard.tsx`): Inline diff preview card for executed commands with one-click checkpoint rollback and link to the Two-Phase Commit modal.
- `MarkdownText` (`MarkdownText.tsx`): Lightweight Markdown renderer supporting headings, lists, inline code, bold, italic, and audio-format metric highlights.

## Invariants
- Mutating Copilot proposals route through `BatchProposalSheet` / staged sidecars and the Two-Phase Commit flow rather than directly mutating track arrays in place.
- `MarkdownText` escapes `&`, `<`, and `>` before emitting inline HTML tags via `dangerouslySetInnerHTML`.
- `MicroDiffCard` only offers checkpoint rollback and commit review controls for mutating commands that succeeded and have not already been undone.
- `BatchProposalSheet` dismisses on `Escape` when open.

## Side Effects
- Executes commands via `agentActionDispatcher`, `agentPipelineEngine` (checkpoint restore / undo), and `resolveGemini` (`services/geminiClient`).
- Registers/cleans up `window` `keydown` listeners (`BatchProposalSheet`), manages a 100ms pacing countdown timer while `isLoading` is true (`EmbeddedAgentDrawer`), and scrolls the message stream into view.

## Verification
- Run: `npm test`
