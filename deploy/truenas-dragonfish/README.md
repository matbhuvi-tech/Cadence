# Cadence Core on TrueNAS SCALE Dragonfish 24.04

> **Legacy Recipe (Dragonfish 24.04 Kubernetes Only):** TrueNAS SCALE **24.10+ / 25.10+** and general Linux deployments use Docker Compose and the guided `install.sh` setup. See [`deploy/playback-engine/README.md`](../playback-engine/README.md) unless you are specifically running TrueNAS SCALE Dragonfish 24.04.

Versioned deployment recipe for the headless `cadence-core` (`cadence-headless`) container on TrueNAS SCALE Dragonfish 24.04.

## Phase 1 library API and local verification

The controller now uses real HTTPS with a persistent self-signed certificate.
Trust/pin the engine certificate before connecting; `tlsFingerprintSha256` identifies
that certificate. All `/v1/*` APIs, artwork and progress streams require an
`x-cadence-token` or `Authorization: Bearer ...` header. Query-string tokens are
not supported. The owner credential is generated once in app data as `pairing-token`
(0600 on Linux); protect it as a secret. `CADENCE_PAIRING_TOKEN` can override it
with a random 32–256 character value for an isolated test deployment.

`CADENCE_BROWSE_ROOTS` is an OS path list (colon-separated on Linux), defaulting to
`CADENCE_MUSIC_DIR`. It authorizes directories, never arbitrary paths from a client.
Library roots must not overlap persistent app data. Linux requires `openat2`
(kernel 5.6+); unsupported kernels fail closed. Symlinks beneath roots are rejected,
including symlinks targeting another otherwise authorized directory.

Mount separate datasets at `/music/master` and `/music/archive` to browse and scan
both beneath `/music` (or mount extra roots such as `/music-share2` and list them colon-separated in `CADENCE_BROWSE_ROOTS`); examples are included in Compose. In the Custom App YAML,
add one `hostPath` volume and `volumeMount` for each submount, retaining
`readOnly: true` for playback-only deployments.

> **Important — Write Permission Required for Curate Tag Writing:**  
> By default, `cadence-core` mounts `/music` read-only (`:ro` + `CADENCE_MUSIC_READ_ONLY=true`). Playback, library browsing, AI/provider lookup, and saving Curate drafts/dry-runs work in read-only mode, **but writing embedded tags back to audio files requires ALL three:**
> 1. Mount the music volume read-write (`:rw`),
> 2. Set `-e CADENCE_MUSIC_READ_ONLY=false`, and
> 3. Grant UID/GID `568:568` (`apps`) read + write ACLs on the host dataset.
> *(Supported write containers: `FLAC`, `WAV`, `MP3`, `MP4/M4A`, `AIFF`; DSD `.dsf`/`.dff` tags and folder/file renames remain read-only.)*

Run the disposable regression harness from the repository root:

```sh
docker build -f deploy/engine-regression/Dockerfile -t cadence-engine-regression:phase1 .
docker run --rm --network none --cap-add SYS_PTRACE cadence-engine-regression:phase1
```

The image includes Rust tests, Node/tsx contract tooling, ffmpeg, synthetic DSD256,
Python HTTP acceptance tests and a Linux syscall audit. The run creates its own
database/music/caches under temporary directories, starts the actual executable,
and never contacts a NAS or renderer. Network access is required to build the
image; execution needs no external network. This is not physical RS130 or
audiophile performance qualification.

See [the Phase 1 evidence and API contract](../../reports/standalone-playback-phase1.tdd.md)
for supported operations, writer limits and release gates.

## Host & Dataset Preparation

1. **App Data Dataset (SSD recommended):**
   Create a dedicated dataset (for example `/mnt/ssd-pool/apps/cadence`) separate from `/music` and assign `apps` (`568:568`) full read/write ACLs.
2. **Music Dataset (Read-Only by default):**
   Mount your music dataset at `/music` with `readOnly: true` and grant `apps` (`568:568`) read-only traversal/read ACLs.
3. **Wired LAN IP:**
   Set `CADENCE_ADVERTISED_IP` to the wired LAN IPv4 address of the TrueNAS host reachable by your UPnP renderer. Pod (`172.16.x.x` / `10.42.x.x`), loopback (`127.x.x.x`), unspecified (`0.0.0.0`), link-local (`169.254.x.x`), and Tailscale/CGNAT (`100.64.0.0/10`) addresses are rejected at startup.
4. **Ports & Host Networking:**
   `hostNetwork: true` exposes fixed TCP `4040` (controller), TCP `18890` (UPnP media HTTP), and UDP `1900` (SSDP) without kube-proxy NAT. Fixed listener conflicts fail `/healthz` readiness immediately.
5. **Memory & `CAP_IPC_LOCK`:**
   `IPC_LOCK` capability + explicit container memory limits (`4Gi` recommended for DSD/high-res PCM album admission) allow `mlock` pre-faulting with zero pageable fallback.

## Build OCI `linux/amd64` Image

### 1. Transfer build files from Windows to TrueNAS
Avoid `scp -r src-tauri` because `src-tauri/target/` contains multi-GB Windows build artifacts. Package only the files needed by `Dockerfile` and copy the archive to TrueNAS:

```powershell
tar -cf cadence-core-src.tar deploy/truenas-dragonfish deploy/playback-engine/Dockerfile src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/build.rs src-tauri/src
scp cadence-core-src.tar <user>@<truenas-ip>:~/
```

On TrueNAS:

```bash
mkdir -p ~/cadence-core-build && tar -xf ~/cadence-core-src.tar -C ~/cadence-core-build && cd ~/cadence-core-build
```

For an existing TrueNAS Docker Compose installation, use the installer in the
archive to rebuild and recreate the current Playback Engine app:

```bash
tar -xf ~/cadence-core-src.tar deploy/truenas-dragonfish/install-local.sh
bash deploy/truenas-dragonfish/install-local.sh ~/cadence-core-src.tar
```

Grounded Gemini fallback is optional. Provide the Gemini key in a file named
`gemini-api-key` next to the engine's database in its persistent app-data
dataset (normally `/var/lib/cadence/gemini-api-key` inside the container).
Restrict it to the engine's account with mode `0600`. Alternatively, set
`CADENCE_GEMINI_API_KEY_FILE` to a readable secret file in the container.
Background enrichment defaults to `gemini-3.8-flash` using the Batch API.
Remove a previous `CADENCE_GEMINI_MODEL` override to use this default. The
model must support inline batch requests and Google Search for web research.
Interactive requests retain their existing configuration.

Set `CADENCE_GEMINI_SEARCH` to `never` (default), `auto` or `always`.
Unknown values disable paid search. Restart after changing the setting.
Auto uses relevant Wikipedia soundtrack rows when available and enables Google
Search when no usable table is available. Always uses the Search tool for every
eligible batch request. With `never`, requests require usable Wikipedia evidence and queued web searches retire. Submitted jobs continue polling. Search can incur separate
charges. Qwen and SearXNG are optional. With neither installed, the Playback
Engine can still research albums using just the Gemini key and external
metadata enabled.

During idle time Cadence submits up to 50 requests when 25 are queued or
the oldest has waited 15 minutes. Polling is due every 10 minutes while idle.
Check `SELECT state,count(*) FROM enrichment_batches GROUP BY state` on an
idle engine. Interrupted submissions are looked up by display name. After
48 hours unresolved submissions are marked failed to avoid duplicate charges.
Individual failures stay available for review. Batch requests and replies are
stored locally in the engine database. Protect backups as library metadata.

### 2. Build and run the container

```bash
docker build --platform linux/amd64 -f deploy/truenas-dragonfish/Dockerfile -t cadence-core:0.1.0 .
```

Example `docker run` (read-only playback; replace `:ro` with `:rw` and add `-e CADENCE_MUSIC_READ_ONLY=false` if enabling Curate tag writes):

```bash
sudo docker run -d --name cadence-core --restart unless-stopped \
  --network host --user 568:568 \
  --cap-drop ALL --cap-add IPC_LOCK --ulimit memlock=-1:-1 \
  --security-opt no-new-privileges:true --memory=4g \
  -e CADENCE_ADVERTISED_IP=<TRUENAS_WIRED_LAN_IP> \
  -e CADENCE_LABEL="Music Room Core" \
  -v "/mnt/pool/cadence-core-data:/var/lib/cadence:rw" \
  -v "/mnt/pool/Music:/music:ro" \
  cadence-core:0.1.0 --dragonfish
```

Retrieve the generated `x-cadence-token` pairing secret for Cadence Desktop:

```bash
sudo docker exec cadence-core cat /var/lib/cadence/pairing-token
```

### 3. (Optional) Enable Runtime SMB Share Mounting in the UI
By default, the container runs rootless (`--user 568:568`) with `--cap-drop ALL --cap-add IPC_LOCK`. If you want to mount remote SMB/CIFS shares at runtime from **Engine Storage & Library Folders**, the image includes `cifs-utils` (`mount.cifs`), and you must start the container with `root` + `SYS_ADMIN` + `DAC_READ_SEARCH` (keeping `IPC_LOCK`):

```bash
sudo docker run -d --name cadence-core --restart unless-stopped \
  --network host --user 0:0 \
  --cap-add IPC_LOCK --cap-add SYS_ADMIN --cap-add DAC_READ_SEARCH \
  --security-opt apparmor=unconfined \
  --ulimit memlock=-1:-1 --memory=4g \
  -e CADENCE_ADVERTISED_IP=<TRUENAS_WIRED_LAN_IP> \
  -e CADENCE_LABEL="Music Room Core" \
  -v "/mnt/pool/cadence-core-data:/var/lib/cadence:rw" \
  -v "/mnt/pool/Music:/music:ro" \
  cadence-core:0.1.0 --dragonfish
```

## Pre-Upgrade Backup & Rollback

Create an atomic `VACUUM INTO` snapshot + identity/certificate backup before changing image tags:

```bash
cadence-headless --app-data-dir /var/lib/cadence --backup pre-0.2.0
```

If an upgrade introduces an incompatible schema or needs rollback:

1. Stop the pod (`replicas: 0` or scale down before restoring).
2. Restore the matching snapshot:
   ```bash
   cadence-headless --app-data-dir /var/lib/cadence --restore pre-0.2.0
   ```
3. Pin the matching image version (e.g. `0.1.0`) and start with `replicas: 1`.

## Overview

Legacy TrueNAS SCALE Dragonfish 24.04 (Kubernetes) deployment manifests, Docker build recipe, local Compose test harness, and ad-hoc LAN rebuild scripts for the headless `cadence-core` (`cadence-headless --dragonfish`) engine. For TrueNAS SCALE 24.10+/25.10+ and standard Linux hosts, use [`deploy/playback-engine/`](../playback-engine/README.md).

## Interface

- [`custom-app-24.04.yaml`](./custom-app-24.04.yaml): Kubernetes `apps/v1` `Deployment` (`replicas: 1`, `strategy.type: Recreate`, `hostNetwork: true`, UID/GID `568`, `readOnlyRootFilesystem: true`, `CAP_IPC_LOCK` only, `4Gi` limit, `/healthz` HTTPS probes on port `4040`, `hostPath` volumes for `/var/lib/cadence` and read-only `/music`, memory-backed 128 MiB `/tmp`).
- [`Dockerfile`](./Dockerfile): `linux/amd64`-pinned multi-stage build (`rust:1-bookworm` → `debian:bookworm-slim`) installing `cifs-utils`, `ca-certificates`, UID/GID `568` (`apps`), `USER 568:568`, `CADENCE_MUSIC_READ_ONLY=true`, and `/healthz` healthcheck via `--healthcheck`.
- [`docker-compose.yml`](./docker-compose.yml): Local Linux test harness mirroring Dragonfish 24.04 security invariants (`user: "568:568"`, `read_only: true`, `cap_add: [IPC_LOCK]`, `memlock: -1`, `mem_limit: 4g`, `noexec,nosuid` `/tmp`).
- [`install-local.sh`](./install-local.sh): On-host Bash script extracting a source tarball (default `~/cadence-core-src.tar`), building `deploy/playback-engine/Dockerfile` with BuildKit, recreating the Compose stack with `--pull never`, and polling `/healthz` / `--healthcheck` up to 20 seconds.
- [`deploy-truenas.local.ps1`](./deploy-truenas.local.ps1): Local Windows PowerShell helper that packages `src-tauri/` source files into `cadence-core-src.tar`, detects Windows Recommendation Engine TLS cert and ingest token (from `%LOCALAPPDATA%\CadenceRecommendation` or legacy `%USERPROFILE%\.cadence\voice-test`), uploads via `scp`, rebuilds remotely via SSH, writes `rec-sync.override.yml`, and recreates the Compose stack.

## Invariants

- Kubernetes `Deployment` must keep `replicas: 1` with `strategy.type: Recreate` because SQLite WAL state requires a single writer.
- Default manifests run unprivileged as UID/GID `568` with `read_only: true` on `/music` and `CADENCE_MUSIC_READ_ONLY=true`; Curate tag writes require read-write mount, `CADENCE_MUSIC_READ_ONLY=false`, and host ACLs.
- Fixed host-network ports: TCP `4040` (HTTPS control), TCP `18890` (UPnP media HTTP), UDP `1900` (SSDP); conflicts fail `/healthz` immediately.
- `CADENCE_ADVERTISED_IP` must be a wired LAN IPv4 address; pod, loopback, unspecified, link-local, and `100.64.0.0/10` addresses are rejected by the engine.

## Side Effects

- `install-local.sh` removes legacy `cadence-core` / `rendered-playback-engine-1` containers, replaces `$CADENCE_SRC_DIR`, runs `sudo docker build` and `sudo docker compose up -d --force-recreate --pull never`.
- `deploy-truenas.local.ps1` may invoke `recommendation/server.py --issue ingest`, creates temporary files in `$env:TEMP` and repo root (cleaned up in `finally`), connects via `scp`/`ssh` to a hardcoded workstation LAN host, installs `rec-server.pem` (`0644`), and writes `rec-sync.override.yml` (`0600`) in the TrueNAS Compose directory.
- `custom-app-24.04.yaml` mounts host paths directly into the pod (`DirectoryOrCreate` for app data).

## Verification

- Backend unit/integration suite: `cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite`
- Shell syntax check: `bash -n deploy/truenas-dragonfish/install-local.sh`
- Compose harness validation: `docker compose -f deploy/truenas-dragonfish/docker-compose.yml config`
- Full Linux disposable regression harness (from repo root): `docker build -f deploy/engine-regression/Dockerfile -t cadence-engine-regression:phase1 . && docker run --rm --network none --cap-add SYS_PTRACE cadence-engine-regression:phase1`
