"""Resilience tests for audio_index.build_index() with missing feature/model files."""
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest

from audio_index import AudioSimilarityIndex, build_index
from tamil_collection import MODELS


def _write_track_features(collection_root: Path, sha: str, feature_val: float, model_val: float):
    (collection_root / "features-v1").mkdir(parents=True, exist_ok=True)
    feat_payload = {
        "track": [
            {
                "timbre": [feature_val, 0.5, 0.3],
                "onsets": feature_val * 2.0,
                "bpm": 100.0 + feature_val * 20.0,
                "confidence": 1.2,
                "key": "C",
                "mode": "major",
                "strength": 0.8,
            }
        ]
    }
    (collection_root / "features-v1" / f"{sha}.json").write_text(
        json.dumps(feat_payload),
        encoding="utf8",
    )
    for model_name in MODELS:
        model_dir = collection_root / model_name
        model_dir.mkdir(parents=True, exist_ok=True)
        (model_dir / f"{sha}.json").write_text(
            json.dumps({"track": [model_val, 1.0 - model_val, 0.5, 0.25]}),
            encoding="utf8",
        )


class AudioIndexResilienceTests(unittest.TestCase):
    def test_build_index_skips_missing_feature_and_model_entries(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "collection"
            out = Path(tmp) / "audio_index.sqlite3"
            root.mkdir(parents=True, exist_ok=True)

            sha_ok_1 = "a" * 64
            sha_ok_2 = "b" * 64
            sha_missing_feat = "c" * 64
            sha_missing_model = "d" * 64

            _write_track_features(root, sha_ok_1, 0.2, 0.9)
            _write_track_features(root, sha_ok_2, 0.25, 0.85)

            # Present features-v1, missing model files.
            (root / "features-v1" / f"{sha_missing_model}.json").write_text(
                json.dumps({"track": {"tempo": 0.5, "energy": 0.5}}),
                encoding="utf8",
            )

            ready = [
                {"sha": sha_ok_1, "source": "s1.flac", "album": "Album 1", "year": 2001},
                {"sha": sha_ok_2, "source": "s2.flac", "album": "Album 2", "year": 2002},
                {"sha": sha_missing_feat, "source": "s3.flac", "album": "Album 3", "year": 2003},
                {"sha": sha_missing_model, "source": "s4.flac", "album": "Album 4", "year": 2004},
            ]
            (root / "ready.json").write_text(json.dumps(ready), encoding="utf8")

            summary = build_index(root, out, top_k=5)
            self.assertTrue(summary["index_rebuilt"])
            self.assertEqual(summary["track_count"], 2)
            self.assertEqual(summary["skipped_missing"], 2)
            self.assertTrue(out.is_file())

            idx = AudioSimilarityIndex(out)
            self.assertTrue(idx.has_seed(sha_ok_1))
            self.assertTrue(idx.has_seed(sha_ok_2))
            self.assertFalse(idx.has_seed(sha_missing_feat))
            self.assertFalse(idx.has_seed(sha_missing_model))
            neighbors = idx.neighbors(sha_ok_1, limit=5)
            self.assertEqual(len(neighbors), 1)
            self.assertEqual(neighbors[0][0], sha_ok_2)

    def test_build_index_preserves_existing_index_when_all_entries_missing(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "collection"
            out = Path(tmp) / "audio_index.sqlite3"
            root.mkdir(parents=True, exist_ok=True)

            # Seed an existing index file with sentinel data.
            conn = sqlite3.connect(out)
            conn.execute("CREATE TABLE index_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
            conn.execute("INSERT INTO index_meta VALUES ('sentinel', 'keep-me')")
            conn.commit()
            conn.close()
            original_bytes = out.read_bytes()

            ready = [
                {"sha": "e" * 64, "source": "m1.flac", "album": "Missing 1", "year": 2010},
                {"sha": "f" * 64, "source": "m2.flac", "album": "Missing 2", "year": 2011},
            ]
            (root / "ready.json").write_text(json.dumps(ready), encoding="utf8")

            summary = build_index(root, out, top_k=5)
            self.assertFalse(summary["index_rebuilt"])
            self.assertEqual(summary["track_count"], 0)
            self.assertEqual(summary["skipped_missing"], 2)
            self.assertEqual(out.read_bytes(), original_bytes)


if __name__ == "__main__":
    unittest.main()
