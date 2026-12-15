import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from engine import ROOT
from guided import GuidedTest, PROMPTS, MAX_AUDIO

try:
    from aiohttp.test_utils import TestClient, TestServer
    from server import application
except ModuleNotFoundError:
    TestClient = None


class GuidedTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.session = GuidedTest(self.folder, "test")
        self.clip = b"\x01\x00" * 5000

    def test_all_thirty_and_resume(self):
        self.assertEqual(len(PROMPTS), 30)
        for key in PROMPTS:
            self.session.save(key, self.clip, False)
        resumed = GuidedTest(self.folder, "test")
        self.assertTrue(all(p["saved"] for p in resumed.status()["prompts"]))
        for key, prompt in PROMPTS.items():
            def recognize(data, language):
                self.assertEqual(data, self.clip)
                self.assertEqual(language, "en" if key.startswith("en-") else "ta")
                return prompt
            result = resumed.evaluate(key, recognize)
            self.assertTrue(result["correct"] and result["exact"])
        self.assertFalse(resumed.evaluate("ta-1", lambda *_: "")["correct"])

    def test_protection(self):
        for bad in [bytes(6400), self.clip[:300], self.clip[:-1], b"x" * (MAX_AUDIO + 2)]:
            with self.assertRaises(ValueError):
                self.session.save("ta-1", bad, False)
        with self.assertRaises(ValueError):
            self.session.save("../invalid", self.clip, False)
        self.session.save("ta-1", self.clip, False)
        with self.assertRaises(ValueError):
            self.session.save("ta-1", self.clip, False)
        self.session.save("ta-1", self.clip * 2, True)
        self.assertEqual((self.folder / "ta-1.pcm").read_bytes(), self.clip * 2)
        (self.folder / "cadence-prompts.sha256").write_text("changed")
        with self.assertRaises(ValueError):
            GuidedTest(self.folder, "test")

    def test_personal_searches(self):
        from personal_test import score_personal
        session = GuidedTest(self.folder / "personal", "test", personal=True)
        self.assertEqual(len(session.prompts), 7)
        for key, prompt in session.prompts.items():
            session.save(key, self.clip, False)
            def recognize(data, language):
                self.assertIsNone(language)
                return prompt
            result = session.evaluate(key, recognize, "auto")
            self.assertTrue(result["exact"] and result["correct"])
            self.assertFalse(self.session.clip(key).exists())
        for key, phrase in [("ta-1", "Mouna Ragam"), ("ta-1", "மவுண ராகம்"),
                            ("ta-2", "Poongatru Puthithanathu"),
                            ("ta-3", "Ninnukori Varnam"), ("ta-4", "Eduda Andha Suriya Melam"),
                            ("mixed-1", "Ilayaraja eighties melody songs"),
                            ("en-1", "S.P.B. & Janaki duet songs"),
                            ("en-2", "Composed by MSV and sung by TMS.")]:
            self.assertTrue(score_personal(key, phrase)["correct"], phrase)
        for key, phrase in [("en-1", "SPB duet songs"), ("mixed-1", "Ilayaraja melody songs"),
                            ("en-2", "Songs composed by TMS and sung by MSV")]:
            self.assertFalse(score_personal(key, phrase)["correct"])

    def test_film_suite(self):
        from film_test import CASES, score_film
        films = GuidedTest(self.folder / "films", "test", films=True)
        self.assertNotEqual(self.session.version, films.version)
        self.assertEqual(len(films.prompts), 10)
        for key, row in zip(films.prompts, CASES):
            for name in row[3:]:
                self.assertTrue(score_film(key, row[0] + " " + name)["correct"])
        self.assertTrue(score_film("mixed-1", "Pause Roja")["title_ok"])
        self.assertFalse(score_film("mixed-1", "Queue songs from Roja")["correct"])
        self.assertFalse(score_film("mixed-1", "Play songs from Nayagan")["correct"])
        self.assertFalse(score_film("mixed-5", "Play songs from Punnagai Mannan")["correct"])
        films.save("mixed-1", self.clip, False)
        self.assertFalse(self.session.clip("mixed-1").exists())
        for hint in ("en", "ta", "auto"):
            def recognize(data, language):
                self.assertEqual(language, None if hint == "auto" else hint)
                return "Play songs from Roja"
            self.assertTrue(films.evaluate("mixed-1", recognize, hint)["correct"])


@unittest.skipUnless(TestClient, "Install aiohttp")
class GuidedApiTests(unittest.IsolatedAsyncioTestCase):
    async def test_access_and_scoring(self):
        snapshot = json.loads((ROOT / "fixture.json").read_text("utf8"))
        origin = "https://localhost"
        digest = hashlib.sha256(b"test").hexdigest()
        headers = {"Origin": origin, "Authorization": "Bearer test"}
        with TemporaryDirectory() as folder:
            session = GuidedTest(folder, "test")
            for guided in [None, session]:
                app = application(snapshot, [origin], digest, lambda *_: "Garden", guided)
                async with TestClient(TestServer(app)) as client:
                    response = await client.post("/v1/test", headers=headers)
                    if not guided:
                        self.assertEqual(response.status, 404)
                        continue
                    self.assertEqual(len((await response.json())["prompts"]), 30)
                    personal = await client.post("/v1/test?suite=personal", headers=headers)
                    group = await personal.json()
                    self.assertEqual(len(group["prompts"]), 7)
                    query = dict(suite="personal", id="en-1", version=group["version"])
                    saved = await client.post("/v1/test/save", headers=headers, params=query,
                                              data=b"\x02\x00" * 8000)
                    self.assertEqual(saved.status, 200)
                    scored = await client.post("/v1/test/score", headers=headers, params=query, json={})
                    self.assertFalse((await scored.json())["correct"])
                    params = dict(id="en-7", version=session.version)
                    for auth, code in [({"Origin": origin}, 401), (headers, 200), (headers, 400)]:
                        response = await client.post("/v1/test/save", headers=auth, params=params,
                                                     data=b"\x02\x00" * 8000)
                        self.assertEqual(response.status, code)
                    response = await client.post("/v1/test/score", headers=headers, params=params, json={})
                    self.assertTrue((await response.json())["correct"])
                    params["version"] = "old"
                    response = await client.post("/v1/test/score", headers=headers, params=params, json={})
                    self.assertEqual(response.status, 409)
