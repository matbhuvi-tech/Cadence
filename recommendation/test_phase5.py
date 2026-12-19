"""Phase 5 unit & integration tests: audio staging, GPU coordination, extraction, hybrid ranking, and blind eval."""
import asyncio
import hashlib
import json
from pathlib import Path
import tempfile
import time
import unittest
import wave

from aiohttp.test_utils import TestClient, TestServer
import numpy as np

from audio_embed import (
    BaseAcousticExtractor,
    EmbeddingStore,
    ExactCosineIndex,
    PREPROC_VERSION,
    benchmark_exact_cosine_cpu,
    decode_audio_mono,
    select_excerpt_intervals,
    split_subwindows,
    trim_silence_bounds,
)
from audio_stage import AudioChunkConflict, AudioQuotaExceeded, AudioStageStore
from audio_worker import run_extraction_pass
from engine import ROOT, handle
from eval_audio import (
    create_frozen_manifest,
    generate_blind_packets,
    mastering_era_clustering,
    score_blind_judgments,
)
from gpu_coord import GpuCoordinator
from ingest import IngestStore
from server import application


def _write_test_wav(path, duration_secs=4.0, sr=24000, freq=440.0):
    n = int(duration_secs * sr)
    t = np.arange(n, dtype=np.float32) / sr
    # 0.5s silence + tone + 0.5s silence
    sig = 0.25 * np.sin(2.0 * np.pi * freq * t)
    sig[: int(0.5 * sr)] = 0.0
    sig[-int(0.5 * sr) :] = 0.0
    pcm = (sig * 32767.0).astype("<i2")
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        wf.writeframes(pcm.tobytes())


class _FakeExtractor(BaseAcousticExtractor):
    def __init__(self, model_id, sr=24000, dim=16, seed=1):
        self.model_id = model_id
        self.sample_rate = sr
        self.max_window_sec = 10.0
        self.min_window_sec = 0.5
        self.model = None
        self.model_revision = "rev-test-1"
        self._dim = dim
        self._seed = seed
        self.unload_count = 0

    def load(self):
        self.model = object()

    def unload(self):
        self.model = None
        self.unload_count += 1

    def embed_window(self, samples_1d):
        if self.model is None:
            self.load()
        rng = np.random.default_rng(self._seed + int(abs(float(np.mean(samples_1d))) * 100000))
        vec = rng.standard_normal(self._dim).astype(np.float32)
        vec[0] += 1.0
        return vec


class Phase5AudioStageTests(unittest.TestCase):
    def test_resumable_chunks_idempotent_retries_conflicts_quota_and_receipts(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            stage = AudioStageStore(tmp / "stage.sqlite3", tmp / "staging", quota_bytes=4096)
            payload = b"ABCD" * 256  # 1024 bytes
            c1, c2 = payload[:512], payload[512:]
            full_sha = hashlib.sha256(payload).hexdigest()

            # Out-of-order first chunk rejected with expected offset 0.
            with self.assertRaises(AudioChunkConflict) as ctx:
                stage.ingest_chunk(
                    library="lib1", generation="g1", track_id="t1", file_rev="r1",
                    total_bytes=len(payload), offset=512, chunk=c2,
                    chunk_sha256=hashlib.sha256(c2).hexdigest(), is_final=True, final_sha256=full_sha,
                )
            self.assertEqual(ctx.exception.action, "resume_from_offset")
            self.assertEqual(ctx.exception.acked_offset, 0)

            # Chunk 1 accepted.
            r1 = stage.ingest_chunk(
                library="lib1", generation="g1", track_id="t1", file_rev="r1",
                total_bytes=len(payload), offset=0, chunk=c1,
                chunk_sha256=hashlib.sha256(c1).hexdigest(), is_final=False, file_ext="flac",
            )
            self.assertEqual(r1["acked_offset"], 512)
            self.assertFalse(r1["verified"])

            # Lost ACK retry with identical bytes returns durable cursor.
            r1_dup = stage.ingest_chunk(
                library="lib1", generation="g1", track_id="t1", file_rev="r1",
                total_bytes=len(payload), offset=0, chunk=c1,
                chunk_sha256=hashlib.sha256(c1).hexdigest(), is_final=False, file_ext="flac",
            )
            self.assertEqual(r1_dup["status"], "duplicate_acked")
            self.assertEqual(r1_dup["acked_offset"], 512)

            # Final chunk with wrong SHA-256 fails and resets cleanly.
            with self.assertRaises(AudioChunkConflict) as ctx:
                stage.ingest_chunk(
                    library="lib1", generation="g1", track_id="t1", file_rev="r1",
                    total_bytes=len(payload), offset=512, chunk=c2,
                    chunk_sha256=hashlib.sha256(c2).hexdigest(), is_final=True,
                    final_sha256="0" * 64, file_ext="flac",
                )
            self.assertEqual(ctx.exception.action, "restart_track")

            # Re-upload full file cleanly and verify.
            stage.ingest_chunk(
                library="lib1", generation="g1", track_id="t1", file_rev="r1",
                total_bytes=len(payload), offset=0, chunk=c1,
                chunk_sha256=hashlib.sha256(c1).hexdigest(), is_final=False, file_ext="flac",
            )
            r2 = stage.ingest_chunk(
                library="lib1", generation="g1", track_id="t1", file_rev="r1",
                total_bytes=len(payload), offset=512, chunk=c2,
                chunk_sha256=hashlib.sha256(c2).hexdigest(), is_final=True,
                final_sha256=full_sha, file_ext="flac",
            )
            self.assertTrue(r2["verified"])
            self.assertEqual(r2["file_sha256"], full_sha)
            self.assertEqual(len(stage.list_verified_files()), 1)

            # Purge raw audio; completion receipt must still satisfy a lost final ACK retry.
            self.assertTrue(stage.purge_verified_audio("lib1", "g1", "t1", "r1"))
            self.assertEqual(len(stage.list_verified_files()), 0)
            r2_after_purge = stage.ingest_chunk(
                library="lib1", generation="g1", track_id="t1", file_rev="r1",
                total_bytes=len(payload), offset=512, chunk=c2,
                chunk_sha256=hashlib.sha256(c2).hexdigest(), is_final=True,
                final_sha256=full_sha, file_ext="flac",
            )
            self.assertEqual(r2_after_purge["status"], "already_completed")
            self.assertTrue(r2_after_purge["verified"])

            # Quota enforcement (whole-file admission rejects oversized or non-fitting new files on chunk 0).
            tiny_stage = AudioStageStore(tmp / "tiny.sqlite3", tmp / "tiny_dir", quota_bytes=100)
            with self.assertRaises(AudioQuotaExceeded):
                tiny_stage.ingest_chunk(
                    library="lib1", generation="g1", track_id="t2", file_rev="r1",
                    total_bytes=200, offset=0, chunk=b"x" * 200,
                    chunk_sha256=hashlib.sha256(b"x" * 200).hexdigest(), is_final=True,
                    final_sha256=hashlib.sha256(b"x" * 200).hexdigest(),
                )
            # Chunk 0 fits alone (40B), 60B fits first, then 50B total_bytes rejected even for a 10B chunk.
            ok_chunk = b"a" * 60
            tiny_stage.ingest_chunk(
                library="lib1", generation="g1", track_id="t3", file_rev="r1",
                total_bytes=60, offset=0, chunk=ok_chunk,
                chunk_sha256=hashlib.sha256(ok_chunk).hexdigest(), is_final=True,
                final_sha256=hashlib.sha256(ok_chunk).hexdigest(),
            )
            small_c0 = b"b" * 10
            with self.assertRaises(AudioQuotaExceeded):
                tiny_stage.ingest_chunk(
                    library="lib1", generation="g1", track_id="t4", file_rev="r1",
                    total_bytes=50, offset=0, chunk=small_c0,
                    chunk_sha256=hashlib.sha256(small_c0).hexdigest(), is_final=False,
                )
            self.assertEqual(len(list((tmp / "tiny_dir").glob("*"))), 1)

    def test_partial_file_reconciliation_and_invalidation(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            db_path = tmp / "s.sqlite3"
            stage_dir = tmp / "st"
            stage = AudioStageStore(db_path, stage_dir)
            c1 = b"12345678"
            stage.ingest_chunk(
                library="lib1", generation="g1", track_id="t1", file_rev="r1",
                total_bytes=16, offset=0, chunk=c1,
                chunk_sha256=hashlib.sha256(c1).hexdigest(), is_final=False,
            )
            # Simulate crash leaving extra unacked bytes on disk.
            staged_files = list(stage_dir.glob("*"))
            self.assertEqual(len(staged_files), 1)
            with open(staged_files[0], "ab") as fh:
                fh.write(b"UNACKED_GARBAGE")
            # Reopening store reconciles file back to durable cursor (8 bytes).
            stage2 = AudioStageStore(db_path, stage_dir)
            self.assertEqual(staged_files[0].stat().st_size, 8)
            # Catalogue deletion removes staged file.
            removed = stage2.invalidate_for_catalogue("lib1", "g1", active_track_ids=[])
            self.assertEqual(removed, 1)
            self.assertFalse(staged_files[0].exists())


class Phase5ServerAndGpuCoordTests(unittest.TestCase):
    def test_gpu_coordinator_priority_whisper_qwen_and_vram(self):
        with tempfile.TemporaryDirectory() as tmp:
            db = Path(tmp) / "coord.sqlite3"
            vram_state = {"free": 6000, "total": 12288}
            coord = GpuCoordinator(
                db, min_free_vram_mib=2560, vram_probe=lambda: (vram_state["free"], vram_state["total"])
            )
            ok, reason = coord.can_admit_extraction()
            self.assertTrue(ok, reason)

            # Whisper active blocks extraction.
            with coord.interactive_scope("whisper", cooldown_secs=0.0):
                ok, reason = coord.can_admit_extraction()
                self.assertFalse(ok)
                self.assertEqual(reason, "interactive_whisper_active")

            # Qwen active blocks extraction.
            with coord.interactive_scope("qwen", cooldown_secs=0.0):
                ok, reason = coord.can_admit_extraction()
                self.assertFalse(ok)
                self.assertEqual(reason, "interactive_qwen_active")

            # Low VRAM blocks extraction even when idle.
            vram_state["free"] = 1024
            ok, reason = coord.can_admit_extraction()
            self.assertFalse(ok)
            self.assertIn("low_vram", reason)

    def test_http_audio_chunks_auth_isolation(self):
        async def _run():
            with tempfile.TemporaryDirectory() as tmp:
                tmp = Path(tmp)
                snapshot = json.loads((ROOT / "fixture.json").read_text("utf8"))
                q_tok, i_tok = "query-secret", "ingest-secret"
                q_dig = hashlib.sha256(q_tok.encode()).hexdigest()
                i_dig = hashlib.sha256(i_tok.encode()).hexdigest()
                store = IngestStore(tmp / "ing.sqlite3", initial_snapshot=snapshot)
                stage = AudioStageStore(tmp / "ing.sqlite3", tmp / "st")
                coord = GpuCoordinator(tmp / "ing.sqlite3", vram_probe=lambda: (8000, 12288))
                app = application(
                    snapshot,
                    ["https://cadence.local"],
                    q_dig,
                    ingest_digest=i_dig,
                    store=store,
                    audio_stage=stage,
                    gpu_coord=coord,
                )
                async with TestClient(TestServer(app)) as client:
                    payload = b"hello-audio-payload"
                    sha = hashlib.sha256(payload).hexdigest()
                    hdrs = {
                        "Content-Type": "application/octet-stream",
                        "X-Cadence-Library": str(snapshot["library"]),
                        "X-Cadence-Generation": str(snapshot["generation"]),
                        "X-Cadence-Track-Id": str(snapshot["tracks"][0]["id"]),
                        "X-Cadence-File-Rev": "rev1",
                        "X-Cadence-Total-Bytes": str(len(payload)),
                        "X-Cadence-Offset": "0",
                        "X-Cadence-Chunk-Sha256": sha,
                        "X-Cadence-Final": "1",
                        "X-Cadence-Final-Sha256": sha,
                    }
                    # Query token must be rejected on ingest endpoint.
                    r_bad = await client.post(
                        "/v1/audio/chunks",
                        data=payload,
                        headers=dict(hdrs, Authorization=f"Bearer {q_tok}"),
                    )
                    self.assertEqual(r_bad.status, 401)
                    # Ingest token succeeds.
                    r_ok = await client.post(
                        "/v1/audio/chunks",
                        data=payload,
                        headers=dict(hdrs, Authorization=f"Bearer {i_tok}"),
                    )
                    self.assertEqual(r_ok.status, 200)
                    body = await r_ok.json()
                    self.assertTrue(body["verified"])
                    self.assertEqual(body["file_sha256"], sha)

        asyncio.run(_run())


class Phase5ExtractionAndRankingTests(unittest.TestCase):
    def test_excerpt_selection_pyav_decode_and_worker_yield(self):
        # Deterministic intervals for long vs short tracks.
        long_iv = select_excerpt_intervals(2.0, 242.0, window_sec=24.0)
        self.assertEqual(len(long_iv), 3)
        self.assertEqual([x[0] for x in long_iv], ["excerpt_0", "excerpt_1", "excerpt_2"])
        short_iv = select_excerpt_intervals(0.0, 12.0, window_sec=24.0)
        self.assertEqual(len(short_iv), 1)
        # Sub-window splitting for CLAP 10s limit on a 24s excerpt.
        subs = split_subwindows(np.zeros(24 * 1000, dtype=np.float32), 1000, max_window_sec=10.0)
        self.assertEqual(len(subs), 3)
        self.assertTrue(all(len(w) == 10000 for w in subs))

        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            wav_path = tmp / "sample.wav"
            _write_test_wav(wav_path, duration_secs=4.0, sr=24000)
            mono = decode_audio_mono(wav_path, 24000)
            a_start, a_end = trim_silence_bounds(mono, 24000)
            self.assertGreaterEqual(a_start, 0.4)
            self.assertLessEqual(a_end, 3.6)

            # Stage and run sequential worker pass with fake extractors.
            db_path = tmp / "work.sqlite3"
            stage = AudioStageStore(db_path, tmp / "st")
            embed = EmbeddingStore(db_path)
            coord = GpuCoordinator(db_path, vram_probe=lambda: (8000, 12288))
            raw = wav_path.read_bytes()
            sha = hashlib.sha256(raw).hexdigest()
            stage.ingest_chunk(
                library="lib1", generation="g1", track_id="t1", file_rev="r1",
                total_bytes=len(raw), offset=0, chunk=raw, chunk_sha256=sha,
                is_final=True, final_sha256=sha, file_ext="wav",
            )

            created = []

            def factory(model_key, **_kw):
                ex = _FakeExtractor(model_key, sr=24000 if model_key == "mert-v1-95m" else 48000)
                created.append(ex)
                return ex

            # When Qwen is active, worker yields immediately without processing.
            with coord.interactive_scope("qwen", cooldown_secs=0.0):
                st_yield = run_extraction_pass(
                    stage_store=stage, embed_store=embed, gpu_coord=coord,
                    device="cpu", extractor_factory=factory,
                )
            self.assertEqual(st_yield["processed"], 0)
            self.assertEqual(st_yield["yielded"], 1)

            # When idle, both models run sequentially, cache per-excerpt + aggregate, and purge raw audio.
            st_ok = run_extraction_pass(
                stage_store=stage, embed_store=embed, gpu_coord=coord,
                device="cpu", extractor_factory=factory, purge_after_all=True,
            )
            self.assertEqual(st_ok["processed"], 2)
            self.assertEqual(st_ok["purged"], 1)
            for model_key in ("mert-v1-95m", "clap-music"):
                excerpts = embed.load_excerpts(sha, model_key, PREPROC_VERSION)
                keys = {e["excerpt_key"] for e in excerpts}
                self.assertIn("aggregate", keys)
                self.assertIn("excerpt_0", keys)

    def test_hybrid_fallback_strict_filters_and_blind_eval_gate(self):
        snapshot = json.loads((ROOT / "fixture.json").read_text("utf8"))
        tracks = snapshot["tracks"]
        seed_track = tracks[0]
        seed_id = seed_track["id"]
        other_ids = [t["id"] for t in tracks[1:] if t["recording"] != seed_track["recording"]]

        # Partial similarity map (missing vector for some tracks).
        sim_map = {seed_id: 1.0, other_ids[0]: 0.95}
        req = {"version": 1, "mode": "similar", "seed": seed_id, "limit": 5}

        meta = handle(snapshot, req, ranking_mode="metadata_only")
        ao = handle(snapshot, req, audio_similarity=sim_map, ranking_mode="audio_only")
        hyb = handle(snapshot, req, audio_similarity=sim_map, ranking_mode="hybrid", audio_weight=0.4)

        # audio_only only includes tracks with vectors and reports coverage.
        self.assertEqual([r["id"] for r in ao["results"]], [other_ids[0]])
        self.assertEqual(ao["audio_coverage"]["supported_tracks"], 2)

        # hybrid falls back cleanly on missing vectors without claiming acoustic evidence.
        for r in hyb["results"]:
            if r["id"] not in sim_map:
                self.assertFalse(any("Acoustic similarity" in x for x in r["reasons"]))

        # Blind eval packet generation & release threshold check.
        manifest = create_frozen_manifest(
            snapshot=snapshot,
            seeds=[{"track_id": seed_id, "split": "held_out"}],
            models=("mert-v1-95m",),
        )
        vecs = {tid: np.array([1.0, 0.0], dtype=np.float32) for tid in [seed_id, other_ids[0]]}
        bundle = generate_blind_packets(snapshot, manifest, {"mert-v1-95m": ExactCosineIndex(vecs)})
        self.assertEqual(len(bundle["packets"]), 1)
        pid = bundle["packets"][0]["packet_id"]
        labels = bundle["answer_key"][pid]["labels"]
        inv = {v: k for k, v in labels.items()}
        judgments = [
            {
                "packet_id": pid,
                "preferred_label": inv["hybrid:mert-v1-95m"],
                "by_label": {
                    inv["metadata_only"]: {"accepted": 5, "shown": 10, "rediscovered": 2, "early_skips": 1, "unwanted_repeats": 0, "interruptions": 0},
                    inv["hybrid:mert-v1-95m"]: {"accepted": 7, "shown": 10, "rediscovered": 2, "early_skips": 0, "unwanted_repeats": 0, "interruptions": 0},
                },
            }
        ]
        scored = score_blind_judgments(manifest, bundle["answer_key"], judgments)
        self.assertTrue(scored["release_decisions"]["hybrid:mert-v1-95m"]["qualified"])

        # Mastering-era clustering check.
        cluster = mastering_era_clustering(
            {"year": 1985, "release_year": 2005},
            [{"year": 1998, "release_year": 2004}, {"year": 1982, "release_year": 1982}],
        )
        self.assertEqual(cluster["reissue_only_cluster_rate"], 0.5)

        # CPU cosine benchmark sanity.
        bench = benchmark_exact_cosine_cpu(n_tracks=2000, dim=768, trials=5)
        self.assertGreater(bench["p50_ms"], 0.0)


if __name__ == "__main__":
    unittest.main()
