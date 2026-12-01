#!/usr/bin/env python3
"""On-demand UPnP TCP capture and conservative renderer-profile candidate generator."""
import argparse
import csv
from datetime import datetime, timezone
import ipaddress
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def analyze(rows, bitrate, minimum_seconds):
    if not rows or not math.isfinite(bitrate) or bitrate <= 0:
        raise ValueError("capture has no sender payload or an invalid bitrate")
    rows = sorted(rows, key=lambda row: row["time"])
    origin = rows[0]["time"]
    if rows[-1]["time"] - origin < minimum_seconds:
        raise ValueError("capture has insufficient continuous observation time")
    total = 0
    max_lead = 0.0
    first_event = None
    retransmissions = zero_windows = 0
    for row in rows:
        elapsed = row["time"] - origin
        if row["retransmission"]:
            retransmissions += 1
        else:
            total += row["length"]
        if row["zero_window"]:
            zero_windows += 1
        if first_event is None and (row["retransmission"] or row["zero_window"]):
            first_event = elapsed
        if first_event is None:
            max_lead = max(max_lead, 1000 * (total / bitrate - elapsed))
    if total <= 0:
        raise ValueError("capture has no unique sender payload")
    observed_rate = total / (rows[-1]["time"] - origin)
    if not 0.8 * bitrate <= observed_rate <= 1.5 * bitrate:
        raise ValueError("capture rate is inconsistent with the selected test format")
    return {"duration_seconds": round(rows[-1]["time"] - origin, 3),
            "unique_payload_bytes": total, "max_lead_ms": round(max_lead),
            "first_flow_event_seconds": first_event, "retransmissions": retransmissions,
            "zero_windows": zero_windows}


def combine_media_streams(flows):
    """Combine payload and flow-control observations from matching media TCP sessions."""
    active = [rows for rows in flows.values() if any(row["length"] > 0 for row in rows)]
    if not active:
        raise ValueError("capture has no sender payload for the selected renderer and media port")

    combined = []
    for rows in active:
        rows.sort(key=lambda row: row["time"])
        start = next(row["time"] for row in rows if row["length"] > 0)
        combined.extend(row for row in rows if row["time"] >= start)
    return sorted(combined, key=lambda row: row["time"])


def normalize_udn(udn):
    raw = (udn or "").strip()
    if raw.lower().startswith("uuid:"):
        raw = raw[5:]
    return raw.strip().lower()


def make_profile(udn, dsd, pcm, link="wired", profile_id=None, description=None):
    if not udn or not udn.strip() or len(udn) > 512:
        raise ValueError("a renderer UDN is required")
    if link not in ("wifi", "wired"):
        raise ValueError("link must be 'wifi' or 'wired'")
    lead = min(1200, max(0, min(dsd["max_lead_ms"], pcm["max_lead_ms"]) // 2))
    if link == "wifi":
        # Adaptive overfeed (1.08x-1.12x) so the renderer buffer can refill after transient Wi-Fi stalls.
        config = {
            "initial_lead_target_ms": max(lead, 600) if lead > 0 else 1200,
            "initial_fill_multiplier": 1.18,
            "initial_fill_lead_ms": max(lead, 600) if lead > 0 else 1000,
            "initial_overfeed_multiplier": 1.08,
            "min_steady_multiplier": 1.0,
            "drain_multiplier": 0.995,
            "max_overfeed_multiplier": 1.12,
            "soft_ceiling_floor": 1.01,
            "lock_cruise_on_fill_or_backoff": False,
            "retrans_only_backoff": False,
            "disable_sleep_for_tests": False,
        }
        default_desc = "Calibrated Wi-Fi candidate (adaptive 1.08x-1.12x overfeed); validate on this renderer"
    else:
        # Deterministic wired Ethernet profile: fill cushion then lock 1.000x cruise with TLP/RWIN safety nets.
        config = {
            "initial_lead_target_ms": lead,
            "initial_fill_lead_ms": lead,
            "initial_overfeed_multiplier": 1.0,
            "min_steady_multiplier": 1.0,
            "max_overfeed_multiplier": 1.0,
            "soft_ceiling_floor": 1.0,
            "lock_cruise_on_fill_or_backoff": True,
            "retrans_only_backoff": True,
            "relative_wnd_dip_pct": 92,
            "disable_sleep_for_tests": False,
        }
        default_desc = "Calibrated wired candidate (1.000x cruise lock); validate on this renderer before use"
    entry_id = (profile_id or f"calibrated-{link}").strip()
    return {
        "schema_version": 1,
        "default_profile": {},
        "profiles": [{
            "id": entry_id,
            "description": description or default_desc,
            "learned_from_stress_test": False,
            "matcher": {"udn": udn.strip(), "all_keywords": [], "any_keywords": []},
            "pacer_config": config,
            "recommendations": {link: config},
            "recommendation_evidence": {link: {"dsd256": dsd, "redbook": pcm}},
        }],
        "calibration_evidence": {"link": link, "dsd256": dsd, "redbook": pcm},
    }


def merge_profile_into_registry(registry_path, candidate_registry, replace_existing=False):
    """Atomically merge candidate profile(s) into renderer-profiles.json with a timestamped backup.

    Returns (backup_path_or_None, action) where action is 'added' or 'replaced'.
    """
    registry_path = Path(registry_path)
    candidates = candidate_registry.get("profiles") or []
    if len(candidates) != 1:
        raise ValueError("candidate registry must contain exactly one profile")
    entry = candidates[0]
    target_udn = normalize_udn((entry.get("matcher") or {}).get("udn", ""))
    if not target_udn:
        raise ValueError("candidate profile must have a non-empty matcher.udn")

    backup_path = None
    if registry_path.exists():
        raw = registry_path.read_text(encoding="utf-8")
        try:
            existing = json.loads(raw)
        except json.JSONDecodeError as exc:
            raise ValueError(f"existing registry is invalid JSON: {exc}") from exc
        if not isinstance(existing, dict) or not isinstance(existing.get("profiles", []), list):
            raise ValueError("existing registry must be a JSON object with a 'profiles' list")
        stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        backup_path = registry_path.with_name(f"{registry_path.name}.bak-{stamp}")
        shutil.copy2(registry_path, backup_path)
    else:
        existing = {"schema_version": 1, "default_profile": {}, "profiles": []}

    profiles = list(existing.get("profiles") or [])
    match_idx = None
    for idx, prof in enumerate(profiles):
        prof_udn = normalize_udn(((prof or {}).get("matcher") or {}).get("udn", ""))
        if prof_udn and prof_udn == target_udn:
            match_idx = idx
            break

    link = (candidate_registry.get("calibration_evidence") or {}).get("link")
    if link not in ("wired", "wifi"):
        link = next(iter(entry.get("recommendations") or {}), None)
    if link not in ("wired", "wifi"):
        raise ValueError("candidate registry must identify a wired or wifi recommendation")
    recommendation = (entry.get("recommendations") or {}).get(link) or entry.get("pacer_config")

    if match_idx is not None:
        if not replace_existing:
            raise ValueError(
                f"a profile for UDN '{entry['matcher']['udn']}' already exists; pass --replace-existing to update it"
            )
        updated = dict(profiles[match_idx])
        updated["id"] = entry.get("id", updated.get("id", "custom"))
        updated["description"] = entry.get("description", updated.get("description", ""))
        recommendations = dict(updated.get("recommendations") or {})
        recommendations[link] = recommendation
        updated["recommendations"] = recommendations
        evidence = dict(updated.get("recommendation_evidence") or {})
        calibration_evidence = candidate_registry.get("calibration_evidence") or {}
        evidence[link] = {
            "dsd256": calibration_evidence.get("dsd256"),
            "redbook": calibration_evidence.get("redbook"),
        }
        updated["recommendation_evidence"] = evidence
        profiles[match_idx] = updated
        action = "replaced"
    else:
        added = dict(entry)
        added["pacer_config"] = existing.get("default_profile", {})
        added["recommendations"] = {link: recommendation}
        evidence = candidate_registry.get("calibration_evidence") or {}
        added["recommendation_evidence"] = {
            link: {"dsd256": evidence.get("dsd256"), "redbook": evidence.get("redbook")}
        }
        profiles.insert(0, added)  # Exact UDN override takes precedence.
        action = "added"

    merged = {
        "schema_version": existing.get("schema_version", 1),
        "default_profile": existing.get("default_profile", {}),
        "recommendations": existing.get("recommendations", {}),
        "profiles": profiles,
    }
    encoded = json.dumps(merged, indent=2, allow_nan=False) + "\n"
    json.loads(encoded)  # Validate serialized output before committing.
    registry_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = registry_path.with_name(f"{registry_path.name}.tmp")
    tmp_path.write_text(encoded, encoding="utf-8")
    os.replace(tmp_path, registry_path)
    return backup_path, action


def extract_rows(tshark, capture, sender, receiver, port):
    fields = ["frame.time_epoch", "ip.src", "ip.dst", "tcp.srcport", "tcp.dstport", "tcp.stream",
              "tcp.len", "tcp.analysis.retransmission", "tcp.analysis.fast_retransmission",
              "tcp.analysis.zero_window", "tcp.window_size"]
    args = [tshark, "-n", "-r", str(capture), "-Y", "tcp", "-T", "fields", "-E", "separator=/t"]
    for field in fields:
        args.extend(["-e", field])
    result = subprocess.run(args, check=True, capture_output=True, text=True, encoding="utf-8", errors="replace")
    flows = {}
    for values in csv.reader(result.stdout.splitlines(), delimiter="\t"):
        if len(values) != len(fields):
            continue
        timestamp, src, dst, sport, dport, stream, length, retrans, fast, zero, window = values
        forward = src == sender and dst == receiver and sport == str(port)
        reverse = src == receiver and dst == sender and dport == str(port)
        if not (forward or reverse) or not stream:
            continue
        try:
            row = {"time": float(timestamp), "length": int(length or 0) if forward else 0,
                   "retransmission": bool(retrans or fast) if forward else False,
                   "zero_window": bool(zero) if reverse else False,
                   "window": int(window or 0) if reverse else 0}
        except ValueError:
            raise ValueError("invalid TCP field in capture") from None
        flows.setdefault(stream, []).append(row)
    return combine_media_streams(flows)


def capture(tshark, interface, sender, receiver, port, duration, destination):
    capture_filter = f"tcp and host {sender} and host {receiver} and port {port}"
    command = [tshark, "-n", "-i", interface, "-f", capture_filter,
               "-a", f"duration:{duration}", "-w", str(destination)]
    subprocess.run(command, check=True)


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--interface", required=True, help="TShark capture interface; list with tshark -D")
    p.add_argument("--sender", required=True, help="playback engine IPv4 address")
    p.add_argument("--renderer", required=True, help="renderer IPv4 address")
    p.add_argument("--udn", required=True, help="exact renderer UPnP UDN")
    p.add_argument("--port", type=int, default=18890)
    p.add_argument("--seconds", type=int, default=90)
    p.add_argument("--link", choices=("wifi", "wired"), default="wired",
                   help="network link to renderer: 'wired' (1.000x cruise lock, default) or 'wifi' (adaptive overfeed)")
    p.add_argument("--profile-id", default=None, help="optional custom profile id")
    p.add_argument("--output", type=Path, required=True, help="new candidate JSON path")
    p.add_argument("--merge-into", type=Path, default=None,
                   help="optional existing renderer-profiles.json to back up and atomically merge into")
    p.add_argument("--replace-existing", action="store_true",
                   help="replace an existing profile matching the same UDN when using --merge-into")
    p.add_argument("--tshark", default="tshark")
    args = p.parse_args(argv)
    try:
        sender = str(ipaddress.IPv4Address(args.sender))
        receiver = str(ipaddress.IPv4Address(args.renderer))
        if sender == receiver or not 1 <= args.port <= 65535 or not 45 <= args.seconds <= 600:
            raise ValueError("use distinct IPv4 addresses, a valid port, and 45–600 seconds")
        if args.output.exists():
            raise ValueError("output already exists; choose a new path")
        results = {}
        with tempfile.TemporaryDirectory(prefix="cadence-calibration-") as tmp:
            for name, rate, instructions in [("dsd256", 2_822_400, "stereo DSD256"),
                                               ("redbook", 176_400, "stereo 44.1 kHz / 16-bit WAV")]:
                print(f"Prepare {instructions} on the generic UPnP pacer. Press Enter to start capture, then start playback immediately.", flush=True)
                input()
                path = Path(tmp) / f"{name}.pcapng"
                capture(args.tshark, args.interface, sender, receiver, args.port, args.seconds, path)
                results[name] = analyze(extract_rows(args.tshark, path, sender, receiver, args.port), rate, 30)
                print(f"{name}: {json.dumps(results[name])}", flush=True)
                print("Stop playback and wait for the engine's 30-second cooldown before continuing.", flush=True)
                input("Press Enter when idle: ")
        profile = make_profile(args.udn, results["dsd256"], results["redbook"],
                               link=args.link, profile_id=args.profile_id)
        with args.output.open("x", encoding="utf-8") as output:
            json.dump(profile, output, indent=2, allow_nan=False)
            output.write("\n")
        print(f"Candidate written to {args.output}. This profile is unqualified; validate it with new PCM and DSD captures.")
        if args.merge_into is not None:
            backup_path, action = merge_profile_into_registry(
                args.merge_into, profile, replace_existing=args.replace_existing
            )
            print(f"Merged profile ({action}) into {args.merge_into}.")
            if backup_path is not None:
                print(f"Backup saved to {backup_path}. Rollback: cp '{backup_path}' '{args.merge_into}'")
        return 0
    except (ValueError, OSError, subprocess.CalledProcessError, EOFError, KeyboardInterrupt) as exc:
        print(f"Calibration failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
