import importlib.util
import struct
import tempfile
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("gen", Path(__file__).with_name("gen_test_tracks.py"))
gen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gen)


class GeneratorTests(unittest.TestCase):
    def test_dsf_header_matches_core_parser_offsets(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "t.dsf"
            gen.write_dsf(p, 2)
            head = p.read_bytes()[:92]
            self.assertEqual(head[0:4], b"DSD ")
            self.assertEqual(head[28:32], b"fmt ")
            self.assertEqual(struct.unpack_from("<I", head, 56)[0], 11_289_600)
            self.assertEqual(struct.unpack_from("<I", head, 52)[0], 2)
            self.assertEqual(struct.unpack_from("<Q", head, 20)[0], 0)  # no metadata
            gen.verify_dsf(p, 2)

    def test_dsf_size_matches_declared_total(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "t.dsf"
            gen.write_dsf(p, 1)
            total = struct.unpack_from("<Q", p.read_bytes()[:20], 12)[0]
            self.assertEqual(total, p.stat().st_size)

    def test_dsd_tone_is_quiet_and_balanced(self):
        period = gen._dsd_period_bytes()
        ones = sum(bin(b).count("1") for b in period)
        self.assertAlmostEqual(ones / (len(period) * 8), 0.5, delta=0.02)

    def test_outputs_are_deterministic_and_verified(self):
        with tempfile.TemporaryDirectory() as a, tempfile.TemporaryDirectory() as b:
            for d in (a, b):
                self.assertEqual(gen.main(["--out-dir", d, "--seconds", "1"]), 0)
            for name in (gen.WAV_NAME, gen.DSF_NAME):
                self.assertEqual(gen.sha256(Path(a) / name), gen.sha256(Path(b) / name))

    def test_refuses_to_overwrite_different_file(self):
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / gen.WAV_NAME).write_bytes(b"user data")
            self.assertEqual(gen.main(["--out-dir", d, "--seconds", "1"]), 1)
            self.assertEqual((Path(d) / gen.WAV_NAME).read_bytes(), b"user data")


if __name__ == "__main__":
    unittest.main()
