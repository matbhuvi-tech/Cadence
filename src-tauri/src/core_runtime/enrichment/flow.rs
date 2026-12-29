use rusqlite::Connection;
use serde_json::{json, Value};

// Only aggregate queue state. Never load request bodies, provider account IDs or song metadata.
pub(super) fn snapshot(db: &Connection, now: i64) -> rusqlite::Result<Value> {
    let tx = db.unchecked_transaction()?;
    let mut data = json!({});
    {
        let mut stmt=tx.prepare("WITH work AS (
          SELECT CASE WHEN strategy='album_lookup' THEN 'deep'
                      WHEN strategy='grounded_lookup' THEN 'legacy'
                      WHEN pass='quick' THEN 'quick' ELSE 'research' END kind,
                 provider,
                 CASE WHEN status='completed' THEN 'evidence'
                      WHEN status='leased' AND lease_expiry>?1 THEN 'leased'
                      WHEN status='pending' AND next_attempt_at>?1 THEN 'delayed'
                      ELSE 'due' END phase
          FROM enrichment_jobs j WHERE status IN ('pending','leased') OR
             (status='completed' AND EXISTS(SELECT 1 FROM enrichment_job_evidence e WHERE e.job_id=j.job_id))
        )
        SELECT kind,provider,phase,count(*) FROM work GROUP BY kind,provider,phase")?;
        let jobs = stmt
            .query_map([now], |r| {
                Ok(json!({
                    "kind":r.get::<_,String>(0)?,"provider":r.get::<_,String>(1)?,
                    "phase":r.get::<_,String>(2)?,"count":r.get::<_,i64>(3)?
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        data["jobs"] = json!(jobs);
    }
    data["blocked"] = json!(tx.query_row(
        "SELECT count(*) FROM enrichment_jobs WHERE status='blocked'",
        [],
        |r| r.get::<_, i64>(0)
    )?);
    data["retryDue"] = json!(tx.query_row("SELECT count(*) FROM enrichment_jobs WHERE provider<>'' AND status='pending' AND next_attempt_at<=?1 AND (deferrals>0 OR last_error IS NOT NULL)",[now],|r|r.get::<_,i64>(0))?);
    data["albums"]=tx.query_row("SELECT count(*) FILTER(WHERE status='pending' AND next_retry_at<=?1),
        count(*) FILTER(WHERE status='auto_applied'),
        count(*) FILTER(WHERE status='needs_review' AND next_retry_at=0 AND NOT EXISTS(SELECT 1 FROM enrichment_jobs j WHERE j.release_id=a.release_id AND j.strategy='album_lookup' AND j.status IN ('pending','leased')))
        FROM enrichment_album_state a WHERE EXISTS(SELECT 1 FROM tracks t WHERE t.release_id=a.release_id AND t.is_online<>0)",
        [now],|r|Ok(json!({"pending":r.get::<_,i64>(0)?,"completed":r.get::<_,i64>(1)?,"review":r.get::<_,i64>(2)?})))?;
    data["batch"]=tx.query_row("SELECT count(*) FILTER(WHERE state='queued'),
        count(*) FILTER(WHERE state IN ('sending','running')),count(*) FILTER(WHERE state='ready'), count(*) FILTER(WHERE state='failed')
        FROM enrichment_batches",[],|r|Ok(json!({"queued":r.get::<_,i64>(0)?,"running":r.get::<_,i64>(1)?,"ready":r.get::<_,i64>(2)?,"failed":r.get::<_,i64>(3)?})))?;
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='enrichment_gemini_audit')",[],|r|r.get::<_,bool>(0))? {
        data["geminiUsage"]=tx.query_row(
            "SELECT count(*),count(estimated_token_usd),sum(estimated_token_usd),
             (SELECT coalesce(sum(n),0) FROM enrichment_field_routes WHERE step='gemini' AND field LIKE 'applied:%')
             FROM enrichment_gemini_audit",[],|r|{
                let replies=r.get::<_,i64>(0)?;
                let priced=r.get::<_,i64>(1)?;
                let usd=r.get::<_,Option<f64>>(2)?;
                let applied=r.get::<_,i64>(3)?;
                let per_field=usd.filter(|_|priced==replies && applied>0).map(|v|v/applied as f64);
                Ok(json!({"replies":replies,"priced":priced,"estimatedTokenUsd":usd,"applied":applied,
                    "usdPerField":per_field,"searchMode":super::grounded::batch::policy()}))
            })?;
    }
    // One bucket per deep album. A due timer only authorizes evaluation.
    data["evaluation"]=tx.query_row("WITH parents AS (
        SELECT release_id, max(status='leased' AND lease_expiry>?1) active,
          max((status='leased' AND lease_expiry<=?1) OR (status='pending' AND next_attempt_at<=?1)) due
        FROM enrichment_jobs WHERE strategy='album_lookup' AND status IN ('pending','leased') GROUP BY release_id
      ), buckets AS (
        SELECT CASE WHEN active THEN 1 WHEN due THEN 2
          WHEN EXISTS(SELECT 1 FROM enrichment_batches b WHERE b.release_id=p.release_id AND state IN ('queued','sending','running')) THEN 3
          WHEN EXISTS(SELECT 1 FROM enrichment_jobs j WHERE j.release_id=p.release_id AND j.strategy='provider_album_lookup' AND j.provider='musicbrainz' AND j.status='pending')
            AND NOT EXISTS(SELECT 1 FROM enrichment_jobs j WHERE j.release_id=p.release_id AND j.strategy IN ('provider_album_lookup','film_soundtrack','album_alignment','field_research') AND j.provider<>'musicbrainz' AND j.status IN ('pending','leased')) THEN 4
          ELSE 5 END bucket FROM parents p)
      SELECT count(*) FILTER(WHERE bucket=1),count(*) FILTER(WHERE bucket=2),count(*) FILTER(WHERE bucket=3),
        count(*) FILTER(WHERE bucket=4),count(*) FILTER(WHERE bucket=5) FROM buckets",[now],|r|Ok(json!({
          "active":r.get::<_,i64>(0)?,"due":r.get::<_,i64>(1)?,"batch":r.get::<_,i64>(2)?,
          "musicbrainzOnly":r.get::<_,i64>(3)?,"other":r.get::<_,i64>(4)?
      })))?;
    data["breakdown"]=json!({});
    {
        let mut stmt=tx.prepare("WITH parents AS (
        SELECT release_id FROM enrichment_jobs WHERE strategy='album_lookup' AND status IN ('leased','pending') GROUP BY release_id
        HAVING max(status='leased' AND lease_expiry>?1)=0 AND max((status='leased' AND lease_expiry<=?1) OR (status='pending' AND next_attempt_at<=?1))=1
        ), flags AS (
        SELECT EXISTS(SELECT 1 FROM enrichment_jobs j WHERE j.release_id=p.release_id AND provider='wikimedia' AND pass='deep' AND ((status='pending' AND next_attempt_at<=?1) OR (status='leased' AND lease_expiry<=?1))) wiki,
        EXISTS(SELECT 1 FROM enrichment_batches b WHERE b.release_id=p.release_id AND state='ready') ready,
        EXISTS(SELECT 1 FROM enrichment_batches b WHERE b.release_id=p.release_id AND state='queued' AND due<=?1) submit
        FROM parents p)
        SELECT CASE WHEN wiki AND ready THEN 'Wikipedia due + Gemini ready' WHEN ready THEN 'Gemini ready'
        WHEN wiki THEN 'Wikipedia due' WHEN submit THEN 'Gemini submission due' ELSE 'Other evaluations' END,count(*) FROM flags GROUP BY 1")?;
        let mut rows=stmt.query([now])?;
        while let Some(row)=rows.next()?{data["breakdown"][row.get::<_,String>(0)?]=json!(row.get::<_,i64>(1)?);}
    }
    data["evidenceAlbums"] = json!(tx.query_row(
        "SELECT count(*) FROM (
        SELECT release_id FROM enrichment_jobs j WHERE status='completed'
          AND EXISTS(SELECT 1 FROM enrichment_job_evidence e WHERE e.job_id=j.job_id)
        UNION SELECT release_id FROM enrichment_batches WHERE state='ready')",
        [],
        |r| r.get::<_, i64>(0)
    )?);
    {
        // A single album can have several track requests and multiple reasons.
        // Only expose known reason codes, never arbitrary provider messages.
        let mut stmt=tx.prepare("WITH waits AS (
          SELECT provider,release_id,
            CASE WHEN status='blocked' THEN 'Blocked'
                 WHEN last_error='circuit_open' THEN 'Circuit delay'
                 WHEN last_error='rate_limited' THEN 'Rate limit'
                 WHEN last_error='recovered' THEN 'Recovered'
                 WHEN last_error IS NULL THEN 'Scheduled' ELSE 'Retry' END reason,
            CASE WHEN status='pending' THEN next_attempt_at END due
          FROM enrichment_jobs WHERE provider<>'' AND status IN ('pending','blocked')
            AND strategy<>'grounded_lookup'
          UNION ALL SELECT 'gemini', release_id, CASE WHEN state='queued' THEN 'Batch queued'
            ELSE 'Batch submitted' END, NULL FROM enrichment_batches WHERE state IN ('queued','sending','running'))
          SELECT provider,count(DISTINCT release_id),group_concat(DISTINCT reason),
            count(DISTINCT CASE WHEN due<=?1 THEN release_id END),min(CASE WHEN due>?1 THEN due END)
          FROM waits GROUP BY provider ORDER BY 2 DESC,1")?;
        let waits = stmt
            .query_map([now], |r| {
                Ok(json!({
                    "provider":r.get::<_,String>(0)?,"albums":r.get::<_,i64>(1)?,
                    "reason":r.get::<_,String>(2)?,"due":r.get::<_,i64>(3)?,
                    "next":r.get::<_,Option<i64>>(4)?
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        data["waits"] = json!(waits);
    }
    // One current outcome per item and strategy over the rolling day. Do not count
    // re-reading cache as a new provider success or a retry as a completed request.
    let mut steps = json!({});
    {
        let mut q=tx.prepare("WITH events AS (
          SELECT channel,CASE WHEN step='decision' THEN outcome ELSE step END step,
            CASE WHEN step='decision' THEN 'passed' ELSE outcome END outcome FROM enrichment_steps
            WHERE updated>=?1-86400 AND (outcome<>'busy' OR updated>?1-90) AND NOT (step='decision' AND outcome IN ('waiting','error'))
          UNION ALL
          SELECT pass,provider,CASE WHEN status='blocked' THEN 'blocked'
             WHEN status='leased' AND lease_expiry>?1 THEN 'busy'
             WHEN status='pending' AND next_attempt_at>?1 THEN 'waiting' ELSE 'due' END
          FROM enrichment_jobs WHERE status IN ('blocked','pending','leased') AND provider<>'' AND strategy<>'grounded_lookup'
          UNION ALL
          SELECT 'deep','gemini',CASE WHEN state='queued' AND due>?1 THEN 'waiting'
            WHEN state='queued' THEN 'due' WHEN state IN ('sending','running') THEN 'busy'
            WHEN state='failed' THEN 'error' ELSE 'passed' END FROM enrichment_batches
            WHERE state IN ('sending','running','queued') OR (state IN ('consumed','ready','failed') AND coalesce(submitted,created)>=?1-86400)
        ) SELECT channel,step,outcome,count(*) FROM events GROUP BY 1,2,3")?;
        let mut rows = q.query([now])?;
        while let Some(r) = rows.next()? {
            let (channel, step, outcome): (String, String, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?);
            steps[channel][step][outcome] = json!(r.get::<_, i64>(3)?);
        }
    }
    data["steps"] = steps;
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='enrichment_field_routes')",[],|r|r.get::<_,bool>(0))? { data["fields"]=super::outcomes::summary(&tx,now)?; }
    tx.commit()?;
    Ok(data)
}

#[test]
fn flow_counts_only_open_work_and_unconsumed_evidence() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE enrichment_jobs(job_id,strategy,provider,pass,status,lease_expiry,next_attempt_at);
    CREATE TABLE enrichment_job_evidence(job_id);
    CREATE TABLE tracks(release_id,is_online);
    CREATE TABLE enrichment_album_state(release_id,status,next_retry_at,proposal_json,last_error);
    CREATE TABLE enrichment_batches(state,release_id);
    CREATE TABLE enrichment_steps(channel,step,release_id,item,outcome,updated);
    INSERT INTO enrichment_steps VALUES('quick','apple_music','r','','passed',90),('quick','decision','r','','handoff',95),('deep','qwen','r','','empty',96);
    INSERT INTO enrichment_jobs VALUES(1,'album_lookup','','deep','pending',0,50),
    (2,'grounded_lookup','gemini','deep','pending',0,200),(3,'film_soundtrack','wikimedia','deep','completed',0,0),
    (4,'film_soundtrack','wikimedia','deep','consumed',0,0);
    ALTER TABLE enrichment_jobs ADD COLUMN release_id TEXT;
    ALTER TABLE enrichment_jobs ADD COLUMN deferrals INTEGER DEFAULT 0;
    ALTER TABLE enrichment_jobs ADD COLUMN last_error TEXT;
    INSERT INTO enrichment_job_evidence VALUES(3),(4);
    INSERT INTO tracks VALUES(1,1),(1,1),(2,0);
    INSERT INTO enrichment_album_state VALUES(1,'needs_review',0,NULL,NULL),(2,'auto_applied',0,NULL,NULL);
    UPDATE enrichment_jobs SET release_id='r';
    INSERT INTO enrichment_jobs(job_id,strategy,provider,pass,status,next_attempt_at,release_id,last_error)
    VALUES(5,'recording_search','musicbrainz','deep','pending',201,'r','circuit_open'),
          (6,'recording_search','musicbrainz','deep','pending',202,'r','rate_limited');
    INSERT INTO enrichment_batches VALUES('queued','r'),('ready','r'),('running','r'),('stale','r');
    ALTER TABLE enrichment_batches ADD COLUMN due DEFAULT 0;
    ALTER TABLE enrichment_batches ADD COLUMN submitted;
    ALTER TABLE enrichment_batches ADD COLUMN created DEFAULT 5;").unwrap();
    let result = snapshot(&db, 100).unwrap();
    assert_eq!(result["steps"]["quick"]["apple_music"]["passed"], 1);
    assert_eq!(result["steps"]["quick"]["handoff"]["passed"], 1);
    assert_eq!(result["steps"]["deep"]["gemini"]["busy"], 1);
    assert_eq!(result["steps"]["deep"]["musicbrainz"]["waiting"], 2);
    assert_eq!(result["jobs"].as_array().unwrap().len(), 4);
    assert_eq!(result["evaluation"]["due"], 1);
    assert_eq!(result["breakdown"]["Gemini ready"], 1);
    assert_eq!(result["evidenceAlbums"], 1);
    assert_eq!(result["waits"][1]["albums"], 1);
    assert_eq!(result["waits"][1]["next"], 201);
    assert_eq!(result["retryDue"], json!(0));
    assert_eq!(result["jobs"][1]["phase"], "delayed");
    assert_eq!(
        result["albums"],
        json!({"pending":0,"completed":0,"review":1})
    );
    assert_eq!(
        result["batch"],
        json!({"queued":1,"running":1,"ready":1,"failed":0})
    );
}
