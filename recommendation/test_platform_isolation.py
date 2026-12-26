"""Platform scheduling must be applied rather than silently ignored."""
import unittest
import tempfile
import json
from contextlib import redirect_stderr
from io import StringIO
from unittest.mock import patch
from pathlib import Path

from server import isolate, main
from audio_worker import _default_essentia_runner
from gpu_coord import GpuCoordinator


class LinuxIsolationTests(unittest.TestCase):
    def test_missing_cuda_does_not_silently_allow_gpu_extraction(self):
        with tempfile.TemporaryDirectory() as tmp:
            coordinator = GpuCoordinator(Path(tmp) / 'coord.sqlite3', vram_probe=lambda: (None, None))
            self.assertEqual(coordinator.can_admit_extraction(), (False, 'cuda_unavailable'))
            self.assertEqual(coordinator.can_admit_extraction(require_cuda_headroom=False), (True, 'ok'))

    def test_linux_applies_affinity_and_background_priority(self):
        with patch("server.sys.platform", "linux"), \
             patch("server.os.name", "posix"), \
             patch("server.os.sched_getaffinity", return_value={2, 3, 4}, create=True), \
             patch("server.os.sched_setaffinity", create=True) as set_affinity, \
             patch("server.os.nice", create=True) as nice:
            isolate(0b1100)
        set_affinity.assert_called_once_with(0, {2, 3})
        nice.assert_called_once_with(10)

    def test_linux_rejects_cpus_outside_container_allowlist(self):
        with patch("server.sys.platform", "linux"), \
             patch("server.os.name", "posix"), \
             patch("server.os.sched_getaffinity", return_value={2}, create=True), \
             patch("server.os.sched_setaffinity", create=True) as set_affinity:
            with self.assertRaisesRegex(ValueError, "unavailable"):
                isolate(0b1100)
        set_affinity.assert_not_called()

    def test_native_essentia_uses_direct_argument_vector(self):
        collection = Path.cwd() / "collection with spaces"
        script = Path.cwd() / "essentia_pilot.py"
        with patch("audio_worker.sys.platform", "linux"), \
             patch.dict("audio_worker.os.environ", {"CADENCE_ESSENTIA_PYTHON": "python-essentia"}), \
             patch("audio_worker.subprocess.run") as run:
            _default_essentia_runner(collection, script)
        args, kwargs = run.call_args
        self.assertEqual(args[0], ["python-essentia", str(script.resolve()), str(collection.resolve())])
        self.assertEqual(kwargs["env"]["TF_NUM_INTRAOP_THREADS"], "1")
        self.assertTrue(kwargs["check"])

    def test_required_query_key_fails_closed_when_missing(self):
        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            (data_dir / "config.json").write_text(json.dumps({
                "host": "127.0.0.1", "mask": 12, "origins": ["https://localhost"],
                "require_query_key": True,
            }))
            with patch("sys.argv", ["server", "--data-dir", str(data_dir)]), \
                 patch("server.isolate"), \
                 patch("server.ssl.SSLContext"), redirect_stderr(StringIO()) as err:
                with self.assertRaises(SystemExit):
                    main()
            self.assertIn("query.key is missing", err.getvalue())

    def test_colocated_mode_is_rejected_before_startup(self):
        with tempfile.TemporaryDirectory() as tmp:
            data_dir = Path(tmp)
            (data_dir / "config.json").write_text(json.dumps({"deployment_mode": "co_located"}))
            with patch("sys.argv", ["server", "--data-dir", str(data_dir)]), redirect_stderr(StringIO()) as err:
                with self.assertRaises(SystemExit):
                    main()
            self.assertIn("playback isolation is not yet available", err.getvalue())


if __name__ == "__main__":
    unittest.main()
