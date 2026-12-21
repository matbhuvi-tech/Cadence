# Recommendation Engine

The **Cadence Recommendation Engine** is an optional, 100% local AI companion service (`cadence-recommendation.exe`) that runs on a Windows PC alongside — or completely separate from — your Windows, Linux, or TrueNAS Playback Engine. It adds natural-language search, bilingual voice requests, and acoustic **More Like This** similarity without sending music, transcripts, or listening history to the cloud, and without entering the audio playback path.

::: tip Optional & Isolated from Playback
Cadence playback works completely without the Recommendation Engine. When enabled, the Playback Engine only syncs catalogue metadata, listening events, or optional audio excerpts during confirmed idle periods (outside `Loading`, `Playing`, `Paused`, and the 30-second post-playback cooldown).
:::

## What it unlocks

- **Natural-language & voice search (*Ask for music*):** Type or use push-to-talk voice requests in Tamil, English, or mixed Tamil/English. Recordings (up to 15 seconds, mono 16 kHz PCM) are transcribed locally with Whisper `large-v3` and discarded after processing. Optional local Ollama (`qwen2.5:7b`) improves intent parsing for complex natural-language requests.
- **Structured filtering, rediscovery & timed mixes:** Filter by exact title, film, composer, required singers, duet status, and original year range, rediscover neglected tracks when history is available, or build duration-bounded listening mixes.
- **Acoustic *More Like This* & passage similarity:** Open **More Like This** from any seed track on Desktop (side panel) or Mobile Remote (sheet). Combines **MERT** (`m-a-p/MERT-v1-95M`), **CLAP** (`laion/larger_clap_music`), and optional **Essentia** descriptors (tempo, onset rate, key/mode, timbre, and vocal/instrumental passage boundaries).
- **Recording deduplication & preferred DSD editions:** Duplicate editions and queued recordings are excluded from results. When both an original WAV and a verified **PGGB DSD** conversion exist and are playable, Cadence prefers the DSD edition automatically at preview time and falls back to WAV when DSD is unavailable.
- **Preview-first queue safety:** Every suggestion returns ranked Playback Engine track IDs with transparent reasons and catalogue freshness. Nothing mutates your queue automatically — only an explicit **Add to queue** (or **Replace**) submits revision-checked IDs to the Playback Engine. Once submitted, playback continues even if Windows sleeps or your phone disconnects.

## How to install (Windows)

**No separate Python, Node.js, or Rust setup is required.** Both installers include a bundled Python runtime, the native tray launcher (`cadence-recommendation.exe`), the loopback Setup Dashboard (`http://127.0.0.1:8444/`), and a Windows Defender Firewall helper for TCP `8443`.

### Option 1: All-in-One Installer

1. Download **`Cadence_<ver>_x64-setup.exe`** from [**GitHub Releases**](https://github.com/matbhuvi-tech/Cadence/releases).
2. During component selection, check **Cadence Recommendation Engine (AI Search & Voice)**.
3. Optionally check **Configure Windows Firewall for LAN & Mobile Remote** to allow private-network access on TCP `8443`.

### Option 2: Standalone Recommendation Engine Installer

Use this when your Playback Engine runs on **Linux, Docker, or TrueNAS SCALE** and you want the AI service on a separate Windows PC (ideally with an NVIDIA GPU):

1. Download **`Cadence.RecommendationEngine_<ver>_x64-setup.exe`** (`cadence-recommendation-setup.exe`) from [**GitHub Releases**](https://github.com/matbhuvi-tech/Cadence/releases).
2. Run the installer. It installs to:
   - **Binaries & bundled runtime:** `%LOCALAPPDATA%\Programs\CadenceRecommendation`
   - **Config, certs, tokens & index:** `%LOCALAPPDATA%\CadenceRecommendation`
3. Choose any optional components during setup:
   - **AI Capabilities (Guided Download)** — select packs now, or skip and install them later from the Setup Dashboard.
   - **Configure Windows Firewall for LAN Access (TCP 8443)** — adds a Private-profile Defender Firewall allow rule.
   - **Install as Windows Service (Headless)** — registers `CadenceRecommendationEngine` as an automatic Windows Service sharing `%LOCALAPPDATA%\CadenceRecommendation`.

Silent automation flags accepted by `cadence-recommendation-setup.exe`: `/S`, `/FIREWALL`, `/SERVICE`, `/TRAY`, `/WHISPER`, `/OLLAMA`, `/ACOUSTIC`, `/ESSENTIA`.

### Guided AI capability packs

Nothing downloads automatically at startup. You can install, inspect, or retry optional AI packs anytime from the local **Setup & AI Models Dashboard** at `http://127.0.0.1:8444/` (also linked from the Start Menu and inside Cadence Desktop's Recommendation Engine manager):

| Capability pack | Installer flag | Approx. download | What it installs & unlocks |
| :--- | :--- | :--- | :--- |
| **Core** *(Included)* | — | Bundled | Deterministic metadata search, alias & transliteration resolution, rediscovery, timed mixes, HTTPS API (`8443`), and Setup UI (`8444`). |
| **Voice Search** (`whisper_cuda`) | `/WHISPER` | ~4.5 GB | `faster-whisper` (`Systran/faster-whisper-large-v3`) + CUDA 12 wheels for local Tamil/English/mixed speech transcription. Reuses an existing Hugging Face snapshot if present; CPU INT8 fallback is supported for manual runs. |
| **Natural Language** (`ollama_qwen`) | `/OLLAMA` | ~4.7 GB | Detects local Ollama (or launches the official Ollama Windows installer) and pulls `qwen2.5:7b` for natural-language query parsing fallback. |
| **Acoustic Similarity** (`acoustic_gpu`) | `/ACOUSTIC` | ~3.8 GB | PyTorch CUDA + `m-a-p/MERT-v1-95M` and `laion/larger_clap_music` for automatic *More Like This* indexing on staged tracks. |
| **Vocal & Passage Analysis** (`essentia_wsl`) | `/ESSENTIA` | ~1.2 GB | Sets up `~/.cadence-essentia` inside WSL2 `Ubuntu-24.04` with SHA-256-verified `voice_instrumental-musicnn-msd-2.pb` for tempo, onset rate, key/mode, timbre, and vocal/instrumental passage boundaries. Requires WSL2 with `Ubuntu-24.04`. |

## Connect and pair

### 1. Connect your Playback Engine to the Recommendation Engine

Open **`http://127.0.0.1:8444/`** on the Windows PC where the Recommendation Engine is installed:

1. Copy the **Recommendation Address** (e.g., `https://<windows-lan-ip>:8443`).
2. Click **Show Token** → **Copy Token** to copy the **Ingest Token** (used only by the Playback Engine; never enter this on a phone or browser).
3. Click **Download `server.pem`** and place it on the Playback Engine host.
4. Set these environment variables on your Playback Engine (see [Configuration & CLI Reference](/docs/usage/configuration#recommendation-sync-audio-export-variables)) and restart the Playback Engine when idle:

::: code-group
```sh [Docker / Linux / TrueNAS (.env)]
CADENCE_REC_URL=https://<windows-lan-ip>:8443
CADENCE_REC_INGEST_TOKEN=<paste-ingest-token>
CADENCE_REC_CERT=/path/to/server.pem

# Optional: allow idle-only staged audio transfer for MERT/CLAP/Essentia extraction (off by default)
CADENCE_ENABLE_AUDIO_EXPORT=1
```
```powershell [Windows Playback Engine]
$env:CADENCE_REC_URL = "https://<windows-lan-ip>:8443"
$env:CADENCE_REC_INGEST_TOKEN = "<paste-ingest-token>"
$env:CADENCE_REC_CERT = "$env:LOCALAPPDATA\CadenceRecommendation\certs\server.pem"
```
:::

::: info Audio export is opt-in and independent of catalogue sync
Catalogue and history sync run whenever `CADENCE_REC_URL` and `CADENCE_REC_INGEST_TOKEN` are set (disable with `CADENCE_DISABLE_REC_SYNC=1`). Acoustic audio export stays **disabled by default** until you explicitly set `CADENCE_ENABLE_AUDIO_EXPORT=1`.
:::

### 2. Allow controller origins and pair Desktop or Mobile Remote

1. In **`http://127.0.0.1:8444/`**, add your controller origins (comma-separated, exact HTTPS origin without a trailing slash) under **Allowed Playback Engine / Remote Origins** — for example:
   - Android Capacitor APK: `https://localhost`
   - Mobile Remote Web PWA served by a Playback Engine: `https://<engine-lan-ip>:4040`
2. Click **Save & Restart**.
3. Open **Ask for music** or **More Like This** in Cadence Desktop or Mobile Remote, enter the Recommendation Address (`https://<windows-lan-ip>:8443`), and pair.

## How ranking and fallbacks behave

- **Frozen similarity blend:** When acoustic features are indexed, **song similarity** weights **45% MERT, 30% Essentia, 25% CLAP**, and **passage similarity** weights **50% MERT, 40% Essentia, 10% CLAP**.
- **Metadata-only fallback:** If a seed track does not yet have acoustic vectors (or acoustic packs are not installed), previews fall back clearly to metadata-based ranking without claiming acoustic evidence.
- **Strict filters win:** Explicit constraints (composer, required singers, duet, year range, exclusions) are never silently relaxed. When matches run out, Cadence returns a shorter or empty list rather than violating your filters.
- **DSD preference at runtime:** Acoustic analysis never weights audio formats. When previewing a matched recording that has both a WAV and a verified PGGB DSD edition, Cadence selects the playable DSD track ID automatically and falls back to WAV if DSD is unavailable or unsupported.

For ownership boundaries, idle-only transport gates, GPU scheduling, staging quotas, and API contracts, see [Recommendation Engine Architecture](/docs/architecture/recommendation-engine).
