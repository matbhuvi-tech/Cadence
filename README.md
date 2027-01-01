<p align="center">
  <img src="docs/cadence-logo-stacked.svg" width="320" alt="Cadence" />
</p>

<h3 align="center">Precision UPnP audio transport and local music library curation</h3>

<p align="center">
  Original audio bytes. RAM-backed playback. Deliberately paced delivery.
</p>

<p align="center">
  <a href="https://matbhuvi-tech.github.io/Cadence/">Documentation</a> •
  <a href="https://github.com/matbhuvi-tech/Cadence/releases">Download</a> •
  <a href="https://matbhuvi-tech.github.io/Cadence/docs/usage/getting-started">Getting Started</a> •
  <a href="#development">Development</a>
</p>

Cadence runs a Playback Engine beside your music library on **Windows, Linux, or TrueNAS**, controlled by a Windows desktop app or Mobile Remote. Its recommended playback path sends original media bytes from RAM over adaptively paced **UPnP/DLNA** to your network renderer. **WASAPI Exclusive** is also supported for local Windows audio output.

**Library → Playback Engine → paced UPnP stream → network renderer → DAC**

<p align="center">
  <img src="docs/cadence-screenshots.jpg" alt="Cadence desktop library, Curate workbench, album view, Now Playing, and Mobile Remote" width="100%" />
</p>

## Start Here

**[Visit the Cadence documentation →](https://matbhuvi-tech.github.io/Cadence/)**

This README introduces the project and its repository. The documentation site is the user guide for choosing a setup, installing, configuring, and using Cadence, with detailed architecture and transport measurements.

| I want to… | Go to |
| :--- | :--- |
| Choose an engine and controller setup | [Overview & setup selector](https://matbhuvi-tech.github.io/Cadence/docs/overview/) |
| Download and install Cadence | [GitHub Releases](https://github.com/matbhuvi-tech/Cadence/releases) · [Installation hub](https://matbhuvi-tech.github.io/Cadence/docs/installation/) |
| Connect my library and start playback | [Getting started](https://matbhuvi-tech.github.io/Cadence/docs/usage/getting-started) |
| Control playback from a phone or tablet | [Mobile Remote guide](https://matbhuvi-tech.github.io/Cadence/docs/installation/mobile) |
| Configure, back up, or troubleshoot | [Configuration](https://matbhuvi-tech.github.io/Cadence/docs/usage/configuration) · [Backup & restore](https://matbhuvi-tech.github.io/Cadence/docs/usage/backup-restore) · [Troubleshooting](https://matbhuvi-tech.github.io/Cadence/docs/usage/troubleshooting) |
| Understand the transport and its measured behavior | [Audio engine architecture & UPnP measurements](https://matbhuvi-tech.github.io/Cadence/docs/architecture/audio-engine) |

Published installers do **not** require Node.js, Rust, or a developer environment.

## What Cadence Offers

- **Paced network playback:** RAM-backed delivery and adaptive UPnP pacing, with native PCM and DSD media support. See the documentation for platform capabilities, memory-locking requirements, and measurement limits.
- **Engine-first control:** The engine owns the catalog, scanning, queue, artwork, metadata commits, and audio delivery. Desktop and Mobile Remote control it locally or over your LAN.
- **A library beyond artist and album:** Browse musical relationships including composers, lyricists, vocalists, soundtracks, release years, and languages.
- **Reviewable curation:** Inspect proposed metadata and artwork changes before approving writes to your files. File-writing work yields to playback.
- **Local ownership:** Music files and the catalog stay on your hardware. [Album enrichment](website/docs/docs/usage/album-enrichment.md) can look up metadata online while playback is idle. You can pause it and review changes in Curate.

## Development

Start with the **[Developer Guide](DEVELOPER.md)** for repository architecture, entry points, engineering invariants, build commands, and verification. For toolchain setup, see [Building from source](https://matbhuvi-tech.github.io/Cadence/docs/installation/build-from-source).

| Repository area | Purpose |
| :--- | :--- |
| [`src/`](src/) | React / TypeScript desktop interface |
| [`src-tauri/`](src-tauri/) | Rust native backend and Playback Engine |
| [`pwa/`](pwa/) | Mobile Remote PWA |
| [`website/`](website/) | VitePress source for the GitHub Pages documentation |
| [`deploy/`](deploy/) | Packaging and deployment tooling |

Contributor references: [audio playback implementation notes](docs/AUDIO_PLAYBACK_OPTIMIZATIONS.md), [cover art architecture](docs/COVER_ART_RESOLUTION_ARCHITECTURE.md), and [Linux engine deployment & recovery](deploy/playback-engine/README.md).

User-facing setup and usage guidance belongs in [`website/docs/`](website/docs/) so the published documentation remains the place to maintain it.

---

## System Overview

Cadence is organized around an engine-first audio and curation architecture: a native Rust/Tauri v2 Playback Engine (`src-tauri/`) owns the SQLite catalog, library scanning, memory-pinned UPnP/WASAPI transport, idle-gated enrichment, and two-phase metadata commits; the React 19 / TypeScript desktop shell (`src/`) and companion mobile remote PWA/Android app (`pwa/`) act as thin controllers; and an optional standalone Python service (`recommendation/`) handles local recommendation, voice query, audio embedding, and credit-review workloads. Deployment recipes, automation scripts, offline diagnostics/calibration utilities, and standalone UX prototypes live in dedicated top-level directories.

## Local Interface & Invariants

- **`vite.config.ts`**: Configures React, Tailwind CSS v4, `__CADENCE_BUILD_INFO__` build metadata injection, and the `local-library-scanner` dev-server middleware plugin (`/api/scan-stream`, `/api/track-stream`, `/api/track-art`, `/api/scan-local-dir`, `/api/itunes-search`, `/api/musicbrainz-search`, `/api/artist-portrait-search` [note: currently registered twice at lines 1587 and 2692], `/api/ai-metadata-resolver`, `/api/ai-cover-art`, `/api/ai-compilation-resolver`, `/api/agent-chat`, `/api/ai-quota-telemetry`, `/api/commit-tags`).
  - *Invariants*: Gemini dev-proxy calls are serialized with a 4,000 ms pacing interval, `redirect: 'error'`, and per-model/project quota backoff; WAV ID3 updates preserve RIFF PCM audio payloads without re-encoding and reject files exceeding the 4 GiB RIFF boundary.
  - *Side effects*: Reads/writes local files only when dev middleware endpoints are invoked (e.g., `/api/commit-tags`), reads `.env` for optional `GEMINI_API_KEY`/`GEMINI_MODEL`, and opens short-lived TCP/445 probes to check UNC host reachability.
- **`vitest.config.ts`**: Defines the three Vitest projects (`desktop` on `happy-dom`, `desktop-node` on `node`, and `pwa` on `happy-dom`) with shared React/`lucide-react` aliases, `__CADENCE_BUILD_INFO__` test stubbing, and V8 coverage targeting `src/**/*.{ts,tsx}` and `pwa/src/**/*.{ts,tsx}`.

## Subdirectories & System Boundaries

- **Frontend (`src/`)**: [./src/README.md](./src/README.md) — React 19 / TypeScript desktop interface mounting `App` inside `ErrorBoundary` (`src/components/ErrorBoundary.tsx`), covering UI component packages (`Agent`, `AudioPlayer`, `CenterStage`, `CommandBar`, `common`, `Curate`, `Engine`, `LeftRail`, `Maintain`, `Modals`, `Queue`, `RightPanel`, `Tutorial`), static assets (`src/assets/`), feature flags (`src/config/`), contexts, domain core (`src/core/`), hooks, services (`src/services/`), onboarding steps, commit types, and path utilities.
- **Native Backend & Playback Engine (`src-tauri/`)**: [./src-tauri/README.md](./src-tauri/README.md) — Rust/Tauri v2 package (`cadence-core` / `cadence_core_lib`) building the desktop controller shell, headless Linux/TrueNAS Core daemon (`cadence-headless`), Windows Playback Engine (`cadence-engine`), and Recommendation Engine launcher (`cadence-recommendation`), including locked-RAM audio transport, Core v1 session/runtime, enrichment, curation storage, SQLite DB, maintenance, remote TLS server, and DSD/PCM scanner.
- **Mobile Remote PWA & Android App (`pwa/`)**: [./pwa/README.md](./pwa/README.md) — Mobile-first React 19 / Vite 8 / Capacitor 8 remote control app (`cadence-remote-pwa`) and native Android wrapper (`com.cadence.remote`) with pinned-TLS networking, foreground `MediaSessionCompat`, and zero audio streaming to the handset.
- **Recommendation & Voice Service (`recommendation/`)**: [./recommendation/README.md](./recommendation/README.md) — Standalone Python aiohttp HTTPS service and offline CLI for catalog/history ingestion, voice/intent parsing (optional loopback Ollama), local Whisper transcription, GPU audio embeddings, and credit review.
- **Deployment & Packaging (`deploy/`)**: [./deploy/README.md](./deploy/README.md) — Deployment recipes for the headless Linux Playback Engine, including modern Docker/Compose/native nFPM packages (`playback-engine`) and legacy TrueNAS SCALE Dragonfish 24.04 Kubernetes manifests (`truenas-dragonfish`).
- **Automation, QA & Release Scripts (`scripts/`)**: [./scripts/README.md](./scripts/README.md) — Frontend test runner, WebView2 CDP debug launcher, Tier 3 Windows ETW/WASAPI verifier, out-of-process QA/E2E harnesses (`scripts/qa`), and cross-manifest SemVer synchronization (`scripts/release`).
- **Diagnostics & Calibration Tools (`tools/`)**: [./tools/README.md](./tools/README.md) — Read-only offline catalogue snapshot/comparison scripts and the stdlib-only UPnP renderer pacer calibration wizard (`tools/renderer-calibration`).
- **UX Prototypes (`UX-Design/`)**: [./UX-Design/README.md](./UX-Design/README.md) — Standalone interactive React/HTML design prototypes and visual reference assets excluded from production bundles.

## Global Invariants

1. **Storage bus silence during playback:** Do not start music-library file reads/writes or nonessential batch DB work while playback is `Playing`, `Paused`, or `Loading` (or within the 30-second post-playback cooldown).
2. **Audio thread & core isolation:** Synchronous audio/UPnP streaming and pacing threads use MMCSS `Pro Audio` priority, 1 ms kernel timer resolution (Windows), and CPU affinity isolated away from Core 0 and Core 1; background workers run at low/background priority.
3. **Memory-pinned, zero-alloc streaming:** Active tracks are preloaded into RAM and page-locked (`VirtualLock` on Windows / `mlock` on Linux) with zero heap allocation, locks, or formatting inside the active packet-sending/render loops.
4. **Network PHY quietness:** UPnP and WebSocket delivery rely on event-driven updates, clamped socket buffers (`TCP_NODELAY`, bounded `SO_SNDBUF` and pre-roll), concurrency-capped artwork serving, and slow heartbeats (>= 5 s).
5. **Bit-perfect signal path:** In Bit-Perfect / Purity Mode, audio bypasses OS mixers, sample-rate converters, and software digital volume attenuation (UPnP serves untouched bytes; WASAPI Exclusive decodes to native integer PCM).
6. **Ground-truth container parsing:** DSD (`.dsf`/`.dff`) and PCM sample rates, bit depths, bitrates, and trailing ID3v2 offsets are resolved directly from native container headers.
7. **Two-phase commit safety:** Destructive tag and metadata edits are staged as dry-run diffs for explicit user approval before writing to disk, with payload/reread integrity verification.

## Global Side Effects

- Playback Engines persist local SQLite databases (`cadence.db` with WAL/SHM) at `%LOCALAPPDATA%\CadenceEngine\cadence.db` (Windows) or `/var/lib/cadence/cadence.db` (Linux/TrueNAS), plus artwork caches, TLS certificates, node identities, logs, and optional DPAPI-encrypted Gemini configuration.
- Audio-file metadata and embedded artwork are mutated only through user-approved Two-Phase Commit execution (or explicit dev-middleware calls in `vite.config.ts`).
- Services bind local/LAN ports for remote control and pairing (`4040`), UPnP media delivery (`18890`), SSDP (`UDP 1900`), mDNS (`_cadence-core._tcp.local.`), and optional Recommendation Engine HTTPS (`8443`) / setup UI (`127.0.0.1:8444`).
- Idle-gated enrichment and research workers perform bounded outbound HTTPS requests to configured metadata, artwork, and AI providers (MusicBrainz, Apple Music, AcoustID, Wikimedia, Gemini, optional loopback Ollama/SearXNG).

## System Verification

- Frontend lint, type-check & build (Desktop + PWA): `npm run lint && npm run build && npm run typecheck:tests`
- Frontend & PWA unit tests (Vitest): `npm test`
- Cross-platform Playwright E2E: `npm run test:e2e`
- Native backend (Windows Desktop): `cargo test --locked --manifest-path src-tauri/Cargo.toml`
- Native backend (Linux Headless): `cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite`
- Android native unit tests (in `pwa/android`): `.\gradlew.bat testDebugUnitTest`
- Recommendation service (in `recommendation/`): `pytest`
- Full Windows Desktop installer: `npm run tauri:build -- --bundles nsis`
