"""Out-of-process Phase 5 GPU extraction worker with Whisper/Qwen priority coordination.

Runs MERT and CLAP sequentially outside server.py's event loop, yields between bounded jobs,
and unloads extractor VRAM immediately whenever interactive Whisper or Qwen is active or VRAM
headroom drops below threshold.
"""
import argparse
from pathlib import Path
import time

from audio_embed import (
    ClapExtractor,
    EmbeddingStore,
    MertExtractor,
    PREPROC_VERSION,
    decode_audio_mono,
    extract_track_with_extractor,
    select_excerpt_intervals,
    trim_silence_bounds,
)
from audio_stage import AudioStageStore
from engine import ROOT
from gpu_coord import DEFAULT_MIN_FREE_VRAM_MIB, GpuCoordinator
from server import isolate


def _make_extractor(model_key, model_path=None, device="cuda", local_files_only=True):
    if model_key == "mert-v1-95m":
        return MertExtractor(model_path=model_path, device=device, local_files_only=local_files_only)
    if model_key == "clap-music":
        return ClapExtractor(model_path=model_path, device=device, local_files_only=local_files_only)
    raise ValueError(f"Unsupported extractor model: {model_key}")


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
):
    """Run one sequential extraction pass over verified staged audio files.

    MERT and CLAP are never loaded simultaneously: each model finishes pending items (yielding
    and unloading on any interactive Whisper/Qwen demand) before the next model loads.
    """
    model_paths = model_paths or {}
    verified = stage_store.list_verified_files()
    if max_tracks is not None:
        verified = verified[: int(max_tracks)]
    if not verified:
        return {"processed": 0, "skipped_cached": 0, "yielded": 0, "failed": 0, "purged": 0}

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
                    kind = "unsupported_format" if "stream" in str(exc).lower() else "decode_or_extract_error"
                    embed_store.record_failure(
                        audio_sha256=sha,
                        track_id=item["track_id"],
                        model_id=model_key,
                        error_kind=kind,
                        error_message=str(exc),
                        preproc_version=PREPROC_VERSION,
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
    parser.add_argument("--models", nargs="+", default=["mert-v1-95m", "clap-music"])
    parser.add_argument("--mert-path", type=Path)
    parser.add_argument("--clap-path", type=Path)
    parser.add_argument("--device", choices=("cuda", "cpu"), default="cuda")
    parser.add_argument("--min-free-vram-mib", type=int, default=DEFAULT_MIN_FREE_VRAM_MIB)
    parser.add_argument("--keep-staged-audio", action="store_true")
    parser.add_argument("--allow-download", action="store_true")
    parser.add_argument("--once", action="store_true")
    parser.add_argument("--poll-secs", type=float, default=15.0)
    parser.add_argument("--mask", type=lambda s: int(s, 0))
    args = parser.parse_args()

    if args.mask:
        isolate(args.mask)
    if args.allow_download:
        import os
        os.environ.pop("HF_HUB_OFFLINE", None)

    stage_store = AudioStageStore(args.db, args.stage_dir)
    embed_store = EmbeddingStore(args.db)
    gpu_coord = GpuCoordinator(args.db, min_free_vram_mib=args.min_free_vram_mib)
    model_paths = {}
    if args.mert_path:
        model_paths["mert-v1-95m"] = args.mert_path
    if args.clap_path:
        model_paths["clap-music"] = args.clap_path

    while True:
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
        )
        print(f"[audio-worker] pass={stats}", flush=True)
        if args.once:
            break
        time.sleep(max(2.0, args.poll_secs))


if __name__ == "__main__":
    main()
