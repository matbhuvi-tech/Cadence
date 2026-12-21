"""Golden NLU, Tanglish phonetics, resolution ranking, and anti-hallucination tests."""
import json
import unittest

from engine import ROOT
from entity_index import (
    format_edition_badge,
    resolution_rank_key,
    strip_edition_suffix,
    tanglish_similarity,
    unified_phonetic,
)
from intent import extract_action, preview
from llm_intent import INTENT_SCHEMA, build_system_prompt, normalize_llm_intent, verify_llm_grounding


def build_voice_snapshot():
    return {
        "version": 1,
        "library": "voice-test",
        "generation": 1,
        "revision": 7,
        "as_of": "2026-12-21",
        "tracks": [
            {
                "id": "baasha_mp3",
                "recording": "rec_magale",
                "title": "Magale En Magale",
                "album": "Baasha (Original Motion Picture Soundtrack)",
                "film": "Baasha",
                "composer": "Deva",
                "singers": ["S.P. Balasubrahmanyam"],
                "year": 1995,
                "seconds": 308,
                "format": "MP3",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
            {
                "id": "baasha_flac16",
                "recording": "rec_magale",
                "title": "Magale En Magale",
                "album": "Baasha (Original Motion Picture Soundtrack)",
                "film": "Baasha",
                "composer": "Deva",
                "singers": ["S.P. Balasubrahmanyam"],
                "year": 1995,
                "seconds": 308,
                "format": "FLAC",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
            {
                "id": "baasha_flac24",
                "recording": "rec_magale_2496",
                "title": "Magale En Magale",
                "album": "Baasha (Remastered)",
                "film": "Baasha",
                "composer": "Deva",
                "singers": ["S.P. Balasubrahmanyam"],
                "year": 1995,
                "seconds": 308,
                "format": "FLAC",
                "sample_rate": 96000,
                "bit_depth": 24,
            },
            {
                "id": "baasha_dsd",
                "recording": "rec_magale_dsd",
                "title": "Magale En Magale",
                "album": "Baasha (DSD64 Edition)",
                "film": "Baasha",
                "composer": "Deva",
                "singers": ["S.P. Balasubrahmanyam"],
                "year": 1995,
                "seconds": 308,
                "format": "DSD",
                "sample_rate": 2822400,
                "bit_depth": 1,
            },
            {
                "id": "other_magale",
                "recording": "rec_other_magale",
                "title": "Magale En Magale",
                "album": "Other Film OST",
                "film": "Other Film",
                "composer": "Ilaiyaraaja",
                "singers": ["K.S. Chithra"],
                "year": 1988,
                "seconds": 265,
                "format": "FLAC",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
            {
                "id": "thalapathi_raakkamma",
                "recording": "rec_raak",
                "title": "Rakkamma Kaiya Thattu",
                "album": "Thalapathi (Original Motion Picture Soundtrack)",
                "film": "Thalapathi",
                "composer": "Ilaiyaraaja",
                "singers": ["S.P. Balasubrahmanyam", "Swarnalatha"],
                "year": 1991,
                "seconds": 340,
                "format": "FLAC",
                "sample_rate": 48000,
                "bit_depth": 24,
            },
            {
                "id": "mouna_ragam_ta",
                "recording": "rec_mr",
                "title": "மௌன ராகம்",
                "album": "Mouna Ragam",
                "film": "மௌன ராகம்",
                "composer": "Ilaiyaraaja",
                "singers": ["S. Janaki"],
                "year": 1986,
                "seconds": 280,
                "format": "FLAC",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
            {
                "id": "roja_1",
                "recording": "rec_roja1",
                "title": "Roja",
                "album": "Roja OST",
                "film": "Roja",
                "composer": "A.R. Rahman",
                "singers": ["S.P. Balasubrahmanyam"],
                "year": 1992,
                "seconds": 290,
                "format": "FLAC",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
            {
                "id": "roja_2",
                "recording": "rec_roja2",
                "title": "Roja",
                "album": "Kaadhal Roja",
                "film": "Other Classic",
                "composer": "Ilaiyaraaja",
                "singers": ["S. Janaki"],
                "year": 1984,
                "seconds": 250,
                "format": "FLAC",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
            {
                "id": "pp_ta",
                "recording": "rec_pp",
                "title": "பூங்காற்று புதிதானது",
                "album": "Moondram Pirai",
                "film": "மூன்றாம் பிறை",
                "composer": "Ilaiyaraaja",
                "singers": ["K.J. Yesudas"],
                "year": 1982,
                "seconds": 270,
                "format": "FLAC",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
        ],
    }


class VoiceNluTests(unittest.TestCase):
    def test_edition_suffix_and_tanglish_phonetics(self):
        self.assertEqual(strip_edition_suffix("Baasha (Original Motion Picture Soundtrack)"), "Baasha")
        self.assertEqual(strip_edition_suffix("Baasha (DSD64 Edition)"), "Baasha")
        self.assertEqual(strip_edition_suffix("Thalapathi - EP"), "Thalapathi")

        self.assertGreaterEqual(tanglish_similarity("Batha", "Baasha"), 0.80)
        self.assertGreaterEqual(tanglish_similarity("Batha", "பாஷா"), 0.80)
        self.assertGreaterEqual(tanglish_similarity("Telepathy", "Thalapathi"), 0.80)
        self.assertGreaterEqual(tanglish_similarity("Mouna Raagam", "மௌன ராகம்"), 0.90)
        self.assertGreaterEqual(tanglish_similarity("Magale", "Magale En Magale", allow_prefix=True), 0.86)
        # Trailing-only suffix must NOT receive prefix hook bonus
        self.assertLess(tanglish_similarity("புதிதானது", "பூங்காற்று புதிதானது", allow_prefix=True), 0.78)
        self.assertEqual(unified_phonetic("Mouna Ragam"), unified_phonetic("மௌன ராகம்"))

    def test_play_magale_from_batha_resolves_to_dsd_highest_res(self):
        snap = build_voice_snapshot()
        res = preview(snap, {"version": 1, "text": "Play Magale from Batha."})
        self.assertEqual(res["action"], "play_now")
        self.assertEqual(res["parse_kind"], "song_from_film")
        self.assertEqual(res["confidence_tier"], "high")
        self.assertEqual(res["results"][0]["id"], "baasha_dsd")
        self.assertEqual(res["results"][0]["edition_badge"], "DSD64")
        self.assertEqual(len(res["other_editions"]), 3)
        self.assertEqual(
            [e["id"] for e in res["other_editions"]],
            ["baasha_flac24", "baasha_flac16", "baasha_mp3"],
        )
        self.assertFalse(res.get("choose_one"))

    def test_action_verb_extraction(self):
        self.assertEqual(extract_action("Play Magale from Batha.")[0], "play_now")
        self.assertEqual(extract_action("Play Magale from Baasha next")[0], "play_next")
        self.assertEqual(extract_action("Queue songs from Thalapathi")[0], "queue_append")
        self.assertEqual(extract_action("Add Rakkamma to queue")[0], "queue_append")
        self.assertEqual(extract_action("Find songs from Baasha")[0], "find")
        self.assertEqual(extract_action("Show me Roja")[0], "find")

    def test_fuzzy_film_songs_and_cross_film_ambiguity(self):
        snap = build_voice_snapshot()
        # Whisper heard "Telepathy" instead of "Thalapathi"
        res_film = preview(snap, {"version": 1, "text": "Queue songs from Telepathy"})
        self.assertEqual(res_film["action"], "queue_append")
        self.assertEqual(res_film["parse_kind"], "songs_from_film")
        self.assertEqual([r["id"] for r in res_film["results"]], ["thalapathi_raakkamma"])

        # Same song title in two genuinely different films -> medium confidence disambiguation
        res_ambig = preview(snap, {"version": 1, "text": "Play Roja"})
        self.assertEqual(res_ambig["confidence_tier"], "medium")
        self.assertTrue(res_ambig["choose_one"])
        self.assertEqual(len(res_ambig["results"]), 2)

    def test_resolution_rank_key_and_badges(self):
        dsd = {"id": "1", "format": "DSD", "sample_rate": 2822400, "bit_depth": 1}
        f24 = {"id": "2", "format": "FLAC", "sample_rate": 96000, "bit_depth": 24}
        f16 = {"id": "3", "format": "FLAC", "sample_rate": 44100, "bit_depth": 16}
        mp3 = {"id": "4", "format": "MP3", "sample_rate": 44100, "bit_depth": 16}
        self.assertGreater(resolution_rank_key(dsd), resolution_rank_key(f24))
        self.assertGreater(resolution_rank_key(f24), resolution_rank_key(f16))
        self.assertGreater(resolution_rank_key(f16), resolution_rank_key(mp3))
        self.assertEqual(format_edition_badge(dsd), "DSD64")
        self.assertEqual(format_edition_badge(f24), "24-bit / 96 kHz FLAC")

    def test_llm_grounding_strips_hallucinated_credits(self):
        snap = build_voice_snapshot()
        hallucinated = {
            "action": "play_now",
            "mode": "search",
            "title": None,
            "film": None,
            "composer": "Ilaiyaraaja",
            "singers": ["K.S. Chithra"],
            "use_current_seed": False,
        }
        cleaned = verify_llm_grounding(hallucinated, "Play Magale from Batha.", snapshot=snap)
        self.assertIsNone(cleaned["composer"])
        self.assertEqual(cleaned["singers"], [])
        with self.assertRaises(ValueError):
            normalize_llm_intent(
                hallucinated,
                raw_text="Play Magale from Batha.",
                snapshot=snap,
            )

        # Explicitly named artists ARE preserved
        valid_mix = {
            "action": "play_now",
            "mode": "mix",
            "composer": "Ilaiyaraaja",
            "singers": ["Chitra", "A.R. Rahman"],
            "seconds": 3600,
            "use_current_seed": False,
        }
        norm = normalize_llm_intent(
            valid_mix,
            raw_text="Play an hour of Ilaiyaraaja and Chitra songs",
            snapshot=snap,
        )
        self.assertEqual(norm["composer"], "Ilaiyaraaja")
        self.assertEqual(norm["singers"], ["K.S. Chithra"])
        self.assertEqual(norm["action"], "play_now")

        # Cross-role grounded credit recovery (e.g. 'SPB' placed in composer -> singers)
        misplaced = {
            "mode": "mix",
            "composer": "S.P.Balasubramaniam",
            "singers": [],
            "years": [1980, 1989],
            "seconds": 2700,
            "use_current_seed": False,
        }
        recovered = normalize_llm_intent(
            misplaced,
            raw_text="Build a 45 minute playlist of happy SPB songs from the 80s",
            snapshot=snap,
        )
        self.assertNotIn("composer", recovered)
        self.assertEqual(recovered["singers"], ["S.P. Balasubrahmanyam"])

    def test_out_of_catalogue_returns_low_confidence(self):
        snap = build_voice_snapshot()
        res = preview(snap, {"version": 1, "text": "Play Shape of You from Divide"})
        self.assertEqual(res["confidence_tier"], "low")
        self.assertEqual(res["resolution_mode"], "empty")
        self.assertEqual(res["results"], [])

    def test_latest_songs_by_sai_abhyankar_clusters_spelling_matches_both_roles_and_browses(self):
        snap = build_voice_snapshot()
        snap["tracks"].extend([
            {
                "id": "karuppu_1",
                "recording": "rec_karuppu_1",
                "title": "God Mode",
                "album": "Karuppu",
                "film": "Karuppu",
                "composer": "Sai Abhyankar",
                "singers": ["Sai Abhyankar", "Santhosh Narayanan"],
                "year": 2026,
                "seconds": 215,
                "format": "FLAC",
                "sample_rate": 48000,
                "bit_depth": 24,
            },
            {
                "id": "aasa_kooda",
                "recording": "rec_aasa",
                "title": "Aasa Kooda",
                "album": "Aasa Kooda - Single",
                "film": None,
                "composer": "Other Composer",
                "singers": ["Sai Abhyankkar"],
                "year": 2024,
                "seconds": 210,
                "format": "FLAC",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
            {
                "id": "katchi_sera",
                "recording": "rec_katchi",
                "title": "Katchi Sera",
                "album": "Katchi Sera - Single",
                "film": None,
                "composer": "Sai Abhyankkar",
                "singers": ["Sai Abhyankkar"],
                "year": 2024,
                "seconds": 182,
                "format": "FLAC",
                "sample_rate": 44100,
                "bit_depth": 16,
            },
        ])
        res = preview(snap, {"version": 1, "text": "latest songs by Sai Abhyankar"})
        self.assertEqual(res["interpretation"].get("sort"), "latest")
        self.assertEqual(res["resolution_mode"], "browse_results")
        ids = [r["id"] for r in res["results"]]
        self.assertEqual(ids[0], "karuppu_1")
        self.assertCountEqual(ids, ["karuppu_1", "aasa_kooda", "katchi_sera"])
        self.assertIn("Latest (2026)", res["results"][0]["reasons"])

        # Exact single song still resolves to direct_track
        single = preview(snap, {"version": 1, "text": "Play Magale from Batha."})
        self.assertEqual(single["resolution_mode"], "direct_track")

        # Single-album soundtrack play resolves to direct_album
        album = preview(snap, {"version": 1, "text": "Play songs from Thalapathi"})
        self.assertEqual(album["resolution_mode"], "direct_album")

        # Explicit duration mix resolves to curated_session
        mix = preview(snap, {"version": 1, "text": "Ilaiyaraaja mix 10 minutes"})
        self.assertEqual(mix["resolution_mode"], "curated_session")

    def test_prompt_and_schema_hardening(self):
        snap = build_voice_snapshot()
        prompt = build_system_prompt(snap)
        self.assertIn("NOT a music trivia engine", prompt)
        self.assertIn("Play Magale from Batha.", prompt)
        self.assertNotIn("singers", INTENT_SCHEMA["required"])
        self.assertIn("action", INTENT_SCHEMA["properties"])


if __name__ == "__main__":
    unittest.main()
