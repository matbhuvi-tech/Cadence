# Renderer Pacer Calibration Utilities

Cadence reads per-link recommendations from `renderer-profiles.json` once at engine startup. Calibration updates only the measured link's recommendation. The engine's saved renderer settings in `cadence.db` take precedence and are not changed by calibration. Both the Linux/TrueNAS Playback Engine (`/var/lib/cadence/renderer-profiles.json`) and Windows Desktop Engine (`%LOCALAPPDATA%\CadenceEngine\renderer-profiles.json`) consume this registry.

This directory provides three stdlib-only tools:

1. **`calibrate-renderer.sh` + `calibrate_wizard.py` (Recommended for TrueNAS SCALE 25.10+, Linux Docker, & Native Linux systemd):** Guided calibration workflow that auto-detects your deployment (TrueNAS SCALE, Linux Docker, or native Linux `systemd`), auto-discovers your renderer, places test tracks in an online configured library, waits for the targeted scan to finish, runs passive TShark capture (local `tshark` on native Linux, or local `tshark` / throwaway Docker container on Docker hosts), drives test playback over `/v1/core`, cross-checks engine telemetry, backs up and merges `renderer-profiles.json` atomically, and provides an interactive rollback command. On Docker hosts it prefers a writable `/music` bind mount and falls back to staging/streaming into a writable SMB root; on native Linux it writes directly into a writable configured library root and verifies readability as the `cadence` service user.
2. **`gen_test_tracks.py` + `checksums.txt`:** Generates two deterministic 120-second `-40 dBFS` quiet-tone files (`calibration-redbook-44k1-16.wav` and `calibration-dsd256.dsf`) with exact, header-verified formats.
3. **`calibrate.py` (Standalone / Windows CLI):** Manual two-capture TShark CLI with `--link wifi|wired` and `--merge-into <renderer-profiles.json>`.

## Guided Calibration (TrueNAS SCALE / Linux Docker / Native Linux)

Prerequisites:
- Cadence Playback Engine is installed and running (`install.sh` for Docker/TrueNAS, or `cadence-playback-engine.service` on native Linux `.deb`/`.rpm`/`.tar.gz`).
- On **Native Linux (without Docker)**, install `tshark` (`sudo apt install tshark` on Debian/Ubuntu, or `sudo dnf install wireshark-cli` on Fedora/RHEL).
- Your music library is initialized (at least one folder configured and scanned).
- Playback is **idle** (stopped for at least 30 seconds).

Run on the NAS / Linux host:

```sh
sh tools/renderer-calibration/calibrate-renderer.sh
```

On native Linux `systemd` installs, `calibrate-renderer.sh` requests `sudo` once to read `/var/lib/cadence`, run `tshark` capture, preserve `cadence` ownership on `renderer-profiles.json` and `/var/lib/cadence/backups/`, and restart `cadence-playback-engine`.

Useful flags:
- `--dry-run` — run preflight, renderer discovery, and route detection without writing tracks or changing `renderer-profiles.json`.
- `--mode auto|native|docker` — override deployment auto-detection (default `auto`).
- `--data-dir <path>` — native Linux engine data directory (default: `CADENCE_APP_DATA_DIR` from `/etc/cadence/playback-engine.env`, or `/var/lib/cadence`).
- `--service-name <unit>` — native Linux `systemd` service name (default `cadence-playback-engine`).
- `--seconds 90` — capture duration per track (`45`–`600`, default `90`).
- `--replace-existing` — update an existing profile for the same renderer UDN.
- `--keep-tracks` — keep the generated `cadence-calibration/` tracks after completion.
- `--rollback` — list saved profile backups, validate the selected JSON, then atomically restore it (to `/var/lib/cadence/renderer-profiles.json` on native Linux or through the running engine container on Docker/TrueNAS). The engine must be idle; the current registry is saved as a safety backup before restore, and restart is optional.

Restore a previous profile on the NAS / Linux host:

```sh
sh tools/renderer-calibration/calibrate-renderer.sh --rollback
```

The newest backup is selected by default. Choose another listed backup at the prompt when needed. A dry run also shows the backup directory and timestamped filename pattern used by a real calibration.

For SMB-only library mounts, the dry run reports the selected configured library root and the expected SMB writes and checksum reads (about 720 MB total). Calibration requires idle playback; cleanup removes only track files created by that run and leaves matching files that predated it untouched.

## Manual CLI Calibration (`calibrate.py`)

For Windows or manual capture hosts (requires Wireshark/TShark and Python 3.9+):

```text
python tools/renderer-calibration/calibrate.py \
  --interface 1 \
  --sender 192.168.1.50 \
  --renderer 192.168.1.106 \
  --udn uuid:renderer-id \
  --link wired \
  --output candidate.json \
  --merge-into "%LOCALAPPDATA%\CadenceEngine\renderer-profiles.json"
```

- Wired Ethernet is the recommended default (`1.000x` cruise lock with TLP/RWIN dip safety nets).
- Use `--link wifi` for wireless renderers (adaptive `1.08x`–`1.12x` overfeed so the buffer recovers after transient Wi-Fi stalls).
- `--merge-into` creates a timestamped `.bak-<UTC>` backup before writing atomically and refuses to overwrite an existing UDN entry unless `--replace-existing` is passed.

## Verification

```text
python -m unittest discover -s tools/renderer-calibration -p "test_*.py"
```

Automated tests cover DSF/WAV header correctness, determinism, checksum verification, TShark row parsing, `wifi` vs `wired` profile generation, atomic merge/backup/duplicate-UDN protection, and wizard helper/API logic. Live TShark capture and physical renderer acceptance remain separate hardware validation steps.

## Overview

Stdlib-only UPnP renderer pacer calibration toolkit for generating deterministic quiet-tone test tracks, capturing sender-to-renderer TCP pacing with TShark, computing `wired` or `wifi` pacing recommendations, and atomically merging/backing up `renderer-profiles.json` on TrueNAS SCALE, Linux Docker, native Linux `systemd`, and Windows hosts.

## Interface

- [`calibrate-renderer.sh`](./calibrate-renderer.sh): POSIX launcher that checks for `python3`, elevates once via `sudo` on TrueNAS (`midclt`) or active native Linux `systemd` installs (unless `-h`/`--help`), and executes `calibrate_wizard.py`.
- [`calibrate_wizard.py`](./calibrate_wizard.py): End-to-end guided CLI orchestrator supporting `--mode auto|native|docker`, `--install-dir`, `--data-dir`, `--service-name`, `--control-port`, `--media-port`, `--seconds` (`45`–`600`, default `90`), `--tshark-image` (default `nicolaka/netshoot:latest`), `--replace-existing`, `--keep-tracks`, `--http`, `--dry-run`, and `--rollback`.
- [`calibrate.py`](./calibrate.py): Standalone CLI and library exporting `analyze`, `combine_media_streams`, `normalize_udn`, `make_profile`, `merge_profile_into_registry`, `extract_rows`, and `capture`.
- [`gen_test_tracks.py`](./gen_test_tracks.py) + [`checksums.txt`](./checksums.txt): CLI (`--out-dir`, `--seconds`, `--checksums`, `--verify-only`) generating header-verified deterministic `-40 dBFS` `calibration-redbook-44k1-16.wav` (44.1 kHz / 16-bit stereo PCM) and `calibration-dsd256.dsf` (DSD256 / 11.2896 MHz stereo, 4096-byte LSB-first blocks).

## Invariants

- Calibration requires idle playback (stopped for at least 30 s; `COOLDOWN_SECONDS = 32`); cleanup removes only track files created by that run.
- `make_profile` produces `1.000x` cruise-locked parameters for `wired` and adaptive `1.08x`–`1.12x` overfeed for `wifi`, rejecting missing UDNs or invalid link types.
- `merge_profile_into_registry` writes a timestamped `.bak-<UTC>` backup before committing, validates serialized JSON before atomic `os.replace`, updates only the measured link's recommendation (leaving saved `cadence.db` settings untouched), and refuses to overwrite an existing UDN unless `--replace-existing` is passed.
- `gen_test_tracks.py` refuses to overwrite existing files whose SHA-256 differs from `checksums.txt` and validates WAV/DSF headers and exact byte lengths before moving `.part` files into place.
- `analyze` rejects captures with insufficient duration, zero unique payload, or observed rates outside `0.8x`–`1.5x` of the target track bitrate.

## Side Effects

- `calibrate_wizard.py` writes ~340 MB of calibration tracks into a writable configured library root (or stages via SMB), triggers a library scan and test playback over `/v1/core`, runs `tshark` (local or throwaway Docker container), backs up and atomically replaces `renderer-profiles.json`, and can restart `cadence-playback-engine` when idle.
- `gen_test_tracks.py` lowers process priority (`os.nice(10)`) and performs sequential writes to `--out-dir`.
- `--dry-run` performs preflight and discovery without writing tracks or modifying `renderer-profiles.json`.

## Verification

- Unit tests: `python -m unittest discover -s tools/renderer-calibration -p "test_*.py"`
- Syntax check: `sh -n tools/renderer-calibration/calibrate-renderer.sh`
- Live calibration dry run: `sh tools/renderer-calibration/calibrate-renderer.sh --dry-run`
