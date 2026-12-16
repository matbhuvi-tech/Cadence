import hashlib
import json
import unittest
from unittest.mock import Mock, patch

from engine import ROOT
from evaluate import CASES
from intent import preview


def fixture():
    return json.loads((ROOT / "fixture.json").read_text("utf8"))


class PreviewTests(unittest.TestCase):
    def query(self, text, **context):
        return preview(fixture(), dict(version=1, text=text, **context))

    def test_references(self):
        for group in CASES.values():
            for prompt in group:
                with self.subTest(prompt=prompt):
                    result = self.query(prompt, current="a")
                    self.assertTrue(result["results"])
                    self.assertFalse(result.get("choose_one"))

    def test_explicit_constraints(self):
        result = self.query(CASES["ta"][0])
        q = result["interpretation"]
        self.assertEqual(q["composer"], "Ilaiyaraaja")
        self.assertEqual(q["years"], [1980, 1989])
        self.assertEqual(q["singers"], ["S.P. Balasubrahmanyam", "S. Janaki"])
        self.assertEqual([t["id"] for t in result["results"]], ["a"])
        self.assertFalse(self.query(CASES["ta"][0], exclude=["b"])["results"])
        with self.assertRaisesRegex(ValueError, "current"):
            self.query(CASES["mixed"][0])
        q = self.query(CASES["mixed"][0], current="a")["interpretation"]
        self.assertEqual((q["mode"], q["seed"], q["seconds"]), ("similar", "a", 3600))
        history = self.query(CASES["en"][0])
        self.assertIn("incomplete", history["notice"])
        self.assertEqual(history["interpretation"]["min_days"], 180)
        self.assertEqual([t["id"] for t in history["results"]], ["f"])
        self.assertEqual(self.query(CASES["en"][2])["interpretation"]["film"], "film a")
        self.assertFalse(self.query("happy Rahman songs")["results"])
        self.assertTrue(self.query("Chithraa")["alternatives"])
        with self.assertRaises(ValueError):
            self.query("Rahman unknown songs")

    def test_choice(self):
        snap = fixture()
        snap["tracks"].append(dict(snap["tracks"][2], recording="new", id="new", album="Other"))
        self.assertTrue(preview(snap, dict(version=1, text="Evening"))["choose_one"])

    def test_tamil_spelling_variants(self):
        for phrase, reference in (("ஒரு மணிநேரம் பாடல்கள்.", "one hour"),
                                  ("ரஹ்மான் சாங்ஸ்.", "Rahman songs")):
            self.assertEqual(self.query(phrase)["interpretation"],
                             self.query(reference)["interpretation"])

    def test_tamil_phonetic_and_personal_queries(self):
        snap = fixture()
        snap["tracks"].extend([
            dict(snap["tracks"][0], id="mr", recording="rec-mr", title="மௌன ராகம்",
                 film="மௌன ராகம்", album="Mouna Ragam"),
            dict(snap["tracks"][0], id="pp", recording="rec-pp", title="பூங்காற்று புதிதானது",
                 film="மூன்றாம் பிறை", album="Moondram Pirai"),
        ])
        # Phonetic Tamil variant resolves uniquely to canonical title
        res = preview(snap, dict(version=1, text="மவுண ராகம்"))
        self.assertEqual([t["id"] for t in res["results"]], ["mr"])
        # Clipped/partial Tamil title surfaces full title in alternatives
        partial = preview(snap, dict(version=1, text="புதிதானது."))
        self.assertIn("பூங்காற்று புதிதானது", partial["alternatives"])
        # Composed by MSV and sung by TMS parses cleanly
        msv = preview(snap, dict(version=1, text="Composed by MSV and sung by TMS."))["interpretation"]
        self.assertEqual(msv["composer"], "M.S. Viswanathan")
        self.assertEqual(msv["singers"], ["T.M. Soundararajan"])
        # 1980s melody songs parses cleanly
        mel = preview(snap, dict(version=1, text="Ilaiyaraaja, 1980s melody songs."))["interpretation"]
        self.assertEqual(mel["composer"], "Ilaiyaraaja")
        self.assertEqual(mel["years"], [1980, 1989])
        self.assertEqual(mel["mood"], "melody")
        # Natural "Play songs from <film>" parses as film query
        film_q = preview(snap, dict(version=1, text="Play songs from Jananayagan."))["interpretation"]
        self.assertEqual(film_q["film"], "jananayagan")


try:
    from aiohttp.test_utils import TestClient, TestServer
    from server import application, MAX_AUDIO, transcriber
except ModuleNotFoundError:
    TestClient = None


@unittest.skipUnless(TestClient, "Install recommendation/requirements.txt for HTTP tests")
class ApiTests(unittest.IsolatedAsyncioTestCase):
    def test_context_echo_and_silence(self):
        with patch("faster_whisper.WhisperModel") as model:
            recognize = transcriber("local-model", music_context=True)
            self.assertEqual(recognize(bytes(3200), "ta"), "")
            decode = model.return_value.transcribe
            decode.assert_not_called()
            decode.return_value = ([Mock(text="இளையராஜா, ரஹ்மான், எஸ்.பி.பி, ஜானகி, சித்ரா.")], None)
            self.assertEqual(recognize(b"\x01\x00" * 1600, "ta"), "")
            self.assertTrue(decode.call_args.kwargs["initial_prompt"])

    def test_device_and_language(self):
        with patch("faster_whisper.WhisperModel") as model:
            model.return_value.transcribe.return_value = ([], None)
            for device, precision in (("cpu", "int8"), ("cuda", "float16")):
                recognize = transcriber("local-model", device)
                self.assertEqual(model.call_args.kwargs["device"], device)
                self.assertEqual(model.call_args.kwargs["compute_type"], precision)
                self.assertTrue(model.call_args.kwargs["local_files_only"])
                for language in ("ta", "en", None):
                    recognize(b"\x01\x00" * 1600, language)
                    self.assertEqual(model.return_value.transcribe.call_args.kwargs["language"], language)
            model.side_effect = RuntimeError("CUDA unavailable")
            with self.assertRaisesRegex(RuntimeError, "CUDA unavailable"):
                transcriber("local-model", "cuda")
            self.assertEqual(model.call_count, 3)

    async def test_permissions_and_limits(self):
        origin = "https://localhost"
        digest = hashlib.sha256(b"remote").hexdigest()
        calls = []
        app = application(fixture(), [origin], digest,
                          lambda data, lang: calls.append((len(data), lang)) or "Garden")
        async with TestClient(TestServer(app)) as client:
            headers = {"Origin": origin, "Authorization": "Bearer remote"}
            for token, site, expected in (("ingest", origin, 401), ("remote", "https://other", 403),
                                          ("remote", origin, 200)):
                response = await client.post("/v1/pair", headers={
                    "Origin": site, "Authorization": "Bearer " + token})
                self.assertEqual(response.status, expected)
            response = await client.options("/v1/query", headers={"Origin": origin})
            self.assertEqual(response.headers["Access-Control-Allow-Origin"], origin)
            response = await client.post("/v1/query", headers=headers, json=dict(version=1, text="Garden"))
            self.assertEqual((await response.json())["results"][0]["id"], "f")
            response = await client.post("/v1/transcribe", headers=headers, data=bytes(MAX_AUDIO + 1))
            self.assertEqual(response.status, 413)
            self.assertFalse(calls)
            response = await client.post("/v1/transcribe", headers=headers, data=bytes(64000))
            self.assertEqual((await response.json())["transcript"], "Garden")
            self.assertEqual(calls, [(64000, None)])

    async def test_tokenless_lan_requests(self):
        origin = "https://localhost"
        calls = []
        app = application(fixture(), [origin], digest=None,
                          recognize=lambda data, lang: calls.append((len(data), lang)) or "Garden")
        async with TestClient(TestServer(app)) as client:
            disallowed = await client.post("/v1/pair", headers={"Origin": "https://other"})
            self.assertEqual(disallowed.status, 403)

            headers = {"Origin": origin}
            paired = await client.post("/v1/pair", headers=headers)
            self.assertEqual(paired.status, 200)
            self.assertEqual((await paired.json())["library"], "demo")

            queried = await client.post("/v1/query", headers=headers, json=dict(version=1, text="Garden"))
            self.assertEqual(queried.status, 200)
            self.assertEqual((await queried.json())["results"][0]["id"], "f")

            transcribed = await client.post("/v1/transcribe", headers=headers, data=bytes(64000))
            self.assertEqual(transcribed.status, 200)
            self.assertEqual((await transcribed.json())["transcript"], "Garden")

            feedback = await client.post(
                "/v1/feedback",
                headers=headers,
                json=dict(version=1, track_id="f", preference="favorite"),
            )
            self.assertEqual(feedback.status, 200)
            self.assertEqual((await feedback.json())["status"], "saved")
