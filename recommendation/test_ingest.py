"""Phase 3 exit tests for Windows catalogue & listening history ingestion."""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from engine import ROOT
from ingest import IngestConflictError, IngestStore

try:
    from aiohttp.test_utils import TestClient, TestServer
    from server import application
except ModuleNotFoundError:
    TestClient = None


def fixture():
    return json.loads((ROOT / "fixture.json").read_text("utf8"))


def sample_tracks():
    return [
        dict(id="t1", recording="r1", title="மௌன ராகம்", film="மௌன ராகம்", album="Mouna Ragam",
             year=1986, release_year=1986, seconds=260, composer="Ilaiyaraaja",
             singers=["S. Janaki"], language="ta"),
        dict(id="t2", recording="r2", title="பூங்காற்று புதிதானது", film="மூன்றாம் பிறை",
             album="Moondram Pirai", year=1982, release_year=1982, seconds=295,
             composer="Ilaiyaraaja", singers=["K.J. Yesudas"], language="ta"),
        dict(id="t3", recording="r3", title="நின்னுக்கோரி வர்ணம்", film="அக்னி நட்சத்திரம்",
             album="Agni Natchathiram", year=1988, release_year=1988, seconds=280,
             composer="Ilaiyaraaja", singers=["K.S. Chithra"], language="ta"),
    ]


class IngestStoreTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.db_path = Path(temp.name) / "ingest.sqlite3"
        self.store = IngestStore(self.db_path, initial_snapshot=fixture())

    def test_paged_out_of_order_interrupted_and_atomic_publish(self):
        tracks = sample_tracks()
        # Start revision 2 with 2 pages, send page 1 first (out of order)
        r1 = self.store.ingest_catalogue_batch(dict(
            version=1, library="nas-main", generation="gen-1", revision=2,
            batch_id="snap-2-p1", mode="snapshot", page_index=1, total_pages=2,
            total_tracks=3, tracks=[tracks[2]],
        ))
        self.assertEqual(r1["status"], "staged")
        self.assertFalse(r1["published"])
        # Partial snapshot must NOT be exposed — previous fixture snapshot stays intact
        self.assertEqual(self.store.committed_catalogue_state()["library"], "demo")

        # Duplicate retry of staged page 1 is deduplicated cleanly
        r1_dup = self.store.ingest_catalogue_batch(dict(
            version=1, library="nas-main", generation="gen-1", revision=2,
            batch_id="snap-2-p1", mode="snapshot", page_index=1, total_pages=2,
            total_tracks=3, tracks=[tracks[2]],
        ))
        self.assertTrue(r1_dup["deduplicated"])
        self.assertEqual(self.store.committed_catalogue_state()["library"], "demo")

        # Send page 0 to complete revision 2 -> atomic publish
        r0 = self.store.ingest_catalogue_batch(dict(
            version=1, library="nas-main", generation="gen-1", revision=2,
            batch_id="snap-2-p0", mode="snapshot", page_index=0, total_pages=2,
            total_tracks=3, tracks=tracks[:2],
        ))
        self.assertEqual(r0["status"], "committed")
        self.assertTrue(r0["published"])
        self.assertEqual(r0["track_count"], 3)
        state = self.store.committed_catalogue_state()
        self.assertEqual((state["library"], state["generation"], state["revision"], state["track_count"]),
                         ("nas-main", "gen-1", 2, 3))

        # Interrupted revision 3 (only 1 of 2 pages sent) preserves revision 2 intact
        r3 = self.store.ingest_catalogue_batch(dict(
            version=1, library="nas-main", generation="gen-1", revision=3,
            batch_id="snap-3-p0", mode="snapshot", page_index=0, total_pages=2,
            total_tracks=2, tracks=tracks[:1],
        ))
        self.assertEqual(r3["status"], "staged")
        self.assertEqual(self.store.committed_catalogue_state()["revision"], 2)
        self.assertEqual(len(self.store.current_snapshot()["tracks"]), 3)

    def test_delta_deletion_rescan_and_gap_conflict(self):
        tracks = sample_tracks()
        self.store.ingest_catalogue_batch(dict(
            version=1, library="nas-main", generation="gen-1", revision=5,
            batch_id="snap-5-p0", mode="snapshot", page_index=0, total_pages=1,
            total_tracks=3, tracks=tracks,
        ))
        # Delta with base_revision gap raises IngestConflictError
        with self.assertRaises(IngestConflictError) as ctx:
            self.store.ingest_catalogue_batch(dict(
                version=1, library="nas-main", generation="gen-1", revision=7,
                base_revision=6, batch_id="delta-7", mode="delta",
                upserts=[], deletions=["t3"],
            ))
        self.assertEqual(ctx.exception.committed_revision, 5)

        # Valid delta deleting t3 and updating t1 (rescan/retag)
        updated_t1 = dict(tracks[0], album="Mouna Ragam (Remastered)")
        delta = self.store.ingest_catalogue_batch(dict(
            version=1, library="nas-main", generation="gen-1", revision=6,
            base_revision=5, batch_id="delta-6", mode="delta",
            upserts=[updated_t1], deletions=["t3"],
        ))
        self.assertEqual((delta["status"], delta["committed_revision"], delta["track_count"]),
                         ("committed", 6, 2))
        snap = self.store.current_snapshot()
        ids = [t["id"] for t in snap["tracks"]]
        self.assertEqual(ids, ["t1", "t2"])
        self.assertEqual(snap["tracks"][0]["album"], "Mouna Ragam (Remastered)")

    def test_history_dedup_gaps_unclean_shutdown_and_days_since_play(self):
        tracks = sample_tracks()
        self.store.ingest_catalogue_batch(dict(
            version=1, library="nas-main", generation="gen-1", revision=1,
            batch_id="snap-1", mode="snapshot", page_index=0, total_pages=1,
            total_tracks=3, tracks=tracks,
        ))
        now_ms = 1_765_800_000_000
        ten_days_ago = now_ms - 10 * 86_400_000
        batch = dict(
            version=1, library="nas-main", generation="gen-1", batch_id="hist-1",
            seq_start=1, seq_end=2,
            events=[
                dict(event_id="ev-1", seq=1, session_id="s1", track_id="t1",
                     event_type="completed", utc_ms=ten_days_ago, listened_seconds=260.0,
                     source="core", reason="natural_end"),
                dict(event_id="ev-2", seq=2, session_id="s1", track_id="t2",
                     event_type="explicit_skip", utc_ms=ten_days_ago + 5000, listened_seconds=12.0,
                     source="remote", reason="next"),
            ],
        )
        r1 = self.store.ingest_history_batch(batch)
        self.assertEqual((r1["committed_seq"], r1["inserted"], r1["duplicates"], r1["coverage_status"]),
                         (2, 2, 0, "complete"))

        # Replay exact same events under a different batch_id -> zero double-counted listens
        replay = dict(batch, batch_id="hist-1-retry")
        r2 = self.store.ingest_history_batch(replay)
        self.assertEqual((r2["inserted"], r2["duplicates"]), (0, 2))

        # Verify days_since_play: t1 has 10 days, t2 (skipped) and t3 (unobserved) remain None
        snap = self.store.current_snapshot(now_ms=now_ms)
        by_id = {t["id"]: t for t in snap["tracks"]}
        self.assertEqual(by_id["t1"].get("days_since_play"), 10)
        self.assertIsNone(by_id["t2"].get("days_since_play"))
        self.assertIsNone(by_id["t3"].get("days_since_play"))

        # Sequence gap + unclean shutdown marks coverage uncertain
        r3 = self.store.ingest_history_batch(dict(
            version=1, library="nas-main", generation="gen-1", batch_id="hist-gap",
            seq_start=5, seq_end=5, unclean_shutdown=True,
            events=[
                dict(event_id="ev-5", seq=5, session_id="s2", track_id="t3",
                     event_type="completed", utc_ms=now_ms - 86_400_000, listened_seconds=280.0),
            ],
        ))
        self.assertEqual(r3["coverage_status"], "unknown_after_unclean_shutdown")
        fresh = self.store.freshness()
        self.assertEqual(fresh["catalogue"]["revision"], 1)
        self.assertEqual(fresh["history"]["committed_seq"], 5)
        self.assertEqual(fresh["history"]["coverage_status"], "unknown_after_unclean_shutdown")
        self.assertGreaterEqual(len(fresh["history"]["gaps"]), 2)


@unittest.skipUnless(TestClient, "Install aiohttp")
class IngestApiTests(unittest.IsolatedAsyncioTestCase):
    async def test_ingest_auth_isolation_and_live_query(self):
        origin = "https://localhost"
        query_digest = hashlib.sha256(b"query-secret").hexdigest()
        ingest_digest = hashlib.sha256(b"ingest-secret").hexdigest()
        with TemporaryDirectory() as tmp:
            store = IngestStore(Path(tmp) / "ingest.sqlite3", initial_snapshot=fixture())
            app = application(fixture(), [origin], query_digest,
                              ingest_digest=ingest_digest, store=store)
            async with TestClient(TestServer(app)) as client:
                # Query token must NOT work on ingest routes
                bad = await client.post(
                    "/v1/catalogue/batches",
                    headers={"Authorization": "Bearer query-secret"},
                    json=dict(version=1),
                )
                self.assertEqual(bad.status, 401)
                # Ingest token must NOT work on query routes
                bad_q = await client.post(
                    "/v1/query",
                    headers={"Origin": origin, "Authorization": "Bearer ingest-secret"},
                    json=dict(version=1, text="eighties duet"),
                )
                self.assertEqual(bad_q.status, 401)

                # Valid NAS snapshot push (no Origin header required)
                ok = await client.post(
                    "/v1/catalogue/batches",
                    headers={"Authorization": "Bearer ingest-secret"},
                    json=dict(
                        version=1, library="nas-192-168-1-6", generation="g1", revision=10,
                        batch_id="b1", mode="snapshot", page_index=0, total_pages=1,
                        total_tracks=3, tracks=sample_tracks(),
                    ),
                )
                self.assertEqual(ok.status, 200)
                self.assertTrue((await ok.json())["published"])

                # Revision gap returns 409 with resync_snapshot action
                gap = await client.post(
                    "/v1/catalogue/batches",
                    headers={"Authorization": "Bearer ingest-secret"},
                    json=dict(
                        version=1, library="nas-192-168-1-6", generation="g1", revision=12,
                        base_revision=11, batch_id="b2", mode="delta", upserts=[], deletions=[],
                    ),
                )
                self.assertEqual(gap.status, 409)
                self.assertEqual((await gap.json())["action"], "resync_snapshot")

                # Query immediately sees the newly committed NAS catalogue + independent freshness
                q = await client.post(
                    "/v1/query",
                    headers={"Origin": origin, "Authorization": "Bearer query-secret"},
                    json=dict(version=1, text="மவுண ராகம்"),
                )
                self.assertEqual(q.status, 200)
                body = await q.json()
                self.assertEqual(body["library"], "nas-192-168-1-6")
                self.assertEqual([t["id"] for t in body["results"]], ["t1"])
                self.assertEqual(body["freshness"]["catalogue"]["revision"], 10)
                self.assertEqual(body["freshness"]["history"]["coverage_status"], "unobserved")
