"""Offline top-K audio similarity index builder and read-only runtime lookup.

Reuses the approved tamil_collection.py weights (45% MERT, 30% Essentia, 25% CLAP),
percentile fusion, album masking, and year adjustment. Publishes atomically with
previous-index rollback retention.
"""
import argparse
from contextlib import closing
import csv
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3

import numpy as np

from tamil_collection import MODELS, load, score_rows

SONG_WEIGHTS = (0.45, 0.30, 0.25)
DEFAULT_TOP_K = 100
INDEX_VERSION = 1


def _utc_now() -> str:
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


def build_index(
    collection_root: Path,
    output_path: Path,
    top_k: int = DEFAULT_TOP_K,
    validate_csv: Path | None = None,
) -> dict:
    """Build a versioned top-K SQLite similarity index and swap it into place atomically."""
    collection_root = Path(collection_root)
    output_path = Path(output_path)
    ready_path = collection_root / "ready.json"
    if not ready_path.is_file():
        raise FileNotFoundError(f"Missing {ready_path}")

    ready_bytes = ready_path.read_bytes()
    manifest_sha = hashlib.sha256(ready_bytes).hexdigest()
    tracks = json.loads(ready_bytes.decode("utf8"))
    if not tracks:
        raise ValueError("ready.json contains no tracks")

    items, groups, vec = [], [], [[], []]
    shas = []
    source_to_sha = {}
    skipped_missing = 0
    for t in tracks:
        sha = t["sha"]
        name = sha + ".json"
        feat_path = collection_root / "features-v1" / name
        model_paths = [collection_root / m / name for m in MODELS]
        if not feat_path.is_file() or not all(p.is_file() for p in model_paths):
            skipped_missing += 1
            continue
        data = load(feat_path)
        models = [load(p) for p in model_paths]
        items.append(t)
        shas.append(sha)
        source_to_sha[t["source"]] = sha
        groups.append(data["track"])
        for arr, m in zip(vec, models):
            arr.append(m["track"])

    if skipped_missing > 0:
        print(
            f"[audio-index] skipped {skipped_missing}/{len(tracks)} ready.json entries with missing feature/model files",
            flush=True,
        )
    if not items:
        return {
            "built_at": _utc_now(),
            "track_count": 0,
            "skipped_missing": skipped_missing,
            "index_rebuilt": False,
        }

    years = np.array([t.get("year") or t.get("release_year") or 0 for t in items])
    albums = np.array([t["album"].casefold() for t in items])
    vectors = [np.asarray(v) for v in vec]

    tmp_path = output_path.with_suffix(output_path.suffix + ".tmp")
    if tmp_path.exists():
        tmp_path.unlink()

    output_path.parent.mkdir(parents=True, exist_ok=True)
    top5_by_sha: dict[str, list[str]] = {}
    built_at = _utc_now()

    conn = sqlite3.connect(tmp_path)
    try:
        conn.execute("PRAGMA journal_mode=DELETE")
        conn.execute("PRAGMA synchronous=NORMAL")
        conn.executescript(
            """
            CREATE TABLE index_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE seed_neighbors (
                seed_sha TEXT NOT NULL,
                rank INTEGER NOT NULL,
                candidate_sha TEXT NOT NULL,
                score REAL NOT NULL,
                PRIMARY KEY (seed_sha, rank)
            ) WITHOUT ROWID;
            """
        )
        rows_batch = []
        for i, row in enumerate(score_rows(groups, vectors, albums, years, SONG_WEIGHTS)):
            seed_sha = shas[i]
            order = np.argsort(-row)
            seen = set()
            top5 = []
            rank = 0
            for j in order:
                if row[j] <= 0 or rank >= top_k:
                    break
                cand_sha = shas[j]
                if cand_sha == seed_sha or cand_sha in seen:
                    continue
                seen.add(cand_sha)
                rank += 1
                score_val = round(float(row[j]), 6)
                rows_batch.append((seed_sha, rank, cand_sha, score_val))
                if rank <= 5:
                    top5.append(cand_sha)
            top5_by_sha[seed_sha] = top5
            if len(rows_batch) >= 20000:
                conn.executemany(
                    "INSERT INTO seed_neighbors(seed_sha, rank, candidate_sha, score) VALUES (?, ?, ?, ?)",
                    rows_batch,
                )
                rows_batch.clear()
        if rows_batch:
            conn.executemany(
                "INSERT INTO seed_neighbors(seed_sha, rank, candidate_sha, score) VALUES (?, ?, ?, ?)",
                rows_batch,
            )

        meta = {
            "version": str(INDEX_VERSION),
            "built_at": built_at,
            "track_count": str(len(items)),
            "top_k": str(top_k),
            "weights": json.dumps(list(SONG_WEIGHTS)),
            "manifest_sha256": manifest_sha,
        }
        conn.executemany("INSERT INTO index_meta(key, value) VALUES (?, ?)", list(meta.items()))
        conn.commit()
    finally:
        conn.close()

    csv_checked = 0
    csv_mismatches = 0
    if validate_csv and Path(validate_csv).is_file():
        expected_top5: dict[str, list[str]] = {}
        with Path(validate_csv).open("r", encoding="utf-8-sig", newline="") as f:
            for rec in csv.DictReader(f):
                s_sha = source_to_sha.get(rec["seed_source"])
                m_sha = source_to_sha.get(rec["match_source"])
                if s_sha and m_sha:
                    expected_top5.setdefault(s_sha, []).append(m_sha)
        for s_sha, exp in expected_top5.items():
            csv_checked += 1
            if top5_by_sha.get(s_sha, [])[: len(exp)] != exp:
                csv_mismatches += 1
        if csv_mismatches > 0:
            tmp_path.unlink(missing_ok=True)
            raise ValueError(
                f"Top-5 parity check failed against {validate_csv}: "
                f"{csv_mismatches}/{csv_checked} seeds differed"
            )

    # Atomic swap with rollback backup
    backup_path = output_path.with_suffix(output_path.suffix + ".prev")
    if output_path.is_file():
        shutil.copy2(output_path, backup_path)
    os.replace(tmp_path, output_path)

    return {
        "version": INDEX_VERSION,
        "built_at": built_at,
        "track_count": len(items),
        "skipped_missing": skipped_missing,
        "index_rebuilt": True,
        "top_k": top_k,
        "manifest_sha256": manifest_sha,
        "csv_checked": csv_checked,
        "csv_mismatches": csv_mismatches,
        "output": str(output_path),
        "size_bytes": output_path.stat().st_size,
    }


class AudioSimilarityIndex:
    """Read-only runtime lookup over audio_index.sqlite3."""

    def __init__(self, db_path: Path):
        self.db_path = Path(db_path)
        self._meta_cache = None

    @property
    def available(self) -> bool:
        return self.db_path.is_file()

    def _connect(self):
        return sqlite3.connect(self.db_path.resolve().as_uri() + "?mode=ro", uri=True, timeout=5.0)

    def metadata(self) -> dict:
        if not self.available:
            return {}
        with closing(self._connect()) as conn:
            rows = conn.execute("SELECT key, value FROM index_meta").fetchall()
        return {k: v for k, v in rows}

    def has_seed(self, seed_sha: str) -> bool:
        if not self.available or not seed_sha:
            return False
        with closing(self._connect()) as conn:
            row = conn.execute(
                "SELECT 1 FROM seed_neighbors WHERE seed_sha = ? LIMIT 1",
                (seed_sha,),
            ).fetchone()
        return row is not None

    def indexed_shas(self) -> set[str]:
        if not self.available:
            return set()
        with closing(self._connect()) as conn:
            rows = conn.execute("SELECT DISTINCT seed_sha FROM seed_neighbors").fetchall()
        return {row[0] for row in rows if row and row[0]}

    def neighbors(self, seed_sha: str, limit: int = DEFAULT_TOP_K) -> list[tuple[str, float]]:
        if not self.available or not seed_sha:
            return []
        with closing(self._connect()) as conn:
            rows = conn.execute(
                "SELECT candidate_sha, score FROM seed_neighbors "
                "WHERE seed_sha = ? ORDER BY rank ASC LIMIT ?",
                (seed_sha, int(limit)),
            ).fetchall()
        return [(cand, float(score)) for cand, score in rows]


def main():
    here = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description="Build or inspect the offline audio similarity index.")
    parser.add_argument("action", choices=["build", "info"])
    parser.add_argument("--collection", type=Path, default=here / "tamil_collection")
    parser.add_argument("--output", type=Path, default=here / "audio_index.sqlite3")
    parser.add_argument("--top-k", type=int, default=DEFAULT_TOP_K)
    parser.add_argument("--validate-csv", type=Path, default=None)
    args = parser.parse_args()

    if args.action == "build":
        csv_path = args.validate_csv
        if csv_path is None and (args.collection / "songs.csv").is_file():
            csv_path = args.collection / "songs.csv"
        summary = build_index(args.collection, args.output, top_k=args.top_k, validate_csv=csv_path)
        print(json.dumps(summary, indent=2))
    else:
        idx = AudioSimilarityIndex(args.output)
        print(json.dumps({"available": idx.available, "meta": idx.metadata()}, indent=2))


if __name__ == "__main__":
    main()
