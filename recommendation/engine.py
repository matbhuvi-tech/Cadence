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


def aliases():
    result = {}
    for role, names in json.loads((ROOT / "aliases.json").read_text("utf8")).items():
        result[role] = {}
        for name, variants in names.items():
            for variant in [name, *variants]:
                result[role].setdefault(key(variant), set()).add(name)
    return result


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
        for field in ("seconds", "year", "release_year", "days_since_play"):
            n = t.get(field)
            if n is not None and (type(n) is not int or n < int(field != "days_since_play")):
                raise ValueError(f"Invalid {field}")
        for field in ("film", "album", "language", "composer", "mood"):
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
        "seconds", "seed", "exclude", "min_days", "mood"
    }:
        raise ValueError("Unsupported intent or filter")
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
        if type(q.get("seconds")) is not int or q["seconds"] <= 0:
            raise ValueError("Expected positive target seconds")
    if mode == "similar" and "seed" not in q:
        raise ValueError("Missing seed")
    if "composer" in q:
        q["composer"] = resolve(index, "composer", q["composer"])
    q["singers"] = [resolve(index, "singer", s) for s in q["singers"]]
    if q.get("composer", True) is None or None in q["singers"]:
        raise ValueError("Unknown or ambiguous credit")
    return q


def rank(t, q, seed):
    reasons = []
    if "min_days" in q:
        if (t.get("days_since_play") or 0) < q["min_days"]:
            return
        if q["mode"] != "rediscover":
            reasons.append(f"Last heard {t['days_since_play']} days ago")
    for field in ("title", "film", "composer", "mood"):
        if field in q:
            if key(t.get(field) or "") != key(q[field]):
                return
            reasons.append(f"{field}: {t[field]}")
    if not t["singers"].issuperset(q["singers"]):
        return
    if q.get("duet") and (not t["complete"] or len(t["singers"]) != 2):
        return
    if q.get("duet") or q["singers"]:
        reasons.append(", ".join(sorted(t["singers"])))
    year = t["era_year"]
    if "years" in q:
        if not t.get("year") or not q["years"][0] <= year <= q["years"][1]:
            return
        reasons.append(f"Film {year}")
    score = len(t["singers"]) + int(bool(t["composer"])) if q["mode"] == "recommend" else 0
    if seed:
        shared = sorted(t["singers"] & seed["singers"])
        if shared:
            score += 2 * len(shared)
            reasons.append("Shared vocals: " + ", ".join(shared))
        if t["composer"] and t["composer"] == seed["composer"]:
            score += 2
            reasons.append("Shared composer: " + t["composer"])
        if year and seed["era_year"] and year // 10 == seed["era_year"] // 10:
            score += 1
            reasons.append(f"Same decade ({year})")
        if not score and q["mode"] == "similar":
            return
    if q["mode"] == "rediscover":
        score = t.get("days_since_play")
        if score is None:
            return
        reasons.append(f"Last heard {score} days ago")
    return score, reasons or [f"Catalogue match: {t['title']}"]


def sequence(candidates, blocked, target):
    selected = []
    total = 0
    for score, t, reasons in sorted(candidates, key=lambda row: (-row[0], row[1]["id"])):
        seconds = t.get("seconds")
        if t["recording"] in blocked or (target and (not seconds or total + seconds > target)):
            continue
        blocked.add(t["recording"])
        total += seconds or 0
        selected.append(dict(id=t["id"], title=t["title"], album=t.get("album"),
                             seconds=seconds, reasons=reasons))
    return dict(results=selected, known_seconds=total)


def handle(snapshot, request=None):
    index = aliases()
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
    for t in tracks.values():
        result = rank(t, q, seed)
        if result:
            candidates.append((result[0], t, result[1]))
    return dict(meta, interpretation=q, **sequence(candidates, blocked, q.get("seconds")))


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
