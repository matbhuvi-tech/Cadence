"""Cross-process GPU priority coordination for RTX 4070 (12 GB).

Priority order (per PERSONAL_RECOMMENDATION_ENGINE_PLAN.md):
  1. Interactive Whisper (/v1/transcribe)
  2. Interactive Qwen2.5:7B (/v1/query Ollama fallback)
  3. Offline acoustic extraction (MERT / CLAP, run sequentially outside server.py)
"""
from contextlib import contextmanager
from pathlib import Path
import sqlite3
import time
import uuid

DEFAULT_MIN_FREE_VRAM_MIB = 2560  # 2.5 GiB safety headroom for interactive Whisper/Qwen
DEFAULT_LEASE_TTL_SECS = 45.0
DEFAULT_COOLDOWN_SECS = 5.0


def query_free_vram_mib():
    """Return (free_mib, total_mib) on CUDA device 0, or (None, None) if CUDA unavailable."""
    try:
        import torch
        if torch.cuda.is_available():
            free_b, total_b = torch.cuda.mem_get_info()
            return int(free_b // (1024 * 1024)), int(total_b // (1024 * 1024))
    except Exception:
        pass
    return None, None


class GpuCoordinator:
    """SQLite-backed cross-process lease table coordinating Whisper, Qwen, and offline extractors."""

    def __init__(self, db_path, min_free_vram_mib=DEFAULT_MIN_FREE_VRAM_MIB, vram_probe=None):
        self.db_path = Path(db_path)
        self.min_free_vram_mib = int(min_free_vram_mib)
        self._vram_probe = vram_probe or query_free_vram_mib
        self.db_path.parent.mkdir(parents=True, exist_ok=True)
        self._init_schema()

    @contextmanager
    def _connect(self):
        conn = sqlite3.connect(self.db_path, timeout=10.0)
        try:
            conn.execute("PRAGMA journal_mode=WAL")
            with conn:
                yield conn
        finally:
            conn.close()

    def _init_schema(self):
        with self._connect() as conn:
            conn.executescript(
                """
                CREATE TABLE IF NOT EXISTS gpu_interactive_leases (
                    lease_id TEXT PRIMARY KEY,
                    kind TEXT NOT NULL,
                    started_at REAL NOT NULL,
                    expires_at REAL NOT NULL
                );
                CREATE TABLE IF NOT EXISTS gpu_coord_state (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    cooldown_until REAL NOT NULL DEFAULT 0.0,
                    extraction_paused_reason TEXT
                );
                INSERT OR IGNORE INTO gpu_coord_state (id, cooldown_until, extraction_paused_reason)
                VALUES (1, 0.0, NULL);
                """
            )

    def begin_interactive(self, kind, ttl_secs=DEFAULT_LEASE_TTL_SECS):
        if kind not in ("whisper", "qwen"):
            raise ValueError(f"Unsupported interactive GPU kind: {kind}")
        lease_id = uuid.uuid4().hex
        now = time.time()
        with self._connect() as conn:
            conn.execute("DELETE FROM gpu_interactive_leases WHERE expires_at <= ?", (now,))
            conn.execute(
                "INSERT INTO gpu_interactive_leases (lease_id, kind, started_at, expires_at) "
                "VALUES (?, ?, ?, ?)",
                (lease_id, kind, now, now + float(ttl_secs)),
            )
        return lease_id

    def end_interactive(self, lease_id, cooldown_secs=DEFAULT_COOLDOWN_SECS):
        now = time.time()
        with self._connect() as conn:
            conn.execute("DELETE FROM gpu_interactive_leases WHERE lease_id = ?", (lease_id,))
            conn.execute(
                "UPDATE gpu_coord_state SET cooldown_until = MAX(cooldown_until, ?) WHERE id = 1",
                (now + float(cooldown_secs),),
            )

    @contextmanager
    def interactive_scope(self, kind, ttl_secs=DEFAULT_LEASE_TTL_SECS, cooldown_secs=DEFAULT_COOLDOWN_SECS):
        lease_id = self.begin_interactive(kind, ttl_secs=ttl_secs)
        try:
            yield lease_id
        finally:
            self.end_interactive(lease_id, cooldown_secs=cooldown_secs)

    def set_extraction_paused(self, reason):
        with self._connect() as conn:
            conn.execute(
                "UPDATE gpu_coord_state SET extraction_paused_reason = ? WHERE id = 1",
                (reason,),
            )

    def interactive_status(self):
        now = time.time()
        with self._connect() as conn:
            conn.execute("DELETE FROM gpu_interactive_leases WHERE expires_at <= ?", (now,))
            active = [
                r[0]
                for r in conn.execute(
                    "SELECT kind FROM gpu_interactive_leases WHERE expires_at > ?", (now,)
                ).fetchall()
            ]
            row = conn.execute(
                "SELECT cooldown_until, extraction_paused_reason FROM gpu_coord_state WHERE id = 1"
            ).fetchone()
        cooldown_rem = max(0.0, (row[0] if row else 0.0) - now)
        paused_reason = row[1] if row else None
        return {
            "active_kinds": active,
            "whisper_active": "whisper" in active,
            "qwen_active": "qwen" in active,
            "cooldown_remaining_secs": round(cooldown_rem, 2),
            "paused_reason": paused_reason,
        }

    def can_admit_extraction(self, require_cuda_headroom=True):
        """Return (allowed: bool, reason: str) for admitting one bounded offline GPU job."""
        st = self.interactive_status()
        if st["paused_reason"]:
            return False, f"paused:{st['paused_reason']}"
        if st["whisper_active"]:
            return False, "interactive_whisper_active"
        if st["qwen_active"]:
            return False, "interactive_qwen_active"
        if st["cooldown_remaining_secs"] > 0:
            return False, f"interactive_cooldown:{st['cooldown_remaining_secs']}s"
        if require_cuda_headroom:
            free_mib, total_mib = self._vram_probe()
            if free_mib is None or total_mib is None:
                return False, "cuda_unavailable"
            if free_mib < self.min_free_vram_mib:
                return False, f"low_vram:{free_mib}MiB<{self.min_free_vram_mib}MiB"
        return True, "ok"
