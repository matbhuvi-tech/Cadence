"""Headless bootstrap creates private credentials and never overwrites an install."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import tempfile
import unittest

from bootstrap_linux import initialize


@unittest.skipUnless(shutil.which("openssl"), "OpenSSL is required for bootstrap")
class BootstrapTests(unittest.TestCase):
    def test_bootstrap_creates_authentication_and_preserves_existing_install(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp) / "data"
            query, ingest = initialize(data, "192.168.1.42", 0xC, ["https://localhost"])
            cfg = json.loads((data / "config.json").read_text())
            self.assertTrue(cfg["require_query_key"])
            self.assertFalse(cfg["audio_worker_enabled"])
            self.assertEqual(cfg["deployment_mode"], "separate_host")
            self.assertEqual((data / "query.key").read_text(), hashlib.sha256(query.encode()).hexdigest())
            self.assertEqual((data / "ingest.key").read_text(), hashlib.sha256(ingest.encode()).hexdigest())
            if os.name == "posix":
                self.assertEqual((data / "certs" / "server.key").stat().st_mode & 0o777, 0o600)
            with self.assertRaises(FileExistsError):
                initialize(data, "192.168.1.42", 0xC, ["https://localhost"])
            self.assertEqual(json.loads((data / "config.json").read_text()), cfg)

    def test_rejects_public_bind_and_unsafe_origins(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(ValueError):
                initialize(Path(tmp), "8.8.8.8", 0xC, ["https://localhost"])
            with self.assertRaises(ValueError):
                initialize(Path(tmp), "127.0.0.1", 0xC, ["http://example.com"])


if __name__ == "__main__":
    unittest.main()
