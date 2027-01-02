"""Phase 5 Windows local audio staging store with durable cursors, quotas, and completion receipts."""
from contextlib import contextmanager
from datetime import datetime, timezone
import hashlib
import os
from pathlib import Path
import sqlite3
import time

MAX_AUDIO_CHUNK = 512 * 1024
DEFAULT_STAGE_QUOTA_BYTES = 4 * 1024 * 1024 * 1024  # 4 GiB
DEFAULT_PARTIAL_TTL_SECS = 24 * 3600


def _utc_now_iso():
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


def _safe_ext(raw_ext):
    ext = "".join(ch for ch in (raw_ext or "").lower().lstrip(".") if ch.isalnum())[:10]
    return ext or "bin"


class AudioChunkConflict(ValueError):
    """Raised on offset gap, conflicting bytes, or checksum mismatch (HTTP 409)."""

    def __init__(self, message, action, acked_offset=0, expected_file_rev=None):
        super().__init__(message)
        self.action = action
        self.acked_offset = acked_offset
        self.expected_file_rev = expected_file_rev


class AudioQuotaExceeded(RuntimeError):
    """Raised when local Windows staging quota is exhausted (HTTP 507)."""


class AudioStageStore:
    """Thread-safe SQLite + local-disk staging store for chunked NAS audio uploads."""

    def __init__(
        self,
        db_path,
        stage_dir,
        quota_bytes=DEFAULT_STAGE_QUOTA_BYTES,
        partial_ttl_secs=DEFAULT_PARTIAL_TTL_SECS,
    ):
        self.db_path = Path(db_path)
        self.stage_dir = Path(stage_dir)
        self.quota_bytes = int(quota_bytes)
        self.partial_ttl_secs = int(partial_ttl_secs)
        self.db_path.parent.mkdir(parents=True, exist_ok=True)
        self.stage_dir.mkdir(parents=True, exist_ok=True)
        self._init_schema()
        self.reconcile_partial_files()

    @contextmanager
    def _connect(self):
        conn = sqlite3.connect(self.db_path, timeout=30.0)
        try:
            conn.execute("PRAGMA foreign_keys=ON")
            with conn:
                yield conn
        finally:
            conn.close()

    def _init_schema(self):
        with self._connect() as conn:
            conn.execute("PRAGMA journal_mode=WAL")
            conn.executescript(
                """
                CREATE TABLE IF NOT EXISTS audio_staging (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    track_id TEXT NOT NULL,
                    file_rev TEXT NOT NULL,
                    file_ext TEXT NOT NULL,
                    total_bytes INTEGER NOT NULL,
                    acked_offset INTEGER NOT NULL DEFAULT 0,
                    last_chunk_offset INTEGER,
                    last_chunk_len INTEGER,
                    last_chunk_sha256 TEXT,
                    staging_path TEXT NOT NULL,
                    status TEXT NOT NULL DEFAULT 'in_progress',
                    file_sha256 TEXT,
                    created_at REAL NOT NULL,
                    updated_at REAL NOT NULL,
                    PRIMARY KEY (library, generation, track_id, file_rev)
                );
                CREATE INDEX IF NOT EXISTS idx_audio_staging_status
                    ON audio_staging(status, updated_at);

                CREATE TABLE IF NOT EXISTS audio_completion_receipts (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    track_id TEXT NOT NULL,
                    file_rev TEXT NOT NULL,
                    total_bytes INTEGER NOT NULL,
                    file_sha256 TEXT NOT NULL,
                    completed_at TEXT NOT NULL,
                    purged_at TEXT,
                    PRIMARY KEY (library, generation, track_id, file_rev)
                );
                """
            )

    def _staging_file_path(self, library, generation, track_id, file_rev, file_ext):
        key = hashlib.sha256(
            f"{library}\0{generation}\0{track_id}\0{file_rev}".encode("utf-8")
        ).hexdigest()[:32]
        return self.stage_dir / f"{key}.{_safe_ext(file_ext)}"

    def staged_disk_bytes(self):
        total = 0
        for p in self.stage_dir.glob("*"):
            if p.is_file():
                try:
                    total += p.stat().st_size
                except OSError:
                    pass
        return total

    def reconcile_partial_files(self):
        """Reconcile on-disk partial files with durable SQLite cursors after restart."""
        known_paths = set()
        with self._connect() as conn:
            rows = conn.execute(
                "SELECT library, generation, track_id, file_rev, acked_offset, staging_path, status "
                "FROM audio_staging"
            ).fetchall()
            for lib, gen, tid, frev, acked, spath, status in rows:
                p = Path(spath)
                if status == "purged":
                    continue
                known_paths.add(p.resolve())
                if not p.is_file():
                    if status == "in_progress" and acked > 0:
                        conn.execute(
                            "UPDATE audio_staging SET acked_offset = 0, last_chunk_offset = NULL, "
                            "last_chunk_len = NULL, last_chunk_sha256 = NULL "
                            "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                            (lib, gen, tid, frev),
                        )
                    continue
                actual_size = p.stat().st_size
                if status == "in_progress":
                    if actual_size > acked:
                        with open(p, "r+b") as fh:
                            fh.truncate(acked)
                            fh.flush()
                            os.fsync(fh.fileno())
                    elif actual_size < acked:
                        conn.execute(
                            "UPDATE audio_staging SET acked_offset = ?, last_chunk_offset = NULL, "
                            "last_chunk_len = NULL, last_chunk_sha256 = NULL "
                            "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                            (actual_size, lib, gen, tid, frev),
                        )
        # Remove orphaned files not tracked in audio_staging.
        for p in self.stage_dir.glob("*"):
            if p.is_file() and p.resolve() not in known_paths:
                try:
                    p.unlink()
                except OSError:
                    pass

    def _compute_file_sha256(self, path):
        h = hashlib.sha256()
        with open(path, "rb") as fh:
            while True:
                blk = fh.read(256 * 1024)
                if not blk:
                    break
                h.update(blk)
        return h.hexdigest()

    def _delete_file_quiet(self, path):
        try:
            Path(path).unlink()
        except OSError:
            pass

    def ingest_chunk(
        self,
        *,
        library,
        generation,
        track_id,
        file_rev,
        total_bytes,
        offset,
        chunk,
        chunk_sha256,
        is_final,
        final_sha256=None,
        file_ext="bin",
    ):
        for name, val in (
            ("library", library),
            ("generation", generation),
            ("track_id", track_id),
            ("file_rev", file_rev),
            ("chunk_sha256", chunk_sha256),
        ):
            if not isinstance(val, str) or not val.strip():
                raise ValueError(f"Invalid {name}")
        if not isinstance(total_bytes, int) or total_bytes <= 0:
            raise ValueError("Invalid total_bytes")
        if not isinstance(offset, int) or offset < 0 or offset > total_bytes:
            raise ValueError("Invalid offset")
        if not isinstance(chunk, (bytes, bytearray)) or len(chunk) > MAX_AUDIO_CHUNK:
            raise ValueError("Chunk exceeds 512 KiB limit")
        if len(chunk) == 0 and not is_final:
            raise ValueError("Empty non-final chunk")
        if offset + len(chunk) > total_bytes:
            raise ValueError("Chunk extends past total_bytes")
        actual_chunk_sha = hashlib.sha256(chunk).hexdigest()
        if actual_chunk_sha != chunk_sha256.strip().lower():
            raise AudioChunkConflict(
                "Chunk SHA-256 mismatch",
                action="resume_from_offset",
                acked_offset=offset,
                expected_file_rev=file_rev,
            )
        if is_final:
            if not isinstance(final_sha256, str) or len(final_sha256.strip()) != 64:
                raise ValueError("Missing or invalid final_sha256")
            final_sha256 = final_sha256.strip().lower()

        now = time.time()
        with self._connect() as conn:
            # 1. Check durable completion receipts first (handles lost final ACK even after purge).
            receipt = conn.execute(
                "SELECT total_bytes, file_sha256 FROM audio_completion_receipts "
                "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                (library, generation, track_id, file_rev),
            ).fetchone()
            if receipt:
                r_total, r_sha = receipt
                if is_final and final_sha256 != r_sha:
                    raise AudioChunkConflict(
                        "Final SHA-256 conflicts with completed receipt",
                        action="restart_track",
                        acked_offset=0,
                        expected_file_rev=file_rev,
                    )
                return {
                    "status": "already_completed",
                    "acked_offset": r_total,
                    "verified": True,
                    "file_sha256": r_sha,
                }

            # 2. Remove superseded file_rev entries for the same track.
            stale_rows = conn.execute(
                "SELECT file_rev, staging_path FROM audio_staging "
                "WHERE library=? AND generation=? AND track_id=? AND file_rev!=?",
                (library, generation, track_id, file_rev),
            ).fetchall()
            for old_rev, old_path in stale_rows:
                self._delete_file_quiet(old_path)
                conn.execute(
                    "DELETE FROM audio_staging WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                    (library, generation, track_id, old_rev),
                )

            row = conn.execute(
                "SELECT total_bytes, acked_offset, last_chunk_offset, last_chunk_len, "
                "last_chunk_sha256, staging_path, status, file_sha256 "
                "FROM audio_staging WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                (library, generation, track_id, file_rev),
            ).fetchone()

            if row is None:
                if offset != 0:
                    raise AudioChunkConflict(
                        "Unexpected non-zero offset for new transfer",
                        action="resume_from_offset",
                        acked_offset=0,
                        expected_file_rev=file_rev,
                    )
                if total_bytes > self.quota_bytes:
                    raise AudioQuotaExceeded(
                        f"Track size ({total_bytes} B) exceeds staging quota ({self.quota_bytes} B)"
                    )
                if self.staged_disk_bytes() + total_bytes > self.quota_bytes:
                    self._expire_abandoned_partials_conn(conn)
                    if self.staged_disk_bytes() + total_bytes > self.quota_bytes:
                        raise AudioQuotaExceeded(
                            "Windows audio staging quota insufficient for incoming file; waiting for worker purge"
                        )
                staging_path = self._staging_file_path(library, generation, track_id, file_rev, file_ext)
                acked_offset = 0
                last_off = last_len = last_sha = None
                conn.execute(
                    "INSERT INTO audio_staging "
                    "(library, generation, track_id, file_rev, file_ext, total_bytes, acked_offset, "
                    "staging_path, status, created_at, updated_at) "
                    "VALUES (?, ?, ?, ?, ?, ?, 0, ?, 'in_progress', ?, ?)",
                    (library, generation, track_id, file_rev, _safe_ext(file_ext),
                     total_bytes, str(staging_path), now, now),
                )
            else:
                r_total, acked_offset, last_off, last_len, last_sha, spath, status, existing_sha = row
                staging_path = Path(spath)
                if r_total != total_bytes:
                    self._delete_file_quiet(staging_path)
                    conn.execute(
                        "DELETE FROM audio_staging WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                        (library, generation, track_id, file_rev),
                    )
                    conn.commit()
                    raise AudioChunkConflict(
                        "Total byte length changed for file_rev",
                        action="restart_track",
                        acked_offset=0,
                        expected_file_rev=file_rev,
                    )
                if status == "verified":
                    return {
                        "status": "already_completed",
                        "acked_offset": r_total,
                        "verified": True,
                        "file_sha256": existing_sha,
                    }

            # 3. Handle duplicate/idempotent retries and offset conflicts.
            if offset < acked_offset:
                if offset == last_off and len(chunk) == last_len and actual_chunk_sha == last_sha:
                    return {
                        "status": "duplicate_acked",
                        "acked_offset": acked_offset,
                        "verified": False,
                    }
                # Verify against committed bytes on disk.
                if staging_path.is_file() and offset + len(chunk) <= acked_offset:
                    with open(staging_path, "rb") as fh:
                        fh.seek(offset)
                        committed = fh.read(len(chunk))
                    if hashlib.sha256(committed).hexdigest() == actual_chunk_sha:
                        return {
                            "status": "duplicate_acked",
                            "acked_offset": acked_offset,
                            "verified": False,
                        }
                # Conflicting bytes at committed offset: reject and force clean restart.
                self._delete_file_quiet(staging_path)
                conn.execute(
                    "DELETE FROM audio_staging WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                    (library, generation, track_id, file_rev),
                )
                conn.commit()
                raise AudioChunkConflict(
                    "Conflicting bytes at already-committed offset",
                    action="restart_track",
                    acked_offset=0,
                    expected_file_rev=file_rev,
                )

            if offset > acked_offset:
                raise AudioChunkConflict(
                    f"Gap in chunk offset: got {offset}, expected {acked_offset}",
                    action="resume_from_offset",
                    acked_offset=acked_offset,
                    expected_file_rev=file_rev,
                )

            # 4. Enforce staging disk quota before writing new bytes.
            if self.staged_disk_bytes() + len(chunk) > self.quota_bytes:
                self._expire_abandoned_partials_conn(conn)
                if self.staged_disk_bytes() + len(chunk) > self.quota_bytes:
                    raise AudioQuotaExceeded("Windows audio staging quota exhausted")

            # 5. Durably append contiguous bytes and fsync before advancing cursor.
            mode = "r+b" if staging_path.is_file() else "wb"
            with open(staging_path, mode) as fh:
                fh.seek(offset)
                fh.write(chunk)
                fh.flush()
                os.fsync(fh.fileno())

            new_offset = offset + len(chunk)

            if is_final:
                if new_offset != total_bytes:
                    raise AudioChunkConflict(
                        f"Final chunk ended at {new_offset}, expected {total_bytes}",
                        action="resume_from_offset",
                        acked_offset=new_offset,
                        expected_file_rev=file_rev,
                    )
                computed_sha = self._compute_file_sha256(staging_path)
                if computed_sha != final_sha256:
                    self._delete_file_quiet(staging_path)
                    conn.execute(
                        "DELETE FROM audio_staging WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                        (library, generation, track_id, file_rev),
                    )
                    conn.commit()
                    raise AudioChunkConflict(
                        "Final full-file SHA-256 verification failed",
                        action="restart_track",
                        acked_offset=0,
                        expected_file_rev=file_rev,
                    )
                conn.execute(
                    "UPDATE audio_staging SET acked_offset=?, last_chunk_offset=?, last_chunk_len=?, "
                    "last_chunk_sha256=?, status='verified', file_sha256=?, updated_at=? "
                    "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                    (new_offset, offset, len(chunk), actual_chunk_sha, computed_sha, now,
                     library, generation, track_id, file_rev),
                )
                conn.execute(
                    "INSERT OR REPLACE INTO audio_completion_receipts "
                    "(library, generation, track_id, file_rev, total_bytes, file_sha256, completed_at, purged_at) "
                    "VALUES (?, ?, ?, ?, ?, ?, ?, NULL)",
                    (library, generation, track_id, file_rev, total_bytes, computed_sha, _utc_now_iso()),
                )
                return {
                    "status": "verified",
                    "acked_offset": new_offset,
                    "verified": True,
                    "file_sha256": computed_sha,
                }

            conn.execute(
                "UPDATE audio_staging SET acked_offset=?, last_chunk_offset=?, last_chunk_len=?, "
                "last_chunk_sha256=?, updated_at=? "
                "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                (new_offset, offset, len(chunk), actual_chunk_sha, now,
                 library, generation, track_id, file_rev),
            )
            return {
                "status": "staged",
                "acked_offset": new_offset,
                "verified": False,
            }

    def list_verified_files(self, library=None, generation=None):
        """Return verified staged audio files ready for acoustic extraction."""
        with self._connect() as conn:
            if library and generation:
                rows = conn.execute(
                    "SELECT library, generation, track_id, file_rev, staging_path, file_sha256, file_ext, total_bytes "
                    "FROM audio_staging WHERE status='verified' AND library=? AND generation=? ORDER BY updated_at ASC",
                    (library, generation),
                ).fetchall()
            else:
                rows = conn.execute(
                    "SELECT library, generation, track_id, file_rev, staging_path, file_sha256, file_ext, total_bytes "
                    "FROM audio_staging WHERE status='verified' ORDER BY updated_at ASC"
                ).fetchall()
        return [
            {
                "library": r[0],
                "generation": r[1],
                "track_id": r[2],
                "file_rev": r[3],
                "staging_path": r[4],
                "file_sha256": r[5],
                "file_ext": r[6],
                "total_bytes": r[7],
            }
            for r in rows
        ]

    def purge_verified_audio(self, library, generation, track_id, file_rev):
        """Delete staged raw audio after vectors are cached while retaining the completion receipt."""
        with self._connect() as conn:
            row = conn.execute(
                "SELECT staging_path FROM audio_staging "
                "WHERE library=? AND generation=? AND track_id=? AND file_rev=? AND status='verified'",
                (library, generation, track_id, file_rev),
            ).fetchone()
            if not row:
                return False
            self._delete_file_quiet(row[0])
            conn.execute(
                "UPDATE audio_staging SET status='purged', updated_at=? "
                "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                (time.time(), library, generation, track_id, file_rev),
            )
            conn.execute(
                "UPDATE audio_completion_receipts SET purged_at=? "
                "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                (_utc_now_iso(), library, generation, track_id, file_rev),
            )
            return True

    def discard_failed_audio(self, library, generation, track_id, file_rev):
        """Remove staged audio and its completion receipt so a retryable failure can be re-uploaded."""
        with self._connect() as conn:
            row = conn.execute(
                "SELECT staging_path FROM audio_staging "
                "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                (library, generation, track_id, file_rev),
            ).fetchone()
            if row and row[0]:
                self._delete_file_quiet(row[0])
            cur_s = conn.execute(
                "DELETE FROM audio_staging "
                "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                (library, generation, track_id, file_rev),
            )
            cur_r = conn.execute(
                "DELETE FROM audio_completion_receipts "
                "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                (library, generation, track_id, file_rev),
            )
            return (cur_s.rowcount or 0) > 0 or (cur_r.rowcount or 0) > 0

    def clear_receipts_for_tracks(self, track_ids, library=None, generation=None):
        """Clear completion receipts (and non-in-progress staging rows) for tracks cleared from transient failures."""
        tids = [t for t in track_ids if t]
        if not tids:
            return 0
        removed = 0
        with self._connect() as conn:
            for tid in tids:
                if library and generation:
                    rows = conn.execute(
                        "SELECT file_rev, staging_path FROM audio_staging "
                        "WHERE library=? AND generation=? AND track_id=? AND status!='in_progress'",
                        (library, generation, tid),
                    ).fetchall()
                    for frev, spath in rows:
                        if spath:
                            self._delete_file_quiet(spath)
                        conn.execute(
                            "DELETE FROM audio_staging "
                            "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                            (library, generation, tid, frev),
                        )
                    cur = conn.execute(
                        "DELETE FROM audio_completion_receipts "
                        "WHERE library=? AND generation=? AND track_id=?",
                        (library, generation, tid),
                    )
                else:
                    rows = conn.execute(
                        "SELECT library, generation, file_rev, staging_path FROM audio_staging "
                        "WHERE track_id=? AND status!='in_progress'",
                        (tid,),
                    ).fetchall()
                    for lib, gen, frev, spath in rows:
                        if spath:
                            self._delete_file_quiet(spath)
                        conn.execute(
                            "DELETE FROM audio_staging "
                            "WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                            (lib, gen, tid, frev),
                        )
                    cur = conn.execute(
                        "DELETE FROM audio_completion_receipts WHERE track_id=?",
                        (tid,),
                    )
                removed += cur.rowcount or 0
        return removed

    def _expire_abandoned_partials_conn(self, conn, max_age_secs=None):
        """Delete abandoned incomplete partial files older than TTL based on last-write updated_at."""
        ttl = self.partial_ttl_secs if max_age_secs is None else max_age_secs
        cutoff = time.time() - ttl
        removed = 0
        rows = conn.execute(
            "SELECT library, generation, track_id, file_rev, staging_path "
            "FROM audio_staging WHERE status='in_progress' AND updated_at < ?",
            (cutoff,),
        ).fetchall()
        for lib, gen, tid, frev, spath in rows:
            self._delete_file_quiet(spath)
            conn.execute(
                "DELETE FROM audio_staging WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                (lib, gen, tid, frev),
            )
            removed += 1
        return removed

    def expire_abandoned_partials(self, max_age_secs=None):
        """Delete abandoned incomplete partial files older than TTL."""
        with self._connect() as conn:
            return self._expire_abandoned_partials_conn(conn, max_age_secs=max_age_secs)

    def invalidate_for_catalogue(self, library, generation, active_track_ids):
        """Remove staged audio and receipts for deleted tracks or superseded generations."""
        active = set(active_track_ids)
        removed = 0
        with self._connect() as conn:
            rows = conn.execute(
                "SELECT generation, track_id, file_rev, staging_path FROM audio_staging WHERE library=?",
                (library,),
            ).fetchall()
            for gen, tid, frev, spath in rows:
                if gen != generation or tid not in active:
                    self._delete_file_quiet(spath)
                    conn.execute(
                        "DELETE FROM audio_staging WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                        (library, gen, tid, frev),
                    )
                    removed += 1
            rec_rows = conn.execute(
                "SELECT generation, track_id, file_rev FROM audio_completion_receipts WHERE library=?",
                (library,),
            ).fetchall()
            for gen, tid, frev in rec_rows:
                if gen != generation or tid not in active:
                    conn.execute(
                        "DELETE FROM audio_completion_receipts WHERE library=? AND generation=? AND track_id=? AND file_rev=?",
                        (library, gen, tid, frev),
                    )
        return removed
