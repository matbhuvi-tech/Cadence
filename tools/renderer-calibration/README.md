# Renderer Pacer Calibration Utilities

Cadence's UPnP stream pacer reads per-renderer tuning from `renderer-profiles.json` once at engine startup (zero disk I/O during playback). Both the Linux/TrueNAS Playback Engine (`/var/lib/cadence/renderer-profiles.json`) and Windows Desktop Engine (`%LOCALAPPDATA%\CadenceEngine\renderer-profiles.json`) consume this registry.

This directory provides three stdlib-only tools:

1. **`calibrate-renderer.sh` + `calibrate_wizard.py` (Recommended for TrueNAS SCALE 25.10+ & Linux Docker):** Guided, step-by-step calibration workflow that auto-discovers your renderer, generates deterministic quiet-tone test tracks, runs passive TShark capture inside a throwaway Docker container, drives test playback over `/v1/core`, cross-checks engine telemetry, backs up and merges `renderer-profiles.json` atomically, and prints a one-line rollback command.
2. **`gen_test_tracks.py` + `checksums.txt`:** Generates two deterministic 120-second `-40 dBFS` quiet-tone files (`calibration-redbook-44k1-16.wav` and `calibration-dsd256.dsf`) with exact, header-verified formats.
3. **`calibrate.py` (Standalone / Windows CLI):** Manual two-capture TShark CLI with `--link wifi|wired` and `--merge-into <renderer-profiles.json>`.

## Guided Calibration (TrueNAS SCALE / Linux Docker)

Prerequisites:
- Cadence Playback Engine is installed and running (`install.sh`).
- Your music library is initialized (at least one folder configured and scanned).
- Playback is **idle** (stopped for at least 30 seconds).

Run on the NAS / Linux host:

```sh
sh tools/renderer-calibration/calibrate-renderer.sh
```

Useful flags:
- `--dry-run` — run preflight, renderer discovery, and route detection without writing tracks or changing `renderer-profiles.json`.
- `--seconds 90` — capture duration per track (`45`–`600`, default `90`).
- `--replace-existing` — update an existing profile for the same renderer UDN.
- `--keep-tracks` — keep the generated `cadence-calibration/` tracks after completion.

## Manual CLI Calibration (`calibrate.py`)

For Windows or manual capture hosts (requires Wireshark/TShark and Python 3.9+):

```text
python tools/renderer-calibration/calibrate.py \
  --interface 1 \
  --sender 192.168.1.6 \
  --renderer 192.168.1.106 \
  --udn uuid:renderer-id \
  --link wifi \
  --output candidate.json \
  --merge-into "%LOCALAPPDATA%\CadenceEngine\renderer-profiles.json"
```

- Use `--link wifi` (default) for wireless renderers (adaptive `1.08x`–`1.12x` overfeed so the buffer recovers after transient Wi-Fi stalls).
- Use `--link wired` for wired Ethernet renderers (`1.000x` cruise lock with TLP/RWIN dip safety nets).
- `--merge-into` creates a timestamped `.bak-<UTC>` backup before writing atomically and refuses to overwrite an existing UDN entry unless `--replace-existing` is passed.

## Verification

```text
python -m unittest discover -s tools/renderer-calibration -p "test_*.py"
```

Automated tests cover DSF/WAV header correctness, determinism, checksum verification, TShark row parsing, `wifi` vs `wired` profile generation, atomic merge/backup/duplicate-UDN protection, and wizard helper/API logic. Live TShark capture and physical renderer acceptance remain separate hardware validation steps.
