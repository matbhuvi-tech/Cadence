# Desktop artwork cache: implementation evidence (ready for local verification)

Source: [Desktop artwork cache fix plan](https://chatgpt.com/space/page_3dc22cf244dc81919055e213193f8df3).

The approved journeys include retaining covers across desktop restarts, catching up on engine changes after disconnection, recovering from history gaps and database resets, and protecting playback and cooldown.

| Behavior | Evidence | Status |
| --- | --- | --- |
| An invalidated in-flight request cannot repopulate stale artwork | `npm test -- src/test/testArtworkInvalidationRace.test.ts src/test/testAutomatedEnrichment.test.ts src/test/testStandalonePhase2.test.ts`: 24 passed | Passed |
| Mutations and their artwork history commit or roll back together; bounded pagination detects reset and pruned history; no-op updates do not create records; idle library changes prune history to 50,000 rows | `cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite --lib artwork_change`: 5 passed | Passed |
| Idle-only library history request receives bounded pages | Same native command above (`artwork_change_requests_are_idle_guarded_and_follow_committed_scans`) | Passed at library boundary |
| Persistent store reopens per-engine artwork, preserves media type, bounds storage, rejects stale saves, atomically applies cursor updates, and initializes in isolated app cache dir | `cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite --lib desktop_artwork_store_tests` (5 passed) and `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib commands::artwork_cache::tests` (1 passed) | Passed |
| Desktop catch-up handles paging, gaps, playback starting during an in-flight request, `expectedCursor` CAS, and malformed pages | `npx vitest run src/test/testArtworkChangeSync.test.ts`: 6 passed | Passed |
| Persistent-backed `EngineArtworkCache`, default 1,024 configurable memory capacity, playback/cooldown concurrency (2 vs 6), stale cover retention, restart reload without writes/network, and Tier 2 local read latency (100 reads < 1s, 6 tests total in 180 ms) | `npx vitest run src/test/testDesktopArtworkCacheIntegration.test.ts`: 6 passed; `CadenceSettingsModal` tests (7 passed) | Passed |
| Static checks & desktop Rust build check | `npm run lint` (0 errors), `npm run build` (passed), `npm run typecheck:tests` (passed), `cargo check --locked --manifest-path src-tauri/Cargo.toml` (passed) | Passed |

## QA Agent & Verification Boundaries

- **QA Agent assessment:** `scripts/qa/curateQaAgent.ts` targets Curate Cockpit metadata/consensus triage over CDP and `scripts/qa/upnpDeliveryQa.ts` targets the UPnP Delivery pill. Neither QA script covers desktop album-cover persistence across real Tauri app restarts, live `cadence-engine` change-log sync after offline edits, or OS-level audio playback/cooldown hardware verification.
- **Unverified locally (pending user verification):** Real Tauri desktop restart with a live `cadence-engine` instance, live playback/30s-cooldown transition against physical audio output/network storage, and end-to-end visual confirmation of stale-cover revalidation in the running desktop window.
