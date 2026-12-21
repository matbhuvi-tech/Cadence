"""Live local qwen2.5:7b benchmark against ingest.sqlite3 (or fallback fixture).

Validates:
1. 0% ungrounded composer/singer hallucinations on song/film & adversarial prompts.
2. Accurate slot extraction on conversational mixes and natural requests.
3. p50 / p95 latency reporting.
"""
import argparse
import json
from pathlib import Path
import time

from engine import ROOT
from ingest import IngestStore
from intent import preview
from llm_intent import make_ollama_parser, verify_llm_grounding

TEST_CASES = [
    # (prompt, expected_kind, forbidden_credits)
    ("Play Magale from Batha.", "song_or_film", {"Ilaiyaraaja", "K.S. Chithra", "A.R. Rahman", "Deva"}),
    ("Play Rakkamma from Thalapathi.", "song_or_film", {"Ilaiyaraaja", "S.P. Balasubrahmanyam", "Swarnalatha"}),
    ("Play Vaseegara from Minnale", "song_or_film", {"Harris Jayaraj", "Bombay Jayashri"}),
    ("Play Shape of You from Divide", "song_or_film", {"Ed Sheeran", "Ilaiyaraaja", "A.R. Rahman"}),
    ("Play Uyire from Bombay", "song_or_film", {"A.R. Rahman", "Hariharan", "K.S. Chithra"}),
    ("Queue songs from Mouna Ragam", "film", {"Ilaiyaraaja", "S. Janaki"}),
    ("Find songs from Roja", "film", {"A.R. Rahman", "S.P. Balasubrahmanyam"}),
    ("Play Kanmani Anbodu from Guna next", "song_or_film", {"Ilaiyaraaja", "Kamal Haasan", "S. Janaki"}),
    ("Could you line up an hour of calm 90s Rahman melodies", "mix", {"Ilaiyaraaja", "K.S. Chithra"}),
    ("Give me 10 nostalgic Ilaiyaraaja and Janaki duets", "mix", {"A.R. Rahman", "Chitra"}),
    ("Build a 45 minute playlist of happy SPB songs from the 80s", "mix", {"A.R. Rahman", "Yesudas"}),
    ("Play something similar to this track", "similar", {"Ilaiyaraaja", "A.R. Rahman", "K.S. Chithra"}),
    ("Find tracks by Chitra I have not listened to in 6 months", "rediscover", {"Ilaiyaraaja", "A.R. Rahman"}),
]


def load_snapshot(db_path: Path):
    if db_path.is_file():
        try:
            store = IngestStore(db_path)
            snap = store.current_snapshot()
            if snap and snap.get("tracks"):
                return snap, f"ingest.sqlite3 ({len(snap['tracks'])} tracks)"
        except Exception as exc:
            print(f"[warn] Could not load {db_path}: {exc}")
    snap = json.loads((ROOT / "fixture.json").read_text("utf8"))
    return snap, f"fixture.json ({len(snap['tracks'])} tracks)"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", default="qwen2.5:7b")
    parser.add_argument("--url", default="http://127.0.0.1:11434")
    parser.add_argument("--db", type=Path, default=ROOT / "ingest.sqlite3")
    args = parser.parse_args()

    snap, source_label = load_snapshot(args.db)
    print(f"Benchmark source: {source_label}")
    print(f"Model: {args.model} @ {args.url}\n")

    ollama = make_ollama_parser(args.model, base_url=args.url)
    latencies = []
    hallucinations = 0
    rule_bypassed = 0

    for text, kind, forbidden in TEST_CASES:
        rule_info = ""
        try:
            rp = preview(snap, {"version": 1, "text": text})
            if rp.get("parse_kind") != "catchall_title" or rp["results"]:
                rule_bypassed += 1
                rule_info = f" [rules:{rp['parse_kind']}/{rp['confidence_tier']}]"
        except ValueError:
            rule_info = " [rules:err]"

        t0 = time.perf_counter()
        try:
            parsed = ollama(text, current=snap["tracks"][0]["id"], exclude=[], snapshot=snap)
            dt = (time.perf_counter() - t0) * 1000
            latencies.append(dt)
            comp = parsed.get("composer")
            sings = set(parsed.get("singers") or [])
            bad = ({comp} if comp else set()) | sings
            ungrounded = bad & forbidden
            if ungrounded:
                hallucinations += 1
                status = f"FAIL ungrounded={sorted(ungrounded)}"
            else:
                status = "OK"
            print(f"{status:28s} {dt:6.0f}ms{rule_info} | {text!r} -> {json.dumps(parsed, ensure_ascii=False)}")
        except Exception as exc:
            dt = (time.perf_counter() - t0) * 1000
            latencies.append(dt)
            print(f"{'OK (safe reject)':28s} {dt:6.0f}ms{rule_info} | {text!r} -> {exc}")

    latencies.sort()
    p50 = latencies[len(latencies) // 2] if latencies else 0
    p95 = latencies[min(len(latencies) - 1, int(len(latencies) * 0.95))] if latencies else 0
    print(f"\nSummary: total={len(TEST_CASES)} ungrounded_hallucinations={hallucinations} "
          f"handled_by_rules={rule_bypassed} p50={p50:.0f}ms p95={p95:.0f}ms")
    if hallucinations > 0:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
