# nfpm

## Overview

Native Linux `.deb` and `.rpm` packaging recipe for the headless Cadence Playback Engine (`cadence-playback-engine`), built with [nFPM](https://nfpm.goreleaser.com/). Installs the `cadence-headless` binary, its `systemd` unit, config template, and lifecycle maintainer scripts targeting Debian 12+ (`glibc >= 2.36`).

## Interface

- [`nfpm.yaml`](./nfpm.yaml): Package manifest parameterized by `${CADENCE_ARCH}`, `${CADENCE_SEMVER}`, and `${CADENCE_BINARY}`. Maps:
  - `/usr/bin/cadence-headless` (`0755`)
  - `/usr/lib/systemd/system/cadence-playback-engine.service` (`0644`)
  - `/etc/cadence/` (`0750`, `root:cadence`)
  - `/etc/cadence/playback-engine.env` (`0640`, `root:cadence`, `config|noreplace` from `../playback-engine.env.example`)
  - `/var/lib/cadence/` (`0700`, `cadence:cadence`)
  - Package dependencies: Debian (`libc6 >= 2.36`, `libgcc-s1`, `passwd`, `systemd`, `ca-certificates`); RPM (`glibc >= 2.36`, `libgcc`, `shadow-utils`, `systemd`, `ca-certificates`).
- [`cadence-playback-engine.service`](./cadence-playback-engine.service): `systemd` unit running `/usr/bin/cadence-headless --dragonfish` as `cadence:cadence` with `EnvironmentFile=/etc/cadence/playback-engine.env`, `LimitMEMLOCK=infinity`, `CAP_IPC_LOCK`, `NoNewPrivileges=yes`, `MemoryMax=4G`, `ProtectSystem=strict`, `ProtectHome=yes`, `PrivateTmp=yes`, and `ReadWritePaths=/var/lib/cadence`.
- [`preinstall.sh`](./preinstall.sh): Creates the system `cadence` group and user (preferring GID/UID `568` when unoccupied) with home `/var/lib/cadence` and `nologin` shell.
- [`postinstall.sh`](./postinstall.sh): Enforces ownership/modes on `/var/lib/cadence` and `/etc/cadence/playback-engine.env`, runs `systemctl daemon-reload`, restarts the service if already active, and prints next-step instructions.
- [`preremove.sh`](./preremove.sh): On full removal (skipped during package upgrades/deconfigure), stops and disables `cadence-playback-engine` while preserving `/etc/cadence/playback-engine.env` and `/var/lib/cadence`.

## Invariants

- `/etc/cadence/playback-engine.env` uses `type: "config|noreplace"` so package upgrades never overwrite operator configuration.
- `postinstall.sh` checks `! -L` before running `chown`/`chmod` on `/var/lib/cadence` and `/etc/cadence/playback-engine.env` to avoid following symlinks.
- `preremove.sh` exits `0` immediately on upgrade actions (`[1-9]*`, `upgrade`, `failed-upgrade`, `deconfigure`) so upgrades do not disable the service.
- Native packages require `glibc >= 2.36` (built on Debian 12 Bookworm) and grant only `CAP_IPC_LOCK` for locked-memory playback (no `SYS_ADMIN` / runtime SMB mount).

## Side Effects

- Creates system user/group `cadence` (UID/GID `568` if free).
- Creates `/etc/cadence` and `/var/lib/cadence` and writes `/usr/bin/cadence-headless`, `/usr/lib/systemd/system/cadence-playback-engine.service`, and `/etc/cadence/playback-engine.env`.
- Reloads `systemd` daemon and restarts/stops/disables `cadence-playback-engine` when `systemd` is active at `/run/systemd/system`.
- Leaves `/etc/cadence/playback-engine.env` and `/var/lib/cadence` intact on uninstall.

## Verification

- Shell syntax check on maintainer scripts: `sh -n deploy/playback-engine/nfpm/preinstall.sh deploy/playback-engine/nfpm/postinstall.sh deploy/playback-engine/nfpm/preremove.sh`
- Packaging/backend baseline: `cargo test --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features bundled-sqlite`
- Package generation is exercised in [`.github/workflows/release.yml`](../../../.github/workflows/release.yml) with `nfpm pkg`.
