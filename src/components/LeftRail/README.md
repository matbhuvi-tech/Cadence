# LeftRail

## Overview
Primary left navigation sidebar and catalog filtering components, housing library/workbench mode navigation, faceted metadata filters, health triage queues, storage mount monitors, and the ambient background curation status capsule.

## Interface
- `LeftRail` (`LeftRail.tsx`): Vertical navigation rail rendering mode/view switches, playlists, storage controls, faceted filter triggers, ambient curation capsule, and an optional memoized `LeftRailArtworkCard` preview dock.
- `FacetedFilters`, `FacetSelections` (`FacetedFilters.tsx`): Collapsible multi-facet filter controls (era, composer, language, format, genre, ensemble, mastering) backed by `core/taxonomyUtils` and `config/features`.
- `HealthTriageQueue` (`HealthTriageQueue.tsx`): Displays catalog `AuditIssue` entries, computed health score pill with expandable deduction breakdown, re-scan trigger, and remediation buttons.
- `StorageMounts` (`StorageMounts.tsx`): Lists connected `StorageMount` drives (with read-only toggle and capacity formatting) and aggregated folder-root stats (`albumCount`, `trackCount`, `formats`, `untaggedCount`, `uncommittedCount`).
- `AmbientCurationCapsule` (`AmbientCurationCapsule.tsx`): Compact status LED capsule and portaled telemetry popover subscribing to `ambientCurationService`, hidden automatically when complete after a 5-second grace period.

## Invariants
- Filter and folder selections apply non-destructively to the active view without mutating underlying database records.
- `LeftRailArtworkCard` blocks remote Core Engine artwork fetches while `isCoreActive && Boolean(pendingPlay)` to avoid contending with active track admission.
- `AmbientCurationCapsule` renders `null` when `state === 'complete'` after the 5s grace window unless the popover is open.

## Side Effects
- Invokes parent navigation, filter, triage remediation, read-only toggle, and modal callbacks.
- Subscribes to `ambientCurationService` (`AmbientCurationCapsule`), registers/removes `resize`, `scroll`, and `mousedown` listeners while its portaled popover is open, and uses a 600ms spin timer (`HealthTriageQueue`).

## Verification
- Run: `npm test`
