"""HTTP contract tests for POST /v1/voice-query and the hardened LLM fallback gate."""
import hashlib
import unittest

try:
    from aiohttp.test_utils import TestClient, TestServer
    from server import application, MAX_AUDIO
    from test_voice_nlu import build_voice_snapshot
except ModuleNotFoundError:
    TestClient = None


@unittest.skipUnless(TestClient, "Install recommendation/requirements.txt for HTTP tests")
class VoiceQueryApiTests(unittest.IsolatedAsyncioTestCase):
    async def test_single_round_trip_voice_query_never_calls_llm_for_song_from_film(self):
        origin = "https://localhost"
        digest = hashlib.sha256(b"remote").hexdigest()
        snap = build_voice_snapshot()
        llm_calls = []

        def fake_llm(text, current=None, exclude=None, snapshot=None):
            llm_calls.append(text)
            return {
                "version": 1,
                "mode": "search",
                "composer": "Ilaiyaraaja",
                "singers": ["K.S. Chithra"],
                "exclude": [],
            }

        def fake_recognize(data, lang):
            return "Play Magale from Batha."

        fake_recognize.with_metadata = lambda data, lang: {
            "transcript": "Play Magale from Batha.",
            "language": "en",
            "language_prob": 0.91,
            "low_confidence": False,
        }

        app = application(
            snap, [origin], digest=digest, recognize=fake_recognize, llm_parser=fake_llm
        )
        headers = {
            "Origin": origin,
            "Authorization": "Bearer remote",
            "Content-Type": "application/octet-stream",
            "X-Current-Track": "roja_1",
            "X-Exclude-Tracks": '["roja_2"]',
        }
        async with TestClient(TestServer(app)) as client:
            opts = await client.options("/v1/voice-query", headers={"Origin": origin})
            self.assertEqual(opts.status, 200)
            allow_headers = opts.headers.get("Access-Control-Allow-Headers", "")
            self.assertIn("X-Current-Track", allow_headers)
            self.assertIn("X-Exclude-Tracks", allow_headers)

            resp = await client.post("/v1/voice-query", headers=headers, data=b"\x01\x00" * 1600)
            self.assertEqual(resp.status, 200)
            body = await resp.json()
            self.assertEqual(body["transcript"], "Play Magale from Batha.")
            self.assertEqual(body["asr"]["language"], "en")
            self.assertFalse(body["asr"]["low_confidence"])
            self.assertEqual(body["parser"], "rules")
            self.assertEqual(body["action"], "play_now")
            self.assertEqual(body["confidence_tier"], "high")
            self.assertEqual(body["results"][0]["id"], "baasha_dsd")
            self.assertEqual(len(body["other_editions"]), 3)
            self.assertEqual(llm_calls, [])

            # Querying an unmatched song_from_film also MUST NOT invoke LLM overwrite
            q_miss = await client.post(
                "/v1/query",
                headers={"Origin": origin, "Authorization": "Bearer remote"},
                json={"version": 1, "text": "Play Shape of You from Divide"},
            )
            self.assertEqual(q_miss.status, 200)
            miss_body = await q_miss.json()
            self.assertEqual(miss_body["parser"], "rules")
            self.assertEqual(miss_body["confidence_tier"], "low")
            self.assertEqual(miss_body["results"], [])
            self.assertEqual(llm_calls, [])

    async def test_voice_query_silence_and_limits(self):
        origin = "https://localhost"
        digest = hashlib.sha256(b"remote").hexdigest()
        snap = build_voice_snapshot()

        def silent_recognize(data, lang):
            return ""

        silent_recognize.with_metadata = lambda data, lang: {
            "transcript": "",
            "language": lang,
            "language_prob": 0.0,
            "low_confidence": True,
        }

        app = application(snap, [origin], digest=digest, recognize=silent_recognize)
        headers = {
            "Origin": origin,
            "Authorization": "Bearer remote",
            "Content-Type": "application/octet-stream",
        }
        async with TestClient(TestServer(app)) as client:
            too_big = await client.post("/v1/voice-query", headers=headers, data=bytes(MAX_AUDIO + 1))
            self.assertEqual(too_big.status, 413)

            bad_lang = await client.post(
                "/v1/voice-query",
                headers={**headers, "X-Language": "fr"},
                data=b"\x01\x00" * 800,
            )
            self.assertEqual(bad_lang.status, 400)

            empty = await client.post("/v1/voice-query", headers=headers, data=b"\x00\x00" * 800)
            self.assertEqual(empty.status, 200)
            eb = await empty.json()
            self.assertEqual(eb["transcript"], "")
            self.assertEqual(eb["confidence_tier"], "low")
            self.assertEqual(eb["results"], [])


if __name__ == "__main__":
    unittest.main()
