import copy
import json
import unittest

import engine


class FixtureTests(unittest.TestCase):
    def setUp(self):
        self.data = json.loads((engine.ROOT / "fixture.json").read_text("utf8"))
        engine.validate(self.data)

    def query(self, **filters):
        return engine.handle(self.data, dict(version=1, **filters))

    def ids(self, **filters):
        return [row["id"] for row in self.query(**filters)["results"]]

    def test_exit_case(self):
        result = self.query(text="eighties duet")
        self.assertEqual([r["id"] for r in result["results"]], ["a"])
        self.assertEqual(result["results"][0]["album"], "Hits 2005")
        self.assertIn("Film 1984", result["results"][0]["reasons"])
        self.assertIn("d", self.ids(years=[1980, 1989]))
        self.assertEqual(self.ids(text="1980s duets", exclude=["b"]), [])

    def test_aliases_and_roles(self):
        self.assertEqual(self.ids(composer="இளையராஜா", singers=["SPB", "Janaki"]), ["a"])
        self.assertEqual(self.ids(text="மழை"), ["a"])
        self.assertEqual(self.ids(singers=["K.S. Chithra"]), ["f"])
        with self.assertRaises(ValueError):
            self.ids(composer="Janaki")

    def test_review_and_raw_preservation(self):
        before = copy.deepcopy(self.data)
        report = engine.handle(self.data)
        self.assertEqual(report["review"], {"e": ["J.?"]})
        self.assertEqual(report["decades"]["1980s"]["singers"], 3)
        self.assertEqual(report["decades"]["2000s"]["year"], 1)
        self.assertEqual(self.data, before)

    def test_similarity(self):
        ids = self.ids(mode="similar", seed="a")
        self.assertEqual(ids[0], "e")
        self.assertFalse({"a", "b", "g"}.intersection(ids))

    def test_rediscovery(self):
        self.assertEqual(self.ids(mode="rediscover"), ["g", "a", "f", "h", "c"])

    def test_mix(self):
        result = self.query(mode="mix", seconds=420)
        self.assertEqual(result["known_seconds"], 420)
        self.assertEqual(self.ids(mode="mix", seconds=170), [])

    def test_invalid_requests(self):
        for fields in [dict(mode="similar"), dict(mode="mix", seconds=-1),
                       dict(seed="missing"), dict(years=[1990, 1980]), dict(mood="sad")]:
            with self.assertRaises(ValueError):
                self.query(**fields)

    def test_duplicate_identity(self):
        self.data["tracks"].append(self.data["tracks"][0])
        with self.assertRaises(ValueError):
            engine.validate(self.data)
