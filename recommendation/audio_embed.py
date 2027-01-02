"""Phase 5 deterministic audio preprocessing, MERT/CLAP extraction, SQLite vector cache, and exact CPU cosine search."""
from contextlib import contextmanager
from datetime import datetime, timezone
import math
from pathlib import Path
import sqlite3
import time

import numpy as np

PREPROC_VERSION = "v1"
TRANSIENT_FAILURE_KINDS = frozenset({"transient_lock", "missing_staged_file"})
EXCERPT_WINDOW_SEC = 24.0
SILENCE_FRAME_SEC = 0.5
SILENCE_THRESHOLD_DBFS = -45.0
SILENCE_THRESHOLD_RMS = 10.0 ** (SILENCE_THRESHOLD_DBFS / 20.0)
MAX_SILENCE_TRIM_SEC = 10.0
ANCHOR_FRACTIONS = (0.20, 0.50, 0.80)

MODEL_SPECS = {
    "mert-v1-95m": {
        "hf_id": "m-a-p/MERT-v1-95M",
        "sample_rate": 24000,
        "max_window_sec": 30.0,
        "min_window_sec": 1.0,
        "license": "MIT",
    },
    "clap-music": {
        "hf_id": "laion/larger_clap_music",
        "sample_rate": 48000,
        "max_window_sec": 10.0,
        "min_window_sec": 1.0,
        "license": "Apache-2.0 / CC0-1.0",
    },
}


def _utc_now_iso():
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


def l2_normalize(vec):
    arr = np.asarray(vec, dtype=np.float32).reshape(-1)
    norm = float(np.linalg.norm(arr))
    if not math.isfinite(norm) or norm <= 1e-12:
        raise ValueError("Cannot L2-normalize zero or non-finite embedding vector")
    return (arr / norm).astype(np.float32)


def trim_silence_bounds(samples, sample_rate):
    """Return (active_start_sec, active_end_sec) after bounded leading/trailing silence trim."""
    n = len(samples)
    if n == 0 or sample_rate <= 0:
        return 0.0, 0.0
    total_dur = n / float(sample_rate)
    frame_len = max(1, int(round(SILENCE_FRAME_SEC * sample_rate)))
    max_trim_frames = int(MAX_SILENCE_TRIM_SEC / SILENCE_FRAME_SEC)
    n_frames = n // frame_len
    if n_frames <= 2:
        return 0.0, total_dur

    lead = 0
    while lead < min(max_trim_frames, n_frames - 1):
        frame = samples[lead * frame_len : (lead + 1) * frame_len]
        rms = float(np.sqrt(np.mean(frame * frame)))
        if rms >= SILENCE_THRESHOLD_RMS:
            break
        lead += 1

    trail = 0
    while trail < min(max_trim_frames, n_frames - 1 - lead):
        end_idx = (n_frames - trail) * frame_len
        start_idx = end_idx - frame_len
        frame = samples[start_idx:end_idx]
        rms = float(np.sqrt(np.mean(frame * frame)))
        if rms >= SILENCE_THRESHOLD_RMS:
            break
        trail += 1

    start_sec = round(lead * SILENCE_FRAME_SEC, 3)
    end_sec = round(max(start_sec, total_dur - trail * SILENCE_FRAME_SEC), 3)
    if end_sec - start_sec < 1.0:
        return 0.0, round(total_dur, 3)
    return start_sec, end_sec


def select_excerpt_intervals(active_start, active_end, window_sec=EXCERPT_WINDOW_SEC):
    """Deterministic source intervals shared identically across all models.

    Returns a list of (excerpt_key, start_sec, end_sec).
    """
    active_dur = max(0.0, active_end - active_start)
    if active_dur <= 0.0:
        return []
    if active_dur <= window_sec:
        return [("excerpt_0", round(active_start, 3), round(active_end, 3))]

    max_start = active_end - window_sec
    intervals = []
    for idx, frac in enumerate(ANCHOR_FRACTIONS):
        center = active_start + frac * active_dur
        start = min(max(active_start, center - window_sec / 2.0), max_start)
        end = min(active_end, start + window_sec)
        intervals.append((f"excerpt_{idx}", round(start, 3), round(end, 3)))
    return intervals


def split_subwindows(samples, sample_rate, max_window_sec, min_window_sec=1.0):
    """Split an excerpt into model-bounded sub-windows (e.g. 10s sub-windows for CLAP)."""
    min_len = max(1, int(round(min_window_sec * sample_rate)))
    max_len = max(min_len, int(round(max_window_sec * sample_rate)))
    arr = np.asarray(samples, dtype=np.float32).reshape(-1)
    if len(arr) == 0:
        raise ValueError("Empty audio excerpt")
    if len(arr) < min_len:
        padded = np.zeros(min_len, dtype=np.float32)
        padded[: len(arr)] = arr
        return [padded]
    if len(arr) <= max_len:
        return [arr]
    n_sub = int(math.ceil(len(arr) / float(max_len)))
    if n_sub <= 1:
        return [arr[:max_len]]
    stride = (len(arr) - max_len) / float(n_sub - 1)
    windows = []
    for i in range(n_sub):
        s = int(round(i * stride))
        windows.append(arr[s : s + max_len])
    return windows


def decode_audio_mono(path, target_sr):
    """Decode an audio file via PyAV to deterministic mono float32 at `target_sr`."""
    import av

    path = Path(path)
    if not path.is_file():
        raise FileNotFoundError(f"Audio file not found: {path}")

    resampler = av.AudioResampler(format="fltp", layout="mono", rate=int(target_sr))
    chunks = []
    with av.open(str(path)) as container:
        audio_streams = [s for s in container.streams if s.type == "audio"]
        if not audio_streams:
            raise ValueError("No audio stream found in container")
        stream = audio_streams[0]
        for frame in container.decode(stream):
            resampled_frames = resampler.resample(frame)
            if resampled_frames is None:
                continue
            if not isinstance(resampled_frames, list):
                resampled_frames = [resampled_frames]
            for rf in resampled_frames:
                arr = rf.to_ndarray()
                if arr.ndim == 2:
                    arr = arr.mean(axis=0)
                chunks.append(arr.astype(np.float32, copy=False))
        flushed = resampler.resample(None)
        if flushed:
            for rf in (flushed if isinstance(flushed, list) else [flushed]):
                arr = rf.to_ndarray()
                if arr.ndim == 2:
                    arr = arr.mean(axis=0)
                chunks.append(arr.astype(np.float32, copy=False))

    if not chunks:
        raise ValueError("Decoded zero audio frames")
    mono = np.concatenate(chunks).astype(np.float32, copy=False)
    if not np.isfinite(mono).all():
        mono = np.nan_to_num(mono, nan=0.0, posinf=0.0, neginf=0.0)
    return mono


def slice_excerpts_from_mono(mono, sample_rate, intervals):
    """Slice exact (excerpt_key, start_sec, end_sec, samples) from decoded mono audio."""
    out = []
    n = len(mono)
    for key, start_sec, end_sec in intervals:
        s = max(0, min(n, int(round(start_sec * sample_rate))))
        e = max(s, min(n, int(round(end_sec * sample_rate))))
        if e > s:
            out.append((key, start_sec, end_sec, mono[s:e]))
    return out


class EmbeddingStore:
    """SQLite cache for per-excerpt and aggregate L2-normalized audio embeddings."""

    def __init__(self, db_path):
        self.db_path = Path(db_path)
        self.db_path.parent.mkdir(parents=True, exist_ok=True)
        self._init_schema()

    @contextmanager
    def _connect(self):
        conn = sqlite3.connect(self.db_path, timeout=30.0)
        try:
            with conn:
                yield conn
        finally:
            conn.close()

    def _init_schema(self):
        with self._connect() as conn:
            conn.execute("PRAGMA journal_mode=WAL")
            conn.executescript(
                """
                CREATE TABLE IF NOT EXISTS audio_embeddings (
                    audio_sha256 TEXT NOT NULL,
                    model_id TEXT NOT NULL,
                    model_revision TEXT NOT NULL,
                    preproc_version TEXT NOT NULL,
                    excerpt_key TEXT NOT NULL,
                    start_sec REAL,
                    end_sec REAL,
                    dim INTEGER NOT NULL,
                    vector_blob BLOB NOT NULL,
                    created_at TEXT NOT NULL,
                    PRIMARY KEY (audio_sha256, model_id, model_revision, preproc_version, excerpt_key)
                );
                CREATE INDEX IF NOT EXISTS idx_audio_embeddings_lookup
                    ON audio_embeddings(model_id, preproc_version, excerpt_key);

                CREATE TABLE IF NOT EXISTS audio_track_vectors (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    track_id TEXT NOT NULL,
                    audio_sha256 TEXT NOT NULL,
                    updated_at TEXT NOT NULL,
                    PRIMARY KEY (library, generation, track_id)
                );

                CREATE TABLE IF NOT EXISTS audio_extract_failures (
                    audio_sha256 TEXT NOT NULL,
                    track_id TEXT NOT NULL,
                    model_id TEXT NOT NULL,
                    preproc_version TEXT NOT NULL,
                    error_kind TEXT NOT NULL,
                    error_message TEXT NOT NULL,
                    recorded_at TEXT NOT NULL,
                    library TEXT NOT NULL DEFAULT '',
                    generation TEXT NOT NULL DEFAULT '',
                    PRIMARY KEY (audio_sha256, model_id, preproc_version)
                );
                """
            )
            cols = {
                row[1]
                for row in conn.execute("PRAGMA table_info(audio_extract_failures)").fetchall()
            }
            if "library" not in cols:
                conn.execute(
                    "ALTER TABLE audio_extract_failures ADD COLUMN library TEXT NOT NULL DEFAULT ''"
                )
            if "generation" not in cols:
                conn.execute(
                    "ALTER TABLE audio_extract_failures ADD COLUMN generation TEXT NOT NULL DEFAULT ''"
                )
            # One-time idempotent reclassification of legacy unstructured transient rows.
            conn.execute(
                "UPDATE audio_extract_failures SET error_kind = 'transient_lock' "
                "WHERE error_kind = 'decode_or_extract_error' "
                "AND (LOWER(error_message) LIKE '%database is locked%' "
                "OR LOWER(error_message) LIKE '%database table is locked%')"
            )
            conn.execute(
                "UPDATE audio_extract_failures SET error_kind = 'missing_staged_file' "
                "WHERE error_kind = 'decode_or_extract_error' "
                "AND error_message LIKE 'Audio file not found:%'"
            )

    def has_aggregate(self, audio_sha256, model_id, model_revision, preproc_version=PREPROC_VERSION):
        with self._connect() as conn:
            row = conn.execute(
                "SELECT 1 FROM audio_embeddings "
                "WHERE audio_sha256=? AND model_id=? AND model_revision=? "
                "AND preproc_version=? AND excerpt_key='aggregate'",
                (audio_sha256, model_id, model_revision, preproc_version),
            ).fetchone()
            return row is not None

    def save_track_embeddings(
        self,
        *,
        library,
        generation,
        track_id,
        audio_sha256,
        model_id,
        model_revision,
        excerpts,
        aggregate_vec,
        preproc_version=PREPROC_VERSION,
    ):
        """Persist per-excerpt vectors (with timestamps) and the aggregate vector atomically."""
        now = _utc_now_iso()
        agg_norm = l2_normalize(aggregate_vec)
        with self._connect() as conn:
            for key, start_sec, end_sec, vec in excerpts:
                v = l2_normalize(vec)
                conn.execute(
                    "INSERT OR REPLACE INTO audio_embeddings "
                    "(audio_sha256, model_id, model_revision, preproc_version, excerpt_key, "
                    "start_sec, end_sec, dim, vector_blob, created_at) "
                    "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    (audio_sha256, model_id, model_revision, preproc_version, key,
                     float(start_sec), float(end_sec), int(v.shape[0]), v.tobytes(), now),
                )
            conn.execute(
                "INSERT OR REPLACE INTO audio_embeddings "
                "(audio_sha256, model_id, model_revision, preproc_version, excerpt_key, "
                "start_sec, end_sec, dim, vector_blob, created_at) "
                "VALUES (?, ?, ?, ?, 'aggregate', NULL, NULL, ?, ?, ?)",
                (audio_sha256, model_id, model_revision, preproc_version,
                 int(agg_norm.shape[0]), agg_norm.tobytes(), now),
            )
            conn.execute(
                "INSERT OR REPLACE INTO audio_track_vectors "
                "(library, generation, track_id, audio_sha256, updated_at) "
                "VALUES (?, ?, ?, ?, ?)",
                (library, generation, track_id, audio_sha256, now),
            )
            conn.execute(
                "DELETE FROM audio_extract_failures "
                "WHERE audio_sha256=? AND model_id=? AND preproc_version=?",
                (audio_sha256, model_id, preproc_version),
            )

    def record_failure(
        self,
        *,
        audio_sha256,
        track_id,
        model_id,
        error_kind,
        error_message,
        preproc_version=PREPROC_VERSION,
        library="",
        generation="",
    ):
        with self._connect() as conn:
            conn.execute(
                "INSERT OR REPLACE INTO audio_extract_failures "
                "(audio_sha256, track_id, model_id, preproc_version, error_kind, error_message, recorded_at, library, generation) "
                "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                (audio_sha256, track_id, model_id, preproc_version,
                 str(error_kind), str(error_message)[:500], _utc_now_iso(),
                 str(library or ""), str(generation or "")),
            )

    def pop_transient_failures(self):
        """Remove transient failure rows and return distinct (library, generation, track_id) tuples."""
        placeholders = ",".join("?" for _ in TRANSIENT_FAILURE_KINDS)
        kinds = tuple(sorted(TRANSIENT_FAILURE_KINDS))
        with self._connect() as conn:
            rows = conn.execute(
                f"SELECT DISTINCT library, generation, track_id FROM audio_extract_failures "
                f"WHERE error_kind IN ({placeholders})",
                kinds,
            ).fetchall()
            if rows:
                conn.execute(
                    f"DELETE FROM audio_extract_failures WHERE error_kind IN ({placeholders})",
                    kinds,
                )
        return [(r[0] or "", r[1] or "", r[2]) for r in rows if r[2]]

    def load_track_vectors(
        self,
        *,
        library,
        generation,
        model_id,
        model_revision=None,
        preproc_version=PREPROC_VERSION,
        excerpt_key="aggregate",
    ):
        """Return dict[track_id -> np.ndarray(float32)] for tracks with cached vectors."""
        with self._connect() as conn:
            if model_revision:
                rows = conn.execute(
                    "SELECT tv.track_id, e.dim, e.vector_blob "
                    "FROM audio_track_vectors tv "
                    "JOIN audio_embeddings e ON e.audio_sha256 = tv.audio_sha256 "
                    "WHERE tv.library=? AND tv.generation=? AND e.model_id=? "
                    "AND e.model_revision=? AND e.preproc_version=? AND e.excerpt_key=?",
                    (library, generation, model_id, model_revision, preproc_version, excerpt_key),
                ).fetchall()
            else:
                rows = conn.execute(
                    "SELECT tv.track_id, e.dim, e.vector_blob "
                    "FROM audio_track_vectors tv "
                    "JOIN audio_embeddings e ON e.audio_sha256 = tv.audio_sha256 "
                    "WHERE tv.library=? AND tv.generation=? AND e.model_id=? "
                    "AND e.preproc_version=? AND e.excerpt_key=?",
                    (library, generation, model_id, preproc_version, excerpt_key),
                ).fetchall()
        vectors = {}
        for tid, dim, blob in rows:
            arr = np.frombuffer(blob, dtype=np.float32)
            if arr.shape[0] == dim:
                vectors[tid] = arr.copy()
        return vectors

    def load_excerpts(self, audio_sha256, model_id, preproc_version=PREPROC_VERSION):
        with self._connect() as conn:
            rows = conn.execute(
                "SELECT excerpt_key, start_sec, end_sec, dim, vector_blob "
                "FROM audio_embeddings "
                "WHERE audio_sha256=? AND model_id=? AND preproc_version=? "
                "ORDER BY excerpt_key ASC",
                (audio_sha256, model_id, preproc_version),
            ).fetchall()
        return [
            {
                "excerpt_key": r[0],
                "start_sec": r[1],
                "end_sec": r[2],
                "vector": np.frombuffer(r[4], dtype=np.float32).copy(),
            }
            for r in rows
            if len(r[4]) == r[3] * 4
        ]


class ExactCosineIndex:
    """Exact CPU cosine similarity search over L2-normalized float32 embeddings."""

    def __init__(self, track_vectors):
        self.track_ids = sorted(track_vectors.keys())
        self.id_to_idx = {tid: i for i, tid in enumerate(self.track_ids)}
        if self.track_ids:
            self.matrix = np.vstack([l2_normalize(track_vectors[tid]) for tid in self.track_ids])
        else:
            self.matrix = np.zeros((0, 0), dtype=np.float32)

    def __len__(self):
        return len(self.track_ids)

    def similarity_map(self, seed_track_id):
        """Return dict[track_id -> cosine_similarity in [-1, 1]] or None if seed lacks a vector."""
        idx = self.id_to_idx.get(seed_track_id)
        if idx is None or self.matrix.shape[0] == 0:
            return None
        seed_vec = self.matrix[idx]
        scores = self.matrix @ seed_vec
        return {self.track_ids[i]: float(scores[i]) for i in range(len(self.track_ids))}

    def top_k(self, seed_track_id, k=10):
        idx = self.id_to_idx.get(seed_track_id)
        if idx is None or self.matrix.shape[0] == 0:
            return []
        seed_vec = self.matrix[idx]
        scores = self.matrix @ seed_vec
        order = np.argsort(-scores)
        out = []
        for i in order:
            tid = self.track_ids[int(i)]
            if tid == seed_track_id:
                continue
            out.append((tid, float(scores[int(i)])))
            if len(out) >= k:
                break
        return out


class BaseAcousticExtractor:
    model_id = ""
    sample_rate = 24000
    max_window_sec = 30.0
    min_window_sec = 1.0

    def __init__(self, model_path=None, device="cuda", local_files_only=True):
        spec = MODEL_SPECS[self.model_id]
        self.hf_id = spec["hf_id"]
        self.model_source = str(model_path) if model_path else self.hf_id
        self.device = device
        self.local_files_only = local_files_only
        self.model = None
        self.processor = None
        self.model_revision = "unknown"

    def load(self):
        raise NotImplementedError

    def embed_window(self, samples_1d):
        raise NotImplementedError

    def unload(self):
        self.model = None
        self.processor = None
        try:
            import gc
            import torch
            gc.collect()
            if torch.cuda.is_available():
                torch.cuda.empty_cache()
        except Exception:
            pass

    def embed_excerpt(self, samples_1d):
        sub_windows = split_subwindows(
            samples_1d, self.sample_rate, self.max_window_sec, self.min_window_sec
        )
        vecs = [l2_normalize(self.embed_window(w)) for w in sub_windows]
        return l2_normalize(np.mean(np.vstack(vecs), axis=0))


class MertExtractor(BaseAcousticExtractor):
    model_id = "mert-v1-95m"
    sample_rate = 24000
    max_window_sec = 30.0
    min_window_sec = 1.0

    def load(self):
        if self.model is not None:
            return
        import torch
        from transformers import AutoModel, Wav2Vec2FeatureExtractor

        if self.device == "cuda" and not torch.cuda.is_available():
            raise RuntimeError("CUDA requested for MERT but is unavailable")

        self.processor = Wav2Vec2FeatureExtractor.from_pretrained(
            self.model_source, trust_remote_code=True, local_files_only=self.local_files_only
        )
        self.model = AutoModel.from_pretrained(
            self.model_source, trust_remote_code=True, local_files_only=self.local_files_only
        )
        self.model.eval()
        if self.device == "cuda" and torch.cuda.is_available():
            self.model = self.model.to("cuda", dtype=torch.float16)
        self.model_revision = getattr(self.model.config, "_commit_hash", None) or "local"

    def embed_window(self, samples_1d):
        import torch

        if self.model is None:
            self.load()
        inputs = self.processor(
            samples_1d, sampling_rate=self.sample_rate, return_tensors="pt"
        )
        if self.device == "cuda" and torch.cuda.is_available():
            inputs = {k: v.to("cuda", dtype=torch.float16 if v.is_floating_point() else v.dtype)
                      for k, v in inputs.items()}
        with torch.no_grad():
            outputs = self.model(**inputs, output_hidden_states=True)
            # Mean-pool last 4 transformer layers across time for balanced timbral + musical semantics.
            hidden = torch.stack(outputs.hidden_states[-4:], dim=0).mean(dim=0)
            pooled = hidden.mean(dim=1).squeeze(0).float().cpu().numpy()
        return l2_normalize(pooled)


class ClapExtractor(BaseAcousticExtractor):
    model_id = "clap-music"
    sample_rate = 48000
    max_window_sec = 10.0
    min_window_sec = 1.0

    def load(self):
        if self.model is not None:
            return
        import torch
        from transformers import ClapModel, ClapProcessor

        if self.device == "cuda" and not torch.cuda.is_available():
            raise RuntimeError("CUDA requested for CLAP but is unavailable")

        self.processor = ClapProcessor.from_pretrained(
            self.model_source, local_files_only=self.local_files_only
        )
        self.model = ClapModel.from_pretrained(
            self.model_source, local_files_only=self.local_files_only
        )
        self.model.eval()
        if self.device == "cuda" and torch.cuda.is_available():
            self.model = self.model.to("cuda")
        self.model_revision = getattr(self.model.config, "_commit_hash", None) or "local"

    def embed_window(self, samples_1d):
        import torch

        if self.model is None:
            self.load()
        inputs = self.processor(
            audios=samples_1d, sampling_rate=self.sample_rate, return_tensors="pt"
        )
        if self.device == "cuda" and torch.cuda.is_available():
            inputs = {k: v.to("cuda") for k, v in inputs.items()}
        with torch.no_grad():
            feats = self.model.get_audio_features(**inputs)
            if hasattr(feats, "pooler_output"):
                feats = feats.pooler_output
            vec = feats.squeeze(0).float().cpu().numpy()
        return l2_normalize(vec)


def extract_track_with_extractor(audio_path, extractor, intervals=None):
    """Decode and extract per-excerpt + aggregate embeddings using `extractor`.

    Returns (intervals_used, [(excerpt_key, start_sec, end_sec, vec), ...], aggregate_vec).
    """
    mono = decode_audio_mono(audio_path, extractor.sample_rate)
    if intervals is None:
        a_start, a_end = trim_silence_bounds(mono, extractor.sample_rate)
        intervals = select_excerpt_intervals(a_start, a_end, EXCERPT_WINDOW_SEC)
    if not intervals:
        raise ValueError("No valid audio intervals extracted")
    sliced = slice_excerpts_from_mono(mono, extractor.sample_rate, intervals)
    if not sliced:
        raise ValueError("Decoded audio shorter than selected intervals")
    excerpt_results = []
    for key, s_sec, e_sec, seg in sliced:
        vec = extractor.embed_excerpt(seg)
        excerpt_results.append((key, s_sec, e_sec, vec))
    aggregate = l2_normalize(np.mean(np.vstack([r[3] for r in excerpt_results]), axis=0))
    return intervals, excerpt_results, aggregate


def benchmark_exact_cosine_cpu(n_tracks=10000, dim=768, trials=50):
    """Benchmark exact CPU NumPy cosine similarity latency at `n_tracks` x `dim`."""
    rng = np.random.default_rng(42)
    mat = rng.standard_normal((n_tracks, dim), dtype=np.float32)
    norms = np.linalg.norm(mat, axis=1, keepdims=True)
    mat /= norms
    query = mat[0]
    # Warmup
    _ = mat @ query
    times_ms = []
    for _ in range(trials):
        t0 = time.perf_counter()
        scores = mat @ query
        _ = np.argpartition(-scores, 20)[:20]
        times_ms.append((time.perf_counter() - t0) * 1000.0)
    times_ms.sort()
    return {
        "n_tracks": n_tracks,
        "dim": dim,
        "trials": trials,
        "p50_ms": round(times_ms[len(times_ms) // 2], 3),
        "p95_ms": round(times_ms[int(len(times_ms) * 0.95)], 3),
        "min_ms": round(times_ms[0], 3),
        "max_ms": round(times_ms[-1], 3),
    }
