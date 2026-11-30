import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("calibration", Path(__file__).with_name("calibrate.py"))
calibration = importlib.util.module_from_spec(spec)
spec.loader.exec_module(calibration)

class CalibrationTests(unittest.TestCase):
    def test_combines_payload_and_flow_events_from_multiple_media_streams(self):
        flows = {
            "0": [
                {"time": 0.0, "length": 500, "retransmission": False, "zero_window": False, "window": 1000},
                {"time": 1.0, "length": 0, "retransmission": False, "zero_window": True, "window": 0},
                {"time": 2.0, "length": 500, "retransmission": False, "zero_window": False, "window": 1000},
            ],
            "1": [
                {"time": 0.5, "length": 500, "retransmission": False, "zero_window": False, "window": 1000},
                {"time": 1.5, "length": 500, "retransmission": False, "zero_window": False, "window": 1000},
            ],
        }
        rows = calibration.combine_media_streams(flows)
        result = calibration.analyze(rows, 1000, 2)
        self.assertEqual(result["unique_payload_bytes"], 2000)
        self.assertEqual(result["zero_windows"], 1)

    def test_lead_counts_unique_sender_payload_and_first_flow_event(self):
        rows = [
            {"time": 0.0, "length": 1000, "retransmission": False, "zero_window": False, "window": 1000000},
            {"time": 1.0, "length": 1000, "retransmission": False, "zero_window": False, "window": 950000},
            {"time": 2.0, "length": 1000, "retransmission": True, "zero_window": False, "window": 800000},
        ]
        result = calibration.analyze(rows, 1000, 2)
        self.assertEqual(result["unique_payload_bytes"], 2000)
        self.assertEqual(result["retransmissions"], 1)
        self.assertEqual(result["first_flow_event_seconds"], 2.0)

    def test_profile_is_udn_scoped_and_conservative(self):
        evidence = {"max_lead_ms": 1800, "retransmissions": 1, "zero_windows": 0}
        profile = calibration.make_profile("uuid:device", evidence, evidence)
        self.assertEqual(profile["schema_version"], 1)
        self.assertEqual(profile["profiles"][0]["matcher"]["udn"], "uuid:device")
        cfg = profile["profiles"][0]["pacer_config"]
        self.assertLessEqual(cfg["initial_fill_lead_ms"], 1200)
        self.assertEqual(cfg["max_overfeed_multiplier"], 1.0)
        self.assertFalse(profile["profiles"][0]["learned_from_stress_test"])

    def test_insufficient_or_invalid_capture_rejected(self):
        with self.assertRaises(ValueError):
            calibration.analyze([], 1000, 30)
        with self.assertRaises(ValueError):
            calibration.analyze([{"time": 1.0, "length": 1, "retransmission": False, "zero_window": False, "window": 1}], 0, 30)
        with self.assertRaises(ValueError):
            calibration.make_profile("", {}, {})


class CaptureTests(unittest.TestCase):
    def test_extracts_sender_data_and_receiver_zero_window(self):
        from unittest.mock import patch
        from types import SimpleNamespace
        output = "100\t10.0.0.1\t10.0.0.2\t18890\t40000\t0\t1000\t\t\t\t\n101\t10.0.0.2\t10.0.0.1\t40000\t18890\t0\t0\t\t\t1\t0\n"
        with patch.object(calibration.subprocess, 'run', return_value=SimpleNamespace(stdout=output)):
            rows = calibration.extract_rows('tshark', 'test.pcapng', '10.0.0.1', '10.0.0.2', 18890)
        self.assertEqual(rows[0]['length'], 1000)
        self.assertTrue(rows[1]['zero_window'])

    def test_rejects_incomplete_or_wrong_rate(self):
        rows = [{"time": t, "length": 1, "retransmission": False, "zero_window": False, "window": 0} for t in [0, 31]]
        with self.assertRaises(ValueError):
            calibration.analyze(rows, 1000, 30)

    def test_existing_output_is_not_overwritten(self):
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / 'existing.json'
            output.write_text('keep')
            result = calibration.main(['--interface', '1', '--sender', '192.168.1.1', '--renderer', '192.168.1.2', '--udn', 'uuid:test', '--output', str(output)])
            self.assertEqual(result, 1)
            self.assertEqual(output.read_text(), 'keep')


class WorkflowTests(unittest.TestCase):
    def test_two_capture_workflow_writes_scoped_candidate(self):
        import tempfile
        from unittest.mock import patch
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / 'profile.json'
            sample = {"duration_seconds": 40, "unique_payload_bytes": 10000, "max_lead_ms": 1600, "first_flow_event_seconds": None, "retransmissions": 0, "zero_windows": 0}
            with patch('builtins.input', return_value=''), patch.object(calibration, 'capture') as capture, patch.object(calibration, 'extract_rows', return_value=[]), patch.object(calibration, 'analyze', return_value=sample):
                status = calibration.main(['--interface', '1', '--sender', '192.168.1.1', '--renderer', '192.168.1.2', '--udn', 'uuid:test', '--output', str(output)])
            self.assertEqual(status, 0)
            self.assertEqual(capture.call_count, 2)
            written = __import__('json').loads(output.read_text())
            self.assertEqual(written['profiles'][0]['matcher']['udn'], 'uuid:test')
            self.assertEqual(written['calibration_evidence']['link'], 'wired')


class LinkAndMergeTests(unittest.TestCase):
    def test_wifi_profile_uses_adaptive_overfeed(self):
        evidence = {"max_lead_ms": 1800, "retransmissions": 0, "zero_windows": 0}
        profile = calibration.make_profile("uuid:wifi-unit", evidence, evidence, link="wifi")
        cfg = profile["profiles"][0]["pacer_config"]
        self.assertEqual(cfg["initial_overfeed_multiplier"], 1.08)
        self.assertEqual(cfg["max_overfeed_multiplier"], 1.12)
        self.assertFalse(cfg["lock_cruise_on_fill_or_backoff"])
        self.assertEqual(profile["calibration_evidence"]["link"], "wifi")

    def test_wired_profile_uses_cruise_lock_with_rwin_dip(self):
        evidence = {"max_lead_ms": 1800, "retransmissions": 1, "zero_windows": 0}
        profile = calibration.make_profile("uuid:wired-unit", evidence, evidence, link="wired")
        cfg = profile["profiles"][0]["pacer_config"]
        self.assertEqual(cfg["max_overfeed_multiplier"], 1.0)
        self.assertTrue(cfg["lock_cruise_on_fill_or_backoff"])
        self.assertEqual(cfg["relative_wnd_dip_pct"], 92)

    def test_merge_preserves_existing_creates_backup_and_guards_duplicate_udn(self):
        import json
        import tempfile
        evidence = {"max_lead_ms": 1600, "retransmissions": 0, "zero_windows": 0}
        candidate = calibration.make_profile("uuid:AAA-111", evidence, evidence, link="wifi")
        with tempfile.TemporaryDirectory() as tmp:
            reg = Path(tmp) / "renderer-profiles.json"
            reg.write_text(json.dumps({
                "schema_version": 1,
                "default_profile": {},
                "profiles": [{"id": "existing-other", "matcher": {"udn": "uuid:other"}, "pacer_config": {}}],
            }), encoding="utf-8")

            backup, action = calibration.merge_profile_into_registry(reg, candidate, replace_existing=False)
            self.assertEqual(action, "added")
            self.assertIsNotNone(backup)
            self.assertTrue(backup.is_file())
            merged = json.loads(reg.read_text(encoding="utf-8"))
            self.assertEqual([p["id"] for p in merged["profiles"]], ["calibrated-wifi", "existing-other"])

            # Duplicate UDN (even with different case / without uuid: prefix) refused unless replace_existing=True
            dup = calibration.make_profile("aaa-111", evidence, evidence, link="wired", profile_id="updated-wired")
            with self.assertRaises(ValueError):
                calibration.merge_profile_into_registry(reg, dup, replace_existing=False)

            backup2, action2 = calibration.merge_profile_into_registry(reg, dup, replace_existing=True)
            self.assertEqual(action2, "replaced")
            self.assertTrue(backup2.is_file())
            merged2 = json.loads(reg.read_text(encoding="utf-8"))
            self.assertEqual([p["id"] for p in merged2["profiles"]], ["updated-wired", "existing-other"])


if __name__ == "__main__":
    unittest.main()
