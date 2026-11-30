import importlib.util
import unittest
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("wizard", Path(__file__).with_name("calibrate_wizard.py"))
wizard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wizard)


class WizardHelperTests(unittest.TestCase):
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
                "tracks": [{"id": "t1", "path": "/music/cadence-calibration/calibration-redbook-44k1-16.wav"}],
                "nextCursor": "c2",
            },
            {
                "tracks": [{"id": "t2", "path": "/music/cadence-calibration/calibration-dsd256.dsf"}],
                "nextCursor": None,
            },
        ]
        with patch.object(client, "call", side_effect=pages):
            found = client.find_calibration_tracks()
        self.assertEqual(found, {"redbook": "t1", "dsd256": "t2"})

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
