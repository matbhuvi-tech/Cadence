# Phase 0 enrichment review baseline

## Phase 1 verification update

The mounted suite now includes remounting with a saved status and a non-first selection. Snapshot tests reject a changed engine revision between pages. The legacy empty-intersection test deliberately reproduces the old helper. The new cockpit uses the field-aware selector instead.

The native benchmark uses a disposable SQLite database with 900 releases, 6,000 tracks and 7,800 review rows across 39 pages. A per-runtime window retains up to 2,000 rows plus one lookahead. Local and external database writes invalidate the snapshot using SQLite total changes and data version. Follow-up requests carry the opaque snapshot ID. A stale ID discards the partial result and permits a fresh review.

| Windows debug configuration | Repeated SQL queries | Windowed handler |
|---|---:|---:|
| Desktop defaults | 1,198 ms | 167 ms |
| Headless feature set | 1,210 ms | 164 ms |

These are single warm local runs. The windowed time covers the handler and response construction before public token projection. Neither measurement includes network transfer or physical playback. Each window still aggregates the matching SQL rows. Reproduce with `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib enrichment_review -- --include-ignored --nocapture` and repeat with `--no-default-features --features bundled-sqlite` before `--lib`. A desktop SQLite lock-recovery test failed once under parallel load and passed on both serial and parallel reruns.

The in-memory fixture uses 23 releases and 171 tracks. All 23 releases have both P0 and P1 issues. The effective library contains 147 distinct placeholder titles and 32 tracks missing artist credits. Three of four synthetic artist reviews intersect the missing-artist set. One of those three also has an affected title.

| Track | Field | Raw | Effective | Overlay | Locked |
|---|---|---|---|---|---|
| r0-0 | title | Track 1 | Overture | user | yes |
| r1-0 | artistCredit | empty string | Soloist | auto | no |

## Reproduce

Run `npx vitest run --silent=false src/test/testEnrichmentReviewBaseline.test.ts src/test/testBackgroundArtworkService.test.ts`. Both files passed (four tests). Review timing covers detector evaluation plus ranking the placeholder queue with no model. Across 100 iterations after ten warmups the median was 0.294 ms and p95 was 0.587 ms. Human review duration, WebView rendering, native IPC and disk access are outside the measurement.

Independent repeat measurement during Phase 1 verification included `src/test/testEnrichmentReviewTransport.test.ts` in the same invocation. All three files passed (15 tests). Across the same 100 measured iterations, median detector and legacy ranking latency was 0.3961 ms and p95 was 0.5853 ms. This is an in-memory synthetic baseline with no model, provider calls, live engine or library files. Variation between runs is expected.

- R1 reconciles affected track IDs and distinct releases against effective overlays.
- R2 reproduces a legacy filter change returning 23 albums when P0 and the missing-artist category have an empty intersection. The filter loses the selected category.
- R3 artwork baseline uses two simulated releases. One resolved and one provider returned no match. Both counted as completed and the unresolved ID remained available in service state. This test does not exercise album identity lookup, rate limits, retries or late responses.
- Playback simulation aborted one in-flight artwork provider call when playback started and observed a 30-second cooldown on pause. These are service measurements. Physical playback, system CPU, disk and network telemetry remain unmeasured.

The existing Curate QA agent connects to an already-running app on CDP port 9222, can stage changes, and reads an oracle independently of that app's library. The oracle does not provision an isolated library. Running it against an unverified desktop session would violate the synthetic-library requirement. End-to-end CDP verification needs a separately provisioned fixture instance.

## Phase 1 independent frontend check

`npx vitest run src/components/Curate/UnifiedCurateCockpit.review.test.tsx` passed five mounted component tests with an in-memory engine client. Verified search and exact album IDs, status filtering and affected-track counts, preserved empty intersections, legacy fallback and explicit retry, keyboard traversal of the visible queue, skip/resume, cancellation of a late projection during playback and a single new first-page request after the 30-second settling cooldown.

An alternating same-process check evaluated the fixture's detector and legacy ranking versus the detector and new `selectCurateQueue` with four synthetic track-artist review records and identical P0 placeholder-title filters. The first ten iterations of each mode were warmups. Both yielded 23 albums and the new selector counted 147 affected tracks. The 100 measured samples for each yielded:

| Mode | Median (ms) | p95 (ms) |
|---|---:|---:|
| Legacy detector and ranking | 0.2444 | 0.3666 |
| Phase 1 detector and selector | 0.3000 | 0.5481 |

The comparison measures synchronous computation on this small fixture. It excludes native SQL projection, serialization, rendering, provider calls and physical playback. It demonstrates the added model-free queue calculation cost in this run only. The mounted tests and transport mocks exercise UI state and simulated API responses. Live desktop and headless runtime, hardware and full end-to-end review/save/restart verification require further evidence.
