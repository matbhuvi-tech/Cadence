# Custom UPnP Pacer Profiles (`renderer-profiles.json`)

Most users never need to edit `renderer-profiles.json` — Cadence ships with safe defaults and a pre-tuned HiFi ROSE RS130 profile. Create a custom profile only if your UPnP renderer has an unusually small buffer or exhibits stutters on high-bitrate PCM/DSD.

## Where the File Lives

| Platform | Path |
|---|---|
| **Windows (Desktop & Engine)** | `%LOCALAPPDATA%\CadenceEngine\renderer-profiles.json` |
| **Linux / TrueNAS SCALE** | `/var/lib/cadence/renderer-profiles.json` (native Linux host path, or inside the `cadence_data` Docker volume) |

The engine reads recommendation templates from `renderer-profiles.json` **once at startup**. The active renderer configuration can be edited in Settings → Playback Engine and is stored in the engine's local `cadence.db`, scoped to that renderer. Saved values override the JSON profile after the next engine restart. Saving does not change an active stream or the pacing algorithm.

The settings editor keeps one saved configuration per renderer. Ethernet and Wi-Fi buttons load link-specific templates into the form; only **Save** changes the stored renderer configuration. The initial fill multiplier is fixed at `1.18`.

## Recommended Way: Guided Calibration Script (TrueNAS / Linux Docker / Native Linux)

Before starting:
1. Initialize your music library in Cadence (add your music folder and complete an initial scan).
2. Stop playback and wait 30 seconds so the engine is idle.
3. On native Linux (`systemd`, without Docker), ensure `tshark` is installed (`sudo apt install tshark` or `sudo dnf install wireshark-cli`).

Then run:

```sh
sh tools/renderer-calibration/calibrate-renderer.sh
```

The wizard auto-detects TrueNAS SCALE, Linux Docker, or native Linux (`systemd`) and walks through 7 verified steps:
1. Preflight check (engine running, idle, library initialized).
2. Renderer discovery (numbered picker; UDN, IP, and network interface are detected automatically).
3. Link type (wired `1.000x` cruise lock recommended and selected by default; Wi-Fi adaptive overfeed remains available).
4. Generates deterministic 120s quiet-tone Redbook WAV + DSD256 tracks (`gen_test_tracks.py`), verifies SHA-256 checksums, and scans them into the library.
5. Runs passive TShark capture (using local `tshark` on native Linux, or local `tshark` / throwaway Docker container on Docker hosts) while driving test playback via the engine API, then cross-checks against `player.upnp_delivery`.
6. Backs up your existing `renderer-profiles.json` and merges the measured link recommendation atomically without replacing the renderer's active configuration.
7. Optionally restarts the engine, cleans up the test tracks, and prints the exact rollback command.

## Profile Schema & Resolution Order

Cadence keeps one saved configuration per renderer. `pacer_config` remains the JSON fallback for deployments without a saved database value. Optional `recommendations.wired` and `recommendations.wifi` entries are templates for the settings editor; calibration updates only the measured link's recommendation and never replaces `pacer_config` or a saved database value. Multipliers (`1.08`, `1.12`, `1.0`) scale automatically with each track's real-time byte rate (Redbook, 192 kHz PCM, DSD256).

Resolution order for a connected renderer:
1. **Exact normalized `matcher.udn`** (highest precedence; `uuid:` prefix and case are ignored).
2. **First matching keyword profile** (`all_keywords` if non-empty, else `any_keywords`, matched case-insensitively against friendly name, model, and manufacturer).
3. **`default_profile`** (`generic` fallback).

Every field inside `pacer_config` is optional and inherits the engine default if omitted.

### Example: Wi-Fi Renderer (Adaptive Overfeed)

```json
{
  "schema_version": 1,
  "default_profile": {},
  "profiles": [
    {
      "id": "my-streamer-wifi",
      "description": "Adaptive overfeed for Wi-Fi resilience",
      "learned_from_stress_test": false,
      "matcher": { "udn": "uuid:xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx" },
      "pacer_config": {
        "initial_lead_target_ms": 1200,
        "initial_fill_multiplier": 1.18,
        "initial_fill_lead_ms": 1000,
        "initial_overfeed_multiplier": 1.08,
        "min_steady_multiplier": 1.0,
        "max_overfeed_multiplier": 1.12,
        "soft_ceiling_floor": 1.01,
        "lock_cruise_on_fill_or_backoff": false,
        "retrans_only_backoff": false
      }
    }
  ]
}
```

### Example: Wired Ethernet Renderer (Deterministic `1.000x` Cruise Lock)

```json
{
  "schema_version": 1,
  "default_profile": {},
  "profiles": [
    {
      "id": "my-streamer-wired",
      "description": "1.000x cruise lock with TLP/RWIN dip safety nets",
      "learned_from_stress_test": false,
      "matcher": { "udn": "uuid:xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx" },
      "pacer_config": {
        "initial_lead_target_ms": 1200,
        "initial_fill_lead_ms": 1200,
        "initial_overfeed_multiplier": 1.0,
        "min_steady_multiplier": 1.0,
        "max_overfeed_multiplier": 1.0,
        "soft_ceiling_floor": 1.0,
        "lock_cruise_on_fill_or_backoff": true,
        "retrans_only_backoff": true,
        "relative_wnd_dip_pct": 92
      }
    }
  ]
}
```

## Key Tuning Fields

| Field | Default | Meaning |
|---|---|---|
| `initial_lead_target_ms` | `1200` | Target playback cushion used to size the initial lead before steady pacing. |
| `initial_fill_lead_ms` | `1000` | Lead amount used specifically during the initial buffer fill phase. |
| `initial_fill_multiplier` | `1.18` | Initial burst rate multiplier while filling the cushion. |
| `initial_overfeed_multiplier` / `max_overfeed_multiplier` | `1.08` / `1.12` | Steady-state refill range. Keep `>= 1.08` on Wi-Fi so the buffer refills after wireless stalls. |
| `lock_cruise_on_fill_or_backoff` | `false` | When `true`, locks to `1.000x` cruise after initial fill or backoff (wired links only). |
| `retrans_only_backoff` | `false` | Triggers backoff on any TCP retransmission increment. |
| `relative_wnd_dip_pct` | `null` | Optional `1`–`99` % of open RWIN below which steady-state backs off (`92` on RS130 wired). |

## Troubleshooting & Rollback

- **Invalid JSON:** If `renderer-profiles.json` fails to parse, the engine falls back to built-in defaults so playback is never blocked. Always validate JSON (or use `--merge-into` / `calibrate-renderer.sh`).
- **Rollback:** Restore the `.bak-<timestamp>` file created by the wizard or `--merge-into` and restart the engine while idle.
