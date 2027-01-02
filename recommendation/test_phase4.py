"""Phase 4 tests: transparent scoring, continuity sequencing, feedback API, and 60-minute sessions."""
import hashlib
import json
import tempfile
import unittest
from pathlib import Path

import engine
from ingest import IngestStore
from intent import preview
from llm_intent import build_system_prompt, normalize_llm_intent, validate_loopback_url
from build_aliases import sanitize_groups

try:
    from aiohttp.test_utils import TestClient, TestServer
    from server import application
except ModuleNotFoundError:
    TestClient = None


def build_session_snapshot():
    """Rich multi-composer, multi-film catalogue for Phase 4 scoring & sequencing tests."""
    return {
        "version": 1,
        "library": "nas-tamil",
        "generation": "gen-1",
        "revision": 5,
        "as_of": "2026-12-15",
        "tracks": [
            {
                "id": "seed",
                "recording": "rec-seed",
                "title": "Seed Duet",
                "album": "Film S",
                "film": "Film S",
                "composer": "Ilaiyaraaja",
                "singers": ["SPB", "Janaki"],
                "year": 1984,
                "seconds": 240,
                "days_since_play": 5,
            },
            {
                "id": "pair1",
                "recording": "rec-pair1",
                "title": "Exact Pair 1",
                "album": "Film A",
                "film": "Film A",
                "composer": "Ilaiyaraaja",
                "singers": ["SPB", "S. Janaki"],
                "year": 1985,
                "seconds": 240,
                "days_since_play": 200,
                "play_count": 4,
            },
            {
                "id": "pair2",
                "recording": "rec-pair2",
                "title": "Exact Pair 2 Same Film",
                "album": "Film A",
                "film": "Film A",
                "composer": "Ilaiyaraaja",
                "singers": ["SPB", "S. Janaki"],
                "year": 1985,
                "seconds": 240,
                "days_since_play": 190,
                "play_count": 3,
            },
            {
                "id": "pair3",
                "recording": "rec-pair3",
                "title": "Exact Pair 3 Different Film",
                "album": "Film B",
                "film": "Film B",
                "composer": "Ilaiyaraaja",
                "singers": ["SPB", "Janaki"],
                "year": 1986,
                "seconds": 240,
                "days_since_play": 180,
                "play_count": 2,
            },
            {
                "id": "one_skip",
                "recording": "rec-one-skip",
                "title": "One Skip Strong Match",
                "album": "Film C",
                "film": "Film C",
                "composer": "Ilaiyaraaja",
                "singers": ["SPB", "Janaki"],
                "year": 1987,
                "seconds": 240,
                "skip_count": 1,
                "play_count": 3,
                "days_since_play": 40,
            },
            {
                "id": "many_skips",
                "recording": "rec-many-skips",
                "title": "Many Skips Match",
                "album": "Film D",
                "film": "Film D",
                "composer": "Ilaiyaraaja",
                "singers": ["SPB", "Janaki"],
                "year": 1987,
                "seconds": 240,
                "skip_count": 4,
                "play_count": 2,
                "days_since_play": 40,
            },
            {
                "id": "fav_rahman",
                "recording": "rec-fav-rahman",
                "title": "Favourite Rahman",
                "album": "Film R1",
                "film": "Film R1",
                "composer": "A.R. Rahman",
                "singers": ["SPB", "Chitra"],
                "year": 1994,
                "seconds": 300,
                "favorite": True,
                "replay_count": 2,
                "manual_choice_count": 2,
                "play_count": 6,
                "days_since_play": 30,
            },
            {
                "id": "msv_classic",
                "recording": "rec-msv",
                "title": "MSV Classic",
                "album": "Film M1",
                "film": "Film M1",
                "composer": "MSV",
                "singers": ["SPB"],
                "year": 1978,
                "seconds": 240,
                "play_count": 5,
                "days_since_play": 365,
            },
            {
                "id": "unheard_new",
                "recording": "rec-unheard",
                "title": "Never Observed Song",
                "album": "Film U",
                "film": "Film U",
                "composer": "Ilaiyaraaja",
                "singers": ["Yesudas"],
                "year": 1983,
                "seconds": 210,
                "days_since_play": None,
            },
            {
                "id": "z_dup_edition",
                "recording": "rec-pair1",
                "title": "Exact Pair 1 (Reissue)",
                "album": "Hits 2010",
                "film": "Film A",
                "composer": "Ilaiyaraaja",
                "singers": ["SPB", "S. Janaki"],
                "year": 1985,
                "release_year": 2010,
                "seconds": 240,
                "days_since_play": 200,
            },
        ],
    }


class Phase4EngineTests(unittest.TestCase):
    def test_transparent_scoring_and_weak_single_skip(self):
        snap = build_session_snapshot()
        res = engine.handle(snap, dict(version=1, mode="similar", seed="seed"))
        by_id = {r["id"]: r for r in res["results"]}
        # Exact singer pair beats partial shared vocals (excluding favourite boost)
        self.assertIn("Same singer pair: S. Janaki, S.P. Balasubrahmanyam", by_id["pair1"]["reasons"])
        # One skip is weak evidence: stays far above heavily-skipped match
        self.assertGreater(by_id["one_skip"]["score"], by_id["many_skips"]["score"] + 1.5)
        self.assertNotIn("Skipped ×1", by_id["one_skip"]["reasons"])
        self.assertIn("Skipped ×4", by_id["many_skips"]["reasons"])
        # Favourite + manual + replay reasons are transparent
        self.assertIn("Explicit favourite", by_id["fav_rahman"]["reasons"])
        self.assertIn("Replayed ×2", by_id["fav_rahman"]["reasons"])
        self.assertIn("Manually chosen ×2", by_id["fav_rahman"]["reasons"])
        # Duplicate recording removed
        self.assertNotIn("z_dup_edition", by_id)

    def test_separate_little_evidence_from_known_long_unheard(self):
        snap = build_session_snapshot()
        res = engine.handle(snap, dict(version=1, mode="rediscover"))
        known_ids = [r["id"] for r in res["results"]]
        little_ids = [r["id"] for r in res["little_evidence"]]
        # Known long-unheard songs are in results; unobserved track is ONLY in little_evidence
        self.assertIn("msv_classic", known_ids)
        self.assertNotIn("unheard_new", known_ids)
        self.assertEqual(little_ids, ["unheard_new"])
        self.assertIn("Little listening history", res["little_evidence"][0]["reasons"])

    def test_continuity_spaces_films_and_varies_composers(self):
        snap = build_session_snapshot()
        # Three equal-score tracks: pair1 (Film A), pair2 (Film A), pair3 (Film B)
        res = engine.handle(snap, dict(version=1, mode="mix", seconds=960, composer="Ilaiyaraaja"))
        ids = [r["id"] for r in res["results"]]
        # Film A (pair1) should NOT be immediately followed by Film A (pair2) when other films exist
        idx1 = ids.index("pair1")
        idx2 = ids.index("pair2")
        self.assertNotEqual(abs(idx1 - idx2), 1)

    def test_strict_request_wins_over_variety_and_reports_shortfall(self):
        snap = build_session_snapshot()
        # Request 60 minutes (3600s) of a single film — must still include both tracks from Film A
        # and report achievable duration shortfall!
        res = engine.handle(snap, dict(version=1, mode="mix", film="Film A", seconds=3600))
        self.assertEqual(len(res["results"]), 2)
        self.assertEqual(res["known_seconds"], 480)
        self.assertEqual(res["target_seconds"], 3600)
        self.assertEqual(res["shortfall_seconds"], 3120)
        self.assertIn("Achievable duration: 8 min of 1 hr", res["duration_notice"])

    def test_extended_duration_parsing(self):
        snap = build_session_snapshot()
        res_60m = preview(snap, dict(version=1, text="60 minutes of Ilaiyaraaja songs."))
        self.assertEqual(res_60m["interpretation"]["seconds"], 3600)
        self.assertEqual(res_60m["interpretation"]["composer"], "Ilaiyaraaja")
        self.assertTrue(res_60m["results"])
        res_ten = preview(snap, dict(version=1, text="Ten songs from SPB and Janaki"))
        self.assertEqual(res_ten["interpretation"]["limit"], 10)
        self.assertEqual(
            res_ten["interpretation"]["singers"],
            ["S.P. Balasubrahmanyam", "S. Janaki"],
        )
        self.assertTrue(res_ten["results"])
        res_two = preview(snap, dict(version=1, text="2 songs from SPB and Janaki"))
        self.assertEqual(len(res_two["results"]), 2)
        res_2h = preview(snap, dict(version=1, text="Ilaiyaraaja mix 2 hours"))
        self.assertEqual(res_2h["interpretation"]["seconds"], 7200)
        res_3h = preview(snap, dict(version=1, text="mix three hours"))
        self.assertEqual(res_3h["interpretation"]["seconds"], 10800)

    def test_ollama_loopback_and_normalization(self):
        self.assertEqual(validate_loopback_url("http://127.0.0.1:11434/"), "http://127.0.0.1:11434")
        with self.assertRaises(ValueError):
            validate_loopback_url("https://api.openai.com/v1")
        q = normalize_llm_intent({
            "mode": "mix",
            "composer": "Ilaiyaraaja",
            "singers": ["SPB", "Janaki"],
            "years": [1980, 1989],
            "limit": 10,
            "use_current_seed": False,
        })
        self.assertEqual(q["limit"], 10)
        self.assertEqual(q["composer"], "Ilaiyaraaja")
        with self.assertRaisesRegex(ValueError, "current track"):
            normalize_llm_intent({"mode": "similar", "singers": [], "use_current_seed": True})

    def test_dynamic_db_artist_resolution_and_alias_sanitization(self):
        snap = build_session_snapshot()
        snap["tracks"].append({
            "id": "ysr1",
            "recording": "rec-ysr1",
            "title": "Paiyaa Song",
            "album": "Paiyaa",
            "film": "Paiyaa",
            "composer": "Yuvan Shankar Raja",
            "singers": ["Karthik"],
            "year": 2010,
            "seconds": 260,
        })
        # Works immediately without Yuvan Shankar Raja or Karthik in aliases.json
        res = preview(snap, dict(version=1, text="Yuvan Shankar Raja songs sung by Karthik"))
        self.assertEqual([r["id"] for r in res["results"]], ["ysr1"])
        # Live DB names appear in Ollama's system prompt
        prompt = build_system_prompt(snap)
        self.assertIn("Yuvan Shankar Raja", prompt)
        self.assertIn("Karthik", prompt)
        # sanitize_groups drops hallucinated or unrelated variants
        cleaned = sanitize_groups(
            [{"canonical": "Yuvan Shankar Raja", "variants": ["Yuvan Shakar Raja", "Deva", "Hallucinated Person"]}],
            input_names=["Yuvan Shankar Raja", "Yuvan Shakar Raja", "Deva"],
            existing_canonicals=["Ilaiyaraaja"],
        )
        self.assertEqual(cleaned, {"Yuvan Shankar Raja": ["Yuvan Shakar Raja"]})


class Phase4IngestFeedbackTests(unittest.TestCase):
    def test_history_signals_and_reversible_feedback_in_store(self):
        snap = build_session_snapshot()
        with tempfile.TemporaryDirectory() as tmp:
            store = IngestStore(Path(tmp) / "ingest.sqlite3", initial_snapshot=snap)
            store.ingest_history_batch({
                "version": 1,
                "library": "nas-tamil",
                "generation": "gen-1",
                "batch_id": "hb-1",
                "seq_start": 1,
                "seq_end": 4,
                "events": [
                    {"event_id": "e1", "seq": 1, "track_id": "msv_classic", "event_type": "play_start",
                     "utc_ms": 1_700_000_000_000, "listened_seconds": 120, "source": "manual"},
                    {"event_id": "e2", "seq": 2, "track_id": "msv_classic", "event_type": "replay",
                     "utc_ms": 1_700_000_200_000, "listened_seconds": 240, "source": "remote"},
                    {"event_id": "e3", "seq": 3, "track_id": "unheard_new", "event_type": "explicit_skip",
                     "utc_ms": 1_700_000_300_000, "listened_seconds": 8, "source": "remote"},
                    {"event_id": "e4", "seq": 4, "track_id": "pair3", "event_type": "completed",
                     "utc_ms": 1_700_000_500_000, "listened_seconds": 240, "source": "queue"},
                ],
            })
            fb = store.record_feedback({
                "version": 1,
                "track_id": "pair3",
                "preference": "favorite",
                "request_id": "req-1",
                "event_id": "fb-1",
            })
            self.assertEqual(fb["status"], "saved")
            self.assertTrue(fb["reversible"])

            live = store.current_snapshot(now_ms=1_700_864_000_000)
            by_id = {t["id"]: t for t in live["tracks"]}
            self.assertEqual(by_id["msv_classic"]["replay_count"], 1)
            self.assertEqual(by_id["msv_classic"]["manual_choice_count"], 2)
            self.assertEqual(by_id["unheard_new"]["skip_count"], 1)
            self.assertTrue(by_id["pair3"]["favorite"])

            # Reverse feedback back to neutral
            store.record_feedback({"version": 1, "track_id": "pair3", "preference": "neutral"})
            live2 = store.current_snapshot(now_ms=1_700_864_000_000)
            by_id2 = {t["id"]: t for t in live2["tracks"]}
            self.assertNotIn("favorite", by_id2["pair3"])


@unittest.skipUnless(TestClient, "Install recommendation/requirements.txt for HTTP tests")
class Phase4FeedbackApiTests(unittest.IsolatedAsyncioTestCase):
    async def test_feedback_endpoint_affects_query_and_reverses(self):
        origin = "https://localhost"
        digest = hashlib.sha256(b"remote").hexdigest()
        snap = build_session_snapshot()
        with tempfile.TemporaryDirectory() as tmp:
            store = IngestStore(Path(tmp) / "ingest.sqlite3", initial_snapshot=snap)
            app = application(snap, [origin], digest, store=store)
            headers = {"Origin": origin, "Authorization": "Bearer remote"}
            async with TestClient(TestServer(app)) as client:
                r1 = await client.post("/v1/feedback", headers=headers, json={
                    "version": 1, "track_id": "pair3", "preference": "favorite",
                })
                self.assertEqual(r1.status, 200)
                q1 = await client.post("/v1/query", headers=headers, json={
                    "version": 1, "mode": "similar", "seed": "seed",
                })
                body1 = await q1.json()
                self.assertEqual(body1["results"][0]["id"], "pair3")
                self.assertIn("Explicit favourite", body1["results"][0]["reasons"])

                # Reverse to neutral
                r2 = await client.post("/v1/feedback", headers=headers, json={
                    "version": 1, "track_id": "pair3", "preference": "neutral",
                })
                self.assertEqual(r2.status, 200)
                q2 = await client.post("/v1/query", headers=headers, json={
                    "version": 1, "mode": "similar", "seed": "seed",
                })
                body2 = await q2.json()
                p3 = next(r for r in body2["results"] if r["id"] == "pair3")
                self.assertNotIn("Explicit favourite", p3["reasons"])

    async def test_ollama_fallback_only_on_unrecognized_phrasing(self):
        origin = "https://localhost"
        digest = hashlib.sha256(b"remote").hexdigest()
        snap = build_session_snapshot()
        llm_calls = []

        def fake_llm(text, current=None, exclude=None, snapshot=None):
            llm_calls.append(text)
            return normalize_llm_intent({
                "mode": "mix",
                "singers": ["SPB", "Janaki"],
                "limit": 2,
                "use_current_seed": False,
            }, current=current, exclude=exclude)

        app = application(snap, [origin], digest, llm_parser=fake_llm)
        headers = {"Origin": origin, "Authorization": "Bearer remote"}
        async with TestClient(TestServer(app)) as client:
            pair = await client.post("/v1/pair", headers=headers)
            self.assertTrue((await pair.json())["llm"])

            # Fast path handled by deterministic rules — LLM NOT called
            r_fast = await client.post("/v1/query", headers=headers, json={
                "version": 1, "text": "Ten songs from SPB and Janaki",
            })
            b_fast = await r_fast.json()
            self.assertEqual(r_fast.status, 200)
            self.assertEqual(b_fast["parser"], "rules")
            self.assertEqual(llm_calls, [])

            # Complex natural phrasing falls back to local LLM -> strict engine validation
            r_llm = await client.post("/v1/query", headers=headers, json={
                "version": 1, "text": "could you line up a couple of nostalgic SPB and Janaki classics",
            })
            b_llm = await r_llm.json()
            self.assertEqual(r_llm.status, 200)
            self.assertEqual(b_llm["parser"], "ollama")
            self.assertEqual(len(b_llm["results"]), 2)
            self.assertEqual(len(llm_calls), 1)

    async def test_openai_compatible_local_llm_parser(self):
        from aiohttp import web
        from llm_intent import is_openai_compatible_url, make_ollama_parser, validate_loopback_url

        self.assertTrue(is_openai_compatible_url("http://127.0.0.1:47831/v1"))
        self.assertTrue(is_openai_compatible_url("http://127.0.0.1:47831/v1/chat/completions"))
        self.assertFalse(is_openai_compatible_url("http://127.0.0.1:11434"))
        with self.assertRaises(ValueError):
            validate_loopback_url("https://api.openai.com/v1")

        received = []

        async def chat_completions(request):
            received.append((request.path, await request.json()))
            return web.json_response({
                "choices": [{
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "content": json.dumps({
                            "action": "play_now",
                            "mode": "search",
                            "title": "Roja",
                            "film": None,
                            "composer": None,
                            "singers": [],
                            "years": None,
                            "duet": None,
                            "seconds": None,
                            "limit": None,
                            "min_days": None,
                            "mood": None,
                            "sort": None,
                            "use_current_seed": False,
                        }),
                    },
                }],
            })

        app = web.Application()
        app.router.add_post("/v1/chat/completions", chat_completions)
        async with TestServer(app) as server:
            base_url = str(server.make_url("/v1"))
            parser = make_ollama_parser("qwen4-35b-a3b-gsq-rco-iq3_s", base_url=base_url)
            # urllib is blocking, run in executor so the TestServer event loop stays responsive
            import asyncio
            result = await asyncio.get_running_loop().run_in_executor(None, parser, "Play Roja")

        self.assertEqual(result["title"], "Roja")
        self.assertEqual(result["mode"], "search")
        self.assertEqual(len(received), 1)
        path, payload = received[0]
        self.assertEqual(path, "/v1/chat/completions")
        self.assertEqual(payload["model"], "qwen4-35b-a3b-gsq-rco-iq3_s")
        self.assertEqual(payload["temperature"], 0)
        self.assertEqual(payload["reasoning_effort"], "none")
        self.assertEqual(payload["response_format"]["type"], "json_schema")
        self.assertTrue(payload["response_format"]["json_schema"]["strict"])
        self.assertNotIn("think", payload)
        self.assertNotIn("keep_alive", payload)


if __name__ == "__main__":
    unittest.main()
