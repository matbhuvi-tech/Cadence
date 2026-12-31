# Configuration & CLI Reference

Cadence Engines are configured via command-line flags and `CADENCE_*` environment variables (for Docker Compose `.env` and Linux `systemd` `/etc/cadence/playback-engine.env`).

## Network Ports

| Port | Protocol | Purpose | Exposure Recommendation |
| :--- | :--- | :--- | :--- |
| **`4040`** | TCP (`HTTPS` + SSE) | Control API v2, embedded **Mobile Remote Web PWA**, catalog paging, artwork serving, SSE events | Loopback & Private LAN only (`Configure-CadenceFirewall.ps1` / `ufw` / `firewalld`) |
| **`18890`** | TCP (`HTTP`) | Adaptive paced UPnP / DLNA audio media stream | Private LAN only (reachable by UPnP renderers) |
| **`1900`** | UDP (`SSDP`) | UPnP renderer discovery (`M-SEARCH` / `NOTIFY`) | Private LAN multicast/broadcast |
| **`5353`** | UDP (`mDNS`) | Engine & Desktop LAN advertisement (`_cadence-core._tcp.local.` on Windows) | Private LAN multicast |
| **`8443`** | TCP (`HTTPS`) | Optional Recommendation Engine API (`/v1/*` queries, voice transcription, ingest) | Private LAN only (`Configure-CadenceRecommendationFirewall.ps1`) |
| **`8444`** | TCP (`HTTP`) | Optional Recommendation Engine **Setup & AI Models Dashboard** | Loopback-only (`127.0.0.1`, never exposed to LAN) |

## Data Directory Layout

| Platform / Mode | Default Location | Key Files Stored |
| :--- | :--- | :--- |
| **Windows (Tray & Installer Service)** | `%LOCALAPPDATA%\CadenceEngine` | `cadence.db`, `cadence.db-wal`, `node-identity.json`, `pairing-token`, `tls-cert.pem`, `tls-key.pem`, `tls-cert.json`, `localhost-pairing.json`, `renderer-profiles.json`, `service.log`, `backups\` |
| **Windows Service (CLI Default)** | `%ProgramData%\CadenceEngine` | Same layout when `cadence-engine service install` is invoked without `--data-dir` |
| **Linux (`systemd` / Docker / TrueNAS)** | `/var/lib/cadence` | Same layout (`0700` dir, `0600` secret files) |
| **Recommendation Engine (Windows)** | `%LOCALAPPDATA%\CadenceRecommendation` | `config.json`, `certs\server.pem`, `certs\server.key`, `ingest.key`, `query.key`, `audio_index.sqlite3`, staged audio & logs |

## Environment Variables (`CADENCE_*`)

### Shared Engine Variables (`cadence-engine` & `cadence-headless`)

| Variable | Default | Description |
| :--- | :--- | :--- |
| `CADENCE_DATA_DIR` / `CADENCE_APP_DATA_DIR` | Platform default | Override the persistent engine data directory (`CADENCE_DATA_DIR` takes precedence). |
| `CADENCE_BROWSE_ROOTS` | OS drive roots / `/music` | Path-separator-delimited list (`;` on Windows, `:` on Linux) of browsable music root directories. |
| `CADENCE_PAIRING_TOKEN` | Auto-generated (64 hex chars) | Custom persistent pairing secret (`32–256` URL-safe characters). |
| `CADENCE_UPNP_DESC_URL` | Auto-discovered via SSDP | Explicit UPnP `MediaRenderer` device description XML URL override (useful when VLANs or router IGMP settings block multicast SSDP; legacy alias `CADENCE_RS130_DESC_URL` is still accepted). |
| `CADENCE_SSDP_INTERFACE_IP` | `CADENCE_ADVERTISED_IP` | Outbound local IPv4 interface bound via `IP_MULTICAST_IF` for SSDP `M-SEARCH` on multi-NIC Linux hosts. |
| `CADENCE_DISABLE_ENRICHMENT` | Unset (`enabled`) | Set to `1` to disable the background enrichment worker. |
| `CADENCE_GEMINI_SEARCH` | `never` | Controls Google Search for Gemini Batch. Opting into `auto` or `always` can incur extra charges. [How enrichment uses providers](./album-enrichment#privacy-and-cost) |
| `CADENCE_DISABLE_ENRICHMENT_EXTERNAL` | Unset (`enabled`) | Set to `1` to keep enrichment strictly offline without external artwork lookups. |

### Linux Headless / Container Variables (`cadence-headless --dragonfish`)

| Variable | Default | Description |
| :--- | :--- | :--- |
| `CADENCE_ADVERTISED_IP` | *(Required)* | Reachable host LAN IPv4 advertised over mDNS, UPnP URLs, and SAN TLS certificate. |
| `CADENCE_MUSIC_DIR` | `/music` | Primary music mount path inside container / host service. |
| `CADENCE_TMP_DIR` | `/tmp` | Temporary staging directory for atomic snapshots. |
| `CADENCE_MUSIC_READ_ONLY` | `true` | `true` disables tag writes in Hardened profile; set `false` in Standard SMB profile. |
| `CADENCE_CONTROL_PORT` | `4040` | HTTPS control listener port. |
| `CADENCE_MEDIA_PORT` | `18890` | HTTP UPnP media server port. |
| `CADENCE_LABEL` | `Cadence Playback Engine` | Display name advertised to Desktop and Mobile controllers. |
| `CADENCE_HEADROOM_MB` | `1024` | Memory headroom reserved for OS/container before admitting RAM-locked tracks. |
| `CADENCE_MIN_LOCKABLE_MB` | *(Probe default)* | Minimum lockable `mlock` RAM threshold validated at startup. |
| `CADENCE_UPNP_RENDERER_UDN` | Selected in UI / Unset | Optional pinned UPnP renderer UDN (`uuid:...`) across DHCP IP changes (legacy alias `CADENCE_PINNED_RS130_UDN` is still accepted). |

### Docker Compose Host Variables (`.env`)

- `CADENCE_IMAGE` — Published GHCR image (`ghcr.io/matbhuvi-tech/cadence-playback-engine:<tag>`)
- `CADENCE_HOST_MUSIC_DIR` — Existing readable host music directory bound to `/music` (optional in Standard SMB profile)
- Internal app data (`/var/lib/cadence`) is stored automatically in the Docker-managed `cadence_data` persistent volume.

### Recommendation Sync & Audio Export Variables (`cadence-engine` & `cadence-headless`)

| Variable | Default | Description |
| :--- | :--- | :--- |
| `CADENCE_REC_URL` | Unset (`disabled`) | Base HTTPS origin of the Recommendation Engine (e.g., `https://<windows-lan-ip>:8443`). |
| `CADENCE_REC_INGEST_TOKEN` | Unset (`disabled`) | Bearer ingest token copied from `http://127.0.0.1:8444/` (never used on phones or browsers). |
| `CADENCE_REC_CERT` | System trust store | Path to the Recommendation Engine's public `server.pem` certificate for TLS pinning. |
| `CADENCE_REC_REL_ROOT` | Unset | Optional root path prefix used to compute relative path digests during catalogue reconciliation. |
| `CADENCE_DISABLE_REC_SYNC` | Unset (`enabled` when URL/token set) | Set to `1` to disable idle-only catalogue and listening-history sync to the Recommendation Engine. |
| `CADENCE_ENABLE_AUDIO_EXPORT` | Unset (`disabled`) | Set to `1` to opt into idle-only staged audio chunk uploads for MERT/CLAP/Essentia extraction. Independent of `CADENCE_DISABLE_REC_SYNC`. |
| `CADENCE_AUDIO_EXPORT_CHUNK_BYTES` | `262144` (`256 KiB`) | Chunk size for staged audio uploads (clamped to `16 KiB`–`512 KiB`). |
| `CADENCE_AUDIO_EXPORT_MAX_BPS` | `2097152` (`2 MiB/s`) | Maximum read/send pacing rate for idle-only audio export (minimum `16 KiB/s`, no catch-up bursts). |

## CLI Flags

### `cadence-engine` (Windows)

```text
cadence-engine [--data-dir <path>] [--port <u16>] [--localhost-only] [--label <name>] [--no-tray]
cadence-engine --stop | --restart
cadence-engine --doctor [--data-dir <path>] [--port <u16>]
cadence-engine --backup <tag> [--data-dir <path>] | --restore <tag> [--data-dir <path>]
cadence-engine --migrate-legacy-db [<path-to-cadence.db>] [--data-dir <path>]
cadence-engine --healthcheck [--data-dir <path>] [--port <u16>]
cadence-engine service <install|uninstall|start|stop|status> [--data-dir <path>] [--port <u16>] [--localhost-only] [--label <name>]
cadence-engine --version | --help
```

### `cadence-headless` (Linux / TrueNAS)

```text
cadence-headless --dragonfish [--data-dir <path>] [--music-dir <path>] [--tmp-dir <path>] [--advertised-ip <ipv4>] [--port <u16>] [--media-port <u16>] [--label <name>] [--headroom-mb <mb>]
cadence-headless --healthcheck [--data-dir <path>] [--port <u16>]
cadence-headless --doctor [--data-dir <path>] [--port <u16>]
cadence-headless --folders-list [--data-dir <path>] [--port <u16>]
cadence-headless --folders-add <path> [--scan-mode manual|startup] [--display-name <name>] [--scan] [--data-dir <path>] [--port <u16>]
cadence-headless --folders-remove <folder-id> [--data-dir <path>] [--port <u16>]
cadence-headless --folders-scan [folder-id] [--data-dir <path>] [--port <u16>]
cadence-headless --folders-scan-status [--data-dir <path>] [--port <u16>]
cadence-headless --pacer-status [--renderer-id <udn>] [--data-dir <path>] [--port <u16>]
cadence-headless --pacer-preset <ethernet|wifi> [--renderer-id <udn>] [--data-dir <path>] [--port <u16>]
cadence-headless --backup <tag> [--data-dir <path>] | --restore <tag> [--data-dir <path>]
cadence-headless --export-snapshot <src.db> <dest.db> | --preview-import ... | --import-snapshot ... | --rollback-import ...
cadence-headless --validate-dragonfish-recipe <yaml> [--validate-dockerfile <dockerfile>]
cadence-headless --version | --help
```

`--app-data-dir` and `--control-port` are accepted as aliases for `--data-dir` and `--port`.

### `cadence-recommendation` (Windows)

```text
cadence-recommendation [--data-dir <path>] [--port <8443>] [--setup-port <8444>] [--no-tray] [--autostart]
cadence-recommendation --stop
cadence-recommendation --doctor [--data-dir <path>]
cadence-recommendation service <install|start|stop|uninstall> [--data-dir <path>] [--port <8443>] [--setup-port <8444>]
cadence-recommendation --version | --help
```
