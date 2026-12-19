import hashlib
import numpy as np
import unittest

from listening_set import MODELS, validate
from listening_pack import mapping, shortlist


class ListeningSetTests(unittest.TestCase):
    def test_alignment_and_corruption(self):
        t = dict(windows=[[1, 5]])
        desc = dict(bpm=90, confidence=1, strength=.8, onsets=1, key="A",
                    mode="minor", timbre=[0]*24)
        f = dict(**t, voice=[.1]*20, track=[desc],
                 passages=[dict(start=6, end=10, instrumental=.9, features=desc)])
        models = {}
        for name, (dim, revision) in MODELS.items():
            vector = [1] + [0]*(dim-1)
            models[name] = dict(track=vector, passages=[vector], revision=revision,
                                preproc="v1", spans=[[1, 5], [6, 10]])
        self.assertEqual(validate(t, f, models), 22)
        m = models["clap-music"]
        for key, bad in [("track", [1]), ("revision", "old"), ("track", [float("nan")]*512),
                         ("passages", []), ("spans", [[1, 5], [7, 10]]), ("track", [0]*512)]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate(t, f, {**models, "clap-music": {**m, key: bad}})

    def test_edition_and_alternate_vocal(self):
        seed = dict(album="Aayitha Ezhuthu (Sony)", title="Hey Goodbye Nanba", group="s")
        reissue = dict(seed, album="Aayitha Ezhuthu", group="r")
        vocal = dict(seed, album="Other", title="Hey Goodbye Nanba (Female)", group="v")
        duplicate = dict(vocal, title="Another spelling")
        self.assertEqual(list(shortlist([reissue, vocal, duplicate], np.array([1, .9, .8]), seed)),
                         [(vocal, .9)])

    def test_mapping_never_promotes_title_alone(self):
        t = dict(title="Song", album="Film", sha="test", source="x.wav", seconds=100)
        c = dict(t, id="id", recording="g")
        def status(*entries):
            return next(mapping([t], entries, "/music"))["status"]
        self.assertEqual(status(), "missing")
        self.assertEqual(status(c), "provisional")
        self.assertEqual(status(c, dict(c, id="2")), "ambiguous")
        self.assertEqual(status(dict(c, seconds=130)), "ambiguous")
        token = "track_" + hashlib.sha256(b"/music/x.wav").hexdigest()
        self.assertEqual(status(dict(c, id=token)), "path_match")

