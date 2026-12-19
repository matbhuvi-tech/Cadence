"""Runtime More Like This resolver with recording-group deduplication and PGGB DSD preference.

Zero audio decoding, zero NAS disk I/O, and zero queue mutation.
"""
import json
from pathlib import Path

from audio_index import AudioSimilarityIndex, DEFAULT_TOP_K
from engine import handle as engine_handle
from reconcile import (
    _norm_token,
    build_recording_groups,
    is_dsd_track,
    is_pggb_edition,
    reconcile_collection,
    select_preferred_edition,
    strip_edition_tags,
)


def _format_candidate_with_reasons(
    chosen: dict,
    group_members: list[dict],
    score: float | None,
    base_reasons: list[str],
    prefer_dsd: bool,
    tag_dsd: bool = False,
) -> dict:
    has_non_dsd = any(not is_dsd_track(m) for m in group_members)
    dsd_upgraded = prefer_dsd and is_dsd_track(chosen) and has_non_dsd
    reasons = list(base_reasons)
    if dsd_upgraded:
        reasons.append("Preferred DSD edition")
    elif tag_dsd and is_dsd_track(chosen):
        reasons.append("DSD edition")
    return _format_track_result(chosen, score, reasons, dsd_upgraded)


def _extract_release_id(track: dict) -> str | None:
    rid = track.get("release_id")
    if isinstance(rid, str) and rid.strip():
        return rid.strip()
    rec = track.get("recording")
    if isinstance(rec, str) and rec.startswith("release_") and ":" in rec:
        prefix = rec.split(":", 1)[0].strip()
        return prefix or None
    return None


def _format_track_result(track: dict, score: float | None, reasons: list[str], preferred_dsd_used: bool) -> dict:
    fmt = (track.get("format") or "").strip().upper() or None
    out = {
        "id": track["id"],
        "title": track["title"],
        "album": track.get("album"),
        "composer": track.get("composer"),
        "singers": track.get("singers") or [],
        "release_id": _extract_release_id(track),
        "format": fmt,
        "edition": track.get("edition"),
        "sample_rate": track.get("sample_rate"),
        "bit_depth": track.get("bit_depth"),
        "seconds": track.get("seconds"),
        "reasons": list(reasons),
        "is_dsd": is_dsd_track(track),
        "is_pggb": is_pggb_edition(track),
        "preferred_dsd_used": preferred_dsd_used,
    }
    if score is not None:
        out["score"] = round(float(score), 4)
    return out


class MoreLikeThisResolver:
    """In-memory cached resolver connecting AudioSimilarityIndex to the live catalogue snapshot."""

    def __init__(
        self,
        index_path: Path | None = None,
        ready_path: Path | None = None,
        durations_path: Path | None = None,
    ):
        self.index = AudioSimilarityIndex(index_path) if index_path else None
        self.ready_path = Path(ready_path) if ready_path else None
        self.durations_path = Path(durations_path) if durations_path else None
        self._ready_cache = None
        self._ready_mtime = None
        self._durations_cache = None
        self._reconcile_key = None
        self._reconcile_cache = None

    def _load_ready(self) -> list[dict]:
        if not self.ready_path or not self.ready_path.is_file():
            return []
        st = self.ready_path.stat()
        mtime = (st.st_mtime_ns, st.st_size)
        if self._ready_cache is None or self._ready_mtime != mtime:
            self._ready_cache = json.loads(self.ready_path.read_text(encoding="utf8"))
            self._ready_mtime = mtime
            self._reconcile_cache = None
        return self._ready_cache

    def _load_durations(self) -> dict | None:
        if self._durations_cache is not None:
            return self._durations_cache
        if self.durations_path and self.durations_path.is_file():
            self._durations_cache = json.loads(self.durations_path.read_text(encoding="utf8"))
        return self._durations_cache

    def _get_reconciliation(self, snapshot: dict) -> dict:
        ready = self._load_ready()
        key = (
            snapshot.get("library"),
            snapshot.get("generation"),
            snapshot.get("revision"),
            self._ready_mtime,
            len(snapshot.get("tracks") or []),
        )
        if self._reconcile_key != key or self._reconcile_cache is None:
            if ready:
                self._reconcile_cache = reconcile_collection(
                    ready,
                    snapshot,
                    durations_by_sha=self._load_durations(),
                )
            else:
                grouping = build_recording_groups(snapshot.get("tracks") or [])
                self._reconcile_cache = {
                    "library": snapshot.get("library"),
                    "generation": snapshot.get("generation"),
                    "revision": snapshot.get("revision"),
                    "counts": {"total": 0, "dsd_linked_groups": grouping["dsd_linked_groups"]},
                    "sha_to_group": {},
                    "group_to_sha": {},
                    "track_id_to_sha": {},
                    "track_to_group": grouping["track_to_group"],
                    "group_to_tracks": grouping["group_to_tracks"],
                    "statuses": {},
                }
            self._reconcile_key = key
        return self._reconcile_cache

    def preview_similar(self, snapshot: dict, request: dict) -> dict:
        """Serve a More Like This preview without mutating the queue."""
        if not isinstance(request, dict) or request.get("version") != 1:
            raise ValueError("Expected a v1 request")
        expected_library = request.get("library")
        if expected_library is not None:
            if not isinstance(expected_library, str) or expected_library != snapshot.get("library"):
                raise ValueError("Library mismatch. Pair again.")

        seed_id = request.get("seed")
        if not isinstance(seed_id, str) or not seed_id.strip():
            raise ValueError("Missing seed")
        seed_id = seed_id.strip()

        limit = request.get("limit", 5)
        if type(limit) is not int or not (1 <= limit <= 50):
            raise ValueError("Expected track limit between 1 and 50")

        exclude = request.get("exclude") or []
        if not isinstance(exclude, list) or not all(isinstance(x, str) and x for x in exclude):
            raise ValueError("Invalid exclude")

        prefer_dsd = request.get("prefer_dsd", True)
        if type(prefer_dsd) is not bool:
            raise ValueError("Expected boolean prefer_dsd")

        tracks_by_id = {t["id"]: t for t in snapshot.get("tracks") or []}
        seed_track = tracks_by_id.get(seed_id)
        if not seed_track:
            raise ValueError("Unknown seed")

        rec = self._get_reconciliation(snapshot)
        track_to_group = rec["track_to_group"]
        group_to_tracks = rec["group_to_tracks"]
        sha_to_group = rec["sha_to_group"]
        track_id_to_sha = rec["track_id_to_sha"]

        seed_group = track_to_group[seed_id]
        seed_base_album = _norm_token(
            strip_edition_tags(seed_track.get("album") or seed_track.get("film") or "")
        )
        blocked_groups = {seed_group}
        for eid in exclude:
            if eid in track_to_group:
                blocked_groups.add(track_to_group[eid])
        seen_albums = {seed_base_album} if seed_base_album else set()

        meta = {k: snapshot[k] for k in ("version", "library", "generation", "revision", "as_of")}
        seed_summary = {
            "id": seed_track["id"],
            "title": seed_track["title"],
            "album": seed_track.get("album"),
            "composer": seed_track.get("composer"),
            "release_id": _extract_release_id(seed_track),
            "format": (seed_track.get("format") or "").strip().upper() or None,
        }

        seed_sha = track_id_to_sha.get(seed_id)
        results = []
        ranking_source = "metadata_fallback"
        notice = None

        if self.index and self.index.available and seed_sha:
            neighbors = self.index.neighbors(seed_sha, limit=DEFAULT_TOP_K)
            if neighbors:
                ranking_source = "audio_index_v1"
                deferred = []
                for cand_sha, score in neighbors:
                    if len(results) >= limit:
                        break
                    cand_group = sha_to_group.get(cand_sha)
                    if not cand_group or cand_group in blocked_groups:
                        continue
                    group_members = group_to_tracks.get(cand_group) or []
                    chosen = select_preferred_edition(group_members, prefer_dsd=prefer_dsd)
                    if not chosen:
                        continue
                    cand_album = _norm_token(
                        strip_edition_tags(chosen.get("album") or chosen.get("film") or "")
                    )
                    if seed_base_album and cand_album == seed_base_album:
                        continue
                    if cand_album and cand_album in seen_albums:
                        deferred.append((cand_group, group_members, chosen, score))
                        continue
                    blocked_groups.add(cand_group)
                    if cand_album:
                        seen_albums.add(cand_album)
                    results.append(
                        _format_candidate_with_reasons(
                            chosen, group_members, score, ["Acoustic match"], prefer_dsd, tag_dsd=True
                        )
                    )
                for cand_group, group_members, chosen, score in deferred:
                    if len(results) >= limit:
                        break
                    if cand_group in blocked_groups:
                        continue
                    blocked_groups.add(cand_group)
                    results.append(
                        _format_candidate_with_reasons(
                            chosen, group_members, score, ["Acoustic match"], prefer_dsd, tag_dsd=True
                        )
                    )

        if not results:
            # Metadata fallback when audio index lacks coverage for this seed
            ranking_source = "metadata_fallback"
            notice = "Audio similarity is not yet indexed for this track. Showing metadata matches."
            fallback_req = {
                "version": 1,
                "mode": "similar",
                "seed": seed_id,
                "exclude": list(exclude),
                "limit": max(limit * 10, 50),
            }
            meta_resp = engine_handle(snapshot, fallback_req)
            deferred_meta = []
            for item in meta_resp.get("results") or []:
                if len(results) >= limit:
                    break
                tid = item["id"]
                cand_group = track_to_group.get(tid)
                if not cand_group or cand_group in blocked_groups:
                    continue
                group_members = group_to_tracks.get(cand_group) or []
                chosen = select_preferred_edition(group_members, prefer_dsd=prefer_dsd)
                if not chosen:
                    continue
                cand_album = _norm_token(
                    strip_edition_tags(chosen.get("album") or chosen.get("film") or "")
                )
                if seed_base_album and cand_album == seed_base_album:
                    continue
                if cand_album and cand_album in seen_albums:
                    deferred_meta.append((cand_group, group_members, chosen, item))
                    continue
                blocked_groups.add(cand_group)
                if cand_album:
                    seen_albums.add(cand_album)
                results.append(
                    _format_candidate_with_reasons(
                        chosen,
                        group_members,
                        item.get("score"),
                        item.get("reasons") or ["Catalogue match"],
                        prefer_dsd,
                    )
                )
            for cand_group, group_members, chosen, item in deferred_meta:
                if len(results) >= limit:
                    break
                if cand_group in blocked_groups:
                    continue
                blocked_groups.add(cand_group)
                results.append(
                    _format_candidate_with_reasons(
                        chosen,
                        group_members,
                        item.get("score"),
                        item.get("reasons") or ["Catalogue match"],
                        prefer_dsd,
                    )
                )

        known_seconds = sum(int(r.get("seconds") or 0) for r in results)
        out = {
            **meta,
            "interpretation": {
                "mode": "similar",
                "seed": seed_id,
                "limit": limit,
                "prefer_dsd": prefer_dsd,
                "exclude": list(exclude),
            },
            "seed_track": seed_summary,
            "results": results,
            "known_seconds": known_seconds,
            "ranking_source": ranking_source,
            "alternatives": [],
        }
        if notice:
            out["notice"] = notice
        if not results:
            out["suggestion"] = "No related songs available for this track right now."
        return out

    def missing_tracks(self, snapshot: dict, exclude_track_ids: set[str] | None = None) -> dict:
        """Return catalogue track IDs that currently lack acoustic similarity coverage."""
        tracks = snapshot.get("tracks") or []
        excluded = set(exclude_track_ids or ())
        rec = self._get_reconciliation(snapshot)
        track_id_to_sha = rec["track_id_to_sha"]
        indexed = self.index.indexed_shas() if (self.index and self.index.available) else set()

        covered_count = 0
        missing_ids = []
        for t in tracks:
            tid = t["id"]
            sha = track_id_to_sha.get(tid)
            if sha and sha in indexed:
                covered_count += 1
            elif tid not in excluded:
                missing_ids.append(tid)

        return {
            "library": snapshot.get("library"),
            "generation": snapshot.get("generation"),
            "revision": snapshot.get("revision"),
            "total_tracks": len(tracks),
            "covered_count": covered_count,
            "missing_count": len(missing_ids),
            "missing_track_ids": missing_ids,
        }
