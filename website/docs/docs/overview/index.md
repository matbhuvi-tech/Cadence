# Overview & Architecture

**Cadence is built around paced UPnP playback.** Its recommended path sends original media bytes from a RAM-backed engine to your network renderer, with adaptive delivery pacing and dedicated transport scheduling on Windows and Linux/TrueNAS.

**Library → Cadence engine → paced UPnP → network renderer → DAC**

To choose between Ethernet and Wi-Fi settings, understand the controls, or tune Cadence for your own streamer, see [UPnP renderer pacing and calibration](/docs/usage/renderer-pacing).

The [published UPnP measurements](/docs/architecture/audio-engine#upnp-measurements) feature TrueNAS Ethernet DSD256 delivery to a HiFi Rose RS130, with earlier PCM and DSD256 Wi-Fi captures retained separately. WASAPI Exclusive is also available for local Windows audio output.

## Engine-First Ecosystem

Cadence separates audio ownership from control surfaces so your library, queue, and DAC connection stay deterministic and independent:

| Role | Binary / Artifact | Responsibilities |
| :--- | :--- | :--- |
| **Playback Engine (Windows)** | `cadence-engine.exe` *(Tray daemon or Windows Service)* | Owns `cadence.db`, folder scanning, artwork cache, tag commits, **UPnP/DLNA** (recommended), local **WASAPI Exclusive** output, and HTTPS/mDNS pairing. |
| **Playback Engine (Linux / NAS)** | `cadence-headless` *(OCI container, `.deb`/`.rpm`, or `.tar.gz`)* | Tauri-free headless core for Linux and TrueNAS SCALE, serving **UPnP/DLNA** (paced PCM/DSD), local/host-mounted library scanning, embedded **Mobile Remote Web PWA**, and LAN controllers. |
| **Desktop Controller** | `Cadence Core` *(Windows Tauri v2 + React)* | Thin browsing, listening, telemetry, in-app SMB mounting, and idle-only Curate UI connecting locally (`127.0.0.1:4040`) or across the LAN (`https://<engine-ip>:4040`). |
| **Mobile Remote** | Embedded **Web PWA** or `Cadence.Remote_<ver>.apk` | Direct Wi-Fi control on iOS & Android (`https://<engine-ip>:4040` or Desktop QR), watched-folder management, UPnP renderer selection, Ethernet/Wi-Fi pacing presets, and gapless queue control. |
| **Recommendation Engine *(Windows, Optional)*** | `cadence-recommendation.exe` *(Tray or Windows Service)* | Isolated local AI companion for bilingual voice/text search (**Ask for music**), **More Like This** acoustic similarity (MERT, CLAP, optional Essentia), and guided AI model setup (`http://127.0.0.1:8444/`). |

## Choose Your Setup

| Your Setup | What to Install | Start Here |
| :--- | :--- | :--- |
| **Single Windows PC** *(UPnP recommended; WASAPI Exclusive for local audio output)* | Unified installer `Cadence_<ver>_x64-setup.exe` (Desktop + Local Playback Engine checked by default) | [Windows Guide](/docs/installation/windows) |
| **Linux or NAS Server + Phone / Tablet *(No Windows PC)*** | Engine on Linux/TrueNAS (`install.sh` or `.deb`/`.rpm`) **+** open `https://<engine-ip>:4040` on iOS/Android *(Web PWA)* or install `Cadence.Remote_<ver>.apk` *(Android)* | [Docker](/docs/installation/docker) · [TrueNAS](/docs/installation/truenas) · [Linux Native](/docs/installation/linux) · [Mobile Guide](/docs/installation/mobile) |
| **Linux or NAS Server + Windows Controller** | Engine on Linux (`install.sh` or `.deb`/`.rpm`) **+** Windows Desktop (`Cadence_<ver>_x64-setup.exe` with Local Engine unchecked) | [Docker](/docs/installation/docker) · [TrueNAS](/docs/installation/truenas) · [Linux Native](/docs/installation/linux) |
| **Phone / Tablet Companion *(with Windows Desktop)*** | Open Desktop **Remote → QR Code** *(PWA, zero install)* or install the Android APK | [Mobile Remote Guide](/docs/installation/mobile) |

## Controller Feature Matrix (Mobile Remote vs. Windows Desktop)

You can run Cadence completely headless on Linux or TrueNAS using only a phone or tablet for everyday listening and setup:

| Capability | Mobile Remote *(iOS/Android Web PWA & Android APK)* | Windows Desktop (`Cadence Core`) | Headless Linux CLI (`cadence-headless`) |
| :--- | :--- | :--- | :--- |
| **Browse, search, filter, gapless queue & bit-perfect playback** | Yes | Yes | — |
| **Discover & select UPnP/DLNA network renderers** | Yes (**Now Playing → Output Device**) | Yes (**Settings → Audio Output**) | Env override (`CADENCE_UPNP_RENDERER_UDN` / `CADENCE_UPNP_DESC_URL`) |
| **Add, rescan & remove mounted music folders** | Yes (**Connection Status → Library Folders**) | Yes (**Browse → Add Folder**) | Yes (`--folders-add`, `--folders-list`, `--folders-scan`) |
| **Switch UPnP Ethernet / Wi-Fi link pacing presets** | Yes (**Connection Status → UPnP Stream Pacing**) | Yes (**Settings → Playback Engine → Renderer pacing** + custom lead fields) | Yes (`--pacer-preset ethernet\|wifi`, `--pacer-status`) |
| **Mount remote SMB shares dynamically inside the UI** | No *(mount shares on the Linux/NAS host instead)* | Yes *(Standard Docker profile)* | Host OS (`/etc/fstab` / NAS dataset) |
| **Curate workbench (tag editing, federated candidates, artwork commits)** | No | Yes *(while playback is idle)* | — |
| **Health diagnostics, atomic backup & restore** | Connection diagnostics & redacted support report | Engine telemetry & diagnostics | Yes (`--doctor`, `--backup`, `--restore`, `backup.py`) |
| **AI search, voice & *More Like This*** | Yes *(with optional [Recommendation Engine](/docs/usage/recommendation-engine))* | Yes *(with optional [Recommendation Engine](/docs/usage/recommendation-engine))* | — |

## Supported Formats & Privacy

- **Lossless Native Playback:** FLAC, WAV, AIFF, ALAC, and 1-bit **DSD** (`.dsf` / `.dff`, native container header clock extraction for DSD64–DSD256+). No FFmpeg runtime dependency or hidden resampling.
- **100% Local Library & Zero Telemetry:** Your music files and SQLite catalog stay on your hardware (`%LOCALAPPDATA%\CadenceEngine` on Windows, `/var/lib/cadence` on Linux). Online metadata enrichment runs strictly on user action in Curate mode while playback is stopped.
