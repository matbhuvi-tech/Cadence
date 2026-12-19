"""Recording identity reconciliation and runtime PGGB DSD edition resolution.

Joins analyzed audio tracks (from tamil_collection/ready.json) to live Cadence Core
catalogue tracks using privacy-preserving relative-path SHA-256 digests first, with
strict non-ambiguous duration/metadata verification when path digests are unavailable.
Links verified WAV <-> PGGB DSD editions into shared recording groups while preserving
distinct performances and keeping every playable edition independently selectable.
"""
from collections import defaultdict
import hashlib
import json
from pathlib import Path
import re
import unicodedata

DSD_FORMATS = frozenset({"DSD", "DSF", "DFF", "DSD64", "DSD128", "DSD256", "DSD512", "DSD1024"})
LOSSLESS_PCM_FORMATS = frozenset({"WAV", "FLAC", "AIFF", "AIF", "ALAC", "WV", "APE"})
PLACEHOLDER_SINGER_TOKENS = frozenset({
    "unknownartist",
    "unknown",
    "variousartists",
    "various",
    "alaiosai",
    "saregama",
    "pyramid",
    "rhythm",
    "thinkmusic",
    "sonymusic",
    "adityamusic",
    "lahari",
    "babyaudio",
    "starmusic",
    "avmaudio",
    "hitmusic",
    "bestaudio",
})


def sha256_rel_v1(rel_path: str) -> str:
    """Versioned relative-path digest matching src-tauri/src/core_runtime/rec_sync.rs."""
    clean = (rel_path or "").strip().replace("\\", "/").strip("/")
    if not clean:
        return ""
    return hashlib.sha256(("rel_v1:" + clean.lower()).encode("utf-8")).hexdigest()


def _norm_token(value: str | None) -> str:
    if not value:
        return ""
    text = unicodedata.normalize("NFC", value).casefold()
    return re.sub(r"\W+", "", text)


def strip_edition_tags(album: str | None) -> str:
    """Strip folder prefixes and parenthetical/bracketed edition markers such as (PGGB), (Sony), (OST)."""
    if not album:
        return ""
    leaf = album.replace("\\", "/").rstrip("/").split("/")[-1]
    base = re.split(r"[\(\[]", leaf)[0]
    base = re.sub(r"\s*-\s*(?:ep|single|ost|soundtrack|pggb|dsd)\b.*$", "", base, flags=re.IGNORECASE)
    return base.strip() or leaf.strip()


def strip_track_prefix(title: str | None) -> str:
    """Strip leading track numbers like '01 ', '03. ', or '06 - ' when followed by non-digit text."""
    if not title:
        return ""
    cleaned = re.sub(r"^\s*\d{1,3}[\s._-]+(?=\D)", "", title.strip())
    return cleaned.strip() or title.strip()


def track_identity_key(track: dict) -> tuple[str, str]:
    """Normalized (base_album, title) hint — never used alone to merge distinct performances."""
    album = strip_edition_tags(track.get("album") or track.get("film") or "")
    title = strip_track_prefix(track.get("title") or "")
    return (_norm_token(album), _norm_token(title))


def is_pggb_edition(track: dict) -> bool:
    for field in ("edition", "album", "film"):
        val = track.get(field)
        if isinstance(val, str) and "pggb" in val.casefold():
            return True
    return False


def is_dsd_track(track: dict) -> bool:
    fmt = (track.get("format") or "").strip().upper()
    if fmt:
        return fmt in DSD_FORMATS or fmt.startswith("DSD")
    # Fallback only when format column has not been synced yet
    return is_pggb_edition(track)


def _singers_conflict(a: dict, b: dict) -> bool:
    sa = {
        tok for s in (a.get("singers") or [])
        if (tok := _norm_token(s)) and tok not in PLACEHOLDER_SINGER_TOKENS
    }
    sb = {
        tok for s in (b.get("singers") or [])
        if (tok := _norm_token(s)) and tok not in PLACEHOLDER_SINGER_TOKENS
    }
    if sa and sb and sa.isdisjoint(sb):
        return True
    ca = _norm_token(a.get("composer"))
    cb = _norm_token(b.get("composer"))
    if ca and cb and ca != cb:
        return True
    return False


def _durations_compatible(sec_a: int | float | None, sec_b: int | float | None, tolerance: float = 2.0) -> bool:
    if sec_a is None or sec_b is None:
        return True
    return abs(float(sec_a) - float(sec_b)) <= tolerance


def _same_verified_recording(a: dict, b: dict) -> bool:
    """Return True only when two catalogue tracks represent alternate editions of the same recording."""
    if a["id"] == b["id"]:
        return True
    rec_a = (a.get("recording") or "").strip()
    rec_b = (b.get("recording") or "").strip()
    if rec_a and rec_a == rec_b and (rec_a.startswith("mb:") or rec_a.startswith("fp:")):
        return True

    # Must match normalized base album (or shared master_album_id) AND normalized title
    title_a = _norm_token(a.get("title"))
    title_b = _norm_token(b.get("title"))
    if not title_a or title_a != title_b:
        return False

    ma_a = (a.get("master_album_id") or "").strip()
    ma_b = (b.get("master_album_id") or "").strip()
    same_master = bool(ma_a and ma_a == ma_b)
    album_a = _norm_token(strip_edition_tags(a.get("album") or a.get("film") or ""))
    album_b = _norm_token(strip_edition_tags(b.get("album") or b.get("film") or ""))
    if not same_master and (not album_a or album_a != album_b):
        return False

    if not _durations_compatible(a.get("seconds"), b.get("seconds"), tolerance=2.0):
        return False
    if _singers_conflict(a, b):
        return False

    # Require distinct release or distinct format/edition so two distinct tracks on the same release aren't merged
    if a.get("release_id") and b.get("release_id") and a["release_id"] == b["release_id"]:
        if (a.get("format") or "").upper() == (b.get("format") or "").upper():
            return False
    return True


def build_recording_groups(tracks: list[dict]) -> dict:
    """Group alternate editions (e.g. WAV + PGGB DSD, or reissues) without merging distinct performances."""
    by_bucket: dict[tuple[str, str], list[dict]] = defaultdict(list)
    by_mb_fp: dict[str, list[dict]] = defaultdict(list)
    for t in tracks:
        rec = (t.get("recording") or "").strip()
        if rec.startswith("mb:") or rec.startswith("fp:"):
            by_mb_fp[rec].append(t)
        key = track_identity_key(t)
        if all(key):
            by_bucket[key].append(t)

    # Disjoint-set union over track indices
    id_to_idx = {t["id"]: idx for idx, t in enumerate(tracks)}
    parent = list(range(len(tracks)))

    def find(i: int) -> int:
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    def union(i: int, j: int) -> None:
        ri, rj = find(i), find(j)
        if ri != rj:
            if ri < rj:
                parent[rj] = ri
            else:
                parent[ri] = rj

    for group_list in by_mb_fp.values():
        if len(group_list) > 1:
            base = id_to_idx[group_list[0]["id"]]
            for other in group_list[1:]:
                union(base, id_to_idx[other["id"]])

    for bucket in by_bucket.values():
        if len(bucket) <= 1:
            continue
        for i in range(len(bucket)):
            for j in range(i + 1, len(bucket)):
                if _same_verified_recording(bucket[i], bucket[j]):
                    union(id_to_idx[bucket[i]["id"]], id_to_idx[bucket[j]["id"]])

    groups_by_root: dict[int, list[dict]] = defaultdict(list)
    for idx, t in enumerate(tracks):
        groups_by_root[find(idx)].append(t)

    track_to_group: dict[str, str] = {}
    group_to_tracks: dict[str, list[dict]] = {}
    dsd_linked_groups = 0

    for members in groups_by_root.values():
        members_sorted = sorted(members, key=lambda item: item["id"])
        group_id = "grp_" + hashlib.sha256(members_sorted[0]["id"].encode("utf-8")).hexdigest()[:16]
        group_to_tracks[group_id] = members_sorted
        has_dsd = any(is_dsd_track(m) for m in members_sorted)
        has_non_dsd = any(not is_dsd_track(m) for m in members_sorted)
        if has_dsd and has_non_dsd:
            dsd_linked_groups += 1
        for m in members_sorted:
            track_to_group[m["id"]] = group_id

    return {
        "track_to_group": track_to_group,
        "group_to_tracks": group_to_tracks,
        "dsd_linked_groups": dsd_linked_groups,
    }


def edition_sort_key(track: dict, prefer_dsd: bool = True) -> tuple:
    """Deterministic preference ranking among playable editions of a single recording group."""
    dsd = is_dsd_track(track)
    pggb = is_pggb_edition(track)
    fmt = (track.get("format") or "").strip().upper()
    lossless = fmt in LOSSLESS_PCM_FORMATS
    sample_rate = int(track.get("sample_rate") or 0)
    bit_depth = int(track.get("bit_depth") or 0)

    if prefer_dsd:
        if dsd and pggb:
            tier = 0
        elif dsd:
            tier = 1
        elif lossless:
            tier = 2
        else:
            tier = 3
    else:
        if not dsd and lossless:
            tier = 0
        elif not dsd:
            tier = 1
        else:
            tier = 2

    return (tier, -sample_rate, -bit_depth, track["id"])


def select_preferred_edition(
    group_tracks: list[dict],
    prefer_dsd: bool = True,
    available_ids: set[str] | None = None,
) -> dict | None:
    """Resolve the best playable edition for a recording group at runtime."""
    playable = [
        t for t in group_tracks
        if available_ids is None or t["id"] in available_ids
    ]
    if not playable:
        return None
    playable.sort(key=lambda t: edition_sort_key(t, prefer_dsd=prefer_dsd))
    return playable[0]


def reconcile_collection(
    ready_tracks: list[dict],
    snapshot: dict,
    durations_by_sha: dict[str, int | float] | None = None,
) -> dict:
    """Reconcile analyzed ready.json entries to live catalogue tracks and recording groups."""
    cat_tracks = snapshot.get("tracks") or []
    grouping = build_recording_groups(cat_tracks)
    track_to_group = grouping["track_to_group"]
    group_to_tracks = grouping["group_to_tracks"]

    by_id: dict[str, dict] = {ct["id"]: ct for ct in cat_tracks}
    by_digest: dict[str, list[dict]] = defaultdict(list)
    by_identity: dict[tuple[str, str], list[dict]] = defaultdict(list)
    by_title: dict[str, list[dict]] = defaultdict(list)
    for ct in cat_tracks:
        for field in ("collection_rel_sha256", "rel_path_sha256"):
            digest = ct.get(field)
            if isinstance(digest, str) and digest:
                by_digest[digest].append(ct)
        ident = track_identity_key(ct)
        if all(ident):
            by_identity[ident].append(ct)
        norm_title = _norm_token(strip_track_prefix(ct.get("title") or ""))
        if norm_title:
            by_title[norm_title].append(ct)

    sha_to_group: dict[str, str] = {}
    group_to_sha: dict[str, str] = {}
    track_id_to_sha: dict[str, str] = {}
    statuses: dict[str, str] = {}
    counts = {
        "total": len(ready_tracks),
        "matched_track_id": 0,
        "matched_exact_path": 0,
        "matched_unique_meta": 0,
        "matched_unique_title_dur": 0,
        "matched_dsd_pcm_twin": 0,
        "ambiguous": 0,
        "missing": 0,
        "dsd_linked_groups": grouping["dsd_linked_groups"],
    }

    def _bind_group(group_id: str, sha_val: str) -> None:
        sha_to_group.setdefault(sha_val, group_id)
        group_to_sha.setdefault(group_id, sha_val)
        for member in group_to_tracks[group_id]:
            track_id_to_sha.setdefault(member["id"], sha_val)

    def _bind_aliases(rt_item: dict, sha_val: str) -> None:
        for alias_tid in rt_item.get("alias_track_ids") or ():
            if isinstance(alias_tid, str) and alias_tid in by_id:
                _bind_group(track_to_group[alias_tid], sha_val)
        for alias_dig in rt_item.get("alias_rel_digests") or ():
            if isinstance(alias_dig, str) and alias_dig in by_digest:
                alias_groups = {track_to_group[ct["id"]] for ct in by_digest[alias_dig]}
                if len(alias_groups) == 1:
                    _bind_group(next(iter(alias_groups)), sha_val)

    for rt in ready_tracks:
        sha = rt["sha"]
        matched_group = None
        match_kind = None
        ready_dur = (durations_by_sha or {}).get(sha)
        if ready_dur is None:
            ready_dur = rt.get("seconds")

        # 0. Direct track_id match (e.g. tracks ingested via /v1/audio/chunks)
        rt_track_id = rt.get("track_id")
        if isinstance(rt_track_id, str) and rt_track_id in by_id:
            matched_group = track_to_group[rt_track_id]
            match_kind = "matched_track_id"

        # 1. Exact path-relative digest match
        if matched_group is None:
            cand_digests = [
                d for d in (
                    sha256_rel_v1(rt.get("source") or ""),
                    rt.get("rel_path_sha256") or "",
                    rt.get("collection_rel_sha256") or "",
                )
                if isinstance(d, str) and d
            ]
            digest_hits = [ct for d in cand_digests for ct in by_digest.get(d, ())]
            if digest_hits:
                groups = {track_to_group[ct["id"]] for ct in digest_hits}
                if len(groups) == 1:
                    matched_group = next(iter(groups))
                    match_kind = "matched_exact_path"
                else:
                    _bind_aliases(rt, sha)
                    statuses[sha] = "ambiguous"
                    counts["ambiguous"] += 1
                    continue

        # 2. Unique verified album/title + duration match (<= 2s)
        if matched_group is None:
            ident = track_identity_key(rt)
            cands = by_identity.get(ident, []) if all(ident) else []
            if ready_dur is not None:
                cands = [
                    ct for ct in cands
                    if ct.get("seconds") is None or abs(float(ct["seconds"]) - float(ready_dur)) <= 2.0
                ]
            groups = {track_to_group[ct["id"]] for ct in cands}
            if len(groups) == 1:
                matched_group = next(iter(groups))
                match_kind = "matched_unique_meta"
            elif len(groups) > 1:
                _bind_aliases(rt, sha)
                statuses[sha] = "ambiguous"
                counts["ambiguous"] += 1
                continue

        # 3. Strict unique title + duration match (<= 2s, >= 5 normalized chars)
        if matched_group is None:
            norm_title = _norm_token(strip_track_prefix(rt.get("title") or ""))
            if ready_dur is not None and len(norm_title) >= 5:
                title_cands = [
                    ct for ct in by_title.get(norm_title, [])
                    if ct.get("seconds") is not None and abs(float(ct["seconds"]) - float(ready_dur)) <= 2.0
                ]
                groups = {track_to_group[ct["id"]] for ct in title_cands}
                if len(groups) == 1:
                    matched_group = next(iter(groups))
                    match_kind = "matched_unique_title_dur"
                elif len(groups) > 1:
                    _bind_aliases(rt, sha)
                    statuses[sha] = "ambiguous"
                    counts["ambiguous"] += 1
                    continue

        if matched_group is None:
            _bind_aliases(rt, sha)
            statuses[sha] = "missing"
            counts["missing"] += 1
            continue

        sha_to_group[sha] = matched_group
        group_to_sha.setdefault(matched_group, sha)
        for member in group_to_tracks[matched_group]:
            track_id_to_sha.setdefault(member["id"], sha)
        _bind_aliases(rt, sha)
        statuses[sha] = match_kind
        counts[match_kind] += 1

    # Fallback: link remaining uncovered DSD tracks to a unique already-covered PCM twin.
    pcm_by_title: dict[str, list[dict]] = defaultdict(list)
    pcm_by_album: dict[str, list[dict]] = defaultdict(list)
    for ct in cat_tracks:
        if is_dsd_track(ct) or ct["id"] not in track_id_to_sha:
            continue
        if ct.get("seconds") is None:
            continue
        nt = _norm_token(strip_track_prefix(ct.get("title") or ""))
        if len(nt) >= 5:
            pcm_by_title[nt].append(ct)
        na = _norm_token(strip_edition_tags(ct.get("album") or ct.get("film") or ""))
        if na:
            pcm_by_album[na].append(ct)

    for dt in cat_tracks:
        if not is_dsd_track(dt) or dt["id"] in track_id_to_sha:
            continue
        dur = dt.get("seconds")
        if dur is None:
            continue
        matched_sha = None
        nt = _norm_token(strip_track_prefix(dt.get("title") or ""))
        if len(nt) >= 5:
            title_shas = {
                track_id_to_sha[ct["id"]]
                for ct in pcm_by_title.get(nt, ())
                if abs(float(ct["seconds"]) - float(dur)) <= 2.0
            }
            if len(title_shas) == 1:
                matched_sha = next(iter(title_shas))
        if matched_sha is None:
            na = _norm_token(strip_edition_tags(dt.get("album") or dt.get("film") or ""))
            if na:
                album_shas = {
                    track_id_to_sha[ct["id"]]
                    for ct in pcm_by_album.get(na, ())
                    if abs(float(ct["seconds"]) - float(dur)) <= 2.0
                }
                if len(album_shas) == 1:
                    matched_sha = next(iter(album_shas))
        if matched_sha is not None:
            _bind_group(track_to_group[dt["id"]], matched_sha)
            counts["matched_dsd_pcm_twin"] += 1

    return {
        "library": snapshot.get("library"),
        "generation": snapshot.get("generation"),
        "revision": snapshot.get("revision"),
        "counts": counts,
        "sha_to_group": sha_to_group,
        "group_to_sha": group_to_sha,
        "track_id_to_sha": track_id_to_sha,
        "track_to_group": track_to_group,
        "group_to_tracks": group_to_tracks,
        "statuses": statuses,
    }


def main():
    import argparse
    from ingest import IngestStore

    here = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description="Reconcile analyzed tracks against live synced catalogue.")
    parser.add_argument("--ready", type=Path, default=here / "tamil_collection" / "ready.json")
    parser.add_argument("--durations", type=Path, default=here / "listening_sets" / "2" / "durations.json")
    parser.add_argument("--store", type=Path, default=here / "ingest.sqlite3")
    args = parser.parse_args()

    ready = json.loads(args.ready.read_text(encoding="utf8"))
    durations = json.loads(args.durations.read_text(encoding="utf8")) if args.durations.is_file() else None
    store = IngestStore(args.store)
    snapshot = store.current_snapshot()
    report = reconcile_collection(ready, snapshot, durations_by_sha=durations)
    print(json.dumps({
        "library": report["library"],
        "generation": report["generation"],
        "revision": report["revision"],
        "counts": report["counts"],
    }, indent=2))


if __name__ == "__main__":
    main()
