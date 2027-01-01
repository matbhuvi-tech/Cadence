# Tutorial

## Overview
Interactive guided onboarding walkthrough modal for Cadence, stepping users through setup, playback engine concepts, Copilot features, and Two-Phase Commit safety with dual human and agent-protocol views.

## Interface
- `GuidedTutorialModal` (`GuidedTutorialModal.tsx`): Spotlight overlay driving `TUTORIAL_STEPS` (`src/tutorial/tutorialSteps.ts`) with step transitions (`TutorialActions`), auto-tour playback, keyboard navigation (`ArrowLeft`, `ArrowRight`, `Escape`, `Space`), markdown/JSON documentation export, and a global `window.__CADENCE_TUTORIAL__` headless agent bridge.

## Invariants
- Runs `step.contextTransition(actions)` before measuring the target DOM element (`step.targetSelector`) after a 120ms settle timeout.
- Cleans up `data-cadence-tutorial-active` and `data-cadence-active-step` body attributes on unmount or close.
- Stops auto-tour playback automatically upon reaching the final step.

## Side Effects
- Attaches `window.__CADENCE_TUTORIAL__` and toggles `document.body` data attributes while active.
- Registers/removes `window` `resize`, `scroll` (capture), and `keydown` listeners while open, manages settle/auto-tour timers, scrolls targets into view, and writes exported markdown docs to `navigator.clipboard`.

## Verification
- Run: `npm test`
