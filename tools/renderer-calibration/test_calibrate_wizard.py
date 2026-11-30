import importlib.util
import hashlib
import json
import signal
import subprocess
import tempfile
import unittest
from pathlib import Path, PurePosixPath
from unittest.mock import Mock, patch

spec = importlib.util.spec_from_file_location("wizard", Path(__file__).with_name("calibrate_wizard.py"))
wizard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wizard)


class WizardHelperTests(unittest.TestCase):
    def test_wired_ethernet_is_recommended_default_link_choice(self):
        self.assertEqual(wizard.LINK_OPTIONS[0][0], "wired")
        self.assertIn("recommended", wizard.LINK_OPTIONS[0][1])

    def test_wizard_combines_matching_media_streams_without_calibrate_helper(self):
        flows = {
            "0": [
                {"time": 0.0, "length": 400, "retransmission": False, "zero_window": False, "window": 1000},
                {"time": 2.0, "length": 400, "retransmission": False, "zero_window": False, "window": 1000},
            ],
            "1": [
                {"time": 0.5, "length": 400, "retransmission": False, "zero_window": False, "window": 1000},
                {"time": 1.0, "length": 0, "retransmission": False, "zero_window": True, "window": 0},
            ],
        }
        with patch.object(wizard.calibrate, "combine_media_streams", None, create=True):
            rows, count = wizard.combine_capture_streams(flows)
        self.assertEqual(count, 2)
        self.assertEqual([row["length"] for row in rows], [400, 400, 0, 400])
        self.assertTrue(rows[2]["zero_window"])

    def test_stop_capture_process_sends_interrupt_to_container_and_waits(self):
        proc = Mock()
        proc.poll.return_value = None
        proc.wait.side_effect = [subprocess.TimeoutExpired("docker run", 10), 0]
        with patch.object(wizard.subprocess, "run", return_value=Mock(returncode=0)) as run:
            wizard.stop_capture_process(proc, ["docker"], "capture-container")
        self.assertEqual(run.call_args_list[0].args[0], [
            "docker", "kill", "--signal=INT", "capture-container",
        ])
        self.assertEqual(run.call_args_list[1].args[0], [
            "docker", "stop", "--time", "3", "capture-container",
        ])
        self.assertEqual(proc.wait.call_args_list[1].kwargs["timeout"], 5)

    def test_stop_local_capture_sends_interrupt(self):
        proc = Mock()
        proc.poll.return_value = None
        proc.wait.return_value = 0
        wizard.stop_capture_process(proc, ["docker"], None)
        proc.send_signal.assert_called_once_with(signal.SIGINT)

    def test_writable_container_library_roots_excludes_offline_and_unwritable_roots(self):
        folders = [
            {"id": "offline", "path": "/smb/offline", "online": False},
            {"id": "readonly", "path": "/smb/readonly", "online": True},
            {"id": "writable", "path": "/smb/writable", "online": True},
        ]
        results = [Mock(returncode=code) for code in (0, 0, 1, 0, 0, 0)]
        with patch.object(wizard.subprocess, "run", side_effect=results):
            writable = wizard.writable_container_library_roots(["docker"], "engine", folders)
        self.assertEqual([folder["id"] for folder in writable], ["writable"])

    def test_choose_calibration_target_falls_back_to_writable_smb_root(self):
        folder = {"id": "smb1", "path": "/tmp/cadence-mounts/smb_abc", "online": True}
        with patch.object(wizard.subprocess, "run", return_value=Mock(returncode=0)):
            mode, host_dir, container_dir, scan_root, candidates = wizard.choose_calibration_target(
                ["docker"], "engine", [folder], Path("/mnt/Music"), PurePosixPath("/music"), False
            )
        self.assertEqual(mode, "container")
        self.assertIsNone(host_dir)
        self.assertEqual(container_dir, PurePosixPath("/tmp/cadence-mounts/smb_abc/cadence-calibration"))
        self.assertEqual(scan_root, folder)
        self.assertEqual(candidates, [folder])

    def test_streams_generated_file_to_container_atomically(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "calibration.wav"
            source.write_bytes(b"small generated test payload")
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            with patch.object(wizard, "container_file_sha256", side_effect=[None, digest]), \
                 patch.object(wizard.subprocess, "run", return_value=Mock(returncode=0)) as run:
                copied = wizard.write_host_file_to_container_atomic(
                    ["docker"], "engine", source,
                    PurePosixPath("/tmp/cadence-mounts/smb_abc/cadence-calibration/calibration.wav"), digest,
                )
        command = run.call_args.args[0]
        self.assertEqual(command[:4], ["docker", "exec", "-i", "engine"])
        self.assertIn("mv -f", command[-1])
        self.assertEqual(run.call_args.kwargs["stdin"].closed, True)
        self.assertTrue(copied)

    def test_streaming_refuses_existing_remote_file_with_different_checksum(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "calibration.wav"
            source.write_bytes(b"new payload")
            with patch.object(wizard, "container_file_sha256", return_value="0" * 64), \
                 patch.object(wizard.subprocess, "run") as run:
                with self.assertRaisesRegex(wizard.WizardError, "refusing to overwrite"):
                    wizard.write_host_file_to_container_atomic(
                        ["docker"], "engine", source,
                        PurePosixPath("/tmp/cadence-mounts/smb_abc/cadence-calibration/calibration.wav"),
                        "1" * 64,
                    )
                run.assert_not_called()

    def test_streaming_rejects_checksum_mismatch_after_copy(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "calibration.wav"
            source.write_bytes(b"small generated test payload")
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            with patch.object(wizard, "container_file_sha256", side_effect=[None, "0" * 64]), \
                 patch.object(wizard.subprocess, "run", return_value=Mock(returncode=0)):
                with self.assertRaisesRegex(wizard.WizardError, "Checksum verification failed after copying"):
                    wizard.write_host_file_to_container_atomic(
                        ["docker"], "engine", source,
                        PurePosixPath("/tmp/cadence-mounts/smb_abc/cadence-calibration/calibration.wav"), digest,
                    )

    def test_streaming_does_not_claim_matching_preexisting_track(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "calibration.wav"
            source.write_bytes(b"existing bytes")
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            with patch.object(wizard, "container_file_sha256", return_value=digest), \
                 patch.object(wizard.subprocess, "run") as run:
                copied = wizard.write_host_file_to_container_atomic(
                    ["docker"], "engine", source,
                    PurePosixPath("/tmp/cadence-mounts/smb_abc/cadence-calibration/calibration.wav"), digest,
                )
        self.assertFalse(copied)
        run.assert_not_called()

    def test_remove_container_tracks_removes_only_owned_files(self):
        owned = [PurePosixPath("/tmp/smb/cadence-calibration/calibration.wav")]
        with patch.object(wizard.subprocess, "run", return_value=Mock(returncode=0)) as run:
            wizard.remove_container_calibration_tracks(["docker"], "engine", owned)
        self.assertEqual(run.call_args_list[0].args[0][-3:], ["rm", "--", str(owned[0])])

    def test_inspect_container_mounts_maps_music_host_and_container_paths(self):
        mounts = [
            {"Destination": "/var/lib/cadence", "Type": "volume", "Name": "cadence_data"},
            {"Destination": "/music", "Type": "bind", "Source": "/mnt/Home Pool/Music", "RW": True},
        ]
        with patch.object(wizard.subprocess, "run", return_value=Mock(returncode=0, stdout=json.dumps(mounts))):
            data_mount, host_mount, container_mount, read_only = wizard.inspect_container_mounts(
                ["docker"], "engine"
            )
        self.assertEqual(data_mount, ("volume", "cadence_data"))
        self.assertEqual(host_mount, Path("/mnt/Home Pool/Music"))
        self.assertEqual(container_mount, PurePosixPath("/music"))
        self.assertFalse(read_only)

    def test_maps_calibration_host_path_and_finds_containing_configured_root(self):
        with tempfile.TemporaryDirectory() as tmp:
            host_mount = Path(tmp) / "Music Pool"
            host_target = host_mount / "cadence-calibration"
            container_target = wizard.map_host_path_to_container(
                host_target, host_mount, PurePosixPath("/music")
            )
        self.assertEqual(container_target, PurePosixPath("/music/cadence-calibration"))
        folders = [
            {"id": "other", "path": "/music/Classical"},
            {"id": "root", "path": "/music"},
        ]
        self.assertEqual(
            [folder["id"] for folder in wizard.configured_roots_containing(container_target, folders)],
            ["root"],
        )

    def test_calibration_directory_outside_configured_root_has_no_match(self):
        folders = [
            {"id": "classical", "path": "/music/Classical"},
            {"id": "offline", "path": "/music", "online": False},
        ]
        self.assertEqual(
            wizard.configured_roots_containing(PurePosixPath("/music/cadence-calibration"), folders),
            [],
        )

    def test_container_access_checks_directory_and_both_tracks_as_default_user(self):
        with patch.object(wizard.subprocess, "run", return_value=Mock(returncode=0)) as run:
            wizard.ensure_container_calibration_access(
                ["docker"], "engine", PurePosixPath("/music/cadence-calibration"), Path("/pool/Music/cadence-calibration")
            )
        self.assertEqual(run.call_count, 4)
        self.assertEqual(run.call_args_list[0].args[0][-3:], ["test", "-r", "/music/cadence-calibration"])
        self.assertEqual(run.call_args_list[1].args[0][-3:], ["test", "-x", "/music/cadence-calibration"])
        self.assertIn("calibration-redbook-44k1-16.wav", run.call_args_list[2].args[0][-1])
        self.assertIn("calibration-dsd256.dsf", run.call_args_list[3].args[0][-1])

    def test_container_access_failure_identifies_permission_and_host_path(self):
        with patch.object(wizard.subprocess, "run", return_value=Mock(returncode=1)):
            with self.assertRaisesRegex(wizard.WizardError, "cannot list the calibration directory"):
                wizard.ensure_container_calibration_access(
                    ["docker"], "engine", PurePosixPath("/music/cadence-calibration"), Path("/pool/Music/cadence-calibration")
                )

    def test_wait_for_scan_completion_tracks_queued_running_and_completed_status(self):
        client = Mock()
        client.scan_status.side_effect = [
            {"status": "queued", "processed": 0},
            {"status": "running", "processed": 15},
            {"status": "completed", "processed": 16},
        ]
        with patch.object(wizard.time, "sleep") as sleep:
            result = wizard.wait_for_scan_completion(client, timeout_seconds=60)
        self.assertEqual(result["status"], "completed")
        self.assertEqual(client.scan_status.call_count, 3)
        self.assertEqual(sleep.call_count, 2)

    def test_wait_for_scan_completion_stops_if_engine_defers_scan(self):
        client = Mock()
        client.scan_status.return_value = {"status": "queued", "deferred": True}
        with self.assertRaisesRegex(wizard.WizardError, "deferred"):
            wizard.wait_for_scan_completion(client, timeout_seconds=60)

    def test_scan_folders_can_target_only_the_containing_library_root(self):
        client = wizard.EngineClient("127.0.0.1", 4040, "eng", "lib", "tok", use_tls=False)
        with patch.object(client, "call", return_value={"status": "queued"}) as call_api:
            client.scan_folders(folder_id="folder-1")
        call_api.assert_called_once_with(
            "folders.scan", protocol_version=2,
            payload={"forceFull": False, "folderId": "folder-1"},
        )

    def test_load_renderer_registry_requires_profiles_list(self):
        valid = json.dumps({"schema_version": 1, "profiles": []}).encode()
        self.assertEqual(wizard.load_renderer_registry(valid, "test")['profiles'], [])
        with self.assertRaises(wizard.WizardError):
            wizard.load_renderer_registry(b'{"profiles":{}}', "test")

    def test_list_registry_backups_newest_first_and_choose_defaults_to_latest(self):
        with tempfile.TemporaryDirectory() as tmp:
            backup_dir = Path(tmp) / "backups"
            backup_dir.mkdir()
            old = backup_dir / "renderer-profiles.json.bak-20260101T000000Z"
            new = backup_dir / "renderer-profiles.json.bak-20260201T000000Z"
            old.touch()
            new.touch()
            backups = wizard.list_registry_backups(tmp)
            self.assertEqual(backups, [new, old])
            with patch("builtins.input", return_value=""):
                self.assertEqual(wizard.choose_registry_backup(backups), new)

    def test_rollback_refuses_active_engine_before_writing(self):
        with tempfile.TemporaryDirectory() as tmp:
            backups = Path(tmp) / "backups"
            backups.mkdir()
            selected = backups / "renderer-profiles.json.bak-20260201T000000Z"
            selected.write_text('{"schema_version":1,"profiles":[]}', encoding="utf-8")
            args = type("Args", (), {"install_dir": tmp, "control_port": 4040, "http": True})()
            identity = json.dumps({"engineId": "eng", "libraryId": "lib"}).encode()
            with patch.object(wizard, "is_truenas", return_value=False), \
                 patch.object(wizard, "docker_prefix", return_value=["docker"]), \
                 patch.object(wizard, "find_install_dir", return_value=Path(tmp)), \
                 patch.object(wizard, "find_engine_container", return_value="new-cid"), \
                 patch.object(wizard, "read_container_file", side_effect=[identity, b"token"]), \
                 patch.object(wizard, "EngineClient") as client_type, \
                 patch.object(wizard, "write_container_file_atomic") as write_atomic, \
                 patch("builtins.input", return_value=""):
                client = client_type.return_value
                client.snapshot.return_value = {"playback": {"activity": "playing"}}
                with self.assertRaisesRegex(wizard.WizardError, "currently 'playing'"):
                    wizard.run_rollback(args)
                write_atomic.assert_not_called()

    def test_rollback_restores_selected_valid_backup_to_current_container(self):
        with tempfile.TemporaryDirectory() as tmp:
            backups = Path(tmp) / "backups"
            backups.mkdir()
            selected = backups / "renderer-profiles.json.bak-20260201T000000Z"
            restored = b'{"schema_version":1,"profiles":[]}'
            selected.write_bytes(restored)
            args = type("Args", (), {"install_dir": tmp, "control_port": 4040, "http": True})()
            identity = json.dumps({"engineId": "eng", "libraryId": "lib"}).encode()
            with patch.object(wizard, "is_truenas", return_value=False), \
                 patch.object(wizard, "docker_prefix", return_value=["docker"]), \
                 patch.object(wizard, "find_install_dir", return_value=Path(tmp)), \
                 patch.object(wizard, "find_engine_container", return_value="new-cid"), \
                 patch.object(wizard, "read_container_file", side_effect=[identity, b"token", None]), \
                 patch.object(wizard, "EngineClient") as client_type, \
                 patch.object(wizard, "write_container_file_atomic") as write_atomic, \
                 patch.object(wizard, "prompt_yes_no", return_value=False), \
                 patch("builtins.input", return_value=""):
                client_type.return_value.snapshot.return_value = {"playback": {"activity": "idle"}}
                self.assertEqual(wizard.run_rollback(args), 0)
                write_atomic.assert_called_once_with(
                    ["docker"], "new-cid", "/var/lib/cadence/renderer-profiles.json", restored
                )

    def test_parse_ssdp_response_extracts_udn_and_location_ip(self):
        raw = (
            "HTTP/1.1 200 OK\r\n"
            "LOCATION: http://192.168.1.106:49152/description.xml\r\n"
            "USN: uuid:6610f352-d5a1-b8dc-ffff-ffffc0860aa6::urn:schemas-upnp-org:device:MediaRenderer:1\r\n"
        )
        parsed = wizard.parse_ssdp_response(raw, "192.168.1.99")
        self.assertEqual(parsed["udn"], "uuid:6610f352-d5a1-b8dc-ffff-ffffc0860aa6")
        self.assertEqual(parsed["ip"], "192.168.1.106")

    def test_parse_ip_route_output_extracts_dev_and_src(self):
        out = "192.168.1.106 dev br0 src 192.168.1.6 uid 0 \n    cache "
        dev, src = wizard.parse_ip_route_output(out)
        self.assertEqual(dev, "br0")
        self.assertEqual(src, "192.168.1.6")

    def test_cross_check_delivery_flags_pacer_off_and_retrans_mismatch(self):
        tshark = {"retransmissions": 0, "zero_windows": 2}
        snap = {"pacerEnabled": False, "retransBytes": 4096, "flowControlEvents": 0}
        warnings = wizard.cross_check_delivery(tshark, snap)
        self.assertEqual(len(warnings), 3)

    def test_find_calibration_tracks_pages_catalog(self):
        client = wizard.EngineClient("127.0.0.1", 4040, "eng", "lib", "tok", use_tls=False)
        pages = [
            {
                "tracks": [{"id": "t1", "title": "calibration-redbook-44k1-16"}],
                "nextCursor": "c2",
            },
            {
                "tracks": [{"id": "t2", "title": "calibration-dsd256"}],
                "nextCursor": None,
            },
        ]
        with patch.object(client, "call", side_effect=pages) as call_api:
            found = client.find_calibration_tracks()
        self.assertEqual(found, {"redbook": "t1", "dsd256": "t2"})
        self.assertEqual(call_api.call_count, 2)
        self.assertTrue(all(call.kwargs["protocol_version"] == 1 for call in call_api.call_args_list))
        self.assertTrue(all(call.kwargs["payload"]["limit"] == 200 for call in call_api.call_args_list))

    def test_rejects_out_of_range_seconds(self):
        self.assertEqual(wizard.main(["--seconds", "10"]), 2)

    def test_discover_renderers_falls_back_to_ssdp_when_outputs_api_unsupported(self):
        client = wizard.EngineClient("127.0.0.1", 4040, "eng", "lib", "tok", use_tls=False)
        ssdp = {"6610f352": {"udn": "uuid:6610f352", "ip": "192.168.1.106", "location": "http://192.168.1.106/desc.xml"}}
        with patch.object(client, "scan_outputs", side_effect=wizard.WizardError("invalid_payload")), \
             patch.object(wizard, "discover_ssdp_renderers", return_value=ssdp), \
             patch.object(wizard, "fetch_upnp_friendly_name", return_value="ROSE-67 (RS130)"):
            found = wizard.discover_renderers(client, {"output": {"id": "rs130-main", "label": "ROSE-67"}})
        self.assertEqual(len(found), 1)
        self.assertEqual(found[0]["display_name"], "ROSE-67 (RS130)")
        self.assertEqual(found[0]["udn"], "uuid:6610f352")
        self.assertEqual(found[0]["ip"], "192.168.1.106")
        self.assertFalse(found[0]["supports_select"])


if __name__ == "__main__":
    unittest.main()
