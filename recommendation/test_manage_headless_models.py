import json
from pathlib import Path
import tempfile
import unittest
import hashlib
import io
from unittest.mock import patch

from manage_headless_models import install_voice, install_acoustic
from addon_installer import WHISPER_REPO_ID, WHISPER_REVISION


class HeadlessModelTests(unittest.TestCase):
    def test_installs_pinned_voice_model_and_preserves_configuration(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            config = data / "config.json"
            config.write_text(json.dumps({"mask": 12, "require_query_key": True}))
            calls = []
            def download(**kwargs):
                calls.append(kwargs)
                (Path(kwargs["local_dir"]) / "model.bin").write_bytes(b"model")
            model = install_voice(data, download)
            cfg = json.loads(config.read_text())
            self.assertEqual(calls[0]["repo_id"], WHISPER_REPO_ID)
            self.assertEqual(calls[0]["revision"], WHISPER_REVISION)
            self.assertEqual(cfg["model"], str(model))
            self.assertEqual(cfg["device"], "cpu")
            self.assertTrue(cfg["require_query_key"])

    def test_failed_download_does_not_change_configuration(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            config = data / "config.json"
            config.write_text('{"mask": 12}')
            with self.assertRaises(RuntimeError):
                install_voice(data, lambda **_: None)
            self.assertEqual(json.loads(config.read_text()), {"mask": 12})

    def test_cuda_voice_selects_cuda_without_changing_other_settings(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            (data / "config.json").write_text('{"require_query_key": true}')
            def download(**kwargs):
                (Path(kwargs["local_dir"]) / "model.bin").write_bytes(b"model")
            install_voice(data, download, device="cuda")
            cfg = json.loads((data / "config.json").read_text())
            self.assertEqual(cfg["device"], "cuda")
            self.assertTrue(cfg["require_query_key"])

    def test_acoustic_enables_worker_only_after_download_and_verified_classifier(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            config = data / "config.json"
            config.write_text('{"audio_worker_enabled": false}')
            repos = []
            classifier = b"verified classifier"
            def download(**kwargs):
                repos.append(kwargs["repo_id"])
                path = data / f"snapshot-{len(repos)}"
                path.mkdir()
                (path / "config.json").write_text('{}')
                (path / "model.safetensors").write_bytes(b"weights")
                return str(path)
            with patch("manage_headless_models.ESSENTIA_VOICE_PB_SHA256", hashlib.sha256(classifier).hexdigest()):
                target = install_acoustic(data, downloader=download,
                                          opener=lambda *_a, **_kw: io.BytesIO(classifier), cuda_available=True)
            self.assertEqual(len(repos), 2)
            self.assertEqual(target.read_bytes(), classifier)
            self.assertTrue(json.loads(config.read_text())["audio_worker_enabled"])

    def test_acoustic_failure_preserves_config_and_rejects_missing_cuda(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            config = data / "config.json"
            config.write_text('{"audio_worker_enabled": false}')
            with self.assertRaisesRegex(RuntimeError, "CUDA is unavailable"):
                install_acoustic(data, cuda_available=False)
            snapshot = data / "snapshot"
            snapshot.mkdir()
            (snapshot / "config.json").write_text('{}')
            (snapshot / "model.safetensors").write_bytes(b"weights")
            with self.assertRaisesRegex(RuntimeError, "checksum"):
                install_acoustic(data, downloader=lambda **_: str(snapshot),
                                 opener=lambda *_a, **_kw: io.BytesIO(b"bad"), cuda_available=True)
            self.assertFalse(json.loads(config.read_text())["audio_worker_enabled"])
            self.assertFalse((data / "collection" / "voice.pb.tmp").exists())


if __name__ == "__main__":
    unittest.main()
