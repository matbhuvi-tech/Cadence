# Auto Enrichment and Curate

**Status** Proposed design and phased delivery plan. This document authorizes no runtime or library changes. The baseline comes from source inspection and supplied screenshots. Reproduce the risks in phase 0 before treating them as confirmed runtime defects.

**User goal** Resolve the specific uncertainty that stopped automation, keep unrelated metadata intact and know exactly when a change reaches Listen or a music file.

**Release decision** Ship the complete journey with no Recommendation Engine, Ollama, Gemini credentials, CUDA or model downloads. Optional capabilities may improve the evidence. They have no authority over acceptance, persistence or playback. A configured Playback Engine remains the authority for catalog saves and file jobs.

## 1. Why the handoff matters

The example library shows 899 of 899 albums covered alongside 1,014 missing track artists, 131 artist reviews and zero pending artist lookups. Coverage alone cannot tell a user what remains. The 131 reviews and 1,014 defects use different predicates. Join by track ID before reporting overlap. Likewise, 147 placeholder titles across 23 albums containing 171 tracks represent 147 affected tracks. Show the affected count first.

The examples below are observations from one library, not forecasts. Never add priority totals to estimate distinct albums. An album can appear in several tiers. A valid release year or genre can resolve many missing-track checks without inserting a value in every file. Measure this effect by reevaluating the actual predicates.

| Current path | Observed behavior or risk | Intended change |
|---|---|---|
| [Worker](../../src-tauri/src/core_runtime/enrichment/worker.rs) and [matcher](../../src-tauri/src/core_runtime/enrichment/matcher.rs) | MusicBrainz, Apple, conditional grounded lookup, folder recovery and recording evidence feed field decisions. Approved automatic fields include release title, artist, year, composer, genre and track title and artist. | Preserve vetoes and expose the reason each remaining field stopped. |
| [Priorities](../../src/core/curatePriorities.ts) and [cockpit](../../src/components/Curate/UnifiedCurateCockpit.tsx) | Status filtering rebuilds the rail from all album items. Navigation uses the issue-filtered list. All tracks contribute to the displayed total. | One ordered result for rail, counts, search, keyboard and next. |
| [Inspector](../../src/components/Curate/AutoEnrichmentPanel.tsx) | Album status pills omit failed and no-match routes. Artist review is a summary. Cached suggestions and editor suggestions take different paths. | Link every actionable metric to the exact records and reuse cached evidence. |
| [Track mapping](../../src/services/federatedResolvers.ts) | Provider cells can select title and credit together despite mapping conflicts. | Independent fields and explicit mapping review. |
| [Overlay storage](../../src-tauri/src/core_runtime/enrichment/schema.rs) | Full album save payloads can promote automatic differences to user locks. Keep Original removes automatic changes and locks. Revert can clear user edits across tracks. | Sparse decisions, separate protection and previewed restoration. |
| [Commit status](../../src/components/CommandBar/CommitStatusPill.tsx) | A saved album can coexist with zero engine jobs. Single and batch submission have different UI paths. | Separate ready albums from submitted tracks and share a confirmation path. |

## 2. End-to-end journey

1. **Connect or rescan.** Identify engine, library and writable roots. Explain automatic catalog updates, external provider settings and optional file writes. Offer local-only operation. No AI setup step. A disconnected client can inspect cached details and retain local drafts. Show “Reconnect to save” until the engine acknowledges them.
2. **Discover and match.** After the existing idle gate opens, use the scan baseline, existing overrides, folder evidence and known provider IDs. Reuse valid matches. Prioritize release identity before dependent track work. Show scanning, waiting for playback, pending, reviewed and failed separately. A coverage percentage always names its denominator.
3. **Apply verified fields.** The engine applies eligible automatic overlays, records sources and leaves user-protected fields alone. Listen sees effective values. Original files stay untouched. Show recent automatic changes with Inspect, Correct and Undo. A successful album match can still produce several open track decisions.
4. **Hand off exceptions.** From storage status, enrichment overview, an album in Listen or Curate, open a scoped queue with its reason and prior evidence. Opening a case never requires repeating a lookup. Preserve the originating scope for Back. A library defect without an enrichment attempt remains visible as “Not evaluated”.
5. **Review.** Open the first affected field, show current and proposed values, evidence and the specific uncertainty. Accept, edit, reject, skip, mark intentional or investigate. Retain choices when expanding the full editor, refreshing evidence or moving between albums.
6. **Save & Next.** Show a sticky summary of selected fields and affected tracks. Persist only explicit decisions, refresh the effective catalog, reevaluate dependent issues and advance after acknowledgment. Display “Saved to Cadence · Files unchanged” with Undo. A failed save leaves focus and selections intact. An empty selection offers Skip.
7. **Finish or resume.** Show resolved, skipped, protected and outstanding counts with Resume skipped, Review saved changes and Return to library. Restore queue, search, focus and drafts per engine and library after restart. A removed release opens the next valid item with an explanation.
8. **Optionally update files.** Review eligible changes, inspect per-file differences, confirm once, track progress and retry failed items. Catalog-only users can finish at step 7. Subsequent scans reconcile confirmed writes with the original decision history.

### Worked review · 7G Rainbow Colony

The user selects **P0 → Placeholder track titles → 7G Rainbow Colony**. Show track 02 immediately. The screenshot supplies the following evidence.

| Current title | Filename | Apple candidate | Existing performer |
|---|---|---|---|
| Track 2 | 02 Kanaa Kaanum.m4a | Kanaa Kaanum Kaalangal | Harish Raghavendra |

The album score of 89% describes release similarity. The provider track count differs and another candidate has an extended version. Show both possibilities, available durations, positions and filename agreement. Never invent missing durations. Ask the reviewer to confirm the recording if the mapping is ambiguous. Allow a direct manual title edit even if no provider can be reached.

**Accept title → Save & Next** changes only track 02 title. Preserve the current performer, other nine tracks, album artwork, genre, automatic origins and locks. Show the new title in Listen, remove the resolved occurrence and offer Undo. If verification is insufficient, Skip retains the issue. A later artist review can compare provider credits independently.

## 3. Workspace and interaction contract

Keep the three panes. The left pane answers “What needs attention?”, the middle “Which album?”, and the right “What decision is needed?”. On narrow windows collapse navigation first, preserve the active issue in a breadcrumb and keep save controls visible. Support keyboard focus, screen-reader counts and text labels alongside color. Avoid motion and repeated focus changes during refresh.

| Surface | Primary content | Secondary content |
|---|---|---|
| Overview | Review suggestions, conflicts, no match, failures, pending and protected counts | Coverage by release, performer, portrait and artwork, history and diagnostics |
| Queue | Priority, issue, status, search, affected track counts, short reason, stable progress | All tracks, source paths and provider details |
| Quick Review | One affected field per row, previous value, candidate, reason, independent checkboxes | Other issues, unchanged fields and full tracklist |
| Investigate | Candidate editions, mapping, evidence dates, conflicting credits, retry or manual entry | Query steering, supported provider links and one decision history drawer |
| Full Editor | Album, artwork, track and compilation editing with one shared draft | Full source matrix with only available sources, an option to reveal empty sources and failure details |
| File updates | Ready albums, queued tracks, writing, verified, blocked and failed | Per-job history, dry-run details and retry |

**One queue.** Apply engine/library/root scope, priority, issue, enrichment disposition, then search. Union selections within a facet and intersect across facets at the affected record. A track with a title problem must not qualify because a different track has an artist conflict. Group by stable release ID after filtering. Sort by priority, affected count, normalized album title and ID. Count distinct releases per tier and distinct affected entities per category. Label units. Separate global totals from contextual facets. Reset clears every facet. Empty intersections offer Clear status or Clear filters.

Use the same ordered IDs for click navigation, keyboard shortcuts, search, next and bulk selection. Capture the successor before save and reconcile against refreshed IDs. Retain remaining affected fields in the current album before advancing. Skip moves to the next item for this session. End at a summary instead of wrapping indefinitely. Only explicitly selected IDs enter bulk operations. Reconfirm the selection if scope changes.

**One selection model.** Replace Use Suggestion and Accept Suggestions with Accept field and Accept selected. A provider cell offers independent title and performer actions. Bulk artist selection previews only eligible artist fields. Exclude conflict, protected and manually edited values by default. Refresh can update evidence but cannot replace a draft. Label unchanged values “Unchanged”. Hide unrelated learned-rule prompts, library statistics and provider controls in Quick Review.

| User action | Scope and persistence |
|---|---|
| Edit or accept | Change the draft only. Reset field restores the last saved effective value. |
| Keep current | Reject this candidate for this field and evidence version. Leave an outstanding defect visible. |
| Skip | Defer within this session. No dismissal, lock or change. |
| Mark intentional | Suppress the named issue for this entity and baseline. Restore from Dismissed. |
| Protect or unlock | Explicit field or album scope. Explain affected automation. Unlock keeps the value until a later eligible decision. |
| Retry matching | Refresh the requested evidence when eligible. Preserve manual decisions and explain disabled providers. |
| Restore file values | Preview every removed overlay including manual changes. Confirm scope, retain a reversible catalog snapshot and leave protection as a separate choice. |
| Undo | Apply the inverse catalog decision if the revision still matches. Otherwise reopen comparison. Already written files require a new confirmed file update. |

## 4. Matching and recovery policy

Use a bounded sequence of deterministic normalization, local evidence, configured providers, verified mapping and field adjudication. Preserve source strings alongside normalized search forms. Keep existing thresholds and strict artist safeguards until fixture evidence supports changes. Retry transient failures with bounded backoff and provider limits. Cache negative results by evidence version. Reopen on explicit retry, changed evidence or relevant configuration change. Avoid repeated searches on selection.

| Issue family | Baseline resolution | Stop and hand off when |
|---|---|---|
| Rip suffix, artist used as album title, missing album artist and composer | Strip recognized technical suffixes for search. Compare folder, filenames, tracklist, catalog aliases and release IDs. Use folder recovery for detected polluted clusters. Preserve edition descriptors. | Folder and tags disagree, multiple plausible releases, or roles unclear. |
| Missing release and track year | Distinguish edition year, canonical release year and original recording year. Reevaluate inherited coverage after release correction. | Reissue conflicts with original date or a compilation lacks per-track provenance. Never silently copy a compilation year into original year. |
| Placeholder title | Align stable recording IDs, disc, order, duration and title anchors. Detect offsets, bonus tracks, duplicates and reprises. | Position alone, collisions, conflicting editions or unmatched tracks. Show unmapped local and remote rows. |
| Missing, copied or featured performer | Prefer explicit recording/track credits, recording search and configured fingerprint fallback. Keep performer, composer, lyricist and ensemble roles separate. | Release-only credit, suspicious soundtrack composer, contradictory singers or insufficient identity. Never infer a singer from vocal presence. |
| Album and track genre | Normalize provider values into controlled categories. Use valid album genre for coverage where applicable. Preserve track exceptions and original strings. | Mixed compilations or disputed genre. Separate listening descriptors from conventional file tags. |
| Compilation and multi-soundtrack provenance | Group supported recordings by original film. Preserve compilation identity and per-track original album and year. Allow manual split, merge and assignment without Gemini. | Multiple plausible films or versions. Leave ambiguous tracks unassigned. Preview each cluster independently. |
| Duplicate editions missing a note | Compare catalog number, label, format, year, tracklist and mastering evidence. Offer a factual edition note. | Insufficient distinguishing evidence. Never merge, delete or invent mastering details. |
| Cover and artist portrait | Compare sidecar, folder, embedded and configured provider evidence, including Cover Art Archive and Apple. Match portraits to artist identity independently. | Reused image across unrelated releases, identity mismatch or missing images. Display source, resolution, crop, embedded versus cached status and full-size preview. Allow local choice when idle. |

For artwork, open the visual candidate grid first. Apply to the selected entity only. A duplicate image hash is a diagnostic clue, never permission to propagate artwork. For learned conventions, offer Apply once or Preview rule after repeated explicit corrections. Require scope, exclusions and affected-album preview before enabling. Record rule version, allow disable and reverse attributable changes without overwriting subsequent edits.

## 5. Engine and client contract

The Playback Engine owns evidence, effective metadata, protections, durable decisions and write outcomes. The desktop owns view state and unsaved drafts. The optional Recommendation Engine returns suggestions and consumes confirmed catalog updates. Use the same semantics for embedded desktop and remote headless engines. Keep the existing catalog projection usable by Listen, search and mobile clients.

### Independent state dimensions

| Dimension | Proposed values | Rule |
|---|---|---|
| Quality | clear, open, intentional | Derived from effective metadata and issue-specific dismissals. |
| Evidence | unevaluated, pending, auto-applied, review, conflict, no match, failed | A provider outage is a failure. A completed search without candidates is no match. |
| Decision | untouched, draft, saved, rejected, superseded | A suggestion has no effect on Listen until saved or verified by the automatic path. |
| Protection | none, field, album | A protected field may still have a quality issue. Show it in Protected with an explicit edit path. |
| File work | ineligible, unchanged, ready, queued, writing, verified, blocked, failed | Track separately per target and revision. A queue acknowledgment never implies verification. |

### Proposed review record

Build a projection over existing album state, track state, overlays, detector results, provider traces and drafts. Persist missing decision history and evidence references incrementally. Avoid duplicating the catalog. Use a stable key comprising engine, library, release, entity, field and issue. Deduplicate repeated provider attempts under that key. Include records for unresolved evidence even without a P0–P3 detector and detector-only defects without a provider result.

| Group | Required data |
|---|---|
| Identity | Stable release and optional local track IDs, issue code, priority, affected unit, disc and display position |
| Concurrency | Source signature, catalog revision, evidence revision, request ID and selection generation |
| Values | Raw, effective, selected and proposed values with origin and protection. Distinguish omitted, explicitly cleared and unknown. |
| Evidence | Candidate IDs, provider IDs, mapping method, track-count differences, duration deltas if known, role, reason codes, vetoes, timestamps and source references |
| Decision | Actor, action, old and new value, previous origin and lock, evidence version, rule/model version when used, audit ID and undo reference |
| Persistence | Root capability, eligible file fields, draft revision, job IDs and per-track outcomes |

Proposed operations extend the existing core protocol. Negotiate capability versions before using them. Names below describe responsibilities.

1. **List review items** returns paged IDs, scoped facet counts and a shared snapshot revision. **Get review detail** returns cached field evidence on demand. A late response must match engine, library, release and request generation before display.
2. **Save decisions** accepts a sparse patch, expected revision, source signature and idempotency key. Validate entity membership, lock scope and allowed fields server-side. An omitted field means preserve value, origin, lock and structured credits. Clear is explicit. Preserve existing user precedence and never elevate unrelated automatic values into user locks.
3. **Commit catalog transaction** writes the patch, field history and durable readiness together. Return affected IDs, resulting revision and per-field status. On conflict return the latest values for rebase. On timeout replay the same key. A local draft cleanup failure after success must reconcile against the acknowledgment on restart.
4. **Project changes** into Listen, aliases, recommendation indexes and quality checks for affected entities only. Invalidate dependencies such as release year → missing track year, release genre → missing track genre, and edition identity → sibling edition checks. Never mark an album resolved simply because a button was pressed.
5. **Retry or restore** records a scoped event. Changed raw signatures invalidate stale mappings, dismissals and write previews. Preserve explicit user history for reconciliation. Reject responses from stale provider, inference or prior-library requests.

Example sparse request for the worked case, using illustrative IDs and a proposed wire format.

```json
{
  "engineId": "desktop-1",
  "libraryId": "library-1",
  "releaseId": "release-7g",
  "expectedRevision": 42,
  "sourceSignature": "scan-17",
  "idempotencyKey": "review-42-02-title",
  "changes": [
    {
      "trackId": "local-02",
      "field": "track_title",
      "operation": "set",
      "value": "Kanaa Kaanum Kaalangal",
      "evidenceRef": "candidate-02-v3"
    }
  ]
}
```

### File updates

Use **Review File Updates** for one album or a batch. Show ready albums and affected files separately. Build a dry run from the raw file baseline against explicitly selected saved fields. Exclude inherited display values, model descriptors, untouched automatic overlays and unsupported fields. Show artwork replacement, original album/year serialization, file paths, format support and blocked reasons. DSD and read-only targets stay catalog-only. Evaluate mixed albums per file. No-op diffs create no jobs.

Bind approval to exact track IDs, signatures, revision and diff. Revalidate before submission and execution. A changed file, canceled approval or superseded revision requires another preview. Deduplicate submissions. Persist individual job outcomes, retain blocked or failed entries and retry only eligible failures. Verify changed tags and unchanged audio payload using disposable fixtures. A partial batch never clears outstanding siblings. Reconcile a rescan without erasing protections or resubmitting successful writes.

## 6. Optional local intelligence

Reuse [Ollama intent handling](../../recommendation/llm_intent.py) and [artist alias verification](../../recommendation/build_aliases.py) as precedents. Use a separate enrichment schema and explicit capability discovery. The baseline must run in a clean installation with no model packages, service processes, credentials or GPU. External metadata providers remain independently configurable. With no network use cached data, manual editing, local rules and existing scan evidence. Show unavailable evidence honestly.

| Capability | Permitted contribution | Boundary |
|---|---|---|
| Qwen 2.5 7B | Parse mixed Tamil/English names, propose transliterations and search variants, separate technical suffixes, suggest credit roles, compare candidate editions and explain conflicts | Text only. No direct image validation, invented facts, automatic artist merges or self-certified confidence. |
| MERT | Suggest similar catalog recordings for investigation | Similarity cannot establish identity or edition. |
| CLAP | Rank a controlled set of genre, mood and instrument labels | Keep inferred descriptors in the catalog unless explicitly reviewed for a supported field. |
| Essentia | Vocal/instrumental and passage evidence | Cannot establish singer identity. |
| Whisper | Optional language clues for suitable passages under a separate opt-in | Singing and mixed languages require validation. Exclude from default processing. |
| Gemini | Existing optional grounded investigation and compilation assistance | Separate cloud consent and configuration. Never silently substitute for local inference. |

**Execution policy**

1. Finish baseline matching first. Persist its outcome and expose review immediately. Only unresolved, eligible cases can request assistance. Never wait for model startup to display, save, navigate or commit.
2. Discover capabilities from the configured service on connection or capability change. Respect disablement, absence, version mismatch and memory limits. Do not auto-install or poll for models. A headless engine must not assume its loopback points to the desktop. In the first release, use the desktop's local service for opted-in sessions and leave unattended remote enrichment fully operational without it.
3. Send minimum necessary sanitized metadata, stable opaque IDs and bounded candidates. Treat tags, filenames and provider text as untrusted data. Exclude credentials, full paths, private URLs, raw audio and artwork from text requests. Keep Ollama loopback-only. Never execute returned instructions, arbitrary URLs or database operations.
4. Require structured output with candidate references, proposed search variants, field, supporting evidence IDs, conflicts and an abstain option. Validate types, length, membership, roles and allowed values. Discard fabricated references. Use deterministic decoding where supported. Record prompt, schema and model versions. Cache by sanitized input signature and version. Invalidate on evidence or configuration change.
5. Allow at most one enrichment inference in flight initially. Bound context, elapsed time and retries. On unavailable service, timeout, malformed response, out-of-memory, cancellation or opt-out, discard incomplete work and retain baseline results. Suppress repeated failures until a relevant capability change or explicit retry. Late suggestions never alter accepted work.
6. Route new search terms through existing provider budgets. Require independent evidence and the normal Rust matcher for every automatic decision. Two descriptions derived from the same provider count as one source. Start with shadow evaluation, then review-only suggestions. No model-only factual auto-apply. Display assistance inline with evidence and a reason, without empty model columns.

## 7. [AUDIOPHILE IMPACT ASSESSMENT]

This is a design-only change. **Stop for explicit human approval before implementing or executing any phase that touches the repository's protected invariants.** Record the scoped assessment and test tier for each implementation change. This document does not grant that approval.

| Resource | Required behavior and verification |
|---|---|
| Disk and database | Suspend nonessential work during Playing, Paused, Loading and the full 30 seconds after stopping. Zero enrichment or file-update I/O on library drives in those states. Gate before dispatch and each expensive boundary. Defer scans, fingerprinting, artwork, batch SQL, verification and writes. Preserve pending intent separately. |
| Network and NIC | Use cached review data, bounded provider concurrency, cancellation and event-driven status. No speculative lookups on selection, image bursts or model downloads. Respect the existing active-item debounce and transport guards. Never alter packet pacing. |
| Thread, CPU and GPU | Keep inference, indexing, artwork and database work off streaming and UI-critical paths. Preserve Core 0/1 and streaming-core isolation, existing thread guards and priority. Stop dispatch on transport transitions. Verify actual worker quiescence beyond client cancellation. Disable unattended inference if a backend cannot yield safely. |
| Memory | Bound pages, image decoding, prompt buffers and model residency. Preserve VirtualLock headroom. Avoid playback-time allocations from new background tasks, redundant projections, broad React updates and continuous animation. |

Cached inspection stays available. Show queued or deferred work accurately. A fresh playback event resets cooldown. Resume from durable checkpoints after idle eligibility. Never interrupt a file replacement unsafely. Require an approved safe boundary and transport interlock before enabling writes that could overlap playback.

## 8. Delivery plan and rollback

Each phase is independently reviewable. Deliver phases 0–5 without AI dependencies. Phase 6 depends on measured baseline coverage. Phase 7 can be withheld without losing any manual workflow. Use additive migrations, capability negotiation and per-feature switches. Keep legacy projections readable until compatibility tests pass.

| Phase | Implementation and ownership | Exit criteria and rollback |
|---|---|---|
| 0 · Baseline | QA and engine owners capture sanitized fixtures, detector/attempt overlap, exact raw and effective values, locks, review timings and current failure reproductions. | Reconcile counts by stable ID. Establish model-free reference and playback baseline. Fixture-only rollback. |
| 1 · Review projection | Core protocol, Rust enrichment state and frontend selectors expose paged field reasons and a single queue. Add no-match, failed, pending and track review entry points. | R1–R3 pass across desktop and headless. Disable new read projection to return to legacy views. |
| 2 · Decision safety | Add sparse saves, revision checks, undo history, explicit rejection, protected scope and restore preview. Migrate drafts without inferring approval from existing automatic overlays. | R4–R7 pass. Preserve old drafts until verified. If sparse writes fail, retain drafts and disable new saves rather than submitting a broad replacement. |
| 3 · Focused Curate | Desktop implements Quick Review, Investigate and Full Editor with shared state, independent cells, contextual artwork, compilation and rule review. | R2–R8 pass. Straightforward evidence-backed title correction takes two actions after opening. Keep full editor fallback with the same safe save contract. |
| 4 · Catalog and file lifecycle | Unify single and batch preview, readiness, drift checks, verification and failed-item recovery. | R9–R11 pass. Disable submission independently while preserving catalog saves, existing jobs and history. |
| 5 · Baseline enrichment | Improve deterministic query cleanup, alias lookup, track alignment, release inheritance, explicit performer recovery, artwork and non-Gemini compilation workflows. | R8, R12 and R13 pass without any models. Compare each route with phase 0. Roll back individual routes by version. |
| 6 · Optional Qwen | Recommendation service and engine owners add capability discovery, constrained suggestions, shadow comparison and opt-in review. | R13–R15 pass. Require a measured gain against identical baseline evidence before widening exposure. Disable adapter and invalidate generated suggestions independently. |
| 7 · Optional acoustic evidence | Reuse available descriptors, evaluate controlled labels, add catalog-only enrichment and scoped rule previews. | R12–R16 pass. Drop derived descriptors by version without changing factual credits or files. |
| 8 · Release | Run migration, downgrade, offline, accessibility, full regression and approved hardware checks. Roll out to fixtures, opt-in libraries, then broader availability. | All applicable gates pass. Stop rollout on data loss, incorrect scope, playback regression or model dependency. Preserve audit history on rollback. |

**Compatibility.** Map old album-wide locks without narrowing them. Keep legacy dismissals at their original scope until reviewed. Rebase saved drafts by stable IDs. Quarantine ambiguous drafts and expose recovery. Do not derive per-field approval from a full legacy payload. An older engine can expose existing read capabilities and manual draft editing. Require safe supported persistence before submitting new scoped decisions. Reconnect and downgrade must never replay writes automatically.

## 9. Regression and acceptance plan

Use deterministic provider recordings, synthetic metadata, temporary databases and disposable audio copies. No live collection writes. Run the same user journeys with models physically absent first. Default CI uses fakes for network and inference. A separate opt-in lane checks real local models and hardware. Save before/after database rows, UI assertions, job outcomes and performance traces with redacted identifiers.

| ID | Scenario | Required assertion |
|---|---|---|
| R1 | 23 albums, 171 total tracks, 147 affected titles, overlapping tiers and artist reviews | Correct units, distinct IDs and intersections. A completed album can still have open tracks. |
| R2 | Issue → Review → search → keyboard → save → next → Back → restart | Same visible set and successor throughout. Test empty result, last item, reset, skip and library switching. |
| R3 | No match, partial provider response, rate limit, offline, retry and late response | Correct reason and actionable route. No repeated fetch on open or stale evidence on a different album. |
| R4 | 7G track 02 with mismatched editions and extended version | Confirm mapping or edit manually. Only the title changes. Snapshot all other fields, credits, locks, artwork and raw tags. |
| R5 | Manual edit followed by cached suggestion, bulk adoption, refreshed evidence and navigation | Manual choice survives. No implicit performer edits or protection of automatic values. |
| R6 | Skip, reject, dismiss, protect, unlock, cancel restore, restore, undo | Distinct scopes survive restart. No silent loss of user overlays. Changed evidence invalidates only relevant decisions. |
| R7 | Concurrent clients, duplicate submit, dropped acknowledgment, draft-store failure and source drift | One durable decision, recoverable draft, explicit conflict and no navigation on failed save. |
| R8 | Multi-disc compilation, duplicate editions, same cover across unrelated albums, missing portrait and learned rule preview | Preserve per-track originals, release identity, visual scope and rule exclusions. Full workflow without Gemini. |
| R9 | Save one album, zero jobs, preview single and batch updates, cancel and retry | Same diff path, no write before approval, no jobs for unchanged values, one job per approved target. |
| R10 | Mixed writable PCM, read-only share, DSD, offline root and unsupported fields | Catalog remains usable. Only eligible approved files enter queue. Explain every exclusion. |
| R11 | File drift, partial write failure, crash recovery, verification failure and rescan | Never overwrite changed baseline. Retain failed siblings, verify tags and audio payload, retry without duplicate successful jobs. |
| R12 | Tamil/English aliases, similar artist names, soundtrack composer, singer, original versus reissue, missing genre and year | No incorrect merges or composer substitution. Inheritance clears appropriate checks without mass tag writes. |
| R13 | Clean install, disabled models, Recommendation Engine absent, offline, no GPU and no cloud credentials | Review, manual compilation, save, undo and file review finish. No forced setup, model calls or hidden cloud fallback. |
| R14 | Qwen timeout, invalid JSON, invented ID, malicious filename, stale answer, model removal and memory pressure | Baseline stays available. Reject invalid output and preserve all user choices. |
| R15 | Playback starts during each provider, fingerprint, artwork, inference and job phase. Pause, load, stop, restart at 29 seconds. | No nonessential library I/O or worker contention in protected states. Verify cancellation, full cooldown and single resume. |
| R16 | Keyboard-only operation, screen reader, narrow window, large library, repeated filter changes and remote reconnect | Focus and unsaved draft survive. No inaccessible actions, full-catalog polling or cross-library leakage. |

### Verification lanes

- Extend [priority tests](../../src/test/testCuratePriorities.test.ts), [workflow tests](../../src/test/testUnifiedCurateWorkflow.test.ts), [commit tests](../../src/test/testCurateCommit.test.ts), [native enrichment tests](../../src-tauri/src/core_runtime/enrichment/tests.rs) and [remote Curate tests](../../src-tauri/tests/core_remote_curate_test.rs). Add service contract tests for sparse patch omission, stale evidence and optional inference.
- Use the [Curate QA Agent design](CURATE_DATA_FIDELITY_AND_MULTIMODAL_QA_AGENT.md) for scripted desktop journeys. Pair screenshots with persisted-state assertions. Add missing QA actions before declaring coverage. Playwright covers browser and remote journeys. Native write verification uses disposable fixtures.
- Tier 1 runs targeted unit tests and static checks for every change. Tier 2 adds bounded CPU, GPU, memory, IPC, disk and network comparisons for UI, database and worker changes. Tier 3 uses optimized PCM/DSD transitions and representative hardware if transport is affected or any playback regression appears. Record unavailable hardware as unverified.

Run applicable commands from the repository root per [DEVELOPER.md](../../DEVELOPER.md). The first command is a focused development run. The remaining commands cover broader release checks across their supported environments.

```powershell
npx vitest run src/test/testCuratePriorities.test.ts src/test/testUnifiedCurateWorkflow.test.ts src/test/testCurateCommit.test.ts
npm run lint
npm run build
npm run typecheck:tests
npm test
npm run test:e2e
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite
```

### Measurement and sign-off

Compare phase 0, improved baseline, baseline plus Qwen and baseline plus acoustic evidence using the same blinded, independently labeled cases and provider snapshots. Split by recording family so reissues cannot leak between tuning and evaluation. Include hard negatives, transliteration variants, uncommon films and ambiguous singers. Report per-field precision, eligible coverage, abstentions, reviewer corrections, median review time, p95 latency and resource cost. Separate verified fixes from inherited coverage, dismissals and protections. Recount after restart and rescan.

Proposed promotion targets are at least 99.5% precision for new automatic factual routes, 40% fewer unresolved releases and 30% less manual review time relative to baseline. Report sample sizes and confidence intervals. Keep insufficiently validated routes review-only. Never trade precision for backlog reduction. Zero tolerated incidents of unrelated field mutation, incorrect identity merges in acceptance fixtures, overwritten protection, unapproved writes, model-required core journeys or playback regressions. Submit evidence and limitations for user verification before release.

## 10. Related designs

Use this document for the shared journey and delivery sequence. Retain subsystem details in [track artist enrichment](TRACK_ARTIST_ENRICHMENT_PLAN.md), [folder evidence and artwork recovery](FOLDER_EVIDENCE_ENRICHMENT_AND_DUPLICATE_ARTWORK_RECOVERY.md), [priorities and selected output](CURATE_PRIORITIES_AND_SELECTED_OUTPUT.md), [decision trace](CURATION_DECISION_TRACE_AND_FETCH_FEEDBACK.md) and [personal recommendations](PERSONAL_RECOMMENDATION_ENGINE_PLAN.md). Where existing interaction labels or workflows differ, the proposed behavior above takes effect only after the corresponding phase passes its gates.
