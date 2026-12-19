"""SQLite-backed atomic catalogue and deduplicated listening history store for Phase 3."""
from contextlib import contextmanager
from datetime import datetime, timezone
import json
import sqlite3
from pathlib import Path

from engine import validate

MAX_BATCH_TRACKS = 500
MAX_BATCH_EVENTS = 500
VALID_EVENT_TYPES = frozenset({
    "play_start",
    "explicit_skip",
    "stop",
    "completed",
    "replay",
})
LISTEN_EVENT_TYPES = frozenset({"completed", "play_start", "replay"})
VALID_PREFERENCES = frozenset({"favorite", "dislike", "neutral"})


def utc_now_iso():
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


def _check_nonempty_str(value, name):
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"Invalid {name}")
    return value.strip()


def _check_nonneg_int(value, name):
    if type(value) is not int or value < 0:
        raise ValueError(f"Invalid {name}")
    return value


def _validate_track(track):
    if not isinstance(track, dict):
        raise ValueError("Invalid track object")
    for field in ("id", "recording", "title"):
        _check_nonempty_str(track.get(field), field)
    for field in ("seconds", "year", "release_year", "days_since_play", "sample_rate", "bit_depth"):
        n = track.get(field)
        if n is not None and (type(n) is not int or n < int(field != "days_since_play")):
            raise ValueError(f"Invalid {field}")
    for field in (
        "film",
        "album",
        "language",
        "composer",
        "mood",
        "format",
        "release_id",
        "edition",
        "master_album_id",
        "rel_path_sha256",
        "collection_rel_sha256",
    ):
        if track.get(field) is not None and not isinstance(track.get(field), str):
            raise ValueError(f"Invalid {field}")
    singers = track.get("singers")
    if singers is not None and (
        not isinstance(singers, list) or not all(isinstance(s, str) for s in singers)
    ):
        raise ValueError("Expected individual singer strings")
    return track


def _validate_event(event):
    if not isinstance(event, dict):
        raise ValueError("Invalid event object")
    event_id = _check_nonempty_str(event.get("event_id"), "event_id")
    seq = _check_nonneg_int(event.get("seq"), "seq")
    if seq < 1:
        raise ValueError("Invalid seq")
    event_type = _check_nonempty_str(event.get("event_type"), "event_type")
    if event_type not in VALID_EVENT_TYPES:
        raise ValueError(f"Unsupported event_type: {event_type}")
    track_id = _check_nonempty_str(event.get("track_id"), "track_id")
    utc_ms = _check_nonneg_int(event.get("utc_ms"), "utc_ms")
    listened = event.get("listened_seconds")
    if listened is not None and (
        not isinstance(listened, (int, float)) or isinstance(listened, bool) or listened < 0
    ):
        raise ValueError("Invalid listened_seconds")
    return dict(
        event_id=event_id,
        seq=seq,
        session_id=event.get("session_id") if isinstance(event.get("session_id"), str) else None,
        track_id=track_id,
        event_type=event_type,
        utc_ms=utc_ms,
        listened_seconds=float(listened) if listened is not None else None,
        source=event.get("source") if isinstance(event.get("source"), str) else None,
        reason=event.get("reason") if isinstance(event.get("reason"), str) else None,
    )


class IngestConflictError(ValueError):
    """Raised when a delta batch has a revision gap and requires a full snapshot resync."""

    def __init__(self, message, committed_revision):
        super().__init__(message)
        self.committed_revision = committed_revision


class IngestStore:
    """Thread-safe SQLite store for staged NAS catalogue revisions and listening history."""

    def __init__(self, db_path, initial_snapshot=None):
        self.db_path = Path(db_path)
        self.db_path.parent.mkdir(parents=True, exist_ok=True)
        self._init_schema()
        if initial_snapshot is not None:
            validate(initial_snapshot)
            if self.committed_catalogue_state() is None:
                self._seed_initial_snapshot(initial_snapshot)

    @contextmanager
    def _connect(self):
        conn = sqlite3.connect(self.db_path, timeout=10.0)
        try:
            conn.execute("PRAGMA journal_mode=WAL")
            conn.execute("PRAGMA foreign_keys=ON")
            with conn:
                yield conn
        finally:
            conn.close()

    def _init_schema(self):
        with self._connect() as conn:
            conn.executescript(
                """
                CREATE TABLE IF NOT EXISTS catalogue_state (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    revision INTEGER NOT NULL,
                    as_of TEXT NOT NULL,
                    track_count INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS catalogue_tracks (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    track_id TEXT NOT NULL,
                    track_json TEXT NOT NULL,
                    PRIMARY KEY (library, generation, track_id)
                );
                CREATE TABLE IF NOT EXISTS catalogue_staging_runs (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    revision INTEGER NOT NULL,
                    total_pages INTEGER NOT NULL,
                    total_tracks INTEGER NOT NULL,
                    as_of TEXT NOT NULL,
                    PRIMARY KEY (library, generation, revision)
                );
                CREATE TABLE IF NOT EXISTS catalogue_staging_pages (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    revision INTEGER NOT NULL,
                    page_index INTEGER NOT NULL,
                    tracks_json TEXT NOT NULL,
                    PRIMARY KEY (library, generation, revision, page_index)
                );
                CREATE TABLE IF NOT EXISTS catalogue_batches_seen (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    batch_id TEXT NOT NULL,
                    response_json TEXT NOT NULL,
                    PRIMARY KEY (library, generation, batch_id)
                );
                CREATE TABLE IF NOT EXISTS history_state (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    committed_seq INTEGER NOT NULL,
                    as_of TEXT NOT NULL,
                    coverage_status TEXT NOT NULL,
                    gaps_json TEXT NOT NULL,
                    PRIMARY KEY (library, generation)
                );
                CREATE TABLE IF NOT EXISTS history_events (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    event_id TEXT NOT NULL,
                    seq INTEGER NOT NULL,
                    session_id TEXT,
                    track_id TEXT NOT NULL,
                    event_type TEXT NOT NULL,
                    utc_ms INTEGER NOT NULL,
                    listened_seconds REAL,
                    source TEXT,
                    reason TEXT,
                    PRIMARY KEY (library, generation, event_id)
                );
                CREATE INDEX IF NOT EXISTS idx_history_track
                    ON history_events(library, generation, track_id, utc_ms DESC);
                CREATE TABLE IF NOT EXISTS history_batches_seen (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    batch_id TEXT NOT NULL,
                    response_json TEXT NOT NULL,
                    PRIMARY KEY (library, generation, batch_id)
                );
                CREATE TABLE IF NOT EXISTS track_feedback (
                    library TEXT NOT NULL,
                    generation TEXT NOT NULL,
                    track_id TEXT NOT NULL,
                    preference TEXT NOT NULL,
                    request_id TEXT,
                    event_id TEXT,
                    updated_at TEXT NOT NULL,
                    PRIMARY KEY (library, generation, track_id)
                );
                """
            )

    def _seed_initial_snapshot(self, snapshot):
        with self._connect() as conn:
            conn.execute(
                "INSERT INTO catalogue_state(id, library, generation, revision, as_of, track_count) "
                "VALUES (1, ?, ?, ?, ?, ?)",
                (
                    snapshot["library"],
                    str(snapshot["generation"]),
                    int(snapshot["revision"]),
                    snapshot["as_of"],
                    len(snapshot["tracks"]),
                ),
            )
            conn.executemany(
                "INSERT INTO catalogue_tracks(library, generation, track_id, track_json) VALUES (?, ?, ?, ?)",
                [
                    (snapshot["library"], str(snapshot["generation"]), t["id"], json.dumps(t))
                    for t in snapshot["tracks"]
                ],
            )

    def committed_catalogue_state(self):
        with self._connect() as conn:
            row = conn.execute(
                "SELECT library, generation, revision, as_of, track_count FROM catalogue_state WHERE id = 1"
            ).fetchone()
        if not row:
            return None
        return dict(
            library=row[0],
            generation=row[1],
            revision=row[2],
            as_of=row[3],
            track_count=row[4],
        )

    def history_freshness(self, library=None, generation=None):
        state = self.committed_catalogue_state()
        if library is None and state:
            library = state["library"]
            generation = state["generation"]
        if not library or not generation:
            return dict(
                committed_seq=0,
                as_of=None,
                coverage_status="unobserved",
                gaps=[],
            )
        with self._connect() as conn:
            row = conn.execute(
                "SELECT committed_seq, as_of, coverage_status, gaps_json "
                "FROM history_state WHERE library = ? AND generation = ?",
                (library, generation),
            ).fetchone()
        if not row:
            return dict(
                committed_seq=0,
                as_of=None,
                coverage_status="unobserved",
                gaps=[],
            )
        return dict(
            committed_seq=row[0],
            as_of=row[1],
            coverage_status=row[2],
            gaps=json.loads(row[3]),
        )

    def freshness(self):
        cat = self.committed_catalogue_state()
        hist = self.history_freshness(
            cat["library"] if cat else None,
            cat["generation"] if cat else None,
        )
        return dict(catalogue=cat, history=hist)

    def current_snapshot(self, now_ms=None):
        """Build a v1 snapshot dict from the latest committed revision + committed history."""
        state = self.committed_catalogue_state()
        if not state:
            raise ValueError("No committed catalogue snapshot")
        library = state["library"]
        generation = state["generation"]
        if now_ms is None:
            now_ms = int(datetime.now(timezone.utc).timestamp() * 1000)

        with self._connect() as conn:
            track_rows = conn.execute(
                "SELECT track_json FROM catalogue_tracks WHERE library = ? AND generation = ? ORDER BY track_id",
                (library, generation),
            ).fetchall()
            # Latest genuine listen timestamp & counts per track from committed history
            listen_rows = conn.execute(
                "SELECT track_id, "
                "MAX(CASE WHEN event_type = 'completed' "
                "    OR (event_type IN ('play_start', 'replay') AND (listened_seconds IS NULL OR listened_seconds >= 30)) "
                "    THEN utc_ms END) AS last_ms, "
                "SUM(CASE WHEN event_type = 'completed' "
                "    OR (event_type IN ('play_start', 'replay') AND (listened_seconds IS NULL OR listened_seconds >= 30)) "
                "    THEN 1 ELSE 0 END) AS play_count, "
                "SUM(CASE WHEN event_type = 'replay' THEN 1 ELSE 0 END) AS replay_count, "
                "SUM(CASE WHEN event_type IN ('play_start', 'replay') "
                "    AND LOWER(COALESCE(source, '')) IN ('manual', 'remote', 'desktop', 'search', 'user') "
                "    THEN 1 ELSE 0 END) AS manual_choice_count, "
                "SUM(CASE WHEN event_type = 'explicit_skip' THEN 1 ELSE 0 END) AS skip_count "
                "FROM history_events "
                "WHERE library = ? AND generation = ? "
                "GROUP BY track_id",
                (library, generation),
            ).fetchall()
            feedback_rows = conn.execute(
                "SELECT track_id, preference FROM track_feedback WHERE library = ? AND generation = ?",
                (library, generation),
            ).fetchall()

        history_stats = {
            tid: (last_ms, int(plays or 0), int(replays or 0), int(manuals or 0), int(skips or 0))
            for tid, last_ms, plays, replays, manuals, skips in listen_rows
        }
        prefs = {tid: pref for tid, pref in feedback_rows}
        tracks = []
        for (raw,) in track_rows:
            t = json.loads(raw)
            tid = t["id"]
            if tid in history_stats:
                last_ms, plays, replays, manuals, skips = history_stats[tid]
                if last_ms is not None:
                    delta_ms = max(0, now_ms - last_ms)
                    t["days_since_play"] = int(delta_ms // 86_400_000)
                if plays > 0:
                    t["play_count"] = plays
                if replays > 0:
                    t["replay_count"] = replays
                if manuals > 0:
                    t["manual_choice_count"] = manuals
                if skips > 0:
                    t["skip_count"] = skips
            pref = prefs.get(tid)
            if pref == "favorite":
                t["favorite"] = True
            elif pref == "dislike":
                t["favorite"] = False
            tracks.append(t)

        return dict(
            version=1,
            library=library,
            generation=generation,
            revision=state["revision"],
            as_of=state["as_of"],
            tracks=tracks,
        )

    def ingest_catalogue_batch(self, payload):
        """Accept a paged snapshot or incremental delta batch and commit atomically."""
        if not isinstance(payload, dict) or payload.get("version") != 1:
            raise ValueError("Expected a v1 catalogue batch")
        library = _check_nonempty_str(payload.get("library"), "library")
        generation = _check_nonempty_str(str(payload.get("generation", "")), "generation")
        batch_id = _check_nonempty_str(payload.get("batch_id"), "batch_id")
        revision = _check_nonneg_int(payload.get("revision"), "revision")
        mode = _check_nonempty_str(payload.get("mode"), "mode")
        as_of = payload.get("as_of")
        if as_of is not None:
            as_of = _check_nonempty_str(as_of, "as_of")
        else:
            as_of = utc_now_iso()

        with self._connect() as conn:
            seen = conn.execute(
                "SELECT response_json FROM catalogue_batches_seen "
                "WHERE library = ? AND generation = ? AND batch_id = ?",
                (library, generation, batch_id),
            ).fetchone()
            if seen:
                resp = json.loads(seen[0])
                resp["deduplicated"] = True
                return resp

            if mode == "snapshot":
                response = self._ingest_snapshot_page(
                    conn, library, generation, revision, as_of, payload
                )
            elif mode == "delta":
                response = self._ingest_delta(
                    conn, library, generation, revision, as_of, payload
                )
            else:
                raise ValueError("Unsupported catalogue batch mode")

            conn.execute(
                "INSERT INTO catalogue_batches_seen(library, generation, batch_id, response_json) "
                "VALUES (?, ?, ?, ?)",
                (library, generation, batch_id, json.dumps(response)),
            )
            return response

    def _ingest_snapshot_page(self, conn, library, generation, revision, as_of, payload):
        page_index = _check_nonneg_int(payload.get("page_index"), "page_index")
        total_pages = _check_nonneg_int(payload.get("total_pages"), "total_pages")
        total_tracks = _check_nonneg_int(payload.get("total_tracks"), "total_tracks")
        if total_pages < 1 or page_index >= total_pages:
            raise ValueError("Invalid snapshot page bounds")
        tracks = payload.get("tracks")
        if not isinstance(tracks, list) or len(tracks) > MAX_BATCH_TRACKS:
            raise ValueError("Invalid tracks page")
        validated = [_validate_track(t) for t in tracks]

        # Reject stale revisions if same library+generation already committed a newer revision
        existing = conn.execute(
            "SELECT library, generation, revision FROM catalogue_state WHERE id = 1"
        ).fetchone()
        if existing and existing[0] == library and existing[1] == generation and revision < existing[2]:
            return dict(
                status="ignored_stale",
                committed_revision=existing[2],
                published=False,
            )

        run = conn.execute(
            "SELECT total_pages, total_tracks FROM catalogue_staging_runs "
            "WHERE library = ? AND generation = ? AND revision = ?",
            (library, generation, revision),
        ).fetchone()
        if run:
            if run[0] != total_pages or run[1] != total_tracks:
                raise ValueError("Conflicting snapshot run metadata")
        else:
            conn.execute(
                "INSERT INTO catalogue_staging_runs(library, generation, revision, total_pages, total_tracks, as_of) "
                "VALUES (?, ?, ?, ?, ?, ?)",
                (library, generation, revision, total_pages, total_tracks, as_of),
            )

        conn.execute(
            "INSERT OR REPLACE INTO catalogue_staging_pages(library, generation, revision, page_index, tracks_json) "
            "VALUES (?, ?, ?, ?, ?)",
            (library, generation, revision, page_index, json.dumps(validated)),
        )

        staged_pages = conn.execute(
            "SELECT page_index, tracks_json FROM catalogue_staging_pages "
            "WHERE library = ? AND generation = ? AND revision = ? ORDER BY page_index",
            (library, generation, revision),
        ).fetchall()

        if len(staged_pages) < total_pages:
            committed_rev = existing[2] if (existing and existing[0] == library and existing[1] == generation) else 0
            return dict(
                status="staged",
                staged_pages=len(staged_pages),
                total_pages=total_pages,
                committed_revision=committed_rev,
                published=False,
            )

        # All pages arrived: validate unique track IDs and exact total_tracks before atomic publish
        merged = {}
        for _, raw_page in staged_pages:
            for t in json.loads(raw_page):
                if t["id"] in merged:
                    raise ValueError(f"Duplicate track ID in snapshot: {t['id']}")
                merged[t["id"]] = t
        if len(merged) != total_tracks:
            raise ValueError(
                f"Snapshot track count mismatch: expected {total_tracks}, got {len(merged)}"
            )

        # Atomic publish (runs inside the same SQLite transaction)
        conn.execute("DELETE FROM catalogue_tracks")
        conn.executemany(
            "INSERT INTO catalogue_tracks(library, generation, track_id, track_json) VALUES (?, ?, ?, ?)",
            [(library, generation, tid, json.dumps(t)) for tid, t in merged.items()],
        )
        conn.execute(
            "INSERT INTO catalogue_state(id, library, generation, revision, as_of, track_count) "
            "VALUES (1, ?, ?, ?, ?, ?) "
            "ON CONFLICT(id) DO UPDATE SET library=excluded.library, generation=excluded.generation, "
            "revision=excluded.revision, as_of=excluded.as_of, track_count=excluded.track_count",
            (library, generation, revision, as_of, len(merged)),
        )
        conn.execute(
            "DELETE FROM catalogue_staging_pages WHERE library = ? AND generation = ? AND revision <= ?",
            (library, generation, revision),
        )
        conn.execute(
            "DELETE FROM catalogue_staging_runs WHERE library = ? AND generation = ? AND revision <= ?",
            (library, generation, revision),
        )
        return dict(
            status="committed",
            committed_revision=revision,
            track_count=len(merged),
            published=True,
        )

    def _ingest_delta(self, conn, library, generation, revision, as_of, payload):
        base_revision = _check_nonneg_int(payload.get("base_revision"), "base_revision")
        upserts = payload.get("upserts", [])
        deletions = payload.get("deletions", [])
        if not isinstance(upserts, list) or len(upserts) > MAX_BATCH_TRACKS:
            raise ValueError("Invalid upserts")
        if not isinstance(deletions, list) or len(deletions) > MAX_BATCH_TRACKS:
            raise ValueError("Invalid deletions")
        validated_upserts = [_validate_track(t) for t in upserts]
        validated_deletions = [_check_nonempty_str(tid, "deletion track_id") for tid in deletions]

        existing = conn.execute(
            "SELECT library, generation, revision FROM catalogue_state WHERE id = 1"
        ).fetchone()
        if not existing or existing[0] != library or existing[1] != generation:
            raise IngestConflictError("No base snapshot for library/generation", 0)
        committed_rev = existing[2]
        if revision <= committed_rev:
            return dict(
                status="ignored_stale",
                committed_revision=committed_rev,
                published=False,
            )
        if base_revision != committed_rev:
            raise IngestConflictError(
                f"Revision gap: expected base {committed_rev}, got {base_revision}",
                committed_rev,
            )

        for tid in validated_deletions:
            conn.execute(
                "DELETE FROM catalogue_tracks WHERE library = ? AND generation = ? AND track_id = ?",
                (library, generation, tid),
            )
        for t in validated_upserts:
            conn.execute(
                "INSERT OR REPLACE INTO catalogue_tracks(library, generation, track_id, track_json) "
                "VALUES (?, ?, ?, ?)",
                (library, generation, t["id"], json.dumps(t)),
            )
        track_count = conn.execute(
            "SELECT COUNT(*) FROM catalogue_tracks WHERE library = ? AND generation = ?",
            (library, generation),
        ).fetchone()[0]
        conn.execute(
            "UPDATE catalogue_state SET revision = ?, as_of = ?, track_count = ? WHERE id = 1",
            (revision, as_of, track_count),
        )
        return dict(
            status="committed",
            committed_revision=revision,
            track_count=track_count,
            published=True,
        )

    def ingest_history_batch(self, payload):
        """Accept ordered listening events, deduplicate by event_id, and track coverage gaps."""
        if not isinstance(payload, dict) or payload.get("version") != 1:
            raise ValueError("Expected a v1 history batch")
        library = _check_nonempty_str(payload.get("library"), "library")
        generation = _check_nonempty_str(str(payload.get("generation", "")), "generation")
        batch_id = _check_nonempty_str(payload.get("batch_id"), "batch_id")
        seq_start = _check_nonneg_int(payload.get("seq_start"), "seq_start")
        seq_end = _check_nonneg_int(payload.get("seq_end"), "seq_end")
        if seq_end < seq_start:
            raise ValueError("Invalid sequence range")
        events = payload.get("events", [])
        if not isinstance(events, list) or len(events) > MAX_BATCH_EVENTS:
            raise ValueError("Invalid events list")
        validated_events = [_validate_event(e) for e in events]
        incoming_gaps = payload.get("coverage_gaps", [])
        if not isinstance(incoming_gaps, list) or not all(isinstance(g, dict) for g in incoming_gaps):
            raise ValueError("Invalid coverage_gaps")
        unclean_shutdown = bool(payload.get("unclean_shutdown", False))
        as_of = payload.get("as_of")
        as_of = _check_nonempty_str(as_of, "as_of") if as_of is not None else utc_now_iso()

        with self._connect() as conn:
            seen = conn.execute(
                "SELECT response_json FROM history_batches_seen "
                "WHERE library = ? AND generation = ? AND batch_id = ?",
                (library, generation, batch_id),
            ).fetchone()
            if seen:
                resp = json.loads(seen[0])
                resp["deduplicated"] = True
                return resp

            row = conn.execute(
                "SELECT committed_seq, coverage_status, gaps_json "
                "FROM history_state WHERE library = ? AND generation = ?",
                (library, generation),
            ).fetchone()
            committed_seq = row[0] if row else 0
            coverage_status = row[1] if row else "complete"
            gaps = json.loads(row[2]) if row else []

            if seq_start > committed_seq + 1:
                gaps.append(dict(
                    kind="sequence_gap",
                    from_seq=committed_seq + 1,
                    to_seq=seq_start - 1,
                    recorded_at=as_of,
                ))
                coverage_status = "incomplete"

            for g in incoming_gaps:
                gaps.append(g)
                coverage_status = "incomplete"

            if unclean_shutdown:
                gaps.append(dict(kind="unclean_shutdown", recorded_at=as_of))
                coverage_status = "unknown_after_unclean_shutdown"

            inserted = 0
            for ev in validated_events:
                cur = conn.execute(
                    "INSERT OR IGNORE INTO history_events("
                    "library, generation, event_id, seq, session_id, track_id, "
                    "event_type, utc_ms, listened_seconds, source, reason"
                    ") VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    (
                        library,
                        generation,
                        ev["event_id"],
                        ev["seq"],
                        ev["session_id"],
                        ev["track_id"],
                        ev["event_type"],
                        ev["utc_ms"],
                        ev["listened_seconds"],
                        ev["source"],
                        ev["reason"],
                    ),
                )
                inserted += cur.rowcount

            new_seq = max(committed_seq, seq_end)
            # Keep bounded gap log (most recent 64 entries)
            gaps = gaps[-64:]
            conn.execute(
                "INSERT INTO history_state(library, generation, committed_seq, as_of, coverage_status, gaps_json) "
                "VALUES (?, ?, ?, ?, ?, ?) "
                "ON CONFLICT(library, generation) DO UPDATE SET "
                "committed_seq=excluded.committed_seq, as_of=excluded.as_of, "
                "coverage_status=excluded.coverage_status, gaps_json=excluded.gaps_json",
                (library, generation, new_seq, as_of, coverage_status, json.dumps(gaps)),
            )

            response = dict(
                status="committed",
                committed_seq=new_seq,
                inserted=inserted,
                duplicates=len(validated_events) - inserted,
                coverage_status=coverage_status,
            )
            conn.execute(
                "INSERT INTO history_batches_seen(library, generation, batch_id, response_json) "
                "VALUES (?, ?, ?, ?)",
                (library, generation, batch_id, json.dumps(response)),
            )
            return response

    def record_feedback(self, payload):
        """Store or reverse an explicit track preference ('favorite', 'dislike', or 'neutral')."""
        if not isinstance(payload, dict) or payload.get("version") != 1:
            raise ValueError("Expected a v1 feedback request")
        state = self.committed_catalogue_state()
        if not state:
            raise ValueError("No committed catalogue snapshot")
        track_id = _check_nonempty_str(payload.get("track_id"), "track_id")
        preference = _check_nonempty_str(payload.get("preference"), "preference").lower()
        if preference not in VALID_PREFERENCES:
            raise ValueError("Preference must be favorite, dislike, or neutral")
        request_id = payload.get("request_id")
        if request_id is not None:
            request_id = _check_nonempty_str(request_id, "request_id")
        event_id = payload.get("event_id")
        if event_id is not None:
            event_id = _check_nonempty_str(event_id, "event_id")
        library = state["library"]
        generation = state["generation"]
        now = utc_now_iso()
        with self._connect() as conn:
            exists = conn.execute(
                "SELECT 1 FROM catalogue_tracks WHERE library = ? AND generation = ? AND track_id = ?",
                (library, generation, track_id),
            ).fetchone()
            if not exists:
                raise ValueError("Unknown track_id")
            if preference == "neutral":
                conn.execute(
                    "DELETE FROM track_feedback WHERE library = ? AND generation = ? AND track_id = ?",
                    (library, generation, track_id),
                )
            else:
                conn.execute(
                    "INSERT INTO track_feedback(library, generation, track_id, preference, request_id, event_id, updated_at) "
                    "VALUES (?, ?, ?, ?, ?, ?, ?) "
                    "ON CONFLICT(library, generation, track_id) DO UPDATE SET "
                    "preference=excluded.preference, request_id=excluded.request_id, "
                    "event_id=excluded.event_id, updated_at=excluded.updated_at",
                    (library, generation, track_id, preference, request_id, event_id, now),
                )
        return dict(
            status="saved",
            library=library,
            track_id=track_id,
            preference=preference,
            reversible=True,
            updated_at=now,
        )
