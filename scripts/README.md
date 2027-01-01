# scripts

## Overview

Repository automation scripts for frontend test execution, WebView2 CDP debugging launches, Tier 3 Windows ETW / WASAPI Exclusive verification, plus nested QA and release tooling.

## Interface

- [`test-frontend.mjs`](./test-frontend.mjs): Auto-discovers `src/test/*.{ts,tsx}` (excluding `*.test.{ts,tsx}` and `vitest.setup.ts`) and runs each file in parallel (`2..6` workers, `CI=true`) via Node + `tsx` + `test-preload.mjs` (`node:test` runner auto-detected). Flags: `--live`, `--all`, or `<filter>`.
- [`test-preload.mjs`](./test-preload.mjs): Node `registerHooks` preload stubbing `.css` imports to `export default {};` and exposing `globalThis.React` for classic JSX TSX tests.
- [`launch-debug-cadence.ps1`](./launch-debug-cadence.ps1): Launches Cadence (`cadence-core.exe` / `cadence.exe` or `npm run tauri:dev`) with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=<Port>"` (default `9222`, timeout `90s`), auto-starting Vite on port `5173` if using a debug binary.
- [`verify-wasapi-exclusive-etw.ps1`](./verify-wasapi-exclusive-etw.ps1): Tier 3 verification script that pre-compiles `--release` tests, starts `Microsoft-Windows-Kernel-File` ETW (`CadenceWasapiExclEtw`, mask `0x1FF0`), runs `wasapi_exclusive::tests` with `CADENCE_RUN_TIER3_BENCH=1`, stops ETW, and exports CSV via `tracerpt` (requires elevated Administrator PowerShell for ETW).
- [`./qa/README.md`](./qa/README.md): Out-of-process E2E gates (`coreE2eGate.ts`, `upnpDeliveryQa.ts`), Curate CDP QA agent (`curateQaAgent.ts`), journey smoke test (`curateJourney.mjs`), enrichment baseline anonymizer, and Windows playback smoke check.
- [`./release/README.md`](./release/README.md): Cross-manifest SemVer synchronization and drift verification (`sync_version.py`).

## Invariants

- `test-frontend.mjs` separates `LIVE_NETWORK_TESTS` (`testCadenceCopilotMatrix.ts`, `testCoverArtAgentRemediation.ts`, `testCoverArtEnrichment.ts`, `testViteModuleGraph.ts`) and `QUARANTINED_TESTS` (`verifyEngine.ts`) from default offline deterministic runs.
- `verify-wasapi-exclusive-etw.ps1` compiles the `--release` test binary *before* starting ETW so compiler/linker disk I/O does not pollute the playback trace.
- `launch-debug-cadence.ps1` checks whether CDP is already listening on the target port before spawning another instance and makes no production binary changes.

## Side Effects

- `test-frontend.mjs` spawns child Node processes with 30 s (offline) or 60 s (live) timeouts; `--live` hits external HTTP APIs or a local Vite server.
- `launch-debug-cadence.ps1` sets `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` and spawns Vite / Cadence processes.
- `verify-wasapi-exclusive-etw.ps1` creates/stops an OS ETW trace session (`logman`), invokes `cargo test --release`, and writes `.etl`/`.csv` files under `-EtlDir` (default `$env:TEMP`).

## Verification

- Vitest unit suite: `npm test`
- Legacy frontend script runner: `node scripts/test-frontend.mjs` (or `npm run test:live`)
- Dual-controller E2E gate: `npm run test:core-e2e`
- UPnP delivery pill browser QA: `npm run test:upnp-delivery-ui`
- Hardware Tier 3 ETW check (Admin PowerShell + active WASAPI endpoint): `.\scripts\verify-wasapi-exclusive-etw.ps1`
