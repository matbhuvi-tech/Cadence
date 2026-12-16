"""Phase 5 blind listening evaluation harness, mastering-era clustering check, and release decision gate."""
import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import random

from audio_embed import EmbeddingStore, ExactCosineIndex, PREPROC_VERSION, benchmark_exact_cosine_cpu
from engine import ROOT, handle

DEFAULT_THRESHOLDS = {
    "min_accepted_per_10_gain": 1.0,
    "min_blind_win_rate": 0.60,
    "max_rediscovery_regression": 0.0,
    "max_unwanted_repeat_regression": 0.0,
    "max_mastering_era_dominance": 0.75,
}


def _utc_now_iso():
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


def create_frozen_manifest(
    *,
    snapshot,
    seeds,
    models=("mert-v1-95m", "clap-music"),
    audio_weight=0.35,
    top_k=10,
    rng_seed=20261215,
    thresholds=None,
):
    """Freeze baseline, candidate configs, held-out seeds, and release thresholds before listening."""
    if not seeds:
        raise ValueError("Provide at least one seed track")
    for s in seeds:
        if "track_id" not in s or s.get("split") not in ("dev", "held_out"):
            raise ValueError("Each seed must include track_id and split ('dev' or 'held_out')")
    return {
        "version": 1,
        "frozen_at": _utc_now_iso(),
        "library": snapshot["library"],
        "generation": snapshot["generation"],
        "catalogue_revision": snapshot["revision"],
        "preproc_version": PREPROC_VERSION,
        "models": list(models),
        "audio_weight": float(audio_weight),
        "top_k": int(top_k),
        "rng_seed": int(rng_seed),
        "qwen_in_ranking": False,
        "thresholds": dict(DEFAULT_THRESHOLDS, **(thresholds or {})),
        "seeds": seeds,
    }


def _decade(year):
    return (int(year) // 10) * 10 if isinstance(year, int) and year > 0 else None


def mastering_era_clustering(seed_track, recommended_tracks):
    """Compare same-release/mastering-decade rate vs. same-original-film-decade rate.

    Helps detect when audio embeddings cluster by mastering/reissue era rather than musical character.
    """
    seed_orig_dec = _decade(seed_track.get("year"))
    seed_rel_dec = _decade(seed_track.get("release_year") or seed_track.get("year"))
    same_orig = 0
    same_rel = 0
    reissue_only_matches = 0
    total = len(recommended_tracks)
    for t in recommended_tracks:
        orig_dec = _decade(t.get("year"))
        rel_dec = _decade(t.get("release_year") or t.get("year"))
        orig_match = seed_orig_dec is not None and orig_dec == seed_orig_dec
        rel_match = seed_rel_dec is not None and rel_dec == seed_rel_dec
        if orig_match:
            same_orig += 1
        if rel_match:
            same_rel += 1
        if rel_match and not orig_match:
            reissue_only_matches += 1
    denom = max(1, total)
    return {
        "total": total,
        "same_original_decade_rate": round(same_orig / denom, 3),
        "same_release_decade_rate": round(same_rel / denom, 3),
        "reissue_only_cluster_rate": round(reissue_only_matches / denom, 3),
    }


def generate_blind_packets(snapshot, manifest, indices_by_model):
    """Generate randomized, blinded A/B/C/D candidate lists per seed with sealed key."""
    tracks_by_id = {t["id"]: t for t in snapshot["tracks"]}
    rng = random.Random(manifest["rng_seed"])
    top_k = manifest["top_k"]
    audio_weight = manifest["audio_weight"]

    packets = []
    answer_key = {}

    for seed_entry in manifest["seeds"]:
        seed_id = seed_entry["track_id"]
        if seed_id not in tracks_by_id:
            continue
        seed_track = tracks_by_id[seed_id]
        base_req = {
            "version": 1,
            "mode": seed_entry.get("mode", "similar"),
            "seed": seed_id,
            "limit": top_k,
            "exclude": seed_entry.get("exclude", []),
        }
        for opt in ("composer", "singers", "year_from", "year_to", "min_days"):
            if opt in seed_entry:
                base_req[opt] = seed_entry[opt]

        systems = []
        # 1. Frozen Phase 4 baseline
        meta_out = handle(snapshot, base_req, ranking_mode="metadata_only")
        systems.append(("metadata_only", None, meta_out))

        # 2. Audio-only and hybrid for each configured model
        for model_key in manifest["models"]:
            idx = indices_by_model.get(model_key)
            sim_map = idx.similarity_map(seed_id) if idx is not None else None
            if sim_map is not None:
                ao_out = handle(
                    snapshot,
                    base_req,
                    audio_similarity=sim_map,
                    ranking_mode="audio_only",
                )
                systems.append((f"audio_only:{model_key}", model_key, ao_out))
            hyb_out = handle(
                snapshot,
                base_req,
                audio_similarity=sim_map,
                ranking_mode="hybrid",
                audio_weight=audio_weight,
            )
            systems.append((f"hybrid:{model_key}", model_key, hyb_out))

        rng.shuffle(systems)
        labels = [chr(ord("A") + i) for i in range(len(systems))]
        seed_key = {}
        blind_lists = []
        for label, (sys_name, model_key, out) in zip(labels, systems):
            seed_key[label] = sys_name
            rec_tracks = [tracks_by_id[r["id"]] for r in out["results"] if r["id"] in tracks_by_id]
            blind_lists.append({
                "label": label,
                "results": [
                    {
                        "id": r["id"],
                        "title": r["title"],
                        "album": r.get("album"),
                        "seconds": r.get("seconds"),
                    }
                    for r in out["results"]
                ],
                "audio_coverage": out.get("audio_coverage"),
                "mastering_era_check": mastering_era_clustering(seed_track, rec_tracks),
            })

        packet_id = hashlib.sha256(f"{manifest['rng_seed']}:{seed_id}".encode()).hexdigest()[:12]
        answer_key[packet_id] = {"seed_id": seed_id, "split": seed_entry["split"], "labels": seed_key}
        packets.append({
            "packet_id": packet_id,
            "seed_id": seed_id,
            "seed_title": seed_track["title"],
            "seed_film": seed_track.get("film") or seed_track.get("album"),
            "split": seed_entry["split"],
            "lists": blind_lists,
        })

    return {"packets": packets, "answer_key": answer_key}


def score_blind_judgments(manifest, answer_key, judgments):
    """Unblind listener judgments and evaluate held-out release thresholds per seed and overall.

    Each judgment entry:
      {
        "packet_id": "...",
        "preferred_label": "B",
        "by_label": {
          "A": {"accepted": 6, "shown": 10, "rediscovered": 2, "early_skips": 1, "unwanted_repeats": 0, "interruptions": 0},
          ...
        }
      }
    """
    per_system = {}
    per_seed_report = []

    for j in judgments:
        pid = j["packet_id"]
        if pid not in answer_key:
            continue
        meta = answer_key[pid]
        if meta["split"] != "held_out":
            continue
        label_map = meta["labels"]
        pref_sys = label_map.get(j.get("preferred_label"))
        seed_row = {"packet_id": pid, "seed_id": meta["seed_id"], "preferred_system": pref_sys, "systems": {}}
        for label, metrics in j.get("by_label", {}).items():
            sys_name = label_map.get(label)
            if not sys_name:
                continue
            shown = max(1, int(metrics.get("shown", 10)))
            acc_per_10 = 10.0 * float(metrics.get("accepted", 0)) / shown
            rec = per_system.setdefault(
                sys_name,
                {
                    "seeds": 0,
                    "wins": 0,
                    "accepted_per_10_sum": 0.0,
                    "rediscovered_sum": 0.0,
                    "early_skips_sum": 0.0,
                    "unwanted_repeats_sum": 0.0,
                    "interruptions_sum": 0.0,
                },
            )
            rec["seeds"] += 1
            if pref_sys == sys_name:
                rec["wins"] += 1
            rec["accepted_per_10_sum"] += acc_per_10
            rec["rediscovered_sum"] += float(metrics.get("rediscovered", 0))
            rec["early_skips_sum"] += float(metrics.get("early_skips", 0))
            rec["unwanted_repeats_sum"] += float(metrics.get("unwanted_repeats", 0))
            rec["interruptions_sum"] += float(metrics.get("interruptions", 0))
            seed_row["systems"][sys_name] = {
                "accepted_per_10": round(acc_per_10, 2),
                "rediscovered": metrics.get("rediscovered", 0),
                "early_skips": metrics.get("early_skips", 0),
                "unwanted_repeats": metrics.get("unwanted_repeats", 0),
            }
        per_seed_report.append(seed_row)

    summary = {}
    for sys_name, rec in per_system.items():
        n = max(1, rec["seeds"])
        summary[sys_name] = {
            "held_out_seeds": rec["seeds"],
            "blind_win_rate": round(rec["wins"] / n, 3),
            "avg_accepted_per_10": round(rec["accepted_per_10_sum"] / n, 3),
            "avg_rediscovered": round(rec["rediscovered_sum"] / n, 3),
            "avg_early_skips": round(rec["early_skips_sum"] / n, 3),
            "avg_unwanted_repeats": round(rec["unwanted_repeats_sum"] / n, 3),
            "total_interruptions": int(rec["interruptions_sum"]),
        }

    thresholds = manifest["thresholds"]
    baseline = summary.get("metadata_only")
    release_decisions = {}
    if baseline:
        for sys_name, s in summary.items():
            if sys_name == "metadata_only":
                continue
            acc_gain = round(s["avg_accepted_per_10"] - baseline["avg_accepted_per_10"], 3)
            redisc_delta = round(s["avg_rediscovered"] - baseline["avg_rediscovered"], 3)
            repeat_delta = round(s["avg_unwanted_repeats"] - baseline["avg_unwanted_repeats"], 3)
            passes_quality = (
                acc_gain >= thresholds["min_accepted_per_10_gain"]
                or s["blind_win_rate"] >= thresholds["min_blind_win_rate"]
            )
            no_regression = (
                redisc_delta >= -thresholds["max_rediscovery_regression"]
                and repeat_delta <= thresholds["max_unwanted_repeat_regression"]
                and s["total_interruptions"] == 0
            )
            release_decisions[sys_name] = {
                "qualified": bool(passes_quality and no_regression),
                "accepted_per_10_gain": acc_gain,
                "rediscovery_delta": redisc_delta,
                "unwanted_repeat_delta": repeat_delta,
                "blind_win_rate": s["blind_win_rate"],
            }

    return {
        "held_out_summary": summary,
        "release_decisions": release_decisions,
        "per_seed": per_seed_report,
    }


def main():
    parser = argparse.ArgumentParser(description="Phase 5 audio evaluation & CPU cosine benchmark")
    sub = parser.add_subparsers(dest="cmd", required=True)

    b = sub.add_parser("bench-cpu", help="Benchmark exact CPU NumPy cosine similarity at 10k tracks")
    b.add_argument("--tracks", type=int, default=10000)
    b.add_argument("--dim", type=int, default=768)
    b.add_argument("--trials", type=int, default=50)

    args = parser.parse_args()
    if args.cmd == "bench-cpu":
        print(json.dumps(benchmark_exact_cosine_cpu(args.tracks, args.dim, args.trials), indent=2))


if __name__ == "__main__":
    main()
