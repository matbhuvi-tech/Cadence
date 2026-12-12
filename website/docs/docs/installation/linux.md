# Native Linux Installation (`.deb` / `.rpm` / `systemd`)

**Native compatibility:** These dynamically linked binaries are built on Debian 12 and require **glibc >= 2.36** (including the tarball). Older hosts such as Ubuntu 22.04 and RHEL 9 cannot run them; use the container deployment instead. Packages declare their runtime dependencies. Native installs also require Linux kernel 5.6+, systemd and cgroup v2.

For bare-metal Linux servers, the release workflow generates pre-built **`.deb`**, **`.rpm`**, and standalone **`.tar.gz`** archives for **`amd64`** and **`arm64`** on [**GitHub Releases**](https://github.com/matbhuvi-tech/Cadence/releases) — with **zero FFmpeg dependency**.

## System Requirements

- Linux kernel **5.6+** (`openat2` path containment).
- `systemd` with `cgroup v2` and permission to grant `CAP_IPC_LOCK` (`LimitMEMLOCK=infinity`).
- Architecture: `x86_64` (`amd64`) or `aarch64` (`arm64`).
- Private-LAN firewall access on **TCP `4040`** (HTTPS control & embedded Mobile Remote Web PWA), **TCP `18890`** (UPnP HTTP audio delivery to your streamer), and **UDP `1900`** (SSDP discovery) — never expose these ports to the public internet.

## Option 1: Debian / Ubuntu (`.deb`) or Fedora / RHEL (`.rpm`)

Download the matching package for your architecture and install:

::: code-group
```sh [Debian / Ubuntu (.deb)]
sudo apt install ./Cadence.PlaybackEngine_<ver>_linux_<arch>.deb
```

```sh [Fedora / RHEL (.rpm)]
sudo dnf install ./Cadence.PlaybackEngine_<ver>_linux_<arch>.rpm
```
:::

### What the Package Configures

- System user and group `cadence` (preferring UID/GID `568` to match TrueNAS/Docker data volumes).
- Persistent data directory `/var/lib/cadence` (`0700`, owned by `cadence:cadence`).
- Environment file `/etc/cadence/playback-engine.env` (`0640`, preserved across package upgrades).
- Binary `/usr/bin/cadence-headless` and hardened unit `/usr/lib/systemd/system/cadence-playback-engine.service` (`CapabilityBoundingSet=CAP_IPC_LOCK`, `AmbientCapabilities=CAP_IPC_LOCK`, `LimitMEMLOCK=infinity`, `MemoryMax=4G`, `ProtectSystem=strict`, `ProtectHome=yes`).

### Configure & Start

1. Edit `/etc/cadence/playback-engine.env` with your LAN IPv4 address and music folder(s):

```dotenv
CADENCE_ADVERTISED_IP=192.168.1.50
CADENCE_APP_DATA_DIR=/var/lib/cadence
CADENCE_MUSIC_DIR=/music
CADENCE_BROWSE_ROOTS=/music
CADENCE_MUSIC_READ_ONLY=true
CADENCE_LABEL="Cadence Playback Engine"
```

2. Grant `cadence` read/traverse permission to your music directory (e.g., POSIX ACLs or shared group) — remember symlinks inside library roots are rejected.
3. Enable, start, and verify health:

```sh
sudo systemctl enable --now cadence-playback-engine
sudo -u cadence cadence-headless --doctor --data-dir /var/lib/cadence
```

4. *(If `ufw` or `firewalld` is enabled)* Allow your private LAN subnet (replace `192.168.1.0/24` with yours):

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

### Headless Setup with Mobile Remote Only *(No Windows PC)*

1. **Open Mobile Remote:** Visit `https://<CADENCE_ADVERTISED_IP>:4040` in Safari (iOS) or Chrome (Android) and accept the local self-signed TLS prompt once — or install `Cadence.Remote_<ver>.apk` on Android and connect via **Manual IP → Cadence Core → HTTPS (Pinned)** (see [Mobile Remote Guide](/docs/installation/mobile)).
2. **Add & scan your music directory:** Setting `CADENCE_MUSIC_DIR` / `CADENCE_BROWSE_ROOTS` authorizes the root; index it either in Mobile Remote (**Add Music Folder** / **Connection Status → Library Folders**) or from the Linux CLI:
   ```sh
   sudo -u cadence cadence-headless --folders-add /music --scan --data-dir /var/lib/cadence
   sudo -u cadence cadence-headless --folders-scan-status --data-dir /var/lib/cadence
   ```
3. **Select your UPnP streamer & pacing preset:** In Mobile Remote, open **Now Playing → Output Device** to scan and bind your streamer. If the streamer uses Wi-Fi, select **Wi-Fi Link** under **Connection Status → UPnP Stream Pacing** (or run `sudo -u cadence cadence-headless --pacer-preset wifi --data-dir /var/lib/cadence` and `sudo systemctl restart cadence-playback-engine`).

## Option 2: Portable `.tar.gz` Archive

For distributions without `apt`/`dnf` (or custom prefixes):

1. Extract `Cadence.PlaybackEngine_<ver>_linux_<arch>.tar.gz` and install `cadence-headless` to `/usr/local/bin/cadence-headless` (`chmod 0755`).
2. Create system user/group `cadence` (UID/GID `568` recommended) and writable `/var/lib/cadence`.
3. Copy [`playback-engine.env.example`](https://github.com/matbhuvi-tech/Cadence/blob/main/deploy/playback-engine/playback-engine.env.example) to `/etc/cadence/playback-engine.env` and [`cadence-playback-engine.service`](https://github.com/matbhuvi-tech/Cadence/blob/main/deploy/playback-engine/nfpm/cadence-playback-engine.service) to `/etc/systemd/system/cadence-playback-engine.service` (adjust `ExecStart=/usr/local/bin/cadence-headless --dragonfish` and `ReadWritePaths` as needed).
4. Reload and start:

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now cadence-playback-engine
sudo -u cadence /usr/local/bin/cadence-headless --doctor --data-dir /var/lib/cadence
```
