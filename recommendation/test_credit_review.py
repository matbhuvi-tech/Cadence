import hashlib
import json
import unittest

from aiohttp.test_utils import TestClient, TestServer
from aiohttp import web
from credit_review import make_credit_reviewer
from engine import ROOT
from server import application


class CreditReviewApiTests(unittest.IsolatedAsyncioTestCase):
    async def test_search_only_and_no_local_capabilities(self):
        from unittest.mock import AsyncMock, patch
        body = {"mode": "film_spellings", "album": "Roja"}
        with patch("credit_review.search_titles", new=AsyncMock(return_value=["Roja"])) as search:
            disabled = make_credit_reviewer(None, None, False)
            self.assertEqual(await disabled(body), [])
            search.assert_not_awaited()
            reviewer = make_credit_reviewer(None, None, True)
            self.assertEqual(await reviewer(body), ["Roja"])
            self.assertEqual(await reviewer({"mode": "album_alignment"}), [])
            self.assertIsNone(await reviewer({}))

    def test_rank_pages(self):
        from credit_review import rank_pages
        self.assertEqual(rank_pages(["Other", "Film"], ["FILM", "Another"]), ["Film", "Other", "Another"])
        self.assertEqual(len(rank_pages(list("abcdef"), list("ghijk"))), 5)

    async def test_album_alignment_accepts_abstention_and_rejects_invalid_rows(self):
        answers = [[0, None], [1, 0], [0], [False, None]]

        async def chat(request):
            schema = (await request.json())["format"]["properties"]
            self.assertEqual(schema["song1"]["enum"], [None])
            self.assertEqual(schema["song0"]["enum"], [0, None])
            return web.json_response({"message": {"content": json.dumps(dict(zip(["song0","song1"],answers.pop(0))))}})

        app = web.Application()
        app.router.add_post("/api/chat", chat)
        async with TestServer(app) as server:
            review = make_credit_reviewer("qwen2.5:7b", str(server.make_url("/")))
            body = {"mode": "album_alignment", "albumTracks": ["A", "B"], "rows": [{"index":0,"title":"A","artist":"Singer"}]}
            self.assertEqual(await review(body), [0, None])
            for _ in range(3):
                with self.assertRaises(ValueError):
                    await review(body)

    async def test_film_search_hints_are_bounded(self):
        results = [["Ratchagan"], ["https://example.org"], ["a", "b", "c"]]

        async def chat(request):
            self.assertEqual((await request.json())["format"]["required"], ["spellings"])
            return web.json_response({"message": {"content": json.dumps({"spellings": results.pop(0)})}})

        app = web.Application()
        app.router.add_post("/api/chat", chat)
        async with TestServer(app) as server:
            review = make_credit_reviewer("qwen2.5:7b", str(server.make_url("/")))
            body = {"mode": "film_spellings", "album": "Ratchakan"}
            self.assertEqual(await review(body), ["Ratchagan"])
            for _ in range(2):
                with self.assertRaises(ValueError):
                    await review(body)

    async def test_ollama_request_selects_source_index_with_keep_alive(self):
        received = []

        async def chat(request):
            received.append(await request.json())
            return web.json_response({"message": {"content": '{"index":0}'}})

        app = web.Application()
        app.router.add_post("/api/chat", chat)
        async with TestServer(app) as server:
            reviewer = make_credit_reviewer("qwen2.5:7b", str(server.make_url("/")))
            selected = await reviewer({"album": "Roja", "track": "Song", "rows": [{"index": 0, "title": "Song", "artist": "Minmini"}]})
            self.assertEqual(selected, 0)
            self.assertEqual(received[0]["model"], "qwen2.5:7b")
            self.assertIs(received[0]["think"], False)
            self.assertEqual(received[0]["keep_alive"], "5m")
            self.assertEqual(received[0]["format"]["required"], ["index"])

    async def test_ingest_authenticated_index_only_review(self):
        calls = []

        async def reviewer(body):
            calls.append(body)
            if body.get("mode") == "film_spellings":
                return ["Kaadhal Mannan"]
            return 0 if len(calls) == 1 else 99

        snapshot = json.loads((ROOT / "fixture.json").read_text("utf-8"))
        app = application(snapshot, [], ingest_digest=hashlib.sha256(b"ingest-test").hexdigest(), credit_reviewer=reviewer)
        path = "/v1/enrichment/credit-review"
        body = {"album": "Roja", "track": "Song", "rows": [{"index": 0, "title": "Song", "artist": "Minmini"}]}
        async with TestClient(TestServer(app)) as client:
            self.assertEqual((await client.post(path, json=body)).status, 401)
            self.assertEqual(calls, [])
            headers = {"Authorization": "Bearer ingest-test"}
            self.assertEqual((await client.post(path, json={"rows": []}, headers=headers)).status, 400)
            response = await client.post(path, json=body, headers=headers)
            self.assertEqual(response.status, 200)
            self.assertEqual(await response.json(), {"index": 0})
            self.assertEqual((await client.post(path, json=body, headers=headers)).status, 502)
            hints = dict(body, mode="film_spellings", album="Kaadal Mannan")
            response = await client.post(path, json=hints, headers=headers)
            self.assertEqual(await response.json(), {"spellings": ["Kaadhal Mannan"]})

class SearchAttributionTests(unittest.TestCase):
    def test_only_observed_titles_are_attributed(self):
        from credit_review import FilmHints, search_query, track_query
        self.assertEqual(track_query({"albumTracks":["Track 12","Kothu Parotta","Orey Kannil"],
                                      "composer":"Vidyasagar"}), "Kothu Parotta Orey Kannil Vidyasagar")
        self.assertEqual(track_query({"albumTracks":["C:/private/file","Unknown"]}), "")
        sample = FilmHints([], ["Ratchagan"], searched=True, modeled=True)
        self.assertEqual((sample.searched, sample.modeled, sample.page_count), (True, True, 1))
        self.assertEqual(FilmHints(["Ratchagan", "Other"], ["RATCHAGAN"]).search_matches, ["Ratchagan"])
        self.assertEqual(search_query("Film !"), "Film Tamil film soundtrack site:en.wikipedia.org")
