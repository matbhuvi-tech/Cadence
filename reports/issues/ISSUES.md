# Issue Log

## GitHub #122 — Acoustic indexing stalled: 3,240 of 7,463 catalogue tracks missing audio vectors

- [Issue #122](https://github.com/matbhuvi-tech/Cadence/issues/122)
- **Branch:** `fix/122-acoustic-indexing-stall-recovery`
- **Reported behavior:** Tracks such as *Minnalae* fall back to metadata matches in More Like This → For You with `"Audio similarity is not yet indexed for this track. Showing metadata matches."`. `ingest.sqlite3` shows 4,223 / 7,463 indexed, 3,240 unindexed, 37 extraction failures (including transient SQLite `database is locked` errors and missing staged `.dsf` files), and one stalled `in_progress` partial from `2026-12-27T08:59:58Z` (`50,855,936 / 65,020,648` bytes).
- **Root causes:**
  1. `audio_export.rs` marked any `File::open` error as `'missing'` with zero backoff, never re-queued `'completed'`/`'missing'` tracks returned by `/v1/audio/needed`, and `compose.yml`/`compose.hardened.yml`/`install.py` dropped `CADENCE_ENABLE_AUDIO_EXPORT` across redeploys.
  2. `audio_stage.py` kept abandoned partials for 7 days and did not expire them under quota pressure; `audio_worker.py` retained `audio_completion_receipts` on failed tracks, causing re-uploads with the same `file_rev` to hit `already_completed`.
  3. `audio_embed.py`/`audio_stage.py` ran `PRAGMA journal_mode=WAL` on every `_connect()` with a 15 s busy timeout; `audio_worker.py` blacklisted transient SQLite locks and missing staged files; `server.py` excluded all `audio_extract_failures` rows without `error_kind` or `(library, generation)` scoping.
- **Fixes:**
  1. `audio_export.rs`: mark `'missing'` only for `NotFound` when parent dir exists (otherwise `Backoff`); re-queue `'completed'` tracks capped at `MAX_COMPLETED_REQUEUE_PER_REFRESH = 32` per refresh and `'missing'` tracks after `MISSING_RETRY_COOLDOWN_MS` (1 h).
  2. `deploy/playback-engine/`: pass through opt-in `CADENCE_ENABLE_AUDIO_EXPORT` (default empty/disabled) in `compose.yml`, `compose.hardened.yml`, and preserve in `install.py`.
  3. `audio_stage.py`: 24 h `updated_at`-based partial TTL, expire abandoned partials before raising `AudioQuotaExceeded`, move WAL pragma to `_init_schema()`, bump busy timeout to 30 s, and add `discard_failed_audio()` / `clear_receipts_for_tracks()`.
  4. `audio_embed.py`, `audio_worker.py`, `server.py`: add structured `error_kind` (`transient_lock`, `missing_staged_file`) and `(library, generation)` columns with idempotent migration, reconcile transient failures on worker startup, retry SQLite locks without purging/blacklisting, discard receipts on `FileNotFoundError`, and scope `/v1/audio/needed` strictly by `error_kind` and `(library, generation)`.
- **Status:** Implemented on `fix/122-acoustic-indexing-stall-recovery`; awaiting user verification.

## #119 Split soundtrack folders and filename title preview

Reconcile compatible folder-derived and embedded release titles at the end of an idle scan. Preserve a locked release and never merge two locked groups. Curate can preview filenames without extensions and save only the selected title fields.

## #117 Curate split recording protection

Selecting a provider could assign one combined recording to several local movements. The save endpoint previously labelled every selection as manual. Album review now holds overlapping provider rows, checks the preview against the sparse request and records the selection source. The Playback Engine rejects bulk title collapse transactionally. Test six distinct movements with one shared provider title and verify only the selected album correction is saved.

## #104 SearXNG status after upgrades

The Windows launcher dropped add-on settings on bootstrap. Preserve unknown keys and detect the Cadence Docker container independently of health. Verify restart, stopped container and explicit disablement.

## Curate soundtrack research and Gemini accountability

The 91 completed grounded album jobs retained no usable Gemini candidates. Prioritize cached Qwen evidence matching, preserve independently corroborated singers and retain bounded rejection and usage evidence. Verify the review queue separately from provider job counts.

## Tamil soundtrack enrichment across editions

Review queue includes identified soundtracks with different track counts, dubbed editions and mixed composer/singer credits. Resolve the local recordings independently, protect user choices and flag competing versions for fingerprinting.

## GitHub #103 — Mobile Remote locked out by `ready: false` after UPnP renderer loss; Windows Recommendation Engine `audio_worker` missing `HF_HOME`

- [Issue #103](https://github.com/matbhuvi-tech/Cadence/issues/103)
- **Branch:** `feat/cross-platform-recommendation`
- **Reported behavior:**
  1. Cadence Remote Android APK showed disconnected and failed every reconnect with `code=not_ready` (`Cadence Core is not ready yet.`) while TrueNAS (`192.168.1.6:4040`) answered `HTTP 200 OK` on `/healthz`.
  2. `docker.log` repeatedly showed `[audio-export] Windows staging backpressure (507 Insufficient Storage) ... (retry in 300s)` and Windows Recommendation Engine `engine.log` showed `OSError: Can't load feature extractor for 'm-a-p/MERT-v1-95M'`.
- **Root causes:**
  1. After `RendererEvent::Failed` or `RendererEvent::ExternalTakeover`, `core_session` sets `ready = false` and `activity = Idle`. Mobile Remote's `parseCoreDescriptor()` rejects `core.hello` whenever `obj.ready !== true`, permanently locking out reconnects until container restart.
  2. `core_session` blocked explicit `Play`/`PlaySelection`/`Jump` recovery after `RendererEvent::Failed` unless `external_playback` was active.
  3. `pwa/src/services/coreRemoteClient.ts` and `pwa/src/hooks/useRemoteSocket.ts` lacked `track_file_missing` / `insufficient_memory` handling, falling through to `setIsConnected(false)`.
  4. `recommendation/server.py` spawned `audio_worker.py` without setting `HF_HOME=<data_dir>/models/hf_cache`, so cached `m-a-p/MERT-v1-95M` could not be found; `audio_worker.py` also exited permanently on unhandled pass exceptions, letting `audio_staging` stay full.
- **Expected behavior:** Mobile Remote connects when `core.hello` returns `ready: false`, `core_session` allows explicit `Play`/`PlaySelection`/`Jump` recovery when idle (preserving `DispatchFailed` quarantine and `Resume` guard), track-level errors keep Remote connected, and `server.py` / `audio_worker.py` resolve `HF_HOME` and survive unexpected pass errors.
- **Status:** Verified and merged to `main`.

## GitHub #100 — Audio-export 507 backoff storm and audio_index FileNotFoundError crash

- [Issue #100](https://github.com/matbhuvi-tech/Cadence/issues/100)
- **Branch:** `fix/100-audio-export-backoff-and-index-crash`
- **Reported behavior:** TrueNAS Playback Engine (`192.168.1.6`) stalled/logged ~8.4 req/sec of `[audio-export] Windows staging backpressure (507 Insufficient Storage) ... (retry in 300s)`, while Windows Recommendation Engine `audio_staging` accumulated ~3.7 GB (7 `.dsf` files) and stopped purging.
- **Root causes:**
  1. `src-tauri/src/core_runtime/audio_export.rs` sleeps with a single `gate_clone.wait_curate(Duration::from_secs(backoff_secs))` without a deadline loop, so shared `curate_wake_cond` notifications from `cadence-enrichment` wake it milliseconds into its 300s backoff.
  2. `recommendation/audio_index.py` `build_index()` unconditionally loads `features-v1/<sha>.json` and model JSONs for every entry in `ready.json` (5,730 of 5,733 entries missing locally), throwing `FileNotFoundError`. `recommendation/audio_worker.py` calls `build_index()` without `try/except`, terminating the extraction and staging purge loop.
- **Expected behavior:** Enforce a full `Instant`-deadline backoff wait (waking early only on shutdown) in `audio_export.rs`, skip missing entries safely in `audio_index.py` without overwriting an existing index if none remain, and catch/log `build_index()` failures in `audio_worker.py` so staging purge keeps running.
- **Status:** Ready for user verification on `fix/100-audio-export-backoff-and-index-crash`.

## Auto-Enrichment Matcher Tuning, Defective-Tag Query Hygiene, Subset/Cross-Provider Backfill & 365-Day Raw Evidence Retention

- **Branch:** `feat/auto-enrichment-matcher-and-raw-evidence`
- **Reported behavior:** On the TrueNAS Playback Engine (`192.168.1.6`, 902 online releases / 5,953 online tracks), valid albums such as *Athma* (`folder_evidence` route, tracks numbered 14–19 vs Apple Music 1–6) remain stuck in `needs_review` with 0 fields auto-applied, and the Curate dashboard reports 559 albums with metadata issues. Raw provider JSON responses are deleted after enrichment finishes, preventing offline re-scoring and forcing full re-fetches after matcher updates.
- **Root causes:**
  1. `track_index` distance penalty penalizes contiguous offset track numbers (e.g. `14–19` vs `1–6`) and pushes `avg_track_dist` above the `0.12` corroboration ceiling.
  2. Soundtrack packaging suffixes (`(Original Motion Picture Soundtrack)`, `- EP`, `(From "<Album>")`) incur parenthetical penalties in `string_dist` and `clean_folder_album_title`, and `phonetic_fold_alnum` folds `"ay"` before `"aiy"` (causing `"Ilayaraja"` and `"Ilaiyaraaja"` to score `0.2222`).
  3. Defective `artist == album` tags, `CD RIP` / `[PGGB]` noise, `"Oriental"` / `"Alai Osai"` folder buckets, and un-deprioritized Karaoke/Instrumental candidates poison provider queries and matching.
  4. `TRACK_COUNT_MISMATCH` vetoes block missing `year`/`genre`/`composer`/`track_artist` backfill on strongly corroborated subset matches, Apple Music VA soundtrack flips block non-destructive field backfill, and cross-provider winner-take-all drops missing `genre`/`year`/`composer` from corroborating sibling candidates.
  5. `enrichment_album_request_evidence` rows are purged on pass completion and after 30 days in `reap_orphan_provider_jobs`.
  6. `curatePriorities.ts` treats self-referential `(From "<Same Film>")` track titles as compilation cues.
- **Expected behavior:** Remove `track_index` penalty, fix `phonetic_fold_alnum` and apply phonetic+structural-penalty scoring to artist/album/track titles, discount soundtrack and `(From ...)` suffixes, clean defective tags/queries, strip self-referential `(From "<Same Album>")` suffixes on auto-applied titles, deprioritize Karaoke/Instrumental candidates, add subset/VA/cross-provider backfill and deterministic local hygiene (`CD RIP` strip, inline `(feat. ...)` merge), fix `curatePriorities.ts` self-referential compilation detection, and retain raw provider JSON responses in `enrichment_album_request_evidence` for 365 days.
- **Status:** In progress on `feat/auto-enrichment-matcher-and-raw-evidence`.

## GitHub #98 — Curate screen flickers with 'Local metadata changed since this draft was saved' warning during background enrichment

- [Issue #98](https://github.com/matbhuvi-tech/Cadence/issues/98)
- **Branch:** `fix/98-curate-banner-flicker`
- **Reported behavior:** The entire Curate screen flickers rapidly as an amber warning banner briefly appears and disappears at the top during background enrichment.
- **Root cause:** `catalog.changed` refreshes rebuilt `baseline` from overlay-merged `rawReleases`/`rawTracks` while the selected album's `existing` item was anchored to raw file tags via `anchorRawReleaseAndTracks`, causing `draft.baseline !== fresh.baseline` to set `draftBasedOn` (mounting the alert banner and wiping `decisionRevision`/`sourceSignature`) until the next effect cleared it. In addition, `refreshEnrichmentState` cleared `enrichmentStatus` when `getEnrichmentStatus()` transiently returned `null`.
- **Expected behavior:** Anchor the selected album's catalog rebuild against `cachedEnrichmentDetailRef.current` and preserve `decisionRevision`/`sourceSignature` so `draft.baseline === fresh.baseline` holds across overlay-merged refreshes without flashing the warning banner, and retain last known `enrichmentStatus` on transient `null`.
- **Status:** In progress on `fix/98-curate-banner-flicker`.

## GitHub #95 — Curate: Stop Playback button in place of Bus Silent badge and guard Stage/Commit during Bus Silent

- [Issue #95](https://github.com/matbhuvi-tech/Cadence/issues/95)
- **Branch:** `fix/95-curate-stop-playback`
- **Reported behavior:**
  1. Pausing playback for more than 30s kept Curate locked on `Playing (Bus Silent)` with no button to stop playback.
  2. Clicking `Commit Album` failed with `Could not queue album: Error: Album evidence has not loaded. Reopen this album and retry.`
- **Root cause:**
  1. Paused playback keeps the audio transport non-idle (`isPlaying || isPaused || playback.activity !== 'idle'`), so the 30s post-playback cooldown never starts until playback is stopped. The Curate header only displayed a passive status badge.
  2. `AutoEnrichmentInspectorCard` skips `getEnrichmentAlbumDetail` while `transportBusy` (`isPlaying || cooldown`) is true, leaving `cachedEnrichmentDetail` as `null`. Because `Stage & Next` and `Commit Album` were not disabled on `transportBusy`, clicking them invoked `saveCurateSelection(..., null)`.
- **Expected behavior:** Replace the passive `Playing (Bus Silent)` badge with a `Stop Playback` button when `onStopPlayback` is provided; clicking it sends `playback.control` `stop` with `immediateIdle: true` to skip the 30s cooldown and transition directly to `Engine Idle` (while passive stops still show `Bus Cooldown (30s)` and wait 30s). Disable `Stage & Next`/`Commit Album`/`Commit All` while `transportBusy` is true with explanatory tooltips, and fetch `getEnrichmentAlbumDetail` on demand when idle if `cachedEnrichmentDetail` is not yet loaded.
- **Status:** Verified and merged to `main`.

## Ask Cadence 2-State Voice UX, Settings Consolidation & Native Album-Grouped Search Filtering

- **Branch:** `feat/ask-cadence-voice-search-ux`
- **Reported behavior:**
  1. The `Ask for music` modal cluttered voice input with `Settings`, `Change IP`, raw `lib_<hash>` IDs, and an `Auto · Mixed speech` dropdown (even though Recommendation Engine IP mapping already lives in Settings).
  2. Asking `"latest songs by Sai Abhyankar"` auto-played a single song from `"Karuppu"` instead of showing all matching albums sorted newest-first in the existing Album-Grouped view.
  3. The Desktop toolbar showed `Sort: Year (Newest First)`, but `VirtualDataTable` ignored `coverSortBy` and grouped albums in raw scan order; Mobile `MobileTracks` similarly lacked `year_desc` album sorting and AI filter binding.
- **Root cause:**
  1. `intent.py` and `llm_intent.py` did not parse `"latest"`/`"newest"`/`"recent"` recency modifiers, `engine.py` did not sort `search` results by `era_year`/`release_year` descending or cluster phonetic artist spellings / match composer+singer cross-role, and `preview()` did not emit a `resolution_mode` distinguishing single-song / single-album / curated-session auto-play from multi-album browse queries.
  2. Desktop/Mobile voice UIs used a cramped custom dialog with inline settings, tokens, and flat result lists instead of a clean 2-state `Listening...` → `Finding your music` card that always populates and replaces the original search bar filter in the native Album-Grouped view.
- **Expected behavior:**
  1. Settings holds Recommendation Engine IP and `Spoken Language` (`Auto · Mixed speech`, `தமிழ்`, `English`).
  2. Tapping the Search bar mic icon launches `Ask Cadence` directly into State 1 (`Listening...` / `Tap to finish`) → State 2 (`Finding your music` + live transcript + `✓ Voice captured`).
  3. Every resolved voice request replaces the original search bar filter; multi-album / `"latest"` / artist queries never hijack playback and instead display in the native Album-Grouped view sorted `Year (Newest First)`.
- **Status:** Verified and merged to `main`.

## Voice Control v2 — Closed-Catalogue Entity Linking, LLM Guardrails & Hold-to-Talk UX

- **Branch:** `feat/voice-control-v2`
- **Reported behavior:** Testing `"Play Magale from Batha."` with `qwen2.5:7b` parsed the request into generic filters (`composer: "Ilaiyaraaja"`, `singers: ["K.S. Chithra"]`) instead of looking up that song/album title directly.
- **Root cause:**
  1. `intent.py` matched `song_from_film`, which missed exact equality in `engine._passes_filters()` (no edition-suffix stripping or Tamil/Tanglish phonetic/prefix matching).
  2. `server.py` had an overbroad `needs_llm` fallback (`not results and title and len(words) >= 3`) that fired on explicit `song_from_film` queries and unconditionally overwrote the rule result and alternatives.
  3. `llm_intent.py` lacked `title`/`film` extraction rules, invited world-knowledge guessing (`"explicitly implied"`), and lacked a lexical grounding verifier to strip unmentioned composers/singers.
  4. Desktop & Mobile Remote voice UIs required multi-step manual recording/preview/radio/enqueue taps without immediate auto-play, undo, or highest-resolution edition tie-breaking.
- **Expected behavior:** Closed-catalogue entity linking with Tamil/Tanglish phonetics, guarded literal LLM slot extraction with lexical grounding verification, single-round-trip `POST /v1/voice-query`, Recommendation-Engine-gated Hold-to-Talk UX on Desktop & Mobile Remote, immediate auto-play on high-confidence matches selecting the highest-resolution edition, and a 5-second reversible `[Undo]` / `[Not this?]` toast.
- **Status:** Verified and merged to `main`.

## GitHub #94 — Android APK cannot connect to Windows Recommendation Engine (:8443) due to self-signed TLS rejection

- [Issue #94](https://github.com/matbhuvi-tech/Cadence/issues/94)
- **Branch:** `fix/94-android-recommendation-tls`
- **Reported behavior:** The Cadence Remote Android APK fails to connect to the Windows Recommendation Engine at `https://<lan-ip>:8443` (Settings -> Recommendation Engine Save & Test, More Like This, and Voice/Music Request).
- **Expected behavior:** The Android APK trusts and pins the private-LAN Recommendation Engine's self-signed TLS certificate and completes `/v1/pair`, `/v1/query`, and `/v1/transcribe` requests cleanly.
- **Root cause:** WebView `fetch()` rejects the Recommendation Engine's self-signed certificate because `CadenceWebViewClient.onReceivedSslError` only permits the single Playback Engine certificate stored in `CadencePinnedStore`, and the PWA sent recommendation requests directly via `fetch()` instead of a native OkHttp bridge with separate origin-scoped SHA-256 pinning and private-LAN TOFU.
- **Status:** In progress on `fix/94-android-recommendation-tls`.

## GitHub #93 — Apple track selection resets during catalog refresh

- A changed catalog baseline rebuilt unstaged album items and discarded explicitly selected track fields. Preserve those selections through draft migration and flag the changed baseline for review.

## GitHub #92 — Stage & Next rejects album evidence

- A catalog refresh can rebuild an album item without its decision revision while the corresponding cached evidence remains available. The save path now accepts matching cached evidence and leaves concurrency validation to the engine.
- The live TrueNAS cause remains unconfirmed. An older engine can also omit decision evidence, which is now reported separately.

## GitHub #91 — Curate metadata save scope

- Stage & Next and Commit Album now use the same sparse catalog save helper. Explicit artwork is saved separately with no text or track fields.
- Direct and batch file submissions use explicit-field payloads. Batch preview uses the same selection. Mounted cockpit tests exercise Stage & Next and Commit Album through mocked engine decision, draft, dry-run and approval calls. Live engine and hardware verification remain outstanding.

## Auto Enrichment and Curate handoff

- The selected issue, enrichment status and navigation can lead to different album sets. A title correction can also select performer changes. Catalog saves and queued file updates have different scopes.
- [Design and regression plan](../../docs/designs/AUTO_ENRICHMENT_AND_CURATE.md). Phases 0–1 on `feat/enrichment-review-projection` cover the [model-free baseline and review queue](../enrichment-review-baseline.md). Field edits and file persistence remain later phases.

## GitHub #97 — Windows Recommendation installer re-downloads already-installed AI models and packages

- [Issue #97](https://github.com/matbhuvi-tech/Cadence/issues/97)
- **Branch:** `fix/97-idempotent-addon-installer`
- **Root cause:** `addon_installer.py` unconditionally ran `pip install --upgrade`, `snapshot_download`, and Ollama `POST /api/pull` when selected packs were already installed, and `cadence-recommendation.nsi` did not indicate already-installed AI packs on the Components page.
- **Fix:** Added skip-if-present checks (`_ollama_has_model`, `_torch_has_cuda_spec`, `_hf_repo_cached`, configured Whisper model reuse), added `check_installed_packs` / `--check-installed`, and updated `cadence-recommendation.nsi` `.onInit` to label already-installed packs with `[Installed]`.

## GitHub #96 — Windows installers do not reliably stop existing engines during upgrade

- [Issue #96](https://github.com/matbhuvi-tech/Cadence/issues/96)
- **Branch:** `fix/96-installer-stop-existing-engines`
- **Root cause:** `--stop` in both `cadence_recommendation.rs` and `cadence_engine.rs` returned `true` (exit 0) even after timing out while the singleton mutex remained held, and neither NSIS installer waited for or force-terminated lingering processes (or verified TCP port 4040 was released) before replacing files and relaunching.
- **Fix:** Increased `--stop` wait timeouts to 10s, returned `false` and exited with status 1 if the singleton mutex is still present, and added targeted pre-install/uninstall PowerShell wait-and-force-stop fallbacks in `cadence-recommendation.nsi` (matching `cadence-recommendation.exe` and `python.exe` under `$INSTDIR` only) and `cadence-engine.nsi` (matching `cadence-engine` and waiting for TCP 4040 to stop listening).

## Wikimedia soundtrack credit enrichment

- Branch `feat/wikimedia-enrichment-scheduler` admits due track-credit work immediately after the existing playback idle guard and 30-second cooldown. Apple Music and MusicBrainz attempt recording resolution first. An unresolved or low-confidence outcome initiates Wikimedia in the same worker visit, followed by Qwen when Wikimedia abstains and explicit source evidence is available. A bounded migration wakes old unresolved track parents, including eligible historical misses, while preserving provider deadlines and user locks. Wikimedia requires two distinct matching soundtrack tracks for its direct review proposal and keeps contextual source rows available for Qwen.
- Uses the shared provider gate, durable track strategy and album request checkpoints. Existing deterministic recording and fingerprint matches retain priority. The Curate Match & Activity History drawer exposes the proposed singer and source revision for manual review.
- Validation includes 200 passing headless-compatible native tests, including explicit table extraction, conflicting credits, deep idle admission, parsing cancellation, rate-limit retry, earlier parent wake without changing MusicBrainz deadlines, sibling request checkpoint recovery and review projection. Desktop and PWA production builds, test type checking and 16 targeted frontend tests passed during integration.
- The explicit `wikimedia_live_holdout_replay` test passed on the isolated WSL Linux test host with an optimized build, actual Wikimedia requests, durable pacing, disposable metadata and an accelerated 30-minute idle clock. It reproduced all 44 frozen cases in 231.25 seconds with zero metadata overlays. On the 41 scored cases, Wikimedia returned 26 correct reviews, zero incorrect and 15 abstentions; on the 17 missing-artist scored cases, 10 correct and zero incorrect. A retrospective Wikimedia-first cascade using previously recorded Qwen predictions for abstentions yields 36 correct, one incorrect and four abstentions on 41 scored cases. Three edition-ambiguous cases remain excluded; the native provider returned review evidence on two of them. The development cohort is not an independent promotion benchmark.
- Qwen uses the configured Recommendation Engine HTTPS origin, ingest token and trusted certificate (`CADENCE_REC_URL`, `CADENCE_REC_INGEST_TOKEN`, `CADENCE_REC_CERT`). The new authenticated `/v1/enrichment/credit-review` endpoint invokes the configured loopback model, validates an evidence-row index, and cooperatively cancels on disconnect. Both engines must be updated for live end-to-end Qwen verification. The model result remains a source-linked review proposal. No 30-minute model timer is used.
- Verify on the isolated scheduler daemon using a release with missing track artists, with playback stopped beyond the 30-second cooldown. Fingerprint eligibility continues at two hours. Check the scheduler audit for `soundtrack_credits` and `qwen_credit_review` jobs and the source in Curate. Real daemon wall-clock, deployed Recommendation Engine and physical TrueNAS/hardware verification are pending.

## Personal recommendation engine — offline fixture

- Branch `feat/personal-recommendation-engine` covers milestone 1 of [the design](../../docs/designs/PERSONAL_RECOMMENDATION_ENGINE_PLAN.md).
- Verify that an eighties duet search finds the 1984 recording once across reissues and excludes solos and unresolved singers.

## GitHub #88 — CI build failures in main workflow (typecheck:tests, Windows 8.3 short-path Rust test, Playwright PWA header assertion)

- [Issue #88](https://github.com/matbhuvi-tech/Cadence/issues/88)
- **Branch:** `fix/88-ci-build-failures`
- **Reported behavior:** GitHub Actions CI run [#48980114975](https://github.com/matbhuvi-tech/Cadence/actions/runs/48980114975) failed across 3 of 5 jobs:
  1. `Frontend & PWA (Lint, Build, Tests)` failed `npm run typecheck:tests` (`tsc -p tsconfig.test.json --noEmit`) with 5 stale TypeScript mock/fixture errors across `pwa/src/App.test.tsx`, `pwa/src/components/Connection/LibraryFoldersSheet.test.tsx`, `pwa/src/hooks/useRemoteSocket.test.ts`, and `src/components/CommandBar/OmniCommandBar.test.tsx`.
  2. `Rust Windows Desktop & Engine Tests` failed `cadence_headless_cli_folders_add_list_scan_and_remove_roundtrip` with `Path outside authorized roots` because Windows `std::env::temp_dir()` returns an 8.3 short path (`RUNNER~1`) while `Library::open` canonicalizes `CADENCE_MUSIC_DIR` to the long path.
  3. `Cross-Platform E2E (Playwright + cadence-headless + PWA)` failed `tests/e2e/core-and-pwa.spec.ts` waiting for `body` to contain `E2E Gate Core` (line 236) and `Manage this output on the playback engine.` (line 250), and `src/test/testPwaCoreController.test.ts:275` failed matching `Playback engine: Music Room Core` — all due to stale assertions after the `TopHeader` / `NowPlayingView` / Issue #83 output-selection updates.
- **Expected behavior:** All CI jobs pass cleanly without regressing runtime audiophile invariants.
- **Status:** Fixed and verified locally on `fix/88-ci-build-failures` (awaiting user verification before merge).

## GitHub #87 — Clicking Play on DSD256 track disconnects remote Ubuntu Playback Engine due to 15s `core_control_request` timeout

- [Issue #87](https://github.com/matbhuvi-tech/Cadence/issues/87)
- **Branch:** `fix/87-dsd-play-control-timeout`
- **Reported behavior:** When connected from Cadence Desktop to the remote Ubuntu Playback Engine (`R2R-47 (R2R)`), clicking Play on a DSD256 album/track causes Desktop to disconnect and display `Ubuntu Playback Engine: Connection lost. Playback may still be continuing.`
- **Expected behavior:** Cadence Desktop waits for synchronous DSD256 track admission (180s timeout, matching the fetch bridge) without disconnecting, and non-transport domain errors returned by the engine (`renderer_not_selected`, `deferred_until_idle`, `transport_busy`, `not_found`) preserve the connection state.
- **Root cause:** `core_control_request` in `src-tauri/src/commands/remote.rs` (used by Tauri Desktop via `tauriBridge.coreControlRequest`) used a hardcoded 15,000 ms timeout for all non-`curate.*` commands, omitting the 180,000 ms track-admission timeout that had previously only been added to `createFetchHttpCoreBridge()` in `src/services/coreControllerTransport.ts`. In addition, `createFetchHttpCoreBridge()` omitted `play_selection` from `admitsTrack`, `runSerializedCoreCommand` dropped connection state on non-transport domain errors such as `renderer_not_selected`, and the Android/Mobile Remote bridge (`CadencePinnedStore.getActiveClient()` / `CadenceRemotePlugin.httpRequest`) used a hardcoded 8,000 ms OkHttp read timeout without per-command `timeoutMs` support.
- **Status:** Fixed and verified on `fix/87-dsd-play-control-timeout`.

## GitHub #85 — Play / Play Album fails with "Cadence Core is not ready yet" when UPnP renderer has external playback

- [Issue #85](https://github.com/matbhuvi-tech/Cadence/issues/85)
- **Branch:** `fix/85-upnp-play-takeover`
- **Reported behavior:** When a UPnP renderer (e.g., HiFi Rose RS130) has an active or paused external stream (such as from another Cadence engine or third-party controller), clicking Play / Play Album fails with `Cadence Core is not ready yet.` instead of taking over playback.
- **Expected behavior:** Explicit user Play, Play Album (`queue.play_selection`), and Jump commands automatically take over the UPnP renderer, clear external playback state, admit the requested track, and start playing immediately.
- **Root cause:** `core_session/mod.rs` rejected `Action::Play { force_takeover: false }` and `Action::PlaySelection(_)` when `external_playback.active` was true (and returned `NotReady` before `TakeoverRequired` when `session.state.ready` was false), while `is_external_playback_blocking_play` skipped track admission.
- **Status:** Verified and merged to `main`.

## GitHub #84 — Multi-NIC Linux SSDP discovery sends M-SEARCH out default route instead of configured LAN interface

- [Issue #84](https://github.com/matbhuvi-tech/Cadence/issues/84)
- **Branch:** `fix/84-multi-nic-ssdp`
- **Reported behavior:** On multi-NIC Linux / TrueNAS hosts, `UdpSsdpSource::search` (`renderer_discovery.rs`) and `discover_rs130_device` (`upnp_session.rs`) bound `0.0.0.0:0` without setting `IP_MULTICAST_IF`, causing SSDP `M-SEARCH` multicast packets to follow the OS default route instead of the renderer-facing LAN NIC.
- **Expected behavior:** Bind/configure `IP_MULTICAST_IF` using `CADENCE_SSDP_INTERFACE_IP` or valid non-loopback/non-unspecified `CADENCE_ADVERTISED_IP` when assigned, falling back cleanly to `0.0.0.0:0` when unset or non-local (e.g., NAT/bridge). Physical dual-NIC routing remains pending verification on a dual-NIC Linux host.
- **Status:** In progress on `fix/84-multi-nic-ssdp`.

## GitHub #83 — Linux Playback Engine Play failure when no UPnP renderer is bound & explicit renderer selection

- [Issue #83](https://github.com/matbhuvi-tech/Cadence/issues/83)
- **Branch:** `fix/83-linux-renderer-selection`
- **Reported behavior:** Mobile Remote starts connected (`Audio output: UPnP Renderer`). A play attempt waits and fails (`Unable to reach cadence for playback`), UPnP renderers are missing, and Home shows `Cadence Core is not ready yet`. Restarting the Playback Engine restores the green status. Reinstalling did not prevent recurrence.
- **Expected behavior:** The engine stays responsive and either plays through the selected renderer or reports `renderer_not_selected` without quarantining session readiness; Linux Playback Engine supports explicit UPnP renderer discovery and selection (`outputs.list`, `outputs.scan`, `output.select`) for any AVTransport MediaRenderer.
- **Environment:** Native Linux `cadence-playback-engine` controlled by Mobile Remote with a WiiM Pro UPnP renderer.
- **Root cause:** `DragonfishRenderer::apply` synchronously retried RS130-filtered SSDP discovery on Play, `SessionOwner::commit` set `ready = false` even when no transport command was sent, and Linux `dragonfish.rs` did not expose `outputs.list`/`outputs.scan`/`output.select` or persist non-RS130 UDNs. (Multi-NIC `IP_MULTICAST_IF` routing tracked as a separate follow-up.)
- **Status:** In progress on `fix/83-linux-renderer-selection`.

## GitHub #82 — Installer upgrade fails to start Cadence Playback Engine with os error 10048 (port 4040 in use)

- [Issue #82](https://github.com/matbhuvi-tech/Cadence/issues/82)
- **Branch:** `fix/82-engine-startup-port-bind-retry`
- **Reported behavior:** Running `Cadence_0.1.0-rc.6_x64-setup` can fail at completion when starting `cadence-engine.exe` with `Failed to start Cadence Playback Engine: StatePersistence("Only one usage of each socket address (protocol/network address/port) is normally permitted. (os error 10048)")`.
- **Root cause:** `WindowsEngineNode::bootstrap` bound `control_bind_addr` (`0.0.0.0:4040`) once without retrying transient `AddrInUse` during teardown after `--stop`/`--restart`, mapped bind errors to `DragonfishError::StatePersistence`, and `cadence_engine.rs` displayed raw `{err:?}` in the error dialog.
- **Status:** In progress.

## Spotlight Album Drill-Down & 1-Click Play (`feat/spotlight-open-and-play`)

- **Branch:** `feat/spotlight-open-and-play` (branched from `fix/81-allow-underscore-capabilities`)
- **Reported behavior:** Clicking an album or track in Cadence Spotlight closed Spotlight without drilling into the album view or offering 1-click playback.
- **Changes:**
  1. `src/App.tsx`: Updated `OmniCommandBar`'s `onSelectEntity` to switch to Listen (`topMode: 'library'`, `viewMode: 'cover_grid'`, `activeCoverTab: 'albums'`) and set `selectedAlbumId` (plus `selectedTrackId`) for both album and track selections.
  2. `src/components/CommandBar/OmniCommandBar.tsx`: Split dialog mount on `isOpen` so closed Spotlight has zero `AudioPlayerContext` subscription overhead; added explicit `Play` button on album/track rows and `Shift+Enter` shortcut (`handlePlayEntity`).
  3. `src/components/CommandBar/OmniCommandBar.test.tsx`: Added unit coverage verifying row click navigates without playback, while Play buttons and `Shift+Enter` invoke playback and close Spotlight.
- **Status:** Verified and merged to `main` for `v0.1.0-rc.6`.

## GitHub #81 — Desktop cannot pair/connect to Playback Engine advertising `queue.play_selection`

- [Issue #81](https://github.com/matbhuvi-tech/Cadence/issues/81)
- **Branch:** `fix/81-allow-underscore-capabilities`
- **Reported behavior:** Pairing Windows Desktop with a newly deployed NAS Playback Engine fails with `Core request or response is invalid or exceeds its limit.`.
- **Root cause:** `parseCoreDescriptor` and `parseCoreV2Descriptor` in `src/core/coreProtocol.ts` rejected underscored capability names (`queue.play_selection` advertised by `core.hello`).
- **Fix:** Updated the shared capability regex (`CORE_CAPABILITY_PATTERN`) in `src/core/coreProtocol.ts` to allow underscores within lowercase capability segments and added unit regression tests in `src/test/testCoreSessionProtocol.test.ts`.
- **Status:** Verified and merged to `main` for `v0.1.0-rc.6`.

## Mobile Catalog Completeness, Navigation, Search, Home & Accessibility (`feat/mobile-catalog-completeness`)

- **Branch:** `feat/mobile-catalog-completeness`
- **Scope:** Completed remaining Cadence Mobile audit & execution plan phases (Phases 6–11).
- **Changes:**
  1. `pwa/src/services/coreRemoteClient.ts` & `pwa/src/types/remote.ts`: Core protocol `v2` negotiation with `v1` fallback, sequential validated continuation pages (up to 1,000 pages), `v2` projection retention across `v1` command replies, and `discNumber` mapping/sorting for multi-disc releases.
  2. `pwa/src/hooks/useCatalogData.ts` & `pwa/src/hooks/useRemoteSocket.ts`: Shared single catalog projection across Home, Library, and Search with Desktop progressive paging, partial-result retry, engine-switch cancellation, Core partial-loading guard on album-wide actions, and per-profile `Recently Opened` history (max 12).
  3. `pwa/src/components/Navigation/TabBar.tsx`, `TopHeader.tsx`, `Home/HomeView.tsx`, `Search/SearchView.tsx`, `Catalog/CatalogView.tsx`, `Catalog/AlbumModal.tsx`: Replaced 2-tab shell with **Home / Library / Search** (bottom bar on `< lg`, left rail on `>= lg`), persistent **Up Next** header button + `QueueView` overlay, data-backed Home shelves, multi-scope Search (`All / Songs / Albums / Artists` with `Play next`, `Add to end`, `Go to album`), Library `Albums / Artists / Composers / Performers` tabs, `>= lg` inline `AlbumDetailPane` master-detail layout, and multi-disc `Disc N` headings.
  4. `pwa/src/components/Connection/DiagnosticsSheet.tsx`, `NowPlaying/NowPlayingView.tsx`, `Queue/QueueView.tsx`, `App.tsx`, & `tests/e2e/core-and-pwa.spec.ts`: Fixed `http://` profiles showing `Local HTTP` instead of `Pinned TLS`, added `Playback position` seek slider aria label, `Escape` key dismissal across dialogs/overlays, short-landscape Now Playing layout, and updated E2E Up Next selector.
  5. `pwa/src/App.test.tsx` & component tests, `src-tauri/src/remote/dist/`, & `reports/mobile-redesign-verification.md`: Added round-trip, safety, security-badge, multi-disc, and accessibility regression tests; rebuilt embedded PWA assets.
- **Status:** Verified and merged to `main` for `v0.1.0-rc.6`.

## GitHub #80 — Preserve upcoming queue entries when playing an album

- [Issue #80](https://github.com/matbhuvi-tech/Cadence/issues/80)
- **Branch:** `fix/80-preserve-upcoming-queue`
- **Reported behavior:** Playing an album can discard previously queued tracks on Core and Desktop.
- **Expected behavior:** The album plays in disc order followed by all previously upcoming entries.
- **Status:** In progress.

## GitHub #78 — Mobile catalog, playback and queue experience

- [Issue #78](https://github.com/matbhuvi-tech/Cadence/issues/78)
- **Branch:** `fix/78-mobile-experience`
- **Reported behavior:** Mobile filters lack desktop facets, selecting a track queues an album, output selection is distracting during UPnP playback, and queue removal is slow and lacks feedback.
- **Status:** In progress; user verification and remaining parity review required.


## GitHub #77 — Curate reports a playback cooldown after reinstall

- [Issue #77](https://github.com/matbhuvi-tech/Cadence/issues/77)
- **Branch:** `fix/77-curate-playback-cooldown`
- **Reported behavior:** Commit Album is blocked after reinstalling Cadence Desktop and reopening it without starting playback.
- **Fix:** Preserve the engine's recorded cooldown deadline across restarts and distinguish paused playback from a timed cooldown in Curate's response.

## Renderer pacing presets and saved settings

- **Branch:** `feat/renderer-pacing-presets`
- **Request:** Provide Ethernet and Wi-Fi recommendations, a seven-field editor, and one saved pacing configuration per renderer and engine.
- **Constraint:** Keep the pacing algorithm unchanged; configuration saves are loaded when the engine starts and require an engine restart to take effect.
- **Status:** In progress.

## Genre filter for Desktop and Mobile

- **Branch:** `feat/genre-filter`
- **Reported behavior:** Catalog filters expose era, format, and language but do not expose genre on desktop or the Mobile Remote PWA.
- **Expected behavior:** Users can select a genre alongside the existing filters on both platforms, see/remove an active mobile genre filter, and clear it with the existing reset actions.
- **Status:** In progress.

## GitHub #72 — Slow desktop album artwork loading

- [Issue #72](https://github.com/matbhuvi-tech/Cadence/issues/72)
- **Branch:** `fix/72-desktop-artwork-cache`
- **Reported behavior:** Album covers load gradually when browsing the desktop library.
- **Status:** Fixed and merged to main. Added persistent SQLite desktop artwork cache in `app_cache_dir` (off music-library drives), configurable memory capacity (default 1,024 entries in Cadence Settings -> Playback Engine), playback-aware concurrency (2 during playback/30s cooldown, 6 when fully idle), transactional engine artwork change log with idle pruning, and event-driven cursor synchronization with stale-cover retention on gaps/offline edits.

## GitHub #71 — Missing panoramic backdrop and no-op Format Backdrop in Tracks view

- [Issue #71](https://github.com/matbhuvi-tech/Cadence/issues/71)
- **Branch:** `fix/71-tracks-view-panoramic-backdrop`
- **Reported behavior:** Album headers in Tracks view do not display the formatted panoramic backdrop, and manually clicking **Format Backdrop** in the overflow menu produces no visual change.
- **Root causes:**
  1. `PanoramicAtmosphericBackdrop.tsx` passes raw `cadence-art://` URLs directly to `usePanoramicBackdrop()` and `resolveMediaUrl()` instead of resolving them through `useResolvedMediaUrl`.
  2. `panoramicBackdropGenerator.ts` (`generatePanoramicBackdrop`) passes raw local paths without `resolveMediaUrl()` and silently resolves to the original `coverUrl` on `img.onerror`.
  3. `VirtualDataTable.tsx` calls `backdropAnalyzer.formatBackdropForRelease()` with an unresolved `cadence-art://` URL, and `backdropAnalyzer.ts` treats the fallback return as a success instead of detecting failure or recognizing `blob:` URLs.
  4. `PanoramicAtmosphericBackdrop.tsx` renders an unquoted `backgroundImage: url(...)` CSS value, which breaks paths containing spaces or parentheses.
- **Status:** Fixed and merged to main.

## Folder evidence for duplicate titles and missing covers

- **Branch:** `feat/folder-evidence-grounded-fallback`
- Repeated suspicious album titles and missing artwork can enter the folder-evidence route. If normal providers fail, the engine can use a configured Gemini Flash-Lite model to propose an album identity supported by Google Search citations.
- If Search is unavailable, the engine can use ordinary Gemini inference to propose a review-only candidate checked against the local track list.
- Blank and Unknown-prefixed album titles can use folder evidence even when cover art is present.

## GitHub #70 — Duplicate cover art & corrupted tag recovery via scan cover-hash detection, folder-path/filename evidence route, and Support/Re-enrich APIs

- [Issue #70](https://github.com/matbhuvi-tech/Cadence/issues/70)
- **Branch:** `fix/70-folder-evidence-enrichment`
- **Reported behavior:** Hundreds of unrelated album folders share identical cover art hashes and corrupted album title tags committed into the audio files by an earlier Curate bug, causing standard enrichment to query poisoned titles (`no_match`) and skip external cover upgrades on `>= 500px` embedded covers.
- **Status:** In progress on `fix/70-folder-evidence-enrichment` (Phase 1: scan cover-hash persistence + backfill, duplicate detection, universal folder-path + filename evidence route, Support/Re-enrich `/v1/core` APIs, and `install-local.sh` for TrueNAS integration testing).

## GitHub #69 — Composer/artist portrait resolution, folder-add seeding, and watched-root tracking

- [Issue #69](https://github.com/matbhuvi-tech/Cadence/issues/69)
- **Branch:** `fix/69-composer-artist-portraits`
- **Reported behavior:** All composers in the Composers tab display monogram initials (`IL`, `AR`, `DE`, etc.) instead of composer portraits or album covers, and Engine Watched Roots only tracks album art coverage without artist/composer portrait indexing or coverage tracking.
- **Root causes:**
  1. Core folder scanning (`library.rs`) and `seed_pending_albums_and_artwork` (`enrichment/schema.rs`) never populated `canonical_artists` or `track_artist_credits` from scanned tracks, and `enqueue_rerun` did not re-queue artists for a watched root.
  2. `CompositeArtworkProvider::fetch_artist_portrait` (`enrichment/providers.rs`) only queried iTunes album covers (no local `artist.*`, Deezer, or Wikimedia/Wikipedia waterfall), and `enrichment/worker.rs` never emitted `enrichment.updated` when artist artwork completed.
  3. Frontend `AlbumCoverGrid.tsx` and `ArtistsView.tsx` ignored backend `canonical_artists` portraits, used raw `<img>` on `cadence-art://` fallbacks (causing immediate `onError` to monograms), and `core_fetch_artwork` / `createBrowserArtworkFetch` lacked `cadence-artist-art://` routing.
  4. `RootEnrichmentProgress` / `EnrichmentStatusResponse` and `StorageManagerModal.tsx` did not track artist/composer portrait counts or coverage.
- **Status:** Implemented on `fix/69-composer-artist-portraits`; awaiting user verification.

## GitHub #68 — Windows release suite packaging fails with relative NSIS paths

- The Windows job built both component installers, then MakeNSIS looked for the relative Playback Engine installer path from the suite script's directory and failed. The suite output path was also relative. [Failed Windows job](https://github.com/matbhuvi-tech/Cadence/actions/runs/46085651100/job/140795216382)
- The release step now uses absolute paths under `GITHUB_WORKSPACE`. The suite builder also resolves caller-supplied paths before invoking MakeNSIS.
- Reproduced the original `no files found` error locally with the existing RC.4 component installers. After the fix, the mixed-path invocation produced the suite from a separate working directory and all three manifest hashes matched. The updated workflow packaging block staged all three installers and wrote a valid suite manifest.
- Implemented on `fix/68-windows-suite-installer-paths`. Hosted release verification is pending. [Issue #68](https://github.com/matbhuvi-tech/Cadence/issues/68)

## Auto-Enrich misses `3 Roses [Hit Music]` while Refresh Evidence finds the soundtrack

- **Reported behavior:** Auto-Enrich finished with `No automatic match` and no cover for the five-track album. Refresh Evidence with the same visible inputs showed the Apple Music artwork and a candidate sequence offset of `+6`. Selected Output remained unchanged.
- **Verified:** The background Apple search omits the storefront. In a live replay its query returned Apple release `1706187378`, while the India storefront also returned `1842076282`, whose credit and genre match the refreshed Apple column. The background artwork fallback rejects both titles because their title distance is `0.7561`, above its `0.25` cutoff.
- **TrueNAS diagnostics (ticket `CAD-20261127-A369`):** The bundle contains the connected TrueNAS engine snapshot, but its log tail and ring buffer were empty with engine logging off. `logs/engine-debug.log` contains local Windows fallback logs. None of the 32 retained TrueNAS scan error paths identifies this album.
- **Status:** Analyzed. The exact background metadata decision remains unverified because the bundle contains no album-level enrichment record.

## GitHub #66 — Updated cover art staged/committed in Curate does not refresh in Album Grid and Detail views

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/66
- **Branch:** `fix/66-artwork-cache-refresh-on-curate-commit`
- **Reported behavior:** After saving/committing new cover art in Curate Cockpit (`Staged in Cache · Custom cover art saved`), navigating back to the Album Grid and Album Detail views still displays the old embedded local cover art (`12B`).
- **Root causes:**
  1. `Library::metadata_changed()` (`src-tauri/src/core_runtime/library.rs`) incremented the catalog revision without clearing `Library::art_cache` / `art_lru` / `art_source_hashes`, and `CoreRuntime::artwork_at()` (`src-tauri/src/core_runtime/mod.rs`) did not flush stale `art_cache` entries when `idle_gate.catalog_dirty_version()` changed, causing `/v1/artwork/<release_id>` to keep serving the stale RAM-cached JPEG and ETag.
  2. `accept_album_proposal()` and `revert_album_to_file_tags()` (`src-tauri/src/core_runtime/enrichment/schema.rs` & `enrichment/mod.rs`) did not enqueue/revert `artwork_queue` or wake the enrichment worker.
  3. Frontend `EngineArtworkCache.getCached()` (`src/services/engineClient.ts`) ignored the `revision` parameter and `invalidate()` without arguments only cleared `miss` entries, while `useResolvedMediaUrl` (`src/components/common/EngineArtworkImg.tsx`) cleared `resolved` before revalidating and `UnifiedCurateCockpit.tsx` did not switch `coverArt.selected` from remote URL to `cadence-art://` after download or allow click-to-adopt on archived Apple evidence cells.
- **Status:** Implemented on `fix/66-artwork-cache-refresh-on-curate-commit`; awaiting user verification.

## GitHub #65 — Protocol v2 catalog hydration degrades to v1 on multi-line lyrics/tags and lacks user-friendly Catalog Health UI

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/65
- **Branch:** `fix/65-v2-catalog-hydration-and-health-ui`
- **Reported behavior:** When Windows Desktop connects to TrueNAS Playback Engine (both on `v0.1.0-rc.4`, commit `cfadb87`, Protocol `v2 rev 2`), Settings -> Playback Engine displays an amber `Update recommended` badge and `Protocol v2 catalog hydration fell back to v1` warning.
- **Root causes:**
  1. `src/core/coreProtocol.ts` validated `track.lyrics` and enriched catalog text fields via `text()`, which rejected any character with `charCodeAt(0) < 32` — including `\n`, `\r`, and `\t`. Any track with multi-line lyrics or tab/newline characters in tags caused `parseCoreV2CatalogPage()` to throw `invalid_payload`, aborting v2 catalog hydration and falling back to v1.
  2. `src/services/coreControllerTransport.ts` silently swallowed the v2 hydration error without recording a user-friendly reason or updating `catalogHealth`.
  3. `src/components/Modals/PlaybackEnginePanel.tsx` mapped `v2_catalog_degraded` to `Update recommended` even when Engine and Core UI builds matched, and had no dedicated `Catalog Health` status indicator.
- **Changes:**
  1. `src/core/coreProtocol.ts`: Allowed `\t`, `\n`, and `\r` in `lyrics` and in v2 enriched catalog text fields while still rejecting NUL and other non-whitespace control characters and keeping v1 strictness intact.
  2. `src/core/buildInfo.ts` & `src/services/coreControllerTransport.ts`: Added structured `CatalogHealth` (`healthy` / `degraded` + plain-language, jargon-free `describeCatalogDegradation()` reasons) and error classification + diagnostic warning log on v2 catalog fallback across activation, reconnect, catalog refresh, and passive sync.
  3. `src/components/Modals/PlaybackEnginePanel.tsx`: Added a `Catalog Health` row showing `Healthy` or `Degraded` (with the plain-language reason when degraded) and separated version compatibility badges from catalog health so matching builds show `Matched` instead of `Update recommended`.
  4. `src/test/testBuildInfoAndCompat.test.ts`: Added unit tests for multi-line lyrics/tag validation, `CatalogHealth` state propagation, and jargon-free degraded reasons.
- **Status:** Implemented on `fix/65-v2-catalog-hydration-and-health-ui`; awaiting user verification.

## GitHub #64 — Watched root shows misleading 100% (0/0 albums) during/before nested subfolder scanning

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/64
- **Branch:** `fix/64-watched-root-scan-album-count`
- **Reported behavior:**
  1. Adding a watched root with leaf album folders nested several levels deep shows `0 tracks`, `Auto-Enrich 100% (0/0 albums) · Art 100%`, and a full green progress bar before/during scanning.
  2. When nothing was playing, Storage Manager showed `Watched Roots: 0`, `Scan: failed · ... · paused during playback/cooldown`, and retained Lofty errors (`Encountered an invalid timestamp`, `Wav: File does not contain a "data" chunk`).
- **Root causes:**
  1. `src-tauri/src/core_runtime/enrichment/schema.rs` (`pct()`) returned `100` when `total == 0`.
  2. `src-tauri/src/core_runtime/windows_engine.rs` (`run_windows_reconcile_loop`) and `src-tauri/src/core_runtime/upnp_session.rs` (`apply_reconcile_probe_to_runtime`) could leave `Activity::Loading` / `Playing` wedged when a track failed before starting or stopped early on the renderer, keeping `!idle` active permanently.
  3. `src-tauri/src/core_runtime/library.rs` blocked `folders.list` when `!idle` (which `StorageManagerModal.tsx` swallowed into `[]` -> `Watched Roots: 0`), unconditionally set `scan.deferred = !idle` on finished scans, rejected a second `folders.scan` with `"Scan already queued"`, skipped updating `last_scanned_timestamp` when any individual file failed, and aborted `Library::open` if a persisted UNC root was offline.
  4. `src-tauri/src/scanner/media.rs` used `ParsingMode::BestAttempt` without `ParsingMode::Relaxed` fallback, dropping tracks with malformed ID3v2 timestamps.
- **Changes:**
  1. `src-tauri/src/core_runtime/enrichment/schema.rs`: `pct()` returns `0` when `total == 0`.
  2. `src-tauri/src/core_runtime/windows_engine.rs` & `upnp_session.rs`: Added startup/early-stop recovery (`RendererEvent::Failed`) and `saw_active`/`stopped_polls` reset on `Resume`/`Seek` so neither Windows Engine nor Linux/TrueNAS UPnP can wedge in `!idle`.
  3. `src-tauri/src/core_runtime/library.rs` & `mod.rs`: Allowed `folders.list` when `!idle` using SQLite-only reads (zero music-drive I/O); gated `scan.deferred` on `!idle && !self.pending.is_empty()`; appended roots in `folders.scan` + remounted persisted SMB shares; updated `last_scanned_timestamp` and online cleanup even on per-file parse errors; tolerated offline absolute roots in `Library::open` / `configure_library`.
  4. `src-tauri/src/scanner/media.rs`: Added `ParsingMode::Relaxed` recovery and tagless fallback across non-DSD formats.
  5. `src/core/coreProtocol.ts`, `src/utils/enginePathDisplay.ts`, `src/components/Modals/StorageManagerModal.tsx`, `src/components/Curate/AutoEnrichmentPanel.tsx`: Added `getRootScanState`, `formatRootEnrichmentHeadline`, `humanizeScanError`, leaf-name display fallback, non-destructive `listFolders()` refresh handling, and active enrichment/artwork queue indicators.
  6. `src-tauri/src/core_runtime/enrichment/tests.rs`, `library.rs`, `scanner/media.rs`, & `src/test/testAutomatedEnrichment.test.ts`: Added unit tests covering all backend and frontend behaviors.
- **Status:** Implemented on `fix/64-watched-root-scan-album-count`; awaiting verification.

## Support & Self-Diagnostics UX Redesign (`feat/support-troubleshooting-ux-redesign`)

- **Reported behavior:** Support & Self-Diagnostics exposed developer jargon (`Webhook Ready`, `Redact OS username`, `Zero-allocation lock-free ring buffer`), presented all three stages simultaneously without visual hierarchy, ignored `doctorReports` / detailed `databaseLineage` metrics in the UI, returned a misleading `NO_OBVIOUS_LOCAL_FAULT` for runtime audio issues, and only allowed fixed dropdown selection.
- **Changes:**
  1. `src-tauri/src/support_bundle.rs`: Rewrote all 16 scenario labels/descriptions into listener-friendly language, added `resolve_scenario_from_input()` keyword matching for custom typed problem descriptions while preserving the user's exact text as `scenario_label`, added `CAPTURE_RECOMMENDED_FOR_ISSUE` hint for runtime capture scenarios, and updated `AUDIO_HYGIENE_GUARD_ACTIVE` copy.
  2. `src/components/CommandBar/DebugDiagnosticsPanel.tsx` & `src/components/Modals/CadenceSettingsModal.tsx`: Redesigned into a progressive 3-stage **Help & Troubleshooting** flow (`01 · Identify the problem` with hybrid Type-or-Select input + Guided Playback Capture, `02 · Diagnostic results` with 5-state System Health Checklist including explicit `Not checked` when unreachable + visual Library Consistency cards, `03 · Still need help? Contact Cadence Support` with redacted preview & consent gating) and moved ring-buffer/webhook controls into **Advanced Diagnostics**.
  3. `pwa/src/components/Connection/DiagnosticsSheet.tsx` & `pwa/src/services/mobileDiagnostics.ts`: Added Type-or-Select custom problem input and plain-language copy parity on Mobile Remote.
- **Status:** Implemented on `feat/support-troubleshooting-ux-redesign`; awaiting user verification.

## GitHub #62 — Mobile playback and queue feedback

- **Issue** [Mobile Remote reports misleading output, connection, and queue errors during playback](https://github.com/matbhuvi-tech/Cadence/issues/62)
- **Branch** `fix/62-mobile-remote-playback-feedback`
- **Output** Core engines without the output-list operation can reject it with `invalid_payload`. The remote keeps the confirmed output visible in read-only mode. Malformed replies still produce a refresh prompt.
- **Track transitions** The remote keeps the previous snapshot through one failed background refresh. A second consecutive failure surfaces reconnect. During engine-reported loading, the queue and mini-player show that the track is starting.
- **Rapid selections** The remote sends one queue jump at a time, skips superseded taps, and retries the latest tap once after a conflict if that queue entry still exists. An entry removed by another controller produces a track-specific message.
- **Verification** Five regressions failed on the original implementation. The targeted Vitest run passed 22 tests after the fix, including the removed-entry case. The existing Playwright suite passed three scenarios, including read-only output and confirmed queue selection at a mobile viewport. Targeted line coverage for the full hook and client was 43.73%. Physical Android and ROSE playback are pending user verification.

## GitHub #58 — Release Rust tests cannot compile the UPnP capture stop test

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/58
- **Branch:** `fix/58-upnp-capture-stop-api`
- **Reported behavior:** The headless release test gate fails with E0599 because `tests/upnp_delivery.rs` calls `DeliveryHistory::stop`.
- **Fix:** Restore `stop` as a wrapper around `stop_at` with the current time. The inspector still uses one timestamp for both freezing and reading its final capture.

## GitHub #54 — Core Engine mode: missing Left Rail artwork dock, Sanctuary Now Playing state, Queue badge count, and Up Next thumbnails

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/54
- **Branch:** `fix/54-core-now-playing-queue-ui`
- **Reported behavior:**
  1. Left Rail artwork dock above the playback controls does not appear during Core Playback Engine playback.
  2. Dedicated Now Playing screen (`SanctuaryListeningLounge`) displays `"No Track Selected"`, `"Unknown Artist"`, `00:00`, and `"Lossless · Output Unavailable"`.
  3. Bottom `NowPlayingBar` Queue button is missing the green upcoming count badge even when tracks are queued.
  4. Right sidebar "UP NEXT" queue rows render broken image icons instead of album cover thumbnails.
- **Root causes:**
  1. `LeftRailArtworkCard`, `SanctuaryListeningLounge`, and the `NowPlayingBar` Queue badge read local-only `AudioPlayerContext` state instead of `EngineControllerContext` (`useEffectiveQueueControl` / `useOptionalEngineController`).
  2. `LeftRailArtworkCard`, `SanctuaryListeningLounge`, and `UnifiedRightSidebar` Up Next rows passed raw `cadence-art://` URLs directly to `<img>` instead of resolving them via `useResolvedMediaUrl` / `EngineArtworkImg`.
- **Fix:**
  1. Wired `LeftRailArtworkCard` (`src/components/LeftRail/LeftRail.tsx`) to `useEffectiveQueueControl()` and `useResolvedMediaUrl()` / `extractEngineArtworkReleaseId()` so the bottom-left artwork dock renders and resolves Core Engine cover art.
  2. Wired `SanctuaryListeningLounge` (`src/components/AudioPlayer/SanctuaryListeningLounge.tsx`) to `useEffectiveQueueControl()`, `useOptionalEngineController()`, `CoreSanctuaryScrubber` (`useCorePlaybackClock`), and `useResolvedMediaUrl()`, displaying Core track/release metadata, connected output status, live elapsed time, and working transport controls.
  3. Updated `NowPlayingBar` (`src/components/AudioPlayer/NowPlayingBar.tsx`) to derive the Queue button badge count and tooltip from `engine.coreUpcomingEntries.length` when `isCoreActive` is true.
  4. Updated `UnifiedRightSidebar` (`src/components/RightPanel/UnifiedRightSidebar.tsx`) Up Next rows to render `<EngineArtworkImg>` (with pending-play cached fallback) instead of raw `<img>` tags.
- **Status:** Implemented on `fix/54-core-now-playing-queue-ui`; unit tests and `npm run build` passed; pending user verification.

## GitHub #50 — Advertise human-readable build identity and prevent silent v2-to-v1 compatibility downgrade

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/50
- **Branch:** `fix/50-build-identity-and-v2-compat`
- **Reported behavior:** Running a newer `cadence-engine` (`8dfc87c`) alongside an older installed `Cadence Core` (`66aace7`) caused all album cover art to disappear in the UI with no error or version mismatch warning, while `/healthz` continued reporting static `"0.1.0"` cached in `node-identity.json`.
- **Root causes:**
  1. `parseCoreCatalogPage()` rejected all 2,787 Protocol v2 tracks containing the newly added `folderPath` / `fileName` keys, and `hydrateCatalogTracks()` silently caught the validation failure and downgraded to Protocol v1 (which omits `hasCoverArt`).
  2. Neither `cadence-engine` / `cadence-headless` nor `Cadence Core` embedded or advertised a live human-readable build identity (`v0.1.0-rc.2 +38 · Nov 20`) or protocol revision, and `PlaybackEnginePanel` / `EngineConnectionGate` had no version comparison or mismatch banner.
- **Fix:**
  1. Embedded compile-time human-readable build identity (`tag +commits · Mon D` + cleaned commit summary) and `CORE_PROTOCOL_V2_REVISION` in both Rust (`build.rs`, `build_info.rs`) and Vite (`vite.config.ts`, `src/core/buildInfo.ts`), advertised from live `/healthz`, `/readyz`, v2 `core.hello`, and mDNS TXT.
  2. Added forward-compatible Protocol v2 descriptor/catalog validation (`parseCoreV2Descriptor`, `parseCoreV2CatalogPage`) that strips/ignores unknown additive fields while preserving strict Protocol v1 contracts and security-forbidden key rejection (`filePath`, `sql`, `password`, `token`).
  3. Replaced silent v2-to-v1 downgrades with `evaluateEngineCompatibility()` surfacing non-blocking compatibility warnings in `App.tsx`, `PlaybackEnginePanel.tsx`, and `EngineConnectionGate.tsx` alongside Core vs Engine build labels.

## GitHub #49 — Commit Album fails with Access Denied on Windows/SMB and disconnects Windows & Linux Playback Engines

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/49
- **Branch:** `feat/automated-metadata-enrichment`
- **Reported behavior:** Clicking **Commit Album** on SMB-backed WAV tracks left the Windows Playback Engine disconnected in the UI and failed to write tags (same control-loop blocking and permission behavior affects writable Linux Playback Engines over CIFS/NFS).
- **Root causes:**
  1. `curate.rs` kept `target.source` / `_parent` handles open across `atomic_replace()` (`fs::rename`), triggering Windows/SMB `Access is denied (os error 5)`, and required strict permission cloning on remote filesystems.
  2. `dragonfish.rs` executed `execute_pending_curate_jobs_at()` synchronously inside the single-threaded HTTP control dispatcher under `runtime.lock()` while inserting 2× full-track BLOBs per file into `remote_curate_journal`, starving localhost HTTPS requests past `remote.rs`'s 15s timeout and leaving ~590 MB of orphaned BLOBs when `atomic_replace()` failed.
  3. Even with `CurateJobWorker` backgrounded, `curate.dry_run` and `curate.approve` still ran synchronously inside `run_control_listener_loop` under `runtime.lock()`, and each operation read the full audio file over Wi-Fi SMB twice while `CurateJobWorker` concurrently began writing earlier tracks — blocking TLS/HTTPS control requests (`session.snapshot` / `/healthz`) past `remote.rs`'s 4s connect timeout mid-album and disconnecting the Engine.
- **Fix:**
  1. Dropped open file/dir handles before `atomic_replace()`, made SMB/CIFS/NFS permission copy best-effort, and added bounded Windows rename retries.
  2. Replaced 2× full-file SQLite BLOB journaling with lightweight `result_file_sha256` crash-recovery tracking plus automatic pruning/WAL checkpoint of orphaned `remote_curate_journal` rows.
  3. Extracted idle/cooldown-gated `CurateJobWorker` (`cadence-curate-writer`) and non-blocking `cadence-curate-prep` (`curate.dry_run` / `curate.approve`) background workers off `run_control_listener_loop` for both Windows (`WindowsEngineNode`) and Linux (`DragonfishNode`) engines so `/v1/core`, `/healthz`, `/v1/events`, and playback controls remain responsive (`curate.*` HTTP timeout raised to 90s; live `Queuing X/Y…` progress added in Desktop Curate).
  4. Added verified `(size, mtime_ns)` dry-run stat caching on `remote_curate_drafts` (`>= 1 MiB`) so `approve_draft` skips redundant second SMB full-file reads, plus a 1.5s `CuratePrepGuard` settle yield so `CurateJobWorker` waits until multi-track queuing finishes before starting SMB writes.

## GitHub #48 — Album Art Pipeline: Import competence, playback browse throttling, 100K+ scale, PWA parity, and auto-migration

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/48
- **Branch:** `fix/48-album-art-pipeline`
- **Reported behavior:**
  1. Album art differs between installed Windows app and `npm run tauri:dev`.
  2. Many albums fail to display cover art after import/scan.
  3. Migration from V1 Desktop DB (`%APPDATA%`) to V2 External Playback Engine (`%LOCALAPPDATA%\CadenceEngine`) loses cover art or requires manual CLI flags.
  4. Users browsing their collection (genres, composers, albums) while music is playing hit `503 deferred_until_idle` blank covers that never retry, while Mobile Remote PWA shows a flat text track list without album art in Core mode.
- **Root causes:**
  1. `core_runtime/library.rs` only matches 5 lowercase filenames (`cover.jpg`, `cover.png`, `folder.jpg`, `folder.png`, `front.jpg`), ignores `PictureType::CoverFront`, caps source images at 4 MB, and re-encodes artwork on every track of an album.
  2. `enriched_tracks()` derives `hasCoverArt` only from `tracks.has_embedded_art` instead of `engine_artwork` presence.
  3. `Library::artwork()` blocks read-only SQLite `engine_artwork` lookups during playback/cooldown on RAM cache misses, wipes the entire 32 MB cache on overflow or revision change, and `EngineArtworkImg.tsx` never retries after `503`.
  4. `self.pending` uses breadth-first traversal with a 100,000 hard limit, and `EngineArtworkImg` lacks viewport `IntersectionObserver` lazy loading.
  5. Mobile PWA uses legacy `/api/remote/library/artwork/{id}?token=...` and flat track rows in Core mode, while `dragonfish.rs` `/v1/artwork/{id}` does not strip query strings or resolve track IDs.
  6. `WindowsEngineNode::bootstrap()` does not auto-run `migrate_legacy_desktop_db()` when `cadence.db` is absent/empty, and `migration.rs` drops `releases.front_cover_url` and `backdrop_url`.

## GitHub #47 — Windows Desktop intermittently misses Playback Engine at startup

- Reported behavior. Cadence Desktop and the Windows Playback Engine require repeated restarts before connecting. Expected behavior is for Desktop to connect to the previously paired engine once it is ready, regardless of launch order.
- Source findings. Desktop tries saved profiles once, then lists discovery results. The engine publishes localhost pairing metadata after TCP bind and before its HTTPS control loop starts. LAN discovery can retain the LAN URL for a same-machine engine, and the startup gate's discovered-engine selection drops the available certificate fingerprint and pairing token.
- Live observation. The already-running installed engine responded to loopback `/healthz` with an engine ID matching the local pairing file. The failing startup sequence was not reproduced. No processes were restarted.
- Fix. Saved, fingerprint-pinned loopback profiles receive up to four HTTPS readiness probes. Discovery verifies localhost over HTTPS before adding the endpoint. Desktop offers Retry, Switch Engine, and Connection Details, and removes the persistent catalog banner.
- Startup splash. Keep the existing logo and floating embers visible while connecting, display the engine and attempt number below the logo, and share the initial connection promise across Strict Mode effect replays.

## GitHub #29 — Windows RS130 DSD256 stuttering over Wi-Fi

- Branch: `fix/29-windows-rs130-pacing`. Windows now selects a built-in RS130 profile from the renderer description. It caps RS130 pre-roll at 512 KiB, targets a 1.2-second initial lead and cruises at 1.000×. Set `CADENCE_UPNP_PACING=generic` before launching the engine to compare with the prior policy on the same network. Profile selection requires no JSON file.
- Regression evidence. The profile-selection test failed to compile before the helper existed (`7f4e928)), then all 14 UPnP tests and all 75 optimized Windows engine library tests passed with the implementation (`3aac430`). The Windows Engine NSIS installer built successfully. Coverage percentage was not measured.
- Hardware evidence. The existing QA client reached the installed engine and found a paused session. The queue and process were preserved. Physical Wi-Fi DSD256 and PCM listening, track transitions, and resource and network measurements remain pending. The QA client verifies playback start but cannot detect audible stutter.
- Follow-up Wi-Fi test failed audibly. A filtered Windows-side TCP capture from the installed candidate recorded 43.28 seconds of media and 1.832 MB/s of ACK advancement against the 2.822 MB/s stereo DSD256 payload rate. The repeated 1448/1448/1200-byte TCP payload pattern corresponds to 4 KiB writes. The largest sender gaps occurred with roughly 34–37 KB outstanding and the peer's raw advertised window near its observed maximum. The capture showed 157 flagged retransmissions, no zero-window advertisements, and an ACK RTT p95 of 45.6 ms. The trace started mid-connection, so absolute window scaling is unknown. This establishes a sustained delivery deficit and supports testing the small in-flight data limit under Wi-Fi ACK delays. Chunk size has not been isolated. The original session was returned to pause after capture.
- History comparison. Commit `2ad1b13` already used 4 KiB DSD256 writes and a 32 KiB steady send buffer, with a documented 60-second RS130 Wi-Fi run and zero write or scheduling stalls. It used 1 MiB pre-roll, 1.18× fill and 1.08–1.12× adaptive overfeed. Commit `3aac430` changed the RS130 pre-roll and pacing policy while retaining the Windows chunk size and socket configuration. Linux Core also selects 4 KiB for DSD256 but uses its own socket accounting, timing and TCP feedback. The existing generic switch is the first comparison to run on the current binary. It isolates the profile collectively, including its startup changes, from the engine and chunk size.
- Rollback. The Windows UPnP pacer from `2ad1b13` is the baseline previously tested over Wi-Fi. Reverted the experimental 1× RS130 profile and its selection test, restoring the pre-experiment engine source at `de2e328` including locked-track admission. All 74 optimized Windows engine library tests passed and the NSIS engine installer built. The installed engine still has a paused session, so installation and a fresh RS130 Wi-Fi listening test are pending.
- Resolution & 9-Capture Experiment (`feat/dsd-wifi-sndbuf-headroom`, documented in [WINDOWS_UPNP_PACER_WIFI_DSD256_EXPERIMENT.md](../../docs/designs/WINDOWS_UPNP_PACER_WIFI_DSD256_EXPERIMENT.md)):
  1. Raised `MAX_SOCKET_SNDBUF_BYTES` to `512 KB` (`288–304 KB` steady `SO_SNDBUF` for DSD256 while keeping Redbook CD at `32 KB`) and restored `16 KB` chunk framing (`calculate_pacing_chunk_bytes`) in `src-tauri/src/audio/stream_tuning.rs`, while capping `low_wnd_floor` (`<= 64 KB`) and `sndbuf_margin` (`<= 32 KB`) in `src-tauri/src/audio/upnp_pacer.rs`.
  2. Fixed multi-strike soft-ceiling lockout in `src-tauri/src/audio/upnp_pacer.rs` (`rwin_reopened_since_strike` gating so a single 6-second full-buffer RWIN episode counts as 1 strike rather than 5 cascading strikes that crush `soft_ceiling_mult` to `1.010×` for 11 minutes) and unlocked immediate `1.08×–1.12×` refill whenever a Wi-Fi stall (`LinkCongestion` / `AmbiguousWriteStall`) or `> 400 ms` cushion drop from `peak_lead_ms` (`>= 500 ms`) occurs with an open receiver window (`snd_wnd > 128 KB`).
  3. Wired Windows `%LOCALAPPDATA%\CadenceEngine\renderer-profiles.json` startup loading (`UpnpManager::load_windows_renderer_profiles`) and cross-process `/v1/core` `player.upnp_pacer` toggle (`windows_engine.rs`, `commands/audio.rs`, `CadenceSettingsModal.tsx`), and verified in `try8.pcapng` (`209.5s`, `653.0 MB` `12.288 MHz` DSD256 to `FIN`) with `+2,155 .. +2,793 ms` sustained RS130 cushion, `0` TCP Zero-Windows, and `0` audible stutters.

## GitHub #42: Linux Core DSD256 stuttering caused by `tcpi_rcv_space` substituted for `tcpi_snd_wnd` in `CorePacer`

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/42
- **Branch:** `fix/42-linux-dsd-stutter-tcp-info`
- **Reported:** While playing DSD256 through TrueNAS `Music Room Core` → HiFi ROSE RS130 → T+A DAC 200, playback suffers frequent audible stutters, whereas Windows UPnP playback was stutter-free.
- **Cause:**
  1. In `src-tauri/src/core_runtime/upnp_session.rs`, `query_socket_tcp_info` defined a truncated `KernelTcpInfoPrefix` ending at `tcpi_total_retrans` and passed `info.tcpi_rcv_space.max(65_536)` as `tcpi_snd_wnd`.
  2. Live `ss -tin` telemetry on TrueNAS (`192.168.1.10:18890 -> 192.168.1.20:52896`) showed RS130's real `snd_wnd = 1,476,992` bytes while the server socket's `rcv_space = 14,480` bytes (clamped to `65_536`).
  3. Because `steady_sndbuf * 2 = 65_536` for bitrates `> 160 KB/s`, `sample.snd_wnd <= low_wnd_floor` (`65_536 <= 65_536`) evaluated `true` on every `200 ms` `TCP_INFO` probe, immediately aborting `InitialFill` (`1.180x`) and trapping steady-state streaming in `FlowSuppressed` (`0.995x`), draining the `512 KiB` (`185.7 ms` DSD256) pre-roll.
- **Fix:**
  1. Updated `query_socket_tcp_info` in `src-tauri/src/core_runtime/upnp_session.rs` to read `libc::tcp_info` up to the kernel-returned `len` (guarded by `core::mem::offset_of!`), extracting the real `tcpi_snd_wnd`, `tcpi_min_rtt`, and `tcpi_bytes_retrans`.
  2. Added regression tests for Linux `tcp_info` length handling, genuine `snd_wnd == 0` preservation, live loopback `query_socket_tcp_info`, and open-window DSD256 `CorePacer` behavior.
- **Status:** Implemented locally; awaiting TrueNAS release-build verification.

## Feature: Optional Linux Cadence Core

- Requested: 2026-11-15. Preserve standalone Windows Cadence while optionally using a headless Linux UPnP engine on TrueNAS, controlled by Windows and Android.
- Design and phase ledger: [Optional Linux Cadence Core](../../docs/designs/OPTIONAL_LINUX_CORE.md).
- Branch: `feat/linux-core-phase-10-release-qualification` (current fix branch: `fix/38-core-format-and-play-connection`).
- Status: Phases 1–10 implemented; `#37` verified on TrueNAS (1,886 tracks imported); [#38](https://github.com/matbhuvi-tech/Cadence/issues/38) and [#39](https://github.com/matbhuvi-tech/Cadence/issues/39) fixed and awaiting user verification.

## GitHub #38 & #39: Core tracks shown as FLAC Core Stream & clicking Play on multi-track album triggers 'Connection lost'

- **Links:** https://github.com/matbhuvi-tech/Cadence/issues/38, https://github.com/matbhuvi-tech/Cadence/issues/39
- **Reported:** While testing live TrueNAS Dragonfish Core (`192.168.1.10:4040`), all 1,886 NAS tracks rendered as `FLAC · Core Stream` with global catalog index numbers (`199`, `200`, `201`) instead of `WAV 16-bit / 44.1 kHz` and album track numbers, and clicking Play on `Delhi - 6` immediately showed `Music Room Core: Connection lost. Playback may still be continuing.` while Core stayed running at `revision: 0`.
- **Causes:**
  1. `CatalogTrack` / `load_catalog_projection` omitted `format`, `sample_rate`, `bit_depth`, `track_number`, `disc_number`, and `release_year`, and `mapCoreCatalogToUi` hardcoded `format: 'FLAC'`, `sampleRateStr: 'Core Stream'`, and `trackNumber: index + 1`.
  2. `dragonfish.rs` (`admit_requested_tracks_for_v1_command`) admitted only `entries[0..2]` on `queue.replace` (and skipped `queue.control` `next`/`previous`/`jump`), whereas `core_runtime/mod.rs` (`rejects_unadmitted_target`) rejected any `queue.replace` containing unadmitted entries `>= 2` with `not_ready`, and `coreControllerTransport.ts` mapped `not_ready` into `Connection lost`. Control timeouts (`5000 ms`) were also tight for larger ZFS `mlock` reads.
- **Fix:**
  1. Extended `CatalogTrack` and `CoreCatalogTrack` (Desktop + PWA) with optional metadata fields (`format`, `sampleRate`, `bitDepth`, `trackNumber`, `discNumber`, `releaseYear`) projected at startup/idle in `load_catalog_projection` and formatted in `mapCoreCatalogToUi` and `mapCoreSnapshotToPwa`.
  2. Scoped `rejects_unadmitted_target` `queue.replace` idle admission checks to the initial playback entry (matching bounded `LockedBytesArena` lookahead), added `queue.control` target admission and single-track lookahead fallback in `dragonfish.rs`, preserved connected state on Core operational errors (`not_ready` / `invalid_payload` / `unsupported_capability`), and raised `/v1/core` command timeouts to `15s` (`10s` socket I/O in `dragonfish.rs`).
- **Verification:** Passed `core_dragonfish_packaging_test` (9/9), `core_headless_test` (7/7), `core_session_test` (24/24), `core_snapshot_import_test` (5/5), `core_upnp_session_test` (5/5), `core_remote_curate_test` (5/5), `lib` unit tests (6/6), TypeScript Core suites (47/47), `npm run build`, and `npx oxlint`.
- **Status:** Awaiting TrueNAS container rebuild + Windows installer live verification.

## GitHub #37: Snapshot import fails with 'no such column: id' on legacy playlist_tracks schema

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/37
- **Reported:** Running `cadence-headless --import-snapshot` on TrueNAS against an exported Windows `cadence.db` failed with `no such column: id in SELECT playlist_id, track_id, position, added_at FROM playlist_tracks ORDER BY id ASC`.
- **Cause:** Real long-lived Windows `cadence.db` instances created before `playlist_tracks` gained an `id` column use `PRIMARY KEY (playlist_id, position)` without an `id` column, whereas `src-tauri/src/core_runtime/migration.rs` sorted `playlist_tracks` by `id`.
- **Fix:** Ordered the query by `playlist_id ASC, position ASC` in `src-tauri/src/core_runtime/migration.rs` and added a legacy-schema regression test in `src-tauri/tests/core_snapshot_import_test.rs`.
- **Status:** In progress on `fix/37-snapshot-import-playlist-tracks-order`; pending live TrueNAS import verification.

## GitHub #35: Enriched artist editorial profile (bioSummary, etc.) not persistent across navigation & bio text truncation

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/35
- **Reported:** When clicking "Enrich Profile" on an artist detail page (e.g., Ilaiyaraaja), the biography and era appear, but navigating away and returning causes the bio to disappear. Additionally, the biography text in the artist hero is hard-truncated to 3 lines (`line-clamp-3`) with no way to read or expand the full biographical details.
- **Cause:**
  1. `canonicalArtistsMetadataCache` in `src/services/sqliteLibraryService.ts` only stored `portraitUrl`, `portraitStatus`, and `eraActive`, omitting `bioSummary`, `primaryRole`, `mbid`, and `appleArtistId`.
  2. `sqliteLibraryService.getCanonicalArtistDetail(...)` reconstructed the artist object from in-memory releases/tracks and only picked up `portraitUrl` and `eraActive` from the cache, leaving `bioSummary` undefined.
  3. `sqliteLibraryService.updateArtistEditorialProfile(...)` forwarded to Tauri IPC but never updated `canonicalArtistsMetadataCache`.
  4. In `src/components/CenterStage/ArtistsView.tsx`, if audio was playing during enrichment, the write was completely skipped without an idle queue mechanism.
  5. The hero bio paragraph had a fixed `line-clamp-3` constraint without an expandable toggle (e.g., "Read more" / "Show less").
- **Fix:**
  1. Expand `canonicalArtistsMetadataCache` in `sqliteLibraryService.ts` to cache the full editorial payload (`bioSummary`, `eraActive`, `primaryRole`, `portraitUrl`, `mbid`, `appleArtistId`, etc.).
  2. Update `getCanonicalArtistDetail` to merge all cached editorial properties (including `bioSummary`) onto the artist entity.
  3. Ensure `updateArtistEditorialProfile` immediately updates the cache in addition to persisting to SQLite.
  4. In `ArtistsView.tsx`, handle playback-active states cleanly by queuing/scheduling the editorial write for idle transport or persisting asynchronously without blocking audio streaming.
  5. Add an interactive expandable bio toggle ("Read more" / "Show less") with clean Apple HIG typography so users can expand truncated artist biographies.
- **Status:** In progress on `fix/35-persist-enriched-artist-profile`.

## GitHub #34: Clicking album cover art in Listen workspace navigates to Curate instead of album drill-down

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/34
- **Reported:** Clicking in the middle of an album cover art card in the Listen workspace (`Albums` Cover Grid) navigates to the Curate workspace instead of opening the Listen workspace album drill-down view.
- **Cause:** `handleSelectAlbumCard` in `src/components/CenterStage/AlbumCoverGrid.tsx` called `setSelectedAlbumId(album.id)` and also called `onInspectRelease(album.release.id)`, which invokes `handleInspectRelease` in `src/App.tsx` and switches `topMode` to `'curate'`.
- **Fix:** Removed the `onInspectRelease(album.release.id)` call from `handleSelectAlbumCard` so clicking an album card opens the in-place Listen workspace album drill-down, while the dedicated Curate hover button (`SlidersHorizontal`) and drill-down "Edit Metadata" button continue to route to Curate.
- **Status:** Implemented on `fix/34-album-cover-click-listen-drilldown`; pending user verification.

## GitHub #31: Apple & MusicBrainz return parse_error in packaged desktop builds and discard successful Gemini AI results

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/31
- **Reported:** Curate Steer Providers refresh shows `Apple · parse error (3 ms · HTTP 200)` and `MusicBrainz · parse error (3 ms · HTTP 200)`, marks the run `failed`, and leaves `Gemini AI Master` at `—` despite `Gemini AI · success`.
- **Cause:**
  1. `fetchItunesAlbumCandidate` and `fetchMusicBrainzReleaseCandidate` called `/api/itunes-search` and `/api/musicbrainz-search`, which exist only as Vite dev-server middleware; in packaged Tauri builds, the app origin returns `index.html` (HTTP 200) in ~3 ms, causing `response.json()` to throw `SyntaxError`.
  2. `resolve2of3ReleaseConsensus(..., refresh = true)` passed `requireResponse: true` on Apple and re-threw `apple.reason` unconditionally, discarding `aiMasterResult` before `setAlbumItems` could apply it.
- **Fix:**
  1. Added native Tauri commands `search_itunes_metadata`, `search_musicbrainz_metadata`, and `cancel_provider_request` in `src-tauri/src/commands/metadata_providers.rs`, routed via `fetchProviderEndpoint` when `tauriBridge.isTauri()` is true.
  2. Updated `resolve2of3ReleaseConsensus` and `UnifiedCurateCockpit.tsx` to preserve available Gemini AI / peer-provider results when one provider fails, while still failing when all remote sources fail.
  3. Recorded `errorMessage` on failed provider attempts in `fetchCurateCandidate`.
- **Status:** Implemented on `fix/31-curate-desktop-providers`; pending user verification.

- **Reproduction:** In the main desktop window, the Left Rail sidebar under "STORAGE MOUNTS" renders a button with the arbitrary first mount name ("Drive E: [4]"). Clicking it unexpectedly opens a global modal titled "Library & Storage Management" which controls all mounts and watched folders. In that modal, the telemetry bar displays internal SQLite details ("Native SQLite WAL Active"), the body has a static educational banner ("Non-Destructive Library Integrity Guarantee"), and the footer shows the raw file path "Database location: %APPDATA%/com.cadence.core/cadence.db".
- **Resolution:**
  1. In `LeftRail.tsx`, rename the section header to `STORAGE` and label the button clearly as `Storage & Folders`, providing a predictable management target.
  2. In `StorageManagerModal.tsx`, update modal title to `Storage & Library Folders` and subtitle to describe managing storage roots, watched folders, and disk health.
  3. Remove the internal "Native SQLite WAL Active" pill from the top telemetry bar.
  4. Remove the static "Non-Destructive Library Integrity Guarantee" instructional callout.
  5. Remove the raw database path from the footer, providing a clean Apple HIG-aligned modal.
- **Status:** Resolved and verified by user. [GitHub issue #20](https://github.com/matbhuvi-tech/Cadence/issues/20)

## Issue #19 — Unfreeze artwork indexing worker and retire redundant Audit first-class navigation

- **Reproduction:** Ingest a music library containing both un-cached artist portraits and embedded album covers. Once artist portraits finish syncing, background artwork indexing stalls permanently at partial progress (e.g. 130/381 scanned) reporting "Idle: All artist portraits synchronized" while remaining marked "Active". In the UI, "Audit & Hygiene" exists as an over-promoted ⌘3 mode and Left Rail entry with conflicting defect numbers (130) compared to Curate & Metadata Cockpit (222 P0 / 922 total defects), creating contradictory stories and fractured mental models.
- **Diagnosis:** In `src-tauri/src/maintenance/worker.rs`, when `pending_count == 0` for artist portraits, an early `continue;` statement short-circuits the maintenance loop before reaching `process_next_artwork_item()` or `process_next_fingerprint_item()`. Meanwhile, `MaintainCockpit.tsx` operates on a legacy audit service detached from Curate's authoritative P0–P3 priority engine, duplicating triage, commit, and storage hubs.
- **Resolution:**
  1. Fix the maintenance worker loop in `src-tauri/src/maintenance/worker.rs` so artist portrait completion transitions cleanly to artwork indexing and acoustic fingerprinting without short-circuiting, while strictly preserving audio-idle playback guards and thread pacing.
  2. Simplify primary navigation in `App.tsx` and `LeftRail.tsx` around Listen (⌘1) and Curate (⌘2), retiring Audit as an over-elevated first-class mode and cleaning up the Left Rail.
  3. Ensure the top bar `ActivityPill` remains interactive and visible whenever background indexing or maintenance tasks are running.
- **Status:** Resolved and verified by user. [GitHub issue #19](https://github.com/matbhuvi-tech/Cadence/issues/19)

## Issue #18 — Refactor Activity Center popover: remove obsolete jargon, contextualize Gemini AI, and refine scan trigger UX

- **Reproduction:** Add a new library mount or trigger a scan on a folder. The full 440px Activity Center popover immediately forces itself open over the UI. It displays developer-centric labels ("Lofty Tags", "SQLite FTS") across pipeline stages that don't match the modern streaming architecture, and it prominently renders a Gemini AI Cloud Pipeline bento even when Gemini is completely idle during local file ingestion, causing confusion about local audio privacy.
- **Resolution:**
  1. Do not aggressively force the full popover open when starting a library scan in `App.tsx`; instead, notify via toast and allow the user to view progress via the existing top bar `ActivityPill`.
  2. Modernize the stage pills in `ActivityCenterPopover` with user-centric, clean labels ("Discovery", "Tags & Metadata", "Database Index", "Audio & Art") that accurately map to scanner and maintenance states.
  3. Contextualize the Gemini AI section so it only displays when AI requests are active, cooling down, rate-limited, or when specifically monitoring AI operations, keeping local scans clean and focused.
- **Status:** Resolved and verified in commit `b19e1d5`. [GitHub issue #18](https://github.com/matbhuvi-tech/Cadence/issues/18)

## Issue #15 — Gemini API calls always return 429 when Google Search grounding quota is exhausted

- **Reproduction:** Open Curate and refresh/resolve an album using a Gemini API key whose Google Search Grounding (`google_search`) quota is 0 or exhausted while standard `generateContent` quota is healthy. Every call fails with `Gemini request failed (429)`.
- **Diagnosis:** `resolve_operation` in `src-tauri/src/commands/gemini_config.rs` sets `use_grounding = true` whenever `userSearchQuery` or `referenceUrl` is present. `generate` only attempted grounded requests (`tools: [{"google_search": {}}]`) across candidate models and never fell back to ungrounded JSON inference. Additionally, upstream `429` responses for `google_search` omit `QuotaFailure` details (`violations` is empty), so `record_block` did not record the project-level `grounding` cooldown.
- **Resolution:** Record `state.grounding` when a grounded request returns `429` without model/project-spend `QuotaFailure` violations, and iterate over `&[true, false]` in `generate` when `use_grounding` is requested so blocked or rate-limited grounding automatically falls back to ungrounded JSON inference (`responseMimeType: "application/json"`).
- **Status:** Pending user verification. [GitHub issue #15](https://github.com/matbhuvi-tech/Cadence/issues/15)

## Issue #14 — Saved Apple track candidates disappear after reopening Curate

- **Reproduction:** Refresh Apple evidence, save the draft, and reopen the album. Evidence History lists returned tracks while the Apple Music Track column is blank.
- **Resolution:** Display archived candidates using the saved track mappings. New evidence records Apple track IDs. Older records use a unique saved Apple track position within the recorded release. Conflicts are labelled for review, and archived rows are read-only.
- **Verification:** The restore regression passed with all 41 Curate checks and the production build. The affected album's saved evidence contains seven inferred and two conflicted mappings that can be restored. The evidence service had 96% line coverage. Live desktop verification remains pending.
- **Status:** Pending user verification. [GitHub issue #14](https://github.com/matbhuvi-tech/Cadence/issues/14)

## Issue #13 — Malformed WAV timestamps leave Curate commits waiting

- **Reproduction:** Queue Curate writes for WAV tracks with a malformed embedded date, then stop playback. The first three attempts report an invalid timestamp and later items stay pending.
- **Diagnosis:** The timestamp error occurs while Lofty reads the staged copy. The worker counts file-level tag errors toward mount isolation.
- **Resolution:** Repair supported malformed WAV date frames on the staged copy when the confirmed payload contains a replacement year. Verify the replacement before the atomic swap. Count storage connection and device availability errors toward mount isolation.
- **Verification:** The native WAV regression reproduced three tag failures leaving two items waiting. It now verifies the replacement dates, preserved artist credit, intact originals for files without replacement dates, and continued processing on the same mount. All 32 focused native checks passed. Rust line coverage and live desktop QA were unavailable.
- **Status:** Pending desktop verification. [GitHub issue #13](https://github.com/matbhuvi-tech/Cadence/issues/13)

## Gemini quota monitoring and model fallback

- **Reproduction:** Return a 429 from the preferred Gemini model, then submit another request. The previous implementation tried the same model again and the Activity Center only showed fixed local pacing.
- **Change:** Both backends now share quota cooldowns across requests, respect Google retry hints, and route to eligible Flash-Lite models. The Activity Center shows the in-flight or last successful model and any active cooldowns. Interactive Curate evidence can use two upstream attempts, while automatic provenance retains a one-attempt budget.
- **Verification:** The mocked provider budget test reproduced the reuse of a throttled model and now covers fallback, actual model telemetry, concurrent project throttling, and queued cancellation. Rust tests cover Pacific midnight across daylight saving, alias quota scope, and grounding quota isolation.
- **Status:** Pending desktop verification.

## Issue #12 — Missing Gemini errors and provenance details

- **Reproduction:** Refresh an album when Gemini fails. Evidence History includes Apple and MusicBrainz but omits the AI attempt and error.
- **Resolution:** Record Gemini attempts before the compilation resolver handles errors. Store measured timing, available HTTP status and model metadata, safe error text, and the returned track proposals. Evidence History expands successful AI results and selects the newly saved run after refresh.
- **Verification:** The failure regression first recorded zero attempts. Five focused cases now cover HTTP errors, native rejection strings, timeouts, network failures, cancellation, malformed/empty responses, and successful proposal details. Browser fixtures verified a visible 429 error and expandable successful results. The SQLite fixture verified that both failure details and successful proposals survive reopening the database.
- **Status:** Pending user verification. [GitHub issue #12](https://github.com/matbhuvi-tech/Cadence/issues/12)

## Issue #11 — Edit Metadata opens the wrong completed album

- **Reproduction:** Open a previously completed album in Listen and click **Edit Metadata** in its detail view. Curate can open another album from the queue.
- **Cause:** The detail action did not opt into reopening a completed review, so Curate excluded its target.
- **Resolution:** Reopen completed reviews in the shared metadata-edit handler, using the requested release ID and the existing mechanism for superseding prior commit rows.
- **Browser regression:** Serve `tests/fixtures/curate/edit-metadata-navigation.html` with Vite. Open Dil Se, return to Listen, then click **Edit Metadata**. Before the fix, Curate selected Delhi-6. After the fix, Selected Output showed Dil Se and its tracks.
- **Status:** Browser fixture verified. Desktop verification pending. [GitHub issue #11](https://github.com/matbhuvi-tech/Cadence/issues/11)

## Issue #10 — Curate refresh skips Apple track lookup

- **Reproduction:** Refresh evidence for an Apple match while the refresh allocates one Apple call. The saved result shows the album with zero tracks.
- **Resolution:** Use a 12-call budget for explicit refresh, reserve the Apple track lookup after a match, and make Apple rate-limit waits cancellable. Leaving the album cancels its refresh.
- **Status:** Pending desktop verification. [GitHub issue #10](https://github.com/matbhuvi-tech/Cadence/issues/10)

## Issue #9: Curate evaluation fails on the early identity schema
- **Reproduction:** Open an existing database created by an early Identity foundation build, select Sivaa, and refresh evidence. Identity lookup fails before provider retrieval.
- **Fix:** Migrate the missing identity column at startup while preserving existing identity rows. Show which step failed in the evaluation badge tooltip.
- **Status:** Verified by the user on 2026-11-06. [GitHub issue #9](https://github.com/matbhuvi-tech/Cadence/issues/9)

## Curate identity foundation
- **Scope:** Persist release edition, disc, local track lineage, source-group candidates, provider mappings, and independent revisions.
- **Status:** Implemented and user-verified on 2026-11-06. See the [Milestone A checkpoint](../../docs/designs/CurateArchitecture.md#milestone-a-implementation-checkpoint).

## Curate queue includes albums after a human commit
- **Expected:** A successfully committed album stays out of both Curate queues and the badge count. Explicit metadata edits in Listen reopen the selected review.
- **Status:** Implementation pending verification.

## Issue #3: Missing File Name in Curate Local File Column
- **ID:** #3
- **Title:** fix(curate): display filename under local track artist and preserve filepath in consensus
- **Description:** In Curate -> Tier 2: Guided Reconciliation, the file name was missing under the local track name and local track artist in the `#Local File` column because `federatedResolvers.ts` dropped `filePath` from `trackStates`, causing the file name to disappear once consensus arrived. Additionally, the folder name was unnecessarily repeated even though it was already presented in the header.
- **Resolution:**
  - Added `fileName` to `TrackCandidateState` in `types.ts`.
  - Updated `federatedResolvers.ts` to propagate `filePath`, `fileName`, and format details in consensus results.
  - Implemented `mergeConsensusTrackStates` in `UnifiedCurateCockpit.tsx` to prevent consensus resolution from overwriting local file paths.
  - Rendered `effectiveFileName` with `FileText` icon under the local artist credit in the `#Local File` column.
- **Status:** Verified and Fixed.

## Issue #4: Curation Decision Trace Persistence, Spotify Direct Grounding, and Telemetry Links
- **ID:** #4
- **Title:** feat(curate): Curation decision trace feedback, Spotify direct embed parser, and diagnostic telemetry links
- **Description:**
  1. Steer provider fetches had up to 10 seconds of black-box latency without user progress indication.
  2. Navigating between albums in Curate lost the curation rationale and decision trace state because TypeScript model field names did not align with Serde Rust struct attributes.
  3. Pasting Spotify grounding URLs (e.g. `https://open.spotify.com/album/4q3WAYKvVyEYo4P5gOV10m`) failed to populate the AI Master column because standard SPA scraping was blocked without auth.
  4. MusicBrainz release links in the Diagnostic Telemetry table returned HTTP 400 because non-UUID title strings were being passed to `/release/<id>` endpoints.
- **Resolution:**
  - Added `SteerProgressBar` and slide-over `CurationDecisionTraceDrawer` with progressive disclosure.
  - Aligned Rust and TypeScript models (`headline_summary`, `field_traces`, `candidate_telemetry`, `duration_ms`) and enabled atomic SQLite UPSERT persistence with RAM buffering (`MEMORY_BUFFER`) during playback.
  - Implemented `resolveDirectSpotifyCandidate` to extract 100% ground-truth tracklists and artwork from Spotify embed `<script id="__NEXT_DATA__">` with 0 API quota.
  - Fixed provider link routing in `CurationDecisionTraceDrawer` using UUID validation and fallback search endpoints.
  - Updated master architecture specification in `docs/designs/CurateArchitecture.md`.
- **Status:** Verified and Fixed.


## GitHub #4: Curate badge remains unchanged after album commits

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/4
- **Reported:** Curate badge stays at 130 while albums are committed.
- **Cause:** Header adds legacy defect and audit counts instead of using the cockpit's remaining review queues.
- **Change:** Publish the combined Tier 1 and Tier 2 review count to the header, using the existing completed-commit reconciliation logic. Retain the last reported count when navigating away; before the first cockpit visit, retain the existing estimate.
- **Status:** Verified by the user. Frontend/PWA build, 15 curation tests (using tsconfig.app.json), and NSIS installer build passed on 2026-11-06.


## GitHub #5: Pending credits trigger a false local-metadata conflict

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/5
- **Cause:** Library loading overlaid pending artist, composer, and album-artist selections onto the catalog fields used as the Curate Local baseline.
- **Fix:** Load those three fields from the catalog and retain all proposals in `pendingSidecarEdits`. Draft comparison and genuine-change protection remain unchanged.
- **Regression coverage:** `src/test/testLibraryLocalMetadata.ts` exercises the actual library loader with mocked native reads, draft serialization/reopening, retained proposals, genuine credit changes, and missing local credits. No music-drive access is performed by these tests.
- **RED:** Before the fix, 3 of 6 new tests failed on pending-credit overlays.
- **GREEN:** All 23 tests across the new loader suite and existing draft/commit/outcome suites passed. `npm run build` passed, including PWA build and TypeScript checks; Vite reported chunk-size and mixed-import warnings.
- **Verification command:** `npx tsx --tsconfig tsconfig.app.json --test src/test/testLibraryLocalMetadata.ts src/test/testCurateDraft.ts src/test/testCurateCommit.ts src/test/testCurateCommitOutcomes.ts`
- **Desktop QA:** Existing Curate QA automation checks provider/selection oracles but does not recreate a saved draft across library reloads. The new loader/draft regression provides deterministic coverage; live desktop verification remains pending.
- **User check:** Restart the development app with this branch, open En Bommukutti Amavuku CD RIP, and confirm the false warning is gone while Selected retains the saved choices and Local shows catalog credits. Navigate away and reopen. No commit is needed for this check.
- **Limitations:** Drafts previously saved against overlaid values may legitimately require a one-time baseline review after the correction. No saved drafts or music tags are rewritten by this change.
- **CodeScene:** Unavailable; user explicitly approved proceeding without it.
- **Release verification:** Windows NSIS installer build passed on 2026-11-06. User authorized pushing to main after the verification handoff; no separate live-desktop test result was reported.
- **Status:** Ready for the user-authorized merge and push to main.

## GitHub #7: Broken artwork fallback in UnifiedCurateCockpit

- **Link:** https://github.com/matbhuvi-tech/Cadence/issues/7
- **Reported:** When an album has missing or broken artwork, the Curate rail hides the image with inline `display: none` without rendering an icon fallback, and detail table artwork cells render broken image placeholders.
- **Cause:** `UnifiedCurateCockpit` lacked dedicated broken-image error handling and icon fallback components; `onError` in the queue rail hid the image element entirely, and the detail table cells lacked `onError` handlers.
- **Fix:** Implement `CurateArtworkThumbnail` with graceful `<Disc />` fallback on missing or failed images, and integrate it into both the queue rail cards and all detail table artwork candidate cells (Local, Apple, MusicBrainz, AI, Selected).
- **Scope:** Frontend presentation only; no changes to disk I/O, network transport, or audio engine invariants.
- **RED:** Automated test suite `src/test/testCurateArtworkFallback.ts` failed initially on missing `CurateArtworkThumbnail` module (checkpoint before implementation).
- **GREEN:** All 28 tests across `testCurateArtworkFallback.ts`, `testLibraryLocalMetadata.ts`, `testCurateDraft.ts`, `testCurateCommit.ts`, and `testCurateCommitOutcomes.ts` passed.
- **Verification command:** `npx tsx --tsconfig tsconfig.app.json --test src/test/testCurateArtworkFallback.ts src/test/testLibraryLocalMetadata.ts src/test/testCurateDraft.ts src/test/testCurateCommit.ts src/test/testCurateCommitOutcomes.ts`
- **Build:** `npm run build` passed cleanly (including PWA build, TypeScript check `tsc -b`, and Vite production bundle). `npx oxlint` passed with 0 errors.
- **Status:** Verified and Fixed. Merged into main in e4afefa, NSIS installer build passed on 2026-11-06.

## Portable Playback Engine distribution

- Request: portable Linux daemon, AMD64/ARM64 images, Compose, GHCR automation, modern TrueNAS guidance, and persistence, upgrades and rollback documentation.
- Status: implementation ready for user verification; live TrueNAS and physical renderer validation pending.

## Guided Playback Engine installation

- Request: an interactive installer with suggested network address and release, prerequisite setup, and automatic engine installation on Linux and TrueNAS.
- Status: automated checks in progress; live NAS and first-release publication remain to be verified.

## Feature: UPnP renderer pacing calibration

- Requested: standalone privileged capture workflow producing a renderer-specific pacing JSON for playback engine platforms.
- Branch: `feat/renderer-pacer-calibration`.
- Status: experimental manual-capture CLI and candidate profile; hardware validation, automatic playback control, privilege orchestration and packaged multi-platform releases remain open. See `tools/renderer-calibration/README.md`.

## GitHub #44: Windows engine selected output and playback readiness

- Link: https://github.com/matbhuvi-tech/Cadence/issues/44
- Branch: `fix/44-windows-engine-output-state`.
- Observed: RS130 is discovered and output selection returns success, but session snapshot continues to report the startup output; Windows playback attempts returned `not_ready`.
- Progress: session-owner output projection now updates with the selected output and advances the revision. Focused regression and headless/session tests pass. Desktop remote-output selection and the separate playback admission failure remain unresolved; installed engine has not been updated or validated.
- Admission investigation: the Windows control listener passes `admit_to_arena = false`, while `HeadlessCoreRuntime::rejects_unadmitted_target` and `SharedRenderer` require admission for catalog tracks. This source-level mismatch explains the observed `not_ready` response if the installed binary has the same code. Merely enabling Core admission duplicates the Windows renderer's file loading; bypassing admission leaves the Windows UPnP loader's pageable and windowed fallbacks in place, which can violate the workspace's strict memory and storage invariants. A shared, strictly locked buffer handoff needs design and testing before either change is safe.
- Follow-up: desktop picker now requests the active engine's outputs when opened and allows an idle user to select an available output. The Windows engine rejects unavailable outputs and selection during active playback. `node --import tsx --test src/test/testEngineOutputs.ts`, `npm run build`, targeted Core tests and the `engine-audio` cargo check pass. The installed application and live RS130 UI have not been updated or tested. Track admission remains unresolved.
- Live follow-up: the installed engine accepted ROSE-67 but reported `system_default` in its next snapshot. A temporary run of the rebuilt release engine selected a local WASAPI device and returned that device with revision 1; the installed process was restored. RS130 was not discovered during the bounded startup window, so the rebuilt engine's RS130 selection remains unverified. Picker now detects a mismatch and reports an explicit failure instead of silently showing the previous output. Python-free TS tests and `npm run build` pass. Windows engine release binary and NSIS installer were built; the `not_ready` track-admission issue is still unresolved.
- Renderer discovery follow-up: fixed SSDP collection to wait through the 2-second response window, and added idle/cooldown-guarded `outputs.scan` plus a desktop scan button. A delayed-response regression test passes. Against the physical RS130, the temporary release engine scanned ROSE-67, selected its exact UDN, and reported ROSE-67 in the next snapshot. The installed engine was restored after testing; the new installer must still be installed by the user. Playback admission remains unresolved.

## #46 — Renderer idle sleep and Windows engine playback
- Windows engine: live QA on the installed engine with Dorothy track trk-45900611ec07 reproduced queue.replace returning not_ready while idle and leaving the queue empty.
- Rose-67: Core reconciliation queries the renderer every five seconds when no session is active; physical sleep impact remains unverified.
- Status: open; safe locked-memory admission and idle takeover detection need implementation and integrated validation.

- Windows track admission is implemented on `fix/46-windows-track-admission`. The engine admits whole tracks to locked RAM while idle and shares those bytes with WASAPI and UPnP. Failed admission leaves the queue intact. New uncached tracks require an idle engine and the existing 30-second cooldown. The desktop allows up to three minutes for commands that may admit tracks from NAS.
- Release QA passed with a 44.1 kHz WAV on WASAPI and the 806 MiB Dorothy DSF on the physical ROSE-67. The DSF queued and started in approximately 42 seconds with an advancing session position. The WASAPI transition check played the cached next track and rejected an uncached transition during playback and cooldown. The installed engine was restored after testing.
- The Windows HTTP admission, lock lifetime, and targeted Core and desktop tests passed. Both NSIS installers built. Full audio-path resource profiling and user verification are pending. Renderer idle sleep remains open under #46.

- #76 — Preserve the RC1 catalogue on Windows, stop ambiguous container migrations, and report enrichment seeding errors.

## Unified search and scalable Tracks (2026-12-16)
Desktop mounts all expanded tracks, mobile search truncates results, and artwork misses need the full playback idle gate. Target 100k+ tracks with bounded rendering and one library search per device.

## GitHub #90 — Android APK build fails due to Gradle 9.7.1 / AGP 8.13.0 incompatibility

- [Issue #90](https://github.com/matbhuvi-tech/Cadence/issues/90)
- **Branch:** `fix/90-restore-gradle-wrapper`
- **Reported behavior:** Android APK builds on `origin/main` (`40e96b6`) fail with `Plugin 'com.android.internal.application' relies on 'org.gradle.api.problems.internal.InternalProblems', a Gradle internal API that was removed in Gradle 9.6.0`, blocking `v0.1.0-rc.8` release packaging.
- **Root cause:** Commit `b34e4f8` bumped `pwa/android/gradle/wrapper/gradle-wrapper.properties` to `gradle-9.7.1-bin.zip`, while `pwa/android/build.gradle` uses `com.android.tools.build:gradle:8.13.0`.
- **Fix:** Restored `distributionUrl` in `pwa/android/gradle/wrapper/gradle-wrapper.properties` to `gradle-8.14.3-all.zip` (matching `v0.1.0-rc.7`).
- **Status:** Fix applied on `fix/90-restore-gradle-wrapper`; awaiting verification.

## Continuous auto-enrichment isolated validation follow-up (2026-12-22)
- Branch: `feat/continuous-auto-enrichment` (existing in-development milestone, not a separate production bug fix).
- Observed: SQLite seeding lock recovery and MusicBrainz deferrals; 14 of 83 tracks automatically resolved, 69 pending. Pending status alone does not prove starvation.
- Changes: immediate standalone credit transactions, local dispatch-anchored pacing, spaced recovery probes, earliest independent provider retry wake, and explicit idle-only track queue diagnostics. Details and limitations are in `docs/designs/CONTINUOUS_AUTO_ENRICHMENT.md`.
- Headless library regression: 177 passed, 0 failed, 1 ignored. Live Linux/provider and hardware verification pending; no production deployment or merge.

## Overnight enrichment provider stall (2026-12-23 IST)
- Branch: `feat/continuous-auto-enrichment` (existing feature QA).
- Evidence: six-hour isolated run stalled at 9 pending albums and 60 pending track resolutions; MusicBrainz 80 pending jobs, nine overdue; zero SQLite lock errors. Apple track search was a cached unsupported no-op.
- Fix: adaptive persistent probe cooldown, provider-deadline-aligned track retries, separate deep album and expensive fingerprint/grounding progress during a provider outage, explicit Apple song search/capability/versioning, strict edition corroboration, and bounded one-time repairs for existing pending parents.
- Validation: headless-compatible library 185 passed, zero failed, one existing ignored; real WSL/provider and hardware acceptance pending. No deployment or merge. See the overnight follow-up in `docs/designs/CONTINUOUS_AUTO_ENRICHMENT.md`.
- Desktop-feature enrichment regression: 84 passed, 0 failed.
- Existing headless storage-bus silence/playback/cooldown integration: 1 passed; hardware acceptance still pending.

## Apple Music independent high-confidence auto-apply (2026-12-23 IST)
- User decision: strong Apple Music evidence is sufficient for automatic application; do not force MusicBrainz corroboration solely because it is a single provider.
- Existing branch: `feat/continuous-auto-enrichment`. Added exact evidence route for missing track artist (0.94 heuristic, unchanged global strict threshold), and matcher-approved Apple album auto-applied status with persisted sibling retry eligibility.
- Seven focused Apple tests passed, including independently resolved track during MusicBrainz deferral and continued album retry. No live deployment or merge; review findings on partial provider hydration and weak-proposal visibility remain open.
- Full headless-compatible library regression: 188 passed, 0 failed, 1 existing ignored.

## Multi-request provider recovery and visible proposals (2026-12-23 IST)
- Branch: feat/continuous-auto-enrichment; all four review actions implemented, pending live acceptance.
- Durable bounded search/hydration HTTP checkpoints, cancellation-safe spaced half-open recovery probes, review visibility with retained independent retries, transactional quick-to-deep handoff and bounded legacy orphan cleanup.
- Independent strong Apple Music auto-apply remains enabled with strict matching safeguards. No production deployment or merge.
- Full headless-compatible library regression: 193 passed, zero failed, one existing ignored; see the review follow-up in docs/designs/CONTINUOUS_AUTO_ENRICHMENT.md.
- Desktop-feature enrichment: 92 passed, zero failed. Fake-renderer storage-bus silence/playback/cooldown integration: 1 passed.

## Provider recovery deadline misalignment (2026-12-23 IST)
- Existing in-development branch feat/continuous-auto-enrichment; live isolated snapshot showed 56 pending MusicBrainz jobs with gate deadline expired at 09:41:53 IST but earliest job due 15:55:42 IST.
- Fix provider-wide error retry deadline alignment and idle-only incremental wake of one eligible provider job/parent per provider/iteration; preserve HTTP gate admission, playback guards, explicit restrictions, unknown-dispatch fence and genuine transient backoff. No production deployment or merge.
- Regression evidence and live verification steps in docs/designs/CONTINUOUS_AUTO_ENRICHMENT.md.
- Automated validation: 195 headless library tests passed, 0 failed, 1 existing ignored; desktop enrichment 94 passed; fake-renderer storage-bus silence/cooldown 1 passed. Live verification pending.

### Independent album research during provider outages
- Delayed MusicBrainz or Gemini jobs could hold up unrelated album research and reopen matcher-approved results.
- Give delayed unresolved parents one fresh deep evaluation in the existing idle migration. Keep provider deadlines, source signatures, playback guards and track jobs intact. Retire album retries on auto-apply.
- Verify after redeployment that eligible film lookups run during a MusicBrainz cooldown and approved albums stay closed on recovery.

### Film discovery and credit safety after the 114-release audit
- Reproduce with a soundtrack search using a different Roman spelling, album-prefixed track titles, merged lyricist cells or a combined song and score credit. Unrelated folder and embedded identities must stay in review.
- Added bounded search retries, optional Qwen spelling hints, table and title normalization, guarded repair of explicit Wikipedia song/score overlays, and a one-time idle retry for unresolved legacy film jobs.
- Verified the headless Rust library (235 passed, 3 ignored), headless binary check and three Recommendation Engine API/model tests. Live deployment verification pending.

### Final album reconciliation after the 320-album review audit
- Existing album reviews can outlive independent track decisions. Equal Apple artist values may still contain composer credits. Partial rips can match every local recording.
- Recheck eligible reviews after album and track decisions and in a one-time deep-idle pass. Require current evidence, full local coverage, compatible roles and no unresolved versions. Preserve user decisions.
- Use timed soundtrack rows for role and version checks, corroborated filename credits for song titles, explicit film years for soundtrack metadata and bounded evidence for the existing Qwen reviewer.
- Integration checks after deployment include Hosanna, Goa, solo versus duet, year overlays, partial albums and untouched user locks. Live queue reduction remains unverified.

## #105 — Partial film credits and incorrect edition metadata

Idle matching reopened albums with valid singers and missed partial film tables. Track transitions, compare effective credits and scope paid research to unresolved gaps. Verify the seven audited overlay corrections after deployment and retain listening holds for ambiguous versions.

## #106 — Incomplete playback credits and Gemini duration echoes

V7 closed partial soundtrack proposals over weak or duplicate singer tags. V8 validates omitted tracks, repairs five credits across four films and holds the two Naakka Mukka versions for listening. Require search evidence and independently attributed singer agreement before automatic web fills. Verify the idle checkpoint and provider audit after deployment.

## #107 — Day-long provider lockouts after engine restarts

V8 recorded interrupted external requests as five failures with a 24-hour deadline. Separate interruptions from provider limits, persist reasons, wake eligible Gemini jobs, and cap transient delays. Replay the four audited provider recoveries with MusicBrainz preserved. Verify live after redeploy.

## #108 — Idle Gemini fallback

Album research previously waited for the deep and expensive idle windows. Queue unresolved albums immediately and permit grounded lookup after local research during normal idle. Verify Gemini audit dispatch times after redeployment and preserve playback cooldown and provider retries.

## #109 — Gemini Batch API and optional local research

The 49 Flash-Lite requests lacked search sources. Submit background research through Gemini 3.8 Flash Batch, use checked local soundtrack evidence when available, and support search without Qwen or a Windows host. Verify queue state and accuracy separately from provider completion after deployment.

## #110 — Enrichment queue starvation and terminal investigations

Legacy Gemini jobs repeatedly woke the same albums while others inherited unrelated MusicBrainz deadlines. Migrate eligible work, preserve paid responses, distinguish blocked providers, and verify unique untimed singer evidence using the saved 49-case replay.

## #111 — Optional provider waits and enrichment flow counts

MusicBrainz delays kept independent album proposals open. Reconsider pending parents once, preserve provider limits through handoff, and distinguish saved evidence, live album evaluation and outstanding provider requests. Verify cycle completion and Batch activity after deployment.

## #112 — Retire general MusicBrainz retries and show channel performance

Active resolves soundtrack evidence through Apple, Wikipedia and optional discovery. Deep reuses revision-scoped results before Gemini and permits AcoustID after the album decision. The first idle migration supersedes legacy MusicBrainz retries while preserving locks, finished cycles and paid work. Verify step outcomes, replies ready, and fingerprint-only MusicBrainz traffic after deployment.

## Soundtrack field outcomes and focused review

The status page separates scheduled work and provider hits from saved field changes. Counts start at schema installation. The Playback Engine stores anonymous minute totals in the same transaction as metadata overlays, then folds expired minutes into lifetime totals. The 1h, 8h and 24h windows are minute-granular. Moved on counts review fields at observed decision boundaries. It is not a distinct album count. Search assists can produce evidence without saving fields.

Version 2 reconsiders eligible unresolved cycles in idle batches while retaining paid replies and user locks. Confirmed Tamil films standardise genre. Optional lyricist overlays and separate artwork jobs do not hold completion. Verify an ambiguous singer in Curate, use Show all to inspect the full album, and check the idle dashboard after deployment.

## #113 — TrueNAS installer line endings

Windows checkout introduced CRLF and Bash rejected pipefail. Pin LF for Dragonfish shell scripts and validate the packaged installer with Bash on TrueNAS.

## #114 — Reconcile enrichment field outcomes

Count received fields, transfers by destination and terminal decisions for each recorded attempt. Keep value attribution separate from the decision step. Verify the field view after upgrading the Playback Engine and desktop. Expand a provider to check the breakdown. Previous aggregate counters cannot establish field routes.

Follow-up to #114. Both channels now expand providers into aligned field rows with separate destination badges. Verify multi-destination transfers in the desktop field view.

### #114 — Qwen field research and attribution

Separate song alignment from field decisions, resolve uncontested single-option film consensus without spending a Qwen permit, and allow Qwen to adjudicate across any corroborated option (including Apple candidates corroborated by allowlisted multi-domain SearXNG excerpts when Wikipedia lacks a parsed track table). Curate `cadence-searxng` engines to disable CAPTCHA-prone Google/DuckDuckGo scrapers, preserve Wikipedia `(year film)` / `(soundtrack)` disambiguation suffixes, and add 10s plus jitter, per-engine cooldowns and a 90-day SQLite cache. Recheck the Thayin ManiKodi, Mugamoodi, and homonym film cases after deployment.

## #115 · Gemini Batch replies discarded without field evaluation
Search-enabled responses lacked citations and album-wide gates suppressed independently supported corrections. Search now defaults off. The idle worker rechecks paid responses against saved evidence, preserves recovered fields for the matching revision and records the results. Validate on redeployment with search disabled and inspect Enrichment status → Live requests.
## #116 · Film discovery and partial soundtrack reconciliation

Search could exhaust its page budget before trying song titles. False Various Artists boundaries and incomplete editions held supported fields. Algorithm 4 reserves paired song searches, keeps verified fields on open albums and rechecks unresolved cycles while idle. Validate the five Anjaan tracks and Yuvan Shankar Raja credit after upgrade. Confirm genuine compilations and ambiguous versions remain protected.

## #118 Keep the open review stable through rescans

Queue refreshes could substitute another album. Preserve the release ID and hide editing while unavailable.
