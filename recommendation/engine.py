"""Offline v1 fixture handlers. Only the CLI opens a local database."""
import argparse
import json
import re
import sqlite3
import sys
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).parent


def key(value):
    return re.sub(r"[\s.]+", "", unicodedata.normalize("NFC", value).casefold())


def _is_usable_credit(raw):
    if not isinstance(raw, str):
        return False
    cleaned = raw.strip()
    if not cleaned or "?" in cleaned:
        return False
    folded = key(cleaned)
    if len(folded) < 2 or folded in ("unknown", "unknownartist", "various", "variousartists", "none", "na"):
        return False
    return True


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


def has_tamil(value):
    return any("\u0b80" <= ch <= "\u0bff" for ch in (value or ""))


def _transliterate_tamil(text):
    """Convert Tamil Unicode script into a compact phonetic Latin skeleton."""
    out = []
    n = len(text)
    i = 0
    while i < n:
        ch = text[i]
        if text.startswith("ஸ்ரீ", i):
            out.append("sri")
            i += 4
            continue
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
    text = re.sub(r"h", "", text)
    text = text.replace("b", "p").replace("g", "k").replace("d", "t")
    text = re.sub(r"(.)\1+", r"\1", text)
    return text


def aliases(snapshot=None):
    result = {"composer": {}, "singer": {}}
    for filename in ("aliases.json", "aliases_auto.json"):
        path = ROOT / filename
        if not path.is_file():
            continue
        for role, names in json.loads(path.read_text("utf8")).items():
            table = result.setdefault(role, {})
            for name, variants in names.items():
                for variant in [name, *variants]:
                    table.setdefault(key(variant), set()).add(name)
    if snapshot and isinstance(snapshot.get("tracks"), list):
        role_counts = {"composer": Counter(), "singer": Counter()}
        for t in snapshot["tracks"]:
            comp = t.get("composer")
            if _is_usable_credit(comp):
                role_counts["composer"][comp.strip()] += 1
            for s in (t.get("singers") or []):
                if _is_usable_credit(s):
                    role_counts["singer"][s.strip()] += 1
        for role in ("composer", "singer"):
            table = result[role]
            # Cluster unmapped dynamic spellings that share a phonetic key (len >= 6),
            # e.g. "Sai Abhyankar" and "Sai Abhyankkar" -> single canonical spelling.
            phon_groups = defaultdict(list)
            for raw_name, count in role_counts[role].items():
                k = key(raw_name)
                if k in table:
                    continue
                pk = unified_phonetic(raw_name)
                if len(pk) >= 6:
                    phon_groups[pk].append((raw_name, count))
                else:
                    table[k] = {raw_name}
            for members in phon_groups.values():
                members.sort(key=lambda item: (-item[1], item[0].casefold(), item[0]))
                canonical = members[0][0]
                for raw_name, _ in members:
                    table.setdefault(key(raw_name), set()).add(canonical)
    return result


def resolve_phonetic_person(index, raw):
    """Find (role, canonical_name) pairs matching a phonetic spelling (len >= 6)."""
    pk = unified_phonetic(raw)
    if len(pk) < 6:
        return set()
    matches = set()
    for role in ("composer", "singer"):
        table = index.get(role, {})
        for alias_key, targets in table.items():
            if len(alias_key) >= 4 and unified_phonetic(alias_key) == pk:
                for target in targets:
                    matches.add((role, target))
    return matches


def resolve(index, role, raw):
    matches = index[role].get(key(raw), set()) if raw else set()
    return next(iter(matches)) if len(matches) == 1 else None


def normalize(track, index):
    credits = track.get("singers") or []
    people = [resolve(index, "singer", s) for s in credits]
    composer = resolve(index, "composer", track.get("composer"))
    review = [s for s, person in zip(credits, people) if not person]
    if track.get("composer") and not composer:
        review.append(track["composer"])
    return dict(track, composer=composer, singers=set(people) - {None},
                complete=bool(people) and all(people), review=review,
                era_year=track.get("year") or track.get("release_year"))


def validate(snapshot):
    if snapshot.get("version") != 1 or not isinstance(snapshot.get("tracks"), list):
        raise ValueError("Expected a v1 fixture")
    seen = set()
    for field in ("library", "generation", "revision", "as_of"):
        if not snapshot.get(field):
            raise ValueError(f"Missing {field}")
    for t in snapshot["tracks"]:
        for field in ("id", "recording", "title"):
            if not isinstance(t.get(field), str) or not t[field].strip():
                raise ValueError(f"Invalid {field}")
        if t["id"] in seen:
            raise ValueError("Duplicate track ID")
        seen.add(t["id"])
        for field in ("seconds", "year", "release_year", "days_since_play",
                      "play_count", "replay_count", "manual_choice_count", "skip_count",
                      "sample_rate", "bit_depth"):
            n = t.get(field)
            min_val = int(field in ("seconds", "year", "release_year", "sample_rate", "bit_depth"))
            if n is not None and (type(n) is not int or n < min_val):
                raise ValueError(f"Invalid {field}")
        if t.get("favorite") is not None and type(t["favorite"]) is not bool:
            raise ValueError("Invalid favorite")
        for field in ("film", "album", "language", "composer", "mood", "format",
                      "release_id", "edition", "master_album_id",
                      "rel_path_sha256", "collection_rel_sha256"):
            if t.get(field) is not None and not isinstance(t[field], str):
                raise ValueError(f"Invalid {field}")
        singers = t.get("singers")
        if singers is not None and (not isinstance(singers, list) or
                                    not all(isinstance(s, str) for s in singers)):
            raise ValueError("Expected individual singer strings")


def coverage(tracks):
    groups = defaultdict(Counter)
    review = {}
    resolved = {}
    for t in tracks:
        y = t["era_year"]
        counts = groups[f"{y // 10 * 10}s" if y else "unknown"]
        counts["total"] += 1
        for field in ("composer", "film", "language", "year", "seconds"):
            counts[field] += int(bool(t.get(field)))
        counts["singers"] += int(t["complete"])
        resolved[t["id"]] = dict(composer=t["composer"], singers=sorted(t["singers"]))
        if t["review"]:
            review[t["id"]] = t["review"]
    return dict(decades=groups, review=review,
                resolved_credits=dict(source="aliases.json", confidence="unique exact alias",
                                      tracks=resolved))


def interpret(request, index):
    q = dict(request)
    if q.pop("version", None) != 1:
        raise ValueError("Expected request version 1")
    text = q.pop("text", "").strip()
    if text:
        if set(q) - {"exclude", "seed"}:
            raise ValueError("Use text or structured filters")
        match = re.fullmatch(r"(eighties|[12]\d\d0s) duets?", text.casefold())
        if match:
            start = 1980 if match[1] == "eighties" else int(match[1][:4])
            q.update(years=[start, start + 9], duet=True)
        else:
            q["title"] = text
    mode = q.setdefault("mode", "search")
    if mode not in ("search", "similar", "rediscover", "mix", "recommend") or set(q) - {
        "mode", "title", "film", "composer", "singers", "years", "duet",
        "seconds", "limit", "seed", "exclude", "min_days", "mood", "sort"
    }:
        raise ValueError("Unsupported intent or filter")
    if "sort" in q and q["sort"] != "latest":
        raise ValueError("Unsupported sort")
    for field in ("singers", "exclude"):
        values = q.setdefault(field, [])
        if not isinstance(values, list) or not all(isinstance(v, str) and v for v in values):
            raise ValueError(f"Invalid {field}")
    if "min_days" in q and (type(q["min_days"]) is not int or q["min_days"] < 1):
        raise ValueError("Invalid history window")
    for field in ("title", "film", "composer", "seed", "mood"):
        if field in q and (not isinstance(q[field], str) or not q[field].strip()):
            raise ValueError(f"Invalid {field}")
    years = q.get("years", [])
    if "years" in q and not (isinstance(years, list) and len(years) == 2
                             and all(type(y) is int for y in years) and years[0] <= years[1]):
        raise ValueError("Expected inclusive year range")
    if type(q.get("duet", False)) is not bool:
        raise ValueError("Expected boolean duet")
    if mode == "mix" or "seconds" in q:
        if "seconds" in q and (type(q.get("seconds")) is not int or q["seconds"] <= 0):
            raise ValueError("Expected positive target seconds")
        if mode == "mix" and "seconds" not in q and "limit" not in q:
            raise ValueError("Expected positive target seconds or track limit")
    if "limit" in q and (type(q.get("limit")) is not int or not (1 <= q["limit"] <= 500)):
        raise ValueError("Expected track limit between 1 and 500")
    if mode == "similar" and "seed" not in q:
        raise ValueError("Missing seed")
    if "composer" in q:
        q["composer"] = resolve(index, "composer", q["composer"])
    q["singers"] = [resolve(index, "singer", s) for s in q["singers"]]
    if q.get("composer", True) is None or None in q["singers"]:
        raise ValueError("Unknown or ambiguous credit")
    return q


def _passes_filters(t, q, reasons):
    """Check explicit filter constraints (excluding history window) and append data-backed reasons."""
    for field in ("title", "film", "mood"):
        if field in q:
            if key(t.get(field) or "") != key(q[field]):
                return False
            reasons.append(f"{field}: {t[field]}")
    if "composer" in q:
        comp_key = key(q["composer"])
        comp_phon = unified_phonetic(q["composer"])
        is_composer = key(t.get("composer") or "") == comp_key
        is_dual_role_singer = (
            not is_composer
            and q.get("mode", "search") == "search"
            and not q.get("singers")
            and any(
                key(s) == comp_key or (len(comp_phon) >= 6 and unified_phonetic(s) == comp_phon)
                for s in t["singers"]
            )
        )
        if not is_composer and not is_dual_role_singer:
            return False
        if is_composer:
            reasons.append(f"composer: {t['composer']}")
        else:
            reasons.append(q["composer"])
    if not t["singers"].issuperset(q["singers"]):
        return False
    if q.get("duet") and (not t["complete"] or len(t["singers"]) != 2):
        return False
    if q.get("duet") or q["singers"]:
        reasons.append(", ".join(sorted(t["singers"])))
    year = t["era_year"]
    if "years" in q:
        if not year or not q["years"][0] <= year <= q["years"][1]:
            return False
        reasons.append(f"Film {year}" if t.get("year") else f"Release {year}")
    elif q.get("sort") == "latest" and year:
        reasons.append(f"Latest ({year})")
    return True


def _personal_signal_score(t, reasons):
    """Transparent scoring for explicit favourites, manual choices, replays, and skips."""
    bonus = 0.0
    if t.get("favorite") is True:
        bonus += 2.5
        reasons.append("Explicit favourite")
    elif t.get("favorite") is False:
        bonus -= 4.0
        reasons.append("Marked less often")
    manuals = t.get("manual_choice_count") or 0
    if manuals > 0:
        bonus += min(1.5, 0.5 * manuals)
        reasons.append(f"Manually chosen ×{manuals}")
    replays = t.get("replay_count") or 0
    if replays > 0:
        bonus += min(1.5, 0.75 * replays)
        reasons.append(f"Replayed ×{replays}")
    skips = t.get("skip_count") or 0
    if skips == 1:
        # One skip is weak evidence: gentle nudge without burying a strong match.
        bonus -= 0.25
    elif skips >= 2:
        bonus -= min(2.5, 0.25 + 0.75 * (skips - 1))
        reasons.append(f"Skipped ×{skips}")
    return bonus


VALID_RANKING_MODES = frozenset({"metadata_only", "audio_only", "hybrid"})


def rank(t, q, seed, audio_sim=None, ranking_mode="metadata_only", audio_weight=0.35):
    if ranking_mode not in VALID_RANKING_MODES:
        raise ValueError(f"Unsupported ranking_mode: {ranking_mode}")
    reasons = []
    if "min_days" in q:
        if (t.get("days_since_play") or 0) < q["min_days"]:
            return
        if q["mode"] != "rediscover":
            reasons.append(f"Last heard {t['days_since_play']} days ago")
    if not _passes_filters(t, q, reasons):
        return

    if ranking_mode == "audio_only":
        if not seed or audio_sim is None:
            return
        sim_clamped = max(0.0, float(audio_sim))
        reasons.append(f"Acoustic similarity ({audio_sim:.2f})")
        return round(10.0 * sim_clamped, 4), reasons

    year = t["era_year"]
    score = float(len(t["singers"]) + int(bool(t["composer"]))) if q["mode"] == "recommend" else 0.0
    if seed:
        earned = 0.0
        known_weight = 0.0
        core_match = False
        if seed["singers"] and t["singers"]:
            known_weight += 3.0
            shared = sorted(t["singers"] & seed["singers"])
            if len(seed["singers"]) >= 2 and t["singers"] == seed["singers"]:
                earned += 3.0
                core_match = True
                reasons.append("Same singer pair: " + ", ".join(shared))
            elif shared:
                earned += min(2.0, 2.0 * len(shared))
                core_match = True
                reasons.append("Shared vocals: " + ", ".join(shared))
        if seed["composer"] and t["composer"]:
            known_weight += 2.0
            if t["composer"] == seed["composer"]:
                earned += 2.0
                core_match = True
                reasons.append("Shared composer: " + t["composer"])
        if year and seed["era_year"]:
            known_weight += 1.0
            decade_diff = abs((year // 10) - (seed["era_year"] // 10))
            if decade_diff == 0:
                earned += 1.0
                core_match = True
                reasons.append(f"Same decade ({year})")
            elif decade_diff == 1 and core_match:
                earned += 0.4
                reasons.append(f"Adjacent era ({year})")
        strong_audio = ranking_mode == "hybrid" and audio_sim is not None and float(audio_sim) >= 0.70
        if not core_match and q["mode"] == "similar" and not strong_audio:
            return
        if known_weight > 0:
            score += round(10.0 * earned / (known_weight + 2.0), 4)
    if q["mode"] == "rediscover":
        days = t.get("days_since_play")
        if days is None:
            return
        score = float(days) + _personal_signal_score(t, reasons) * 0.1
        reasons.append(f"Last heard {days} days ago")
    elif q["mode"] in ("similar", "recommend", "mix"):
        score += _personal_signal_score(t, reasons)

    if ranking_mode == "hybrid" and seed and audio_sim is not None and q["mode"] in ("similar", "recommend", "mix"):
        w = min(1.0, max(0.0, float(audio_weight)))
        sim_score = 10.0 * max(0.0, float(audio_sim))
        score = (1.0 - w) * score + w * sim_score
        reasons.append(f"Acoustic similarity ({audio_sim:.2f})")

    return round(score, 4), reasons or [f"Catalogue match: {t['title']}"]


def _format_duration_short(seconds):
    mins = round(seconds / 60)
    if mins >= 60 and mins % 60 == 0:
        hrs = mins // 60
        return f"{hrs} hr"
    if mins >= 60:
        return f"{mins // 60} hr {mins % 60} min"
    if mins >= 1:
        return f"{mins} min"
    return f"{seconds} sec"


def sequence(candidates, blocked, target, q=None):
    q = q or {}
    mode = q.get("mode", "search")
    limit = q.get("limit")
    use_variety = (mode in ("mix", "recommend", "similar") or bool(target) or bool(limit)) and len(candidates) > 1
    fixed_film = bool(q.get("film"))
    fixed_composer = bool(q.get("composer"))

    if q.get("sort") == "latest" and not use_variety:
        pool = sorted(
            candidates,
            key=lambda row: (
                -(row[1].get("era_year") or 0),
                -(row[1].get("release_year") or 0),
                -row[0],
                row[1]["id"],
            ),
        )
    else:
        pool = sorted(candidates, key=lambda row: (-row[0], row[1]["id"]))
    selected = []
    total = 0

    if not use_variety:
        for score, t, reasons in pool:
            if limit and len(selected) >= limit:
                break
            seconds = t.get("seconds")
            if t["recording"] in blocked or (target and (not seconds or total + seconds > target)):
                continue
            blocked.add(t["recording"])
            total += seconds or 0
            selected.append(dict(id=t["id"], title=t["title"], album=t.get("album"),
                                 seconds=seconds, score=score, reasons=reasons))
    else:
        remaining = list(pool)
        last_film = None
        last_composer = None
        while remaining:
            if limit and len(selected) >= limit:
                break
            best_idx = None
            best_key = None
            for idx, (score, t, reasons) in enumerate(remaining):
                seconds = t.get("seconds")
                if t["recording"] in blocked:
                    continue
                if target and (not seconds or total + seconds > target):
                    continue
                penalty = 0.0
                if not fixed_film and last_film and t.get("film") and key(t["film"]) == key(last_film):
                    penalty += 1.5
                if not fixed_composer and last_composer and t.get("composer") and t["composer"] == last_composer:
                    penalty += 0.75
                cand_key = (-(score - penalty), t["id"])
                if best_key is None or cand_key < best_key:
                    best_key = cand_key
                    best_idx = idx
            if best_idx is None:
                break
            score, t, reasons = remaining.pop(best_idx)
            blocked.add(t["recording"])
            seconds = t.get("seconds")
            total += seconds or 0
            last_film = t.get("film") or last_film
            last_composer = t.get("composer") or last_composer
            selected.append(dict(id=t["id"], title=t["title"], album=t.get("album"),
                                 seconds=seconds, score=score, reasons=reasons))

    out = dict(results=selected, known_seconds=total)
    if target:
        shortfall = max(0, target - total)
        out["target_seconds"] = target
        out["shortfall_seconds"] = shortfall
        if shortfall > 0:
            if total == 0:
                out["duration_notice"] = (
                    f"No tracks fit within the requested {_format_duration_short(target)}."
                )
            else:
                out["duration_notice"] = (
                    f"Achievable duration: {_format_duration_short(total)} of "
                    f"{_format_duration_short(target)} requested under current filters."
                )
    return out


def handle(snapshot, request=None, audio_similarity=None, ranking_mode="metadata_only", audio_weight=0.35):
    if ranking_mode not in VALID_RANKING_MODES:
        raise ValueError(f"Unsupported ranking_mode: {ranking_mode}")
    index = aliases(snapshot if request is not None else None)
    tracks = {t["id"]: normalize(t, index) for t in snapshot["tracks"]}
    meta = {k: snapshot[k] for k in ("version", "library", "generation", "revision", "as_of")}
    if request is None:
        return dict(meta, **coverage(tracks.values()))
    q = interpret(request, index)
    seed = tracks.get(q.get("seed"))
    blocked = {tracks[i]["recording"] for i in q["exclude"] if i in tracks}
    if "seed" in q:
        if not seed:
            raise ValueError("Unknown seed")
        blocked.add(seed["recording"])
    candidates = []
    little_evidence_candidates = []
    collect_little_evidence = q["mode"] in ("rediscover", "recommend", "mix") or "min_days" in q
    sim_map = audio_similarity if isinstance(audio_similarity, dict) else None
    supported_audio = 0
    for t in tracks.values():
        sim = sim_map.get(t["id"]) if sim_map is not None else None
        if sim is not None:
            supported_audio += 1
        result = rank(
            t,
            q,
            seed,
            audio_sim=sim,
            ranking_mode=ranking_mode,
            audio_weight=audio_weight,
        )
        if result:
            candidates.append((result[0], t, result[1]))
        elif collect_little_evidence and t.get("days_since_play") is None and (t.get("play_count") or 0) == 0:
            ev_reasons = []
            if _passes_filters(t, q, ev_reasons):
                ev_reasons.append("Little listening history")
                little_evidence_candidates.append((0.0, t, ev_reasons))
    sequenced = sequence(candidates, blocked, q.get("seconds"), q)
    if collect_little_evidence:
        ev_blocked = set(blocked)
        little = []
        for _, t, reasons in sorted(little_evidence_candidates, key=lambda row: row[1]["id"]):
            if t["recording"] in ev_blocked:
                continue
            ev_blocked.add(t["recording"])
            little.append(dict(id=t["id"], title=t["title"], album=t.get("album"),
                               seconds=t.get("seconds"), reasons=reasons))
        sequenced["little_evidence"] = little
    out = dict(meta, interpretation=q, **sequenced)
    if ranking_mode != "metadata_only":
        out["ranking_mode"] = ranking_mode
        out["audio_coverage"] = {
            "supported_tracks": supported_audio,
            "total_tracks": len(tracks),
            "seed_has_vector": bool(seed and sim_map is not None and seed["id"] in sim_map),
        }
    return out


def main():
    sys.stdin.reconfigure(encoding="utf-8-sig")
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["import", "coverage", "query"])
    parser.add_argument("value", nargs="?")
    parser.add_argument("--db", default=str(ROOT / "fixture.sqlite3"))
    args = parser.parse_args()
    try:
        with sqlite3.connect(args.db) as db:
            if args.action == "import":
                snapshot = json.loads(Path(args.value or ROOT / "fixture.json").read_text("utf8"))
                validate(snapshot)
                response = handle(snapshot)
                db.execute("CREATE TABLE IF NOT EXISTS fixture (id INTEGER PRIMARY KEY, raw TEXT)")
                db.execute("INSERT OR REPLACE INTO fixture VALUES (1, ?)", (json.dumps(snapshot),))
            else:
                snapshot = json.loads(db.execute("SELECT raw FROM fixture WHERE id=1").fetchone()[0])
                request = json.loads(args.value or sys.stdin.read()) if args.action == "query" else None
                if args.action == "query" and not isinstance(request, dict):
                    raise ValueError("Expected request object")
                if request is None:
                    response = handle(snapshot)
                else:
                    from intent import preview
                    response = preview(snapshot, request)
        print(json.dumps(response, ensure_ascii=False, indent=2))
    except (ValueError, OSError, sqlite3.Error, TypeError, AttributeError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
