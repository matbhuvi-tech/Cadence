"""Offline Milestone 1. Reads cached JSON and a local catalogue only."""
import argparse
from collections import Counter, defaultdict
from contextlib import closing
import hashlib
import json
import math
from pathlib import Path
import re
import sqlite3

from ingest import IngestStore

HERE = Path(__file__).resolve().parent
CACHE = HERE / "tamil_collection"
MODELS = {
    "mert-v1-95m": (768, "12af15fef9d0ac838c3f475bfbbf26d2060dd4f5"),
    "clap-music": (512, "a0b4534a14f58e20944452dff00a22a06ce629d1"),
}


def save(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, allow_nan=False, indent=2), encoding="utf8")


def validate(t, features, models):
    windows = t["windows"]
    parts = features["passages"]
    spans = windows + [[p["start"], p["end"]] for p in parts]
    if not windows or features["windows"] != windows or len(features["track"]) != len(windows):
        raise ValueError("window mismatch")
    seconds = len(features["voice"]) + 2  # essentia_pilot omits boundary seconds
    if any(not 0 <= a < b <= seconds + 1 for a, b in spans):
        raise ValueError("invalid interval")
    if any(not 0 <= v <= 1 for v in features["voice"] + [p["instrumental"] for p in parts]):
        raise ValueError("bad voice probability")
    for f in features["track"] + [p["features"] for p in parts]:
        values = [f[k] for k in ("bpm", "confidence", "strength", "onsets")]
        if len(f["timbre"]) != 24 or not all(map(math.isfinite, values + f["timbre"])):
            raise ValueError("invalid descriptors")
        if not f["key"] or f["mode"] not in ("major", "minor"):
            raise ValueError("invalid key")
    for name, (dim, revision) in MODELS.items():
        m = models[name]
        if m["preproc"] != "v1" or m["revision"] != revision:
            raise ValueError(name + " revision")
        if m["spans"] != spans or len(m["passages"]) != len(parts):
            raise ValueError(name + " alignment")
        for vector in [m["track"], *m["passages"]]:
            if len(vector) != dim or not math.isclose(math.hypot(*vector), 1, abs_tol=1e-5):
                raise ValueError(name + " invalid vector")
    return seconds


def audit(out):
    out.mkdir(parents=True)
    checksums = {}

    def read(path):
        raw = path.read_bytes()
        checksums[path.relative_to(HERE).as_posix()] = hashlib.sha256(raw).hexdigest()
        return raw

    for name in ("tamil_collection.py", "essentia_pilot.py", "audio_embed.py", "listening_set.py"):
        (out / name).write_bytes(read(HERE / name))
    for name in ("ready.json", "songs.csv", "interludes.csv", "source-root.json"):
        (out / name).write_bytes(read(CACHE / name))
    ready = json.loads((out / "ready.json").read_bytes())
    db = out / "catalogue.sqlite3"
    with closing(sqlite3.connect((HERE / "ingest.sqlite3").as_uri() + "?mode=ro", uri=True)) as src:
        with closing(sqlite3.connect(db)) as dst:
            src.backup(dst)
    store = IngestStore(db)
    snapshot = store.current_snapshot()
    save(out / "snapshot.json", snapshot)
    save(out / "freshness.json", store.freshness())
    valid, errors = {}, {}
    passages = 0
    import numpy as np
    vectors = {name: [] for name in MODELS}
    for t in ready:
        sha = t["sha"]
        if not re.fullmatch("[a-f0-9]{64}", sha) or sha in valid or sha in errors:
            raise ValueError("unsafe or duplicate manifest hash")
        try:
            data = {k: json.loads(read(CACHE / k / (sha + ".json"))) for k in ("features-v1", *MODELS)}
            f = data["features-v1"]
            valid[sha] = validate(t, f, data)
            for name in MODELS:
                vectors[name].append(data[name]["track"])
            passages += len(f["passages"])
        except (OSError, ValueError, KeyError, TypeError, OverflowError) as exc:
            errors[sha] = str(exc)
    save(out / "durations.json", valid)
    save(out / "quarantine.json", errors)
    for name in MODELS:
        np.save(out / name, np.asarray(vectors[name], dtype=np.float32))
        read(out / (name + ".npy"))
    for name in ("snapshot.json", "freshness.json", "durations.json", "quarantine.json"):
        read(out / name)
    save(out / "checksums.json", checksums)
    summary = dict(models=MODELS, preproc="v1", features="features-v1", ready=len(ready),
                   valid=len(valid), passages=passages, rejected=len(errors), catalogue=len(snapshot["tracks"]))
    save(out / "audit.json", summary)
    print(summary, Counter(errors.values()).most_common(4))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--playback-stopped", required=True, action="store_true",
                        help="Confirm stopped for 30 seconds and throughout this run")
    parser.add_argument("run", type=lambda s: int(s))
    audit(HERE / "listening_sets" / str(parser.parse_args().run))
