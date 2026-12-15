"""Optional loopback-only local Ollama intent translator (natural language -> v1 filter JSON).

Safety guarantees:
- Strictly loopback HTTP (127.0.0.1 / localhost) — never contacts external networks.
- Uses Ollama's schema-constrained JSON output (`format`).
- Never receives catalogue tracks and never supplies track IDs.
- Every returned query dict is still validated by `engine.interpret()` before execution.
"""
from collections import Counter
import json
from urllib.parse import urlsplit
from urllib.request import Request, urlopen

from engine import ROOT, _is_usable_credit, aliases, resolve

DEFAULT_TIMEOUT_SECONDS = 60

INTENT_SCHEMA = {
    "type": "object",
    "properties": {
        "mode": {
            "type": "string",
            "enum": ["search", "similar", "rediscover", "mix", "recommend"],
        },
        "title": {"type": ["string", "null"]},
        "film": {"type": ["string", "null"]},
        "composer": {"type": ["string", "null"]},
        "singers": {
            "type": "array",
            "items": {"type": "string"},
        },
        "years": {
            "type": ["array", "null"],
            "items": {"type": "integer"},
            "minItems": 2,
            "maxItems": 2,
        },
        "duet": {"type": ["boolean", "null"]},
        "seconds": {"type": ["integer", "null"]},
        "limit": {"type": ["integer", "null"]},
        "min_days": {"type": ["integer", "null"]},
        "mood": {
            "type": ["string", "null"],
            "enum": ["calm", "happy", "sad", "romantic", "melody", None],
        },
        "use_current_seed": {"type": "boolean"},
    },
    "required": ["mode", "singers", "use_current_seed"],
    "additionalProperties": False,
}


def validate_loopback_url(url):
    parsed = urlsplit(url)
    if parsed.scheme not in ("http", "https") or parsed.hostname not in ("127.0.0.1", "localhost", "::1"):
        raise ValueError("LLM URL must be a local loopback address (127.0.0.1 or localhost)")
    return url.rstrip("/")


def _load_canonical_names(snapshot=None, max_composers=60, max_singers=80):
    composers = []
    singers = []
    seen_c = set()
    seen_s = set()
    for filename in ("aliases.json", "aliases_auto.json"):
        path = ROOT / filename
        if not path.is_file():
            continue
        raw = json.loads(path.read_text("utf8"))
        for name in sorted(raw.get("composer", {}).keys()):
            if name not in seen_c:
                seen_c.add(name)
                composers.append(name)
        for name in sorted(raw.get("singer", {}).keys()):
            if name not in seen_s:
                seen_s.add(name)
                singers.append(name)
    if snapshot and isinstance(snapshot.get("tracks"), list):
        index = aliases(snapshot)
        comp_counts = Counter()
        sing_counts = Counter()
        for t in snapshot["tracks"]:
            c = t.get("composer")
            if _is_usable_credit(c):
                resolved = resolve(index, "composer", c) or c.strip()
                comp_counts[resolved] += 1
            for s in (t.get("singers") or []):
                if _is_usable_credit(s):
                    resolved = resolve(index, "singer", s) or s.strip()
                    sing_counts[resolved] += 1
        for name, _ in comp_counts.most_common(max_composers):
            if name not in seen_c:
                seen_c.add(name)
                composers.append(name)
        for name, _ in sing_counts.most_common(max_singers):
            if name not in seen_s:
                seen_s.add(name)
                singers.append(name)
    return composers[:max_composers], singers[:max_singers]


def build_system_prompt(snapshot=None):
    composers, singers = _load_canonical_names(snapshot)
    return (
        "You translate Tamil and English music search requests into strict JSON filters for a personal music library.\n"
        "Rules:\n"
        "- Never invent track IDs or song titles not mentioned by the user.\n"
        "- Only set fields explicitly implied by the user's request; leave unused optional fields null.\n"
        "- Use exact canonical names when they match:\n"
        f"  Composers: {', '.join(composers)}\n"
        f"  Singers: {', '.join(singers)}\n"
        "- If the user asks for a number of songs (e.g. 'ten songs', '15 tracks'), set 'limit' to that integer.\n"
        "- If the user asks for a duration (e.g. 'one hour', '45 minutes', '2 hours'), set 'seconds' accordingly.\n"
        "- If the user asks for songs 'like this' / 'similar to current', set mode='similar' and use_current_seed=true.\n"
        "- If the user asks for songs not heard in N months/days or 'rediscover', set mode='rediscover' and min_days.\n"
        "- If the user asks for a mix/playlist/session or specifies duration/limit without a specific title, use mode='mix'.\n"
        "- For decades (e.g. 80s / eighties), set years=[1980, 1989]."
    )


def normalize_llm_intent(parsed, current=None, exclude=None):
    if not isinstance(parsed, dict):
        raise ValueError("Local LLM returned invalid JSON")
    q = dict(version=1, exclude=[] if exclude is None else list(exclude))
    mode = parsed.get("mode") or "search"
    if mode not in ("search", "similar", "rediscover", "mix", "recommend"):
        raise ValueError("Unsupported intent mode")
    q["mode"] = mode

    if parsed.get("use_current_seed"):
        if not current:
            raise ValueError("Select a current track first")
        q["seed"] = current

    for field in ("title", "film", "composer", "mood"):
        val = parsed.get(field)
        if isinstance(val, str) and val.strip():
            q[field] = val.strip()

    singers = parsed.get("singers")
    if isinstance(singers, list):
        clean_singers = [s.strip() for s in singers if isinstance(s, str) and s.strip()]
        if clean_singers:
            q["singers"] = clean_singers

    years = parsed.get("years")
    if isinstance(years, list) and len(years) == 2 and all(type(y) is int for y in years):
        q["years"] = years

    if parsed.get("duet") is True:
        q["duet"] = True

    seconds = parsed.get("seconds")
    if type(seconds) is int and seconds > 0:
        q["seconds"] = seconds

    limit = parsed.get("limit")
    if type(limit) is int and 1 <= limit <= 500:
        q["limit"] = limit

    min_days = parsed.get("min_days")
    if type(min_days) is int and min_days >= 1:
        q["min_days"] = min_days

    if q["mode"] == "mix" and "seconds" not in q and "limit" not in q:
        q["mode"] = "recommend"

    if len(q) <= 3 and q["mode"] == "search":
        raise ValueError("Specify a title, artist or filter")
    return q


def make_ollama_parser(model, base_url="http://127.0.0.1:11434", timeout=DEFAULT_TIMEOUT_SECONDS):
    clean_url = validate_loopback_url(base_url)
    if not isinstance(model, str) or not model.strip():
        raise ValueError("Specify an Ollama model name, e.g. qwen2.5:3b")
    model = model.strip()
    prompt_cache = {"key": None, "prompt": build_system_prompt()}

    def parse_with_ollama(text, current=None, exclude=None, snapshot=None):
        if snapshot is not None:
            cache_key = (snapshot.get("library"), snapshot.get("revision"))
            if prompt_cache["key"] != cache_key:
                prompt_cache["key"] = cache_key
                prompt_cache["prompt"] = build_system_prompt(snapshot)
        payload = json.dumps({
            "model": model,
            "stream": False,
            "keep_alive": "30m",
            "format": INTENT_SCHEMA,
            "options": {"temperature": 0},
            "messages": [
                {"role": "system", "content": prompt_cache["prompt"]},
                {"role": "user", "content": text},
            ],
        }).encode("utf-8")
        req = Request(
            f"{clean_url}/api/chat",
            data=payload,
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with urlopen(req, timeout=timeout) as resp:
            raw = json.loads(resp.read().decode("utf-8"))
        content = raw.get("message", {}).get("content", "")
        if not isinstance(content, str) or not content.strip():
            raise ValueError("Local LLM returned an empty response")
        parsed = json.loads(content)
        return normalize_llm_intent(parsed, current=current, exclude=exclude)

    return parse_with_ollama
