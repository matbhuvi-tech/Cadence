# TrueNAS SCALE Installation

Cadence provides native **TrueNAS SCALE 25.10+** custom-app deployment via middleware (`midclt`), installing **zero extra OS packages** on the NAS host.

## Prerequisites

1. TrueNAS SCALE **25.10 or later** with an Apps pool configured in **Apps → Configuration**. *(TrueNAS 24.10 / 25.04 can use manual Custom App YAML below; Dragonfish 24.04 legacy Kubernetes users see [`deploy/truenas-dragonfish/README.md`](https://github.com/matbhuvi-tech/Cadence/blob/main/deploy/truenas-dragonfish/README.md).)*
2. **Internal app data (`/var/lib/cadence`) requires no manual dataset or ACL setup:** Cadence automatically stores `cadence.db`, TLS certificates, identity, `pairing-token`, and internal backups inside a **Docker-managed persistent volume (`cadence_data`)** that handles permissions automatically and survives upgrades.
3. **Music folder (required for Mobile-only setups & Hardened Read-Only mode; optional only when mounting SMB shares from Windows Desktop):** Select your music dataset (e.g., `/mnt/tank/music`) and grant **UID/GID `568` (`apps`)** read + traverse ACLs via the TrueNAS Dataset ACL editor (never run recursive `chmod`/`chown` on shared NAS datasets).

## Option 1: Guided Setup (`midclt` Custom App — Recommended)

Download `install.sh` (or `Cadence.PlaybackEngine_<ver>_Linux-setup.zip`) from [**GitHub Releases**](https://github.com/matbhuvi-tech/Cadence/releases) onto your TrueNAS host and run in the TrueNAS shell:

```sh
sudo sh install.sh
```

How the TrueNAS wizard behaves:

- Verifies `install.py`, `backup.py`, and Compose manifests against `cadence_checksums.txt` over HTTPS before running.
- Detects TrueNAS (`midclt`) and refuses to invoke `apt` or modify base system packages.
- Lets you choose **1. Standard (Default — SMB mounting & Curate read/write)** or **2. Hardened Read-Only (`568:568`, `/music:ro`, AppArmor enforced)**.
- Configures `/var/lib/cadence` on the Docker-managed `cadence_data` volume automatically (migrating any legacy `CADENCE_HOST_DATA_DIR` install on redeploy while leaving the old folder untouched as a safety copy).
- Probes your local music path (if selected) non-destructively as UID `568`, deploys the Custom App via `midclt call app.create` / `app.update`, and stores `.env`, `compose.yml`, and `backup.py` in `<pool>/cadence-installation`.

After setup, monitor container status, readiness, and logs directly from the **TrueNAS Apps** UI. To control TrueNAS without a Windows PC, open `https://<truenas-lan-ip>:4040` in Safari (iOS) or Chrome (Android) — or pair the Android APK via **Manual IP → Cadence Core → HTTPS (Pinned)** — then add `/music` under **Library Folders** and select your UPnP streamer under **Now Playing → Output Device** (see [Mobile Remote Guide](/docs/installation/mobile)). To export or restore backups to a custom host dataset, see [Backup, Restore & Upgrades](/docs/usage/backup-restore).

## Option 2: Manual Custom App YAML (TrueNAS 24.10+)

1. Open **Apps → Discover Apps → menu → Install via YAML**.
2. Paste either [`compose.yml`](https://github.com/matbhuvi-tech/Cadence/blob/main/deploy/playback-engine/compose.yml) (Standard SMB) or [`compose.hardened.yml`](https://github.com/matbhuvi-tech/Cadence/blob/main/deploy/playback-engine/compose.hardened.yml) (Hardened Read-Only).
3. Replace **every** `${...}` variable with literal values (published image tag, TrueNAS LAN IPv4 address, and absolute `/mnt/...` music path if mounting `/music` — TrueNAS YAML UI does not load a `.env` file). Internal app data uses the `cadence_data` Docker volume automatically.
4. Ensure **Host Network** (`network_mode: host`) and **`IPC_LOCK`** capability remain enabled so SSDP/mDNS discovery and `mlock` RAM pinning work.

::: tip Memory Limits vs. ZFS ARC
Because locked track buffers (`mlock`) cannot be swapped out, keep container `mem_limit` (`4g` default) well below `Host RAM − ZFS ARC target` so TrueNAS never faces memory pressure.
:::
