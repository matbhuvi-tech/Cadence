#!/usr/bin/env python3
"""Guided, self-contained UPnP renderer pacer calibration wizard for TrueNAS SCALE & Linux.

Orchestrates:
  1. Preflight (TrueNAS/Docker detection, engine health, idle check, initialized library)
  2. Renderer discovery (engine outputs + SSDP IPv4/UDN mapping + route/NIC auto-detection)
  3. Link type selection (Wi-Fi adaptive vs Wired 1.000x cruise lock)
  4. Deterministic quiet-tone track generation (gen_test_tracks.py) + checksum + library scan
  5. Passive TShark capture (throwaway container or local tshark) + automated API test playback
  6. Profile generation, sender telemetry cross-check, backup, and atomic registry merge
  7. Idle engine restart, optional track cleanup, and exact rollback command
"""
import argparse
from datetime import datetime, timezone
import http.client
import json
import os
from pathlib import Path
import re
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request
import uuid
import xml.etree.ElementTree as ET

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import calibrate  # noqa: E402
import gen_test_tracks  # noqa: E402

APP = "cadence-playback-engine"
VOLUME_NAME = "cadence_data"
DEFAULT_CONTROL_PORT = 4040
DEFAULT_MEDIA_PORT = 18890
DEFAULT_TSHARK_IMAGE = os.environ.get("CADENCE_CALIBRATION_IMAGE") or "nicolaka/netshoot:latest"
CALIBRATION_SUBDIR = "cadence-calibration"
COOLDOWN_SECONDS = 32


class WizardError(Exception):
    pass


def is_truenas():
    return bool(
        shutil.which("midclt")
        and (Path("/etc/truenas-release").exists() or Path("/etc/version").exists())
    )


def docker_prefix():
    if subprocess.run(["docker", "info"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
        return ["docker"]
    if hasattr(os, "geteuid") and os.geteuid() != 0 and shutil.which("sudo"):
        if subprocess.run(["sudo", "docker", "info"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
            return ["sudo", "docker"]
    raise WizardError("Docker is not running or is inaccessible.")


def find_install_dir(explicit_dir=None, truenas=False):
    if explicit_dir:
        cand = Path(explicit_dir).expanduser().resolve()
        if (cand / ".env").is_file() and (cand / "compose.yml").is_file():
            return cand
        raise WizardError(f"No Cadence installation (.env and compose.yml) found in {cand}.")

    if truenas:
        root = Path("/mnt")
        found = []
        if root.is_dir():
            for pool in root.iterdir():
                if not pool.is_dir() or pool.name.startswith("."):
                    continue
                target = pool / "cadence-installation"
                if (target / ".env").is_file() and (target / "compose.yml").is_file():
                    found.append(target)
        if len(found) == 1:
            return found[0]
        if len(found) > 1:
            raise WizardError("Multiple Cadence installations found under /mnt; pass --install-dir.")
        raise WizardError("Could not locate Cadence installation under /mnt; pass --install-dir.")

    for cand in (Path.cwd(), Path.home() / "cadence-playback-engine"):
        if (cand / ".env").is_file() and (cand / "compose.yml").is_file():
            return cand
    raise WizardError("Could not locate Cadence installation (.env and compose.yml); pass --install-dir.")


def find_engine_container(docker, truenas=False):
    projects = [f"ix-{APP}", APP] if truenas else [APP]
    for project in projects:
        res = subprocess.run(
            [*docker, "ps",
             "--filter", f"label=com.docker.compose.project={project}",
             "--filter", "label=com.docker.compose.service=playback-engine",
             "--filter", "status=running",
             "--format", "{{.ID}}"],
            capture_output=True, text=True,
        )
        if res.returncode == 0 and res.stdout.strip():
            return res.stdout.splitlines()[0].strip()
    return None


def inspect_container_mounts(docker, container_id):
    res = subprocess.run(
        [*docker, "inspect", "--format", "{{json .Mounts}}", container_id],
        capture_output=True, text=True, check=True,
    )
    mounts = json.loads(res.stdout or "[]")
    data_mount = None
    music_host_dir = None
    music_read_only = False
    for m in mounts:
        dest = m.get("Destination")
        if dest == "/var/lib/cadence":
            if m.get("Type") == "volume" and m.get("Name"):
                data_mount = ("volume", m["Name"])
            elif m.get("Type") == "bind" and m.get("Source"):
                data_mount = ("bind", m["Source"])
        elif dest == "/music" and m.get("Source"):
            music_host_dir = Path(m["Source"])
            music_read_only = not bool(m.get("RW", True))
    return data_mount, music_host_dir, music_read_only


def read_container_file(docker, container_id, container_path):
    res = subprocess.run(
        [*docker, "exec", container_id, "cat", container_path],
        capture_output=True,
    )
    if res.returncode != 0:
        return None
    return res.stdout


def write_container_file_atomic(docker, container_id, container_path, content_bytes):
    tmp_path = f"{container_path}.tmp"
    res = subprocess.run(
        [*docker, "exec", "-i", container_id, "sh", "-c",
         f'cat > "{tmp_path}" && mv -f "{tmp_path}" "{container_path}"'],
        input=content_bytes, capture_output=True,
    )
    if res.returncode != 0:
        raise WizardError(f"Failed writing {container_path}: {res.stderr.decode('utf-8', 'replace').strip()}")


def restart_engine(docker, install_dir, truenas=False):
    if truenas:
        subprocess.run(["midclt", "call", "--job", "app.stop", APP], check=True)
        subprocess.run(["midclt", "call", "--job", "app.start", APP], check=True)
    else:
        cmd = [*docker, "compose", "-p", APP, "--project-directory", str(install_dir),
               "-f", str(install_dir / "compose.yml")]
        subprocess.run([*cmd, "restart", "playback-engine"], check=True)


class EngineClient:
    """Minimal stdlib HTTPS/HTTP client for Cadence Playback Engine /v1/core."""

    def __init__(self, host, port, engine_id, library_id, pairing_token, use_tls=True):
        self.host = host
        self.port = port
        self.engine_id = engine_id
        self.library_id = library_id
        self.pairing_token = pairing_token
        self.use_tls = use_tls

    def _connect(self, timeout=15):
        if self.use_tls:
            ctx = ssl.create_default_context()
            ctx.check_hostname = False
            ctx.verify_mode = ssl.CERT_NONE
            return http.client.HTTPSConnection(self.host, self.port, timeout=timeout, context=ctx)
        return http.client.HTTPConnection(self.host, self.port, timeout=timeout)

    def healthz(self):
        conn = self._connect(timeout=5)
        try:
            conn.request("GET", "/healthz")
            resp = conn.getresponse()
            body = resp.read().decode("utf-8", "replace")
            if resp.status != 200:
                raise WizardError(f"/healthz returned HTTP {resp.status}: {body}")
            return json.loads(body) if body.strip() else {"ok": True}
        finally:
            conn.close()

    def call(self, operation, protocol_version=2, payload=None, timeout=30):
        body = {
            "protocolVersion": protocol_version,
            "engineId": self.engine_id,
            "libraryId": self.library_id,
            "operation": operation,
        }
        if payload:
            body.update(payload)
        encoded = json.dumps(body).encode("utf-8")
        headers = {
            "Content-Type": "application/json",
            "Authorization": f"Bearer {self.pairing_token}",
        }
        conn = self._connect(timeout=timeout)
        try:
            conn.request("POST", "/v1/core", body=encoded, headers=headers)
            resp = conn.getresponse()
            raw = resp.read().decode("utf-8", "replace")
            if resp.status != 200:
                raise WizardError(f"{operation} failed (HTTP {resp.status}): {raw[:200]}")
            parsed = json.loads(raw)
            if not isinstance(parsed, dict) or parsed.get("ok") is not True:
                err = (parsed or {}).get("error") if isinstance(parsed, dict) else {}
                raise WizardError(f"{operation} error: {err}")
            return parsed.get("data")
        finally:
            conn.close()

    def snapshot(self):
        return self.call("session.snapshot", protocol_version=1)

    def list_folders(self):
        data = self.call("folders.list", protocol_version=2) or {}
        return data.get("folders") or []

    def scan_folders(self):
        return self.call("folders.scan", protocol_version=2, payload={"forceFull": False})

    def scan_status(self):
        return self.call("folders.scan.status", protocol_version=2) or {}

    def find_calibration_tracks(self):
        """Page through catalog.page to locate the two generated calibration tracks."""
        found = {}
        cursor = None
        for _ in range(200):
            page = self.call("catalog.page", protocol_version=2, payload={"cursor": cursor, "limit": 500}) or {}
            for trk in page.get("tracks") or []:
                path_str = str(trk.get("path") or trk.get("filePath") or trk.get("title") or "")
                tid = trk.get("id")
                if not tid:
                    continue
                if gen_test_tracks.DSF_NAME in path_str:
                    found["dsd256"] = tid
                elif gen_test_tracks.WAV_NAME in path_str:
                    found["redbook"] = tid
            if len(found) == 2:
                return found
            next_cursor = page.get("nextCursor")
            if not next_cursor or next_cursor == cursor:
                break
            cursor = next_cursor
        return found

    def scan_outputs(self):
        try:
            data = self.call("outputs.scan", protocol_version=2) or {}
            return data.get("outputs") or []
        except WizardError:
            data = self.call("outputs.list", protocol_version=2) or {}
            return data.get("outputs") or []

    def select_output(self, output_id):
        return self.call("output.select", protocol_version=2, payload={"outputId": output_id})

    def set_pacer(self, enabled=True):
        return self.call("player.upnp_pacer", protocol_version=2, payload={"enabled": bool(enabled)})

    def delivery_snapshot(self):
        return self.call("player.upnp_delivery", protocol_version=2) or {}

    def play_track(self, track_id):
        snap = self.snapshot()
        rev = int(snap.get("revision", 0))
        entry_id = f"cal-{uuid.uuid4().hex[:8]}"
        self.call(
            "queue.replace",
            protocol_version=1,
            payload={
                "commandId": str(uuid.uuid4()),
                "expectedRevision": rev,
                "entries": [{"entryId": entry_id, "trackId": track_id}],
            },
        )
        snap2 = self.snapshot()
        rev2 = int(snap2.get("revision", rev + 1))
        self.call(
            "playback.control",
            protocol_version=1,
            payload={
                "commandId": str(uuid.uuid4()),
                "expectedRevision": rev2,
                "action": "play",
                "trackId": track_id,
                "forceTakeover": True,
            },
        )

    def stop_playback(self):
        snap = self.snapshot()
        rev = int(snap.get("revision", 0))
        self.call(
            "playback.control",
            protocol_version=1,
            payload={
                "commandId": str(uuid.uuid4()),
                "expectedRevision": rev,
                "action": "stop",
            },
        )


def parse_ssdp_response(raw_text, peer_ip):
    """Extract (udn, ip, location) from an SSDP M-SEARCH response."""
    headers = {}
    for line in raw_text.splitlines():
        if ":" in line:
            k, v = line.split(":", 1)
            headers[k.strip().lower()] = v.strip()
    usn = headers.get("usn", "")
    loc = headers.get("location", "")
    udn = usn.split("::")[0].strip() if usn else ""
    ip = peer_ip
    if loc:
        parsed = urllib.parse.urlparse(loc)
        if parsed.hostname:
            ip = parsed.hostname
    if not udn:
        return None
    return {"udn": udn, "ip": ip, "location": loc}


def discover_ssdp_renderers(timeout=3.0):
    """Send UPnP MediaRenderer SSDP M-SEARCH and return {normalized_udn: {udn, ip, location}}."""
    msg = (
        "M-SEARCH * HTTP/1.1\r\n"
        "HOST: 239.255.255.250:1900\r\n"
        'MAN: "ssdp:discover"\r\n'
        "MX: 2\r\n"
        "ST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n"
    ).encode("ascii")
    found = {}
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
    sock.settimeout(0.5)
    try:
        sock.sendto(msg, ("239.255.255.250", 1900))
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                data, addr = sock.recvfrom(4096)
            except socket.timeout:
                continue
            item = parse_ssdp_response(data.decode("utf-8", "replace"), addr[0])
            if item:
                found[calibrate.normalize_udn(item["udn"])] = item
    except OSError:
        pass
    finally:
        sock.close()
    return found


def fetch_upnp_friendly_name(location):
    """Best-effort fetch of <friendlyName> / <modelName> from a UPnP device description URL."""
    if not location:
        return None
    try:
        with urllib.request.urlopen(location, timeout=3) as resp:
            raw = resp.read(65536)
        root = ET.fromstring(raw)
        friendly = model = None
        for elem in root.iter():
            tag = elem.tag.split("}", 1)[-1]
            text = (elem.text or "").strip()
            if tag == "friendlyName" and text and not friendly:
                friendly = text
            elif tag == "modelName" and text and not model:
                model = text
        if friendly and model and model.lower() not in friendly.lower():
            return f"{friendly} ({model})"
        return friendly or model
    except Exception:
        return None


def discover_renderers(client, snapshot):
    """Discover UPnP renderers via engine outputs API, falling back to direct SSDP + snapshot."""
    ssdp_map = discover_ssdp_renderers()
    outputs = []
    supports_select = False
    try:
        api_outputs = [o for o in client.scan_outputs() if o.get("transport") == "upnp"]
        if api_outputs:
            outputs = api_outputs
            supports_select = True
    except WizardError:
        pass

    candidates = []
    if outputs:
        for o in outputs:
            oid = o.get("id", "")
            norm = calibrate.normalize_udn(oid.removeprefix("upnp_"))
            ssdp = ssdp_map.get(norm)
            candidates.append({
                "output_id": oid,
                "display_name": o.get("displayName", oid),
                "udn": ssdp["udn"] if ssdp else None,
                "ip": ssdp["ip"] if ssdp else None,
                "supports_select": supports_select,
            })
        return candidates

    # Fallback for headless Linux/TrueNAS engines that do not expose outputs.list/outputs.scan:
    # enumerate UPnP MediaRenderers directly via SSDP (and hint the active snapshot output).
    snap_out = (snapshot or {}).get("output") or {}
    snap_label = snap_out.get("label") or snap_out.get("id")
    for norm, item in ssdp_map.items():
        name = fetch_upnp_friendly_name(item.get("location")) or snap_label or item["udn"]
        candidates.append({
            "output_id": snap_out.get("id"),
            "display_name": name,
            "udn": item["udn"],
            "ip": item["ip"],
            "supports_select": False,
        })
    if not candidates and snap_out:
        candidates.append({
            "output_id": snap_out.get("id"),
            "display_name": snap_label or "Active UPnP Renderer",
            "udn": None,
            "ip": None,
            "supports_select": False,
        })
    return candidates


def parse_ip_route_output(text):
    """Parse `ip route get <dst>` output to extract (interface_name, source_ipv4)."""
    dev_match = re.search(r"\bdev\s+(\S+)", text)
    src_match = re.search(r"\bsrc\s+(\d+\.\d+\.\d+\.\d+)", text)
    if not dev_match or not src_match:
        return None, None
    return dev_match.group(1), src_match.group(1)


def detect_route_to(renderer_ip):
    res = subprocess.run(["ip", "route", "get", renderer_ip], capture_output=True, text=True)
    if res.returncode != 0:
        return None, None
    return parse_ip_route_output(res.stdout)


def cross_check_delivery(tshark_result, delivery_snap):
    """Compare TShark packet analysis against engine sender telemetry and return warnings."""
    warnings = []
    if not delivery_snap:
        return warnings
    if delivery_snap.get("pacerEnabled") is False:
        warnings.append("Engine reported pacerEnabled=false during capture.")
    engine_retrans = int(delivery_snap.get("retransBytes") or 0)
    tshark_retrans = int(tshark_result.get("retransmissions") or 0)
    if engine_retrans > 0 and tshark_retrans == 0:
        warnings.append(
            f"Engine reported {engine_retrans} retransmitted bytes but TShark saw 0; verify capture interface."
        )
    if tshark_result.get("zero_windows", 0) > 0 and int(delivery_snap.get("flowControlEvents") or 0) == 0:
        warnings.append("TShark observed TCP Zero-Window frames that engine telemetry did not classify as flow control.")
    return warnings


def run_tshark_capture_and_extract(docker, tshark_image, interface, sender_ip, renderer_ip, port,
                                   duration, work_dir, name, local_tshark=None):
    """Capture with local tshark or a throwaway resource-capped Docker container, then extract rows."""
    pcap_name = f"{name}.pcapng"
    pcap_path = Path(work_dir) / pcap_name
    bpf = f"tcp and host {sender_ip} and host {renderer_ip} and port {port}"

    if local_tshark:
        cmd = [local_tshark, "-n", "-i", interface, "-f", bpf,
               "-a", f"duration:{duration}", "-w", str(pcap_path)]
        return subprocess.Popen(cmd), pcap_path, None

    container_name = f"cadence-cal-tshark-{uuid.uuid4().hex[:8]}"
    cmd = [
        *docker, "run", "--rm", "--name", container_name,
        "--net=host", "--cap-add=NET_RAW", "--cap-add=NET_ADMIN",
        "--cpus=1", "--memory=256m",
        "-v", f"{work_dir}:/capture:rw",
        tshark_image,
        "tshark", "-n", "-i", interface, "-f", bpf,
        "-a", f"duration:{duration}", "-w", f"/capture/{pcap_name}",
    ]
    return subprocess.Popen(cmd), pcap_path, container_name


def extract_rows_via_docker(docker, tshark_image, work_dir, pcap_name, sender_ip, renderer_ip, port):
    fields = [
        "frame.time_epoch", "ip.src", "ip.dst", "tcp.srcport", "tcp.dstport", "tcp.stream",
        "tcp.len", "tcp.analysis.retransmission", "tcp.analysis.fast_retransmission",
        "tcp.analysis.zero_window", "tcp.window_size",
    ]
    tshark_args = ["tshark", "-n", "-r", f"/capture/{pcap_name}", "-Y", "tcp",
                   "-T", "fields", "-E", "separator=/t"]
    for f in fields:
        tshark_args.extend(["-e", f])
    cmd = [
        *docker, "run", "--rm", "--cpus=1", "--memory=256m",
        "-v", f"{work_dir}:/capture:ro",
        tshark_image, *tshark_args,
    ]
    res = subprocess.run(cmd, check=True, capture_output=True, text=True, encoding="utf-8", errors="replace")
    # Reuse calibrate.py's exact stream filtering logic by patching subprocess.run? Better: parse directly.
    import csv
    flows = {}
    for values in csv.reader(res.stdout.splitlines(), delimiter="\t"):
        if len(values) != len(fields):
            continue
        timestamp, src, dst, sport, dport, stream, length, retrans, fast, zero, window = values
        forward = src == sender_ip and dst == renderer_ip and sport == str(port)
        reverse = src == renderer_ip and dst == sender_ip and dport == str(port)
        if not (forward or reverse) or not stream:
            continue
        row = {
            "time": float(timestamp),
            "length": int(length or 0) if forward else 0,
            "retransmission": bool(retrans or fast) if forward else False,
            "zero_window": bool(zero) if reverse else False,
            "window": int(window or 0) if reverse else 0,
        }
        flows.setdefault(stream, []).append(row)
    active = [rows for rows in flows.values() if sum(r["length"] for r in rows) > 0]
    if len(active) != 1:
        raise WizardError(f"Expected exactly one media TCP stream, found {len(active)}")
    rows = active[0]
    start = next((r["time"] for r in rows if r["length"] > 0), None)
    return [r for r in rows if r["time"] >= start]


def prompt_choice(prompt_text, options, default_idx=0):
    for i, label in enumerate(options, 1):
        marker = " (default)" if (i - 1) == default_idx else ""
        print(f"  {i}. {label}{marker}")
    while True:
        raw = input(f"{prompt_text} [{default_idx + 1}]: ").strip()
        if not raw:
            return default_idx
        if raw.isdigit() and 1 <= int(raw) <= len(options):
            return int(raw) - 1
        print(f"Please enter a number between 1 and {len(options)}.")


def prompt_yes_no(prompt_text, default=True):
    hint = "Y/n" if default else "y/N"
    raw = input(f"{prompt_text} [{hint}]: ").strip().lower()
    if not raw:
        return default
    return raw in ("y", "yes")


def wait_for_idle_cooldown(client, seconds=COOLDOWN_SECONDS):
    print(f"Waiting {seconds}s for engine idle cooldown...")
    time.sleep(seconds)
    for _ in range(10):
        snap = client.snapshot()
        activity = ((snap or {}).get("playback") or {}).get("activity", "")
        if activity == "idle":
            return
        time.sleep(2)
    raise WizardError("Engine did not return to idle state after stopping playback.")


def run_wizard(args):
    truenas = is_truenas()
    print(f"\n[Step 1/7] Preflight checks ({'TrueNAS SCALE' if truenas else 'Linux Docker'})...")
    docker = docker_prefix()
    install_dir = find_install_dir(args.install_dir, truenas=truenas)
    cid = find_engine_container(docker, truenas=truenas)
    if not cid:
        raise WizardError("Cadence Playback Engine container is not running. Start it first.")

    data_mount, music_host_dir, music_ro = inspect_container_mounts(docker, cid)
    if not data_mount:
        raise WizardError("Could not inspect /var/lib/cadence mount on the engine container.")
    if not music_host_dir:
        raise WizardError("No /music host directory is mounted on the engine container.")
    if music_ro:
        raise WizardError(
            f"Music mount {music_host_dir} is read-only. Calibration needs write access to "
            f"create {CALIBRATION_SUBDIR}/ (or place the generated tracks there from another host)."
        )

    id_bytes = read_container_file(docker, cid, "/var/lib/cadence/node-identity.json")
    token_bytes = read_container_file(docker, cid, "/var/lib/cadence/pairing-token")
    if not id_bytes or not token_bytes:
        raise WizardError("Could not read node-identity.json or pairing-token from /var/lib/cadence.")
    identity = json.loads(id_bytes.decode("utf-8"))
    engine_id = identity["engineId"]
    library_id = identity["libraryId"]
    pairing_token = token_bytes.decode("utf-8").strip()

    client = EngineClient("127.0.0.1", args.control_port, engine_id, library_id, pairing_token, use_tls=not args.http)
    client.healthz()
    snap = client.snapshot()
    activity = ((snap or {}).get("playback") or {}).get("activity", "")
    if activity != "idle":
        raise WizardError(f"Engine is currently '{activity}'. Stop playback and wait 30 seconds before calibrating.")

    folders = client.list_folders()
    if not folders:
        raise WizardError(
            "Music library is not initialized yet (no folders configured). "
            "Open Cadence Desktop or Mobile Remote, add your music folder, run an initial scan, then re-run this script."
        )
    print(f"  OK: Engine {engine_id} is healthy, idle, and has {len(folders)} library folder(s).")

    print("\n[Step 2/7] Discovering UPnP renderers...")
    candidates = discover_renderers(client, snap)
    if not candidates:
        raise WizardError("No UPnP renderers discovered. Ensure your renderer is powered on and on the same LAN.")
    labels = []
    for c in candidates:
        ip_hint = f" @ {c['ip']}" if c.get("ip") else ""
        udn_hint = f" [{c['udn']}]" if c.get("udn") else ""
        labels.append(f"{c['display_name']}{ip_hint}{udn_hint}")
    idx = prompt_choice("Select the UPnP renderer to calibrate", labels, default_idx=0)
    chosen = candidates[idx]
    output_id = chosen.get("output_id")
    supports_select = bool(chosen.get("supports_select"))
    display_name = chosen["display_name"]

    udn = chosen["udn"] or input("Enter exact renderer UDN (e.g. uuid:...): ").strip()
    renderer_ip = chosen["ip"] or input("Enter renderer IPv4 address: ").strip()
    interface, sender_ip = detect_route_to(renderer_ip)
    if not interface or not sender_ip:
        interface = input("Could not auto-detect NIC. Enter network interface (e.g. eth0 / br0): ").strip()
        sender_ip = input("Enter Playback Engine IPv4 address: ").strip()
    print(f"  Selected: {display_name} | UDN={udn} | {sender_ip} ({interface}) -> {renderer_ip}")

    print("\n[Step 3/7] Select network link type...")
    link_idx = prompt_choice(
        "How is this renderer connected to the network?",
        [
            "Wi-Fi (recommended: adaptive 1.08x-1.12x overfeed recovers from wireless stalls)",
            "Wired Ethernet (1.000x cruise lock with TLP/RWIN dip safety nets)",
        ],
        default_idx=0,
    )
    link = "wifi" if link_idx == 0 else "wired"

    if args.dry_run:
        print("\n[DRY RUN] Preflight and discovery succeeded. No tracks were generated, played, or merged.")
        print(f"  Would generate tracks in: {music_host_dir / CALIBRATION_SUBDIR}")
        print(f"  Would capture {args.seconds}s DSD256 + {args.seconds}s Redbook on {interface} ({sender_ip} -> {renderer_ip}:{args.media_port})")
        print(f"  Would merge '{link}' profile for UDN '{udn}' into /var/lib/cadence/renderer-profiles.json")
        return 0

    print("\n[Step 4/7] Generating deterministic quiet-tone calibration tracks & scanning library...")
    cal_dir = music_host_dir / CALIBRATION_SUBDIR
    rc = gen_test_tracks.main(["--out-dir", str(cal_dir), "--seconds", "120"])
    if rc != 0:
        raise WizardError("Failed to generate or verify calibration test tracks.")
    print("  Triggering incremental library scan...")
    client.scan_folders()
    for _ in range(90):
        st = client.scan_status()
        if not st.get("running") and str(st.get("state", "")).lower() not in ("running", "scanning"):
            break
        time.sleep(2)
    tracks = client.find_calibration_tracks()
    if "dsd256" not in tracks or "redbook" not in tracks:
        raise WizardError(
            f"Calibration tracks not found in library catalog after scan (found: {list(tracks.keys())}). "
            f"Ensure {cal_dir} is inside a configured Cadence library folder."
        )
    print(f"  OK: Located calibration tracks in catalog (DSD256={tracks['dsd256']}, Redbook={tracks['redbook']}).")

    print("\n[Step 5/7] Running TShark capture + automated test playback (do not use Cadence while running)...")
    local_tshark = shutil.which("tshark")
    if not local_tshark:
        print(f"  Local tshark not installed; using throwaway Docker container ({args.tshark_image}).")
    if supports_select and output_id:
        client.select_output(output_id)
    client.set_pacer(True)

    results = {}
    with tempfile.TemporaryDirectory(prefix="cadence-cal-") as tmp_dir:
        for fmt, rate, label in [("dsd256", 2_822_400, "DSD256 quiet tone"),
                                 ("redbook", 176_400, "Redbook 44.1/16 WAV quiet tone")]:
            print(f"\n  --- Capturing {label} for {args.seconds}s ---")
            proc, pcap_path, cname = run_tshark_capture_and_extract(
                docker, args.tshark_image, interface, sender_ip, renderer_ip,
                args.media_port, args.seconds, tmp_dir, fmt, local_tshark=local_tshark,
            )
            try:
                time.sleep(2)  # Ensure TShark is listening before first TCP SYN.
                client.play_track(tracks[fmt])
                proc.wait(timeout=args.seconds + 30)
            finally:
                try:
                    client.stop_playback()
                except Exception:
                    pass
                if proc.poll() is None:
                    proc.terminate()
                    if cname:
                        subprocess.run([*docker, "rm", "-f", cname],
                                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            delivery = client.delivery_snapshot()
            if local_tshark:
                rows = calibrate.extract_rows(local_tshark, pcap_path, sender_ip, renderer_ip, args.media_port)
            else:
                rows = extract_rows_via_docker(docker, args.tshark_image, tmp_dir, f"{fmt}.pcapng",
                                               sender_ip, renderer_ip, args.media_port)
            results[fmt] = calibrate.analyze(rows, rate, 30)
            print(f"  {fmt}: {json.dumps(results[fmt])}")
            for w in cross_check_delivery(results[fmt], delivery):
                print(f"  [Cross-check warning] {w}")
            wait_for_idle_cooldown(client, COOLDOWN_SECONDS)

    print("\n[Step 6/7] Generating profile, backing up registry, and merging atomically...")
    safe_name = re.sub(r"[^a-z0-9-]+", "-", display_name.lower()).strip("-") or "renderer"
    candidate = calibrate.make_profile(
        udn, results["dsd256"], results["redbook"],
        link=link,
        profile_id=f"{safe_name}-{link}",
        description=f"{display_name} ({link}): calibrated by Cadence wizard",
    )
    backups_dir = install_dir / "backups"
    backups_dir.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    host_backup = backups_dir / f"renderer-profiles.json.bak-{stamp}"

    with tempfile.TemporaryDirectory(prefix="cadence-reg-") as reg_tmp:
        reg_file = Path(reg_tmp) / "renderer-profiles.json"
        existing_bytes = read_container_file(docker, cid, "/var/lib/cadence/renderer-profiles.json")
        if existing_bytes:
            reg_file.write_bytes(existing_bytes)
            host_backup.write_bytes(existing_bytes)
        _, action = calibrate.merge_profile_into_registry(
            reg_file, candidate, replace_existing=args.replace_existing
        )
        write_container_file_atomic(docker, cid, "/var/lib/cadence/renderer-profiles.json", reg_file.read_bytes())
    print(f"  OK: Profile '{candidate['profiles'][0]['id']}' ({action}) written to /var/lib/cadence/renderer-profiles.json.")
    if host_backup.exists():
        print(f"  Backup saved to: {host_backup}")

    print("\n[Step 7/7] Apply & cleanup...")
    if not args.keep_tracks and prompt_yes_no(f"Remove temporary calibration tracks from {cal_dir}?", default=True):
        shutil.rmtree(cal_dir, ignore_errors=True)
        try:
            client.scan_folders()
        except Exception:
            pass
        print("  Removed temporary calibration tracks.")
    if prompt_yes_no("Restart Cadence Playback Engine now to activate the new profile?", default=True):
        restart_engine(docker, install_dir, truenas=truenas)
        print("  Engine restarted. The new profile is now active.")
    else:
        print("  Skipped restart. Restart Cadence Playback Engine while idle to activate the profile.")

    if host_backup.exists():
        print("\nRollback command (if needed):")
        print(f"  docker exec -i {cid} sh -c 'cat > /var/lib/cadence/renderer-profiles.json' < '{host_backup}'")
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--install-dir", default=None, help="Cadence installation directory containing .env & compose.yml")
    ap.add_argument("--control-port", type=int, default=DEFAULT_CONTROL_PORT)
    ap.add_argument("--media-port", type=int, default=DEFAULT_MEDIA_PORT)
    ap.add_argument("--seconds", type=int, default=90, help="capture duration per track (45-600s, default 90)")
    ap.add_argument("--tshark-image", default=DEFAULT_TSHARK_IMAGE, help="Docker image providing tshark")
    ap.add_argument("--replace-existing", action="store_true", help="update existing UDN profile if present")
    ap.add_argument("--keep-tracks", action="store_true", help="keep generated calibration tracks after completion")
    ap.add_argument("--http", action="store_true", help="use plaintext HTTP instead of HTTPS for local control API")
    ap.add_argument("--dry-run", action="store_true", help="run preflight and discovery without modifying anything")
    args = ap.parse_args(argv)
    if not 45 <= args.seconds <= 600:
        print("Error: --seconds must be between 45 and 600.", file=sys.stderr)
        return 2
    try:
        return run_wizard(args)
    except (WizardError, ValueError, OSError, subprocess.CalledProcessError, KeyboardInterrupt) as exc:
        print(f"\nCalibration aborted: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
