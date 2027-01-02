"""Unit tests for recommendation engine data-dir config, AddonManager, and Setup UI."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from aiohttp.test_utils import AioHTTPTestCase

import addon_installer
from setup_ui import create_setup_app


class AddonInstallerTests(unittest.TestCase):
    def test_search_recovery_and_status(self):
        from unittest.mock import patch
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "config.json"
            cfg = {"other": 123}
            addon_installer.atomic_write_json(path, cfg)
            self.assertEqual(addon_installer.search_status(root, cfg), "Not Installed")
            (root / "searxng").mkdir()
            (root / "searxng/settings.yml").touch()
            with patch.object(addon_installer, "managed_search_state", return_value="Conflict"):
                addon_installer.restore_search(root, path, cfg)
                self.assertNotIn("searxng", cfg)
            with patch.object(addon_installer, "managed_search_state", return_value="Stopped"):
                addon_installer.restore_search(root, path, cfg)
                self.assertEqual(addon_installer.read_json_dict(path), {"other": 123, "searxng": True})
                self.assertEqual(addon_installer.search_status(root, cfg), "Stopped")
            with patch.object(addon_installer, "managed_search_state", return_value="Running"), patch.object(
                    addon_installer, "search_ready", side_effect=[False, True]), patch.object(
                    addon_installer, "_restart_managed_searxng") as restart_mock:
                self.assertEqual(addon_installer.search_status(root, cfg), "Unavailable")
                self.assertEqual(addon_installer.search_status(root, cfg), "Installed")
                # Legacy v1 settings.yml while enabled & Running upgrades to v3 and restarts container once.
                (root / "searxng/settings.yml").write_text(
                    "use_default_settings: true\nserver:\n  secret_key: " + ("b" * 64) + "\n",
                    encoding="utf8",
                )
                addon_installer.restore_search(root, path, cfg)
                restart_mock.assert_called_once()
                upgraded_text = (root / "searxng/settings.yml").read_text(encoding="utf8")
                self.assertTrue(upgraded_text.startswith(addon_installer.SEARXNG_SETTINGS_HEADER))
                self.assertIn("b" * 64, upgraded_text)
                cfg["searxng"] = False
                addon_installer.atomic_write_json(path, cfg)
                addon_installer.restore_search(root, path, cfg)
                self.assertEqual(addon_installer.search_status(root, cfg), "Disabled")
                self.assertFalse(addon_installer.read_json_dict(path)["searxng"])

    def test_pack_statuses_reports_core_bundled(self):
        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            cfg_path = data_dir / "config.json"
            addon_installer.atomic_write_json(cfg_path, {"host": "127.0.0.1", "port": 8443})
            mgr = addon_installer.AddonManager(data_dir, cfg_path)
            # Avoid slow external probes in unit test
            mgr._cached_hw = {
                "gpu": {"present": True, "name": "RTX Test", "vram_mib": 12288},
                "ram_gib": 32.0,
                "disk_free_gib": 100.0,
                "wsl": {"available": False, "ubuntu_installed": False, "essentia_ready": False},
                "ollama": {"installed": False, "running": False, "models": [], "url": "http://127.0.0.1:11434"},
                "python": "python.exe",
            }
            packs = mgr.pack_statuses(refresh_hw=False)
            ids = [p["id"] for p in packs]
            self.assertEqual(ids, list(addon_installer.PACK_ORDER))
            core = packs[0]
            self.assertTrue(core["installed"])
            self.assertTrue(core["enabled"])
            self.assertFalse(core["can_install"])

    def test_rejects_core_or_unknown_install(self):
        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            cfg_path = data_dir / "config.json"
            mgr = addon_installer.AddonManager(data_dir, cfg_path)
            with self.assertRaises(ValueError):
                mgr.start_install("core")
            with self.assertRaises(ValueError):
                mgr.start_install("nonexistent")

    def test_cli_rejects_core_or_unknown_packs(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(ValueError):
                addon_installer.run_cli_install(Path(tmp), ["core"])
            with self.assertRaises(ValueError):
                addon_installer.run_cli_install(Path(tmp), ["does_not_exist"])

    def test_has_whisper_model_detects_existing_hf_snapshot(self):
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            fake_home = Path(tmp) / "home"
            snap = (
                fake_home
                / ".cache"
                / "huggingface"
                / "hub"
                / "models--Systran--faster-whisper-large-v3"
                / "snapshots"
                / addon_installer.WHISPER_REVISION
            )
            snap.mkdir(parents=True, exist_ok=True)
            (snap / "model.bin").write_bytes(b"stub")
            with mock.patch.object(Path, "home", return_value=fake_home):
                self.assertTrue(addon_installer._has_whisper_model(Path(tmp) / "data", {}))

    def test_find_local_voice_pb_verifies_sha256(self):
        import hashlib
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            app_dir = Path(tmp) / "app"
            app_dir.mkdir(parents=True, exist_ok=True)
            pb = app_dir / "voice.pb"
            content = b"verified-model"
            pb.write_bytes(content)
            digest = hashlib.sha256(content).hexdigest()
            fake_file = app_dir / "addon_installer.py"
            fake_file.write_text("", encoding="utf8")

            with mock.patch.object(addon_installer, "__file__", str(fake_file)):
                with mock.patch.object(addon_installer, "ESSENTIA_VOICE_PB_SHA256", digest):
                    self.assertEqual(addon_installer._find_local_voice_pb(), pb)
                with mock.patch.object(addon_installer, "ESSENTIA_VOICE_PB_SHA256", "0" * 64):
                    self.assertIsNone(addon_installer._find_local_voice_pb())

    def test_install_ollama_qwen_skips_pull_when_model_exists(self):
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            cfg_path = data_dir / "config.json"
            mgr = addon_installer.AddonManager(data_dir, cfg_path)
            job = addon_installer.PackJobState(state="running")
            with mock.patch.object(
                addon_installer,
                "_detect_ollama",
                return_value={"installed": True, "running": True, "models": ["qwen2.5:7b"], "url": "http://127.0.0.1:11434"},
            ), mock.patch.object(addon_installer, "urlopen") as mock_urlopen:
                mgr._install_ollama_qwen(job)
                mock_urlopen.assert_not_called()
            cfg = json.loads(cfg_path.read_text(encoding="utf8"))
            self.assertEqual(cfg["llm_model"], "qwen2.5:7b")
            self.assertTrue(any("Reusing existing Ollama model" in line for line in job.logs))

    def test_configured_qwen4_is_preserved_detected_and_displayed(self):
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            cfg_path = data_dir / "config.json"
            addon_installer.atomic_write_json(cfg_path, {"llm_model": "qwen4:35b-a3b", "other": "preserve"})
            mgr = addon_installer.AddonManager(data_dir, cfg_path)
            ollama = {"installed": True, "running": True, "models": ["qwen4:35b-a3b"], "url": "http://127.0.0.1:11434"}
            job = addon_installer.PackJobState(state="running")
            with mock.patch.object(addon_installer, "_detect_ollama", return_value=ollama), mock.patch.object(addon_installer, "urlopen") as http:
                mgr._install_ollama_qwen(job)
                http.assert_not_called()
                self.assertTrue(addon_installer.check_installed_packs(data_dir)["ollama_qwen"])
            cfg = addon_installer.read_json_dict(cfg_path)
            self.assertEqual(cfg["llm_model"], "qwen4:35b-a3b")
            self.assertEqual(cfg["other"], "preserve")
            mgr._cached_hw = {"gpu": {"present": False}, "ram_gib": 32, "disk_free_gib": 100,
                              "wsl": {"available": False, "ubuntu_installed": False, "essentia_ready": False},
                              "ollama": ollama, "python": "python.exe"}
            pack = next(p for p in mgr.pack_statuses() if p["id"] == "ollama_qwen")
            self.assertTrue(pack["installed"])
            self.assertTrue(pack["enabled"])
            self.assertIn("qwen4:35b-a3b", pack["description"])

    def test_install_whisper_cuda_skips_pip_and_download_when_present(self):
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            model_dir = data_dir / "custom-whisper"
            model_dir.mkdir(parents=True, exist_ok=True)
            (model_dir / "model.bin").write_bytes(b"stub")
            cfg_path = data_dir / "config.json"
            addon_installer.atomic_write_json(cfg_path, {"model": str(model_dir)})
            mgr = addon_installer.AddonManager(data_dir, cfg_path)
            job = addon_installer.PackJobState(state="running")
            with mock.patch.object(addon_installer, "_module_installed", return_value=True), mock.patch.object(
                mgr, "_run_subprocess"
            ) as mock_run:
                mgr._install_whisper_cuda(job)
                mock_run.assert_not_called()
            self.assertTrue(any("Reusing existing faster-whisper" in line for line in job.logs))
            self.assertTrue(any("Reusing configured Whisper large-v3" in line for line in job.logs))

    def test_install_acoustic_gpu_skips_pip_and_download_when_cached(self):
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            cfg_path = data_dir / "config.json"
            hf_cache = data_dir / "models" / "hf_cache"
            for repo in (addon_installer.MERT_REPO_ID, addon_installer.CLAP_REPO_ID):
                snap = hf_cache / "hub" / ("models--" + repo.replace("/", "--")) / "snapshots" / "abc123"
                snap.mkdir(parents=True, exist_ok=True)
                (snap / "config.json").write_text("{}", encoding="utf8")
            mgr = addon_installer.AddonManager(data_dir, cfg_path)
            job = addon_installer.PackJobState(state="running")
            with mock.patch.object(addon_installer, "_torch_has_cuda_spec", return_value=True), mock.patch.object(
                addon_installer, "_module_installed", return_value=True
            ), mock.patch.object(mgr, "_run_subprocess") as mock_run:
                mgr._install_acoustic_gpu(job)
                mock_run.assert_not_called()
            cfg = json.loads(cfg_path.read_text(encoding="utf8"))
            self.assertTrue(cfg["audio_worker_enabled"])
            self.assertTrue(any("Reusing cached" in line for line in job.logs))

    def test_check_installed_packs_reports_expected_booleans(self):
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            with mock.patch.object(addon_installer, "_module_installed", side_effect=lambda n: n in ("faster_whisper", "ctranslate2")), mock.patch.object(
                addon_installer, "_has_whisper_model", return_value=True
            ), mock.patch.object(
                addon_installer,
                "_detect_ollama",
                return_value={"installed": True, "running": True, "models": ["qwen2.5:7b"], "url": "http://127.0.0.1:11434"},
            ), mock.patch.object(addon_installer, "_torch_has_cuda_spec", return_value=False), mock.patch.object(
                addon_installer, "_detect_wsl", return_value={"available": True, "ubuntu_installed": True, "essentia_ready": False}
            ), mock.patch.object(addon_installer, "_has_voice_pb", return_value=False):
                res = addon_installer.check_installed_packs(data_dir)
                self.assertEqual(
                    res,
                    {
                        "whisper_cuda": True,
                        "ollama_qwen": True,
                        "searxng": False,
                        "acoustic_gpu": False,
                        "essentia_wsl": False,
                    },
                )


class SetupUiTests(AioHTTPTestCase):
    async def get_application(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.data_dir = Path(self._tmp.name)
        self.config_path = self.data_dir / "config.json"
        self.cert_path = self.data_dir / "certs" / "server.pem"
        self.cert_path.parent.mkdir(parents=True, exist_ok=True)
        self.cert_path.write_text("-----BEGIN CERTIFICATE-----\nTEST\n-----END CERTIFICATE-----\n", encoding="utf8")
        addon_installer.atomic_write_json(
            self.config_path,
            {
                "host": "192.168.1.50",
                "port": 8443,
                "mask": 0xF0,
                "origins": ["https://localhost"],
                "ingest_token": "secret-initial",
                "audio_stage_quota_mib": 4096,
            },
        )
        self.restarted = False
        self.mgr = addon_installer.AddonManager(self.data_dir, self.config_path)
        self.mgr._cached_hw = {
            "gpu": {"present": False, "name": None, "vram_mib": None},
            "ram_gib": 16.0,
            "disk_free_gib": 50.0,
            "wsl": {"available": False, "ubuntu_installed": False, "essentia_ready": False},
            "ollama": {"installed": False, "running": False, "models": [], "url": "http://127.0.0.1:11434"},
            "python": "python.exe",
        }
        return create_setup_app(
            data_dir=self.data_dir,
            config_path=self.config_path,
            cert_path=self.cert_path,
            engine_url="https://192.168.1.50:8443",
            on_restart=lambda: setattr(self, "restarted", True),
            manager=self.mgr,
        )

    async def tearDownAsync(self):
        await super().tearDownAsync()
        self._tmp.cleanup()

    async def test_index_and_status(self):
        resp = await self.client.get("/")
        self.assertEqual(resp.status, 200)
        html = await resp.text()
        self.assertIn("Cadence Recommendation Engine", html)

        status_resp = await self.client.get("/api/status")
        self.assertEqual(status_resp.status, 200)
        body = await status_resp.json()
        self.assertEqual(body["engine_url"], "https://192.168.1.50:8443")
        self.assertEqual(body["ingest_token"], "secret-initial")
        self.assertEqual(len(body["packs"]), len(addon_installer.PACK_ORDER))

    async def test_config_validation_and_update(self):
        bad = await self.client.post("/api/config", json={"mask": "0x1"})
        self.assertEqual(bad.status, 400)

        good = await self.client.post(
            "/api/config",
            json={"origins": ["https://localhost", "https://192.168.1.10:4040"], "mask": "0xfc", "audio_stage_quota_mib": 2048},
        )
        self.assertEqual(good.status, 200)
        cfg = json.loads(self.config_path.read_text(encoding="utf8"))
        self.assertEqual(cfg["origins"], ["https://localhost", "https://192.168.1.10:4040"])
        self.assertEqual(cfg["mask"], 0xFC)
        self.assertEqual(cfg["audio_stage_quota_mib"], 2048)

    async def test_token_rotation_and_cert_download(self):
        rot = await self.client.post("/api/token/rotate")
        self.assertEqual(rot.status, 200)
        tok = (await rot.json())["ingest_token"]
        self.assertTrue(len(tok) >= 20)
        digest = (self.data_dir / "ingest.key").read_text(encoding="utf8").strip()
        self.assertEqual(digest, hashlib.sha256(tok.encode("utf8")).hexdigest())
        self.assertTrue(self.restarted)

        cert_resp = await self.client.get("/api/cert")
        self.assertEqual(cert_resp.status, 200)
        self.assertIn("BEGIN CERTIFICATE", await cert_resp.text())


class AudioWorkerEnvTests(unittest.TestCase):
    def test_audio_worker_sets_hf_home_fallback_and_survives_pass_error(self):
        import os
        import sys
        from unittest import mock
        import audio_worker

        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            stage_dir = data_dir / "audio_staging"
            stage_dir.mkdir(parents=True, exist_ok=True)
            hf_cache = data_dir / "models" / "hf_cache"
            hf_cache.mkdir(parents=True, exist_ok=True)
            db_path = data_dir / "ingest.sqlite3"
            collection = data_dir / "collection"
            collection.mkdir(parents=True, exist_ok=True)
            index_path = data_dir / "audio_index.sqlite3"

            calls = []

            def fake_pass(**_kwargs):
                calls.append(os.environ.get("HF_HOME"))
                raise RuntimeError("boom")

            argv = [
                "audio_worker.py",
                "--db", str(db_path),
                "--stage-dir", str(stage_dir),
                "--collection", str(collection),
                "--audio-index", str(index_path),
                "--poll-secs", "2",
            ]
            with mock.patch.dict(os.environ, {}, clear=False):
                os.environ.pop("HF_HOME", None)
                with mock.patch.object(sys, "argv", argv), \
                     mock.patch.object(audio_worker, "run_extraction_pass", side_effect=fake_pass), \
                     mock.patch.object(audio_worker.time, "sleep", side_effect=KeyboardInterrupt):
                    with self.assertRaises(KeyboardInterrupt):
                        audio_worker.main()
            self.assertEqual(calls, [str(hf_cache.resolve())])

    def test_server_passes_hf_home_to_audio_worker(self):
        src = (Path(__file__).resolve().parent / "server.py").read_text(encoding="utf8")
        self.assertIn('hf_cache_dir = data_dir / "models" / "hf_cache"', src)
        self.assertIn('worker_env["HF_HOME"] = str(hf_cache_dir)', src)
        self.assertIn("subprocess.Popen(worker_cmd, cwd=ROOT, env=worker_env)", src)

    def test_llm_intent_sends_think_false_and_5m_keep_alive(self):
        from unittest import mock
        import io
        import llm_intent

        captured = {}

        class DummyResp:
            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            def read(self):
                return json.dumps({
                    "message": {
                        "content": json.dumps({
                            "action": "play_now",
                            "mode": "search",
                            "title": "Roja",
                            "use_current_seed": False,
                        })
                    }
                }).encode("utf-8")

        def fake_urlopen(req, timeout=None):
            captured["payload"] = json.loads(req.data.decode("utf-8"))
            captured["timeout"] = timeout
            return DummyResp()

        with mock.patch.object(llm_intent, "urlopen", side_effect=fake_urlopen):
            parser = llm_intent.make_ollama_parser("qwen4:35b-a3b")
            parser("Play Roja")

        self.assertEqual(captured["payload"]["model"], "qwen4:35b-a3b")
        self.assertIs(captured["payload"]["think"], False)
        self.assertEqual(captured["payload"]["keep_alive"], "5m")

    def test_detect_openai_compatible_models_and_reuse(self):
        from unittest import mock

        class DummyResp:
            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            def read(self):
                return json.dumps({
                    "object": "list",
                    "data": [{"id": "qwen4-35b-a3b-gsq-rco-iq3_s"}],
                }).encode("utf-8")

        requested = []

        def fake_urlopen(req, timeout=None):
            requested.append(req.full_url)
            return DummyResp()

        with mock.patch.object(addon_installer, "urlopen", side_effect=fake_urlopen):
            info = addon_installer._detect_ollama("http://127.0.0.1:47831/v1")

        self.assertEqual(requested, ["http://127.0.0.1:47831/v1/models"])
        self.assertTrue(info["running"])
        self.assertTrue(info["installed"])
        self.assertEqual(info["backend"], "openai")
        self.assertEqual(info["models"], ["qwen4-35b-a3b-gsq-rco-iq3_s"])

        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            cfg_path = data_dir / "config.json"
            addon_installer.atomic_write_json(cfg_path, {
                "llm_url": "http://127.0.0.1:47831/v1",
                "llm_model": "qwen4-35b-a3b-gsq-rco-iq3_s",
            })
            mgr = addon_installer.AddonManager(data_dir, cfg_path)
            job = addon_installer.PackJobState(state="running")
            with mock.patch.object(addon_installer, "_detect_ollama", return_value=info), \
                 mock.patch.object(addon_installer, "urlopen") as mock_urlopen, \
                 mock.patch.object(addon_installer.subprocess, "Popen") as mock_popen:
                mgr._install_ollama_qwen(job)
                mock_urlopen.assert_not_called()
                mock_popen.assert_not_called()
            self.assertTrue(any("Reusing existing local model" in line for line in job.logs))
            mgr._cached_hw = {
                "gpu": {"present": False}, "ram_gib": 32, "disk_free_gib": 100,
                "wsl": {"available": False, "ubuntu_installed": False, "essentia_ready": False},
                "ollama": info, "python": "python.exe",
            }
            pack = next(p for p in mgr.pack_statuses() if p["id"] == "ollama_qwen")
            self.assertTrue(pack["installed"])
            self.assertTrue(pack["enabled"])
            self.assertIn("Local OpenAI API", pack["title"])
            self.assertIn("http://127.0.0.1:47831/v1", pack["requirements"])

    def test_setup_ui_config_validates_loopback_llm_url(self):
        import asyncio
        from aiohttp.test_utils import TestClient, TestServer
        import setup_ui

        async def run():
            with tempfile.TemporaryDirectory() as tmp:
                data_dir = Path(tmp)
                cfg_path = data_dir / "config.json"
                cert_path = data_dir / "server.pem"
                cert_path.write_text("dummy", encoding="utf8")
                addon_installer.atomic_write_json(cfg_path, {"origins": ["https://localhost"]})
                app = setup_ui.create_setup_app(data_dir, cfg_path, cert_path, "https://127.0.0.1:8443")
                async with TestClient(TestServer(app)) as client:
                    bad = await client.post("/api/config", json={"llm_url": "https://api.openai.com/v1"})
                    self.assertEqual(bad.status, 400)
                    good = await client.post("/api/config", json={
                        "llm_url": "http://127.0.0.1:47831/v1/",
                        "llm_model": "qwen4-35b-a3b-gsq-rco-iq3_s",
                    })
                    self.assertEqual(good.status, 200)
                cfg = addon_installer.read_json_dict(cfg_path)
                self.assertEqual(cfg["llm_url"], "http://127.0.0.1:47831/v1")
                self.assertEqual(cfg["llm_model"], "qwen4-35b-a3b-gsq-rco-iq3_s")

        asyncio.run(run())


if __name__ == "__main__":
    unittest.main()
