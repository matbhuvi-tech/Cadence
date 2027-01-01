# deploy

## Overview

Deployment recipes, container images, native package definitions, and guided installers for running Cadence's headless Playback Engine and supporting services across Linux, TrueNAS SCALE, and Windows targets.

## Subdirectories & Boundaries

- [`playback-engine`](./playback-engine/README.md): Primary Docker Compose (Standard SMB and Hardened Read-Only), multi-stage `Dockerfile`, checksum-verified `install.sh` / `install.py` wizard, `backup.py` export/restore/migration helper, reference `systemd` unit, and native Linux `.deb`/`.rpm` packaging (`playback-engine/nfpm`).
- [`truenas-dragonfish`](./truenas-dragonfish/README.md): Legacy TrueNAS SCALE Dragonfish 24.04 Kubernetes custom-app manifest, `linux/amd64` `Dockerfile`, local Compose test harness, and ad-hoc on-host rebuild scripts.

Other platform/auxiliary directories under `deploy/` (outside the documented blueprint set) house Windows packaging scripts, engine regression harnesses, recommendation engine deployment assets, and support webhook recipes.
