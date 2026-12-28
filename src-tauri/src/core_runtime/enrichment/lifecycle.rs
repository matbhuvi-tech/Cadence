//! Durable channels use SQLite as the queue. Only the existing idle worker claims work.
use rusqlite::{params, Connection, Result, Transaction};

const ALGORITHM: i64 = 1;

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
    let tx = db.transaction()?;
    // One-time reconsideration of parents parked behind optional lookups.
    // Preserve child deadlines, existing leases, FIFO order and paid requests.
    let mut reconsidered = 0;
    if tx.execute(
        "INSERT OR IGNORE INTO enrichment_migration_checkpoints(migration_key,completed_at)
        VALUES('independent_album_research_v1',CURRENT_TIMESTAMP)",
        [],
    )? == 1
    {
        reconsidered=tx.execute("UPDATE enrichment_jobs AS d SET next_attempt_at=?1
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
fn optional_recovery_preserves_provider_deadline() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    db.execute_batch("INSERT INTO enrichment_album_state(release_id,status,raw_signature) VALUES('r','needs_review','raw');
        INSERT INTO enrichment_jobs(release_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at)
        VALUES('r','album_metadata','deep','album_lookup','',10,'pending',999,'raw',1,0),
        ('r','album_metadata','deep','provider_album_lookup','musicbrainz',10,'pending',999,'raw:0:auto',1,0);")?;
    assert_eq!(advance(&mut db, 10, "", || true)?, 1);
    assert_eq!(
        db.query_row(
            "SELECT next_attempt_at FROM enrichment_jobs WHERE provider='musicbrainz'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        999
    );
    assert!(super::schedule::claim_deep_album(&mut db, 10)?.is_some());
    assert_eq!(advance(&mut db, 11, "", || true)?, 0);
    Ok(())
}
