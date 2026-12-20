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


if __name__ == "__main__":
    unittest.main()
