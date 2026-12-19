"""Generate private, offline-only listening sheets from a frozen audit."""
import argparse
import csv
import hashlib
import json
import random
import re
from collections import Counter, defaultdict

import numpy as np

from listening_set import HERE, MODELS, save

SEEDS = ("Hey Goodbye Nanba", "Pooparikka Neeyum", "Ninaithu Ninaithu",
         "Kavithai Arangerum Neram", "Thilothama", "Poove Vai Pesum Pothu",
         "Senthoora Poovey", "Aaraaro Aariraro Original", "Naan Yennanu",
         "Pudhu Vellai Mazhai")


def norm(s):
    return re.sub(r"[\W_]+", "", s.casefold())


def album(t):
    return norm(re.split(r"[([]", t["album"])[0])


def mapping(tracks, catalogue, root):
    ids = {t["id"]: t for t in catalogue}
    by_title = defaultdict(list)
    for c in catalogue:
        by_title[norm(c["title"])].append(c)
    for t in tracks:
        path = root.rstrip("/\\") + ("/" if root.startswith("/") else "\\")
        path += t["source"].replace("\\", "/") if root.startswith("/") else t["source"]
        token = "track_" + hashlib.sha256(path.encode()).hexdigest()
        possible = [c for c in by_title[norm(t["title"])] if album(c) == album(t)]
        close = [c for c in possible if c.get("seconds") and t.get("seconds")
                 and abs(c["seconds"] - t["seconds"]) <= 1]
        status = "missing"
        if token in ids:
            possible = [ids[token]]
            status = "path_match"
        elif possible:
            status = "ambiguous"
            if len(close) == 1 and not re.fullmatch("track[0-9]+", norm(t["title"])):
                status = "provisional"
                possible = close
        yield dict(source=t["source"], sha=t["sha"], status=status,
                   candidates=[{k: c.get(k) for k in ("id", "recording", "album", "seconds",
                                                       "composer", "singers")} for c in possible])


def shortlist(tracks, scores, seed, size=5):
    # Conservative ballot exclusions only. Never merge catalogue entries on text.
    titles = {norm(seed["title"])}
    groups = {seed["group"]}
    for j in np.argsort(-scores, kind="stable"):
        t = tracks[j]
        title = norm(t["title"])
        if (not title or title in titles or album(t) == album(seed) or t["group"] in groups
                or re.fullmatch("track[0-9]+", title) or "\\" in t["album"]):
            continue
        yield t, float(scores[j])
        groups.add(t["group"])
        titles.add(title)
        if len(titles) == size + 1:
            return


def render_sheet(out):
    with (out / "score_sheet.csv").open(encoding="utf-8-sig", newline="") as f:
        header, *rows = csv.reader(f)
    identity = hashlib.sha256(json.dumps([row[:7] for row in rows]).encode()).hexdigest()
    data = json.dumps(dict(id=identity, header=header, rows=rows, time=0), ensure_ascii=False)
    template = (HERE / "listening_template.html").read_text(encoding="utf8")
    (out / "listen.html").write_text(template.replace("__SHEET__", data.replace("<", "\\u003c")),
                                     encoding="utf8")


def build(folder, root, seeds=SEEDS):
    def load(name):
        return json.loads((folder / name).read_bytes())

    checks = load("checksums.json")
    for name in ("ready.json", "snapshot.json", "durations.json", "source-root.json",
                 *(m + ".npy" for m in MODELS)):
        if hashlib.sha256((folder / name).read_bytes()).hexdigest() != checks.get(
                "tamil_collection/" + name, checks.get(folder.relative_to(HERE).as_posix() + "/" + name)):
            raise ValueError("Frozen input changed: " + name)
    snapshot = load("snapshot.json")
    durations = load("durations.json")
    ready = load("ready.json")
    for t in ready:
        t["seconds"] = durations.get(t["sha"])
    links = list(mapping(ready, snapshot["tracks"], root or load("source-root.json")))
    counts = Counter(row["status"] for row in links)
    tracks = []
    for t, row in zip(ready, links):
        if t["sha"] in durations:
            t["group"] = (row["candidates"][0]["recording"]
                          if row["status"] in ("path_match", "provisional") else t["sha"])
            tracks.append(t)
    if list(durations) != [t["sha"] for t in tracks]:
        raise ValueError("vector order")
    indices = [next(i for i, t in enumerate(tracks) if t["title"] == title) for title in seeds]
    if len(set(indices)) != 10:
        raise ValueError("need ten distinct seeds")
    scores = {}
    for model in MODELS:
        matrix = np.load(folder / (model + ".npy"), allow_pickle=False)
        scores[model] = matrix[indices] @ matrix.T
    out = folder / "pilot"
    out.mkdir()
    save(out / "mapping.json", links)
    save(out / "coverage.json", dict(counts, availability="unknown", queue_enabled=False))
    (out / "listening_pack.py").write_bytes((HERE / "listening_pack.py").read_bytes())
    order = [list(MODELS), list(reversed(MODELS))] * 5
    random.Random(1457).shuffle(order)
    key, rows = [], []
    for n, i in enumerate(indices):
        seed = tracks[i]
        for letter, model in zip("AB", order[n]):
            picks = list(shortlist(tracks, scores[model][n], seed))
            if len(picks) != 5:
                raise ValueError("short ballot")
            for rank, (t, score) in enumerate(picks, 1):
                key.append(dict(session=n+1, arm=letter, rank=rank, seed=seed["sha"],
                                candidate=t["sha"], model=model, cosine=score))
                rows.append([n+1, seed["title"], seed["album"], letter, rank,
                             t["title"], t["album"], "", "", "", ""])
    save(out / "answer_key.json", key)
    with (out / "score_sheet.csv").open("x", encoding="utf-8-sig", newline="") as f:
        writer = csv.writer(f)
        writer.writerow(["session", "seed", "film", "list", "rank", "title", "album",
                         "keep_skip_unsure", "rediscovery", "wrong_version", "preferred_list_A_B_tie"])
        writer.writerows(rows)
    render_sheet(out)
    print(counts, len(rows), "suggestions")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=int)
    parser.add_argument("--playback-stopped", action="store_true", required=True)
    parser.add_argument("--catalogue-root", help="Engine-side Tamil path for offline ID hashing only")
    args = parser.parse_args()
    build(HERE / "listening_sets" / str(args.run), args.catalogue_root)
