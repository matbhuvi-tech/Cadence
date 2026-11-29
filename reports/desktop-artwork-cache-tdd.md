# Desktop artwork cache: implementation evidence (in progress)

Source: [Desktop artwork cache fix plan](https://chatgpt.com/space/page_3dc22cf244dc81919055e213193f8df3).

The approved journeys include retaining covers across desktop restarts, catching up on engine changes after disconnection, recovering from history gaps and database resets, and protecting playback and cooldown.

| Behavior | Evidence | Status |
| --- | --- | --- |
| An invalidated in-flight request cannot repopulate stale artwork | `npm test -- src/test/testArtworkInvalidationRace.test.ts src/test/testAutomatedEnrichment.test.ts src/test/testStandalonePhase2.test.ts`: 23 passed; initial race test failed before fix | Passed |
| Mutations and their artwork history commit or roll back together; bounded pagination detects reset and pruned history; no-op updates do not create records | `cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite --lib artwork_change`: 4 passed; missing module and no-op tests failed before fixes | Passed for the exercised database paths |
| Idle-only library history request receives bounded pages | Same native command above; the new request initially failed as unsupported | Passed at library boundary; full runtime playback transitions remain unverified |
| Desktop catch-up handles paging, gaps, playback starting during an in-flight request, and malformed pages | `npm test -- src/test/testArtworkChangeSync.test.ts`: 4 passed; missing implementation failed before implementation | Passed in isolation; not yet connected to storage or UI |

`npm run typecheck:tests` passed; `npm run lint` passed with repository warnings. Overall coverage, runtime resource measurements, a real desktop restart, persisted-cache location isolation, QA Agent verification, and hardware playback checks remain outstanding. The cache store, desktop integration, durable page-apply transaction, event-driven retry, and playback-aware concurrency are not yet implemented. History retention currently runs on idle synchronization requests, so it can grow between requests. Changes to catalog imports and all mutation paths still need an end-to-end audit. Do not treat this document as completion evidence.
