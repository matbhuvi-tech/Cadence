# Cadence Developer Guide

This document contains repository architecture and development guidance. It is for contributors; end users can install Cadence from a published Windows release without using these tools.

## System Overview

Cadence is a Windows desktop music player and catalog curation engine. It combines a Tauri v2 Rust native audio core (WASAPI Exclusive, memory-pinned buffers via `VirtualLock`, MMCSS Pro Audio pacing, and UPnP streaming) with a React/TypeScript user interface for catalog navigation, diagnostics, and two-phase metadata commits, plus a companion mobile remote PWA.

## Repository Entry Points

- `package.json`: NPM dependencies and scripts (`dev`, `build`, `lint`, `test:*`).
- `vite.config.ts`: React plugin, Tailwind CSS v4, path aliases, and development proxy settings.
- `index.html`: Web application entry point.
- `src/AGENTS.md`: Frontend components, contexts, domain core, hooks, services, onboarding, and contracts.
- `src-tauri/AGENTS.md`: Native Rust backend, including the audio engine, SQLite database, scanner, curation storage, maintenance workers, and remote server.
- `pwa/AGENTS.md`: Mobile Remote Progressive Web App (React 19 / Vite / Tailwind) served to local Wi-Fi handsets.
- `website/`: VitePress GitHub Pages documentation site (`npm --prefix website run dev` / `npm --prefix website run build`).

## Build Invariants

- Frontend builds must validate TypeScript cleanly with `tsc -b`.
- Preserve the global audio, storage, network, parsing, and metadata safety invariants below when changing behavior.

## Global Invariants

1. **Storage bus silence during playback:** Do not start music-library file writes while playback is active or paused. The native commit queue can accept intent in the local database during playback and resumes file writes when playback stops. Other subsystems may still have legacy cooldown gates until their playback policy is migrated.
2. **Audio thread isolation:** Synchronous audio and pacing loops use MMCSS `Pro Audio` priority and CPU affinity isolated away from Core 0 and Core 1.
3. **Memory-pinned buffers:** Active audio streams are preloaded into RAM and pinned with Win32 `VirtualLock`, with zero heap allocation in playback loops.
4. **Network PHY quietness:** UPnP and WebSocket communication use event-driven updates, clamped socket buffers, and heartbeats of at least five seconds.
5. **Bit-perfect signal integrity:** In Purity Mode, audio bypasses OS mixing, resampling, and software digital attenuation.
6. **Ground-truth container parsing:** DSD (`.dsf`/`.dff`) and PCM sample rates and bit depths come directly from native container headers.
7. **Two-phase commit safety:** Destructive tag and metadata writes are staged as dry-run diffs for explicit user approval before disk writes.

## Global Side Effects

- Playback Engines manage local SQLite databases at `%LOCALAPPDATA%\CadenceEngine\cadence.db` (Windows Playback Engine, shared by both Tray and installer-configured Windows Service modes, auto-migrating legacy `%APPDATA%\cadence.db` on first run) or `/var/lib/cadence/cadence.db` (Linux/TrueNAS, or `--data-dir`/`CADENCE_DATA_DIR`), including `compilation_provenance_cache` (parameter-hashed compilation soundtrack resolutions).
- Modifies audio-file metadata tags (ID3v2 `TOAL`/`TORY`, FLAC Vorbis `ORIGINALALBUM`/`ORIGINALYEAR`, MP4 atoms) only through user-confirmed two-phase commit execution.
- Binds local TCP ports for mobile remote control and UPnP streaming.

## Subsystems

### Optional Core service foundation

- `src/core/engineSession.ts` defines the pure selection policy; `coreProtocol.ts`
  defines version 1 requests, bounded path-free projections and runtime validation.
- `src/services/engineService.ts` provides local in-process and remote authenticated-
  channel adapters. `engineServiceController.ts` stages one catalog/queue/output view
  and rejects stale activation/refresh responses. Neither module is wired to startup.
- `src-tauri/src/core_session/` implements the native v1 session and queue authority
  (`SessionOwner<R: Renderer>`). `src-tauri/src/core_runtime/` and
  `src-tauri/src/bin/cadence_headless.rs` provide the Tauri-independent headless
  executable, SQLite WAL catalog projection, 30-second post-playback cooldown guard,
  TrueNAS/Linux cgroup v2 + `CAP_IPC_LOCK` + `RLIMIT_MEMLOCK` strict locked-RAM
  admission (`LockedBytesArena`), and the Phase 5 paced UPnP HTTP media server and
  RS130 session coordinator (`upnp_session.rs`).
- Plan and phase evidence: `docs/designs/OPTIONAL_LINUX_CORE.md`.
- `src-tauri/src/core_runtime/upnp_delivery.rs` supplies bounded, RAM-only sender
  capture shared by Windows and Linux/Core UPnP. `UpnpPacerPill.tsx` uses the active
  engine's `player.upnp_delivery` / `player.upnp_pacer` operations and existing slow
  event heartbeat. Detailed capture is opt-in, limited to 60 seconds, and stops
  when the inspector closes or becomes hidden. Validation and hardware limits:
  `reports/upnp-delivery-inspector-tdd.md`.

### Curation Workbench & Decision Trace Engine
- Unifies defect triage queues, automated federated candidate resolution (MusicBrainz, Apple Music, Gemini AI), artwork inspection, and inline sidecar review in `UnifiedCurateCockpit.tsx`.
- Playback-guarded decision traces buffer in RAM (`MEMORY_BUFFER`) while audio plays, flushing to SQLite only when transport is idle.
- Multi-Soundtrack Compilation Clusters (`isCaseB`) isolate film/album provenance while reconciling shared attributes across candidate records.

### Compilation Soundtrack Provenance Engine
- Automatically identifies original film/motion picture score and release year for tracks on multi-source compilation albums via single-pass Gemini inference (`src/services/geminiClient.ts`).
- Results are cached in SQLite via `provenanceCacheService.ts`, keyed by SHA-256 parameter hash computed over normalized album title, artist, composer, and track signatures (`cleanConsensusTitle`).
- Provenance tags (`ORIGINALALBUM`, `ORIGINALYEAR`) are staged in memory sidecars via `UnifiedCurateCockpit.tsx` and serialized into `payloadJson` via `transactionEngine.ts`.
- Gated strictly by Invariant 1 (Storage bus silence) and Invariant 4 (Network quietness): all inference calls are deferred if audio playback transport is active or within cooldown.

## Verification

- Frontend lint, type-check & build (Desktop + PWA): `npm run lint && npm run build && npm run typecheck:tests`
- Frontend & PWA unit + interactive UI tests (Vitest): `npm test` (with v8 coverage: `npm run test:coverage`)
- Cross-platform Playwright E2E (Desktop + Mobile PWA + `cadence-headless` + UPnP Inspector): `npm run test:e2e`
- Native backend (Windows Desktop): `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- Native backend (Linux Headless + fuzz/contract tests): `cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite`
- Pre-release hardware sign-off (USB DAC, TrueNAS SCALE SMB, physical UPnP renderer, Android APK): [HARDWARE_RELEASE_CHECKLIST.md](docs/testing/HARDWARE_RELEASE_CHECKLIST.md)
- Windows Desktop installer: `npm run tauri:build -- --bundles nsis`
- Windows Playback Engine binary (`src-tauri/target/release/cadence-engine.exe`): `cargo build --manifest-path src-tauri/Cargo.toml --release --no-default-features --features engine-audio --bin cadence-engine`
- Windows Playback Engine NSIS installer (`src-tauri/target/release/bundle/nsis/cadence-engine-setup.exe`): `.\deploy\windows-engine\build-windows-engine.ps1 -RequireInstaller` (pass `-SkipCargoBuild` if `cadence-engine.exe` is already built; optional `-Version <semver>`)
- Windows Recommendation Engine NSIS installer (`src-tauri/target/release/bundle/nsis/cadence-recommendation-setup.exe`): `.\deploy\windows-recommendation\build-windows-recommendation.ps1 -RequireInstaller` (bundles Python 3.12 embeddable runtime, native tray launcher `cadence-recommendation.exe`, and loopback Setup & AI Model Manager UI at `http://127.0.0.1:8444/`)
- Windows Unified Suite NSIS installer (`src-tauri/target/release/bundle/nsis/Cadence_<ver>_x64-setup.exe`, wrapping Desktop + Local Playback Engine + optional Recommendation Engine): `npm run build:windows` rebuilds component installers and then the suite, with a SHA-256 manifest beside it. A desktop-only build does **not** update this suite. To wrap components already built, use `.\deploy\windows-suite\build-windows-suite.ps1 -RequireInstaller`; this rejects installers older than their binaries.
- TrueNAS Playback Engine local install bundle (`cadence-core-src.tar`, gitignored): `tar -cf cadence-core-src.tar deploy/truenas-dragonfish/install-local.sh deploy/playback-engine/Dockerfile src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/build.rs src-tauri/src` — copy to TrueNAS (`scp cadence-core-src.tar <user>@<truenas-ip>:~/`) and install with `tar -xf ~/cadence-core-src.tar deploy/truenas-dragonfish/install-local.sh && bash deploy/truenas-dragonfish/install-local.sh ~/cadence-core-src.tar`
- Documentation website (GitHub Pages preview / static build): `npm --prefix website run dev` / `npm --prefix website run build`

## Curate soundtrack research

Install the Windows Recommendation Engine first. Select SearXNG soundtrack search in NSIS (or /SEARXNG) or in Setup & AI Models. Like Ollama, this pack needs internet access at install time. Start Docker Desktop with Linux containers and the desktop-linux context before installing. Ensure Ollama + Qwen is enabled. Restart the Recommendation Engine after add-on installation.

The optional cadence-searxng container binds 127.0.0.1:18787 and restarts with Docker unless stopped. The installer checks /healthz. To disable external discovery, set searxng to false in the Recommendation Engine config and restart it. The container can then be stopped separately with docker stop cadence-searxng. Search sends sanitized film titles and, for ambiguous or short names, up to two song titles and an artist or composer hint to public search providers. The Recommendation Engine passes Wikipedia page names to Qwen as spelling hints. Playback still fetches and validates the actual film table. No external search results are trusted as credits.

Deploy the Recommendation Engine first. SearXNG ranks pages returned for both the film and track context before Qwen selects spellings. Deploy the headless engine next. The album_credit_repair_v8 checkpoint runs during idle enrichment. Qwen album_alignment jobs can use a single timed film table with a strict majority of unique local matches. Apple evidence remains an alternative. The idle migration checks the audited folders, recording names, signature, original value and user locks before correcting automatic overlays. Review the last 10,000 changes in enrichment_album_transitions. For eligible soundtracks, grounded research accepts a single actionable singer gap on an existing proposal, multiple weak credits or an unlocked release gap. The complete bounded soundtrack is requested together. Prior paid results remain eligible for reuse under the original revision and credential checks. V8 omits local durations from paid requests and discards replies without HTTPS search sources (missing_search_sources). The new evidence signature permits fresh paid requests for eligible gaps. Exact unique titles may support singer suggestions without timings. Automatic gap fills require explicit matching provider performer credits and missing or album-name local credits. Check geminiSources and webCorroborated in proposals. Uncovered ambiguous tracks return to review. The one-time migration adds audited singer overlays only on matching folder, anchor, unique title, artist, signature and duration. Existing overlays and locks win. A model-selected row must survive recording, version, lock and credit checks. Listening holds take priority. Album research is eligible immediately after the normal 30-second playback cooldown. Quick review hands off directly to the album queue. Gemini can run after local film discovery and alignment leave eligible gaps. During deep album research a delayed Wikimedia job can fall back to Gemini when the film and credit checks allow it. Provider limits and playback still gate dispatch. Qwen is optional. Background enrichment uses the Gemini 3.8 Flash Batch API. See [TrueNAS configuration](deploy/truenas-dragonfish/README.md) for search policy, timing and recovery. The existing idle worker owns submission and polling. The batch table binds results to the release, user-action revision, payload and credential digest. Reconciliation uses only verified Wikipedia row references or provider search sources. The offline_batch_replay ignored test accepts private JSONL triples of local album, submitted request and response via CADENCE_BATCH_REPLAY. Deep artwork and fingerprint work retain their separate idle thresholds.

The v6 pass checks current unlocked Apple overlays against original metadata and cached film credits. Unverified corrections fall back to embedded metadata and review. Inspect proposal_json.filmDiscovery for the query route that yielded Wikimedia evidence (searxng_qwen requires a returned search title selected by Qwen and used in a new query). Cached pre-v6 evidence has no attribution. qwenAlignment records selections, validated count and supplemented tracks. Use current album status to verify closure. The local Recommendation Engine log records [film-search] with the release identifier, sanitized query and Wikipedia titles. These signals show participation, not causal savings.

Provider recovery runs on the existing idle worker. A dispatch interrupted before checkpoint gets one recovery probe after 30 seconds for Qwen, 120 seconds for Gemini, AcoustID and MusicBrainz, or 60 seconds otherwise. Three successful probes restore normal pacing. Only the four audited V8 cloud snapshots and legacy Qwen interruptions get shortened during upgrade. A matching persisted provider restriction takes priority. Ordinary transient retries cap at 30 minutes. In Storage & Folders, expand Provider retries to inspect the reason and local retry time. The API exposes cooldownReason and retryAt (Unix seconds). That time is the earliest probe opportunity, subject to idle and queue eligibility.

At idle scan completion, reconcile_folder_releases considers two same-folder groups when one uses the folder title without an album artist or year. It compares spelling after ignoring case, spaces and doubled a, rejects conflicting metadata and compilation flags, and keeps the locked release or otherwise the tagged release. Historical release rows and track IDs remain intact. Curate filename selection uses catalogue filenames without reading files and records user_filename on Apply.

Curate Album Review waits for the saved decision revision and source signature before offering cached proposals. Check albumChoices, adopt, captureCurateDraft, buildSparseDecisionChanges and decisions::save together when changing selection behaviour. The optional selectionSource records the origin of each explicit choice independently of its user lock. Unspecified choices are user_selection. Bulk provider mappings that would collapse distinct local titles must leave titles and credits alone. The save endpoint also rejects duplicate non-manual title targets in a single request. Repair incorrect overlays with per-field restore under revision and signature checks, preserving unrelated album decisions.

The idle worker uses SQLite channels. Fresh quick investigations and retries are FIFO within their class with a reserved oldest-work slot. Deep jobs use updated_at then job_id among due rows. Each provider has a single dispatch permit. An occupied first request defers to its provider clock. Multi-request lookups retain pacing. A provider restriction does not spend the four transient failure attempts. Inspect blocked jobs and failed Batch requests in enrichment.flow. A failed investigation can be retried with Re-enrich after correcting the provider. Unknown paid submissions remain fenced.

On startup and each batch tick, lifecycle::advance transfers up to 64 legacy grounded_lookup jobs to deep investigation without directly dispatching paid work. enrichment_cycles records deep conclusions. Increment lifecycle::ALGORITHM only for a change warranting reconsideration of unresolved releases. A different configured model reopens eligible research cases. Age alone does not reopen a completed investigation. Only indexed source timings may veto an untimed singer suggestion. Duplicate table rows must agree on source, title, artist and duration. Existing locks, listening holds and independent confirmation still apply.

For idle-only diagnostics, query enrichment_gemini_audit in the active Playback Engine database. dispatched_at is Unix seconds. result records response evaluation before application. Only the latest 500 responses retain text, with large responses truncated. Treat these records as private. Cancellation during playback transitions or process interruption can prevent recording a dispatch. Do not infer billing or album closures from job counts.

```sql
SELECT model, result, count(*) AS attempts, sum(searches) AS reported_queries,
       sum(estimated_token_usd) AS token_estimate
FROM enrichment_gemini_audit
WHERE dispatched_at >= unixepoch() - 28800
GROUP BY model, result;
```

The standard gemini-3.5-flash-lite estimate uses USD 0.30 per million input tokens, 0.03 cached and 2.50 output including thoughts. Unknown models or missing usage yield NULL. Search queries are counted separately because shared project allowances and billing adjustments are unknown. Check https://aistudio.google.com/docs/pricing when changing models.

### Active and Deep Research routing (#112)

Enrichment algorithm 3 reopens eligible unresolved cycles. Before Gemini Batch, Deep Research resolves uncontested single-option film consensus deterministically and sends up to 32 conflicting or single-provider field decisions for eligible Tamil soundtracks to the authenticated Recommendation Engine. Qwen selects any supplied option index with confidence, and the Playback Engine verifies film anchors, independent multi-source corroboration, track version, duration (<=5s) and locks locally before saving. Corroborated film-level fields (such as premiere year, composer, and Tamil soundtrack genre) resolve independently of recording duration drift. Missing models and failed local lookups preserve the Gemini path. A short provider pacing delay gets up to two retries.

The optional SearXNG integration uses a curated container engine profile (`v4`, auto-upgraded on startup via `restore_search`: setting `general.contact_url` so official Wikipedia/Wikidata JSON APIs register, enabling Bing, Brave, Qwant, and Yahoo, and disabling CAPTCHA-prone `google`, `google cse`, `duckduckgo`, and `startpage` scrapers), passes an explicit `engines=` allowlist on every `/search` call, and uses 10s plus jitter between requests, SQLite caching before backoff (90-day hits, one-day misses), infobox and Wikidata attributes, disambiguated Wikipedia page titles (such as `(1992 film)` and `(soundtrack)`), and song/composer fallback queries. Allowlisted music and film reference excerpts inform Qwen and allow the Playback Engine to corroborate non-Wikipedia candidate options across independent domains without trusting ungrounded model output. Per-engine cooldowns isolate upstream failures. Uncontested corroborated fields bypass Qwen individually. New extracted values require two distinct allowlisted domains and distinct excerpts. Field metrics count attempts. The research breakdown separates cached, skipped and deferred fields from fresh decisions. Escalations overlap these outcomes. The proposal stores fieldResearch tasks and results for inspection.

Active uses Apple Music and conditionally runs Wikipedia film lookup, SearXNG spelling discovery and Qwen alignment. Deep reuses the stage cache keyed by release, provider, strategy, evidence revision, route and parser version. A completed empty Apple result counts as a lookup. Missing or expired evidence may be fetched. Gemini Batch remains optional. Track work waits for the album job and any queued, submitted or ready batch. AcoustID retains the expensive idle threshold. Only AcoustID recording hydration uses MusicBrainz by default. CADENCE_MUSICBRAINZ_DEEP=1 explicitly opts into deep album lookup on restart.

On the first eligible idle tick, acoustid_only_musicbrainz_v1 in enrichment_migration_checkpoints captures the previous job high-water mark and retires old retries in groups of 64. Each group rechecks idle state before commit. The migration preserves locked and completed albums, provider cooldowns, saved evidence and in-flight Batch requests. Do not re-enrich the library to trigger it.

The enrichment.flow dashboard polls every 15 seconds while open and retains its last snapshot through playback. Live counts describe due jobs, leases, holds and batch requests. Recent provider outcomes in enrichment_steps retain the latest result per item and strategy for 24 hours. A pass signals returned data, not verified accuracy. Gemini counts returned requests submitted within the window. Search details require the updated Windows Recommendation Engine. Search runs inside film discovery and has no independent queue. No additional playback-time polling, filesystem scans or audio pipeline changes are required.

### Gemini Batch recovery

`CADENCE_GEMINI_SEARCH` defaults to `never`. Choose `auto` for Google Search fallback or `always` to explicitly enable search on every new batch item. Restart the Playback Engine to change it. Evidence-only requests still incur token charges. The idle worker retires queued searches when disabled and removes the emergency SQLite hold. Already submitted requests keep polling.

The batch dispatcher processes up to four saved replies per idle tick before new submissions. It evaluates each batch item once, checks the source revision and locks, and records recovered overlays in `enrichment_recovery_history`. Existing overlays win over delayed responses. Two uniquely aligned titles can identify a film across editions. Track credits additionally require an exact normalized song, verified timing within five seconds and agreement with Wikipedia. Ambiguous versions stay unresolved. The field pass and the normal album matcher reuse the same stored response.

Enrichment status → Live requests compares audited Gemini token estimates with recorded Gemini field writes across all tracking history. The ratio is unavailable for zero writes or incomplete pricing. Search fees, unprocessed replies and unrelated API activity are excluded.
### Soundtrack discovery and reconciliation (algorithm 4)

The idle enrichment worker reconsiders eligible completed research cycles in groups of up to 64. Positive version 3 film rows remain reusable and version 3 misses are retried under version 4. Matching public Wikimedia URL and query hashes can reuse retained positive responses across folders. Parse and corroborate each local release separately. Paired song searches have reserved slots within five searches and five page reads. The recommendation service receives up to three distinctive song titles. Search policy for paid Gemini requests is unchanged.

A partial film plan may write independently verified fields while the album remains in review. A single download needs a matching timed Apple edition and Wikipedia table. Keep actual compilation, user history and recording version guards. The audited Anjaan correction requires the 2014 Wikipedia evidence plus a matching five-track Apple edition. The ignored cached_film_replay test reads CADENCE_CACHED_FILMS, a private JSON array of tuples containing a local album, candidate editions, soundtrack rows, vetoes and embedded titles keyed by track ID. No provider calls or live catalogue writes are needed for this test.
