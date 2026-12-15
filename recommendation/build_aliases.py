"""Safe spelling-variant clustering for ingest.sqlite3 -> aliases_auto.json.

Usage:
    # Fast deterministic spelling-typo detection (recommended):
    recommendation\\.venv\\Scripts\\python.exe recommendation\\build_aliases.py

    # With optional local Ollama yes/no verification on each candidate pair:
    recommendation\\.venv\\Scripts\\python.exe recommendation\\build_aliases.py --model qwen2.5:7b

Safety guarantees:
- Hard string-similarity gate (SequenceMatcher >= 0.84 + first-token guard) prevents
  unrelated artists (e.g. Deva vs Ilaiyaraaja, Vijay Yesudas vs K.J. Yesudas) from ever
  being merged.
- Never rewrites audio file tags or aliases.json; writes only to aliases_auto.json.
"""
import argparse
from collections import Counter
from difflib import SequenceMatcher
import json
from pathlib import Path
import re
from urllib.request import Request, urlopen

from engine import ROOT, _is_usable_credit, key
from ingest import IngestStore
from llm_intent import validate_loopback_url

VERIFY_SCHEMA = {
    "type": "object",
    "properties": {
        "same_person": {"type": "boolean"},
    },
    "required": ["same_person"],
    "additionalProperties": False,
}


def _tokens(name):
    return [t for t in re.split(r"[\s.]+", name.casefold().strip()) if t]


def is_spelling_variant(a, b, min_ratio=0.84):
    """True only when two names are near-identical spelling variants of the same person."""
    ka, kb = key(a), key(b)
    if ka == kb or min(len(ka), len(kb)) < 5:
        return False
    ratio = SequenceMatcher(None, ka, kb).ratio()
    if ratio < min_ratio:
        return False
    ta, tb = _tokens(a), _tokens(b)
    # Block multi-person credits (e.g. "SPB Janaki" vs "SPB") or different word counts
    if len(ta) != len(tb):
        return False
    # Every corresponding word (especially first/last name) must itself be close or identical initial
    for wa, wb in zip(ta, tb):
        if wa == wb:
            continue
        if len(wa) == 1 or len(wb) == 1:
            return False
        if SequenceMatcher(None, wa, wb).ratio() < 0.72:
            return False
    return True


def collect_db_counts(snapshot, min_singer_tracks=2, max_singers=400):
    comp_counts = Counter()
    sing_counts = Counter()
    for t in snapshot.get("tracks", []):
        c = t.get("composer")
        if _is_usable_credit(c):
            comp_counts[c.strip()] += 1
        for s in (t.get("singers") or []):
            if _is_usable_credit(s):
                sing_counts[s.strip()] += 1
    composers = comp_counts.most_common()
    singers = [(n, cnt) for n, cnt in sing_counts.most_common(max_singers) if cnt >= min_singer_tracks]
    return composers, singers


def verify_pair_with_ollama(role, canonical, variant, model, base_url, timeout=60):
    clean_url = validate_loopback_url(base_url)
    prompt = (
        f"In Indian/Tamil film music ({role}), are '{canonical}' and '{variant}' "
        f"just two spelling variants of the EXACT same person? "
        f"Answer false if they are different people (e.g., father/son or two distinct artists)."
    )
    payload = json.dumps({
        "model": model,
        "stream": False,
        "keep_alive": "10m",
        "format": VERIFY_SCHEMA,
        "options": {"temperature": 0},
        "messages": [
            {"role": "system", "content": "Output strict JSON: {\"same_person\": true} or {\"same_person\": false}."},
            {"role": "user", "content": prompt},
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
    parsed = json.loads(raw.get("message", {}).get("content", "{}"))
    return bool(parsed.get("same_person"))


def sanitize_groups(groups, input_names, existing_canonicals):
    allowed_inputs = {name.strip() for name in input_names}
    existing_by_key = {key(c): c for c in existing_canonicals}
    merged = {}
    for g in groups:
        if not isinstance(g, dict):
            continue
        canon = str(g.get("canonical", "")).strip()
        if not canon:
            continue
        canon = existing_by_key.get(key(canon), canon)
        if canon not in allowed_inputs and key(canon) not in existing_by_key:
            continue
        raw_variants = g.get("variants") or []
        valid_variants = [
            v.strip() for v in raw_variants
            if isinstance(v, str)
            and v.strip() in allowed_inputs
            and is_spelling_variant(canon, v.strip())
        ]
        if valid_variants:
            bucket = merged.setdefault(canon, [])
            for v in valid_variants:
                if v not in bucket:
                    bucket.append(v)
    return merged


def build_auto_aliases(snapshot, model=None, base_url="http://127.0.0.1:11434",
                       min_singer_tracks=2):
    base_aliases = json.loads((ROOT / "aliases.json").read_text("utf8"))
    composers, singers = collect_db_counts(snapshot, min_singer_tracks=min_singer_tracks)
    out = {"composer": {}, "singer": {}}

    for role, name_counts in (("composer", composers), ("singer", singers)):
        base_known_keys = {}
        for canon, variants in base_aliases.get(role, {}).items():
            for v in [canon, *variants]:
                base_known_keys[key(v)] = canon

        # Names ordered most-frequent first so the most common spelling becomes canonical
        ordered_names = [n for n, _ in name_counts]
        canonicals = list(base_aliases.get(role, {}).keys())
        assigned_keys = set(base_known_keys.keys())

        for name in ordered_names:
            k = key(name)
            if k in assigned_keys:
                continue
            matched_canon = None
            for canon in canonicals:
                if is_spelling_variant(canon, name):
                    if model and not verify_pair_with_ollama(role, canon, name, model, base_url):
                        continue
                    matched_canon = canon
                    break
            if matched_canon:
                out[role].setdefault(matched_canon, []).append(name)
                assigned_keys.add(k)
            else:
                canonicals.append(name)
                assigned_keys.add(k)

    return out


def main():
    parser = argparse.ArgumentParser(description="Safely cluster artist spelling typos into aliases_auto.json.")
    parser.add_argument("--store", type=Path, default=ROOT / "ingest.sqlite3")
    parser.add_argument("--output", type=Path, default=ROOT / "aliases_auto.json")
    parser.add_argument("--model", default=None, help="Optional local Ollama model for pair verification")
    parser.add_argument("--llm-url", default="http://127.0.0.1:11434")
    parser.add_argument("--min-singer-tracks", type=int, default=2)
    args = parser.parse_args()

    store = IngestStore(args.store)
    snapshot = store.current_snapshot()
    result = build_auto_aliases(
        snapshot,
        model=args.model,
        base_url=args.llm_url,
        min_singer_tracks=args.min_singer_tracks,
    )
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result, ensure_ascii=False, indent=2), flush=True)


if __name__ == "__main__":
    main()
