//! Durable deep album scheduling over the existing matcher and album-state queue.
//! Quick album work and track/artwork work continue to use their existing durable queues.
use rusqlite::{params, Connection, OptionalExtension, Result, Transaction};

pub const DEEP_IDLE_MS: u64 = 30 * 60 * 1000;
pub const EXPENSIVE_IDLE_MS: u64 = 2 * 60 * 60 * 1000;
const LEASE_SECS: i64 = 1800;

/// Three import-priority slots followed by one reserved backlog slot.
pub(crate) fn reserved_backlog_slot(slot: u64) -> bool {
    slot % 4 == 3
}

#[derive(Debug)]
pub(crate) struct DeepAlbumJob {
    pub id: i64,
    pub release_id: String,
    lease: i64,
}

pub(crate) fn enqueue_deep_album(
    tx: &Transaction,
    release_id: &str,
    signature: &str,
    now: i64,
) -> Result<()> {
    tx.execute("INSERT OR IGNORE INTO enrichment_jobs(release_id,field,pass,strategy,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES(?1,'album_metadata','deep','album_lookup',20,'pending',?2,?3,1,?4)",params![release_id,now,signature,now])?;
    Ok(())
}

pub(crate) fn claim_deep_album(conn: &mut Connection, now: i64) -> Result<Option<DeepAlbumJob>> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute("UPDATE enrichment_jobs SET status='superseded',lease_expiry=0,updated_at=?1 WHERE strategy='album_lookup' AND status IN ('pending','leased') AND NOT EXISTS(SELECT 1 FROM enrichment_album_state a WHERE a.release_id=enrichment_jobs.release_id AND a.raw_signature=enrichment_jobs.evidence_signature AND (a.status IN ('pending','needs_review','no_match')))",[now])?;
    let row = tx.query_row("SELECT job_id,release_id FROM enrichment_jobs WHERE pass='deep' AND strategy='album_lookup' AND next_attempt_at<=?1 AND (status='pending' OR (status='leased' AND lease_expiry<=?1)) ORDER BY updated_at,job_id LIMIT 1",[now],|r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional()?;
    let job = if let Some((id, release_id)) = row {
        let lease = now + LEASE_SECS;
        tx.execute("UPDATE enrichment_jobs SET status='leased',lease_expiry=?2,updated_at=?3 WHERE job_id=?1",params![id,lease,now])?;
        Some(DeepAlbumJob {
            id,
            release_id,
            lease,
        })
    } else {
        None
    };
    tx.commit()?;
    Ok(job)
}

pub(crate) fn finish_deep_album(
    conn: &Connection,
    job: &DeepAlbumJob,
    now: i64,
    completed: bool,
) -> Result<bool> {
    let retry: Option<i64> = conn
        .query_row(
            "SELECT next_retry_at FROM enrichment_album_state WHERE release_id=?1",
            [&job.release_id],
            |r| r.get(0),
        )
        .optional()?;
    let deferred = retry.is_some_and(|d| d > now) || !completed;
    let status = if deferred { "pending" } else { "completed" };
    let next = if deferred {
        retry.unwrap_or(0).max(now + 60)
    } else {
        0
    };
    Ok(conn.execute("UPDATE enrichment_jobs SET status=?3,lease_expiry=0,next_attempt_at=?4,deferrals=deferrals+?5,updated_at=?6 WHERE job_id=?1 AND status='leased' AND lease_expiry=?2 AND lease_expiry>?6",params![job.id,job.lease,status,next,i64::from(deferred),now])?==1)
}

/// Called inside the same transaction that commits overlays/state. An expired or
/// superseded lease cannot acknowledge a result; rollback also rolls back the ack.
pub(crate) fn acknowledge_deep_album(
    tx: &Transaction,
    job: &DeepAlbumJob,
    signature: &str,
    now: i64,
) -> Result<bool> {
    Ok(tx.execute("UPDATE enrichment_jobs SET status='completed',next_attempt_at=0,lease_expiry=0,updated_at=?4 WHERE job_id=?1 AND status='leased' AND lease_expiry=?2 AND lease_expiry>?4 AND evidence_signature=?3",params![job.id,job.lease,signature,now])?==1)
}

/// Atomically transfer the current quick provider jobs to the deep owner.
    /// Reuse completed Active evidence, including an empty result. Pending deadlines
    /// are inherited, not reset. Quick evidence is removed only after its
    /// replacement is durable in the same transaction.
pub(crate) fn handoff_quick_album(tx:&Transaction,job:&DeepAlbumJob,raw_signature:&str,signature:&str,now:i64)->Result<bool> {
    let valid:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_jobs WHERE job_id=?1 AND status='leased' AND lease_expiry=?2 AND lease_expiry>?3 AND evidence_signature=?4)",params![job.id,job.lease,now,raw_signature],|r|r.get(0))?;
    if !valid { return Ok(false); }
    tx.execute("INSERT OR IGNORE INTO enrichment_stage_cache
        SELECT j.release_id,j.provider,j.strategy,j.evidence_signature,j.strategy_version,e.candidates_json,j.updated_at
        FROM enrichment_jobs j JOIN enrichment_job_evidence e USING(job_id)
        WHERE j.release_id=?1 AND j.pass='quick' AND j.field='album_metadata' AND j.status='completed'
        AND j.provider IN ('apple_music','wikimedia','qwen') AND j.evidence_signature=?2 ORDER BY j.updated_at DESC",params![job.release_id,signature])?;
    tx.execute("INSERT OR IGNORE INTO enrichment_jobs(release_id,track_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,deferrals,last_error,updated_at)
        SELECT release_id,track_id,field,'deep',strategy,provider,priority,'pending',
            CASE WHEN status='completed' THEN ?3 WHEN status='leased' THEN MAX(next_attempt_at,lease_expiry) ELSE next_attempt_at END,
            evidence_signature,strategy_version,deferrals,last_error,?3 FROM enrichment_jobs
        WHERE release_id=?1 AND pass='quick' AND strategy IN ('provider_album_lookup','film_soundtrack','album_alignment') AND evidence_signature=?2 AND status IN ('pending','leased','completed')",params![job.release_id,signature,now])?;
    tx.execute("INSERT OR IGNORE INTO enrichment_job_evidence(job_id,candidates_json)
        SELECT d.job_id,e.candidates_json FROM enrichment_jobs q JOIN enrichment_job_evidence e ON e.job_id=q.job_id JOIN enrichment_jobs d
        ON d.release_id=q.release_id AND d.track_id=q.track_id AND d.field=q.field AND d.pass='deep' AND d.strategy=q.strategy AND d.provider=q.provider AND d.evidence_signature=q.evidence_signature AND d.strategy_version=q.strategy_version
        WHERE q.release_id=?1 AND q.pass='quick' AND q.strategy IN ('provider_album_lookup','film_soundtrack','album_alignment') AND q.evidence_signature=?2 AND q.status='completed' AND q.updated_at>?3-2592000 AND d.status IN ('pending','leased')",params![job.release_id,signature,now])?;
    tx.execute("UPDATE enrichment_jobs SET status=CASE WHEN status='completed' AND evidence_signature=?2 THEN 'consumed' ELSE 'superseded' END,lease_expiry=0,updated_at=?3 WHERE release_id=?1 AND pass='quick' AND strategy IN ('provider_album_lookup','film_soundtrack','album_alignment') AND status IN ('pending','leased','completed')",params![job.release_id,signature,now])?;
    tx.execute("DELETE FROM enrichment_job_evidence WHERE job_id IN (SELECT job_id FROM enrichment_jobs WHERE release_id=?1 AND pass='quick' AND strategy IN ('provider_album_lookup','film_soundtrack','album_alignment') AND status IN ('consumed','superseded'))",[&job.release_id])?;
    Ok(true)
}

pub(crate) fn deferred_album_seed(conn:&Connection,release_id:&str,provider:&str,signature:&str)->Result<Vec<super::matcher::CandidateAlbum>> {
    let payload:Option<String>=conn.query_row("SELECT e.candidates_json FROM enrichment_jobs j JOIN enrichment_job_evidence e ON e.job_id=j.job_id WHERE j.release_id=?1 AND j.provider=?2 AND j.evidence_signature=?3 AND j.pass='deep' AND j.strategy='provider_album_lookup' AND j.status='pending' AND j.updated_at>?4",params![release_id,provider,signature,super::schema::epoch_secs()-30*86400],|r|r.get(0)).optional()?;
    Ok(payload.and_then(|p|serde_json::from_str(&p).ok()).unwrap_or_default())
}

/// A provider sub-job owns a single album search and its bounded result evidence.
/// The parent album matcher still combines candidate sets and owns all overlays.
pub(crate) enum ProviderAlbumAdmission<T = super::matcher::CandidateAlbum> {
    Ready(ProviderAlbumLease),
    Cached(Vec<T>),
    Deferred(i64),
    Blocked,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProviderAlbumLease {
    pub id: i64,
    pub expiry: i64,
}

pub(crate) fn claim_provider_album(
    conn: &mut Connection,
    release_id: &str,
    provider: &str,
    pass: &str,
    signature: &str,
    now: i64,
) -> Result<ProviderAlbumAdmission> {
    claim_provider_search(
        conn,
        release_id,
        "",
        "album_metadata",
        "provider_album_lookup",
        provider,
        pass,
        signature,
        now,
    )
}

/// The parent wakes for the earliest outstanding sibling; each provider
/// remains independently fenced by its own durable deadline and circuit.
pub(crate) fn next_album_provider_retry(
    conn: &Connection,
    release_id: &str,
    pass: &str,
    signature: &str,
    grounding_signature: Option<&str>,
) -> Result<Option<i64>> {
    conn.query_row("SELECT MIN(next_attempt_at) FROM enrichment_jobs WHERE release_id=?1 AND pass=?2 AND ((strategy IN ('provider_album_lookup','album_alignment','film_soundtrack') AND evidence_signature=?3) OR (strategy='grounded_lookup' AND evidence_signature=?4)) AND status='pending'", params![release_id,pass,signature,grounding_signature], |r|r.get(0))
}

/// Upgrade pending tracks from the old scheduler in bounded idle-only batches.
/// Never reset a child deadline or a provider gate. Old no-op Apple evidence
/// merely makes the parent due so the v2 strategy can replace it.
pub(crate) fn repair_track_retry_batch(conn: &mut Connection, now: i64) -> Result<bool> {
    const KEY: &str = "provider_track_retry_v2";
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute("INSERT OR IGNORE INTO enrichment_migration_checkpoints(migration_key) VALUES(?1)",[KEY])?;
    let (cursor,done):(String,Option<String>)=tx.query_row("SELECT cursor_track_id,completed_at FROM enrichment_migration_checkpoints WHERE migration_key=?1",[KEY],|r|Ok((r.get(0)?,r.get(1)?)))?;
    if done.is_some() { return Ok(true); }
    let ids = {
        let mut stmt=tx.prepare("SELECT track_id FROM enrichment_track_state WHERE status='pending' AND track_id>?1 ORDER BY track_id LIMIT 100")?;
        let rows=stmt.query_map([cursor],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>>>()?;
        rows
    };
    for track in &ids {
        let due:Option<i64>=tx.query_row("SELECT MIN(CASE WHEN provider='apple_music' AND strategy='recording_search' AND strategy_version=1 AND status='completed' THEN ?2 ELSE next_attempt_at END) FROM enrichment_jobs WHERE track_id=?1 AND field='track_artist' AND (status='pending' OR (provider='apple_music' AND strategy='recording_search' AND strategy_version=1 AND status='completed'))",params![track,now],|r|r.get(0))?;
        if let Some(due)=due {
            tx.execute("UPDATE enrichment_track_state SET next_retry_at=MIN(next_retry_at,?2) WHERE track_id=?1 AND status='pending'",params![track,due.max(now)])?;
        }
    }
    if let Some(last)=ids.last() {
        tx.execute("UPDATE enrichment_migration_checkpoints SET cursor_track_id=?2,processed_tracks=processed_tracks+?3 WHERE migration_key=?1",params![KEY,last,ids.len() as i64])?;
    }
    let complete=ids.len()<100;
    if complete { tx.execute("UPDATE enrichment_migration_checkpoints SET completed_at=CURRENT_TIMESTAMP WHERE migration_key=?1",[KEY])?; }
    tx.commit()?;
    Ok(complete)
}

/// Make existing unresolved track parents eligible for the immediate idle
/// Wikimedia strategy without changing any provider-specific restriction.
pub(crate) fn wake_wikimedia_track_batch(conn: &mut Connection, now: i64, idle: impl Fn() -> bool) -> Result<bool> {
    if !idle() { return Ok(false); }
    const KEY: &str = "wikimedia_track_priority_v2";
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute("INSERT OR IGNORE INTO enrichment_migration_checkpoints(migration_key) VALUES(?1)", [KEY])?;
    let (cursor, done): (String, Option<String>) = tx.query_row(
        "SELECT cursor_track_id,completed_at FROM enrichment_migration_checkpoints WHERE migration_key=?1", [KEY],
        |r| Ok((r.get(0)?, r.get(1)?)))?;
    if done.is_some() { return Ok(true); }
    let ids = {
        let mut stmt = tx.prepare("SELECT e.track_id,e.release_id,COALESCE(NULLIF(TRIM(o.value_text),''),t.artist_credit,'') FROM enrichment_track_state e
            JOIN tracks t ON t.id=e.track_id
            LEFT JOIN metadata_overlays o ON o.entity_type='track' AND o.entity_id=t.id AND o.field_name='track_artist'
            WHERE ((e.status='pending' AND e.next_retry_at>?2)
              OR (e.status='needs_review' AND (e.next_retry_at=0 OR e.next_retry_at>?2))
              OR e.status IN ('no_match','failed','unsupported_format')) AND e.track_id>?1
              AND t.is_online!=0 AND NOT EXISTS(SELECT 1 FROM enrichment_jobs j
                WHERE j.track_id=e.track_id AND j.provider='wikimedia' AND j.strategy='soundtrack_credits' AND j.strategy_version>=2)
            ORDER BY e.track_id LIMIT 100")?;
        let rows = stmt.query_map(params![cursor, now], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?)))?.collect::<Result<Vec<_>>>()?;
        rows
    };
    for (track,release,artist) in &ids {
        if !idle() { return Ok(false); }
        let rejected: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_field_rejections WHERE entity_type='track' AND entity_id=?1 AND field_name IN ('track_artist','*'))",[track],|r|r.get(0))?;
        if !rejected && super::matcher::is_missing_track_artist(artist)
            && !super::schema::is_entity_or_field_user_locked(&tx,"release",release,"*")?
            && !super::schema::is_entity_or_field_user_locked(&tx,"track",track,"track_artist")? {
            tx.execute("UPDATE enrichment_track_state SET next_retry_at=?2,
                status=CASE WHEN status='needs_review' THEN status ELSE 'pending' END WHERE track_id=?1", params![track, now])?;
        }
    }
    let complete = ids.len() < 100;
    tx.execute("UPDATE enrichment_migration_checkpoints SET cursor_track_id=COALESCE(?2,cursor_track_id),
        processed_tracks=processed_tracks+?3,completed_at=CASE WHEN ?4 THEN CURRENT_TIMESTAMP ELSE NULL END
        WHERE migration_key=?1", params![KEY, ids.last().map(|r| &r.0), ids.len() as i64, complete])?;
    if !idle() { return Ok(false); }
    tx.commit()?;
    Ok(complete)
}

/// Promote legacy blocked quick albums to the deep lane without changing
/// provider cooldowns. Current source signatures remain lease fences.
#[cfg(test)]
pub(crate) fn repair_album_handoff_batch(conn: &mut Connection, now: i64) -> Result<bool> {
    repair_album_handoff_idle(conn,now,||true)
}

pub(crate) fn repair_album_handoff_idle(conn: &mut Connection, now: i64, idle: impl Fn()->bool) -> Result<bool> {
    if !idle(){return Ok(false);}
    const KEY: &str = "album_credit_repair_v8";
    let tx=conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute("INSERT OR IGNORE INTO enrichment_migration_checkpoints(migration_key) VALUES(?1)",[KEY])?;
    let (cursor,done):(String,Option<String>)=tx.query_row("SELECT cursor_track_id,completed_at FROM enrichment_migration_checkpoints WHERE migration_key=?1",[KEY],|r|Ok((r.get(0)?,r.get(1)?)))?;
    if done.is_some() { return Ok(true); }
    let rows={
        let mut stmt=tx.prepare("SELECT release_id,raw_signature FROM enrichment_album_state WHERE status IN ('pending','needs_review','no_match','auto_applied') AND release_id>?1 ORDER BY release_id LIMIT 100")?;
        let rows=stmt.query_map([cursor],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<Result<Vec<_>>>()?;
        rows
    };
    for (release,sig) in &rows {
        if !idle(){return Ok(false);}
        if !sig.is_empty() {
            super::discovery::repair_roles(&tx,release,sig)?;
            super::listening::repair(&tx,release,sig)?;
            super::listening::repair_singers(&tx,release,sig)?;
            super::listening::recheck(&tx,release,sig)?;
            if super::listening::audited_fields(&tx,release,sig)? {super::schema::reconcile_release_effective_credits(&tx,release)?;}
            let review:bool=tx.query_row("SELECT status='needs_review' AND proposal_json IS NOT NULL AND (vetoes_json='[]' OR (json_array_length(vetoes_json)=1 AND json_extract(vetoes_json,'$[0].code')='TRACK_COUNT_MISMATCH')) FROM enrichment_album_state WHERE release_id=?1",[release],|r|r.get(0))?;
            if review && super::schema::compute_release_raw_signature(&tx,release)?.as_ref()==Some(sig){
                if super::reconciliation::finish(&tx,release,sig)? {continue}
                enqueue_deep_album(&tx,release,sig,now)?;
                tx.execute("UPDATE enrichment_jobs SET status='pending',next_attempt_at=?3 WHERE release_id=?1 AND evidence_signature=?2 AND pass='deep' AND strategy='album_lookup' AND status='completed'",params![release,sig,now])?;
            }
            // Rediscover empty film lookups once with optional local search hints.
            tx.execute("UPDATE enrichment_jobs SET status='pending',next_attempt_at=?2 WHERE release_id=?1
                AND strategy='film_soundtrack' AND status='completed' AND pass='deep'
                AND EXISTS(SELECT 1 FROM enrichment_album_state WHERE release_id=?1 AND status IN ('pending','needs_review','no_match'))
                AND job_id IN (SELECT job_id FROM enrichment_job_evidence WHERE candidates_json='[]')",params![release,now])?;
            // Retry previously empty Wikimedia jobs once. Preserve child backoff
            // and never revive closed or locked album decisions.
            tx.execute("UPDATE enrichment_jobs SET status='pending',next_attempt_at=?3
                WHERE release_id=?1 AND evidence_signature=?2 AND pass='deep'
                AND strategy='album_lookup' AND status IN ('pending','completed')
                AND EXISTS(SELECT 1 FROM enrichment_album_state WHERE release_id=?1 AND status IN ('pending','needs_review','no_match'))
                AND EXISTS(SELECT 1 FROM enrichment_jobs f WHERE f.release_id=?1 AND f.strategy='film_soundtrack'
                    AND ((f.strategy_version IN (1,2) AND f.status IN ('completed','consumed')) OR (f.strategy_version=3 AND f.status IN ('pending','completed')))
                    AND substr(f.evidence_signature,1,length(?2)+1)=?2||':')",params![release,sig,now])?;
        }
        // Retire legacy Apple retries. Leave track-level research untouched.
        if tx.execute("UPDATE enrichment_album_state SET next_retry_at=0,last_error=NULL,attempt_count=0
            WHERE release_id=?1 AND status='auto_applied' AND next_retry_at>0",[release])? != 0 {
            tx.execute("UPDATE enrichment_jobs SET status='superseded',updated_at=?2
                WHERE release_id=?1 AND field='album_metadata' AND status='pending'",params![release,now])?;
            continue;
        }
        // One fresh evaluation for delayed parents only. Child leases and
        // deadlines still control whether each individual request can run.
        tx.execute("UPDATE enrichment_jobs SET next_attempt_at=?3
            WHERE release_id=?1 AND evidence_signature=?2 AND pass='deep'
            AND strategy='album_lookup' AND status='pending' AND next_attempt_at>?3
            AND EXISTS(SELECT 1 FROM enrichment_album_state WHERE release_id=?1 AND status<>'auto_applied')
            AND EXISTS(SELECT 1 FROM enrichment_jobs child WHERE child.release_id=?1
                AND child.field='album_metadata' AND child.provider<>'' AND child.status='pending'
                AND substr(child.evidence_signature,1,length(?2)+1)=?2||':')",params![release,sig,now])?;
        let blocked:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_jobs WHERE release_id=?1 AND pass='quick' AND strategy='provider_album_lookup' AND status='pending' AND substr(evidence_signature,1,length(?2)+1)=?2||':')",params![release,sig],|r|r.get(0))?;
        if blocked && !sig.is_empty() && tx.query_row("SELECT status='pending' FROM enrichment_album_state WHERE release_id=?1",[release],|r|r.get::<_,bool>(0))? {
            enqueue_deep_album(&tx,release,sig,now)?;
        }
    }
    if let Some((last,_))=rows.last() {
        tx.execute("UPDATE enrichment_migration_checkpoints SET cursor_track_id=?2,processed_tracks=processed_tracks+?3 WHERE migration_key=?1",params![KEY,last,rows.len() as i64])?;
    }
    let complete=rows.len()<100;
    if complete { tx.execute("UPDATE enrichment_migration_checkpoints SET completed_at=CURRENT_TIMESTAMP WHERE migration_key=?1",[KEY])?; }
    if !idle(){return Ok(false);}
    tx.commit()?;
    Ok(complete)
}

/// Retire abandoned investigations from old builds, user decisions and
/// changed/deleted catalogue entries. The existing hourly idle maintenance
/// drains at most 100 job rows and 100 request checkpoints per transaction.
pub(crate) fn reap_orphan_provider_jobs(conn:&mut Connection,now:i64)->Result<usize> {
    let tx=conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let ids={
        let mut stmt=tx.prepare("SELECT j.job_id FROM enrichment_jobs j
            LEFT JOIN enrichment_album_state a ON a.release_id=j.release_id AND j.field='album_metadata'
            LEFT JOIN enrichment_track_state t ON t.track_id=j.track_id AND j.field='track_artist'
            WHERE j.provider<>'' AND j.status IN ('pending','leased','completed') AND
            ((j.field='album_metadata' AND (
               a.release_id IS NULL OR (a.status='user_locked' OR (a.status='no_match' AND NOT EXISTS(SELECT 1 FROM enrichment_jobs d WHERE d.release_id=a.release_id AND d.pass='deep' AND d.strategy='album_lookup' AND d.status IN ('pending','leased') AND d.evidence_signature=a.raw_signature))) OR
               substr(j.evidence_signature,1,length(a.raw_signature)+1)<>a.raw_signature||':' OR
               (a.status='auto_applied' AND a.next_retry_at<=0) OR
               (a.status='needs_review' AND a.next_retry_at<=0 AND NOT EXISTS(SELECT 1 FROM enrichment_jobs d WHERE d.release_id=a.release_id AND d.pass='deep' AND d.strategy='album_lookup' AND d.status IN ('pending','leased') AND d.evidence_signature=a.raw_signature))
            )) OR (j.field='track_artist' AND (t.track_id IS NULL OR
               t.status NOT IN ('pending','needs_review') OR (t.status='needs_review' AND t.next_retry_at<=0))))
            ORDER BY j.job_id LIMIT 100")?;
        let rows=stmt.query_map([],|r|r.get::<_,i64>(0))?.collect::<Result<Vec<_>>>()?;
        rows
    };
    for id in &ids {
        tx.execute("UPDATE enrichment_jobs SET status='superseded',lease_expiry=0,updated_at=?2 WHERE job_id=?1",params![id,now])?;
        tx.execute("DELETE FROM enrichment_job_evidence WHERE job_id=?1",[id])?;
    }
    tx.execute("DELETE FROM enrichment_stage_cache WHERE rowid IN (SELECT c.rowid FROM enrichment_stage_cache c WHERE saved<=?1 OR NOT EXISTS(SELECT 1 FROM enrichment_album_state a WHERE a.release_id=c.release_id) LIMIT 100)",[now-super::gate::RAW_RESPONSE_RETENTION_SECS])?;
    tx.execute("DELETE FROM enrichment_steps WHERE rowid IN (SELECT rowid FROM enrichment_steps WHERE updated<? LIMIT 100)",[now-86400])?;
    let removed=tx.execute("DELETE FROM enrichment_album_request_evidence WHERE rowid IN(
        SELECT e.rowid FROM enrichment_album_request_evidence e LEFT JOIN enrichment_album_state a ON a.release_id=e.release_id
        WHERE e.updated_at<=?1-?2
           OR a.release_id IS NULL
           OR substr(e.evidence_signature,1,length(a.raw_signature)+1)<>a.raw_signature||':'
        LIMIT 100)",params![now, super::gate::RAW_RESPONSE_RETENTION_SECS])?;
    tx.commit()?;
    Ok(ids.len()+removed)
}

/// Wake one investigation per call, up to eight circuit recoveries per idle
/// iteration. Provider-wide restrictions are not independent job failures.
/// A persisted deadline and the caller's live gate must both permit recovery;
/// normal parent selection, leases, evidence validation and HTTP admission
/// still own the actual dispatch. Never accelerate transient/credential errors.
pub(crate) fn wake_provider_recovery(
    conn: &mut Connection,
    provider: &str,
    now: i64,
    deep_eligible: bool,
    idle: impl Fn() -> bool,
) -> Result<bool> {
    if !idle() { return Ok(false); }
    // Read first, avoiding an idle writer transaction when nothing can wake.
    // The same selection is repeated under the writer lock before mutation.
    const PICK: &str = "SELECT j.job_id,j.release_id,j.track_id,j.pass,j.next_attempt_at,
        CASE WHEN j.field='track_artist' THEN t.next_retry_at
             WHEN j.pass='deep' THEN d.next_attempt_at ELSE a.next_retry_at END,
        d.job_id
        FROM enrichment_jobs j
        JOIN enrichment_provider_state p ON p.provider=j.provider
        JOIN enrichment_album_state a ON a.release_id=j.release_id
        LEFT JOIN enrichment_track_state t ON t.track_id=j.track_id AND t.release_id=j.release_id
        LEFT JOIN enrichment_jobs d ON d.release_id=j.release_id AND d.pass='deep'
            AND d.strategy='album_lookup' AND d.evidence_signature=a.raw_signature
            AND d.status='pending'
        WHERE j.provider=?1 AND j.status='pending'
          AND j.strategy<>'grounded_lookup'
          AND (SELECT count(*) FROM enrichment_jobs w WHERE w.provider=?1 AND w.last_error='recovered' AND w.status='pending' AND w.next_attempt_at=?2)<CASE WHEN j.last_error='circuit_open' THEN 8 ELSE 1 END
          AND j.last_error IN ('circuit_open','rate_limited')
          AND (j.next_attempt_at>?2 OR CASE WHEN j.field='track_artist' THEN t.next_retry_at
                 WHEN j.pass='deep' THEN d.next_attempt_at ELSE a.next_retry_at END >?2)
          AND p.deadline<=?2
          AND NOT EXISTS(SELECT 1 FROM enrichment_provider_dispatch_fence f
                         WHERE f.provider=j.provider AND f.unknown_until>?2)
          AND substr(j.evidence_signature,1,length(a.raw_signature)+1)=a.raw_signature||':'
          AND a.raw_signature<>''
          AND ((j.field='track_artist' AND j.pass='deep'
                AND j.strategy IN ('recording_search','recording_by_id','soundtrack_credits','soundtrack_targeted_credits','qwen_credit_review')
                AND (t.status='pending' OR (t.status='needs_review' AND t.next_retry_at>0))
                AND a.status<>'user_locked'
                AND EXISTS(SELECT 1 FROM tracks tr WHERE tr.id=j.track_id AND tr.is_online<>0))
            OR (j.field='album_metadata' AND j.strategy IN ('provider_album_lookup','album_alignment','field_research','film_soundtrack','grounded_lookup')
                AND (a.status='pending' OR (a.status='needs_review' AND (a.next_retry_at>0 OR d.job_id IS NOT NULL)) OR (j.pass='deep' AND a.status='no_match'))
                AND EXISTS(SELECT 1 FROM tracks tr WHERE tr.release_id=j.release_id AND tr.is_online<>0)
                AND ((j.pass='deep' AND ?3 AND d.job_id IS NOT NULL)
                     OR (j.pass='quick' AND NOT EXISTS(
                         SELECT 1 FROM enrichment_jobs dp JOIN enrichment_jobs dc
                           ON dc.release_id=dp.release_id AND dc.pass='deep' AND dc.strategy='provider_album_lookup'
                           AND substr(dc.evidence_signature,1,length(dp.evidence_signature)+1)=dp.evidence_signature||':'
                         WHERE dp.release_id=j.release_id AND dp.pass='deep' AND dp.strategy='album_lookup'
                         AND dp.status IN ('pending','leased') AND dp.evidence_signature=a.raw_signature)))))
        ORDER BY j.next_attempt_at,j.updated_at,j.job_id LIMIT 1";
    type Candidate = (i64,String,String,String,i64,i64,Option<i64>);
    let pick = |c: &Connection| -> Result<Option<Candidate>> {
        c.query_row(PICK,params![provider,now,deep_eligible],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).optional()
    };
    if !pick(conn)?.is_some_and(|row| row.4>now || row.5>now) || !idle() {
        return Ok(false);
    }
    let tx=conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if !idle() {return Ok(false);}
    let Some((id,release,track,pass,child_due,parent_due,parent))=pick(&tx)? else {return Ok(false);};
    if child_due<=now && parent_due<=now {return Ok(false);}
    tx.execute("UPDATE enrichment_jobs SET next_attempt_at=MIN(next_attempt_at,?2),last_error='recovered' WHERE job_id=?1 AND status='pending'",params![id,now])?;
    if !track.is_empty() {
        tx.execute("UPDATE enrichment_track_state SET next_retry_at=MIN(next_retry_at,?2) WHERE track_id=?1",params![track,now])?;
    } else {
        tx.execute("UPDATE enrichment_album_state SET next_retry_at=MIN(next_retry_at,?2) WHERE release_id=?1",params![release,now])?;
        if pass=="deep" {
            if let Some(parent)=parent {
                tx.execute("UPDATE enrichment_jobs SET next_attempt_at=MIN(next_attempt_at,?2) WHERE job_id=?1 AND status='pending'",params![parent,now])?;
            }
        }
    }
    if !idle() {return Ok(false);}
    tx.commit()?;
    Ok(true)
}

/// Wake the track parent for the earliest current provider child.
pub(crate) fn next_track_provider_retry(conn: &Connection, track_id: &str, signature: &str) -> Result<Option<i64>> {
    conn.query_row("SELECT MIN(next_attempt_at) FROM enrichment_jobs WHERE track_id=?1 AND field='track_artist' AND status='pending' AND (evidence_signature=?2 OR substr(evidence_signature,1,length(?2)+1)=?2||':')",params![track_id,signature],|r|r.get(0))
}

pub(super) fn stage_cache(db:&Connection,id:&str,provider:&str,strategy:&str,signature:&str,now:i64)->Option<String>{
    let version=if strategy=="film_soundtrack"{4}else{1};
    db.query_row("SELECT payload FROM enrichment_stage_cache WHERE release_id=? AND provider=? AND strategy=? AND signature=? AND (version=? OR (strategy='film_soundtrack' AND version=3 AND payload!='[]')) AND saved>?",
        params![id,provider,strategy,signature,version,now-super::gate::RAW_RESPONSE_RETENTION_SECS],|r|r.get(0)).optional().ok().flatten()
}

pub(crate) fn claim_provider_search<T: serde::de::DeserializeOwned>(
    conn: &mut Connection,
    release_id: &str,
    track_id: &str,
    field: &str,
    strategy: &str,
    provider: &str,
    pass: &str,
    signature: &str,
    now: i64,
) -> Result<ProviderAlbumAdmission<T>> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if pass=="deep" && field=="album_metadata" {
        if let Some(payload)=stage_cache(&tx,release_id,provider,strategy,signature,now) {
            if let Ok(rows)=serde_json::from_str(&payload) {
                tx.execute("UPDATE enrichment_jobs SET status='superseded',lease_expiry=0 WHERE release_id=? AND provider=? AND strategy=? AND pass='deep' AND evidence_signature=? AND status='pending'",
                    params![release_id,provider,strategy,signature])?;
                tx.execute("INSERT OR REPLACE INTO enrichment_steps VALUES('deep','reuse',?,?, 'passed',?)",params![release_id,strategy,now])?;
                tx.commit()?;
                return Ok(ProviderAlbumAdmission::Cached(rows));
            }
        }
    }
    // Apple v1 recording search was an unsupported no-op.
    let version = if provider=="wikimedia" && strategy=="film_soundtrack" {4} else if (provider == "apple_music" && strategy == "recording_search")
        || (provider == "wikimedia" && strategy=="soundtrack_targeted_credits") { 2 } else if provider=="wikimedia" && strategy=="soundtrack_credits" {3} else { 1 };
    // A parser upgrade cannot shorten an already-issued provider restriction.
    if provider=="wikimedia" {
        let prior:Option<i64>=tx.query_row("SELECT MAX(CASE WHEN status='leased' THEN lease_expiry ELSE next_attempt_at END)
            FROM enrichment_jobs WHERE release_id=?1 AND provider='wikimedia' AND pass=?2 AND strategy=?3
            AND track_id=?4 AND field=?5 AND evidence_signature=?6 AND strategy_version<?7 AND status IN ('leased','pending')",
            params![release_id,pass,strategy,track_id,field,signature,version],|r|r.get(0))?;
        if let Some(due)=prior.filter(|v|*v>now){
            return Ok(ProviderAlbumAdmission::Deferred(due-now));
        }
    }
    // Invalidate stale evidence only for this entity/provider/pass, never sibling jobs.
    tx.execute("UPDATE enrichment_jobs SET status='superseded',lease_expiry=0 WHERE release_id=?1 AND provider=?2 AND pass=?3 AND strategy=?5 AND track_id=?6 AND field=?7 AND (evidence_signature<>?4 OR strategy_version<>?8) AND status IN ('pending','leased','completed')",params![release_id,provider,pass,signature,strategy,track_id,field,version])?;
    tx.execute("INSERT OR IGNORE INTO enrichment_jobs(release_id,track_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES(?1,?6,?7,?2,?8,?3,10,'pending',?4,?5,?9,?4)",params![release_id,pass,provider,now,signature,track_id,field,strategy,version])?;
    let (id,status,due,lease,updated):(i64,String,i64,i64,i64)=tx.query_row("SELECT job_id,status,next_attempt_at,lease_expiry,updated_at FROM enrichment_jobs WHERE release_id=?1 AND pass=?2 AND provider=?3 AND strategy=?5 AND track_id=?6 AND field=?7 AND evidence_signature=?4 AND strategy_version=?8",params![release_id,pass,provider,signature,strategy,track_id,field,version],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
    if status == "blocked" {
        return Ok(ProviderAlbumAdmission::Blocked);
    }
    if status == "completed" && updated.saturating_add(30 * 86400) > now {
        let cached: Option<String> = tx
            .query_row(
                "SELECT candidates_json FROM enrichment_job_evidence WHERE job_id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(cached) = cached.and_then(|s| serde_json::from_str(&s).ok()) {
            if field=="album_metadata" && provider!="musicbrainz" {
                tx.execute("INSERT OR REPLACE INTO enrichment_stage_cache SELECT j.release_id,j.provider,j.strategy,j.evidence_signature,j.strategy_version,e.candidates_json,j.updated_at FROM enrichment_jobs j JOIN enrichment_job_evidence e USING(job_id) WHERE j.job_id=?",[id])?;
            }
            tx.commit()?;
            return Ok(ProviderAlbumAdmission::Cached(cached));
        }
    }
    if (status == "pending" && due > now) || (status == "leased" && lease > now) {
        let deadline = if status == "leased" { lease } else { due };
        tx.commit()?;
        return Ok(ProviderAlbumAdmission::Deferred(
            deadline.saturating_sub(now).max(1),
        ));
    }
    let expiry = now.saturating_add(LEASE_SECS);
    tx.execute(
        "UPDATE enrichment_jobs SET status='leased',lease_expiry=?2,updated_at=?3 WHERE job_id=?1",
        params![id, expiry, now],
    )?;
    tx.commit()?;
    Ok(ProviderAlbumAdmission::Ready(ProviderAlbumLease {
        id,
        expiry,
    }))
}

/// Release only the exact abandoned lease. Retry on the next second so a
/// fresh claim cannot reuse the same expiry token, even with a coarse clock.
pub(crate) fn release_provider_lease(
    conn: &Connection,
    lease: ProviderAlbumLease,
    now: i64,
) -> Result<bool> {
    Ok(conn.execute("UPDATE enrichment_jobs SET status='pending',lease_expiry=0,next_attempt_at=?3+1,last_error='cancelled',updated_at=?3 WHERE job_id=?1 AND status='leased' AND lease_expiry=?2",params![lease.id,lease.expiry,now])?==1)
}

pub(crate) fn finish_provider_album<T: serde::Serialize>(
    conn: &mut Connection,
    lease: ProviderAlbumLease,
    now: i64,
    result: &std::result::Result<Vec<T>, super::providers::ProviderError>,
) -> Result<bool> {
    use super::providers::ProviderError;
    if matches!(result, Err(ProviderError::Cancelled)) {
        return release_provider_lease(conn, lease, now);
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let current:Option<(i64,String)>=tx.query_row("SELECT deferrals,provider FROM enrichment_jobs WHERE job_id=?1 AND status='leased' AND lease_expiry=?2 AND lease_expiry>?3",params![lease.id,lease.expiry,now],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let Some((deferrals,provider)) = current else {
        return Ok(false);
    };
    if matches!(result, Err(ProviderError::Transient(_) | ProviderError::InvalidCredentials)) {
        let failures:i64=tx.query_row("INSERT INTO enrichment_failures(job_id,failures) VALUES(?1,1)
            ON CONFLICT(job_id) DO UPDATE SET failures=failures+1 RETURNING failures",[lease.id],|r|r.get(0))?;
        if failures>=4 || matches!(result,Err(ProviderError::InvalidCredentials)){
            let reason=if failures>=4 {"retry_exhausted"}else{"invalid_credentials"};
            tx.execute("UPDATE enrichment_jobs SET status='blocked',lease_expiry=0,next_attempt_at=0,last_error=?2,updated_at=?3 WHERE job_id=?1",params![lease.id,reason,now])?;
            tx.commit()?;
            return Ok(true)
        }
    } else if matches!(result,Ok(_) | Err(ProviderError::NotFound)){
        tx.execute("DELETE FROM enrichment_failures WHERE job_id=?",[lease.id])?;
    }
    match result {
        Ok(candidates) => {
            let payload = serde_json::to_string(candidates)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            // Bound the persisted evidence. Oversize results remain retryable, not factual misses.
            if payload.len() > 2 * 1024 * 1024 {
                return Ok(false);
            }
            tx.execute("INSERT OR REPLACE INTO enrichment_job_evidence(job_id,candidates_json) VALUES(?1,?2)",params![lease.id,payload])?;
            tx.execute("UPDATE enrichment_jobs SET status='completed',lease_expiry=0,next_attempt_at=0,last_error=NULL,updated_at=?2 WHERE job_id=?1",params![lease.id,now])?;
        }
        Err(ProviderError::NotFound) => {
            tx.execute("INSERT OR REPLACE INTO enrichment_job_evidence(job_id,candidates_json) VALUES(?1,'[]')",[lease.id])?;
            tx.execute("UPDATE enrichment_jobs SET status='completed',lease_expiry=0,next_attempt_at=0,last_error=NULL,updated_at=?2 WHERE job_id=?1",params![lease.id,now])?;
        }
        Err(error) => {
            let (kind, restriction) = match error {
                ProviderError::RetryLater(d) => ("rate_limited", Some(*d)),
                ProviderError::CircuitOpen(d) if d.as_secs()<=11 => ("pacing",Some(*d)),
                ProviderError::CircuitOpen(d) => ("circuit_open", Some(*d)),
                ProviderError::Transient(_) => ("transient", None),
                ProviderError::InvalidCredentials => ("invalid_credentials", None),
                ProviderError::Cancelled => ("cancelled", None),
                ProviderError::NotFound => unreachable!(),
            };
            // Rate limits and circuit denials are provider-wide. Preserve the
            // explicit restriction and any longer adaptive gate deadline, not
            // an unrelated per-entity exponential retry.
            let delay = if let ProviderError::CircuitOpen(d) | ProviderError::RetryLater(d) = error {
                let requested=d.as_secs().clamp(1, i64::MAX as u64 / 2) as i64;
                let deadline:Option<i64>=tx.query_row("SELECT deadline FROM enrichment_provider_state WHERE provider=?1",[&provider],|r|r.get(0)).optional()?;
                requested.max(deadline.unwrap_or(now).saturating_sub(now))
            } else {
                super::worker::compute_transient_defer_secs(deferrals, restriction, false).unwrap_or(86400)
            };
            tx.execute("UPDATE enrichment_jobs SET status='pending',lease_expiry=0,next_attempt_at=?2,deferrals=deferrals+1,last_error=?3,updated_at=?4 WHERE job_id=?1",params![lease.id,now.saturating_add(delay),kind,now])?;
        }
    }
    if matches!(result, Ok(_) | Err(ProviderError::NotFound)) {
        tx.execute("INSERT OR REPLACE INTO enrichment_stage_cache(release_id,provider,strategy,signature,version,payload,saved)
            SELECT j.release_id,j.provider,j.strategy,j.evidence_signature,j.strategy_version,e.candidates_json,?2
            FROM enrichment_jobs j JOIN enrichment_job_evidence e USING(job_id)
            WHERE j.job_id=?1 AND j.field='album_metadata' AND j.provider IN ('apple_music','wikimedia','qwen')",params![lease.id,now])?;
        tx.execute("INSERT OR REPLACE INTO enrichment_steps
            SELECT pass,provider,release_id,track_id||':'||strategy,CASE WHEN e.candidates_json='[]' THEN 'empty' ELSE 'passed' END,?2
            FROM enrichment_jobs JOIN enrichment_job_evidence e USING(job_id) WHERE job_id=?1",params![lease.id,now])?;
    }
    tx.commit()?;
    Ok(true)
}

pub(crate) fn consume_provider_album_evidence(
    tx: &Transaction,
    release_id: &str,
    pass: &str,
    signature: &str,
    now: i64,
) -> Result<()> {
    tx.execute("UPDATE enrichment_jobs SET status='consumed',updated_at=?4 WHERE release_id=?1 AND pass=?2 AND (strategy IN ('provider_album_lookup','album_alignment','film_soundtrack') AND evidence_signature=?3 OR strategy IN ('grounded_lookup','field_research')) AND status='completed'",params![release_id,pass,signature,now])?;
    tx.execute("UPDATE enrichment_jobs SET status='superseded',lease_expiry=0,updated_at=?4 WHERE release_id=?1 AND pass=?2 AND (strategy IN ('provider_album_lookup','album_alignment','film_soundtrack') AND evidence_signature=?3 OR strategy IN ('grounded_lookup','field_research')) AND status IN ('pending','leased')",params![release_id,pass,signature,now])?;
    tx.execute("DELETE FROM enrichment_job_evidence WHERE job_id IN (SELECT job_id FROM enrichment_jobs WHERE release_id=?1 AND pass=?2 AND strategy IN ('provider_album_lookup','album_alignment','field_research','film_soundtrack','grounded_lookup') AND status IN ('consumed','superseded'))",params![release_id,pass])?;
    Ok(())
}

pub(crate) fn consume_track_provider_evidence(
    tx: &Transaction,
    track_id: &str,
    signature: &str,
    now: i64,
) -> Result<()> {
    tx.execute("UPDATE enrichment_jobs SET status='consumed',updated_at=?3 WHERE track_id=?1 AND field='track_artist' AND (evidence_signature=?2 OR strategy IN ('fingerprint_lookup','qwen_credit_review') OR strategy GLOB 'fingerprint_hydrate_[123]') AND status='completed'",params![track_id,signature,now])?;
    tx.execute("UPDATE enrichment_jobs SET status='superseded',lease_expiry=0,updated_at=?3 WHERE track_id=?1 AND field='track_artist' AND (evidence_signature=?2 OR strategy IN ('fingerprint_lookup','qwen_credit_review') OR strategy GLOB 'fingerprint_hydrate_[123]') AND status IN ('pending','leased')",params![track_id,signature,now])?;
    tx.execute("DELETE FROM enrichment_job_evidence WHERE job_id IN(SELECT job_id FROM enrichment_jobs WHERE track_id=?1 AND field='track_artist' AND status IN ('consumed','superseded'))",[track_id])?;
    Ok(())
}

/// Redacted bounded diagnostics for an explicit idle-only audit request.
pub(crate) fn scheduler_audit(conn: &Connection, now: i64) -> Result<serde_json::Value> {
    let mut stmt=conn.prepare("SELECT pass,strategy,provider,status,COALESCE(last_error,''),COUNT(*),SUM(dispatched_attempts),SUM(deferrals),MIN(CASE WHEN status IN ('pending','leased') THEN updated_at END),MIN(CASE WHEN status='pending' THEN next_attempt_at WHEN status='leased' THEN lease_expiry END) FROM enrichment_jobs GROUP BY pass,strategy,provider,status,last_error ORDER BY pass,strategy,provider,status,last_error LIMIT 100")?;
    let jobs=stmt.query_map([],|r|Ok(serde_json::json!({
        "pass":r.get::<_,String>(0)?,"strategy":r.get::<_,String>(1)?,"provider":r.get::<_,String>(2)?,
        "status":r.get::<_,String>(3)?,"reason":r.get::<_,String>(4)?,"count":r.get::<_,i64>(5)?,
        "dispatches":r.get::<_,i64>(6)?,"deferrals":r.get::<_,i64>(7)?,
        "oldestUpdatedAt":r.get::<_,Option<i64>>(8)?,"nextEligibleAt":r.get::<_,Option<i64>>(9)?
    })))?.collect::<Result<Vec<_>>>()?;
    let mut stmt=conn.prepare("SELECT disposition,COUNT(*) FROM enrichment_transient_recovery GROUP BY disposition ORDER BY disposition")?;
    let recovery = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<Result<std::collections::BTreeMap<_, _>>>()?;
    let mut artwork_stmt=conn.prepare("SELECT entity_kind,COUNT(*),SUM(CASE WHEN lease_expiry>?1 THEN 1 ELSE 0 END),MIN(MAX(next_retry_at,lease_expiry)),MIN(enqueued_at),SUM(attempts) FROM artwork_queue GROUP BY entity_kind")?;
    let artwork=artwork_stmt.query_map([now],|r|Ok(serde_json::json!({"kind":r.get::<_,String>(0)?,"count":r.get::<_,i64>(1)?,"leased":r.get::<_,i64>(2)?,"nextEligibleAt":r.get::<_,i64>(3)?,"oldestEnqueuedAt":r.get::<_,i64>(4)?,"attempts":r.get::<_,i64>(5)?})))?.collect::<Result<Vec<_>>>()?;
    // Raw queue counts must distinguish due online tracks from future retries,
    // offline tracks, and work intentionally held until ordinary deep idle.
    let tracks: (i64,i64,i64,i64) = conn.query_row("SELECT COUNT(*),COALESCE(SUM(CASE WHEN t.is_online!=0 AND e.next_retry_at<=?1 THEN 1 ELSE 0 END),0),COALESCE(SUM(CASE WHEN t.is_online!=0 AND e.next_retry_at<=?1 THEN 1 ELSE 0 END),0),COALESCE(SUM(CASE WHEN t.is_online!=0 AND e.next_retry_at>?1 THEN 1 ELSE 0 END),0) FROM enrichment_track_state e LEFT JOIN tracks t ON t.id=e.track_id WHERE e.status='pending'", [now], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    let review_retries: (i64,i64,i64) = conn.query_row("SELECT COUNT(*),COALESCE(SUM(CASE WHEN t.is_online!=0 AND e.next_retry_at<=?1 THEN 1 ELSE 0 END),0),COALESCE(SUM(CASE WHEN t.is_online!=0 AND e.next_retry_at>?1 THEN 1 ELSE 0 END),0) FROM enrichment_track_state e LEFT JOIN tracks t ON t.id=e.track_id WHERE e.status='needs_review' AND e.next_retry_at>0", [now], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    Ok(serde_json::json!({"asOf":now,"jobGroups":jobs,"historicalRecovery":recovery,"artworkQueue":artwork,"trackQueue":{"pending":tracks.0,"dueOnline":tracks.1,"dueBeforeDeepIdle":tracks.2,"dueRequiringDeepIdle":tracks.1-tracks.2,"futureOnline":tracks.3,"offlineOrMissing":tracks.0-tracks.1-tracks.3},"reviewRetry":{"total":review_retries.0,"dueOnline":review_retries.1,"futureOnline":review_retries.2,"offlineOrMissing":review_retries.0-review_retries.1-review_retries.2},"groupLimit":100}))
}

/// Reopen only a confirmed, completed deep miss with the current source
/// signature. Legacy ambiguous/failed rows are not factual misses.
pub(crate) fn reconsider_album_misses(conn: &mut Connection, now: i64) -> Result<usize> {
    let corrupt = super::schema::detect_corrupted_duplicate_releases(conn)?.flagged_release_ids;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let rows = {
        let mut stmt=tx.prepare("SELECT j.job_id,j.release_id,(SELECT COUNT(DISTINCT x.folder_path)>=10 FROM releases x WHERE LOWER(TRIM(x.title))=LOWER(TRIM(r.title))) FROM enrichment_jobs j JOIN enrichment_album_state a ON a.release_id=j.release_id AND a.raw_signature=j.evidence_signature JOIN releases r ON r.id=j.release_id WHERE j.pass='deep' AND j.strategy='album_lookup' AND j.status='completed' AND j.updated_at<=?1-2592000 AND a.status='no_match' AND a.last_error IS NULL AND EXISTS(SELECT 1 FROM tracks t WHERE t.release_id=j.release_id AND t.is_online!=0) AND NOT EXISTS(SELECT 1 FROM enrichment_album_miss_recheck m WHERE m.job_id=j.job_id AND m.checked_at>?1-86400) ORDER BY j.updated_at,j.job_id LIMIT 100")?;
        let rows = stmt
            .query_map([now], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>>>()?;
        rows
    };
    for (id, rid, dup) in &rows {
        let rejected:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_field_rejections WHERE entity_type='release' AND entity_id=?1)",[rid],|r|r.get(0))?;
        if !dup
            && !corrupt.contains(rid)
            && !rejected
            && !super::schema::is_entity_or_field_user_locked(&tx, "release", rid, "*")?
        {
            let spread = rid
                .bytes()
                .fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64))
                % 3600;
            tx.execute("UPDATE enrichment_jobs SET status='pending',lease_expiry=0,next_attempt_at=?2,updated_at=?3 WHERE job_id=?1 AND status='completed'",params![id,now+spread as i64,now])?;
        }
        tx.execute("INSERT INTO enrichment_album_miss_recheck(job_id,checked_at) VALUES(?1,?2) ON CONFLICT(job_id) DO UPDATE SET checked_at=excluded.checked_at",params![id,now])?;
    }
    tx.commit()?;
    Ok(rows.len())
}

/// Artwork keeps its existing queue as the sole retry authority. The lease
/// prevents duplicate acquisition after a crash without introducing another queue.
#[derive(Debug)]
pub(crate) struct ArtworkLease {
    pub kind: String,
    pub id: String,
    token: String,
}
pub(crate) fn claim_artwork(conn:&Connection,kind:&str,id:&str,now:i64)->Result<Option<ArtworkLease>> {
    let token=uuid::Uuid::new_v4().to_string();
    let changed=conn.execute("UPDATE artwork_queue SET lease_token=?3,lease_expiry=?4 WHERE entity_kind=?1 AND entity_id=?2 AND next_retry_at<=?5 AND lease_expiry<=?5",params![kind,id,token,now+LEASE_SECS,now])?;
    Ok((changed==1).then(||ArtworkLease{kind:kind.into(),id:id.into(),token}))
}
pub(crate) fn release_artwork(conn:&Connection,lease:&ArtworkLease)->Result<bool>{
    Ok(conn.execute("UPDATE artwork_queue SET lease_token=NULL,lease_expiry=0 WHERE entity_kind=?1 AND entity_id=?2 AND lease_token=?3",params![lease.kind,lease.id,lease.token])?==1)
}
