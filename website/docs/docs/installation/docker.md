# Docker & Compose Installation

The Cadence Linux Playback Engine (`ghcr.io/matbhuvi-tech/cadence-playback-engine`) runs `cadence-headless --dragonfish` on `linux/amd64` and `linux/arm64` hosts with **no FFmpeg dependency**.

## Requirements

- **Linux kernel 5.6+** (`openat2` path containment is enforced; symlinks under library roots are rejected).
- **Docker Engine** and **Docker Compose v2** (`docker compose`).
- **Host networking** (`network_mode: host`) on a stable LAN IPv4 reachable by Desktop/Mobile controllers and UPnP renderers.

::: warning Firewall & Private LAN Rules
The engine listens on TCP `4040` (HTTPS control, SSE & embedded Mobile Remote Web PWA), TCP `18890` (UPnP HTTP media pulled by your streamer), and UDP `1900` (SSDP renderer discovery). Keep these restricted to your private LAN — never expose them to the public internet.

If a host firewall (`ufw` or `firewalld`) is active on Linux, allow your LAN subnet (replace `192.168.1.0/24` with yours) so your phone can connect and your UPnP streamer can pull audio on `18890`:

```sh
# Ubuntu / Debian (UFW)
sudo ufw allow from 192.168.1.0/24 to any port 4040,18890 proto tcp
sudo ufw allow from 192.168.1.0/24 to any port 1900 proto udp

# Fedora / RHEL (firewalld)
sudo firewall-cmd --permanent --add-rich-rule='rule family="ipv4" source address="192.168.1.0/24" port port="4040" protocol="tcp" accept'
sudo firewall-cmd --permanent --add-rich-rule='rule family="ipv4" source address="192.168.1.0/24" port port="18890" protocol="tcp" accept'
sudo firewall-cmd --permanent --add-rich-rule='rule family="ipv4" source address="192.168.1.0/24" port port="1900" protocol="udp" accept'
sudo firewall-cmd --reload
```
:::

## Deployment Profiles

| Profile | Template | Container User / Capabilities | Music Access | In-App SMB Mounting |
| :--- | :--- | :--- | :--- | :--- |
| **Standard *(Default)*** | `compose.yml` | `user: 0:0`, `IPC_LOCK`, `SYS_ADMIN`, `DAC_READ_SEARCH`, `DAC_OVERRIDE`, `apparmor:unconfined` | Read/Write (`/music` optional) | **Enabled** (`mount.cifs` from UI) |
| **Hardened Read-Only *(Optional)*** | `compose.hardened.yml` | `user: 568:568`, `IPC_LOCK` only, AppArmor enforced | Read-Only (`/music:ro` required) | **Disabled** (host-mounted music) |

> **Why does the Standard profile request `SYS_ADMIN`?** Linux kernel `mount.cifs` requires `SYS_ADMIN` and `DAC_READ_SEARCH` inside the container to mount SMB shares from the Cadence Desktop UI. The engine still keeps persistent files in `/var/lib/cadence` accessible to UID/GID `568` (`cadence`). Choose `compose.hardened.yml` if you mount shares on the host and do not need Curate file writes.

::: warning Mobile-Only Users (No Windows PC): Mount Music on the Host
Dynamic in-app SMB share mounting is configured from **Cadence Desktop (Windows)**. If you control Cadence exclusively from a phone or tablet (**Mobile Remote**), mount your local drive or NAS CIFS/NFS share on the Linux host first (e.g. via `/etc/fstab`) and provide that host path during `install.sh` (or set `CADENCE_HOST_MUSIC_DIR` in `.env`) — **do not skip the local music folder**.
:::

## Option 1: Guided Setup (`install.sh`)

Download `install.sh` (or `Cadence.PlaybackEngine_<ver>_Linux-setup.zip`) from [**GitHub Releases**](https://github.com/matbhuvi-tech/Cadence/releases) and run:

```sh
sh install.sh
```

What the wizard does:

1. Downloads `cadence_checksums.txt` over HTTPS (TLS 1.2+) and verifies `install.py`, `backup.py`, and remote `compose.yml` / `compose.hardened.yml` digests fail-closed before execution.
2. Detects available releases (including pre-releases) and suggests your host's LAN IPv4 address.
3. Prompts you to select **1. Standard (Default — SMB mounting)** or **2. Hardened Read-Only (Non-root UID 568)**.
4. Configures `/var/lib/cadence` automatically on the Docker-managed `cadence_data` persistent volume (no host data-directory permission setup required), checks UID/GID `568` read permissions on `/music` if mounted, validates `docker compose config`, pulls the image, and starts the container.
5. On Debian/Ubuntu hosts, offers to install missing `python3`, `curl`, `docker`, or Compose v2 packages from `apt`. On re-runs over `~/cadence-playback-engine`, it backs up `.env` and `compose.yml` automatically, migrates any legacy `CADENCE_HOST_DATA_DIR` install to `cadence_data`, and rolls back if validation fails.

## Option 2: Manual Docker Compose

1. Internal engine data (`/var/lib/cadence`) is stored automatically in the Docker-managed `cadence_data` volume. If mounting a local `/music` folder, ensure UID/GID `568` has read/traverse access to it.
2. Copy `deploy/playback-engine/.env.example` to `.env` alongside `compose.yml` (or `compose.hardened.yml`) and edit all values:

```dotenv
CADENCE_IMAGE=ghcr.io/matbhuvi-tech/cadence-playback-engine:v0.1.0-rc.3
CADENCE_ADVERTISED_IP=192.168.1.50
CADENCE_HOST_MUSIC_DIR=/srv/music
CADENCE_LABEL=Cadence Playback Engine
```

::: tip Optional SMB-Only Standard Setup *(Windows Desktop Users Only)*
When using `compose.yml` (Standard profile) with **Cadence Desktop** exclusively for in-app SMB shares without a local `/music` folder, remove the block between `# LOCAL_MUSIC_VOLUME_START` and `# LOCAL_MUSIC_VOLUME_END`. *(Mobile-only setups must keep a host-mounted `/music` volume.)*
:::

3. Validate and launch:

```sh
docker compose config
docker compose pull
docker compose up -d
```

4. Verify readiness and diagnostics:

```sh
docker compose ps
docker compose exec playback-engine /usr/local/bin/cadence-headless --doctor
```

Both Compose templates grant `IPC_LOCK`, `ulimits.memlock: -1`, a `4 GiB` container `mem_limit` (increase for very large single tracks while leaving host RAM headroom for ZFS ARC/OS), and a 60-second HTTPS `/healthz` healthcheck.

Multiple local library folders can be exposed by mounting them under separate container paths and setting `CADENCE_BROWSE_ROOTS=/music:/music2`. Keep container paths consistent across upgrades.

## Next Steps for Mobile-Only Users

1. **Connect Mobile Remote:** Open `https://<CADENCE_ADVERTISED_IP>:4040` in Safari (iOS) or Chrome (Android), or pair the Android APK using **Manual IP → Cadence Core → HTTPS (Pinned)** (see the [Mobile Remote Guide](/docs/installation/mobile)).
2. **Add & scan `/music`:** Tap **Add Music Folder** in Mobile Remote — or run from the host CLI:
   ```sh
   docker compose exec playback-engine /usr/local/bin/cadence-headless --folders-add /music --scan
   docker compose exec playback-engine /usr/local/bin/cadence-headless --folders-scan-status
   ```
3. **Select UPnP streamer & link preset:** Pick your streamer under **Now Playing → Output Device**. If your streamer connects over Wi-Fi, switch to the Wi-Fi pacing preset in Mobile Remote (**Connection Status → UPnP Stream Pacing**) or via CLI (`docker compose exec playback-engine /usr/local/bin/cadence-headless --pacer-preset wifi && docker compose restart playback-engine`).
