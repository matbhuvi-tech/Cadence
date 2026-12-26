"""Manage optional headless models from a trusted local console."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
from urllib.request import urlopen

from addon_installer import (
    WHISPER_REPO_ID, WHISPER_REVISION, MERT_REPO_ID, CLAP_REPO_ID,
    ESSENTIA_VOICE_PB_URL, ESSENTIA_VOICE_PB_SHA256, atomic_write_json,
)


def _read_config(data_dir):
    config_path = data_dir / "config.json"
    if not config_path.is_file():
        raise ValueError("Bootstrap the engine before installing models")
    config = json.loads(config_path.read_text(encoding="utf8"))
    if not isinstance(config, dict):
        raise ValueError("Invalid engine configuration")
    return config_path, config


def _write_config(config_path, config):
    previous_umask = os.umask(0o077)
    try:
        atomic_write_json(config_path, config)
    finally:
        os.umask(previous_umask)
    if os.name == "posix":
        os.chmod(config_path, 0o600)


def install_voice(data_dir: Path, downloader=None, device="cpu"):
    if device not in ("cpu", "cuda"):
        raise ValueError("Unsupported voice device")
    data_dir = data_dir.resolve()
    config_path, config = _read_config(data_dir)
    model_dir = data_dir / "models" / "whisper-large-v3"
    if downloader is None:
        from huggingface_hub import snapshot_download
        downloader = snapshot_download
    model_dir.mkdir(parents=True, exist_ok=True)
    downloader(repo_id=WHISPER_REPO_ID, revision=WHISPER_REVISION, local_dir=str(model_dir))
    if not (model_dir / "model.bin").is_file():
        raise RuntimeError("Model download incomplete; configuration was not changed")
    config.update(model=str(model_dir), device=device, music_context=True)
    _write_config(config_path, config)
    return model_dir


def install_acoustic(data_dir: Path, downloader=None, opener=None, cuda_available=None):
    data_dir = data_dir.resolve()
    config_path, config = _read_config(data_dir)
    if cuda_available is None:
        import torch
        cuda_available = torch.cuda.is_available()
    if not cuda_available:
        raise RuntimeError("CUDA is unavailable; acoustic worker was not enabled")
    if downloader is None:
        from huggingface_hub import snapshot_download
        downloader = snapshot_download
    opener = opener or urlopen
    cache_dir = data_dir / "huggingface" / "hub"
    cache_dir.mkdir(parents=True, exist_ok=True)
    for repo in (MERT_REPO_ID, CLAP_REPO_ID):
        snapshot = Path(downloader(repo_id=repo, cache_dir=str(cache_dir)))
        weights = list(snapshot.glob("*.safetensors")) + list(snapshot.glob("pytorch_model*.bin"))
        if not (snapshot / "config.json").is_file() or not any(path.is_file() and path.stat().st_size for path in weights):
            raise RuntimeError(f"Incomplete acoustic model snapshot: {repo}")
    collection = data_dir / "collection"
    collection.mkdir(parents=True, exist_ok=True)
    target = collection / "voice.pb"
    temp = collection / "voice.pb.tmp"
    try:
        with opener(ESSENTIA_VOICE_PB_URL, timeout=60) as response, temp.open("wb") as output:
            shutil.copyfileobj(response, output)
        digest = hashlib.sha256()
        with temp.open("rb") as source:
            for chunk in iter(lambda: source.read(1024 * 1024), b""):
                digest.update(chunk)
        if digest.hexdigest() != ESSENTIA_VOICE_PB_SHA256:
            raise RuntimeError("Essentia voice classifier checksum mismatch")
        os.replace(temp, target)
    finally:
        temp.unlink(missing_ok=True)
    config.update(audio_worker_enabled=True, acoustic_device="cuda")
    _write_config(config_path, config)
    return target


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data-dir", type=Path, required=True)
    parser.add_argument("action", choices=("install-cpu-voice", "install-cuda-voice", "install-cuda-acoustic"))
    args = parser.parse_args()
    if args.action == "install-cuda-acoustic":
        install_acoustic(args.data_dir)
        print("CUDA acoustic models installed. Restart the engine with the acoustic worker enabled.")
        return
    device = "cuda" if args.action == "install-cuda-voice" else "cpu"
    install_voice(args.data_dir, device=device)
    print(f"{device.upper()} voice model installed. Restart the engine to enable it.")


if __name__ == "__main__":
    main()
