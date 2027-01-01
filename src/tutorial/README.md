# tutorial

## Overview
Step definitions, DOM target selectors, explanatory microcopy, and headless agent protocols driving Cadence's interactive guided walkthrough (`GuidedTutorialModal`).

## Interface
- `TUTORIAL_STEPS` (`tutorialSteps.ts`): Ordered array of `TutorialStep` definitions covering header metrics, left rail navigation/filters/storage, canvas views, right-panel inspector tabs, and modals.
- `TutorialCategory`, `AgentProtocol`, `TutorialActions`, `TutorialStep` (`tutorialSteps.ts`): TypeScript contracts for step categories, interactive selector metadata, UI transition hooks, and walkthrough step definitions.

## Invariants
- `targetSelector` values (`[data-tutorial-id="..."]`, etc.) must stay aligned with stable selectors rendered in the UI components.
- `contextTransition` callbacks only switch views, tabs, selections, or open/close modals and never trigger destructive or disk-mutating actions.

## Side Effects
- None at module load; step `contextTransition` callbacks invoke UI navigation callbacks supplied through `TutorialActions`.

## Verification
- Run: `npm test`
