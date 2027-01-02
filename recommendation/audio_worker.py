"""Out-of-process Phase 5 GPU extraction worker with Whisper/Qwen priority coordination.

Runs Essentia (CPU/WSL) + MERT and CLAP sequentially outside server.py's event loop, yields
between bounded jobs, unloads extractor VRAM immediately whenever interactive Whisper or Qwen
is active or VRAM headroom drops below threshold, updates ready.json, and atomically rebuilds
audio_index.sqlite3.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import sqlite3
import subprocess
import sys
import time
import wave

import numpy as np

from audio_embed import (
    ClapExtractor,
    EmbeddingStore,
    MertExtractor,
    PREPROC_VERSION,
    decode_audio_mono,
    extract_track_with_extractor,
    l2_normalize,
    select_excerpt_intervals,
    trim_silence_bounds,
)
from audio_index import DEFAULT_TOP_K, build_index
from audio_stage import AudioStageStore
from engine import ROOT
from gpu_coord import DEFAULT_MIN_FREE_VRAM_MIB, GpuCoordinator
from ingest import IngestStore
from server import isolate

DSD_EXTENSIONS = frozenset({"dsf", "dff"})


def _is_sqlite_lock_error(exc: BaseException) -> bool:
    if not isinstance(exc, sqlite3.OperationalError):
        return False
    msg = str(exc).lower()
    return "locked" in msg or "busy" in msg


def reconcile_transient_failures(embed_store: EmbeddingStore, stage_store: AudioStageStore) -> int:
    """Clear structured transient failures and their staging receipts so Playback Engine can re-upload them."""
    entries = embed_store.pop_transient_failures()
    if not entries:
        return 0
    grouped: dict[tuple[str, str], list[str]] = {}
    for lib, gen, tid in entries:
        grouped.setdefault((lib, gen), []).append(tid)
    for (lib, gen), tids in grouped.items():
        stage_store.clear_receipts_for_tracks(
            tids,
            library=lib or None,
            generation=gen or None,
        )
    print(f"[audio-worker] cleared {len(entries)} transient failure entries for retry", flush=True)
    return len(entries)


def _atomic_write_json(path: Path, value) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + ".tmp")
    with tmp.open("w", encoding="utf8") as fh:
        json.dump(value, fh, allow_nan=False)
        fh.flush()
        os.fsync(fh.fileno())
    os.replace(tmp, path)


def _read_json(path: Path):
    return json.loads(path.read_text(encoding="utf8"))


def _default_essentia_runner(collection_root: Path, essentia_script: Path | None = None) -> None:
    col = collection_root.resolve()
    script_path = (essentia_script or (ROOT / "essentia_pilot.py")).resolve()
    if sys.platform.startswith("linux"):
        env = os.environ.copy()
        env.update(TF_CPP_MIN_LOG_LEVEL="3", TF_NUM_INTRAOP_THREADS="1",
                   TF_NUM_INTEROP_THREADS="1", OPENBLAS_NUM_THREADS="1")
        subprocess.run(
            [env.get("CADENCE_ESSENTIA_PYTHON", sys.executable), str(script_path), str(col)],
            cwd=script_path.parent, env=env, check=True,
        )
        return
    script_dir = script_path.parent
    if col.parent == ROOT.resolve() and script_dir == ROOT.resolve():
        arg = shlex.quote(col.name)
        cmd = (
            "TF_CPP_MIN_LOG_LEVEL=3 TF_NUM_INTRAOP_THREADS=4 TF_NUM_INTEROP_THREADS=1 "
            f"OPENBLAS_NUM_THREADS=1 ~/.cadence-essentia/bin/python essentia_pilot.py {arg}"
        )
        cwd = ROOT
    else:
        col_wsl = f"$(wslpath -u {shlex.quote(str(col))})"
        script_dir_wsl = f"$(wslpath -u {shlex.quote(str(script_dir))})"
        script_wsl = f"$(wslpath -u {shlex.quote(str(script_path))})"
        cmd = (
            "TF_CPP_MIN_LOG_LEVEL=3 TF_NUM_INTRAOP_THREADS=4 TF_NUM_INTEROP_THREADS=1 "
            f"OPENBLAS_NUM_THREADS=1 PYTHONPATH={script_dir_wsl} "
            f"~/.cadence-essentia/bin/python {script_wsl} {col_wsl}"
        )
        cwd = script_dir
    subprocess.run(
        [
            "wsl",
            "-d",
            "Ubuntu-24.04",
            "--",
            "bash",
            "-lc",
            cmd,
        ],
        cwd=cwd,
        check=True,
    )


def _write_pcm16_wav(samples_mono: np.ndarray, sample_rate: int, out_path: Path) -> str:
    clipped = np.clip(np.asarray(samples_mono, dtype=np.float32), -1.0, 1.0)
    pcm = (clipped * 32767.0).astype("<i2").tobytes()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(out_path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(int(sample_rate))
        wf.writeframes(pcm)
    with out_path.open("rb") as fh:
        return hashlib.file_digest(fh, "sha256").hexdigest()


def _valid_collection_outputs(collection_root: Path, sha: str, models: tuple[str, ...]) -> bool:
    feat_path = collection_root / "features-v1" / f"{sha}.json"
    if not feat_path.is_file():
        return False
    try:
        feat = _read_json(feat_path)
        if not feat.get("windows") or not feat.get("track"):
            return False
        for m_id in models:
            m_path = collection_root / m_id / f"{sha}.json"
            if not m_path.is_file():
                return False
            m_data = _read_json(m_path)
            if not m_data.get("track"):
                return False
        return True
    except (OSError, ValueError, KeyError, TypeError):
        return False


def _merge_ready_entries(
    ready_path: Path,
    new_entries: list[dict],
    aliases_by_sha: dict[str, dict],
) -> bool:
    existing = _read_json(ready_path) if ready_path.is_file() else []
    by_sha = {item["sha"]: item for item in existing if isinstance(item, dict) and item.get("sha")}
    changed = False

    for entry in new_entries:
        sha = entry["sha"]
        if sha not in by_sha:
            existing.append(entry)
            by_sha[sha] = entry
            changed = True
        else:
            cur = by_sha[sha]
            if not cur.get("track_id") and entry.get("track_id"):
                cur["track_id"] = entry["track_id"]
                changed = True

    for sha, alias_info in aliases_by_sha.items():
        cur = by_sha.get(sha)
        if not cur:
            continue
        for field in ("alias_track_ids", "alias_rel_digests"):
            vals = alias_info.get(field) or []
            if not vals:
                continue
            cur_list = cur.setdefault(field, [])
            for val in vals:
                if val and val not in cur_list:
                    cur_list.append(val)
                    changed = True

    if changed:
        _atomic_write_json(ready_path, existing)
    return changed


def _make_extractor(model_key, model_path=None, device="cuda", local_files_only=True):
    if model_key == "mert-v1-95m":
        return MertExtractor(model_path=model_path, device=device, local_files_only=local_files_only)
    if model_key == "clap-music":
        return ClapExtractor(model_path=model_path, device=device, local_files_only=local_files_only)
    raise ValueError(f"Unsupported extractor model: {model_key}")


def _run_collection_pass(
    *,
    verified: list[dict],
    stage_store: AudioStageStore,
    embed_store: EmbeddingStore,
    gpu_coord: GpuCoordinator,
    collection_root: Path,
    index_path: Path | None,
    ingest_store: IngestStore | None,
    models: tuple[str, ...],
    model_paths: dict,
    device: str,
    local_files_only: bool,
    purge_after_all: bool,
    extractor_factory,
    essentia_runner,
    rebuild_index: bool = True,
) -> dict:
    collection_root = Path(collection_root)
    for sub in ("audio", "meta", "features-v1", *models):
        (collection_root / sub).mkdir(parents=True, exist_ok=True)
    voice_dst = collection_root / "voice.pb"
    voice_src = ROOT / "tamil60" / "voice.pb"
    if not voice_dst.is_file() and voice_src.is_file():
        shutil.copyfile(voice_src, voice_dst)

    cat_by_id = {}
    if ingest_store is not None:
        snap = ingest_store.current_snapshot()
        cat_by_id = {t["id"]: t for t in (snap.get("tracks") or [])}

    stats = {
        "processed": 0,
        "skipped_cached": 0,
        "aliased": 0,
        "added": 0,
        "yielded": 0,
        "failed": 0,
        "purged": 0,
        "index_rebuilt": False,
    }
    aliases_by_sha: dict[str, dict] = {}
    pending_items: list[dict] = []

    def _record_alias(sha_val: str, tid: str) -> None:
        info = aliases_by_sha.setdefault(sha_val, {"alias_track_ids": [], "alias_rel_digests": []})
        if tid not in info["alias_track_ids"]:
            info["alias_track_ids"].append(tid)
        cat = cat_by_id.get(tid) or {}
        for field in ("rel_path_sha256", "collection_rel_sha256"):
            dig = cat.get(field)
            if isinstance(dig, str) and dig and dig not in info["alias_rel_digests"]:
                info["alias_rel_digests"].append(dig)

    # 1. Reuse already-extracted embeddings (duplicate content fast path).
    for item in verified:
        sha = item["file_sha256"]
        tid = item["track_id"]
        if _valid_collection_outputs(collection_root, sha, models):
            _record_alias(sha, tid)
            stats["skipped_cached"] += 1
            stats["aliased"] += 1
            if purge_after_all and stage_store.purge_verified_audio(
                item["library"], item["generation"], tid, item["file_rev"]
            ):
                stats["purged"] += 1
        else:
            pending_items.append(item)

    # 2. Decode, validate, and run Essentia for tracks missing features-v1.
    prepared: list[dict] = []
    temp_dsd_wavs: list[Path] = []
    try:
        for item in pending_items:
            sha = item["file_sha256"]
            tid = item["track_id"]
            staging_path = Path(item["staging_path"])
            cat = cat_by_id.get(tid) or {}
            ext = (item.get("file_ext") or staging_path.suffix.lstrip(".") or "bin").lower()
            meta_path = collection_root / "meta" / f"{sha}.json"
            feat_path = collection_root / "features-v1" / f"{sha}.json"

            try:
                audio_path = staging_path
                dsd_wav_sha = None
                if ext in DSD_EXTENSIONS:
                    # Single-pass DSD decode to 48 kHz mono PCM WAV reused by windowing, Essentia, MERT, and CLAP.
                    y48 = decode_audio_mono(staging_path, 48000)
                    raw_tmp = collection_root / "audio" / f"{sha}.dsd48.tmp.wav"
                    dsd_wav_sha = _write_pcm16_wav(y48, 48000, raw_tmp)
                    dsd_wav = collection_root / "audio" / f"{dsd_wav_sha}.wav"
                    os.replace(raw_tmp, dsd_wav)
                    temp_dsd_wavs.append(dsd_wav)
                    audio_path = dsd_wav

                if meta_path.is_file():
                    meta_obj = _read_json(meta_path)
                    windows = meta_obj["windows"]
                else:
                    y24 = decode_audio_mono(audio_path, 24000)
                    if len(y24) < 8 * 24000 or not np.isfinite(y24).all() or not np.any(y24):
                        raise ValueError("Silent, invalid or under eight seconds")
                    spans24 = select_excerpt_intervals(*trim_silence_bounds(y24, 24000))
                    if not spans24 or spans24[0][2] - spans24[0][1] < 8.0:
                        raise ValueError("Insufficient active audio")
                    windows = [[s[1], s[2]] for s in spans24]
                    meta_obj = {
                        "sha": sha,
                        "track_id": tid,
                        "source": f"staged/{tid}.{ext}",
                        "title": cat.get("title") or tid,
                        "album": str(cat.get("album") or cat.get("film") or ""),
                        "year": cat.get("year"),
                        "release_year": cat.get("release_year"),
                        "seconds": cat.get("seconds"),
                        "windows": windows,
                    }
                    if cat.get("rel_path_sha256"):
                        meta_obj["rel_path_sha256"] = cat["rel_path_sha256"]
                    if cat.get("collection_rel_sha256"):
                        meta_obj["collection_rel_sha256"] = cat["collection_rel_sha256"]
                    _atomic_write_json(meta_path, meta_obj)

                if not feat_path.is_file() or _read_json(feat_path).get("windows") != windows:
                    temp_audio = None
                    try:
                        if ext in DSD_EXTENSIONS and dsd_wav_sha is not None:
                            input_item = dict(meta_obj, sha=dsd_wav_sha, file=audio_path.name)
                            _atomic_write_json(collection_root / "input.json", [input_item])
                            essentia_runner(collection_root)
                            wav_feat = collection_root / "features-v1" / f"{dsd_wav_sha}.json"
                            if not wav_feat.is_file():
                                raise RuntimeError("Essentia did not emit features for DSD temp WAV")
                            os.replace(wav_feat, feat_path)
                        else:
                            temp_audio = collection_root / "audio" / f"{sha}.{ext}"
                            if not temp_audio.is_file():
                                try:
                                    os.link(staging_path, temp_audio)
                                except OSError:
                                    shutil.copyfile(staging_path, temp_audio)
                            input_item = dict(meta_obj, file=temp_audio.name)
                            _atomic_write_json(collection_root / "input.json", [input_item])
                            essentia_runner(collection_root)
                    finally:
                        if temp_audio is not None:
                            temp_audio.unlink(missing_ok=True)

                feat_data = _read_json(feat_path)
                passage_spans = [[p["start"], p["end"]] for p in feat_data.get("passages") or []]
                spans = windows + passage_spans
                prepared.append({
                    "item": item,
                    "audio_path": str(audio_path),
                    "meta": meta_obj,
                    "windows": windows,
                    "spans": spans,
                })
            except Exception as exc:
                if _is_sqlite_lock_error(exc):
                    print(
                        f"[audio-worker] transient SQLite lock during prep for {tid} (will retry): {exc}",
                        flush=True,
                    )
                    stats["yielded"] += 1
                    continue
                msg = str(exc)
                if isinstance(exc, FileNotFoundError):
                    embed_store.record_failure(
                        audio_sha256=sha,
                        track_id=tid,
                        model_id="essentia",
                        error_kind="missing_staged_file",
                        error_message=msg,
                        preproc_version=PREPROC_VERSION,
                        library=item["library"],
                        generation=item["generation"],
                    )
                    stage_store.discard_failed_audio(
                        item["library"], item["generation"], tid, item["file_rev"]
                    )
                    stats["failed"] += 1
                    continue
                kind = (
                    "silent_or_short"
                    if "eight seconds" in msg or "Insufficient active audio" in msg
                    else "unsupported_format"
                    if "stream" in msg.lower()
                    else "decode_or_extract_error"
                )
                embed_store.record_failure(
                    audio_sha256=sha,
                    track_id=tid,
                    model_id="essentia",
                    error_kind=kind,
                    error_message=msg,
                    preproc_version=PREPROC_VERSION,
                    library=item["library"],
                    generation=item["generation"],
                )
                stats["failed"] += 1
                if purge_after_all:
                    stage_store.purge_verified_audio(
                        item["library"], item["generation"], tid, item["file_rev"]
                    )

        # 3. Sequential MERT and CLAP extraction under GPU priority coordination.
        completed_models = {p["item"]["file_sha256"]: set() for p in prepared}
        for model_key in models:
            extractor = extractor_factory(
                model_key,
                model_path=model_paths.get(model_key),
                device=device,
                local_files_only=local_files_only,
            )
            try:
                for prep in prepared:
                    item = prep["item"]
                    sha = item["file_sha256"]
                    tid = item["track_id"]
                    windows = prep["windows"]
                    spans = prep["spans"]
                    model_file = collection_root / model_key / f"{sha}.json"

                    if model_file.is_file():
                        try:
                            existing_vec = _read_json(model_file)
                            if existing_vec.get("spans") == spans and existing_vec.get("track"):
                                completed_models[sha].add(model_key)
                                stats["skipped_cached"] += 1
                                continue
                        except (OSError, ValueError):
                            pass

                    allowed, _reason = gpu_coord.can_admit_extraction(
                        require_cuda_headroom=(device == "cuda")
                    )
                    if not allowed:
                        extractor.unload()
                        stats["yielded"] += 1
                        break

                    if extractor.model is None:
                        extractor.load()

                    try:
                        labeled_spans = [(str(j), float(a), float(b)) for j, (a, b) in enumerate(spans)]
                        _, rr, _ = extract_track_with_extractor(
                            prep["audio_path"], extractor, intervals=labeled_spans
                        )
                        vecs = np.stack([r[3] for r in rr])
                        if len(vecs) != len(spans):
                            raise ValueError("Invalid excerpt embedding count")
                        n_win = len(windows)
                        track_vec = l2_normalize(vecs[:n_win].mean(axis=0))
                        passage_vecs = vecs[n_win:]
                        _atomic_write_json(
                            model_file,
                            {
                                "track": track_vec.tolist(),
                                "passages": passage_vecs.tolist(),
                                "revision": extractor.model_revision,
                                "spans": spans,
                                "preproc": PREPROC_VERSION,
                            },
                        )
                        embed_store.save_track_embeddings(
                            library=item["library"],
                            generation=item["generation"],
                            track_id=tid,
                            audio_sha256=sha,
                            model_id=model_key,
                            model_revision=extractor.model_revision,
                            excerpts=rr[:n_win],
                            aggregate_vec=track_vec,
                            preproc_version=PREPROC_VERSION,
                        )
                        completed_models[sha].add(model_key)
                        stats["processed"] += 1
                    except Exception as exc:
                        if _is_sqlite_lock_error(exc):
                            print(
                                f"[audio-worker] transient SQLite lock for {tid} ({model_key}, will retry): {exc}",
                                flush=True,
                            )
                            stats["yielded"] += 1
                            continue
                        msg = str(exc)
                        if isinstance(exc, FileNotFoundError):
                            embed_store.record_failure(
                                audio_sha256=sha,
                                track_id=tid,
                                model_id=model_key,
                                error_kind="missing_staged_file",
                                error_message=msg,
                                preproc_version=PREPROC_VERSION,
                                library=item["library"],
                                generation=item["generation"],
                            )
                            stage_store.discard_failed_audio(
                                item["library"], item["generation"], tid, item["file_rev"]
                            )
                            stats["failed"] += 1
                            continue
                        kind = "unsupported_format" if "stream" in msg.lower() else "decode_or_extract_error"
                        embed_store.record_failure(
                            audio_sha256=sha,
                            track_id=tid,
                            model_id=model_key,
                            error_kind=kind,
                            error_message=msg,
                            preproc_version=PREPROC_VERSION,
                            library=item["library"],
                            generation=item["generation"],
                        )
                        stats["failed"] += 1
            finally:
                extractor.unload()

            if stats["yielded"] > 0:
                break

        # 4. Update ready.json, purge completed audio, and atomically rebuild audio_index.sqlite3.
        new_ready_entries = []
        required = set(models)
        for prep in prepared:
            item = prep["item"]
            sha = item["file_sha256"]
            if required.issubset(completed_models.get(sha, set())) and _valid_collection_outputs(
                collection_root, sha, models
            ):
                new_ready_entries.append(prep["meta"])
                if purge_after_all and stage_store.purge_verified_audio(
                    item["library"], item["generation"], item["track_id"], item["file_rev"]
                ):
                    stats["purged"] += 1

        stats["added"] = len(new_ready_entries)
        ready_path = collection_root / "ready.json"
        if new_ready_entries or aliases_by_sha:
            _merge_ready_entries(ready_path, new_ready_entries, aliases_by_sha)
            if rebuild_index and new_ready_entries and index_path is not None and ready_path.is_file():
                try:
                    result = build_index(collection_root, Path(index_path), top_k=DEFAULT_TOP_K)
                    if result.get("track_count", 0) > 0:
                        stats["index_rebuilt"] = True
                except Exception as exc:
                    print(
                        f"[audio-worker] index rebuild failed (continuing worker loop): {exc}",
                        flush=True,
                    )
    finally:
        for tmp_wav in temp_dsd_wavs:
            tmp_wav.unlink(missing_ok=True)

    return stats


def run_extraction_pass(
    *,
    stage_store,
    embed_store,
    gpu_coord,
    models=("mert-v1-95m", "clap-music"),
    model_paths=None,
    device="cuda",
    local_files_only=True,
    purge_after_all=True,
    max_tracks=None,
    extractor_factory=_make_extractor,
    collection_root=None,
    index_path=None,
    ingest_store=None,
    essentia_runner=_default_essentia_runner,
    rebuild_index=True,
):
    """Run one sequential extraction pass over verified staged audio files.

    MERT and CLAP are never loaded simultaneously: each model finishes pending items (yielding
    and unloading on any interactive Whisper/Qwen demand) before the next model loads.
    When `collection_root` is provided, also runs Essentia, updates `ready.json`, and
    atomically rebuilds `audio_index.sqlite3`.
    """
    model_paths = model_paths or {}
    verified = stage_store.list_verified_files()
    if max_tracks is not None:
        verified = verified[: int(max_tracks)]
    if not verified:
        return {"processed": 0, "skipped_cached": 0, "yielded": 0, "failed": 0, "purged": 0}

    if collection_root is not None:
        return _run_collection_pass(
            verified=verified,
            stage_store=stage_store,
            embed_store=embed_store,
            gpu_coord=gpu_coord,
            collection_root=Path(collection_root),
            index_path=Path(index_path) if index_path is not None else None,
            ingest_store=ingest_store,
            models=tuple(models),
            model_paths=model_paths,
            device=device,
            local_files_only=local_files_only,
            purge_after_all=purge_after_all,
            extractor_factory=extractor_factory,
            essentia_runner=essentia_runner,
            rebuild_index=rebuild_index,
        )

    # Compute deterministic shared intervals once per track (using 24 kHz reference decode).
    shared_intervals = {}
    stats = {"processed": 0, "skipped_cached": 0, "yielded": 0, "failed": 0, "purged": 0}
    completed_models = {item["file_sha256"]: set() for item in verified}

    for model_key in models:
        extractor = extractor_factory(
            model_key,
            model_path=model_paths.get(model_key),
            device=device,
            local_files_only=local_files_only,
        )
        try:
            for item in verified:
                sha = item["file_sha256"]
                allowed, reason = gpu_coord.can_admit_extraction(require_cuda_headroom=(device == "cuda"))
                if not allowed:
                    extractor.unload()
                    stats["yielded"] += 1
                    return stats

                if extractor.model is None:
                    extractor.load()
                if embed_store.has_aggregate(sha, model_key, extractor.model_revision, PREPROC_VERSION):
                    completed_models[sha].add(model_key)
                    stats["skipped_cached"] += 1
                    continue

                try:
                    if sha not in shared_intervals:
                        ref_mono = decode_audio_mono(item["staging_path"], 24000)
                        a_start, a_end = trim_silence_bounds(ref_mono, 24000)
                        shared_intervals[sha] = select_excerpt_intervals(a_start, a_end)

                    intervals, excerpts, agg = extract_track_with_extractor(
                        item["staging_path"], extractor, intervals=shared_intervals[sha]
                    )
                    embed_store.save_track_embeddings(
                        library=item["library"],
                        generation=item["generation"],
                        track_id=item["track_id"],
                        audio_sha256=sha,
                        model_id=model_key,
                        model_revision=extractor.model_revision,
                        excerpts=excerpts,
                        aggregate_vec=agg,
                        preproc_version=PREPROC_VERSION,
                    )
                    completed_models[sha].add(model_key)
                    stats["processed"] += 1
                except Exception as exc:
                    if _is_sqlite_lock_error(exc):
                        print(
                            f"[audio-worker] transient SQLite lock for {item['track_id']} ({model_key}, will retry): {exc}",
                            flush=True,
                        )
                        stats["yielded"] += 1
                        continue
                    msg = str(exc)
                    if isinstance(exc, FileNotFoundError):
                        embed_store.record_failure(
                            audio_sha256=sha,
                            track_id=item["track_id"],
                            model_id=model_key,
                            error_kind="missing_staged_file",
                            error_message=msg,
                            preproc_version=PREPROC_VERSION,
                            library=item["library"],
                            generation=item["generation"],
                        )
                        stage_store.discard_failed_audio(
                            item["library"], item["generation"], item["track_id"], item["file_rev"]
                        )
                        stats["failed"] += 1
                        continue
                    kind = "unsupported_format" if "stream" in msg.lower() else "decode_or_extract_error"
                    embed_store.record_failure(
                        audio_sha256=sha,
                        track_id=item["track_id"],
                        model_id=model_key,
                        error_kind=kind,
                        error_message=msg,
                        preproc_version=PREPROC_VERSION,
                        library=item["library"],
                        generation=item["generation"],
                    )
                    stats["failed"] += 1
        finally:
            extractor.unload()

    if purge_after_all:
        required = set(models)
        for item in verified:
            if required.issubset(completed_models.get(item["file_sha256"], set())):
                if stage_store.purge_verified_audio(
                    item["library"], item["generation"], item["track_id"], item["file_rev"]
                ):
                    stats["purged"] += 1

    return stats


def main():
    parser = argparse.ArgumentParser(description="Cadence Phase 5 offline GPU acoustic worker")
    parser.add_argument("--db", type=Path, default=ROOT / "ingest.sqlite3")
    parser.add_argument("--stage-dir", type=Path, default=ROOT / "audio_staging")
    parser.add_argument("--collection", type=Path, default=ROOT / "tamil_collection")
    parser.add_argument("--essentia-script", type=Path)
    parser.add_argument("--audio-index", type=Path, default=ROOT / "audio_index.sqlite3")
    parser.add_argument("--no-index", action="store_true", help="Disable ready.json and audio_index.sqlite3 updates")
    parser.add_argument("--models", nargs="+", default=["mert-v1-95m", "clap-music"])
    parser.add_argument("--mert-path", type=Path)
    parser.add_argument("--clap-path", type=Path)
    parser.add_argument("--device", choices=("cuda", "cpu"), default="cuda")
    parser.add_argument("--min-free-vram-mib", type=int, default=DEFAULT_MIN_FREE_VRAM_MIB)
    parser.add_argument("--keep-staged-audio", action="store_true")
    parser.add_argument("--allow-download", action="store_true")
    parser.add_argument("--once", action="store_true")
    parser.add_argument("--poll-secs", type=float, default=15.0)
    parser.add_argument("--index-batch-size", type=int, default=25, help="Rebuild audio_index.sqlite3 after N new tracks or when queue drains")
    parser.add_argument("--mask", type=lambda s: int(s, 0))
    args = parser.parse_args()

    if args.mask:
        isolate(args.mask)
    if args.allow_download:
        os.environ.pop("HF_HUB_OFFLINE", None)
    if not os.environ.get("HF_HOME"):
        hf_cache_candidate = Path(args.stage_dir).resolve().parent / "models" / "hf_cache"
        if hf_cache_candidate.is_dir():
            os.environ["HF_HOME"] = str(hf_cache_candidate)

    stage_store = AudioStageStore(args.db, args.stage_dir)
    embed_store = EmbeddingStore(args.db)
    ingest_store = IngestStore(args.db) if not args.no_index else None
    gpu_coord = GpuCoordinator(args.db, min_free_vram_mib=args.min_free_vram_mib)
    model_paths = {}
    if args.mert_path:
        model_paths["mert-v1-95m"] = args.mert_path
    if args.clap_path:
        model_paths["clap-music"] = args.clap_path

    essentia_runner = (
        (lambda col_root: _default_essentia_runner(col_root, args.essentia_script))
        if args.essentia_script
        else _default_essentia_runner
    )
    pending_index_tracks = 0
    batch_size = max(1, int(args.index_batch_size))
    try:
        reconcile_transient_failures(embed_store, stage_store)
    except Exception as exc:
        print(f"[audio-worker] transient failure reconciliation deferred: {exc}", flush=True)
    while True:
        try:
            stage_store.expire_abandoned_partials()
            stats = run_extraction_pass(
                stage_store=stage_store,
                embed_store=embed_store,
                gpu_coord=gpu_coord,
                models=tuple(args.models),
                model_paths=model_paths,
                device=args.device,
                local_files_only=not args.allow_download,
                purge_after_all=not args.keep_staged_audio,
                collection_root=None if args.no_index else args.collection,
                index_path=None if args.no_index else args.audio_index,
                ingest_store=ingest_store,
                essentia_runner=essentia_runner,
                rebuild_index=False,
            )
            pending_index_tracks += stats.get("added", 0)
            should_rebuild = (
                not args.no_index
                and pending_index_tracks > 0
                and (
                    pending_index_tracks >= batch_size
                    or args.once
                    or not stage_store.list_verified_files()
                )
            )
            if should_rebuild and (args.collection / "ready.json").is_file():
                try:
                    result = build_index(args.collection, args.audio_index, top_k=DEFAULT_TOP_K)
                    if result.get("track_count", 0) > 0:
                        stats["index_rebuilt"] = True
                        print(f"[audio-worker] rebuilt audio_index.sqlite3 after {pending_index_tracks} new tracks", flush=True)
                        pending_index_tracks = 0
                    else:
                        print("[audio-worker] skipped audio_index.sqlite3 rebuild (no valid tracks found)", flush=True)
                except Exception as exc:
                    print(
                        f"[audio-worker] index rebuild failed (continuing worker loop): {exc}",
                        flush=True,
                    )
            print(f"[audio-worker] pass={stats}", flush=True)
        except Exception as exc:
            if args.once:
                raise
            import traceback
            print(f"[audio-worker] pass failed (continuing worker loop): {exc}", flush=True)
            traceback.print_exc()
        if args.once:
            break
        time.sleep(max(2.0, args.poll_secs))


if __name__ == "__main__":
    main()
