import hashlib
import json
import unittest

from aiohttp.test_utils import TestClient, TestServer
from aiohttp import web
from credit_review import make_credit_reviewer
from engine import ROOT
from server import application


class CreditReviewApiTests(unittest.IsolatedAsyncioTestCase):
    async def test_search_backoff_still_serves_cached_results(self):
        import tempfile
        from pathlib import Path
        from unittest.mock import patch
        import credit_review
        from credit_review import SearchUnavailable, configure_search_cache, reset_search_cache, search_titles

        with tempfile.TemporaryDirectory() as tmp:
            db_file = Path(tmp) / "searxng_cache.sqlite3"
            configure_search_cache(db_file)
            reset_search_cache()
            credit_review._cache_put(
                credit_review.research_query("CachedFilm"),
                True,
                [{"domain": "wikipedia.org", "page": "CachedFilm", "excerpt": "2012 Tamil film"}],
            )
            # Clear RAM cache to prove SQLite persistence across restarts AND cache-before-backoff ordering!
            credit_review._search_cache.clear()
            with patch("credit_review._search_retry_at", float("inf")), patch("credit_review.ClientSession") as http:
                cached_hit = await search_titles("CachedFilm", excerpts=True)
                self.assertEqual(len(cached_hit), 1)
                self.assertEqual(cached_hit[0]["page"], "CachedFilm")
                self.assertIsInstance(await search_titles("UncachedFilm", excerpts=True), SearchUnavailable)
                http.assert_not_called()
            configure_search_cache(None)
            reset_search_cache()

    async def test_field_research(self):
        from unittest.mock import patch, AsyncMock
        body = {"mode":"field_research", "album":"Film", "fields":[{"field":"year","options":[1998,1997]}]}
        results = [0, False, 2]
        async def chat(request):
            data = await request.json()
            self.assertIn("1998 film", data["messages"][1]["content"])
            return web.json_response({"message":{"content":json.dumps({"f0":{"choice":results.pop(0),"confidence":"high"}})}})
        app = web.Application()
        app.router.add_post("/api/chat", chat)
        async with TestServer(app) as server:
            with patch("credit_review.search_titles", new=AsyncMock(return_value=[{"page":"Film","excerpt":"1998 film"}])) as search:
                self.assertFalse((await make_credit_reviewer(None,None,True)(body))["available"])
                search.assert_not_awaited()
                review = make_credit_reviewer("qwen4:35b-a3b",str(server.make_url("/")),True)
                self.assertEqual((await review(body))["decisions"][0]["choice"],0)
                search.assert_awaited_once_with("Film", excerpts=True)
                skipped = await review({**body, "fields": [{"field": "year", "options": [], "allowExtract": True}]})
                self.assertTrue(skipped["skipped"])
                self.assertEqual(skipped["decisions"], [])
                for _ in range(2):
                    with self.assertRaises(ValueError):
                        await review(body)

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
            review = make_credit_reviewer("qwen4:35b-a3b", str(server.make_url("/")))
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
            review = make_credit_reviewer("qwen4:35b-a3b", str(server.make_url("/")))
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
            reviewer = make_credit_reviewer("qwen4:35b-a3b", str(server.make_url("/")))
            selected = await reviewer({"album": "Roja", "track": "Song", "rows": [{"index": 0, "title": "Song", "artist": "Minmini"}]})
            self.assertEqual(selected, 0)
            self.assertEqual(received[0]["model"], "qwen4:35b-a3b")
            self.assertIs(received[0]["think"], False)
            self.assertEqual(received[0]["keep_alive"], "5m")
            self.assertEqual(received[0]["format"]["required"], ["index"])

    async def test_openai_compatible_credit_reviewer_all_modes(self):
        from unittest.mock import AsyncMock, patch

        received = []
        responses = [
            {"index": 0},
            {"song0": 0, "song1": None},
            {"spellings": ["Ratchagan"]},
            {"f0": {"choice": 0, "confidence": "high"}},
        ]

        async def chat_completions(request):
            received.append(await request.json())
            return web.json_response({
                "choices": [{
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "content": json.dumps(responses.pop(0)),
                    },
                }],
            })

        app = web.Application()
        app.router.add_post("/v1/chat/completions", chat_completions)
        async with TestServer(app) as server:
            reviewer = make_credit_reviewer("qwen4-35b-a3b-gsq-rco-iq3_s", str(server.make_url("/v1")), search=True)
            selected = await reviewer({"album": "Roja", "track": "Song", "rows": [{"index": 0, "title": "Song", "artist": "Minmini"}]})
            self.assertEqual(selected, 0)

            aligned = await reviewer({
                "mode": "album_alignment",
                "albumTracks": ["A", "B"],
                "rows": [{"index": 0, "title": "A", "artist": "Singer"}],
            })
            self.assertEqual(aligned, [0, None])

            with patch("credit_review.search_titles", new=AsyncMock(return_value=["Ratchagan"])):
                spellings = await reviewer({"mode": "film_spellings", "album": "Ratchakan"})
                self.assertEqual(spellings, ["Ratchagan"])

            with patch("credit_review.search_titles", new=AsyncMock(return_value=[{"page": "Film", "excerpt": "1998 film"}])):
                research = await reviewer({
                    "mode": "field_research",
                    "album": "Film",
                    "fields": [{"field": "year", "options": [1998, 1997]}],
                })
                self.assertEqual(research["decisions"][0]["choice"], 0)

        self.assertEqual(len(received), 4)
        for req in received:
            self.assertEqual(req["model"], "qwen4-35b-a3b-gsq-rco-iq3_s")
            self.assertEqual(req["reasoning_effort"], "none")
            self.assertEqual(req["response_format"]["type"], "json_schema")
            self.assertTrue(req["response_format"]["json_schema"]["strict"])
            self.assertNotIn("think", req)
            self.assertNotIn("keep_alive", req)

    async def test_ingest_authenticated_index_only_review(self):
        calls = []

        async def reviewer(body):
            calls.append(body)
            if body.get("mode") == "field_research":
                return {"available":True,"decisions":[{"choice":0,"confidence":"high"}]}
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
            response = await client.post(path, json=dict(body,mode="field_research"), headers=headers)
            self.assertEqual((await response.json())["decisions"][0]["choice"],0)
            hints = dict(body, mode="film_spellings", album="Kaadal Mannan")
            response = await client.post(path, json=hints, headers=headers)
            self.assertEqual(await response.json(), {"spellings": ["Kaadhal Mannan"]})

class SearchAttributionTests(unittest.TestCase):
    def test_only_observed_titles_are_attributed(self):
        from credit_review import (
            FilmHints,
            clean_wikipedia_title,
            research_query,
            search_query,
            track_query,
        )
        self.assertEqual(track_query({"albumTracks":["Track 12","Kothu Parotta","Orey Kannil"],
                                      "composer":"Vidyasagar"}), "Kothu Parotta Orey Kannil")
        self.assertEqual(track_query({"albumTracks":["01. Theme Music","Track 3","02. Ennavale [PGGB]","URVASI","Urvasi","Mukkala"]}), "Ennavale URVASI Mukkala")
        self.assertEqual(track_query({"albumTracks":["C:/private/file","Unknown"]}), "")
        sample = FilmHints([], ["Ratchagan"], searched=True, modeled=True)
        self.assertEqual((sample.searched, sample.modeled, sample.page_count), (True, True, 1))
        self.assertEqual(FilmHints(["Ratchagan", "Other"], ["RATCHAGAN"]).search_matches, ["Ratchagan"])
        self.assertEqual(search_query("Film !"), "Film Tamil film soundtrack site:en.wikipedia.org")
        self.assertEqual(research_query("Film !"), "Film Tamil film soundtrack")
        self.assertEqual(clean_wikipedia_title("Amaran_(1992_film)"), "Amaran (1992 film)")
        self.assertEqual(clean_wikipedia_title("Mugamoodi_(soundtrack)"), "Mugamoodi (soundtrack)")
        self.assertEqual(clean_wikipedia_title("Roja_(disambiguation)"), "Roja")
        self.assertEqual(
            FilmHints(["Amaran (1992 film)"], ["Amaran (1992 film)"]).search_matches,
            ["Amaran (1992 film)"],
        )

    def test_searxng_settings_disables_captcha_engines_and_preserves_custom_settings(self):
        from addon_installer import SEARXNG_SETTINGS_HEADER, merge_searxng_settings
        custom_existing = (
            "use_default_settings: true\n"
            "server:\n"
            "  secret_key: custom-non-hex-secret-!@#\n"
            "  port: 8080\n"
            "ui:\n"
            "  default_locale: en\n"
            "engines:\n"
            "  - name: bandcamp\n"
            "    disabled: false\n"
            "  - name: wikipedia\n"
            "    timeout: 5.0\n"
        )
        rendered = merge_searxng_settings(custom_existing)
        self.assertTrue(rendered.startswith(SEARXNG_SETTINGS_HEADER))
        import yaml
        cfg = yaml.safe_load(rendered)
        self.assertEqual(cfg["general"]["contact_url"], "https://github.com/matbhuvi-tech/Cadence")
        self.assertEqual(cfg["server"]["secret_key"], "custom-non-hex-secret-!@#")
        self.assertEqual(cfg["server"]["port"], 8080)
        self.assertEqual(cfg["ui"]["default_locale"], "en")
        engines = {row["name"]: row for row in cfg["engines"]}
        self.assertFalse(engines["bandcamp"]["disabled"])
        self.assertEqual(engines["wikipedia"]["display_type"], ["infobox", "list"])
        self.assertEqual(engines["wikipedia"]["timeout"], 5.0)
        for name in ("google cse", "duckduckgo", "startpage"):
            self.assertTrue(engines[name]["disabled"])
        self.assertEqual(merge_searxng_settings(rendered), rendered)

    def test_inline_settings_and_nested_options_survive(self):
        from addon_installer import merge_searxng_settings
        import yaml
        cfg = yaml.safe_load(merge_searxng_settings(
            "server: {secret_key: existing, port: 8899}\nsearch: {formats: [csv]}\n"
            "use_default_settings: {engines: {remove: [custom]}}\n"))
        self.assertEqual(cfg["server"]["secret_key"], "existing")
        self.assertEqual(cfg["search"]["formats"], ["csv", "html", "json"])
        self.assertEqual(cfg["use_default_settings"]["engines"]["remove"], ["custom"])


class MultiDomainSearchTests(unittest.IsolatedAsyncioTestCase):
    async def test_multi_domain_excerpts_and_ttl_cache(self):
        from credit_review import SEARXNG_ALL_ENGINES, reset_search_cache, search_titles
        reset_search_cache()
        calls = 0

        async def search_handler(request):
            nonlocal calls
            calls += 1
            q = request.query.get("q", "")
            self.assertNotIn("site:en.wikipedia.org", q)
            self.assertEqual(request.query.get("engines"), SEARXNG_ALL_ENGINES)
            return web.json_response({
                "results": [
                    {
                        "url": "https://en.wikipedia.org/wiki/Mugamoodi_(soundtrack)",
                        "title": "Mugamoodi (soundtrack)",
                        "content": "Mugamoodi is a 2012 Tamil film soundtrack composed by K.",
                    },
                    {
                        "url": "https://www.jiosaavn.com/album/mugamoodi/xyz",
                        "title": "Mugamoodi Songs",
                        "content": "2012 Tamil soundtrack album with Vaayamoodi Summa Iru Da.",
                    },
                    {
                        "url": "https://untrusted-blog.example.com/mugamoodi",
                        "title": "Spam",
                        "content": "Ignored domain",
                    },
                ]
            })

        app = web.Application()
        app.router.add_get("/search", search_handler)
        async with TestServer(app) as server:
            from unittest.mock import patch
            real_url = str(server.make_url("/search"))
            from aiohttp import ClientSession as RealSession
            orig_get = RealSession.get

            def redirected_get(session_self, url, *args, **kwargs):
                return orig_get(session_self, real_url, *args, **kwargs)

            with patch.object(RealSession, "get", redirected_get):
                first = await search_titles("Mugamoodi", excerpts=True)
                second = await search_titles("Mugamoodi", excerpts=True)
            self.assertEqual(calls, 1)
            self.assertEqual(first, second)
            self.assertEqual([item["domain"] for item in first], ["wikipedia.org", "jiosaavn.com"])
            self.assertEqual(first[0]["page"], "Mugamoodi (soundtrack)")
        reset_search_cache()

    async def test_scraper_captcha_only_cools_down_affected_engine(self):
        import credit_review
        from credit_review import SEARXNG_ALL_ENGINES, SEARXNG_API_ONLY, reset_search_cache, search_titles
        reset_search_cache()
        seen_engines = []

        async def search_handler(request):
            engines = request.query.get("engines")
            seen_engines.append(engines)
            if len(seen_engines) == 1:
                return web.json_response({
                    "results": [],
                    "unresponsive_engines": [["brave", "CAPTCHA"]],
                })
            return web.json_response({
                "results": [
                    {
                        "url": "https://en.wikipedia.org/wiki/Thayin_Manikodi",
                        "title": "Thayin Manikodi",
                        "content": "1998 Tamil film composed by Vidyasagar.",
                    }
                ],
                "unresponsive_engines": [],
            })

        app = web.Application()
        app.router.add_get("/search", search_handler)
        async with TestServer(app) as server:
            from unittest.mock import patch
            real_url = str(server.make_url("/search"))
            from aiohttp import ClientSession as RealSession
            orig_get = RealSession.get

            def redirected_get(session_self, url, *args, **kwargs):
                return orig_get(session_self, real_url, *args, **kwargs)

            with patch.object(RealSession, "get", redirected_get), patch.object(credit_review, "_SEARCH_MIN_INTERVAL", 0.0):
                miss = await search_titles("ObscureTitleOne", excerpts=True)
                self.assertEqual(miss, [])
                self.assertNotIsInstance(miss, credit_review.SearchUnavailable)
                hit = await search_titles("Thayin Manikodi", excerpts=True)
                self.assertEqual(len(hit), 1)
                self.assertEqual(hit[0]["page"], "Thayin Manikodi")
            self.assertEqual(seen_engines[0], SEARXNG_ALL_ENGINES)
            self.assertEqual(set(seen_engines[1].split(",")), set(SEARXNG_ALL_ENGINES.split(",")) - {"brave"})
        reset_search_cache()
