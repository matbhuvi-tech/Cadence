//! Durable channels use SQLite as the queue. Only the existing idle worker claims work.
use rusqlite::{params, Connection, Result, Transaction};

const ALGORITHM: i64 = 2;

pub(super) fn mb_deep() -> bool {
    std::env::var("CADENCE_MUSICBRAINZ_DEEP").is_ok_and(|v| v == "1")
}

// Drain old retries in bounded transactions. No provider state or paid response is reset.
fn reroute(tx: &Transaction, now: i64) -> Result<usize> {
    if mb_deep() {
        return Ok(0);
    }
    const KEY: &str = "acoustid_only_musicbrainz_v1";
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_migration_checkpoints WHERE migration_key=? AND completed_at IS NOT NULL)",[KEY],|r|r.get::<_,bool>(0))? {return Ok(0);}
    tx.execute(
        "INSERT OR IGNORE INTO enrichment_migration_checkpoints(migration_key,cursor_track_id)
        SELECT ?,CAST(COALESCE(MAX(job_id),0) AS TEXT) FROM enrichment_jobs",
        [KEY],
    )?;
    let jobs = {
        let mut stmt=tx.prepare("SELECT j.job_id,j.release_id,j.track_id,
            CASE WHEN a.status IN ('needs_review','pending','no_match') AND a.raw_signature<>'' AND instr(j.evidence_signature,a.raw_signature||':')=1 THEN a.raw_signature END
            FROM enrichment_jobs j LEFT JOIN enrichment_album_state a USING(release_id)
            WHERE j.provider='musicbrainz' AND j.status IN ('pending','leased','blocked')
            AND j.job_id <= (SELECT CAST(cursor_track_id AS INTEGER) FROM enrichment_migration_checkpoints WHERE migration_key=?1)
            ORDER BY j.job_id LIMIT 64")?;
        let rows = stmt
            .query_map([KEY], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>>>()?;
        rows
    };
    for (job, id, track, raw) in &jobs {
        tx.execute("UPDATE enrichment_jobs SET status='superseded',next_attempt_at=0,lease_expiry=0,last_error='routed_to_deep',updated_at=? WHERE job_id=?",params![now,job])?;
        let Some(raw) = raw else { continue };
        // Backfill saved provider results from the previous engine before the
        // parent consumes them. Keep newer evidence if this release recurs.
        if track.is_empty() {
            tx.execute("INSERT OR IGNORE INTO enrichment_stage_cache
                SELECT j.release_id,j.provider,j.strategy,j.evidence_signature,j.strategy_version,e.candidates_json,j.updated_at
                FROM enrichment_jobs j JOIN enrichment_job_evidence e USING(job_id)
                WHERE j.release_id=? AND j.status='completed' AND j.field='album_metadata'
                AND j.provider IN ('apple_music','wikimedia','qwen') AND instr(j.evidence_signature,?||':')=1
                ORDER BY j.updated_at DESC",params![id,raw])?;
        }
        if !track.is_empty() {
            tx.execute("UPDATE enrichment_track_state SET next_retry_at=? WHERE track_id=? AND release_id=? AND (status='pending' OR (status='needs_review' AND next_retry_at>0))",params![now,track,id])?;
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM enrichment_cycles WHERE release_id=? AND raw=?)",
            params![id, raw],
            |r| r.get::<_, bool>(0),
        )? {
            continue;
        }
        super::schedule::enqueue_deep_album(tx, id, raw, now)?;
        tx.execute("UPDATE enrichment_jobs SET next_attempt_at=MIN(next_attempt_at,?3),status='pending' WHERE release_id=?1 AND evidence_signature=?2 AND strategy='album_lookup' AND status IN ('pending','superseded','completed')
          AND NOT EXISTS(SELECT 1 FROM enrichment_batches WHERE release_id=?1 AND state IN ('queued','running','sending'))",params![id,raw,now])?;
    }
    if jobs.len() < 64 {
        tx.execute("UPDATE enrichment_migration_checkpoints SET completed_at=CURRENT_TIMESTAMP WHERE migration_key=?",[KEY])?;
    }
    Ok(jobs.len())
}

pub(super) fn finish(
    tx: &Transaction,
    id: &str,
    raw: &str,
    model: &str,
    researched: bool,
    now: i64,
) -> Result<()> {
    tx.execute("INSERT OR REPLACE INTO enrichment_cycles(release_id,raw,algorithm,model,researched,finished)
        VALUES(?,?,?,?,?,?)",params![id,raw,ALGORITHM,model,researched,now])?;
    Ok(())
}

// Transfer a bounded FIFO slice. Never reset a provider deadline, revive a locked
// album, remove saved responses, or turn an old request straight into a paid call.
pub(super) fn advance(
    db: &mut Connection,
    now: i64,
    model: &str,
    idle: impl Fn() -> bool,
) -> Result<usize> {
    if !idle() {
        return Ok(0);
    }
    // Finish the old backlog before admitting a new fingerprint retry under the
    // same job ID. Recheck playback between each small transaction.
    let mut reconsidered = 0;
    loop {
        if !idle() {
            return Ok(reconsidered);
        }
        let slice = db.transaction()?;
        let moved = reroute(&slice, now)?;
        if !idle() {
            return Ok(reconsidered);
        }
        slice.commit()?;
        reconsidered += moved;
        if moved < 64 {
            break;
        }
    }
    let tx = db.transaction()?;
    // One-time reconsideration of parents parked behind optional lookups.
    // Preserve child deadlines, existing leases, FIFO order and paid requests.

    if tx.execute(
        "INSERT OR IGNORE INTO enrichment_migration_checkpoints(migration_key,completed_at)
        VALUES('independent_album_research_v1',CURRENT_TIMESTAMP)",
        [],
    )? == 1
    {
        reconsidered+=tx.execute("UPDATE enrichment_jobs AS d SET next_attempt_at=?1
          WHERE d.strategy='album_lookup' AND d.status='pending' AND d.next_attempt_at>?1
          AND EXISTS(SELECT 1 FROM enrichment_album_state a WHERE a.release_id=d.release_id
            AND a.raw_signature=d.evidence_signature AND a.status IN ('pending','needs_review','no_match'))
          AND EXISTS(SELECT 1 FROM enrichment_jobs m WHERE m.release_id=d.release_id AND m.pass='deep'
            AND m.strategy='provider_album_lookup' AND m.provider='musicbrainz' AND m.status='pending')
          AND NOT EXISTS(SELECT 1 FROM enrichment_batches b WHERE b.release_id=d.release_id
            AND b.state IN ('queued','running','sending'))",[now])?;
    }
    let rows = {
        let mut q=tx.prepare("SELECT j.job_id,j.release_id,a.raw_signature FROM enrichment_jobs j
          LEFT JOIN enrichment_album_state a ON a.release_id=j.release_id AND a.status IN ('pending','needs_review','no_match')
            AND a.raw_signature<>'' AND instr(j.evidence_signature,a.raw_signature||':')=1
          WHERE j.strategy='grounded_lookup' AND j.status IN ('pending','leased')
          ORDER BY j.job_id LIMIT 64")?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>>>()?;
        rows
    };
    for (job, id, raw) in &rows {
        if !idle() {
            return Ok(0);
        }
        if let Some(raw) = raw {
            super::schedule::enqueue_deep_album(&tx, id, raw, now)?;
            tx.execute("UPDATE enrichment_jobs SET next_attempt_at=MIN(next_attempt_at,?3),updated_at=?3
              WHERE release_id=?1 AND evidence_signature=?2 AND strategy='album_lookup' AND status='pending'",params![id,raw,now])?;
        }
        tx.execute("UPDATE enrichment_jobs SET status='superseded',lease_expiry=0,updated_at=? WHERE job_id=?",params![now,job])?;
    }
    if !idle() {
        return Ok(0);
    }
    let reopened=tx.execute("UPDATE enrichment_jobs SET status='pending',next_attempt_at=?1,updated_at=?1,deferrals=0
      WHERE job_id IN (SELECT j.job_id FROM enrichment_jobs j JOIN enrichment_cycles c USING(release_id)
        JOIN enrichment_album_state a USING(release_id)
        WHERE j.strategy='album_lookup' AND j.status='completed' AND j.evidence_signature=c.raw AND c.raw=a.raw_signature
        AND a.status IN ('needs_review','no_match') AND (c.algorithm<?2 OR
          (c.researched=1 AND ?3<>'' AND c.model<>?3))
        ORDER BY c.finished,j.job_id LIMIT 64)",params![now,ALGORITHM,model])?;
    if !idle() {
        return Ok(0);
    }
    tx.commit()?;
    Ok(rows.len() + reopened + reconsidered)
}

#[test]
fn legacy_handoff_is_atomic_idempotent_and_versioned() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    db.execute_batch("INSERT INTO enrichment_album_state(release_id,status,raw_signature) VALUES('r','needs_review','raw');
        INSERT INTO enrichment_jobs(release_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at)
        VALUES('r','album_metadata','deep','grounded_lookup','gemini',10,'pending',999,'raw:0:auto',1,0);
        INSERT INTO enrichment_batches(release_id,signature,account,raw,revision,payload,state,created) VALUES('r','s','a','raw',0,'{}','running',0);")?;
    assert_eq!(advance(&mut db, 10, "old", || false)?, 0);
    assert_eq!(advance(&mut db, 10, "old", || true)?, 1);
    assert_eq!(advance(&mut db, 10, "old", || true)?, 0);
    let job = super::schedule::claim_deep_album(&mut db, 10)?.unwrap();
    let tx = db.transaction()?;
    assert!(super::schedule::acknowledge_deep_album(
        &tx, &job, "raw", 11
    )?);
    finish(&tx, "r", "raw", "old", true, 11)?;
    tx.commit()?;
    assert_eq!(advance(&mut db, 12, "old", || true)?, 0);
    assert_eq!(advance(&mut db, 12, "new", || true)?, 1);
    assert_eq!(advance(&mut db, 13, "new", || true)?, 0);
    assert_eq!(
        db.query_row("SELECT state FROM enrichment_batches", [], |r| r
            .get::<_, String>(0))?,
        "running"
    );
    Ok(())
}

#[test]
fn provider_failures_park_without_blocking_siblings() -> Result<()> {
    use super::schedule::{claim_provider_album, finish_provider_album, ProviderAlbumAdmission::*};
    let mut db = Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    for now in [1, 100, 1000, 5000] {
        let Ready(job) = claim_provider_album(&mut db, "r", "apple_music", "deep", "raw", now)?
        else {
            panic!()
        };
        assert!(finish_provider_album::<()>(
            &mut db,
            job,
            now,
            &Err(super::providers::ProviderError::Transient("timeout".into()))
        )?);
    }
    assert!(matches!(
        claim_provider_album(&mut db, "r", "apple_music", "deep", "raw", 10000)?,
        Blocked
    ));
    assert!(matches!(
        claim_provider_album(&mut db, "r", "musicbrainz", "deep", "raw", 10000)?,
        Ready(_)
    ));
    Ok(())
}

#[test]
fn musicbrainz_retry_hands_off_without_new_request() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    db.execute_batch("INSERT INTO enrichment_album_state(release_id,status,raw_signature) VALUES('r','needs_review','raw');
        INSERT INTO enrichment_jobs(release_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at)
        VALUES('r','album_metadata','deep','album_lookup','',10,'pending',999,'raw',1,0),
        ('r','album_metadata','deep','provider_album_lookup','musicbrainz',10,'pending',999,'raw:0:auto',1,0);")?;
    assert!(advance(&mut db, 10, "", || true)? > 0);
    assert_eq!(
        db.query_row(
            "SELECT next_attempt_at FROM enrichment_jobs WHERE provider='musicbrainz'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        0
    );
    assert!(super::schedule::claim_deep_album(&mut db, 10)?.is_some());
    assert_eq!(advance(&mut db, 11, "", || true)?, 0);
    Ok(())
}

#[test]
fn migrate_multiple_slices_and_protect_finished_locked_and_paid_work() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    for n in 0..70 {
        let id = n.to_string();
        let status = if n == 0 {
            "user_locked"
        } else if n == 1 {
            "auto_applied"
        } else {
            "needs_review"
        };
        db.execute(
            "INSERT INTO enrichment_album_state(release_id,status,raw_signature) VALUES(?,?,'raw')",
            params![id, status],
        )?;
        db.execute("INSERT INTO enrichment_jobs(release_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at)
            VALUES(?,'album_metadata','deep','provider_album_lookup','musicbrainz',10,'pending',999,'raw:0:auto',1,0)",[id])?;
    }
    db.execute_batch("INSERT INTO enrichment_cycles VALUES('2','raw',1,'test',0,1);
        INSERT INTO enrichment_batches(release_id,signature,account,raw,revision,payload,state,created) VALUES('3','s','a','raw',0,'{}','running',0);")?;
    assert_eq!(advance(&mut db, 10, "", || false)?, 0);
    assert_eq!(advance(&mut db, 10, "", || true)?, 70);
    assert_eq!(advance(&mut db, 11, "", || true)?, 0);
    assert_eq!(db.query_row("SELECT count(*) FROM enrichment_jobs WHERE status='pending' AND strategy='album_lookup'",[],|r|r.get::<_,i64>(0))?,67);
    assert_eq!(db.query_row("SELECT count(*) FROM enrichment_jobs WHERE provider='musicbrainz' AND status='pending'",[],|r|r.get::<_,i64>(0))?,0);
    assert_eq!(
        db.query_row("SELECT state FROM enrichment_batches", [], |r| r
            .get::<_, String>(0))?,
        "running"
    );
    Ok(())
}
