# Self-Contained UPnP Renderer Calibration Installer Design

## 1. Purpose

Cadence's UPnP stream pacer reads per-renderer tuning from `renderer-profiles.json` at engine startup (`%LOCALAPPDATA%\CadenceEngine\renderer-profiles.json` on Windows, `/var/lib/cadence/renderer-profiles.json` on Linux/TrueNAS). Previously, creating a custom profile required manually finding IPs, ports, network interfaces, and renderer UDNs, installing Wireshark/TShark on the host, manually playing two 90s+ tracks, and hand-merging JSON where any syntax error silently fell back to defaults.

This design introduces a **self-contained, guided step-by-step calibration utility** modeled on `deploy/playback-engine/install.sh` that leaves nothing to chance on TrueNAS SCALE 25.10+ and Linux Docker Compose hosts.

## 2. Architecture & Design Decisions

1. **One config per renderer:** `renderer-profiles.json` keeps a single `pacer_config` per renderer (matched by exact normalized UDN first, then keywords, then `default_profile`). Multipliers scale automatically with each track's real-time byte rate.
2. **Committed deterministic track generator (`gen_test_tracks.py`):** Rather than committing a ~340 MB DSD256 binary to Git, we commit a stdlib-only Python generator that synthesizes two deterministic `-40 dBFS` quiet-tone files (`calibration-redbook-44k1-16.wav` ~21 MB and `calibration-dsd256.dsf` ~340 MB) verified against `checksums.txt`.
3. **TShark as ground truth, engine telemetry as cross-check:** `player.upnp_delivery` provides sender-side stalls, multiplier, RTT, and retransmitted bytes, but cannot observe receiver RWIN trajectories or TCP Zero-Window frames. Passive TShark capture (run in a throwaway Docker container with `--net=host --cap-add=NET_RAW` on TrueNAS so no host packages are installed) remains the primary measurement source, cross-checked against `player.upnp_delivery`.
4. **Link-aware profile generation (`--link wifi|wired`):**
   - `wifi` (default): Uses adaptive overfeed (`1.08×–1.12×`, `soft_ceiling_floor: 1.01`, `lock_cruise_on_fill_or_backoff: false`) so the pacer can refill the renderer buffer after transient Wi-Fi stalls (avoiding the `try5` hard-locked `1.000×` stutter regression).
   - `wired`: Uses conservative `1.000×` cruise lock (`lock_cruise_on_fill_or_backoff: true`, `retrans_only_backoff: true`, `relative_wnd_dip_pct: 92`) for deterministic wired Ethernet links.
5. **Library initialized beforehand:** Users initialize their music library before running calibration. The wizard verifies `folders.list` is non-empty, writes generated tracks into `<music_mount>/cadence-calibration/`, triggers `folders.scan`, and locates both tracks via `catalog.page`.
6. **Atomic merge & rollback:** Never overwrites `renderer-profiles.json` without first creating a timestamped backup (`renderer-profiles.json.bak-<UTC>`), merges by UDN preserving other profiles, validates JSON before and after, and prints the exact one-line rollback command.

## 3. Guided Step-by-Step Workflow (`calibrate-renderer.sh` → `calibrate_wizard.py`)

| Step | Action | Safety / Verification |
|---|---|---|
| 1. Preflight | Detect TrueNAS (`midclt`) vs Linux Docker, locate install dir & `/var/lib/cadence` volume, verify `/healthz`, check `session.snapshot` is `idle`, verify library has at least one configured folder. | Aborts if playback is active or library is uninitialized. |
| 2. Renderer Discovery | Call `outputs.scan` / `outputs.list` and run SSDP discovery to map UDN ↔ IPv4. Present numbered picker. Auto-detect sender IPv4 and NIC via `ip route get <renderer_ip>`. | Eliminates manual UDN, IP, port, and interface lookups. |
| 3. Link Selection | Ask Wi-Fi (adaptive) vs Wired Ethernet (cruise-lock). | Prevents Wi-Fi stutter from hard-locked `1.000×`. |
| 4. Test Tracks | Generate 120s quiet-tone WAV + DSD256 into `<music_mount>/cadence-calibration/` at low priority (`os.nice(10)`), verify SHA-256 against `checksums.txt`, trigger `folders.scan`, wait for completion, resolve track IDs via `catalog.page`. | Guarantees exact format/bitrate and valid DSF header. |
| 5. Capture & Playback | Arm `output.select` + `player.upnp_pacer(enabled=True)`. Start TShark container (capped CPU/memory, pcap in tmpfs/tempdir with cleanup trap). Drive `queue.replace` + `playback.control(play)` for DSD256, stop, wait 30s cooldown; repeat for Redbook WAV. Cross-check with `player.upnp_delivery`. | Starts capture before play; enforces 30s cooldown; deletes raw audio captures on exit/interrupt. |
| 6. Analyze & Merge | Compute candidate profile, back up existing `renderer-profiles.json`, merge entry by UDN atomically, validate JSON. | Preserves existing profiles; prevents silent fallback. |
| 7. Apply & Rollback | Prompt to restart engine when idle (`midclt` / `docker compose`), offer to remove `cadence-calibration/`, print exact rollback command. | Clean rollback path; zero playback-time disk I/O. |

## 4. [AUDIOPHILE IMPACT ASSESSMENT]

- **Disk I/O Impact during active/paused playback:** **None during normal listening.** Track generation (~360 MB sequential write) runs only during an explicit, user-initiated calibration session after verifying `session.snapshot` reports `idle`. Temporary pcap files are written to `/tmp` (tmpfs on TrueNAS/Linux) and removed via exit/signal traps. `renderer-profiles.json` continues to be read once at engine startup.
- **Network/NIC Burst Impact:** **Passive capture only.** TShark captures passively without injecting packets. Test playback uses the standard paced UPnP stream during the user-initiated session.
- **Thread/CPU Scheduling Impact:** **Isolated.** Track generation runs with `os.nice(10)`. TShark runs in a separate, resource-capped container (`--cpus=1 --memory=256m`) only during calibration and is removed immediately after each capture. No changes are made to `cadence-paced-stream`, MMCSS, or CPU affinity.
- **Memory Allocation Impact:** **None on the engine.** No changes to `VirtualLock`, `stream_tuning.rs`, or the streaming hot loop.

## 5. Validation Tier

- **Tier 1 (automated, runs locally):** Python unit tests for `gen_test_tracks.py` (DSF/WAV headers, determinism, checksum, non-overwrite), `calibrate.py` (`wifi` vs `wired` profiles, atomic `--merge-into`, duplicate UDN guard, backup creation), and `calibrate_wizard.py` (mocked engine API client, SSDP/route parsing, dry-run workflow, volume merge/rollback).
- **Tier 3 (hardware-dependent, reported as unverified until run on hardware):** Live TShark container capture on TrueNAS SCALE 25.10+ with physical UPnP renderer (e.g., HiFi ROSE RS130) across Redbook WAV and DSD256 playback and track transitions.
