"""Optional loopback-only local Ollama intent translator (natural language -> v1 filter JSON).

Safety guarantees:
- Strictly loopback HTTP (127.0.0.1 / localhost) — never contacts external networks.
- Uses Ollama's schema-constrained JSON output (`format`).
- Never receives catalogue tracks and never supplies track IDs.
- Strips any LLM-returned composer/singer not lexically or phonetically present in the user's text.
- Every returned query dict is still validated by `engine.interpret()` / `intent.preview()`.
"""
from collections import Counter
import json
import re
from urllib.parse import urlsplit
from urllib.request import Request, urlopen

from engine import ROOT, _is_usable_credit, aliases, key, resolve
from entity_index import norm_tokens, tanglish_similarity

DEFAULT_TIMEOUT_SECONDS = 60

INTENT_SCHEMA = {
    "type": "object",
    "properties": {
        "action": {
            "type": "string",
            "enum": ["play_now", "play_next", "queue_append", "find"],
            "description": "Playback verb: play_now (default), play_next, queue_append, or find.",
        },
        "mode": {
            "type": "string",
            "enum": ["search", "similar", "rediscover", "mix", "recommend"],
            "description": "Query mode: search for specific song/film/credits, mix for duration/limit sessions.",
        },
        "title": {
            "type": ["string", "null"],
            "description": "Literal song title mentioned by the user, or null.",
        },
        "film": {
            "type": ["string", "null"],
            "description": "Literal movie or album name mentioned by the user, or null.",
        },
        "composer": {
            "type": ["string", "null"],
            "description": "Composer EXPLICITLY named in the user text, or null. NEVER infer from song/movie trivia.",
        },
        "singers": {
            "type": "array",
            "items": {"type": "string"},
            "description": "Singers EXPLICITLY named in the user text, or []. NEVER infer from song/movie trivia.",
        },
        "years": {
            "type": ["array", "null"],
            "items": {"type": "integer"},
            "minItems": 2,
            "maxItems": 2,
            "description": "Inclusive [start_year, end_year] only if a year or decade is spoken.",
        },
        "duet": {
            "type": ["boolean", "null"],
            "description": "True only if the user asks for duets.",
        },
        "seconds": {
            "type": ["integer", "null"],
            "description": "Requested duration in seconds (e.g. 'one hour' -> 3600).",
        },
        "limit": {
            "type": ["integer", "null"],
            "description": "Requested track count between 1 and 500.",
        },
        "min_days": {
            "type": ["integer", "null"],
            "description": "Minimum days since last play for rediscover requests.",
        },
        "mood": {
            "type": ["string", "null"],
            "enum": ["calm", "happy", "sad", "romantic", "melody", None],
            "description": "Explicitly requested mood, or null.",
        },
        "sort": {
            "type": ["string", "null"],
            "enum": ["latest", None],
            "description": "Set to 'latest' only when the user asks for latest, newest, or recent songs.",
        },
        "use_current_seed": {
            "type": "boolean",
            "description": "True only for 'like this' / 'similar to current' requests.",
        },
    },
    "required": ["mode", "use_current_seed"],
    "additionalProperties": False,
}

_FEW_SHOT_EXAMPLES = (
    "Examples:\n"
    'User: "Play Magale from Batha."\n'
    'Output: {"action":"play_now","mode":"search","title":"Magale","film":"Batha","composer":null,"singers":[],"years":null,"duet":null,"seconds":null,"limit":null,"min_days":null,"mood":null,"use_current_seed":false}\n'
    'User: "Queue songs from Mouna Ragam"\n'
    'Output: {"action":"queue_append","mode":"search","title":null,"film":"Mouna Ragam","composer":null,"singers":[],"years":null,"duet":null,"seconds":null,"limit":null,"min_days":null,"mood":null,"use_current_seed":false}\n'
    'User: "Could you line up an hour of calm 90s Rahman melodies"\n'
    'Output: {"action":"play_now","mode":"mix","title":null,"film":null,"composer":"A.R. Rahman","singers":[],"years":[1990,1999],"duet":null,"seconds":3600,"limit":null,"min_days":null,"mood":"calm","use_current_seed":false}\n'
    'User: "Play something similar to this track"\n'
    'Output: {"action":"play_now","mode":"similar","title":null,"film":null,"composer":null,"singers":[],"years":null,"duet":null,"seconds":null,"limit":null,"min_days":null,"mood":null,"use_current_seed":true}'
)


def validate_loopback_url(url):
    parsed = urlsplit(url)
    if parsed.scheme not in ("http", "https") or parsed.hostname not in ("127.0.0.1", "localhost", "::1"):
        raise ValueError("LLM URL must be a local loopback address (127.0.0.1 or localhost)")
    return url.rstrip("/")


def is_openai_compatible_url(url):
    """Return True when url points at an OpenAI-compatible /v1 endpoint (e.g. Strata)."""
    if not isinstance(url, str) or not url.strip():
        return False
    path = urlsplit(url.strip()).path.rstrip("/")
    return path.endswith("/v1") or path.endswith("/v1/chat/completions")


def openai_base_url(clean_url):
    """Normalize an OpenAI-compatible URL to its .../v1 base URL."""
    base = clean_url.rstrip("/")
    if base.endswith("/chat/completions"):
        base = base[: -len("/chat/completions")]
    return base


def build_chat_request(clean_url, model, messages, schema, *, max_tokens=None, num_ctx=None, schema_name="cadence_response"):
    """Build (endpoint_url, json_payload) for either Ollama native or OpenAI-compatible /v1 servers."""
    if is_openai_compatible_url(clean_url):
        payload = {
            "model": model,
            "stream": False,
            "temperature": 0,
            "reasoning_effort": "none",
            "response_format": {
                "type": "json_schema",
                "json_schema": {
                    "name": schema_name,
                    "strict": True,
                    "schema": schema,
                },
            },
            "messages": messages,
        }
        if max_tokens is not None:
            payload["max_tokens"] = max_tokens
        return f"{openai_base_url(clean_url)}/chat/completions", payload

    options = {"temperature": 0}
    if max_tokens is not None:
        options["num_predict"] = max_tokens
    if num_ctx is not None:
        options["num_ctx"] = num_ctx
    payload = {
        "model": model,
        "stream": False,
        "think": False,
        "keep_alive": "5m",
        "format": schema,
        "options": options,
        "messages": messages,
    }
    return f"{clean_url}/api/chat", payload


def extract_chat_content(raw, openai_mode):
    """Extract the assistant message content string from Ollama or OpenAI-compatible JSON."""
    if not isinstance(raw, dict):
        raise ValueError("Local LLM returned an empty response")
    if openai_mode:
        choices = raw.get("choices")
        if not isinstance(choices, list) or not choices or not isinstance(choices[0], dict):
            raise ValueError("Local LLM returned an empty response")
        message = choices[0].get("message")
        content = message.get("content", "") if isinstance(message, dict) else ""
    else:
        message = raw.get("message")
        content = message.get("content", "") if isinstance(message, dict) else ""
    if not isinstance(content, str) or not content.strip():
        raise ValueError("Local LLM returned an empty response")
    return content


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
        "You are a literal slot extractor for Tamil and English music requests, NOT a music trivia engine.\n"
        "Strict rules:\n"
        "- NEVER guess or infer composer, singers, film, or years using your own knowledge of a song or movie.\n"
        "- NEVER invent track IDs or song titles not mentioned by the user.\n"
        "- When the user asks for a specific song and/or movie/album (e.g. 'Play X', 'Play X from Y', 'Queue songs from Y'), "
        "put the spoken song name in 'title' and/or movie/album name in 'film' verbatim, and leave 'composer' null and 'singers' [].\n"
        "- ONLY set 'composer' or 'singers' if that artist's name or nickname literally appears in the user's request text.\n"
        "- Use exact canonical names ONLY when the user named that artist:\n"
        f"  Composers: {', '.join(composers)}\n"
        f"  Singers: {', '.join(singers)}\n"
        "- Set 'action' to 'play_now' (default), 'play_next', 'queue_append', or 'find'.\n"
        "- If the user asks for a number of songs (e.g. 'ten songs', '15 tracks'), set 'limit' to that integer.\n"
        "- If the user asks for a duration (e.g. 'one hour', '45 minutes', '2 hours'), set 'seconds' accordingly.\n"
        "- If the user asks for songs 'like this' / 'similar to current', set mode='similar' and use_current_seed=true.\n"
        "- If the user asks for songs not heard in N months/days or 'rediscover', set mode='rediscover' and min_days.\n"
        "- If the user asks for a mix/playlist/session or specifies duration/limit without a specific title, use mode='mix'.\n"
        "- For decades (e.g. 80s / eighties), set years=[1980, 1989].\n"
        "- If the user asks for latest, newest, or recent songs, set sort='latest'.\n"
        f"{_FEW_SHOT_EXAMPLES}"
    )


def _build_credit_surface_forms(role, credit_name, index):
    """Collect normalized surface forms and significant tokens for a canonical/raw credit."""
    forms = set()
    canonical = resolve(index, role, credit_name) or credit_name
    candidates = [credit_name, canonical]
    canon_key = key(canonical)
    for alias_key, targets in index.get(role, {}).items():
        if canonical in targets or canon_key in {key(t) for t in targets}:
            candidates.append(alias_key)
    for cand in candidates:
        if not cand:
            continue
        k = key(cand)
        if len(k) >= 3:
            forms.add(k)
        for tok in norm_tokens(cand):
            # Avoid matching 1-2 char initials like "s", "k", "r" accidentally
            if len(tok) >= 3:
                forms.add(tok)
    return forms


def _is_credit_grounded(role, credit_name, raw_text, index):
    """Verify that a composer or singer literally or phonetically appears in raw_text."""
    if not isinstance(credit_name, str) or not credit_name.strip():
        return False
    if not isinstance(raw_text, str) or not raw_text.strip():
        return False
    raw_key = key(raw_text)
    raw_toks = [t for t in norm_tokens(raw_text) if len(t) >= 3]
    # Also check concatenated acronym windows for short initials like SPB, MSV, TMS, PBS
    surface_forms = _build_credit_surface_forms(role, credit_name, index)
    if not surface_forms:
        return False
    for form in surface_forms:
        if len(form) >= 3 and re.search(rf"(?<![0-9a-z\u0b80-\u0bff]){re.escape(form)}(?![0-9a-z\u0b80-\u0bff])", raw_text, flags=re.IGNORECASE):
            return True
        if len(form) >= 4 and form in raw_key:
            return True
        if len(form) >= 4:
            for tok in raw_toks:
                if len(tok) >= 4 and tanglish_similarity(tok, form) >= 0.76:
                    return True
    return False


def _is_credit_grounded_any_role(credit_name, raw_text, index):
    return (
        _is_credit_grounded("composer", credit_name, raw_text, index)
        or _is_credit_grounded("singer", credit_name, raw_text, index)
    )


def verify_llm_grounding(parsed, raw_text, snapshot=None):
    """Strip any LLM-returned composer or singers not grounded in `raw_text`,
    and recover grounded credits that the LLM placed in the wrong role slot
    (e.g. 'SPB' placed in `composer` instead of `singers`).
    """
    if not isinstance(parsed, dict):
        return parsed
    cleaned = dict(parsed)
    index = aliases(snapshot)
    kept_singers = []
    seen_singers = set()

    def _add_singer(name):
        if name and name not in seen_singers:
            seen_singers.add(name)
            kept_singers.append(name)

    comp = cleaned.get("composer")
    if isinstance(comp, str) and comp.strip():
        comp_name = comp.strip()
        if not _is_credit_grounded_any_role(comp_name, raw_text, index):
            cleaned["composer"] = None
        else:
            comp_resolved = resolve(index, "composer", comp_name)
            sing_resolved = resolve(index, "singer", comp_name)
            if comp_resolved is None and sing_resolved is not None:
                cleaned["composer"] = None
                _add_singer(sing_resolved)

    singers = cleaned.get("singers")
    if isinstance(singers, list):
        for s in singers:
            if not isinstance(s, str) or not s.strip():
                continue
            s_name = s.strip()
            if not _is_credit_grounded_any_role(s_name, raw_text, index):
                continue
            sing_resolved = resolve(index, "singer", s_name)
            comp_resolved = resolve(index, "composer", s_name)
            if sing_resolved is None and comp_resolved is not None and not cleaned.get("composer"):
                cleaned["composer"] = comp_resolved
            else:
                _add_singer(sing_resolved or s_name)

    cleaned["singers"] = kept_singers
    return cleaned


def normalize_llm_intent(parsed, current=None, exclude=None, raw_text=None, snapshot=None):
    if not isinstance(parsed, dict):
        raise ValueError("Local LLM returned invalid JSON")
    if raw_text is not None:
        parsed = verify_llm_grounding(parsed, raw_text, snapshot=snapshot)
    q = dict(version=1, exclude=[] if exclude is None else list(exclude))
    mode = parsed.get("mode") or "search"
    if mode not in ("search", "similar", "rediscover", "mix", "recommend"):
        raise ValueError("Unsupported intent mode")
    q["mode"] = mode

    action = parsed.get("action")
    if action in ("play_now", "play_next", "queue_append", "find"):
        q["action"] = action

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

    if parsed.get("sort") == "latest":
        q["sort"] = "latest"

    if q["mode"] == "mix" and "seconds" not in q and "limit" not in q:
        q["mode"] = "recommend"

    non_meta_keys = set(q.keys()) - {"version", "exclude", "mode", "action"}
    if not non_meta_keys and q["mode"] == "search":
        raise ValueError("Specify a title, artist or filter")
    return q


def make_ollama_parser(model, base_url="http://127.0.0.1:11434", timeout=DEFAULT_TIMEOUT_SECONDS):
    clean_url = validate_loopback_url(base_url)
    openai_mode = is_openai_compatible_url(clean_url)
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
        messages = [
            {"role": "system", "content": prompt_cache["prompt"]},
            {"role": "user", "content": text},
        ]
        endpoint, body_dict = build_chat_request(
            clean_url,
            model,
            messages,
            INTENT_SCHEMA,
            schema_name="cadence_intent",
        )
        payload = json.dumps(body_dict).encode("utf-8")
        req = Request(
            endpoint,
            data=payload,
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with urlopen(req, timeout=timeout) as resp:
            raw = json.loads(resp.read().decode("utf-8"))
        content = extract_chat_content(raw, openai_mode)
        parsed = json.loads(content)
        return normalize_llm_intent(
            parsed,
            current=current,
            exclude=exclude,
            raw_text=text,
            snapshot=snapshot,
        )

    return parse_with_ollama
