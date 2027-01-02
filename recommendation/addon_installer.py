"""Guided on-demand AI capability pack detection and installer.

Runs user-initiated installation jobs for Whisper large-v3 (CUDA), Ollama + Qwen 7B,
MERT/CLAP acoustic extractors (PyTorch CUDA), and Essentia (WSL2 Ubuntu-24.04).
Nothing runs automatically at startup; all jobs execute at BELOW_NORMAL priority.
"""
from collections import deque
from dataclasses import dataclass, field
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time
from urllib.error import URLError
from urllib.request import Request, urlopen

from llm_intent import is_openai_compatible_url, openai_base_url

WHISPER_REPO_ID = "Systran/faster-whisper-large-v3"
WHISPER_REVISION = "edaa852ec7e145841d8ffdb056a99866b5f0a478"
OLLAMA_DEFAULT_URL = "http://127.0.0.1:11434"
OLLAMA_DEFAULT_MODEL = "qwen2.5:7b"
OLLAMA_INSTALLER_URL = "https://ollama.com/download/OllamaSetup.exe"
MERT_REPO_ID = "m-a-p/MERT-v1-95M"
CLAP_REPO_ID = "laion/larger_clap_music"
ESSENTIA_VERSION = "essentia-tensorflow==2.1b6.dev1389"
ESSENTIA_VOICE_PB_SHA256 = "b734bca3fc99257cf0088211b44bd36e8a26fbb1f9ce67e1e97d39f188094b0a"
ESSENTIA_VOICE_PB_URL = (
    "https://essentia.upf.edu/models/classifiers/voice_instrumental/"
    "voice_instrumental-musicnn-msd-2.pb"
)

WHISPER_CUDA_PACKAGES = [
    "faster-whisper==1.2.1",
    "ctranslate2==4.9.3",
    "nvidia-cublas-cu12==12.9.2.10",
    "nvidia-cudnn-cu12==9.29.0.40",
    "nvidia-cuda-nvrtc-cu12==12.9.86",
]

ACOUSTIC_GPU_PACKAGES = [
    "transformers>=4.46.0,<5.0.0",
    "nnAudio>=0.3.3",
    "einops>=0.8.0",
    "scipy>=1.14.0",
]

SEARXNG_SETTINGS_HEADER = "# cadence-searxng-settings: v4"

_MANAGED_ENGINES = {
    "wikipedia": {"disabled": "false", "display_type": '["infobox", "list"]'},
    "wikidata": {"disabled": "false", "display_type": '["infobox", "list"]'},
    "bing": {"disabled": "false"},
    "brave": {"disabled": "false"},
    "qwant": {"disabled": "false"},
    "yahoo": {"disabled": "false"},
    "google": {"disabled": "true"},
    "google cse": {"disabled": "true"},
    "google cse images": {"disabled": "true"},
    "duckduckgo": {"disabled": "true"},
    "duckduckgo web": {"disabled": "true"},
    "startpage": {"disabled": "true"},
    "startpage news": {"disabled": "true"},
    "startpage images": {"disabled": "true"},
}


def render_searxng_settings(secret_key: str) -> str:
    return merge_searxng_settings("", default_secret=secret_key)


def merge_searxng_settings(existing_text: str, *, default_secret: str | None = None) -> str:
    """Non-destructively merge Cadence's SearXNG settings while preserving user customizations."""
    import secrets
    import yaml

    try:
        cfg = yaml.safe_load(existing_text)
    except yaml.YAMLError as exc:
        raise ValueError("Invalid SearXNG YAML, leaving settings untouched") from exc
    if cfg is None:
        cfg = {}
    if not isinstance(cfg, dict):
        raise ValueError("Expected a SearXNG settings mapping")
    for key in ("general", "server", "search", "outgoing"):
        if not isinstance(cfg.setdefault(key, {}), dict):
            raise ValueError(f"Expected mapping for {key}")
    cfg.setdefault("use_default_settings", True)
    cfg["general"].setdefault("contact_url", "https://github.com/matbhuvi-tech/Cadence")
    if not cfg["server"].get("secret_key"):
        cfg["server"]["secret_key"] = default_secret or secrets.token_hex(32)
    cfg["server"].setdefault("limiter", False)
    formats = cfg["search"].setdefault("formats", [])
    if not isinstance(formats, list):
        raise ValueError("Expected a list of search formats")
    formats.extend(fmt for fmt in ("html", "json") if fmt not in formats)
    cfg["outgoing"].setdefault("request_timeout", 4.0)
    cfg["outgoing"].setdefault("max_request_timeout", 6.0)
    engines = cfg.setdefault("engines", [])
    if not isinstance(engines, list) or any(not isinstance(row, dict) for row in engines):
        raise ValueError("Expected a list of search engines")
    for name, overrides in _MANAGED_ENGINES.items():
        matching = [row for row in engines if row.get("name") == name]
        if not matching:
            matching = [{"name": name}]
            engines.extend(matching)
        for row in matching:
            row.update({key: yaml.safe_load(value) for key, value in overrides.items()})
    return SEARXNG_SETTINGS_HEADER + "\n" + yaml.safe_dump(cfg, sort_keys=False, allow_unicode=True)


def ensure_searxng_settings(settings: Path) -> bool:
    """Create or non-destructively upgrade settings.yml to the current curated profile."""
    settings.parent.mkdir(parents=True, exist_ok=True)
    existing_text = settings.read_text(encoding="utf-8") if settings.is_file() else ""
    merged = merge_searxng_settings(existing_text)
    if existing_text == merged:
        return False
    if existing_text and not existing_text.startswith(SEARXNG_SETTINGS_HEADER):
        backup = settings.with_suffix(".yml.pre-v4")
        if not backup.exists():
            backup.write_bytes(settings.read_bytes())
    temporary = settings.with_suffix(".yml.tmp")
    temporary.write_text(merged, encoding="utf-8")
    temporary.replace(settings)
    return True


def _restart_managed_searxng() -> None:
    docker = shutil.which("docker")
    if not docker:
        return
    try:
        subprocess.run(
            [docker, "--context", "desktop-linux", "restart", "cadence-searxng"],
            capture_output=True,
            timeout=15,
            creationflags=_win_creationflags(),
        )
    except (OSError, subprocess.SubprocessError):
        pass


def search_ready():
    try:
        with urlopen("http://127.0.0.1:18787/healthz", timeout=1) as response:
            return response.read(64).strip() == b"OK"
    except OSError:
        return False


PACK_ORDER = ("core", "whisper_cuda", "ollama_qwen", "searxng", "acoustic_gpu", "essentia_wsl")
RESTART_EXIT_CODE = 42
MAX_LOG_LINES = 200


def _win_creationflags() -> int:
    if os.name == "nt":
        return 0x08000000 | 0x00004000  # CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
    return 0


def _online_env() -> dict[str, str]:
    env = dict(os.environ)
    env.pop("HF_HUB_OFFLINE", None)
    env["PIP_DISABLE_PIP_VERSION_CHECK"] = "1"
    return env


def atomic_write_json(path: Path, data: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + ".tmp")
    with tmp.open("w", encoding="utf8") as fh:
        json.dump(data, fh, indent=2)
        fh.flush()
        os.fsync(fh.fileno())
    os.replace(tmp, path)


def read_json_dict(path: Path) -> dict:
    if not path.is_file():
        return {}
    try:
        data = json.loads(path.read_text(encoding="utf8"))
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def _sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def _detect_gpu() -> dict:
    info = {"present": False, "name": None, "vram_mib": None}
    smi = shutil.which("nvidia-smi")
    if not smi:
        return info
    try:
        res = subprocess.run(
            [smi, "--query-gpu=name,memory.total", "--format=csv,noheader,nounits"],
            capture_output=True,
            text=True,
            timeout=5,
            creationflags=_win_creationflags(),
        )
        if res.returncode == 0 and res.stdout.strip():
            line = res.stdout.strip().splitlines()[0]
            parts = [p.strip() for p in line.split(",")]
            info["present"] = True
            info["name"] = parts[0] if parts else "NVIDIA GPU"
            if len(parts) > 1 and parts[1].isdigit():
                info["vram_mib"] = int(parts[1])
    except (OSError, subprocess.SubprocessError):
        pass
    return info


def _detect_ram_gib() -> float | None:
    if os.name == "nt":
        try:
            import ctypes

            class MEMORYSTATUSEX(ctypes.Structure):
                _fields_ = [
                    ("dwLength", ctypes.c_ulong),
                    ("dwMemoryLoad", ctypes.c_ulong),
                    ("ullTotalPhys", ctypes.c_ulonglong),
                    ("ullAvailPhys", ctypes.c_ulonglong),
                    ("ullTotalPageFile", ctypes.c_ulonglong),
                    ("ullAvailPageFile", ctypes.c_ulonglong),
                    ("ullTotalVirtual", ctypes.c_ulonglong),
                    ("ullAvailVirtual", ctypes.c_ulonglong),
                    ("ullAvailExtendedVirtual", ctypes.c_ulonglong),
                ]

            stat = MEMORYSTATUSEX()
            stat.dwLength = ctypes.sizeof(stat)
            if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(stat)):
                return round(stat.ullTotalPhys / (1024 ** 3), 1)
        except Exception:
            return None
    return None


def _detect_disk_free_gib(data_dir: Path) -> float | None:
    target = data_dir
    while not target.exists() and target.parent != target:
        target = target.parent
    try:
        usage = shutil.disk_usage(target)
        return round(usage.free / (1024 ** 3), 1)
    except OSError:
        return None


def _detect_wsl() -> dict:
    info = {"available": False, "ubuntu_installed": False, "essentia_ready": False}
    if os.name != "nt":
        return info
    wsl = shutil.which("wsl")
    if not wsl:
        return info
    try:
        res = subprocess.run(
            [wsl, "-l", "-q"],
            capture_output=True,
            timeout=5,
            creationflags=_win_creationflags(),
        )
        if res.returncode == 0:
            info["available"] = True
            # wsl -l -q outputs UTF-16LE on Windows
            raw = res.stdout
            try:
                text = raw.decode("utf-16-le") if b"\x00" in raw else raw.decode("utf-8", "ignore")
            except Exception:
                text = raw.decode("utf-8", "ignore")
            distros = [line.strip().strip("\x00") for line in text.splitlines() if line.strip()]
            info["ubuntu_installed"] = any(d.lower() == "ubuntu-24.04" for d in distros)
            if info["ubuntu_installed"]:
                check = subprocess.run(
                    [wsl, "-d", "Ubuntu-24.04", "--", "bash", "-lc", "test -x ~/.cadence-essentia/bin/python"],
                    capture_output=True,
                    timeout=10,
                    creationflags=_win_creationflags(),
                )
                info["essentia_ready"] = check.returncode == 0
    except (OSError, subprocess.SubprocessError):
        pass
    return info


def _detect_ollama(url: str = OLLAMA_DEFAULT_URL) -> dict:
    if is_openai_compatible_url(url):
        info = {"installed": False, "running": False, "models": [], "url": url, "backend": "openai"}
        try:
            req = Request(f"{openai_base_url(url)}/models", method="GET")
            with urlopen(req, timeout=2.5) as resp:
                data = json.loads(resp.read().decode("utf8"))
                info["running"] = True
                info["installed"] = True
                info["models"] = [
                    str(m.get("id", "")) for m in (data.get("data") or []) if isinstance(m, dict) and m.get("id")
                ]
        except (URLError, OSError, ValueError):
            pass
        return info

    info = {"installed": bool(shutil.which("ollama")), "running": False, "models": [], "url": url, "backend": "ollama"}
    try:
        req = Request(f"{url.rstrip('/')}/api/tags", method="GET")
        with urlopen(req, timeout=2.5) as resp:
            data = json.loads(resp.read().decode("utf8"))
            info["running"] = True
            info["installed"] = True
            info["models"] = [
                str(m.get("name", "")) for m in (data.get("models") or []) if isinstance(m, dict) and m.get("name")
            ]
    except (URLError, OSError, ValueError):
        pass
    return info


def detect_hardware(data_dir: Path, ollama_url: str = OLLAMA_DEFAULT_URL) -> dict:
    return {
        "gpu": _detect_gpu(),
        "ram_gib": _detect_ram_gib(),
        "disk_free_gib": _detect_disk_free_gib(data_dir),
        "wsl": _detect_wsl(),
        "ollama": _detect_ollama(ollama_url),
        "python": sys.executable,
    }


def _module_installed(name: str) -> bool:
    try:
        return importlib.util.find_spec(name) is not None
    except Exception:
        return False


def _ollama_has_model(models: list[str], model_name: str) -> bool:
    target = (model_name or "").strip().lower()
    if not target:
        return False
    base = target.split(":", 1)[0]
    has_tag = ":" in target
    for raw in models:
        cand = str(raw or "").strip().lower()
        if not cand:
            continue
        if cand == target:
            return True
        if not has_tag and cand.startswith(f"{base}:"):
            return True
        if cand.startswith(f"{base}:7b"):
            return True
    return False


def _torch_has_cuda_spec() -> bool:
    """Check whether installed torch includes CUDA support without importing torch."""
    import re

    try:
        spec = importlib.util.find_spec("torch")
    except Exception:
        return False
    if spec is None:
        return False
    locations = list(spec.submodule_search_locations or [])
    if not locations and spec.origin:
        locations = [str(Path(spec.origin).parent)]
    for loc in locations:
        version_py = Path(loc) / "version.py"
        if not version_py.is_file():
            continue
        try:
            text = version_py.read_text(encoding="utf8", errors="ignore")
        except OSError:
            continue
        match = re.search(r"""^\s*cuda\s*(?::[^=]+)?=\s*(['"])([^'"]+)\1""", text, re.MULTILINE)
        if match and match.group(2).strip() and match.group(2).strip().lower() != "none":
            return True
    return False


def _hf_repo_cached(cache_root: Path, repo_id: str) -> bool:
    repo_dir_name = "models--" + repo_id.replace("/", "--")
    roots = [
        Path(cache_root) / "hub" / repo_dir_name / "snapshots",
        Path.home() / ".cache" / "huggingface" / "hub" / repo_dir_name / "snapshots",
    ]
    marker_names = ("config.json", "model.bin", "pytorch_model.bin")
    for snaps_dir in roots:
        if not snaps_dir.is_dir():
            continue
        try:
            for snap in snaps_dir.iterdir():
                if not snap.is_dir():
                    continue
                if any((snap / name).is_file() for name in marker_names):
                    return True
                if any(snap.glob("*.safetensors")):
                    return True
        except OSError:
            continue
    return False


def managed_search_state():
    """Inspect the Cadence container without starting Docker or the service."""
    docker = shutil.which("docker")
    if not docker:
        return "Unavailable"
    try:
        result = subprocess.run(
            [docker, "--context", "desktop-linux", "inspect", "--type", "container", "cadence-searxng"],
            capture_output=True, timeout=3, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        if result.returncode:
            return "Not Installed" if b"no such" in result.stderr.lower() else "Unavailable"
        info = json.loads(result.stdout)[0]
        ports = info["HostConfig"]["PortBindings"] or {}
        if ((info["Config"].get("Labels") or {}).get("cadence.search") != "1"
                or ports.get("8080/tcp") != [{"HostIp": "127.0.0.1", "HostPort": "18787"}]):
            return "Conflict"
        return "Running" if info["State"]["Running"] else "Stopped"
    except (OSError, subprocess.TimeoutExpired, ValueError, KeyError, IndexError, TypeError):
        return "Unavailable"


def search_status(data_dir, cfg):
    if cfg.get("searxng") is False:
        return "Disabled"
    if "searxng" not in cfg and not (data_dir / "searxng" / "settings.yml").is_file():
        return "Not Installed"
    state = managed_search_state()
    if state == "Running":
        return "Installed" if search_ready() else "Unavailable"
    return state


def restore_search(data_dir, path, cfg):
    # Only recover prior Cadence installs. A missing flag alone is not consent.
    if not cfg or cfg.get("searxng") is False:
        return
    settings = data_dir / "searxng" / "settings.yml"
    if not settings.is_file():
        return
    state = managed_search_state()
    if state not in ("Running", "Stopped"):
        return
    if "searxng" not in cfg:
        latest = read_json_dict(path)
        if latest and "searxng" not in latest:
            latest["searxng"] = True
            try:
                atomic_write_json(path, latest)
            except OSError:
                return
            cfg["searxng"] = True
    if cfg.get("searxng"):
        try:
            upgraded = ensure_searxng_settings(settings)
        except (OSError, ValueError):
            upgraded = False
        if upgraded and state == "Running":
            _restart_managed_searxng()


def check_installed_packs(data_dir: Path) -> dict[str, bool]:
    """Fast installation status check for optional AI packs (used by NSIS setup)."""
    data_path = Path(data_dir)
    cfg = read_json_dict(data_path / "config.json")
    llm_model = cfg.get("llm_model") or OLLAMA_DEFAULT_MODEL
    ollama_url = cfg.get("llm_url") or OLLAMA_DEFAULT_URL
    ollama = _detect_ollama(ollama_url)
    hf_cache = data_path / "models" / "hf_cache"
    whisper_ok = (
        _module_installed("faster_whisper")
        and _module_installed("ctranslate2")
        and _has_whisper_model(data_path, cfg)
    )
    ollama_ok = bool(ollama["running"]) and _ollama_has_model(ollama["models"], llm_model)
    acoustic_ok = (
        _torch_has_cuda_spec()
        and all(_module_installed(m) for m in ("transformers", "nnAudio", "einops", "scipy"))
        and _hf_repo_cached(hf_cache, MERT_REPO_ID)
        and _hf_repo_cached(hf_cache, CLAP_REPO_ID)
    )
    essentia_ok = bool(_detect_wsl()["essentia_ready"]) and _has_voice_pb(data_path)
    return {
        "whisper_cuda": whisper_ok,
        "ollama_qwen": ollama_ok,
        "searxng": search_status(data_path, cfg) in ("Installed", "Stopped"),
        "acoustic_gpu": acoustic_ok,
        "essentia_wsl": essentia_ok,
    }


def _existing_hf_whisper_dir() -> Path | None:
    candidate = (
        Path.home()
        / ".cache"
        / "huggingface"
        / "hub"
        / "models--Systran--faster-whisper-large-v3"
        / "snapshots"
        / WHISPER_REVISION
    )
    if candidate.is_dir() and (candidate / "model.bin").is_file():
        return candidate
    return None


def _has_whisper_model(data_dir: Path, config: dict) -> bool:
    configured = config.get("model")
    if configured and Path(configured).is_dir() and (Path(configured) / "model.bin").is_file():
        return True
    managed = data_dir / "models" / "whisper-large-v3"
    if managed.is_dir() and (managed / "model.bin").is_file():
        return True
    return _existing_hf_whisper_dir() is not None


def _find_local_voice_pb() -> Path | None:
    here = Path(__file__).resolve().parent
    for rel in ("voice.pb", "tamil60/voice.pb", "tamil_collection/voice.pb"):
        candidate = here / rel
        if not candidate.is_file():
            continue
        try:
            if _sha256_file(candidate) == ESSENTIA_VOICE_PB_SHA256:
                return candidate
        except OSError:
            continue
    return None


def _has_voice_pb(data_dir: Path) -> bool:
    path = data_dir / "collection" / "voice.pb"
    if not path.is_file():
        return False
    try:
        return _sha256_file(path) == ESSENTIA_VOICE_PB_SHA256
    except OSError:
        return False


@dataclass
class PackJobState:
    state: str = "idle"  # idle | running | installed | failed | action_required
    progress: str = ""
    error: str | None = None
    logs: deque = field(default_factory=lambda: deque(maxlen=MAX_LOG_LINES))
    updated_at: float = field(default_factory=time.time)
    on_log: object = None

    def append(self, line: str) -> None:
        text = line.rstrip("\r\n")
        if text:
            self.logs.append(text)
            self.progress = text
            self.updated_at = time.time()
            if callable(self.on_log):
                self.on_log(text)

    def to_dict(self) -> dict:
        return {
            "state": self.state,
            "progress": self.progress,
            "error": self.error,
            "logs": list(self.logs),
            "updated_at": self.updated_at,
        }


class AddonManager:
    """Thread-safe manager for inspecting and installing optional AI packs."""

    def __init__(self, data_dir: Path, config_path: Path, on_restart=None):
        self.data_dir = Path(data_dir)
        self.config_path = Path(config_path)
        self.on_restart = on_restart
        self._lock = threading.Lock()
        self._jobs: dict[str, PackJobState] = {pack_id: PackJobState() for pack_id in PACK_ORDER}
        self._threads: dict[str, threading.Thread] = {}
        self._cached_hw: dict | None = None

    def hardware(self, refresh: bool = False) -> dict:
        if refresh or self._cached_hw is None:
            cfg = read_json_dict(self.config_path)
            self._cached_hw = detect_hardware(self.data_dir, cfg.get("llm_url") or OLLAMA_DEFAULT_URL)
        return self._cached_hw

    def pack_statuses(self, refresh_hw: bool = False) -> list[dict]:
        cfg = read_json_dict(self.config_path)
        search = search_status(self.data_dir, cfg)
        if search == "Installed" and "searxng" not in cfg:
            search = "Disabled"
        hw = self.hardware(refresh=refresh_hw)
        ollama_models = hw["ollama"]["models"]
        llm_model = cfg.get("llm_model") or OLLAMA_DEFAULT_MODEL
        has_qwen = _ollama_has_model(ollama_models, llm_model)
        whisper_ready = _module_installed("faster_whisper") and _has_whisper_model(self.data_dir, cfg)
        acoustic_ready = (
            _module_installed("torch")
            and _module_installed("transformers")
            and _module_installed("nnAudio")
            and _module_installed("einops")
            and _module_installed("scipy")
        )
        essentia_ready = bool(hw["wsl"]["essentia_ready"]) and _has_voice_pb(self.data_dir)

        definitions = [
            {
                "id": "core",
                "title": "Core Search, Sync & More-Like-This",
                "description": "Catalogue sync, strict bilingual search, history rediscovery, feedback, and acoustic index serving.",
                "size_hint": "Bundled",
                "installed": True,
                "enabled": True,
                "can_install": False,
                "requirements": "None",
            },
            {
                "id": "whisper_cuda",
                "title": "Voice Search (Whisper large-v3 + CUDA)",
                "description": "On-device Tamil/English speech recognition using Systran Whisper large-v3 with NVIDIA CUDA FP16.",
                "size_hint": "~4.5 GB download",
                "installed": whisper_ready,
                "enabled": whisper_ready and bool(cfg.get("model")),
                "can_install": True,
                "requirements": "NVIDIA GPU recommended (8+ GB VRAM)",
            },
            {
                "id": "ollama_qwen",
                "title": (
                    "Natural Language Understanding (Local OpenAI API)"
                    if is_openai_compatible_url(cfg.get("llm_url") or OLLAMA_DEFAULT_URL)
                    else "Natural Language Understanding (Ollama)"
                ),
                "description": f"Local Tamil and English query parsing and enrichment using {llm_model}.",
                "size_hint": "Model size depends on your selection",
                "installed": has_qwen and hw["ollama"]["running"],
                "enabled": has_qwen and bool(cfg.get("llm_model")),
                "can_install": True,
                "requirements": (
                    f"Local OpenAI-compatible server running on {cfg.get('llm_url') or OLLAMA_DEFAULT_URL}"
                    if is_openai_compatible_url(cfg.get("llm_url") or OLLAMA_DEFAULT_URL)
                    else "Ollama running locally on 127.0.0.1:11434"
                ),
            },
            {
                "id": "searxng",
                "title": "SearXNG soundtrack search",
                "description": "Find Wikipedia film titles with or without Qwen. Sends album, song title and composer search terms to external search engines when local discovery fails.",
                "size_hint": "Docker image",
                "installed": search in ("Installed", "Stopped"),
                "search_state": search,
                "enabled": bool(cfg.get("searxng")),
                "can_install": search != "Conflict",
                "requirements": "Docker Desktop running Linux containers",
            },
            {
                "id": "acoustic_gpu",
                "title": "Acoustic Similarity Worker (MERT + CLAP)",
                "description": "Installs PyTorch CUDA and caches MERT-v1-95M & LAION CLAP Music models for automatic More-Like-This indexing.",
                "size_hint": "~3.8 GB download",
                "installed": acoustic_ready,
                "enabled": acoustic_ready and bool(cfg.get("audio_worker_enabled", False)),
                "can_install": True,
                "requirements": "NVIDIA GPU with CUDA",
            },
            {
                "id": "essentia_wsl",
                "title": "Vocal & Passage Analysis (Essentia via WSL2)",
                "description": "Sets up ~/.cadence-essentia inside WSL2 Ubuntu-24.04 with verified voice.pb classifier.",
                "size_hint": "~1.2 GB inside WSL2",
                "installed": essentia_ready,
                "enabled": essentia_ready,
                "can_install": True,
                "requirements": "WSL2 with Ubuntu-24.04",
            },
        ]

        with self._lock:
            for item in definitions:
                job = self._jobs[item["id"]]
                item["job"] = job.to_dict()
        return definitions

    def job_status(self, pack_id: str) -> dict:
        if pack_id not in PACK_ORDER:
            raise ValueError(f"Unknown addon pack: {pack_id}")
        with self._lock:
            return self._jobs[pack_id].to_dict()

    def start_install(self, pack_id: str) -> dict:
        if pack_id not in PACK_ORDER or pack_id == "core":
            raise ValueError(f"Pack '{pack_id}' is not installable")
        with self._lock:
            job = self._jobs[pack_id]
            if job.state == "running":
                return {"started": False, "reason": "already_running", "job": job.to_dict()}
            job.state = "running"
            job.error = None
            job.logs.clear()
            job.append(f"Starting setup for {pack_id}...")
            thread = threading.Thread(target=self._run_job, args=(pack_id,), daemon=True)
            self._threads[pack_id] = thread
            thread.start()
            return {"started": True, "job": job.to_dict()}

    def _run_subprocess(self, job: PackJobState, cmd: list[str], env: dict[str, str] | None = None) -> None:
        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
            env=env or _online_env(),
            creationflags=_win_creationflags(),
        )
        assert proc.stdout is not None
        for line in proc.stdout:
            job.append(line)
        code = proc.wait()
        if code != 0:
            raise RuntimeError(f"Command exited with code {code}: {' '.join(cmd[:4])}")

    def _update_config(self, updates: dict) -> None:
        cfg = read_json_dict(self.config_path)
        cfg.update(updates)
        atomic_write_json(self.config_path, cfg)

    def _run_job(self, pack_id: str) -> None:
        with self._lock:
            job = self._jobs[pack_id]
        try:
            if pack_id == "whisper_cuda":
                self._install_whisper_cuda(job)
            elif pack_id == "ollama_qwen":
                self._install_ollama_qwen(job)
            elif pack_id == "searxng":
                self._install_search(job)
            elif pack_id == "acoustic_gpu":
                self._install_acoustic_gpu(job)
            elif pack_id == "essentia_wsl":
                self._install_essentia_wsl(job)
            if job.state == "running":
                job.state = "installed"
                job.append("Done. Restart the Recommendation Engine to apply changes.")
            self._cached_hw = None
        except Exception as exc:
            job.state = "failed"
            job.error = str(exc)
            job.append(f"ERROR: {exc}")

    def _install_search(self, job):
        docker = shutil.which("docker")
        if not docker:
            raise RuntimeError("Install and start Docker Desktop with Linux containers, then retry SearXNG.")
        name = "cadence-searxng"
        cmd = [docker, "--context", "desktop-linux"]
        self._run_subprocess(job, cmd + ["version"])
        settings = self.data_dir / "searxng" / "settings.yml"
        settings_updated = ensure_searxng_settings(settings)
        exists = subprocess.run(cmd + ["inspect", "--type", "container", name],
                                capture_output=True, timeout=15)
        if exists.returncode == 0:
            info = json.loads(exists.stdout)[0]
            if (info["Config"].get("Labels") or {}).get("cadence.search") != "1":
                raise RuntimeError("Container name already in use")
            action = "restart" if settings_updated else "start"
            self._run_subprocess(job, cmd + [action, name])
        else:
            self._run_subprocess(job, cmd + [
                "run", "-d", "--name", name, "--label", "cadence.search=1",
                "--restart", "unless-stopped", "--cpus", "1", "--memory", "768m",
                "-p", "127.0.0.1:18787:8080", "-v", f"{settings.resolve()}:/etc/searxng/settings.yml:ro",
                "docker.io/searxng/searxng@sha256:65fbc80818551d6709ec3e231a4c33fa10fa51102be750fae1cffa0f5d29103b"])
        for _ in range(45):
            if search_ready():
                self._update_config({"searxng": True})
                return
            time.sleep(1)
        raise RuntimeError("Check Docker Desktop and cadence-searxng logs, then retry.")

    def _install_whisper_cuda(self, job: PackJobState) -> None:
        if _module_installed("faster_whisper") and _module_installed("ctranslate2"):
            job.append("Reusing existing faster-whisper and CUDA runtime packages.")
        else:
            job.append("Installing faster-whisper and NVIDIA CUDA 12 runtime wheels...")
            self._run_subprocess(job, [sys.executable, "-m", "pip", "install", "--upgrade", *WHISPER_CUDA_PACKAGES])
        configured = read_json_dict(self.config_path).get("model")
        existing_hf = _existing_hf_whisper_dir()
        managed_dir = self.data_dir / "models" / "whisper-large-v3"
        if configured and Path(configured).is_dir() and (Path(configured) / "model.bin").is_file():
            model_dir = Path(configured)
            job.append(f"Reusing configured Whisper large-v3 model at {model_dir}.")
        elif existing_hf is not None:
            model_dir = existing_hf
            job.append(f"Reusing cached Whisper large-v3 snapshot at {model_dir}.")
        elif managed_dir.is_dir() and (managed_dir / "model.bin").is_file():
            model_dir = managed_dir
            job.append(f"Reusing existing Whisper large-v3 model at {model_dir}.")
        else:
            model_dir = managed_dir
            model_dir.mkdir(parents=True, exist_ok=True)
            job.append(f"Downloading pinned {WHISPER_REPO_ID} ({WHISPER_REVISION[:10]})...")
            dl_code = (
                "from huggingface_hub import snapshot_download; "
                f"snapshot_download(repo_id={WHISPER_REPO_ID!r}, revision={WHISPER_REVISION!r}, "
                f"local_dir={str(model_dir)!r}); print('Whisper model ready')"
            )
            self._run_subprocess(job, [sys.executable, "-c", dl_code])
        if not (model_dir / "model.bin").is_file():
            raise RuntimeError("Whisper download completed but model.bin is missing")
        self._update_config({
            "model": str(model_dir),
            "device": "cuda",
            "music_context": True,
        })
        job.append("Whisper large-v3 configured (CUDA FP16 + bilingual music context).")

    def _install_ollama_qwen(self, job: PackJobState) -> None:
        cfg = read_json_dict(self.config_path)
        ollama_url = (cfg.get("llm_url") or OLLAMA_DEFAULT_URL).rstrip("/")
        model_name = cfg.get("llm_model") or OLLAMA_DEFAULT_MODEL
        status = _detect_ollama(ollama_url)
        if is_openai_compatible_url(ollama_url):
            if not status["running"]:
                raise RuntimeError(
                    f"Local OpenAI-compatible server is not running on {ollama_url}. Start your local LLM server and try again."
                )
            if _ollama_has_model(status["models"], model_name):
                job.append(f"Reusing existing local model {model_name} at {ollama_url}.")
                self._update_config({
                    "llm_model": model_name,
                    "llm_url": ollama_url,
                })
                return
            available = ", ".join(status["models"]) or "none"
            raise RuntimeError(
                f"Model {model_name} is not loaded on {ollama_url}. Available models: {available}."
            )
        if not status["running"]:
            if os.name == "nt" and not status["installed"]:
                installer_path = self.data_dir / "models" / "OllamaSetup.exe"
                installer_path.parent.mkdir(parents=True, exist_ok=True)
                job.append("Downloading official Ollama installer for Windows...")
                with urlopen(OLLAMA_INSTALLER_URL, timeout=60) as resp, installer_path.open("wb") as out:
                    shutil.copyfileobj(resp, out)
                job.append(f"Launching OllamaSetup.exe. Finish installation, then click Install again to pull {model_name}.")
                subprocess.Popen([str(installer_path)], creationflags=0x00000008)
                job.state = "action_required"
                return
            raise RuntimeError(
                "Ollama is not running on http://127.0.0.1:11434. Start Ollama and try again."
            )

        if _ollama_has_model(status["models"], model_name):
            job.append(f"Reusing existing Ollama model {model_name}.")
        else:
            job.append(f"Pulling {model_name} via local Ollama...")
            payload = json.dumps({"name": model_name, "stream": True}).encode("utf8")
            req = Request(
                f"{ollama_url}/api/pull",
                data=payload,
                headers={"Content-Type": "application/json"},
                method="POST",
            )
            last_status = ""
            with urlopen(req, timeout=1800) as resp:
                for raw_line in resp:
                    line = raw_line.decode("utf8", "ignore").strip()
                    if not line:
                        continue
                    try:
                        event = json.loads(line)
                    except ValueError:
                        continue
                    if event.get("error"):
                        raise RuntimeError(str(event["error"]))
                    st = str(event.get("status", ""))
                    total = event.get("total")
                    completed = event.get("completed")
                    if total and completed is not None:
                        pct = int(min(100, round(completed * 100.0 / total)))
                        msg = f"{st}: {pct}%"
                    else:
                        msg = st
                    if msg and msg != last_status:
                        job.append(msg)
                        last_status = msg
        self._update_config({
            "llm_model": model_name,
            "llm_url": ollama_url,
        })
        job.append(f"Ollama model {model_name} configured.")

    def _install_acoustic_gpu(self, job: PackJobState) -> None:
        if _torch_has_cuda_spec():
            job.append("Reusing existing PyTorch CUDA installation.")
        else:
            job.append("Installing PyTorch CUDA 12.4 wheels...")
            self._run_subprocess(
                job,
                [
                    sys.executable,
                    "-m",
                    "pip",
                    "install",
                    "--upgrade",
                    "torch",
                    "--index-url",
                    "https://download.pytorch.org/whl/cu124",
                ],
            )
        if all(_module_installed(m) for m in ("transformers", "nnAudio", "einops", "scipy")):
            job.append("Reusing existing MERT/CLAP acoustic extraction dependencies.")
        else:
            job.append("Installing MERT/CLAP acoustic extraction dependencies...")
            self._run_subprocess(job, [sys.executable, "-m", "pip", "install", "--upgrade", *ACOUSTIC_GPU_PACKAGES])
        hf_cache = self.data_dir / "models" / "hf_cache"
        hf_cache.mkdir(parents=True, exist_ok=True)
        env = _online_env()
        env["HF_HOME"] = str(hf_cache)
        missing_repos = [
            repo for repo in (MERT_REPO_ID, CLAP_REPO_ID) if not _hf_repo_cached(hf_cache, repo)
        ]
        if not missing_repos:
            job.append(f"Reusing cached {MERT_REPO_ID} and {CLAP_REPO_ID} models.")
        else:
            job.append(f"Pre-caching {', '.join(missing_repos)}...")
            downloads = "; ".join(f"snapshot_download({repo!r})" for repo in missing_repos)
            cache_code = f"from huggingface_hub import snapshot_download; {downloads}; print('Acoustic models cached')"
            self._run_subprocess(job, [sys.executable, "-c", cache_code], env=env)
        self._update_config({"audio_worker_enabled": True})
        job.append("MERT & CLAP acoustic worker enabled.")

    def _install_essentia_wsl(self, job: PackJobState) -> None:
        wsl_info = _detect_wsl()
        if not wsl_info["available"] or not wsl_info["ubuntu_installed"]:
            job.state = "action_required"
            job.append(
                "WSL2 with Ubuntu-24.04 is required for Essentia. "
                "Open an Administrator terminal, run: wsl --install -d Ubuntu-24.04, reboot, then click Install again."
            )
            return

        job.append("Checking ~/.cadence-essentia inside WSL2 Ubuntu-24.04...")
        setup_cmd = (
            "set -e; "
            'if [ -x "$HOME/.cadence-essentia/bin/python" ] && '
            'TF_CPP_MIN_LOG_LEVEL=3 "$HOME/.cadence-essentia/bin/python" -c "import essentia" >/dev/null 2>&1; then '
            'echo "Reusing existing ~/.cadence-essentia environment."; '
            "else "
            'echo "Creating ~/.cadence-essentia (no ensurepip/sudo required)..."; '
            'rm -rf "$HOME/.cadence-essentia"; '
            'python3 -m venv --without-pip "$HOME/.cadence-essentia"; '
            'python3 -c "import urllib.request; urllib.request.urlretrieve(\'https://bootstrap.pypa.io/get-pip.py\', \'/tmp/cadence-get-pip.py\')"; '
            '"$HOME/.cadence-essentia/bin/python" /tmp/cadence-get-pip.py --no-warn-script-location; '
            "rm -f /tmp/cadence-get-pip.py; "
            '"$HOME/.cadence-essentia/bin/pip" install --upgrade pip; '
            f'"$HOME/.cadence-essentia/bin/pip" install {ESSENTIA_VERSION} numpy; '
            "fi"
        )
        self._run_subprocess(job, ["wsl", "-d", "Ubuntu-24.04", "--", "bash", "-lc", setup_cmd])

        voice_pb = self.data_dir / "collection" / "voice.pb"
        voice_pb.parent.mkdir(parents=True, exist_ok=True)
        if not _has_voice_pb(self.data_dir):
            local_pb = _find_local_voice_pb()
            if local_pb is not None:
                tmp = voice_pb.with_suffix(".pb.tmp")
                shutil.copyfile(local_pb, tmp)
                os.replace(tmp, voice_pb)
                job.append("Copied verified voice.pb from local bundle.")
            else:
                job.append("Downloading and verifying Essentia voice.pb classifier...")
                tmp = voice_pb.with_suffix(".pb.tmp")
                with urlopen(ESSENTIA_VOICE_PB_URL, timeout=60) as resp, tmp.open("wb") as out:
                    shutil.copyfileobj(resp, out)
                digest = _sha256_file(tmp)
                if digest != ESSENTIA_VOICE_PB_SHA256:
                    tmp.unlink(missing_ok=True)
                    raise RuntimeError(f"voice.pb SHA-256 mismatch (got {digest[:16]}...)")
                os.replace(tmp, voice_pb)
        job.append("Essentia WSL2 environment and voice.pb verified.")


def run_cli_install(data_dir: Path, packs: list[str], stream=None) -> int:
    """Synchronous CLI installer for Windows Setup (NSIS nsExec::ExecToLog) and scripts."""
    out = stream or sys.stdout

    def _emit(line: str) -> None:
        out.write(line + "\n")
        out.flush()

    if not packs:
        raise ValueError("Specify at least one pack to install")
    invalid = [p for p in packs if p not in PACK_ORDER or p == "core"]
    if invalid:
        raise ValueError(f"Unsupported or non-installable pack(s): {', '.join(invalid)}")

    data_path = Path(data_dir).resolve()
    cfg_path = data_path / "config.json"
    mgr = AddonManager(data_path, cfg_path)
    failed = False
    for pack_id in packs:
        _emit(f"=== Installing {pack_id} ===")
        job = mgr._jobs[pack_id]
        job.state = "running"
        job.error = None
        job.logs.clear()
        job.on_log = _emit
        try:
            mgr._run_job(pack_id)
        finally:
            job.on_log = None
        if job.state == "failed":
            failed = True
            _emit(f"=== {pack_id}: FAILED ({job.error}) ===")
        elif job.state == "action_required":
            _emit(f"=== {pack_id}: ACTION REQUIRED ===")
        else:
            _emit(f"=== {pack_id}: OK ===")
    return 1 if failed else 0


def main() -> int:
    import argparse

    parser = argparse.ArgumentParser(
        description="Install Cadence Recommendation Engine AI capability packs."
    )
    parser.add_argument(
        "--data-dir",
        type=Path,
        default=Path(os.environ.get("LOCALAPPDATA", Path.home())) / "CadenceRecommendation",
        help="Recommendation Engine data directory containing config.json",
    )
    parser.add_argument(
        "--check-installed",
        action="store_true",
        help="Print pack_id=1|0 for each optional AI pack and exit 0",
    )
    parser.add_argument(
        "--install",
        nargs="+",
        metavar="PACK",
        help="One or more packs to install (whisper_cuda, ollama_qwen, searxng, acoustic_gpu, essentia_wsl)",
    )
    args = parser.parse_args()
    if args.check_installed:
        statuses = check_installed_packs(args.data_dir)
        for pack_id in ("whisper_cuda", "ollama_qwen", "searxng", "acoustic_gpu", "essentia_wsl"):
            print(f"{pack_id}={'1' if statuses.get(pack_id) else '0'}", flush=True)
        return 0
    if not args.install:
        parser.error("Specify --install <pack1> [<pack2> ...] or --check-installed")
    try:
        return run_cli_install(args.data_dir, args.install)
    except ValueError as exc:
        print(f"ERROR: {exc}", file=sys.stderr, flush=True)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
