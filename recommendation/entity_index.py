"""In-memory closed-catalogue entity linker, Tanglish phonetic matcher, and resolution ranker.

Zero disk I/O during voice capture or query resolution: operates strictly on the
already-loaded snapshot dictionary and caches per snapshot fingerprint.
"""
from collections import OrderedDict, defaultdict
from difflib import SequenceMatcher
import re
import unicodedata

from engine import key

_EDITION_PAREN_RE = re.compile(
    r"\s*[\(\[](?:"
    r"[^)\]]*(?:soundtrack|ost|motion picture|original|remaster|edition|version|"
    r"deluxe|anniversary|mono|stereo|dsd|flac|hi-?res|24-?bit|16-?bit|mp3|wav|alac|"
    r"bonus|extended|single|ep|live|acoustic|reissue|special|vinyl|cd|rip|sacd|master)"
    r"[^)\]]*)[\)\]]",
    flags=re.IGNORECASE,
)
_GENERIC_PAREN_RE = re.compile(r"\s*\([^)]*\)")
_TRAILING_EDITION_RE = re.compile(
    r"\s*[-–—]\s*(?:ep|single|ost|soundtrack|remaster(?:ed)?|dsd\d*|flac|hi-?res|deluxe.*|edition.*)$",
    flags=re.IGNORECASE,
)
_TOKEN_RE = re.compile(r"[0-9a-z\u0b80-\u0bff]+", flags=re.IGNORECASE)

_TAMIL_VOWELS = {
    "அ": "a", "ஆ": "a", "இ": "i", "ஈ": "i",
    "உ": "u", "ஊ": "u", "எ": "e", "ஏ": "e",
    "ஐ": "ai", "ஒ": "o", "ஓ": "o", "ஔ": "av",
}
_TAMIL_VOWEL_SIGNS = {
    "\u0bbe": "a",   # ா
    "\u0bbf": "i",   # ி
    "\u0bc0": "i",   # ீ
    "\u0bc1": "u",   # ு
    "\u0bc2": "u",   # ூ
    "\u0bc6": "e",   # ெ
    "\u0bc7": "e",   # ே
    "\u0bc8": "ai",  # ை
    "\u0bca": "o",   # ொ
    "\u0bcb": "o",   # ோ
    "\u0bcc": "av",  # ௌ
}
_TAMIL_CONSONANTS = {
    "க": "k", "ங": "n", "ச": "s", "ஞ": "n",
    "ட": "t", "ண": "n", "த": "t", "ந": "n",
    "ப": "p", "ம": "m", "ய": "y", "ர": "r",
    "ல": "l", "வ": "v", "ழ": "l", "ள": "l",
    "ற": "r", "ன": "n",
    # Grantha consonants
    "ஜ": "j", "ஷ": "s", "ஸ": "s", "ஹ": "h", "ஶ": "s",
}
_TAMIL_PULLI = "\u0bcd"
_TAMIL_AYTHAM = "ஃ"

_WHISPER_CONFUSION_PAIRS = frozenset({
    frozenset(("s", "t")),
    frozenset(("s", "c")),
    frozenset(("s", "j")),
    frozenset(("t", "d")),
    frozenset(("l", "r")),
    frozenset(("k", "g")),
    frozenset(("p", "b")),
    frozenset(("v", "b")),
    frozenset(("m", "n")),
    frozenset(("f", "p")),
    frozenset(("f", "v")),
})
_VOWELS = frozenset("aeiou")

_DSD_FORMATS = ("DSD", "DSF", "DFF")
_LOSSLESS_FORMATS = frozenset({"FLAC", "WAV", "AIFF", "AIF", "ALAC", "APE", "WV", "PCM"})


def has_tamil(value):
    return any("\u0b80" <= ch <= "\u0bff" for ch in (value or ""))


def strip_edition_suffix(value):
    """Strip soundtrack/remaster/format edition suffixes while preserving base title/film."""
    if not value:
        return ""
    text = unicodedata.normalize("NFC", value).strip()
    cleaned = _EDITION_PAREN_RE.sub("", text)
    if cleaned == text:
        cleaned = _GENERIC_PAREN_RE.sub("", text)
    cleaned = _TRAILING_EDITION_RE.sub("", cleaned)
    cleaned = " ".join(cleaned.split())
    return cleaned or text


def norm_tokens(value):
    if not value:
        return []
    folded = unicodedata.normalize("NFC", value).casefold().replace("’", "'")
    return _TOKEN_RE.findall(folded)


def _transliterate_tamil(text):
    """Convert Tamil Unicode script into a compact phonetic Latin skeleton."""
    out = []
    n = len(text)
    i = 0
    while i < n:
        ch = text[i]
        # ஸ்ரீ -> sri
        if text.startswith("ஸ்ரீ", i):
            out.append("sri")
            i += 4
            continue
        # க்ஷ -> ks
        if text.startswith("க்ஷ", i):
            out.append("ks")
            i += 3
            if i < n and text[i] in _TAMIL_VOWEL_SIGNS:
                out.append(_TAMIL_VOWEL_SIGNS[text[i]])
                i += 1
            elif i < n and text[i] == _TAMIL_PULLI:
                i += 1
            else:
                out.append("a")
            continue
        if ch in _TAMIL_VOWELS:
            out.append(_TAMIL_VOWELS[ch])
            i += 1
            continue
        if ch == _TAMIL_AYTHAM:
            i += 1
            continue
        if ch in _TAMIL_CONSONANTS:
            cons = _TAMIL_CONSONANTS[ch]
            if i + 1 < n and text[i + 1] == _TAMIL_PULLI:
                out.append(cons)
                i += 2
            elif i + 1 < n and text[i + 1] in _TAMIL_VOWEL_SIGNS:
                out.append(cons)
                out.append(_TAMIL_VOWEL_SIGNS[text[i + 1]])
                i += 2
            else:
                out.append(cons)
                out.append("a")
                i += 1
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def unified_phonetic(value):
    """Fold Tamil Unicode and Romanized Tanglish into a shared phonetic string."""
    if not value:
        return ""
    text = unicodedata.normalize("NFC", value).casefold()
    if has_tamil(text):
        text = _transliterate_tamil(text)
    text = re.sub(r"[^0-9a-z]+", "", text)
    if not text:
        return ""
    # Fold diphthongs and South-Indian English/Tamil ASR variants
    text = (
        text.replace("au", "av")
        .replace("ou", "av")
        .replace("ow", "av")
        .replace("ei", "ai")
        .replace("ph", "f")
        .replace("zh", "l")
        .replace("sh", "s")
        .replace("ch", "s")
        .replace("th", "t")
        .replace("dh", "t")
        .replace("bh", "b")
        .replace("gh", "g")
        .replace("kh", "k")
        .replace("w", "v")
        .replace("z", "s")
        .replace("q", "k")
        .replace("aa", "a")
        .replace("ee", "i")
        .replace("oo", "u")
        .replace("uu", "u")
        .replace("ii", "i")
        .replace("y", "i")
    )
    # Collapse Tamil intervocalic voicing / stop variants gently: p~b, k~g, t~d
    text = re.sub(r"h", "", text)
    text = text.replace("b", "p").replace("g", "k").replace("d", "t")
    text = re.sub(r"(.)\1+", r"\1", text)
    return text


def _weighted_edit_similarity(a, b):
    """Normalized edit similarity with reduced penalty for common Whisper Tanglish swaps."""
    if a == b:
        return 1.0
    if not a or not b:
        return 0.0
    la, lb = len(a), len(b)
    if abs(la - lb) > max(3, int(max(la, lb) * 0.6)):
        return 0.0
    prev = [float(j) for j in range(lb + 1)]
    for i in range(1, la + 1):
        ca = a[i - 1]
        cur = [float(i)] + [0.0] * lb
        for j in range(1, lb + 1):
            cb = b[j - 1]
            if ca == cb:
                sub_cost = 0.0
            elif frozenset((ca, cb)) in _WHISPER_CONFUSION_PAIRS:
                sub_cost = 0.35
            elif ca in _VOWELS and cb in _VOWELS:
                sub_cost = 0.45
            else:
                sub_cost = 1.0
            cur[j] = min(
                prev[j] + 1.0,
                cur[j - 1] + 1.0,
                prev[j - 1] + sub_cost,
            )
        prev = cur
    return max(0.0, 1.0 - (prev[lb] / float(max(la, lb))))


def _char_ngrams(text, n=3):
    if not text:
        return frozenset()
    if len(text) < n:
        return frozenset((text,))
    return frozenset(text[i:i + n] for i in range(len(text) - n + 1))


def tanglish_similarity(query_str, target_str, *, allow_prefix=False):
    """Compute a [0.0, 1.0] bilingual Tamil/Tanglish similarity score.

    When allow_prefix=True, matching the leading token(s) of a multi-word song title
    (e.g. "Magale" -> "Magale En Magale") receives a hook/prefix bonus, while a
    trailing-only suffix match (e.g. "புதிதானது" -> "பூங்காற்று புதிதானது") does NOT.
    """
    if not query_str or not target_str:
        return 0.0
    q_clean = strip_edition_suffix(query_str)
    t_clean = strip_edition_suffix(target_str)
    q_key = key(query_str)
    t_key = key(target_str)
    q_base_key = key(q_clean)
    t_base_key = key(t_clean)
    if q_key == t_key or (q_base_key and q_base_key == t_base_key):
        return 1.0

    # Pure phonetic equality across scripts (e.g. மௌன ராகம் <-> Mouna Raagam)
    p_q = unified_phonetic(q_clean)
    p_t = unified_phonetic(t_clean)
    if p_q and p_t and p_q == p_t:
        return 0.96

    # Check exact/phonetic prefix (leading hook tokens only)
    prefix_score = 0.0
    if allow_prefix:
        q_toks = norm_tokens(q_clean)
        t_toks = norm_tokens(t_clean)
        if q_toks and t_toks and len(q_toks) < len(t_toks):
            q_joined_len = sum(len(x) for x in q_toks)
            if q_joined_len >= 4:
                lead_toks = t_toks[:len(q_toks)]
                lead_key = "".join(key(x) for x in lead_toks)
                q_tok_key = "".join(key(x) for x in q_toks)
                if lead_key == q_tok_key:
                    prefix_score = 0.88
                else:
                    p_lead = unified_phonetic(" ".join(lead_toks))
                    if p_q and p_lead:
                        lead_sim = _weighted_edit_similarity(p_q, p_lead)
                        if lead_sim >= 0.82:
                            prefix_score = min(0.86, 0.80 + (lead_sim - 0.82) * 0.35)

    # Surface similarity (for same-script queries)
    surf_ratio = 0.0
    if has_tamil(q_base_key) == has_tamil(t_base_key):
        surf_ratio = SequenceMatcher(None, q_base_key, t_base_key).ratio()
        ng_q = _char_ngrams(q_base_key, 3)
        ng_t = _char_ngrams(t_base_key, 3)
        if ng_q and ng_t:
            jaccard = len(ng_q & ng_t) / float(len(ng_q | ng_t))
            surf_ratio = max(surf_ratio, 0.5 * surf_ratio + 0.5 * jaccard)

    # Unified cross-lingual Tanglish phonetic similarity
    phon_ratio = 0.0
    if p_q and p_t:
        soft = _weighted_edit_similarity(p_q, p_t)
        raw = SequenceMatcher(None, p_q, p_t).ratio()
        ng_pq = _char_ngrams(p_q, 3)
        ng_pt = _char_ngrams(p_t, 3)
        jaccard_p = (len(ng_pq & ng_pt) / float(len(ng_pq | ng_pt))) if (ng_pq and ng_pt) else 0.0
        phon_ratio = max(raw, soft * 0.94, 0.65 * soft + 0.35 * jaccard_p)

    # Slightly penalize cross-script or fuzzy hits below exact equality
    best = max(surf_ratio, phon_ratio, prefix_score)
    if best >= 0.98:
        return 0.97
    return round(best, 4)


def resolution_rank_key(track):
    """Deterministic audiophile quality key: higher tuple == higher resolution."""
    fmt = (track.get("format") or "").upper()
    is_dsd = int(any(tag in fmt for tag in _DSD_FORMATS))
    bit_depth = track.get("bit_depth")
    sample_rate = track.get("sample_rate")
    is_lossless = int(
        bool(is_dsd)
        or fmt in _LOSSLESS_FORMATS
        or (not fmt and isinstance(bit_depth, int) and bit_depth >= 16)
    )
    if is_dsd:
        bandwidth = int(sample_rate or 2822400)
    elif isinstance(sample_rate, int) or isinstance(bit_depth, int):
        bandwidth = int(sample_rate or 44100) * int(bit_depth or 16)
    else:
        bandwidth = 0
    is_favorite = int(bool(track.get("favorite") is True))
    play_count = int(track.get("play_count") or 0)
    return (is_dsd, is_lossless, bandwidth, is_favorite, play_count)


def sort_tracks_by_resolution(tracks):
    """Sort candidate editions highest resolution first, then deterministically by track id."""
    return sorted(
        tracks,
        key=lambda t: (
            -resolution_rank_key(t)[0],
            -resolution_rank_key(t)[1],
            -resolution_rank_key(t)[2],
            -resolution_rank_key(t)[3],
            -resolution_rank_key(t)[4],
            t.get("id", ""),
        ),
    )


def format_edition_badge(track):
    """Compact human-readable resolution/format label for disambiguation cards."""
    fmt = (track.get("format") or "").upper()
    rate = track.get("sample_rate")
    bits = track.get("bit_depth")
    if any(tag in fmt for tag in _DSD_FORMATS):
        if isinstance(rate, int) and rate > 0:
            mult = round(rate / 44100)
            if mult in (64, 128, 256, 512, 1024):
                return f"DSD{mult}"
        return "DSD"
    if isinstance(bits, int) and bits > 0 and isinstance(rate, int) and rate > 0:
        khz = f"{rate / 1000:g}"
        label = f"{bits}-bit / {khz} kHz"
        return f"{label} {fmt}" if fmt else label
    return fmt or ""


def recording_cluster_key(track):
    """Group multi-edition duplicates (e.g. FLAC + DSD of the same song in the same film/album)
    while keeping genuinely different albums/films separate.
    """
    base_title = key(strip_edition_suffix(track.get("title") or ""))
    base_film = key(strip_edition_suffix(track.get("film") or ""))
    base_album = key(strip_edition_suffix(track.get("album") or ""))
    return (base_title, base_film, base_album)


class _IndexedTrack:
    __slots__ = (
        "track",
        "title",
        "title_base",
        "title_key",
        "title_phon",
        "film",
        "film_base",
        "film_key",
        "film_phon",
        "album",
        "album_base",
        "album_key",
        "album_phon",
        "cluster_key",
        "ngrams_title",
        "ngrams_film",
        "ngrams_album",
    )

    def __init__(self, track):
        self.track = track
        self.title = track.get("title") or ""
        self.title_base = strip_edition_suffix(self.title)
        self.title_key = key(self.title_base)
        self.title_phon = unified_phonetic(self.title_base)
        self.film = track.get("film") or ""
        self.film_base = strip_edition_suffix(self.film)
        self.film_key = key(self.film_base)
        self.film_phon = unified_phonetic(self.film_base)
        self.album = track.get("album") or ""
        self.album_base = strip_edition_suffix(self.album)
        self.album_key = key(self.album_base)
        self.album_phon = unified_phonetic(self.album_base)
        self.cluster_key = (self.title_key, self.film_key, self.album_key)
        self.ngrams_title = _char_ngrams(self.title_phon or self.title_key, 3)
        self.ngrams_film = _char_ngrams(self.film_phon or self.film_key, 3)
        self.ngrams_album = _char_ngrams(self.album_phon or self.album_key, 3)


def _format_edition_entry(track, score=None, reasons=None):
    entry = {
        "id": track["id"],
        "title": track["title"],
        "album": track.get("album"),
        "film": track.get("film"),
        "seconds": track.get("seconds"),
        "format": track.get("format"),
        "sample_rate": track.get("sample_rate"),
        "bit_depth": track.get("bit_depth"),
        "edition_badge": format_edition_badge(track),
    }
    if score is not None:
        entry["score"] = round(float(score), 4)
    if reasons is not None:
        entry["reasons"] = list(reasons)
    return entry


class CatalogueEntityIndex:
    """In-memory trigram + phonetic index over a catalogue snapshot."""

    def __init__(self, snapshot):
        raw_tracks = snapshot.get("tracks") or []
        self.entries = [_IndexedTrack(t) for t in raw_tracks]
        self._title_trigrams = defaultdict(list)
        self._film_names = {}   # base_key -> canonical film string
        self._album_names = {}  # base_key -> canonical album string
        self._film_trigrams = defaultdict(set)

        for idx, entry in enumerate(self.entries):
            for gram in entry.ngrams_title:
                self._title_trigrams[gram].append(idx)
            if entry.film_key:
                self._film_names.setdefault(entry.film_key, entry.film)
                for gram in entry.ngrams_film:
                    self._film_trigrams[gram].add(("film", entry.film_key))
            if entry.album_key:
                self._album_names.setdefault(entry.album_key, entry.album)
                for gram in entry.ngrams_album:
                    self._film_trigrams[gram].add(("album", entry.album_key))

    def _candidate_indices_for_text(self, text, gram_table, max_scan_fallback=2500):
        phon = unified_phonetic(strip_edition_suffix(text))
        grams = _char_ngrams(phon or key(strip_edition_suffix(text)), 3)
        hits = set()
        for g in grams:
            hits.update(gram_table.get(g, ()))
        if not hits and len(self.entries) <= max_scan_fallback:
            return range(len(self.entries))
        return hits

    def _cluster_scored_tracks(self, scored_items):
        """Group (score, track, reasons) by recording_cluster_key and pick highest-res winner."""
        grouped = {}
        for score, track, reasons in scored_items:
            ckey = recording_cluster_key(track)
            if ckey not in grouped:
                grouped[ckey] = {"best_score": score, "best_reasons": reasons, "tracks": [track]}
            else:
                if score > grouped[ckey]["best_score"]:
                    grouped[ckey]["best_score"] = score
                    grouped[ckey]["best_reasons"] = reasons
                grouped[ckey]["tracks"].append(track)

        clusters = []
        for ckey, info in grouped.items():
            ordered_editions = sort_tracks_by_resolution(info["tracks"])
            winner = ordered_editions[0]
            others = ordered_editions[1:]
            clusters.append({
                "cluster_key": ckey,
                "score": round(float(info["best_score"]), 4),
                "winner": winner,
                "other_editions": others,
                "reasons": list(info["best_reasons"]),
            })
        clusters.sort(
            key=lambda c: (
                -c["score"],
                -resolution_rank_key(c["winner"])[0],
                -resolution_rank_key(c["winner"])[1],
                -resolution_rank_key(c["winner"])[2],
                c["winner"]["id"],
            )
        )
        return clusters

    def match_song_from_film(self, title_span, film_span):
        """Jointly match (title_span, film_span) across all tracks in RAM."""
        if not title_span or not film_span:
            return {"clusters": [], "confidence_tier": "low", "confidence_score": 0.0}

        # Filter candidates via film/album or title trigrams; fall back to full scan for small catalogs
        if len(self.entries) <= 2500:
            candidate_indices = range(len(self.entries))
        else:
            cand_set = set(self._candidate_indices_for_text(title_span, self._title_trigrams))
            if not cand_set:
                cand_set = set(range(len(self.entries)))
            candidate_indices = cand_set

        scored = []
        for idx in candidate_indices:
            entry = self.entries[idx]
            t_sim = tanglish_similarity(title_span, entry.title, allow_prefix=True)
            if t_sim < 0.58:
                continue
            f_sim = tanglish_similarity(film_span, entry.film) if entry.film else 0.0
            a_sim = tanglish_similarity(film_span, entry.album) if entry.album else 0.0
            fa_sim = max(f_sim, a_sim)
            if fa_sim < 0.58:
                continue
            joint = 0.62 * t_sim + 0.38 * fa_sim
            # Small bonus when both title and film are strong matches
            if t_sim >= 0.85 and fa_sim >= 0.75:
                joint = min(1.0, joint + 0.04)
            joint = round(joint, 4)
            if joint < 0.74:
                continue
            fa_label = entry.film if f_sim >= a_sim and entry.film else entry.album
            fa_kind = "Film" if f_sim >= a_sim and entry.film else "Album"
            reasons = [
                f"title: {entry.title} ({t_sim:.2f})"
                if t_sim < 1.0 else f"title: {entry.title}",
                f"{fa_kind} match: {fa_label} ({fa_sim:.2f})"
                if fa_sim < 1.0 else f"{fa_kind.lower()}: {fa_label}",
            ]
            badge = format_edition_badge(entry.track)
            if badge:
                reasons.append(badge)
            scored.append((joint, entry.track, reasons))

        clusters = self._cluster_scored_tracks(scored)
        if not clusters:
            return {"clusters": [], "confidence_tier": "low", "confidence_score": 0.0}

        top = clusters[0]["score"]
        margin = (top - clusters[1]["score"]) if len(clusters) > 1 else 1.0
        if top >= 0.82 and margin >= 0.10:
            tier = "high"
        elif top >= 0.74:
            tier = "medium"
        else:
            tier = "low"
        return {
            "clusters": clusters[:5],
            "confidence_tier": tier,
            "confidence_score": round(top, 4),
        }

    def match_film(self, film_span):
        """Match a spoken film/album name against canonical library film & album names."""
        if not film_span:
            return {
                "canonical_value": None,
                "matched_field": None,
                "score": 0.0,
                "confidence_tier": "low",
                "alternatives": [],
            }
        # Evaluate all distinct film & album names (typically far smaller than track count)
        scored = []
        seen = set()
        for field_name, table in (("film", self._film_names), ("album", self._album_names)):
            for bkey, canonical in table.items():
                sim = tanglish_similarity(film_span, canonical)
                if sim >= 0.62:
                    dedupe = (field_name, key(canonical))
                    if dedupe not in seen:
                        seen.add(dedupe)
                        scored.append((sim, field_name, canonical))
        scored.sort(key=lambda x: (-x[0], 0 if x[1] == "film" else 1, x[2]))
        if not scored:
            return {
                "canonical_value": None,
                "matched_field": None,
                "score": 0.0,
                "confidence_tier": "low",
                "alternatives": [],
            }
        best_sim, best_field, best_name = scored[0]
        second_sim = next(
            (s for s, _, name in scored[1:] if key(strip_edition_suffix(name)) != key(strip_edition_suffix(best_name))),
            0.0,
        )
        margin = best_sim - second_sim
        if best_sim >= 0.84 and margin >= 0.08:
            tier = "high"
        elif best_sim >= 0.76:
            tier = "medium"
        else:
            tier = "low"
        alts = list(dict.fromkeys(f"film {name}" for _, _, name in scored[:5]))
        return {
            "canonical_value": best_name if best_sim >= 0.76 else None,
            "matched_field": best_field if best_sim >= 0.76 else None,
            "score": round(best_sim, 4),
            "confidence_tier": tier,
            "alternatives": alts,
        }

    def match_title(self, title_span):
        """Match a bare song title (exact, phonetic Tanglish, or leading prefix)."""
        if not title_span:
            return {"clusters": [], "confidence_tier": "low", "confidence_score": 0.0}
        if len(self.entries) <= 2500:
            candidate_indices = range(len(self.entries))
        else:
            candidate_indices = self._candidate_indices_for_text(title_span, self._title_trigrams)

        scored = []
        for idx in candidate_indices:
            entry = self.entries[idx]
            sim = tanglish_similarity(title_span, entry.title, allow_prefix=True)
            if sim < 0.78:
                continue
            reasons = [
                f"title: {entry.title}" if sim >= 0.99 else f"title: {entry.title} ({sim:.2f})"
            ]
            if entry.film:
                reasons.append(entry.film)
            elif entry.album:
                reasons.append(entry.album)
            badge = format_edition_badge(entry.track)
            if badge:
                reasons.append(badge)
            scored.append((sim, entry.track, reasons))

        clusters = self._cluster_scored_tracks(scored)
        if not clusters:
            return {"clusters": [], "confidence_tier": "low", "confidence_score": 0.0}

        top = clusters[0]["score"]
        margin = (top - clusters[1]["score"]) if len(clusters) > 1 else 1.0
        if top >= 0.86 and margin >= 0.10:
            tier = "high"
        elif top >= 0.78:
            tier = "medium"
        else:
            tier = "low"
        return {
            "clusters": clusters[:5],
            "confidence_tier": tier,
            "confidence_score": round(top, 4),
        }

    def suggest_alternatives(self, title_span=None, film_span=None, limit=5):
        """Return up to `limit` closest catalogue title/film suggestions."""
        candidates = []
        if title_span:
            title_scores = []
            seen_titles = set()
            for entry in self.entries:
                tkey = key(entry.title)
                if not tkey or tkey in seen_titles:
                    continue
                seen_titles.add(tkey)
                sim = tanglish_similarity(title_span, entry.title, allow_prefix=True)
                # Also allow substring containment for suggestions (e.g. clipped suffix)
                q_k = key(title_span)
                if len(q_k) >= 4 and q_k in tkey and q_k != tkey:
                    sim = max(sim, 0.72)
                if film_span and entry.film:
                    sim += 0.12 * tanglish_similarity(film_span, entry.film)
                if sim >= 0.56:
                    title_scores.append((sim, entry.title))
            title_scores.sort(key=lambda x: (-x[0], x[1]))
            candidates.extend(name for _, name in title_scores[:limit])
        if film_span:
            film_match = self.match_film(film_span)
            candidates.extend(film_match.get("alternatives", []))
        return list(dict.fromkeys(candidates))[:limit]


_INDEX_CACHE = OrderedDict()
_INDEX_CACHE_MAX = 4


def _snapshot_fingerprint(snapshot):
    tracks = snapshot.get("tracks") or []
    first_id = tracks[0].get("id") if tracks else ""
    last_id = tracks[-1].get("id") if tracks else ""
    # Include titles hash of first/last few tracks to avoid stale cache in tests mutating in place
    tail_sig = tuple((t.get("id"), t.get("title"), t.get("film"), t.get("album"), t.get("format"))
                     for t in (tracks[:3] + tracks[-3:]) if isinstance(t, dict))
    return (snapshot.get("library"), snapshot.get("revision"), len(tracks), first_id, last_id, tail_sig)


def get_entity_index(snapshot):
    """Retrieve or build a cached CatalogueEntityIndex for the active snapshot."""
    fp = _snapshot_fingerprint(snapshot)
    cached = _INDEX_CACHE.get(fp)
    if cached is not None:
        _INDEX_CACHE.move_to_end(fp)
        return cached
    index = CatalogueEntityIndex(snapshot)
    _INDEX_CACHE[fp] = index
    while len(_INDEX_CACHE) > _INDEX_CACHE_MAX:
        _INDEX_CACHE.popitem(last=False)
    return index
