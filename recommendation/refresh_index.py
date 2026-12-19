"""One-command incremental refresh for newly added songs (offline, playback stopped).

1. Runs tamil_collection.py analyse --playback-stopped (incremental via progress.sqlite3;
   skips unchanged files and extracts Essentia + MERT + CLAP only for new/modified tracks).
2. Rebuilds and atomically swaps recommendation/audio_index.sqlite3 (retaining .prev backup).
3. Runs reconciliation against recommendation/ingest.sqlite3 and prints coverage stats.
"""
import argparse
import json
from pathlib import Path
import subprocess
import sys

from audio_index import DEFAULT_TOP_K, build_index
from ingest import IngestStore
from reconcile import reconcile_collection

HERE = Path(__file__).resolve().parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--playback-stopped",
        action="store_true",
        help="Confirm playback is stopped and cooldown elapsed before reading library files.",
    )
    parser.add_argument(
        "--skip-analyse",
        action="store_true",
        help="Skip extraction and only rebuild index + reconcile from existing ready.json.",
    )
    parser.add_argument("--source", type=str, default=None, help="Override Master Tamil source folder.")
    parser.add_argument("--collection", type=Path, default=HERE / "tamil_collection")
    parser.add_argument("--index", type=Path, default=HERE / "audio_index.sqlite3")
    parser.add_argument("--store", type=Path, default=HERE / "ingest.sqlite3")
    parser.add_argument("--top-k", type=int, default=DEFAULT_TOP_K)
    args = parser.parse_args()

    if not args.skip_analyse:
        if not args.playback_stopped:
            parser.error("Pass --playback-stopped to confirm playback is stopped, or --skip-analyse.")
        cmd = [sys.executable, str(HERE / "tamil_collection.py"), "analyse", "--playback-stopped"]
        if args.source:
            cmd.extend(["--source", args.source])
        print("[refresh] Running incremental extraction...", flush=True)
        subprocess.run(cmd, cwd=HERE, check=True)

    print("[refresh] Building and validating top-K audio similarity index...", flush=True)
    csv_path = args.collection / "songs.csv" if args.skip_analyse and (args.collection / "songs.csv").is_file() else None
    summary = build_index(args.collection, args.index, top_k=args.top_k, validate_csv=csv_path)
    print(json.dumps({"index": summary}, indent=2), flush=True)

    if args.store.is_file():
        ready = json.loads((args.collection / "ready.json").read_text(encoding="utf8"))
        durations_path = HERE / "listening_sets" / "2" / "durations.json"
        durations = json.loads(durations_path.read_text(encoding="utf8")) if durations_path.is_file() else None
        snapshot = IngestStore(args.store).current_snapshot()
        report = reconcile_collection(ready, snapshot, durations_by_sha=durations)
        print(json.dumps({"reconciliation": report["counts"]}, indent=2), flush=True)


if __name__ == "__main__":
    main()
