# qa

## Overview

Out-of-process QA, end-to-end verification, baseline diagnostics, and browser automation scripts for Cadence. Covers the dual-controller desktop/PWA + `cadence-headless` E2E gate, external CDP Curate QA agent, isolated Curate journey smoke test, UPnP delivery pill browser QA, enrichment baseline anonymizer, and Windows loopback engine playback smoke check.

## Interface

- [`coreE2eGate.ts`](./coreE2eGate.ts): Stage P0 Layer 3 E2E gate driving headless Chrome/Edge over CDP against `cadence-headless --dragonfish` (loopback-isolated), Desktop UI (`http://127.0.0.1:5173`), Android PWA (`http://127.0.0.1:5174`), a correlating passthrough HTTP proxy, and an in-process Node RS130 UPnP simulator (`startNodeRs130Simulator`). Run via `npm run test:core-e2e`.
- [`curateQaAgent.ts`](./curateQaAgent.ts): External multimodal QA agent connecting to WebView2 CDP on port `9222` (exports `CurateMultimodalQaAgent`, `TrackOracle`, `AlbumOracleManifest`, `CurateOracleDatabase`, `BugClassification`, `BugRecord`, `AgentAction`, `CdpSession`). Uses Gemini 2.5 Flash Vision when `GEMINI_API_KEY` is set or deterministic P1–P4 rules otherwise.
- [`curateJourney.mjs`](./curateJourney.mjs): Isolated Playwright + Vite bundle smoke test mounting `UnifiedCurateCockpit` with `reviewFixture()` under `http://fixture.local/`, exercising search, match dialog, inline edit, review, and draft-later flows.
- [`upnpDeliveryQa.ts`](./upnpDeliveryQa.ts): Isolated Chromium CDP browser QA mounting `UpnpPacerPill` and `createEngineClient` with synthetic sender telemetry via Vite (`test-results/upnp-delivery/`). Verifies steady-state badge, on-demand graph capture, freeze, toggle rollback on error, 375 px bounds, Escape focus restore, and hidden-tab capture stop. Run via `npm run test:upnp-delivery-ui`.
- [`enrichment-baseline.mjs`](./enrichment-baseline.mjs): CLI (`node scripts/qa/enrichment-baseline.mjs PRIVATE_EXPORT OUTPUT_JSON [COHORT_JSON]`) reducing a private catalogue export into aggregate-only counts and optional ordinal-indexed cohort rows without leaking identifiers, paths, or metadata.
- [`windows_engine_playback.py`](./windows_engine_playback.py): Loopback-only Python smoke script (`--pairing`, optional `--track-id`) exercising `session.snapshot`, `queue.replace`, and `playback.control` against `%LOCALAPPDATA%\CadenceEngine\localhost-pairing.json`.

## Invariants

- `coreE2eGate.ts` redacts tokens (`x-cadence-token`, `authorization`, `pairingToken`, `/media/<token>`) via `redactText` and uses a fake RS130 UDN so LAN hardware is never touched.
- `curateJourney.mjs` aborts non-fixture network requests via `page.route` and performs no live library reads or writes.
- `upnpDeliveryQa.ts` runs exclusively against synthetic telemetry, stops polling when hidden/frozen, and removes temporary `fixture.tsx`/`index.html` and temp browser profiles in `finally`.
- `enrichment-baseline.mjs` strips private IDs, file paths, URLs, timestamps, fingerprints, and raw text from both summary and cohort outputs.
- `windows_engine_playback.py` refuses non-loopback endpoints (`https://127.0.0.1:...`) and refuses to replace the queue when `playback.activity != 'idle'`.

## Side Effects

- `coreE2eGate.ts` spawns Vite, headless Chrome/Edge, HTTP proxies, and `cadence-headless`, and writes reports/screenshots to `test-results/core-e2e/`.
- `upnpDeliveryQa.ts` spawns Vite and headless Chrome/Edge, creates a temp profile under `os.tmpdir()`, writes screenshots and `report.json` under `test-results/upnp-delivery/`, and cleans up fixture files on exit.
- `curateJourney.mjs` launches Playwright Chromium and writes screenshots (`cadence-journey-home.png`, `cadence-journey-album.png`, `cadence-album-review.png`) to `os.tmpdir()`.
- `curateQaAgent.ts` drives live DOM clicks/keystrokes over CDP port `9222`, optionally calls Gemini Vision API when `GEMINI_API_KEY` is configured, and saves screenshots to disk.
- `windows_engine_playback.py` replaces the live engine queue and initiates playback when `--track-id` is passed.
- `enrichment-baseline.mjs` reads a private JSON export and writes summary/cohort JSON files to the requested paths.

## Verification

- Unit test baseline: `npm test`
- Core dual-controller E2E gate: `npm run test:core-e2e`
- UPnP delivery pill browser QA: `npm run test:upnp-delivery-ui`
- Catalogue diagnostics fixture tests: `python -m unittest discover -s scripts/qa -p test_catalogue_diagnostics.py`
