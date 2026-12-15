"""Conservative text parser shared by typed and corrected speech requests."""
import re
import unicodedata
from difflib import get_close_matches

from engine import aliases, handle, key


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


def has_tamil(value):
    return any("\u0b80" <= ch <= "\u0bff" for ch in value)


def phonetic(value):
    """Loose Roman spelling for suggestions only."""
    value = key(value).replace("zh", "l").replace("sh", "s").replace("ch", "s")
    value = value.replace("ph", "f").replace("h", "").replace("w", "v")
    return re.sub(r"(.)\1+", r"\1", re.sub("[aeiou]", "", value))


def strip_edition_suffix(value):
    """Strip common soundtrack/edition suffixes like '(Original Motion Picture Soundtrack)'."""
    cleaned = re.sub(r"\s*\([^)]*\)", "", value)
    cleaned = re.sub(r"\s*-\s*(?:ep|single|ost|soundtrack)\b.*$", "", cleaned, flags=re.IGNORECASE)
    return cleaned.strip() or value


COUNT_WORDS = {
    "one": 1, "two": 2, "three": 3, "four": 4, "five": 5,
    "six": 6, "seven": 7, "eight": 8, "nine": 9, "ten": 10,
    "twelve": 12, "fifteen": 15, "twenty": 20, "twenty five": 25, "thirty": 30,
    "ஐந்து": 5, "பத்து": 10, "இருபது": 20,
}


def parse(text, snapshot, current=None, exclude=None):
    if not isinstance(text, str) or not text.strip() or len(text) > 512:
        raise ValueError("Enter a short request")
    words = unicodedata.normalize("NFC", text).casefold().replace(".", "").replace("’", "'")
    words = " ".join(re.sub(r"[,?!]", " ", words).split())
    q = dict(version=1, exclude=[] if exclude is None else exclude)
    for track in snapshot["tracks"]:
        if key(words) == key(track["title"]) or key(text) == key(track["title"]):
            return dict(q, title=track["title"])
    if has_tamil(words):
        term_ta = tamil_phonetic(words)
        if len(term_ta) >= 4:
            ta_titles = {track["title"] for track in snapshot["tracks"]
                         if has_tamil(track["title"]) and tamil_phonetic(track["title"]) == term_ta}
            if len(ta_titles) == 1:
                return dict(q, title=ta_titles.pop())
    film = re.fullmatch(
        r"(?:(?:find (?:this )?film|film|படம்)|(?:(?:play|queue|find) )?songs? (?:from|in)) (?!eighties\b|[12]\d{3}\b)(.+)",
        words,
    )
    if film:
        target = key(film[1])
        # Match canonical film name when album/film has '(Original Motion Picture Soundtrack)' suffix
        for track in snapshot["tracks"]:
            f = track.get("film")
            if f and key(f) != target and key(strip_edition_suffix(f)) == target:
                return dict(q, film=f)
        return dict(q, film=film[1])
    song_from_film = re.fullmatch(r"(?:(?:play|find) )?(.+?) from (?!eighties\b|[12]\d{3}\b)(.+)", words)
    if song_from_film and not re.search(r"\b(?:songs?|duets?|melody|mix|recommend|rediscover)\b", song_from_film[1]):
        title_part = song_from_film[1].strip()
        film_part = song_from_film[2].strip()
        if title_part and film_part:
            return dict(q, title=title_part, film=film_part)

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
    while take("songs?|tracks?|and|by|from|of|with|find|play|queue|give|me|some|a|for|in|the|music|sung|composed|please|பாடல்கள்|சாங்ஸ்|சாங்க்ஸ்|இசையில்|பாடிய|மற்றும்"):
        pass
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
        if not matches:
            if len(q) == 2:
                return dict(q, title=" ".join(tokens))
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
    return q


def preview(snapshot, request):
    if not isinstance(request, dict) or request.get("version") != 1:
        raise ValueError("Expected a v1 request")
    if "text" in request:
        if request.keys() - {"version", "text", "current", "exclude"}:
            raise ValueError("Use text or structured filters")
        request = parse(request["text"], snapshot, request.get("current"), request.get("exclude"))
    result = handle(snapshot, request)
    q = result["interpretation"]
    result["alternatives"] = []
    if q.get("min_days") or q["mode"] == "rediscover":
        result["notice"] = "Snapshot history may be incomplete. Unknown plays excluded."
    if len(result["results"]) > 1 and q.get("title"):
        result["choose_one"] = True
    if not result["results"]:
        collected = []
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
        result["alternatives"] = list(dict.fromkeys(collected))[:5]
        result["suggestion"] = "No matches. Edit or remove a filter and preview again."
    return result
