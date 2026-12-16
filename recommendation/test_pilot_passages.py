import unittest
import numpy as np
from pilot_passages import passages, rank, descriptor_scores


class PassageTests(unittest.TestCase):
    def test_boundaries(self):
        v = np.array([0.]*12+[1.]*5+[0.]*10+[1.]*6+[0.]*12)
        db = np.full(len(v),-15)
        self.assertEqual(list(passages(v,db)),[[18,28,1.]])
        db[20:25] = -70
        self.assertEqual(list(passages(v,db)),[])

    def test_multiple_candidates_same_song(self):
        s = np.array([[1,.99,.95,.96,.8]]*5)
        self.assertEqual(rank(s,list('AABBC'),list('12334'))[0],[3,4])

    def test_unreliable_features(self):
        f = dict(timbre=[1,2],onsets=3,bpm=70,confidence=0,key='G',mode='minor',strength=.1)
        g = dict(f,bpm=90,key='C')
        self.assertTrue(np.allclose(descriptor_scores([[f],[g]]),1))

class YearTests(unittest.TestCase):
    def test_year_preference(self):
        from pilot_passages import year_factor
        a = dict(year=1980, release_year=2020)
        self.assertEqual(year_factor(a,dict(year=1995)),1)
        self.assertAlmostEqual(year_factor(a,dict(year=2005)),.9)
        self.assertAlmostEqual(year_factor(a,dict(release_year=2005)),.9)
        self.assertAlmostEqual(year_factor(dict(release_year=1980),dict(release_year=2005)),.9)
        self.assertEqual(year_factor(a,{}),1)
        self.assertAlmostEqual(year_factor(a,dict(year=2030)),.7)
