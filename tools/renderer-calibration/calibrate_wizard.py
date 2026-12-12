#!/usr/bin/env python3
"""Guided, self-contained UPnP renderer pacer calibration wizard for TrueNAS SCALE, Linux Docker & Native Linux.

Orchestrates:
  1. Preflight (TrueNAS/Docker or native Linux systemd detection, engine health, idle check, initialized library)
  2. Renderer discovery (engine outputs + SSDP IPv4/UDN mapping + route/NIC auto-detection)
  3. Link type selection (Wi-Fi adaptive vs Wired 1.000x cruise lock)
  4. Deterministic quiet-tone track generation (gen_test_tracks.py) + checksum + library scan
  5. Passive TShark capture (local tshark or throwaway Docker container) + automated API test playback
  6. Profile generation, sender telemetry cross-check, backup, and atomic registry merge
  7. Idle engine restart, optional track cleanup, and exact rollback command
"""
import argparse
from datetime import datetime, timezone
import http.client
import json
import os
from pathlib import Path
from pathlib import PurePosixPath
import posixpath
import re
import signal
import shutil
import shlex
import socket
import ssl
import stat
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
DEFAULT_SERVICE_NAME = "cadence-playback-engine"
DEFAULT_NATIVE_DATA_DIR = Path("/var/lib/cadence")
DEFAULT_NATIVE_ENV_FILE = Path("/etc/cadence/playback-engine.env")
DEFAULT_CONTROL_PORT = 4040
DEFAULT_MEDIA_PORT = 18890
DEFAULT_TSHARK_IMAGE = os.environ.get("CADENCE_CALIBRATION_IMAGE") or "nicolaka/netshoot:latest"
CALIBRATION_SUBDIR = "cadence-calibration"
COOLDOWN_SECONDS = 32
PLAY_PRELOAD_TIMEOUT_SECONDS = 180
SCAN_POLL_INTERVAL_SECONDS = 5
SCAN_TIMEOUT_SECONDS = 30 * 60
LINK_OPTIONS = (
    ("wired", "Wired Ethernet (recommended: 1.000x cruise lock with TLP/RWIN dip safety nets)"),
    ("wifi", "Wi-Fi (adaptive 1.08x-1.12x overfeed recovers from wireless stalls)"),
)


class WizardError(Exception):
    pass


def is_truenas():
    return bool(
        shutil.which("midclt")
        and (Path("/etc/truenas-release").exists() or Path("/etc/version").exists())
    )


def try_docker_prefix():
    if not shutil.which("docker"):
        return None
    try:
        if subprocess.run(["docker", "info"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
            return ["docker"]
        if hasattr(os, "geteuid") and os.geteuid() != 0 and shutil.which("sudo"):
            if subprocess.run(["sudo", "docker", "info"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
                return ["sudo", "docker"]
    except OSError:
        return None
    return None


def docker_prefix():
    prefix = try_docker_prefix()
    if prefix:
        return prefix
    raise WizardError("Docker is not running or is inaccessible.")


def parse_env_file(env_path=DEFAULT_NATIVE_ENV_FILE):
    """Parse KEY=VALUE pairs from a systemd EnvironmentFile (best-effort)."""
    values = {}
    path = Path(env_path)
    try:
        raw = path.read_text(encoding="utf-8")
    except OSError:
        return values
    for line in raw.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#") or "=" not in stripped:
            continue
        key, val = stripped.split("=", 1)
        key = key.strip()
        val = val.strip()
        if len(val) >= 2 and val[0] == val[-1] and val[0] in ("'", '"'):
            val = val[1:-1]
        if key:
            values[key] = val
    return values


def is_systemd_service_active(service_name=DEFAULT_SERVICE_NAME):
    if not shutil.which("systemctl"):
        return False
    try:
        res = subprocess.run(
            ["systemctl", "is-active", "--quiet", service_name],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        return res.returncode == 0
    except OSError:
        return False


def resolve_native_data_dir(explicit_data_dir=None, env_file=DEFAULT_NATIVE_ENV_FILE):
    if explicit_data_dir:
        return Path(explicit_data_dir).expanduser().resolve()
    env_vars = parse_env_file(env_file)
    for key in ("CADENCE_APP_DATA_DIR", "CADENCE_DATA_DIR"):
        if env_vars.get(key):
            return Path(env_vars[key]).expanduser()
    return DEFAULT_NATIVE_DATA_DIR


def _resolve_unix_user_spec(service_user):
    """Resolve a username or numeric UID string to (display_name, uid_or_name, gid_or_none)."""
    raw = str(service_user).strip()
    if not raw:
        return None, None, None
    if os.name == "nt":
        return raw, raw, None
    try:
        import pwd
        if raw.isdigit():
            uid = int(raw)
            try:
                entry = pwd.getpwuid(uid)
                return entry.pw_name, entry.pw_uid, entry.pw_gid
            except KeyError:
                return raw, uid, uid
        try:
            entry = pwd.getpwnam(raw)
            return entry.pw_name, entry.pw_uid, entry.pw_gid
        except KeyError:
            return raw, raw, None
    except ImportError:
        return raw, (int(raw) if raw.isdigit() else raw), (int(raw) if raw.isdigit() else None)


def detect_native_service_user(data_dir, service_name=DEFAULT_SERVICE_NAME):
    """Determine the Linux user running the native Playback Engine service."""
    if shutil.which("systemctl"):
        try:
            res = subprocess.run(
                ["systemctl", "show", "-p", "User", "--value", service_name],
                capture_output=True,
                text=True,
            )
            user = (res.stdout or "").strip()
            if res.returncode == 0 and user:
                name, _, _ = _resolve_unix_user_spec(user)
                return name or user
        except OSError:
            pass
    if os.name != "nt":
        try:
            st = Path(data_dir).stat()
            name, _, _ = _resolve_unix_user_spec(str(st.st_uid))
            return name or str(st.st_uid)
        except OSError:
            pass
    return "cadence"


def read_native_file(path):
    target = Path(path)
    try:
        return target.read_bytes()
    except FileNotFoundError:
        return None
    except PermissionError as exc:
        raise WizardError(
            f"Permission denied reading {target}. Re-run with sudo "
            "(e.g. 'sudo sh tools/renderer-calibration/calibrate-renderer.sh')."
        ) from exc


def _target_ownership(target_path, owner_from=None):
    if os.name == "nt" or not hasattr(os, "geteuid") or os.geteuid() != 0:
        return None
    for candidate in (target_path, owner_from):
        if candidate is None:
            continue
        try:
            st = Path(candidate).stat()
            return (st.st_uid, st.st_gid)
        except OSError:
            continue
    return None


def ensure_native_dir(dir_path, mode=0o700, owner_from=None):
    path = Path(dir_path)
    path.mkdir(parents=True, exist_ok=True)
    if os.name != "nt":
        ownership = _target_ownership(None, owner_from=owner_from)
        if ownership is not None:
            try:
                os.chown(path, ownership[0], ownership[1])
            except OSError:
                pass
        try:
            os.chmod(path, mode)
        except OSError:
            pass


def write_native_file_atomic(target_path, content_bytes, owner_from=None):
    target = Path(target_path)
    mode = 0o644
    try:
        mode = stat.S_IMODE(target.stat().st_mode)
    except OSError:
        pass
    ownership = _target_ownership(target, owner_from=owner_from)
    tmp_path = target.parent / f".{target.name}.tmp-{uuid.uuid4().hex[:8]}"
    try:
        with open(tmp_path, "wb") as handle:
            handle.write(content_bytes)
            handle.flush()
            os.fsync(handle.fileno())
        if os.name != "nt":
            os.chmod(tmp_path, mode)
            if ownership is not None:
                os.chown(tmp_path, ownership[0], ownership[1])
        os.replace(tmp_path, target)
    except PermissionError as exc:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise WizardError(
            f"Permission denied writing {target}. Re-run with sudo."
        ) from exc
    except Exception:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise


def is_host_dir_writable(path):
    candidate = Path(path)
    if not candidate.is_dir():
        return False
    if hasattr(os, "statvfs") and hasattr(os, "ST_RDONLY"):
        try:
            if os.statvfs(candidate).f_flag & os.ST_RDONLY:
                return False
        except OSError:
            return False
    return os.access(candidate, os.R_OK | os.X_OK | os.W_OK)


def writable_native_library_roots(folders):
    """Return online configured library roots that exist on this host and are writable."""
    writable = []
    for folder in folders:
        raw_path = folder.get("path")
        if not folder.get("online", True) or not raw_path:
            continue
        root = Path(raw_path)
        if not root.is_absolute():
            continue
        if is_host_dir_writable(root):
            writable.append(folder)
    return writable


def choose_native_calibration_target(folders):
    """Select a writable online configured library root for native Linux calibration."""
    candidates = writable_native_library_roots(folders)
    root = choose_container_library_root(candidates)
    if not root:
        return None, None, None, None, candidates
    cal_dir = Path(root["path"]) / CALIBRATION_SUBDIR
    return "native", cal_dir, PurePosixPath(str(cal_dir)), root, candidates


def _is_posix():
    return os.name != "nt"


def ensure_native_calibration_access(cal_dir, service_user):
    """Ensure the native engine service user can traverse cal_dir and read both test tracks."""
    cal_path = Path(cal_dir)
    wav_path = cal_path / gen_test_tracks.WAV_NAME
    dsf_path = cal_path / gen_test_tracks.DSF_NAME
    if _is_posix():
        try:
            os.chmod(cal_path, 0o755)
            for track in (wav_path, dsf_path):
                if track.exists():
                    os.chmod(track, 0o644)
        except OSError:
            pass

    if not service_user or not _is_posix():
        return

    display_user, user_spec, group_spec = _resolve_unix_user_spec(service_user)
    is_root = hasattr(os, "geteuid") and os.geteuid() == 0
    use_direct_subprocess = is_root and isinstance(user_spec, int)
    runner = None
    if not use_direct_subprocess:
        if is_root and shutil.which("runuser") and not str(display_user).isdigit():
            runner = ["runuser", "-u", str(display_user), "--"]
        elif shutil.which("sudo"):
            sudo_target = f"#{user_spec}" if isinstance(user_spec, int) else str(display_user)
            runner = ["sudo", "-n", "-u", sudo_target]
        else:
            return

    checks = [
        ("-r", str(cal_path), "list the calibration directory"),
        ("-x", str(cal_path), "traverse the calibration directory"),
        ("-r", str(wav_path), "read the WAV test track"),
        ("-r", str(dsf_path), "read the DSF test track"),
    ]
    for flag, path, description in checks:
        if use_direct_subprocess:
            kwargs = {"user": user_spec}
            if group_spec is not None:
                kwargs["group"] = group_spec
            result = subprocess.run(
                ["test", flag, path],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.PIPE,
                text=True,
                **kwargs,
            )
        else:
            result = subprocess.run(
                [*runner, "test", flag, path],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.PIPE,
                text=True,
            )
        if result.returncode != 0:
            detail = (result.stderr or "").strip()
            suffix = f" ({detail})" if detail else ""
            raise WizardError(
                f"The engine service user '{display_user}' cannot {description} at {path}{suffix}. "
                f"Check permissions/ACLs for {cal_path}."
            )


def restart_native_engine(service_name=DEFAULT_SERVICE_NAME):
    cmd = ["systemctl", "restart", service_name]
    if hasattr(os, "geteuid") and os.geteuid() != 0 and shutil.which("sudo"):
        cmd = ["sudo", *cmd]
    subprocess.run(cmd, check=True)


def detect_deployment(args):
    """Resolve whether to target TrueNAS SCALE, Linux Docker, or Native Linux (systemd)."""
    mode_arg = getattr(args, "mode", "auto")
    explicit_install_dir = getattr(args, "install_dir", None)
    explicit_data_dir = getattr(args, "data_dir", None)
    service_name = getattr(args, "service_name", DEFAULT_SERVICE_NAME) or DEFAULT_SERVICE_NAME

    if mode_arg == "native" and explicit_install_dir:
        raise WizardError("--mode native cannot be combined with --install-dir.")
    if mode_arg == "docker" and explicit_data_dir:
        raise WizardError("--mode docker cannot be combined with --data-dir.")

    def _build_native():
        data_dir = resolve_native_data_dir(explicit_data_dir)
        service_active = is_systemd_service_active(service_name)
        if not service_active and not (data_dir / "node-identity.json").is_file():
            raise WizardError(
                f"Native Linux Playback Engine service '{service_name}' is not active and "
                f"{data_dir / 'node-identity.json'} was not found. Start it with "
                f"'sudo systemctl start {service_name}' or pass --data-dir."
            )
        return {
            "mode": "native",
            "label": "Native Linux (systemd)",
            "truenas": False,
            "docker": try_docker_prefix(),
            "data_dir": data_dir,
            "backups_dir": data_dir / "backups",
            "service_name": service_name,
            "service_user": detect_native_service_user(data_dir, service_name),
        }

    def _build_docker(truenas, docker_cmd=None, cid=None):
        docker_cmd = docker_cmd or docker_prefix()
        install_dir = find_install_dir(explicit_install_dir, truenas=truenas)
        cid = cid or find_engine_container(docker_cmd, truenas=truenas)
        if not cid:
            raise WizardError("Cadence Playback Engine container is not running. Start it first.")
        return {
            "mode": "truenas" if truenas else "docker",
            "label": "TrueNAS SCALE" if truenas else "Linux Docker",
            "truenas": truenas,
            "docker": docker_cmd,
            "install_dir": install_dir,
            "backups_dir": install_dir / "backups",
            "cid": cid,
        }

    if mode_arg == "native" or (mode_arg == "auto" and explicit_data_dir and not explicit_install_dir):
        return _build_native()

    if mode_arg == "docker" or (mode_arg == "auto" and explicit_install_dir):
        return _build_docker(is_truenas())

    # Auto-detection: TrueNAS -> running Docker container -> native Linux systemd
    if is_truenas():
        return _build_docker(True)

    docker_cmd = try_docker_prefix()
    if docker_cmd:
        cid = find_engine_container(docker_cmd, truenas=False)
        if cid:
            return _build_docker(False, docker_cmd=docker_cmd, cid=cid)

    native_data_dir = resolve_native_data_dir(None)
    if is_systemd_service_active(service_name) or (native_data_dir / "node-identity.json").is_file():
        return _build_native()

    raise WizardError(
        "Could not find a running Cadence Playback Engine (neither a native systemd service "
        f"'{service_name}' nor a Docker container). Start the engine first, or pass "
        "--mode native --data-dir <path> or --mode docker --install-dir <path>."
    )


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
    music_container_dir = None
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
            music_container_dir = PurePosixPath(dest)
            music_read_only = not bool(m.get("RW", True))
    return data_mount, music_host_dir, music_container_dir, music_read_only


def map_host_path_to_container(host_path, host_mount, container_mount):
    """Map a host path below the music bind mount to its in-container path."""
    try:
        relative = Path(host_path).relative_to(Path(host_mount))
    except ValueError:
        return None
    if not container_mount or not PurePosixPath(container_mount).is_absolute():
        return None
    return PurePosixPath(container_mount).joinpath(*relative.parts)


def configured_roots_containing(container_path, folders):
    """Return configured library roots that contain the given container path."""
    if not container_path:
        return []
    target = PurePosixPath(posixpath.normpath(str(container_path)))
    matches = []
    for folder in folders:
        root_raw = folder.get("path")
        if not root_raw:
            continue
        root = PurePosixPath(posixpath.normpath(str(root_raw)))
        if folder.get("online", True) and root.is_absolute() and (target == root or root in target.parents):
            matches.append(folder)
    return matches


def ensure_container_calibration_access(docker, container_id, container_dir, host_dir):
    """Check readability/traversal as the engine container's configured user."""
    checks = [
        ("-r", str(container_dir), "list the calibration directory"),
        ("-x", str(container_dir), "traverse the calibration directory"),
        ("-r", str(container_dir / "calibration-redbook-44k1-16.wav"), "read the WAV test track"),
        ("-r", str(container_dir / "calibration-dsd256.dsf"), "read the DSF test track"),
    ]
    for flag, path, description in checks:
        result = subprocess.run(
            [*docker, "exec", container_id, "test", flag, path],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if result.returncode != 0:
            raise WizardError(
                f"The engine container user cannot {description} at {path}. "
                f"Check UID/GID and ACL permissions for {host_dir}."
            )


def writable_container_library_roots(docker, container_id, folders):
    """Return online roots that the engine container user can list, traverse, and write."""
    writable = []
    for folder in folders:
        raw_path = folder.get("path")
        if not folder.get("online", True) or not raw_path:
            continue
        root = PurePosixPath(posixpath.normpath(str(raw_path)))
        if not root.is_absolute():
            continue
        checks = ("-r", "-x", "-w")
        if all(
            subprocess.run(
                [*docker, "exec", container_id, "test", flag, str(root)],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            ).returncode == 0
            for flag in checks
        ):
            writable.append(folder)
    return writable


def choose_container_library_root(folders):
    if not folders:
        return None
    if len(folders) == 1:
        return folders[0]
    labels = [f"{folder.get('displayName') or folder.get('id')} — {folder['path']}" for folder in folders]
    idx = prompt_choice("Select a writable library folder for temporary calibration tracks", labels, default_idx=0)
    return folders[idx]


def choose_calibration_target(docker, container_id, folders, music_host_dir, music_container_dir, music_read_only):
    """Prefer the existing /music target; otherwise select a writable configured container root."""
    if music_host_dir:
        host_dir = Path(music_host_dir) / CALIBRATION_SUBDIR
        container_dir = map_host_path_to_container(host_dir, music_host_dir, music_container_dir)
        matching = configured_roots_containing(container_dir, folders)
        root = max(
            matching,
            key=lambda folder: len(PurePosixPath(str(folder.get("path", ""))).parts),
            default=None,
        )
        if root and not music_read_only:
            return "host", host_dir, container_dir, root, []

    candidates = writable_container_library_roots(docker, container_id, folders)
    root = choose_container_library_root(candidates)
    if not root:
        return None, None, None, None, candidates
    container_dir = PurePosixPath(posixpath.normpath(str(root["path"]))) / CALIBRATION_SUBDIR
    return "container", None, container_dir, root, candidates


def create_container_calibration_dir(docker, container_id, container_dir):
    result = subprocess.run(
        [*docker, "exec", container_id, "mkdir", "-p", str(container_dir)],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        detail = result.stderr.strip() or result.stdout.strip()
        raise WizardError(f"Could not create calibration directory {container_dir} in the engine container: {detail}")


def container_file_sha256(docker, container_id, path):
    result = subprocess.run(
        [*docker, "exec", container_id, "sha256sum", str(path)],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        return None
    fields = result.stdout.split()
    return fields[0].lower() if fields else None


def write_host_file_to_container_atomic(docker, container_id, source_path, target_path, expected_digest):
    """Stream one generated file into a container-mounted SMB share without buffering it in RAM."""
    existing_digest = container_file_sha256(docker, container_id, target_path)
    if existing_digest is not None:
        if existing_digest != expected_digest.lower():
            raise WizardError(
                f"{target_path} already exists with different content; refusing to overwrite it."
            )
        print(f"  {target_path.name}: already present in the selected library folder, checksum matches")
        return False

    temporary_path = PurePosixPath(f"{target_path}.part")
    quoted_tmp = shlex.quote(str(temporary_path))
    quoted_target = shlex.quote(str(target_path))
    source_size = Path(source_path).stat().st_size
    command = (
        "set -e; "
        f"tmp={quoted_tmp}; trap 'rm -f -- \"$tmp\"' EXIT; "
        "cat > \"$tmp\"; "
        f"test \"$(stat -c %s -- \"$tmp\")\" = {shlex.quote(str(source_size))}; "
        f"mv -f -- \"$tmp\" {quoted_target}; "
        "trap - EXIT"
    )
    with open(source_path, "rb") as source:
        result = subprocess.run(
            [*docker, "exec", "-i", container_id, "sh", "-c", command],
            stdin=source,
            capture_output=True,
        )
    if result.returncode != 0:
        detail = result.stderr.decode("utf-8", "replace").strip()
        raise WizardError(f"Failed streaming {Path(source_path).name} to {target_path}: {detail}")
    actual_digest = container_file_sha256(docker, container_id, target_path)
    if actual_digest != expected_digest.lower():
        subprocess.run(
            [*docker, "exec", container_id, "rm", "-f", "--", str(target_path)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        raise WizardError(
            f"Checksum verification failed after copying {target_path} "
            f"(expected {expected_digest.lower()}, got {actual_digest or 'unavailable'})."
        )
    print(f"  Copied {Path(source_path).name} into {target_path.parent} ({source_size:,} bytes).")
    return True


def remove_container_calibration_tracks(docker, container_id, paths):
    paths = [str(path) for path in paths]
    if not paths:
        return
    result = subprocess.run(
        [*docker, "exec", container_id, "rm", "--", *paths],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        parent = PurePosixPath(paths[0]).parent
        raise WizardError(f"Could not remove calibration tracks from {parent}: {result.stderr.strip()}")
    for directory in sorted({str(PurePosixPath(path).parent) for path in paths}, key=len, reverse=True):
        subprocess.run(
            [*docker, "exec", container_id, "rmdir", "--ignore-fail-on-non-empty", directory],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )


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


def load_renderer_registry(raw_bytes, source):
    """Parse and validate a renderer profile registry before it can replace live data."""
    try:
        registry = json.loads(raw_bytes.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise WizardError(f"{source} is not valid UTF-8 JSON: {exc}") from exc
    if (not isinstance(registry, dict)
            or not isinstance(registry.get("profiles"), list)
            or not isinstance(registry.get("default_profile", {}), dict)):
        raise WizardError(f"{source} must be a JSON object with a profiles list and optional default_profile object.")
    return registry


def list_registry_backups(base_dir):
    backups_dir = Path(base_dir)
    if backups_dir.name != "backups":
        backups_dir = backups_dir / "backups"
    return sorted(backups_dir.glob("renderer-profiles.json.bak-*"), reverse=True)


def choose_registry_backup(backups):
    if not backups:
        raise WizardError("No renderer-profiles.json backups were found in the backups directory.")
    print("Available renderer profile backups:")
    for index, backup in enumerate(backups, 1):
        marker = " (latest; default)" if index == 1 else ""
        print(f"  {index}. {backup}{marker}")
    while True:
        raw = input("Select a backup to restore [1]: ").strip()
        if not raw:
            return backups[0]
        if raw.isdigit() and 1 <= int(raw) <= len(backups):
            return backups[int(raw) - 1]
        print(f"Please enter a number between 1 and {len(backups)}.")


def run_rollback(args):
    """Restore a validated profile backup for Docker/TrueNAS or native Linux (systemd)."""
    dep = detect_deployment(args)
    native = dep["mode"] == "native"
    backups_dir = dep["backups_dir"]
    backups = list_registry_backups(backups_dir)
    selected = choose_registry_backup(backups)
    backup_bytes = selected.read_bytes()
    load_renderer_registry(backup_bytes, f"Backup {selected}")

    if native:
        data_dir = dep["data_dir"]
        identity_bytes = read_native_file(data_dir / "node-identity.json")
        token_bytes = read_native_file(data_dir / "pairing-token")
        data_label = str(data_dir)
    else:
        docker = dep["docker"]
        cid = dep["cid"]
        identity_bytes = read_container_file(docker, cid, "/var/lib/cadence/node-identity.json")
        token_bytes = read_container_file(docker, cid, "/var/lib/cadence/pairing-token")
        data_label = "/var/lib/cadence"

    if not identity_bytes or not token_bytes:
        raise WizardError(f"Could not read node-identity.json or pairing-token from {data_label}.")
    identity = json.loads(identity_bytes.decode("utf-8"))
    client = EngineClient(
        "127.0.0.1", args.control_port, identity["engineId"], identity["libraryId"],
        token_bytes.decode("utf-8").strip(), use_tls=not args.http,
    )
    client.healthz()
    snapshot = client.snapshot()
    activity = ((snapshot or {}).get("playback") or {}).get("activity", "")
    if activity != "idle":
        raise WizardError(f"Engine is currently '{activity}'. Stop playback and wait 30 seconds before restoring.")

    print(f"Restoring validated backup: {selected}")
    if native:
        registry_path = dep["data_dir"] / "renderer-profiles.json"
        existing = read_native_file(registry_path)
    else:
        existing = read_container_file(dep["docker"], dep["cid"], "/var/lib/cadence/renderer-profiles.json")

    if existing:
        load_renderer_registry(existing, "Current renderer profile registry")
        if native:
            ensure_native_dir(backups_dir, mode=0o700, owner_from=dep["data_dir"])
        else:
            backups_dir.mkdir(parents=True, exist_ok=True)
        stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        safety_copy = backups_dir / f"renderer-profiles.json.bak-before-rollback-{stamp}"
        suffix = 1
        while safety_copy.exists():
            safety_copy = backups_dir / f"renderer-profiles.json.bak-before-rollback-{stamp}-{suffix}"
            suffix += 1
        if native:
            write_native_file_atomic(safety_copy, existing, owner_from=dep["data_dir"])
        else:
            safety_copy.write_bytes(existing)
        print(f"Current registry saved to: {safety_copy}")

    if native:
        write_native_file_atomic(dep["data_dir"] / "renderer-profiles.json", backup_bytes, owner_from=dep["data_dir"])
    else:
        write_container_file_atomic(dep["docker"], dep["cid"], "/var/lib/cadence/renderer-profiles.json", backup_bytes)
    print("  Profile registry restored atomically.")

    if prompt_yes_no("Restart Cadence Playback Engine now to activate the restored profile?", default=True):
        if native:
            restart_native_engine(dep["service_name"])
        else:
            restart_engine(dep["docker"], dep["install_dir"], truenas=dep["truenas"])
        print("  Engine restarted. The restored profile is now active.")
    else:
        print("  Skipped restart. Restart Cadence Playback Engine while idle to activate the restored profile.")
    return 0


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
        except (TimeoutError, socket.timeout) as exc:
            raise WizardError(
                f"Engine API '{operation}' timed out after {timeout}s waiting for a response."
            ) from exc
        finally:
            conn.close()

    def snapshot(self):
        return self.call("session.snapshot", protocol_version=1)

    def list_folders(self):
        data = self.call("folders.list", protocol_version=2) or {}
        return data.get("folders") or []

    def scan_folders(self, folder_id=None):
        payload = {"forceFull": False}
        if folder_id:
            payload["folderId"] = folder_id
        return self.call("folders.scan", protocol_version=2, payload=payload)

    def scan_status(self):
        return self.call("folders.scan.status", protocol_version=2) or {}

    def find_calibration_tracks(self):
        """Page through catalog.page to locate the two generated calibration tracks."""
        found = {}
        cursor = None
        dsd_titles = {gen_test_tracks.DSF_NAME.casefold(), Path(gen_test_tracks.DSF_NAME).stem.casefold()}
        wav_titles = {gen_test_tracks.WAV_NAME.casefold(), Path(gen_test_tracks.WAV_NAME).stem.casefold()}
        for _ in range(200):
            page = self.call("catalog.page", protocol_version=1, payload={"cursor": cursor, "limit": 200}) or {}
            for trk in page.get("tracks") or []:
                # Core's catalog projection is deliberately path-free. Scanner fallback titles
                # for these metadata-free test files are their filename stems (no extension).
                title = Path(str(trk.get("title") or "")).name.casefold()
                tid = trk.get("id")
                if not tid:
                    continue
                if title in dsd_titles:
                    found["dsd256"] = tid
                elif title in wav_titles:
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

    def play_track(self, track_id, timeout=PLAY_PRELOAD_TIMEOUT_SECONDS):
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
            timeout=timeout,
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
        "--cpus=1", "--memory=1g",
        "-v", f"{work_dir}:/capture:rw",
        tshark_image,
        "tshark", "-n", "-i", interface, "-f", bpf,
        "-a", f"duration:{duration}", "-w", f"/capture/{pcap_name}",
    ]
    return subprocess.Popen(cmd), pcap_path, container_name


def stop_capture_process(proc, docker, container_name):
    """Ask TShark to close its capture file, then force cleanup only if it remains alive."""
    if proc.poll() is not None:
        return

    if container_name:
        subprocess.run(
            [*docker, "kill", "--signal=INT", container_name],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    else:
        proc.send_signal(signal.SIGINT)

    try:
        proc.wait(timeout=10)
        return
    except subprocess.TimeoutExpired:
        pass

    if container_name:
        subprocess.run(
            [*docker, "stop", "--time", "3", container_name],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    else:
        proc.terminate()

    try:
        proc.wait(timeout=5)
        return
    except subprocess.TimeoutExpired:
        pass

    if container_name:
        subprocess.run(
            [*docker, "rm", "-f", container_name],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    proc.kill()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired as exc:
        raise WizardError("TShark capture process could not be stopped cleanly.") from exc


def combine_capture_streams(flows):
    """Combine payload and flow-control observations across matching media TCP sessions."""
    active = [rows for rows in flows.values() if any(row["length"] > 0 for row in rows)]
    if not active:
        raise WizardError("Capture has no sender payload for the selected renderer and media port.")

    combined = []
    for rows in active:
        rows.sort(key=lambda row: row["time"])
        start = next(row["time"] for row in rows if row["length"] > 0)
        combined.extend(row for row in rows if row["time"] >= start)
    return sorted(combined, key=lambda row: row["time"]), len(active)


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
        *docker, "run", "--rm", "--cpus=1", "--memory=1g",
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
    rows, active_count = combine_capture_streams(flows)
    if active_count > 1:
        print(f"  Aggregated sender payload and flow-control data from {active_count} media TCP streams.")
    return rows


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


def wait_for_scan_completion(client, timeout_seconds=SCAN_TIMEOUT_SECONDS):
    """Wait for the headless engine's queued/running scan to reach a terminal status."""
    deadline = time.monotonic() + timeout_seconds
    last_phase = None
    while True:
        status = client.scan_status()
        phase = str(status.get("status") or "").lower()
        if status.get("deferred"):
            raise WizardError("Library scan is deferred while playback is active or in cooldown; stop playback and retry.")
        if phase in ("completed", "failed"):
            return status
        if phase not in ("queued", "running"):
            raise WizardError(f"Unexpected library scan status '{phase or 'missing'}': {status}")
        if phase != last_phase:
            print(f"  Library scan status: {phase}.")
            last_phase = phase
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            processed = status.get("processed", "unknown")
            raise WizardError(
                f"Library scan did not finish within {timeout_seconds}s "
                f"(status={phase}, processed={processed})."
            )
        time.sleep(min(SCAN_POLL_INTERVAL_SECONDS, remaining))


def run_wizard(args):
    dep = detect_deployment(args)
    native = dep["mode"] == "native"
    truenas = dep["truenas"]
    docker = dep["docker"]
    backups_dir = dep["backups_dir"]
    print(f"\n[Step 1/7] Preflight checks ({dep['label']})...")

    local_tshark = shutil.which("tshark")
    if not local_tshark and not docker and not args.dry_run:
        raise WizardError(
            "tshark is not installed and Docker is unavailable. Install tshark first "
            "(Debian/Ubuntu: 'sudo apt install tshark'; Fedora/RHEL: 'sudo dnf install wireshark-cli'), "
            "then re-run."
        )

    if native:
        data_dir = dep["data_dir"]
        registry_display_path = str(data_dir / "renderer-profiles.json")
        id_bytes = read_native_file(data_dir / "node-identity.json")
        token_bytes = read_native_file(data_dir / "pairing-token")
        if not id_bytes or not token_bytes:
            raise WizardError(f"Could not read node-identity.json or pairing-token from {data_dir}.")
    else:
        install_dir = dep["install_dir"]
        cid = dep["cid"]
        registry_display_path = "/var/lib/cadence/renderer-profiles.json"
        data_mount, music_host_dir, music_container_dir, music_ro = inspect_container_mounts(docker, cid)
        if not data_mount:
            raise WizardError("Could not inspect /var/lib/cadence mount on the engine container.")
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
    if native:
        target_mode, cal_dir, container_cal_dir, scan_root, writable_roots = choose_native_calibration_target(folders)
    else:
        target_mode, cal_dir, container_cal_dir, scan_root, writable_roots = choose_calibration_target(
            docker, cid, folders, music_host_dir, music_container_dir, music_ro
        )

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
        [label for _, label in LINK_OPTIONS],
        default_idx=0,
    )
    link = LINK_OPTIONS[link_idx][0]

    if args.dry_run:
        print("\n[DRY RUN] Preflight and discovery succeeded. No tracks were generated, played, or merged.")
        if target_mode == "native":
            print(f"  Would generate tracks in: {cal_dir} (native Linux library folder)")
        elif target_mode == "host":
            print(f"  Would generate tracks in: {cal_dir} (host-mounted /music target)")
        elif target_mode == "container":
            print(f"  Would stage tracks locally and stream them into: {container_cal_dir}")
            print("  SMB I/O: approximately 360 MB written plus 360 MB read for checksum verification during this idle session.")
        else:
            roots = ", ".join(str(folder.get("path")) for folder in folders) or "(none)"
            print(f"  WARNING: no writable configured library folder is available for calibration. Roots: {roots}")
        if local_tshark:
            print(f"  Would capture {args.seconds}s DSD256 + {args.seconds}s Redbook using local tshark ({local_tshark}) on {interface} ({sender_ip} -> {renderer_ip}:{args.media_port})")
        elif docker:
            print(f"  Would capture {args.seconds}s DSD256 + {args.seconds}s Redbook using Docker ({args.tshark_image}) on {interface} ({sender_ip} -> {renderer_ip}:{args.media_port})")
        else:
            print("  WARNING: tshark is not installed and Docker is unavailable. Install tshark before running calibration.")
        print(f"  Would merge '{link}' profile for UDN '{udn}' into {registry_display_path}")
        print(f"  Would save the existing registry backup to: {backups_dir / 'renderer-profiles.json.bak-<UTC timestamp>'}")
        if scan_root:
            print(f"  Would scan configured library folder: {scan_root.get('path')} (id={scan_root.get('id')})")
            if not native:
                print(f"  Engine container path for tracks: {container_cal_dir}")
        return 0

    print("\n[Step 4/7] Generating deterministic quiet-tone calibration tracks & scanning library...")
    if not scan_root or not container_cal_dir or not target_mode:
        roots = ", ".join(str(folder.get("path")) for folder in folders) or "(none)"
        hint = (
            "Ensure one configured library folder is mounted read-write and accessible, then retry."
            if native else
            "Ensure the engine container user can write to one configured library, then retry."
        )
        raise WizardError(
            f"No writable online configured library folder is available for calibration. Roots: {roots}. "
            f"{hint} No tracks were generated."
        )
    print(f"  Calibration tracks will be indexed under configured folder {scan_root.get('path')}.")
    owned_tracks = []
    if target_mode in ("host", "native"):
        names = (gen_test_tracks.WAV_NAME, gen_test_tracks.DSF_NAME)
        existing_before = {name for name in names if (cal_dir / name).exists()}
        rc = gen_test_tracks.main(["--out-dir", str(cal_dir), "--seconds", "120"])
        if rc != 0:
            raise WizardError("Failed to generate or verify calibration test tracks.")
        owned_tracks = [cal_dir / name for name in names if name not in existing_before]
        if target_mode == "native":
            ensure_native_calibration_access(cal_dir, dep["service_user"])
        else:
            ensure_container_calibration_access(docker, cid, container_cal_dir, cal_dir)
    else:
        create_container_calibration_dir(docker, cid, container_cal_dir)
        with tempfile.TemporaryDirectory(prefix="cadence-calibration-stage-", dir=str(install_dir)) as stage:
            stage_dir = Path(stage)
            rc = gen_test_tracks.main(["--out-dir", str(stage_dir), "--seconds", "120"])
            if rc != 0:
                raise WizardError("Failed to generate or verify calibration test tracks.")
            checksums = gen_test_tracks.read_checksums(Path(__file__).with_name("checksums.txt"))
            try:
                for name in (gen_test_tracks.WAV_NAME, gen_test_tracks.DSF_NAME):
                    copied = write_host_file_to_container_atomic(
                        docker, cid, stage_dir / name, container_cal_dir / name, checksums[name]
                    )
                    if copied:
                        owned_tracks.append(container_cal_dir / name)
            except Exception:
                if owned_tracks:
                    try:
                        remove_container_calibration_tracks(docker, cid, owned_tracks)
                    except WizardError:
                        pass
                raise
            ensure_container_calibration_access(docker, cid, container_cal_dir, Path(scan_root["path"]))

    print(f"  Triggering incremental scan of configured folder {scan_root.get('path')}...")
    client.scan_folders(folder_id=scan_root.get("id"))
    scan_result = wait_for_scan_completion(client)
    print(
        f"  Library scan status: {scan_result.get('status')} "
        f"(processed={scan_result.get('processed', 'unknown')}, errors={scan_result.get('errorCount', 0)})."
    )
    tracks = client.find_calibration_tracks()
    if "dsd256" not in tracks or "redbook" not in tracks:
        scan_errors = scan_result.get("errors") or []
        error_hint = "; ".join(
            f"{item.get('path', '?')}: {item.get('message', 'scan error')}"
            for item in scan_errors[:3]
            if isinstance(item, dict)
        )
        scan_hint = f" Scan ended with status={scan_result.get('status')}, errorCount={scan_result.get('errorCount', 0)}."
        if error_hint:
            scan_hint += f" First scan errors: {error_hint}"
        target_label = str(cal_dir) if native else str(container_cal_dir)
        actor_label = f"service user '{dep['service_user']}'" if native else "engine container"
        raise WizardError(
            f"Calibration tracks not found in library catalog after scan (found: {list(tracks.keys())})."
            f"{scan_hint} Confirm the scan completed and the {actor_label} can read {target_label}."
        )
    if scan_result.get("status") == "failed":
        print(f"  Warning: scan completed with {scan_result.get('errorCount', 0)} error(s), but both calibration tracks were indexed.")
    print(f"  OK: Located calibration tracks in catalog (DSD256={tracks['dsd256']}, Redbook={tracks['redbook']}).")

    print("\n[Step 5/7] Running TShark capture + automated test playback (do not use Cadence while running)...")
    if not local_tshark:
        if not docker:
            raise WizardError("tshark is required for capture when Docker is unavailable.")
        print(f"  Local tshark not installed; using throwaway Docker container ({args.tshark_image}).")
    if supports_select and output_id:
        client.select_output(output_id)
    client.set_pacer(True)

    results = {}
    with tempfile.TemporaryDirectory(prefix="cadence-cal-") as tmp_dir:
        for fmt, rate, label in [("dsd256", 2_822_400, "DSD256 quiet tone"),
                                 ("redbook", 176_400, "Redbook 44.1/16 WAV quiet tone")]:
            print(f"\n  --- Capturing {label} for {args.seconds}s ---")
            capture_ceiling = args.seconds + PLAY_PRELOAD_TIMEOUT_SECONDS
            proc, pcap_path, cname = run_tshark_capture_and_extract(
                docker, args.tshark_image, interface, sender_ip, renderer_ip,
                args.media_port, capture_ceiling, tmp_dir, fmt, local_tshark=local_tshark,
            )
            capture_timeout = False
            try:
                time.sleep(2)  # Ensure TShark is listening before first TCP SYN.
                print("  Starting playback (preloading track into RAM; large DSD256 files may take up to 60s)...")
                client.play_track(tracks[fmt])
                print(f"  Playback started; capturing for {args.seconds}s...")
                try:
                    proc.wait(timeout=args.seconds)
                except subprocess.TimeoutExpired:
                    capture_timeout = True
            finally:
                try:
                    client.stop_playback()
                except Exception:
                    pass
                if proc.poll() is None:
                    stop_capture_process(proc, docker, cname)
            if capture_timeout:
                print("  TShark reached the requested capture window and was stopped gracefully.")
            elif proc.returncode != 0:
                if proc.returncode == 137:
                    raise WizardError(
                        "TShark was killed with exit status 137 before the capture completed. "
                        "The capture container now has a 1 GB limit; this status can indicate host or container "
                        "memory pressure. Check host memory availability and retry, or install host TShark."
                    )
                raise WizardError(f"TShark capture exited with status {proc.returncode}.")
            if not pcap_path.is_file() or pcap_path.stat().st_size == 0:
                raise WizardError("TShark did not produce a non-empty capture file.")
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
    if native:
        ensure_native_dir(backups_dir, mode=0o700, owner_from=dep["data_dir"])
    else:
        backups_dir.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    host_backup = backups_dir / f"renderer-profiles.json.bak-{stamp}"

    with tempfile.TemporaryDirectory(prefix="cadence-reg-") as reg_tmp:
        reg_file = Path(reg_tmp) / "renderer-profiles.json"
        if native:
            existing_bytes = read_native_file(dep["data_dir"] / "renderer-profiles.json")
        else:
            existing_bytes = read_container_file(docker, cid, "/var/lib/cadence/renderer-profiles.json")
        if existing_bytes:
            reg_file.write_bytes(existing_bytes)
            if native:
                write_native_file_atomic(host_backup, existing_bytes, owner_from=dep["data_dir"])
            else:
                host_backup.write_bytes(existing_bytes)
        _, action = calibrate.merge_profile_into_registry(
            reg_file, candidate, replace_existing=args.replace_existing
        )
        if native:
            write_native_file_atomic(dep["data_dir"] / "renderer-profiles.json", reg_file.read_bytes(), owner_from=dep["data_dir"])
        else:
            write_container_file_atomic(docker, cid, "/var/lib/cadence/renderer-profiles.json", reg_file.read_bytes())
    print(f"  OK: Profile '{candidate['profiles'][0]['id']}' ({action}) written to {registry_display_path}.")
    if host_backup.exists():
        print(f"  Backup saved to: {host_backup}")

    print("\n[Step 7/7] Apply & cleanup...")
    track_location = str(cal_dir) if target_mode in ("host", "native") else str(container_cal_dir)
    cleanup_prompt = (
        f"Remove {len(owned_tracks)} calibration track(s) created by this run from {track_location}?"
        if owned_tracks else "No new calibration track files were created; keep the existing matching files?"
    )
    if owned_tracks and not args.keep_tracks and prompt_yes_no(cleanup_prompt, default=True):
        try:
            if target_mode in ("host", "native"):
                for track_path in owned_tracks:
                    track_path.unlink(missing_ok=True)
                try:
                    cal_dir.rmdir()
                except OSError:
                    pass
            else:
                remove_container_calibration_tracks(docker, cid, owned_tracks)
            client.scan_folders(folder_id=scan_root.get("id"))
            cleanup_scan = wait_for_scan_completion(client)
            print(f"  Cleanup scan status: {cleanup_scan.get('status')}.")
            print("  Removed temporary calibration tracks.")
        except (WizardError, OSError, subprocess.CalledProcessError) as exc:
            print(f"  Warning: could not fully clean up calibration tracks: {exc}")
    if prompt_yes_no("Restart Cadence Playback Engine now to activate the new profile?", default=True):
        if native:
            restart_native_engine(dep["service_name"])
        else:
            restart_engine(docker, install_dir, truenas=truenas)
        print("  Engine restarted. The new profile is now active.")
    else:
        print("  Skipped restart. Restart Cadence Playback Engine while idle to activate the profile.")

    if host_backup.exists():
        print("\nRollback command (if needed):")
        if native:
            if dep["data_dir"] == DEFAULT_NATIVE_DATA_DIR and dep["service_name"] == DEFAULT_SERVICE_NAME:
                print("  sh ./calibrate-renderer.sh --rollback")
            else:
                print(
                    f"  sh ./calibrate-renderer.sh --rollback --mode native "
                    f"--data-dir '{dep['data_dir']}' --service-name '{dep['service_name']}'"
                )
        else:
            print(f"  sh ./calibrate-renderer.sh --rollback --install-dir '{install_dir}'")
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--mode", choices=("auto", "native", "docker"), default="auto",
                    help="deployment mode: auto-detect, native Linux systemd, or Docker/TrueNAS")
    ap.add_argument("--install-dir", default=None, help="Docker/TrueNAS installation directory containing .env & compose.yml")
    ap.add_argument("--data-dir", default=None, help="native Linux engine data directory (default: CADENCE_APP_DATA_DIR or /var/lib/cadence)")
    ap.add_argument("--service-name", default=DEFAULT_SERVICE_NAME, help="native Linux systemd service name")
    ap.add_argument("--control-port", type=int, default=DEFAULT_CONTROL_PORT)
    ap.add_argument("--media-port", type=int, default=DEFAULT_MEDIA_PORT)
    ap.add_argument("--seconds", type=int, default=90, help="capture duration per track (45-600s, default 90)")
    ap.add_argument("--tshark-image", default=DEFAULT_TSHARK_IMAGE, help="Docker image providing tshark")
    ap.add_argument("--replace-existing", action="store_true", help="update existing UDN profile if present")
    ap.add_argument("--keep-tracks", action="store_true", help="keep generated calibration tracks after completion")
    ap.add_argument("--http", action="store_true", help="use plaintext HTTP instead of HTTPS for local control API")
    ap.add_argument("--dry-run", action="store_true", help="run preflight and discovery without modifying anything")
    ap.add_argument("--rollback", action="store_true", help="restore a validated renderer profile backup")
    args = ap.parse_args(argv)
    if not args.rollback and not 45 <= args.seconds <= 600:
        print("Error: --seconds must be between 45 and 600.", file=sys.stderr)
        return 2
    try:
        if args.rollback:
            return run_rollback(args)
        return run_wizard(args)
    except (WizardError, ValueError, OSError, subprocess.CalledProcessError, KeyboardInterrupt) as exc:
        print(f"\nCalibration aborted: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
