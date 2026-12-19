"""Unit tests for recording reconciliation, PGGB DSD edition resolution, and More Like This."""
import hashlib
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
import wave

from aiohttp.test_utils import AioHTTPTestCase, TestClient, TestServer
import numpy as np

from audio_embed import BaseAcousticExtractor, EmbeddingStore
from audio_index import AudioSimilarityIndex
from audio_stage import AudioStageStore
from audio_worker import run_extraction_pass
from gpu_coord import GpuCoordinator
from ingest import IngestStore
from more_like_this import MoreLikeThisResolver
from reconcile import (
    build_recording_groups,
    reconcile_collection,
    select_preferred_edition,
    sha256_rel_v1,
    strip_edition_tags,
)
from server import application


def _make_snapshot():
    return {
        "version": 1,
        "library": "lib_tamil",
        "generation": "gen_1",
        "revision": 42,
        "as_of": "2026-12-18T00:00:00Z",
        "tracks": [
            {
                "id": "trk_seed_wav",
                "recording": "rel_angadi:Aval Appadi Ondrum",
                "title": "Aval Appadi Ondrum",
                "album": "Angadi Theru",
                "composer": "G.V. Prakash Kumar",
                "singers": ["Vineeth Sreenivasan"],
                "seconds": 240,
                "release_id": "rel_angadi_wav",
                "format": "WAV",
                "sample_rate": 44100,
                "bit_depth": 16,
                "collection_rel_sha256": sha256_rel_v1("2010s/Angadi Theru/01 Aval.wav"),
            },
            {
                "id": "trk_seed_dsd",
                "recording": "rel_angadi_pggb:Aval Appadi Ondrum",
                "title": "Aval Appadi Ondrum",
                "album": "Angadi Theru (PGGB)",
                "composer": "G.V. Prakash Kumar",
                "singers": ["Vineeth Sreenivasan"],
                "seconds": 240,
                "release_id": "rel_angadi_dsd",
                "format": "DSF",
                "edition": "PGGB",
                "sample_rate": 11289600,
                "bit_depth": 1,
            },
            {
                "id": "trk_m1_wav",
                "recording": "rel_va:Nenjukkul Peidhidum",
                "title": "Nenjukkul Peidhidum",
                "album": "Vaaranam Aayiram",
                "composer": "Harris Jayaraj",
                "singers": ["Hariharan"],
                "seconds": 368,
                "release_id": "rel_va_wav",
                "format": "WAV",
                "sample_rate": 44100,
                "bit_depth": 16,
                "collection_rel_sha256": sha256_rel_v1("2000s/Vaaranam Aayiram/01 Nenjukkul.wav"),
            },
            {
                "id": "trk_m1_dsd",
                "recording": "rel_va_pggb:Nenjukkul Peidhidum",
                "title": "Nenjukkul Peidhidum",
                "album": "Vaaranam Aayiram (PGGB)",
                "composer": "Harris Jayaraj",
                "singers": ["Hariharan"],
                "seconds": 369,
                "release_id": "rel_va_dsd",
                "format": "DSF",
                "edition": "PGGB",
                "sample_rate": 11289600,
                "bit_depth": 1,
            },
            {
                "id": "trk_m2_wav",
                "recording": "rel_sok:Munbe Vaa",
                "title": "Munbe Vaa",
                "album": "Sillunu Oru Kaadhal",
                "composer": "A.R. Rahman",
                "singers": ["Shreya Ghoshal", "Naresh Iyer"],
                "seconds": 359,
                "release_id": "rel_sok_wav",
                "format": "WAV",
                "sample_rate": 44100,
                "bit_depth": 16,
                "collection_rel_sha256": sha256_rel_v1("2000s/Sillunu Oru Kaadhal/01 Munbe Vaa.wav"),
            },
            {
                "id": "trk_m2_alt_vocal",
                "recording": "rel_sok_alt:Munbe Vaa",
                "title": "Munbe Vaa",
                "album": "Sillunu Oru Kaadhal (Unplugged)",
                "composer": "A.R. Rahman",
                "singers": ["A.R. Rahman"],
                "seconds": 359,
                "release_id": "rel_sok_alt",
                "format": "WAV",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
            {
                "id": "trk_m3_wav",
                "recording": "rel_dt:Vizhigalil Oru Vaanavil",
                "title": "Vizhigalil Oru Vaanavil",
                "album": "Deiva Thirumagal",
                "composer": "G.V. Prakash Kumar",
                "singers": ["Saindhavi"],
                "seconds": 370,
                "release_id": "rel_dt_wav",
                "format": "WAV",
                "sample_rate": 44100,
                "bit_depth": 16,
                "collection_rel_sha256": sha256_rel_v1("2010s/Deiva Thirumagal/01 Vizhigalil.wav"),
            },
            {
                "id": "trk_m4_wav",
                "recording": "rel_paiyaa:Thuli Thuli",
                "title": "Thuli Thuli",
                "album": "Paiyaa",
                "composer": "Yuvan Shankar Raja",
                "singers": ["Haricharan", "Tanvi Shah"],
                "seconds": 284,
                "release_id": "rel_paiyaa_wav",
                "format": "WAV",
                "sample_rate": 44100,
                "bit_depth": 16,
                "collection_rel_sha256": sha256_rel_v1("2010s/Paiyaa/01 Thuli Thuli.wav"),
            },
            {
                "id": "trk_m4_dsd",
                "recording": "rel_paiyaa_pggb:Thuli Thuli",
                "title": "Thuli Thuli",
                "album": "Paiyaa (PGGB)",
                "composer": "Yuvan Shankar Raja",
                "singers": ["Haricharan", "Tanvi Shah"],
                "seconds": 284,
                "release_id": "rel_paiyaa_dsd",
                "format": "DSF",
                "edition": "PGGB",
                "sample_rate": 5644800,
                "bit_depth": 1,
            },
            {
                "id": "trk_m5_wav",
                "recording": "rel_mk:Vennilave",
                "title": "Vennilave",
                "album": "Minsara Kanavu",
                "composer": "A.R. Rahman",
                "singers": ["Hariharan", "Sadhana Sargam"],
                "seconds": 350,
                "release_id": "rel_mk_wav",
                "format": "WAV",
                "sample_rate": 44100,
                "bit_depth": 16,
                "collection_rel_sha256": sha256_rel_v1("1990s/Minsara Kanavu/01 Vennilave.wav"),
            },
            {
                "id": "trk_m6_wav",
                "recording": "rel_k:Kannaana Kanney",
                "title": "Kannaana Kanney",
                "album": "Viswasam",
                "composer": "D. Imman",
                "singers": ["Sid Sriram"],
                "seconds": 270,
                "release_id": "rel_viswasam_wav",
                "format": "WAV",
                "sample_rate": 44100,
                "bit_depth": 16,
                "collection_rel_sha256": sha256_rel_v1("2010s/Viswasam/01 Kannaana.wav"),
            },
            {
                "id": "trk_new_unanalyzed",
                "recording": "rel_new:New Song",
                "title": "New Song",
                "album": "New Film",
                "composer": "G.V. Prakash Kumar",
                "singers": ["Saindhavi"],
                "seconds": 250,
                "release_id": "rel_new",
                "format": "WAV",
            },
        ],
    }


def _make_ready_and_index(tmpdir: Path):
    ready = [
        {"sha": "a" * 64, "source": r"2010s\Angadi Theru\01 Aval.wav", "album": "Angadi Theru", "title": "Aval Appadi Ondrum"},
        {"sha": "b" * 64, "source": r"2000s\Vaaranam Aayiram\01 Nenjukkul.wav", "album": "Vaaranam Aayiram", "title": "Nenjukkul Peidhidum"},
        {"sha": "c" * 64, "source": r"2000s\Sillunu Oru Kaadhal\01 Munbe Vaa.wav", "album": "Sillunu Oru Kaadhal", "title": "Munbe Vaa"},
        {"sha": "d" * 64, "source": r"2010s\Deiva Thirumagal\01 Vizhigalil.wav", "album": "Deiva Thirumagal", "title": "Vizhigalil Oru Vaanavil"},
        {"sha": "e" * 64, "source": r"2010s\Paiyaa\01 Thuli Thuli.wav", "album": "Paiyaa", "title": "Thuli Thuli"},
        {"sha": "f" * 64, "source": r"1990s\Minsara Kanavu\01 Vennilave.wav", "album": "Minsara Kanavu", "title": "Vennilave"},
        {"sha": "1" * 64, "source": r"2010s\Viswasam\01 Kannaana.wav", "album": "Viswasam", "title": "Kannaana Kanney"},
    ]
    ready_path = tmpdir / "ready.json"
    ready_path.write_text(json.dumps(ready), encoding="utf8")

    index_path = tmpdir / "audio_index.sqlite3"
    conn = sqlite3.connect(index_path)
    conn.executescript(
        """
        CREATE TABLE index_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE seed_neighbors (
            seed_sha TEXT NOT NULL,
            rank INTEGER NOT NULL,
            candidate_sha TEXT NOT NULL,
            score REAL NOT NULL,
            PRIMARY KEY (seed_sha, rank)
        ) WITHOUT ROWID;
        """
    )
    neighbors = [
        ("a" * 64, 1, "b" * 64, 0.96),
        ("a" * 64, 2, "c" * 64, 0.93),
        ("a" * 64, 3, "d" * 64, 0.90),
        ("a" * 64, 4, "e" * 64, 0.88),
        ("a" * 64, 5, "f" * 64, 0.85),
        ("a" * 64, 6, "1" * 64, 0.82),
    ]
    conn.executemany("INSERT INTO seed_neighbors VALUES (?, ?, ?, ?)", neighbors)
    conn.execute("INSERT INTO index_meta VALUES ('version', '1')")
    conn.commit()
    conn.close()
    return ready_path, index_path


class MoreLikeThisTests(unittest.TestCase):
    def test_recording_groups_link_pggb_dsd_without_merging_distinct_vocals(self):
        snap = _make_snapshot()
        grouping = build_recording_groups(snap["tracks"])
        t2g = grouping["track_to_group"]
        self.assertEqual(t2g["trk_seed_wav"], t2g["trk_seed_dsd"])
        self.assertEqual(t2g["trk_m1_wav"], t2g["trk_m1_dsd"])
        self.assertEqual(t2g["trk_m4_wav"], t2g["trk_m4_dsd"])
        # Distinct vocal version with same title/album base must NOT merge
        self.assertNotEqual(t2g["trk_m2_wav"], t2g["trk_m2_alt_vocal"])
        self.assertEqual(grouping["dsd_linked_groups"], 3)

    def test_dsd_seed_resolves_to_wav_analysis_and_prefers_dsd_editions(self):
        snap = _make_snapshot()
        with tempfile.TemporaryDirectory() as td:
            ready_path, index_path = _make_ready_and_index(Path(td))
            resolver = MoreLikeThisResolver(index_path=index_path, ready_path=ready_path)

            # Seed is the PGGB DSD track even though only WAV was analyzed
            resp = resolver.preview_similar(
                snap,
                {
                    "version": 1,
                    "mode": "similar",
                    "seed": "trk_seed_dsd",
                    "library": "lib_tamil",
                    "exclude": [],
                    "limit": 5,
                    "prefer_dsd": True,
                },
            )
            self.assertEqual(resp["ranking_source"], "audio_index_v1")
            ids = [r["id"] for r in resp["results"]]
            self.assertEqual(
                ids,
                ["trk_m1_dsd", "trk_m2_wav", "trk_m3_wav", "trk_m4_dsd", "trk_m5_wav"],
            )
            self.assertTrue(resp["results"][0]["preferred_dsd_used"])
            self.assertEqual(resp["results"][0]["composer"], "Harris Jayaraj")
            self.assertEqual(resp["results"][0]["release_id"], "rel_va_dsd")
            self.assertEqual(resp["results"][0]["format"], "DSF")
            self.assertFalse(resp["results"][1]["preferred_dsd_used"])

    def test_explicit_wav_preference_returns_wav_editions(self):
        snap = _make_snapshot()
        with tempfile.TemporaryDirectory() as td:
            ready_path, index_path = _make_ready_and_index(Path(td))
            resolver = MoreLikeThisResolver(index_path=index_path, ready_path=ready_path)
            resp = resolver.preview_similar(
                snap,
                {
                    "version": 1,
                    "mode": "similar",
                    "seed": "trk_seed_wav",
                    "limit": 5,
                    "prefer_dsd": False,
                },
            )
            ids = [r["id"] for r in resp["results"]]
            self.assertEqual(
                ids,
                ["trk_m1_wav", "trk_m2_wav", "trk_m3_wav", "trk_m4_wav", "trk_m5_wav"],
            )

    def test_queued_wav_excludes_dsd_counterpart_and_refills(self):
        snap = _make_snapshot()
        with tempfile.TemporaryDirectory() as td:
            ready_path, index_path = _make_ready_and_index(Path(td))
            resolver = MoreLikeThisResolver(index_path=index_path, ready_path=ready_path)
            # Exclude WAV of Nenjukkul Peidhidum -> DSD counterpart must also be skipped, refilling with rank 6!
            resp = resolver.preview_similar(
                snap,
                {
                    "version": 1,
                    "mode": "similar",
                    "seed": "trk_seed_wav",
                    "exclude": ["trk_m1_wav"],
                    "limit": 5,
                    "prefer_dsd": True,
                },
            )
            ids = [r["id"] for r in resp["results"]]
            self.assertNotIn("trk_m1_wav", ids)
            self.assertNotIn("trk_m1_dsd", ids)
            self.assertEqual(len(ids), 5)
            self.assertEqual(ids[-1], "trk_m6_wav")

    def test_library_mismatch_fails_closed(self):
        snap = _make_snapshot()
        resolver = MoreLikeThisResolver()
        with self.assertRaisesRegex(ValueError, "Library mismatch"):
            resolver.preview_similar(
                snap,
                {"version": 1, "mode": "similar", "seed": "trk_seed_wav", "library": "lib_other"},
            )

    def test_unanalyzed_new_song_falls_back_to_metadata_with_notice(self):
        snap = _make_snapshot()
        with tempfile.TemporaryDirectory() as td:
            ready_path, index_path = _make_ready_and_index(Path(td))
            resolver = MoreLikeThisResolver(index_path=index_path, ready_path=ready_path)
            resp = resolver.preview_similar(
                snap,
                {"version": 1, "mode": "similar", "seed": "trk_new_unanalyzed", "limit": 5},
            )
            self.assertEqual(resp["ranking_source"], "metadata_fallback")
            self.assertIn("notice", resp)
            self.assertTrue(len(resp["results"]) >= 1)

    def test_metadata_fallback_excludes_seed_album_and_deduplicates_albums(self):
        snap = _make_snapshot()
        snap["tracks"].extend([
            {
                "id": "trk_new_same_album_2",
                "recording": "rel_new:New Song 2",
                "title": "New Song 2",
                "album": "New Film (PGGB)",
                "composer": "G.V. Prakash Kumar",
                "singers": ["Saindhavi"],
                "seconds": 240,
                "release_id": "rel_new_pggb",
                "format": "DSF",
            },
            {
                "id": "trk_other_gv_2",
                "recording": "rel_dt:Another DT Song",
                "title": "Another DT Song",
                "album": "Deiva Thirumagal",
                "composer": "G.V. Prakash Kumar",
                "singers": ["Saindhavi"],
                "seconds": 260,
                "release_id": "rel_dt_wav",
                "format": "WAV",
            },
        ])
        resolver = MoreLikeThisResolver()
        resp = resolver.preview_similar(
            snap,
            {"version": 1, "mode": "similar", "seed": "trk_new_unanalyzed", "limit": 5},
        )
        albums = [r["album"] for r in resp["results"]]
        self.assertNotIn("New Film (PGGB)", albums)
        self.assertNotIn("New Film", albums)
        self.assertEqual(len({a.split("(")[0].strip() for a in albums[:2]}), 2)

    def test_reconcile_strips_folder_and_track_prefixes_and_extracts_release_id(self):
        self.assertEqual(strip_edition_tags(r"G. V. Prakash Kumar\Angaadi Theru"), "Angaadi Theru")
        snap = {
            "version": 1,
            "library": "lib_tamil",
            "generation": "gen_1",
            "revision": 42,
            "as_of": "2026-12-18T00:00:00Z",
            "tracks": [
                {
                    "id": "trk_angadi_ep",
                    "recording": "release_abc123:Aval Appadi Onrum",
                    "title": "Aval Appadi Onrum",
                    "album": "Angadi Theru (Original Motion Picture Soundtrack) - EP",
                    "composer": "G.V. Prakash Kumar",
                    "singers": ["Vineeth Sreenivasan"],
                    "seconds": 258,
                },
                {
                    "id": "trk_va",
                    "recording": "release_def456:Nenjukkul Peidhidum",
                    "title": "Nenjukkul Peidhidum",
                    "album": "Vaaranam Aayiram",
                    "composer": "Harris Jayaraj",
                    "singers": ["Hariharan"],
                    "seconds": 368,
                },
            ],
        }
        with tempfile.TemporaryDirectory() as td:
            td_path = Path(td)
            ready = [
                {
                    "sha": "a" * 64,
                    "source": r"G. V. Prakash Kumar\Angaadi Theru\01 Aval Appadi Onrum.wav",
                    "album": r"G. V. Prakash Kumar\Angaadi Theru",
                    "title": "01 Aval Appadi Onrum",
                },
                {
                    "sha": "b" * 64,
                    "source": r"Vaaranam Aayiram\01 Nenjukkul.wav",
                    "album": "Vaaranam Aayiram",
                    "title": "Nenjukkul Peidhidum",
                },
            ]
            ready_path = td_path / "ready.json"
            ready_path.write_text(json.dumps(ready), encoding="utf8")
            dur_path = td_path / "durations.json"
            dur_path.write_text(json.dumps({"a" * 64: 258, "b" * 64: 368}), encoding="utf8")

            index_path = td_path / "audio_index.sqlite3"
            conn = sqlite3.connect(index_path)
            conn.executescript(
                """
                CREATE TABLE index_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE seed_neighbors (
                    seed_sha TEXT NOT NULL,
                    rank INTEGER NOT NULL,
                    candidate_sha TEXT NOT NULL,
                    score REAL NOT NULL,
                    PRIMARY KEY (seed_sha, rank)
                ) WITHOUT ROWID;
                """
            )
            conn.execute("INSERT INTO seed_neighbors VALUES (?, 1, ?, 0.95)", ("a" * 64, "b" * 64))
            conn.execute("INSERT INTO index_meta VALUES ('version', '1')")
            conn.commit()
            conn.close()

            report = reconcile_collection(ready, snap, durations_by_sha={"a" * 64: 258, "b" * 64: 368})
            self.assertEqual(report["counts"]["matched_unique_title_dur"], 1)
            self.assertEqual(report["track_id_to_sha"].get("trk_angadi_ep"), "a" * 64)

            resolver = MoreLikeThisResolver(
                index_path=index_path,
                ready_path=ready_path,
                durations_path=dur_path,
            )
            resp = resolver.preview_similar(
                snap,
                {"version": 1, "mode": "similar", "seed": "trk_angadi_ep", "limit": 5},
            )
            self.assertEqual(resp["ranking_source"], "audio_index_v1")
            self.assertEqual(resp["results"][0]["id"], "trk_va")
            self.assertEqual(resp["results"][0]["release_id"], "release_def456")
            self.assertEqual(resp["seed_track"]["release_id"], "release_abc123")


class MoreLikeThisServerTests(AioHTTPTestCase):
    async def get_application(self):
        self._tmp = tempfile.TemporaryDirectory()
        ready_path, index_path = _make_ready_and_index(Path(self._tmp.name))
        resolver = MoreLikeThisResolver(index_path=index_path, ready_path=ready_path)
        return application(_make_snapshot(), ["https://cadence.local"], similar_resolver=resolver)

    async def tearDownAsync(self):
        await super().tearDownAsync()
        self._tmp.cleanup()

    async def test_query_route_serves_more_like_this_with_dsd_preference(self):
        resp = await self.client.post(
            "/v1/query",
            headers={"Origin": "https://cadence.local"},
            json={
                "version": 1,
                "mode": "similar",
                "seed": "trk_seed_dsd",
                "library": "lib_tamil",
                "limit": 5,
                "prefer_dsd": True,
            },
        )
        self.assertEqual(resp.status, 200)
        body = await resp.json()
        self.assertEqual(body["ranking_source"], "audio_index_v1")
        self.assertEqual(len(body["results"]), 5)
        self.assertEqual(body["results"][0]["id"], "trk_m1_dsd")


def _write_pcm_wav(path: Path, duration_secs: float = 10.0, sr: int = 24000, freq: float = 440.0) -> bytes:
    n = int(duration_secs * sr)
    t = np.arange(n, dtype=np.float32) / sr
    sig = 0.25 * np.sin(2.0 * np.pi * freq * t)
    pcm = (sig * 32767.0).astype("<i2")
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        wf.writeframes(pcm.tobytes())
    return path.read_bytes()


class _StubExtractor(BaseAcousticExtractor):
    def __init__(self, model_id, sr=24000, dim=16, seed=1):
        self.model_id = model_id
        self.sample_rate = sr
        self.max_window_sec = 30.0
        self.min_window_sec = 1.0
        self.model = None
        self.model_revision = "rev-stub-1"
        self._dim = dim
        self._seed = seed

    def load(self):
        self.model = object()

    def unload(self):
        self.model = None

    def embed_window(self, samples_1d):
        if self.model is None:
            self.load()
        rng = np.random.default_rng(self._seed + int(abs(float(np.mean(samples_1d))) * 100000))
        vec = rng.standard_normal(self._dim).astype(np.float32)
        vec[0] += 1.0
        return vec


class AutomaticCoverageTests(unittest.TestCase):
    def test_reconcile_direct_track_id_and_duplicate_aliases(self):
        snap = _make_snapshot()
        ready = [
            {
                "sha": "a" * 64,
                "track_id": "trk_seed_wav",
                "source": "staged/trk_seed_wav.wav",
                "album": "Angadi Theru",
                "title": "Aval Appadi Ondrum",
                "alias_track_ids": ["trk_new_unanalyzed"],
            }
        ]
        report = reconcile_collection(ready, snap)
        self.assertEqual(report["counts"]["matched_track_id"], 1)
        self.assertEqual(report["track_id_to_sha"].get("trk_seed_wav"), "a" * 64)
        # PGGB twin of trk_seed_wav is automatically covered via recording group
        self.assertEqual(report["track_id_to_sha"].get("trk_seed_dsd"), "a" * 64)
        # Duplicate-content alias binds trk_new_unanalyzed to the same SHA
        self.assertEqual(report["track_id_to_sha"].get("trk_new_unanalyzed"), "a" * 64)

    def test_audio_needed_endpoint_skips_indexed_pggb_staged_and_failed(self):
        import asyncio

        async def _run():
            snap = _make_snapshot()
            with tempfile.TemporaryDirectory() as td:
                td_path = Path(td)
                ready_path, index_path = _make_ready_and_index(td_path)
                # Populate seed_neighbors rows for all 7 SHAs in _make_ready_and_index
                iconn = sqlite3.connect(index_path)
                try:
                    for s in ("b" * 64, "c" * 64, "d" * 64, "e" * 64, "f" * 64, "1" * 64):
                        iconn.execute(
                            "INSERT INTO seed_neighbors VALUES (?, 1, ?, 0.9)",
                            (s, "a" * 64),
                        )
                    iconn.commit()
                finally:
                    iconn.close()
                db_path = td_path / "ingest.sqlite3"
                ingest_tok = "ingest-secret-token"
                ingest_digest = hashlib.sha256(ingest_tok.encode()).hexdigest()
                store = IngestStore(db_path, initial_snapshot=snap)
                stage = AudioStageStore(db_path, td_path / "staging")
                embed = EmbeddingStore(db_path)

                # Stage one verified file for trk_new_unanalyzed (already uploaded, awaiting GPU)
                raw = b"RIFF0000WAVE"
                sha = hashlib.sha256(raw).hexdigest()
                stage.ingest_chunk(
                    library=snap["library"],
                    generation=snap["generation"],
                    track_id="trk_new_unanalyzed",
                    file_rev="rev1",
                    total_bytes=len(raw),
                    offset=0,
                    chunk=raw,
                    chunk_sha256=sha,
                    is_final=True,
                    final_sha256=sha,
                    file_ext="wav",
                )
                # Record a permanent failure for trk_m2_alt_vocal
                embed.record_failure(
                    audio_sha256="f" * 64,
                    track_id="trk_m2_alt_vocal",
                    model_id="essentia",
                    error_kind="silent_or_short",
                    error_message="under 8s",
                )

                # Add another truly missing track to snap
                snap2 = dict(snap, revision=43, tracks=list(snap["tracks"]) + [{
                    "id": "trk_brand_new",
                    "recording": "rel_brand:Brand New",
                    "title": "Brand New",
                    "album": "English Album",
                    "seconds": 210,
                    "format": "FLAC",
                }])
                store.ingest_catalogue_batch({
                    "version": 1,
                    "mode": "snapshot",
                    "library": snap2["library"],
                    "generation": snap2["generation"],
                    "revision": 43,
                    "as_of": "2026-12-18T01:00:00Z",
                    "batch_id": "b-43",
                    "page_index": 0,
                    "total_pages": 1,
                    "total_tracks": len(snap2["tracks"]),
                    "tracks": snap2["tracks"],
                })

                resolver = MoreLikeThisResolver(index_path=index_path, ready_path=ready_path)
                app = application(
                    snap,
                    ["https://cadence.local"],
                    ingest_digest=ingest_digest,
                    store=store,
                    audio_stage=stage,
                    similar_resolver=resolver,
                )
                async with TestClient(TestServer(app)) as client:
                    # Unauthorized rejected
                    r_unauth = await client.post("/v1/audio/needed", json={})
                    self.assertEqual(r_unauth.status, 401)

                    # Authorized returns only trk_brand_new (skips 7 WAV + 2 PGGB twins + 1 staged + 1 failed)
                    r_ok = await client.post(
                        "/v1/audio/needed",
                        headers={"Authorization": f"Bearer {ingest_tok}"},
                        json={"library": snap2["library"], "generation": snap2["generation"]},
                    )
                    self.assertEqual(r_ok.status, 200)
                    body = await r_ok.json()
                    self.assertEqual(body["missing_track_ids"], ["trk_brand_new"])
                    self.assertEqual(body["covered_count"], 10)
                    self.assertEqual(body["total_tracks"], 13)

        asyncio.run(_run())

    def test_unified_audio_worker_extracts_aliases_and_rebuilds_index(self):
        with tempfile.TemporaryDirectory() as td:
            td_path = Path(td)
            col_root = td_path / "collection"
            index_path = td_path / "audio_index.sqlite3"
            db_path = td_path / "ingest.sqlite3"

            wav1 = _write_pcm_wav(td_path / "a.wav", duration_secs=10.0, freq=440.0)
            wav2 = _write_pcm_wav(td_path / "b.wav", duration_secs=10.0, freq=660.0)
            sha1 = hashlib.sha256(wav1).hexdigest()
            sha2 = hashlib.sha256(wav2).hexdigest()

            snap = {
                "version": 1,
                "library": "lib_multi",
                "generation": "gen_1",
                "revision": 1,
                "as_of": "2026-12-18T00:00:00Z",
                "tracks": [
                    {
                        "id": "trk_a1",
                        "recording": "rel_a:Song A",
                        "title": "Song A",
                        "album": "Album Alpha",
                        "seconds": 10,
                        "rel_path_sha256": sha256_rel_v1("Alpha/Song A.wav"),
                    },
                    {
                        "id": "trk_b1",
                        "recording": "rel_b:Song B",
                        "title": "Song B",
                        "album": "Album Beta",
                        "seconds": 10,
                        "rel_path_sha256": sha256_rel_v1("Beta/Song B.wav"),
                    },
                    {
                        "id": "trk_a1_dup",
                        "recording": "rel_a_dup:Song A Copy",
                        "title": "Song A Copy",
                        "album": "Album Gamma",
                        "seconds": 10,
                        "rel_path_sha256": sha256_rel_v1("Gamma/Song A Copy.wav"),
                    },
                ],
            }
            ingest_store = IngestStore(db_path, initial_snapshot=snap)
            stage_store = AudioStageStore(db_path, td_path / "staging")
            embed_store = EmbeddingStore(db_path)
            gpu_coord = GpuCoordinator(db_path, vram_probe=lambda: (8000, 12288))

            for tid, raw, sha in (("trk_a1", wav1, sha1), ("trk_b1", wav2, sha2)):
                stage_store.ingest_chunk(
                    library="lib_multi",
                    generation="gen_1",
                    track_id=tid,
                    file_rev="rev1",
                    total_bytes=len(raw),
                    offset=0,
                    chunk=raw,
                    chunk_sha256=sha,
                    is_final=True,
                    final_sha256=sha,
                    file_ext="wav",
                )

            def fake_essentia(root_dir: Path):
                items = json.loads((root_dir / "input.json").read_text(encoding="utf8"))
                for item in items:
                    feat = {
                        "windows": item["windows"],
                        "track": [{
                            "bpm": 120.0,
                            "confidence": 2.0,
                            "key": "C",
                            "mode": "major",
                            "strength": 0.8,
                            "onsets": 3.0,
                            "timbre": [0.1] * 24,
                        }],
                        "passages": [],
                    }
                    (root_dir / "features-v1" / f"{item['sha']}.json").write_text(
                        json.dumps(feat), encoding="utf8"
                    )

            def factory(model_key, **_kw):
                return _StubExtractor(model_key, sr=24000 if model_key == "mert-v1-95m" else 48000)

            stats = run_extraction_pass(
                stage_store=stage_store,
                embed_store=embed_store,
                gpu_coord=gpu_coord,
                device="cpu",
                extractor_factory=factory,
                collection_root=col_root,
                index_path=index_path,
                ingest_store=ingest_store,
                essentia_runner=fake_essentia,
            )
            self.assertEqual(stats["processed"], 4)  # 2 tracks x 2 models
            self.assertEqual(stats["purged"], 2)
            self.assertTrue(stats["index_rebuilt"])
            self.assertTrue(index_path.is_file())
            idx = AudioSimilarityIndex(index_path)
            self.assertEqual(idx.indexed_shas(), {sha1, sha2})

            # Stage a duplicate-content track (same wav1 bytes as trk_a1)
            stage_store.ingest_chunk(
                library="lib_multi",
                generation="gen_1",
                track_id="trk_a1_dup",
                file_rev="rev1",
                total_bytes=len(wav1),
                offset=0,
                chunk=wav1,
                chunk_sha256=sha1,
                is_final=True,
                final_sha256=sha1,
                file_ext="wav",
            )
            stats_dup = run_extraction_pass(
                stage_store=stage_store,
                embed_store=embed_store,
                gpu_coord=gpu_coord,
                device="cpu",
                extractor_factory=factory,
                collection_root=col_root,
                index_path=index_path,
                ingest_store=ingest_store,
                essentia_runner=fake_essentia,
            )
            self.assertEqual(stats_dup["processed"], 0)
            self.assertEqual(stats_dup["aliased"], 1)
            self.assertEqual(stats_dup["purged"], 1)

            resolver = MoreLikeThisResolver(index_path=index_path, ready_path=col_root / "ready.json")
            missing = resolver.missing_tracks(snap)
            self.assertEqual(missing["covered_count"], 3)
            self.assertEqual(missing["missing_track_ids"], [])

    def test_dsd_twins_with_placeholder_singers_or_album_spelling_link_to_covered_pcm(self):
        snap = {
            "version": 1,
            "library": "lib_tamil",
            "generation": "gen_1",
            "revision": 10,
            "as_of": "2026-12-19T00:00:00Z",
            "tracks": [
                {
                    "id": "trk_pcm_alai",
                    "recording": "rel_a:Kadhal Sadugudu",
                    "title": "Kadhal Sadugudu",
                    "album": "Alaipayuthay",
                    "singers": ["S. P. B. Charan", "Naveen"],
                    "seconds": 276,
                    "format": "WAV",
                },
                {
                    "id": "trk_dsd_alai",
                    "recording": "rel_b:Kadhal Sadugudu",
                    "title": "Kadhal Sadugudu",
                    "album": "Alaipayudhae",
                    "singers": ["S. P. B. Charan", "Naveen"],
                    "seconds": 276,
                    "format": "DSF",
                },
                {
                    "id": "trk_pcm_heyram",
                    "recording": "rel_c:Sanyaasa Mantram",
                    "title": "Sanyaasa Mantram",
                    "album": "Heyram (Original Motion Picture Soundtrack)",
                    "singers": ["Unknown Artist"],
                    "seconds": 225,
                    "format": "WAV",
                },
                {
                    "id": "trk_dsd_heyram",
                    "recording": "rel_d:Sanyaasa Mantram",
                    "title": "Sanyaasa Mantram",
                    "album": "Heyram",
                    "singers": ["Alai Osai"],
                    "seconds": 225,
                    "format": "DSF",
                },
                {
                    "id": "trk_dsd_only",
                    "recording": "rel_e:Exclusive DSD Track",
                    "title": "Exclusive DSD Track",
                    "album": "Dorothy (PGGB)",
                    "singers": ["Composer X"],
                    "seconds": 310,
                    "format": "DSF",
                },
            ],
        }
        ready = [
            {
                "sha": "1" * 64,
                "track_id": "trk_pcm_alai",
                "source": "staged/trk_pcm_alai.wav",
                "album": "Alaipayuthay",
                "title": "Kadhal Sadugudu",
            },
            {
                "sha": "2" * 64,
                "track_id": "trk_pcm_heyram",
                "source": "staged/trk_pcm_heyram.wav",
                "album": "Heyram",
                "title": "Sanyaasa Mantram",
            },
        ]
        report = reconcile_collection(ready, snap)
        self.assertEqual(report["track_id_to_sha"].get("trk_dsd_alai"), "1" * 64)
        self.assertEqual(report["track_id_to_sha"].get("trk_dsd_heyram"), "2" * 64)
        self.assertNotIn("trk_dsd_only", report["track_id_to_sha"])

        with tempfile.TemporaryDirectory() as td:
            td_path = Path(td)
            ready_path = td_path / "ready.json"
            ready_path.write_text(json.dumps(ready), encoding="utf8")
            index_path = td_path / "audio_index.sqlite3"
            conn = sqlite3.connect(index_path)
            try:
                conn.executescript(
                    """
                    CREATE TABLE index_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                    CREATE TABLE seed_neighbors (
                        seed_sha TEXT NOT NULL,
                        rank INTEGER NOT NULL,
                        candidate_sha TEXT NOT NULL,
                        score REAL NOT NULL,
                        PRIMARY KEY (seed_sha, rank)
                    ) WITHOUT ROWID;
                    """
                )
                conn.execute("INSERT INTO seed_neighbors VALUES (?, 1, ?, 0.9)", ("1" * 64, "2" * 64))
                conn.execute("INSERT INTO seed_neighbors VALUES (?, 1, ?, 0.9)", ("2" * 64, "1" * 64))
                conn.commit()
            finally:
                conn.close()
            resolver = MoreLikeThisResolver(index_path=index_path, ready_path=ready_path)
            missing = resolver.missing_tracks(snap)
            self.assertEqual(missing["covered_count"], 4)
            self.assertEqual(missing["missing_track_ids"], ["trk_dsd_only"])


if __name__ == "__main__":
    unittest.main()
