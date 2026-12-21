"""Conservative, catalogue-grounded text parser shared by typed and voice requests."""
import re
import unicodedata
from difflib import get_close_matches

from engine import aliases, handle, key, resolve_phonetic_person
from entity_index import (
    _format_edition_entry,
    format_edition_badge,
    get_entity_index,
    has_tamil,
    recording_cluster_key,
    sort_tracks_by_resolution,
    strip_edition_suffix,
)


TAMIL_PHONETIC = str.maketrans({
    "ண": "ன", "ந": "ன",
    "ள": "ல", "ழ": "ல",
    "ற": "ர",
    "ஷ": "ச", "ஸ": "ச", "ஶ": "ச",
})


def tamil_phonetic(value):
    """Fold common Tamil ASR phonetic variants (e.g. மௌன ↔ மவுண, ன/ண/ந, ல/ள/ழ, ர/ற)."""
    folded = key(value).replace("ௌ", "வு").replace("ஔ", "அவு")
    return folded.translate(TAMIL_PHONETIC)


def phonetic(value):
    """Loose Roman spelling for suggestions only."""
    value = key(value).replace("zh", "l").replace("sh", "s").replace("ch", "s")
    value = value.replace("ph", "f").replace("h", "").replace("w", "v")
    return re.sub(r"(.)\1+", r"\1", re.sub("[aeiou]", "", value))


COUNT_WORDS = {
    "one": 1, "two": 2, "three": 3, "four": 4, "five": 5,
    "six": 6, "seven": 7, "eight": 8, "nine": 9, "ten": 10,
    "twelve": 12, "fifteen": 15, "twenty": 20, "twenty five": 25, "thirty": 30,
    "ஐந்து": 5, "பத்து": 10, "இருபது": 20,
}

_NON_ENTITY_TITLE_RE = re.compile(
    r"\b(?:songs?|tracks?|duets?|melody|mix|playlist|session|recommend|rediscover|"
    r"one hour|an hour|hours?|minutes?|mins?|eighties|like this)\b"
)


def _normalize_utterance(text):
    words = unicodedata.normalize("NFC", text).casefold().replace(".", "").replace("’", "'")
    return " ".join(re.sub(r"[,?!]", " ", words).split())


def extract_action(text):
    """Extract playback action intent from a normalized user command.

    Returns (action, cleaned_text_for_framing) where action is one of:
    'play_now', 'play_next', 'queue_append', 'find'.
    """
    words = _normalize_utterance(text)
    if re.match(r"^(?:can you |please )?(?:find|show me|search(?: for)?|look up)\b", words):
        return "find", words
    if re.search(r"\b(?:up next|play next)\b$", words) or re.match(
        r"^(?:can you |please )?(?:play|queue)\b.+\bnext$", words
    ):
        cleaned = re.sub(r"\s+(?:up next|play next|next)$", "", words).strip()
        return "play_next", cleaned
    if re.match(r"^(?:can you |please )?(?:queue|enqueue|add)\b", words) or re.search(
        r"\bto (?:the )?queue$", words
    ):
        cleaned = re.sub(r"\s+(?:to (?:the )?queue|in (?:the )?queue)$", "", words).strip()
        return "queue_append", cleaned
    return "play_now", words


def _clean_trailing_action(words):
    words = re.sub(r"\s+(?:up next|play next|next|to (?:the )?queue|in (?:the )?queue|please)$", "", words).strip()
    return words


def _compute_resolution_mode(q, results, action, parse_kind, confidence_tier, choose_one=False):
    if not results:
        return "empty"
    if confidence_tier != "high" or action == "find" or choose_one:
        return "browse_results"
    if (
        len(results) == 1
        and (parse_kind in ("exact_title", "song_from_film", "grounded_entity") or bool(q.get("title")))
    ):
        return "direct_track"
    if parse_kind == "songs_from_film":
        albums = {(r.get("album") or "").strip().casefold() for r in results}
        if len(albums) == 1:
            return "direct_album"
    if (
        q.get("mode") in ("mix", "similar", "rediscover", "recommend")
        or bool(q.get("seconds"))
        or bool(q.get("limit"))
    ):
        return "curated_session"
    return "browse_results"


def _build_direct_result(snapshot, q, clusters, action, parse_kind, confidence_tier,
                         confidence_score, exclude_ids, resolved_from=None):
    """Construct a preview response directly from resolved entity clusters,
    picking the highest-resolution edition per cluster and keeping alternates.
    """
    meta = {k: snapshot[k] for k in ("version", "library", "generation", "revision", "as_of")}
    blocked_ids = set(exclude_ids or [])
    blocked_recordings = {
        t["recording"] for t in snapshot["tracks"] if t["id"] in blocked_ids
    }

    results = []
    other_editions = []
    total_seconds = 0
    seen_recordings = set()

    for idx, cluster in enumerate(clusters):
        winner = cluster["winner"]
        # Respect explicit exclusion only when not a direct single-song title lookup
        # (Wait: allow playing the requested track if explicitly asked by title!)
        if winner["recording"] in seen_recordings:
            continue
        if parse_kind not in ("exact_title", "song_from_film", "grounded_entity"):
            if winner["recording"] in blocked_recordings:
                continue
        seen_recordings.add(winner["recording"])
        secs = winner.get("seconds")
        total_seconds += secs or 0
        reasons = list(cluster.get("reasons") or [f"title: {winner['title']}"])
        results.append({
            "id": winner["id"],
            "title": winner["title"],
            "album": winner.get("album"),
            "seconds": secs,
            "score": round(float(cluster["score"]) * 10.0, 4),
            "reasons": reasons,
            "format": winner.get("format"),
            "sample_rate": winner.get("sample_rate"),
            "bit_depth": winner.get("bit_depth"),
            "edition_badge": format_edition_badge(winner),
        })
        if idx == 0:
            for alt in cluster.get("other_editions") or []:
                other_editions.append(_format_edition_entry(alt, score=cluster["score"], reasons=["Alternate edition"]))

    out = dict(
        meta,
        interpretation=dict(
            version=1,
            mode=q.get("mode", "search"),
            exclude=list(exclude_ids or []),
            **{k: v for k, v in q.items() if k not in ("version", "mode", "exclude")},
        ),
        results=results,
        known_seconds=total_seconds,
        alternatives=[],
        other_editions=other_editions,
        action=action,
        parse_kind=parse_kind,
        confidence_tier=confidence_tier,
        confidence_score=round(float(confidence_score), 4),
    )
    if len(results) > 1 and (q.get("title") or parse_kind in ("song_from_film", "grounded_entity")):
        out["choose_one"] = True
    out["resolution_mode"] = _compute_resolution_mode(
        q, results, action, parse_kind, confidence_tier, choose_one=bool(out.get("choose_one"))
    )
    if resolved_from:
        out["resolved_from"] = resolved_from
    return out


def parse_with_meta(text, snapshot, current=None, exclude=None):
    """Parse natural-language text and return (query_dict, metadata_dict)."""
    if not isinstance(text, str) or not text.strip() or len(text) > 512:
        raise ValueError("Enter a short request")
    action, words = extract_action(text)
    raw_words = _normalize_utterance(text)
    q = dict(version=1, exclude=[] if exclude is None else list(exclude))
    meta = {
        "action": action,
        "parse_kind": "facets",
        "confidence_hint": None,
        "confidence_score": None,
        "matched_clusters": None,
        "resolved_from": None,
    }

    # 1. Exact title match (with multi-edition highest-resolution awareness)
    exact_matches = [
        track for track in snapshot["tracks"]
        if key(words) == key(track["title"]) or key(text) == key(track["title"])
    ]
    if exact_matches:
        meta["parse_kind"] = "exact_title"
        return dict(q, title=exact_matches[0]["title"]), meta

    # 2. Exact Tamil phonetic title match (e.g. மவுண ராகம் -> மௌன ராகம்)
    if has_tamil(words):
        term_ta = tamil_phonetic(words)
        if len(term_ta) >= 4:
            ta_titles = {track["title"] for track in snapshot["tracks"]
                         if has_tamil(track["title"]) and tamil_phonetic(track["title"]) == term_ta}
            if len(ta_titles) == 1:
                meta["parse_kind"] = "exact_title"
                return dict(q, title=ta_titles.pop()), meta

    # 3. SONGS_FROM_FILM frame: "Play (the) (songs|soundtrack|duets) from (the movie) <film>"
    frame_words = _clean_trailing_action(words)
    film_match = re.fullmatch(
        r"(?:(?:find (?:this )?film|film|படம்)|"
        r"(?:(?:can you |please )?(?:play|queue|enqueue|find|show me|put on|add) )?"
        r"(?:the )?(?:all )?(songs?|tracks?|soundtrack|album|music|duets?) "
        r"(?:from|in|of) (?:the (?:movie|film|album) )?)"
        r"(?!eighties\b|[12]\d{3}\b)(.+)",
        frame_words,
    )
    if film_match:
        noun = (film_match[1] or "").lower()
        film_part = film_match[2].strip()
        if noun.startswith("duet"):
            q["duet"] = True
        meta["parse_kind"] = "songs_from_film"
        target_key = key(film_part)
        # Preserve lowercased exact match (e.g. "film a") for existing callers/tests
        exact_film = None
        for track in snapshot["tracks"]:
            f = track.get("film")
            if f and key(f) == target_key:
                exact_film = film_part
                break
        if exact_film is not None:
            return dict(q, film=exact_film), meta
        # Check edition-suffix stripped exact film match
        for track in snapshot["tracks"]:
            f = track.get("film")
            if f and key(strip_edition_suffix(f)) == target_key:
                meta["resolved_from"] = {"spoken_film": film_part}
                return dict(q, film=f), meta
        # Check fuzzy/phonetic film match via closed-catalogue entity index
        ent_idx = get_entity_index(snapshot)
        fm = ent_idx.match_film(film_part)
        if fm["canonical_value"] and fm["matched_field"] == "film" and fm["score"] >= 0.78:
            meta["resolved_from"] = {"spoken_film": film_part}
            meta["confidence_hint"] = fm["confidence_tier"]
            meta["confidence_score"] = fm["score"]
            return dict(q, film=fm["canonical_value"]), meta
        return dict(q, film=film_part), meta

    # 4. SONG_FROM_FILM frame: "Play Magale from Batha." / "Find <song> from the movie <film>"
    song_from_film = re.fullmatch(
        r"(?:(?:can you |please )?(?:play|queue|enqueue|find|show me|put on|add) )?"
        r"(.+?) (?:from|in) (?:the (?:movie|film|album) )?(?!eighties\b|[12]\d{3}\b)(.+)",
        frame_words,
    )
    if song_from_film and not _NON_ENTITY_TITLE_RE.search(song_from_film[1]):
        title_part = song_from_film[1].strip()
        film_part = song_from_film[2].strip()
        if title_part and film_part:
            meta["parse_kind"] = "song_from_film"
            ent_idx = get_entity_index(snapshot)
            joint = ent_idx.match_song_from_film(title_part, film_part)
            if joint["clusters"]:
                top_winner = joint["clusters"][0]["winner"]
                resolved_q = dict(q, title=top_winner["title"])
                if top_winner.get("film"):
                    resolved_q["film"] = top_winner["film"]
                meta["matched_clusters"] = joint["clusters"]
                meta["confidence_hint"] = joint["confidence_tier"]
                meta["confidence_score"] = joint["confidence_score"]
                if key(title_part) != key(top_winner["title"]) or (
                    top_winner.get("film") and key(film_part) != key(top_winner["film"])
                ):
                    meta["resolved_from"] = {"spoken_title": title_part, "spoken_film": film_part}
                return resolved_q, meta
            meta["confidence_hint"] = "low"
            meta["confidence_score"] = 0.0
            return dict(q, title=title_part, film=film_part), meta

    # 5. Facet extraction (composer, singers, years, duet, mood, duration, count, mode)
    words = raw_words

    def take(pattern):
        nonlocal words
        match = re.search(r"(?<!\S)(?:" + pattern + r")(?!\S)", words)
        if match:
            words = words[:match.start()] + " " + words[match.end():]
        return match

    if take("like this(?: one)?|இதுபோல்|இது போல"):
        if not current:
            raise ValueError("Select a current track first")
        q.update(mode="similar", seed=current)
    if take("rediscover|மீண்டும்"):
        if "mode" in q:
            raise ValueError("Choose similar or rediscover")
        q["mode"] = "rediscover"
    if take("i haven't played in (?:six|6) months|ஆறு மாதங்களாக கேட்காத"):
        q["min_days"] = 180
        q.setdefault("mode", "rediscover")
    if take("one hour|an hour|ஒரு மணி ?நேரம்"):
        q["seconds"] = 3600
    elif take("two hours|இரண்டு மணி ?நேரம்"):
        q["seconds"] = 7200
    elif take("three hours|மூன்று மணி ?நேரம்"):
        q["seconds"] = 10800
    elif m := take(r"([1-6]) (?:hours?|hrs?)"):
        q["seconds"] = int(m[1]) * 3600
    elif m := take(r"(\d{1,3}) (?:minutes?|mins?|நிமிடங்கள்)"):
        q["seconds"] = int(m[1]) * 60
    if m := take(r"(\d{1,3}) (?:songs?|tracks?|duets?|பாடல்கள்|சாங்ஸ்)"):
        count = int(m[1])
        if 1 <= count <= 500:
            q["limit"] = count
            if "duet" in m[0]:
                q["duet"] = True
    elif m := take(r"(" + "|".join(sorted(COUNT_WORDS, key=len, reverse=True)) + r") (?:songs?|tracks?|duets?|பாடல்கள்|சாங்ஸ்)"):
        q["limit"] = COUNT_WORDS[m[1]]
        if "duet" in m[0]:
            q["duet"] = True
    if take("eighties|எண்பதுகளில்"):
        q["years"] = [1980, 1989]
    elif m := take(r"([12]\d\d0)s"):
        q["years"] = [int(m[1]), int(m[1]) + 9]
    elif m := take(r"([12]\d{3})(?:\s*(?:-|to)\s*([12]\d{3}))?"):
        q["years"] = [int(m[1]), int(m[2] or m[1])]
    if take("duets?|டூயட்"):
        q["duet"] = True
    for mood, pattern in {"calm": "calm|அமைதியான", "happy": "happy|மகிழ்ச்சியான",
                          "sad": "sad|சோகமான", "romantic": "romantic|காதல்",
                          "melody": "melody|மெலடி"}.items():
        if take(pattern):
            q["mood"] = mood
            break
    if take("recommend|mix|playlist|session|பரிந்துரை"):
        q.setdefault("mode", "mix" if "seconds" in q else "recommend")
    if take(r"latest|newest|recent|new|புதிய|புது|லேட்டஸ்ட்"):
        q["sort"] = "latest"
    had_facet_cue = False
    while take("songs?|tracks?|and|by|from|of|with|find|play|queue|enqueue|give|me|some|a|for|in|the|music|sung|composed|please|next|பாடல்கள்|சாங்ஸ்|சாங்க்ஸ்|இசையில்|பாடிய|மற்றும்"):
        had_facet_cue = True
    index = aliases(snapshot)
    tokens = words.split()
    while tokens:
        for size in range(min(5, len(tokens)), 0, -1):
            name = "".join(tokens[:size])
            variants = [name, name.removesuffix("யும்"), name.removesuffix("வும்")]
            matches = {(role, person) for role, table in index.items()
                       for variant in variants for person in table.get(variant, ())}
            if matches:
                break
        if not matches and (had_facet_cue or len(q) > 2 or len(tokens) >= 2):
            for size in range(min(5, len(tokens)), 0, -1):
                if size < 2 and not (had_facet_cue or len(q) > 2):
                    continue
                name = "".join(tokens[:size])
                matches = resolve_phonetic_person(index, name)
                if matches:
                    break
        if not matches:
            if len(q) == 2:
                candidate_title = " ".join(tokens)
                # Try grounded closed-catalogue entity linking for bare/ASR-typo titles
                ent_idx = get_entity_index(snapshot)
                tm = ent_idx.match_title(candidate_title)
                if tm["clusters"] and tm["confidence_tier"] in ("high", "medium"):
                    top_winner = tm["clusters"][0]["winner"]
                    meta["parse_kind"] = "grounded_entity"
                    meta["matched_clusters"] = tm["clusters"]
                    meta["confidence_hint"] = tm["confidence_tier"]
                    meta["confidence_score"] = tm["confidence_score"]
                    if key(candidate_title) != key(top_winner["title"]):
                        meta["resolved_from"] = {"spoken_title": candidate_title}
                    return dict(q, title=top_winner["title"]), meta
                meta["parse_kind"] = "catchall_title"
                return dict(q, title=candidate_title), meta
            raise ValueError("Unrecognized words. Edit the request to keep all filters.")
        if len(matches) == 2 and {role for role, _ in matches} == {"composer", "singer"}:
            preferred = "singer" if "composer" in q else "composer"
            matches = {(role, person) for role, person in matches if role == preferred}
        if len(matches) != 1:
            raise ValueError("Ambiguous credit. Use a full name.")
        role, person = matches.pop()
        if role == "composer":
            if "composer" in q:
                raise ValueError("Choose one composer")
            q["composer"] = person
        else:
            q.setdefault("singers", []).append(person)
        del tokens[:size]
    if len(q) == 2:
        raise ValueError("Specify a title, artist or filter")
    meta["parse_kind"] = "facets"
    return q, meta


def parse(text, snapshot, current=None, exclude=None):
    q, _ = parse_with_meta(text, snapshot, current=current, exclude=exclude)
    return q


def _collect_fallback_alternatives(snapshot, q):
    ent_idx = get_entity_index(snapshot)
    collected = []
    if "title" in q or "film" in q:
        collected.extend(ent_idx.suggest_alternatives(q.get("title"), q.get("film"), limit=5))
    for field in ("title", "film"):
        if field in q:
            names = {key(t[field]): t[field] for t in snapshot["tracks"] if t.get(field)}
            if field == "film":
                for t in snapshot["tracks"]:
                    if t.get("film"):
                        names.setdefault(key(strip_edition_suffix(t["film"])), t["film"])
            for table in aliases().values() if field == "title" else ():
                names.update({k: next(iter(v)) for k, v in table.items() if len(v) == 1})
            term = key(q[field])
            candidates = get_close_matches(term, names, cutoff=.68)
            if term.isascii() and len(phonetic(term)) >= 3:
                p = phonetic(term)
                candidates.extend(k for k in names if phonetic(k) == p)
                if len(p) >= 4:
                    candidates.extend(k for k in names if p in phonetic(k) and phonetic(k) != p)
            elif has_tamil(term) and len(tamil_phonetic(term)) >= 4:
                term_ta = tamil_phonetic(term)
                candidates.extend(k for k in names if has_tamil(k) and tamil_phonetic(k) == term_ta)
            if len(term) >= 4:
                candidates.extend(k for k in names if term in k and k != term)
            if field == "title" and q.get("film") and key(q["film"]).isascii():
                fp = phonetic(q["film"])
                if len(fp) >= 3:
                    candidates.sort(key=lambda k: 0 if fp in phonetic(k) else 1)
            collected.extend(
                ("film " if field == "film" else "") + names[k]
                for k in candidates
            )
    return list(dict.fromkeys(collected))[:5]


def _collapse_exact_title_editions(snapshot, result):
    """For exact title lookups, collapse multi-edition duplicates of the same
    (title, film, album) master into the highest-resolution winner + other_editions.
    Genuinely different albums/films keep choose_one=True.
    """
    raw_results = result.get("results") or []
    if not raw_results:
        return result, []
    tracks_by_id = {t["id"]: t for t in snapshot["tracks"]}
    title_key = key(result["interpretation"].get("title") or "")
    # Find ALL tracks matching the title so editions sharing a recording ID are also captured
    all_matching = [
        t for t in snapshot["tracks"]
        if key(t.get("title") or "") == title_key
        and (
            "film" not in result["interpretation"]
            or key(t.get("film") or "") == key(result["interpretation"]["film"])
        )
    ]
    if not all_matching:
        return result, []

    grouped = {}
    rec_to_group = {}
    for t in all_matching:
        rec_id = t.get("recording")
        ckey = recording_cluster_key(t)
        target_key = rec_to_group.get(rec_id) or (ckey if ckey in grouped else ckey)
        grouped.setdefault(target_key, []).append(t)
        if rec_id:
            rec_to_group[rec_id] = target_key

    # Order clusters consistently matching original result order
    orig_rank = {r["id"]: i for i, r in enumerate(raw_results)}
    cluster_rows = []
    for ckey, ed_tracks in grouped.items():
        ordered = sort_tracks_by_resolution(ed_tracks)
        winner = ordered[0]
        rank_hint = min((orig_rank.get(t["id"], 9999) for t in ordered), default=9999)
        cluster_rows.append((rank_hint, winner, ordered[1:]))
    cluster_rows.sort(key=lambda row: (row[0], row[1]["id"]))

    new_results = []
    other_editions = []
    for idx, (_, winner, others) in enumerate(cluster_rows):
        base_entry = next((r for r in raw_results if r["id"] == winner["id"]), None)
        reasons = list(base_entry["reasons"]) if base_entry else [f"title: {winner['title']}"]
        badge = format_edition_badge(winner)
        if badge and badge not in reasons:
            reasons.append(badge)
        new_results.append({
            "id": winner["id"],
            "title": winner["title"],
            "album": winner.get("album"),
            "seconds": winner.get("seconds"),
            "score": base_entry["score"] if base_entry else 0.0,
            "reasons": reasons,
            "format": winner.get("format"),
            "sample_rate": winner.get("sample_rate"),
            "bit_depth": winner.get("bit_depth"),
            "edition_badge": badge,
        })
        if idx == 0:
            for alt in others:
                other_editions.append(_format_edition_entry(alt, reasons=["Alternate edition"]))

    result["results"] = new_results
    return result, other_editions


def preview(snapshot, request):
    if not isinstance(request, dict) or request.get("version") != 1:
        raise ValueError("Expected a v1 request")
    action = request.get("action") or "play_now"
    if action not in ("play_now", "play_next", "queue_append", "find"):
        action = "play_now"
    parse_kind = "structured"
    meta = None
    if "text" in request:
        if request.keys() - {"version", "text", "current", "exclude"}:
            raise ValueError("Use text or structured filters")
        parsed_q, meta = parse_with_meta(
            request["text"], snapshot, request.get("current"), request.get("exclude")
        )
        action = meta["action"]
        parse_kind = meta["parse_kind"]
        # Direct grounded entity resolution (handles song_from_film & ASR-typo bare titles)
        if meta.get("matched_clusters"):
            return _build_direct_result(
                snapshot=snapshot,
                q=parsed_q,
                clusters=meta["matched_clusters"],
                action=action,
                parse_kind=parse_kind,
                confidence_tier=meta["confidence_hint"] or "medium",
                confidence_score=meta["confidence_score"] or 0.8,
                exclude_ids=request.get("exclude"),
                resolved_from=meta.get("resolved_from"),
            )
        request = parsed_q
    else:
        # Strip optional client-side action hint before passing to engine.handle
        request = {k: v for k, v in request.items() if k != "action"}
        # If structured LLM query supplies title/film and misses exact equality, ground it
        if request.get("title") and request.get("film"):
            ent_idx = get_entity_index(snapshot)
            exact_hit = any(
                key(t.get("title") or "") == key(request["title"])
                and key(t.get("film") or "") == key(request["film"])
                for t in snapshot["tracks"]
            )
            if not exact_hit:
                joint = ent_idx.match_song_from_film(request["title"], request["film"])
                if joint["clusters"]:
                    top_w = joint["clusters"][0]["winner"]
                    resolved_q = dict(request, title=top_w["title"])
                    if top_w.get("film"):
                        resolved_q["film"] = top_w["film"]
                    return _build_direct_result(
                        snapshot=snapshot,
                        q=resolved_q,
                        clusters=joint["clusters"],
                        action=action,
                        parse_kind="song_from_film",
                        confidence_tier=joint["confidence_tier"],
                        confidence_score=joint["confidence_score"],
                        exclude_ids=request.get("exclude"),
                        resolved_from={
                            "spoken_title": request["title"],
                            "spoken_film": request["film"],
                        },
                    )

    result = handle(snapshot, request)
    q = result["interpretation"]
    result["alternatives"] = []
    other_editions = []
    if q.get("title") and result.get("results"):
        result, other_editions = _collapse_exact_title_editions(snapshot, result)

    if q.get("min_days") or q["mode"] == "rediscover":
        result["notice"] = "Snapshot history may be incomplete. Unknown plays excluded."
    if len(result["results"]) > 1 and q.get("title"):
        result["choose_one"] = True
    else:
        result.pop("choose_one", None)

    if not result["results"]:
        result["alternatives"] = _collect_fallback_alternatives(snapshot, q)
        result["suggestion"] = "No matches. Edit or remove a filter and preview again."
        confidence_tier = "low"
        confidence_score = 0.0
    elif result.get("choose_one"):
        confidence_tier = "medium"
        confidence_score = 0.78
    else:
        confidence_tier = (meta["confidence_hint"] if meta and meta.get("confidence_hint") else "high")
        confidence_score = (meta["confidence_score"] if meta and meta.get("confidence_score") else 0.96)

    result["action"] = action
    result["parse_kind"] = parse_kind
    result["confidence_tier"] = confidence_tier
    result["confidence_score"] = round(float(confidence_score), 4)
    result["resolution_mode"] = _compute_resolution_mode(
        q,
        result.get("results") or [],
        action,
        parse_kind,
        confidence_tier,
        choose_one=bool(result.get("choose_one")),
    )
    result["other_editions"] = other_editions
    if meta and meta.get("resolved_from"):
        result["resolved_from"] = meta["resolved_from"]
    return result
