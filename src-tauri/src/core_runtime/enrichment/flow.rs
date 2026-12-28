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
    CREATE TABLE enrichment_batches(state);
    INSERT INTO enrichment_jobs VALUES(1,'album_lookup','','deep','pending',0,50),
    (2,'grounded_lookup','gemini','deep','pending',0,200),(3,'film_soundtrack','wikimedia','deep','completed',0,0),
    (4,'film_soundtrack','wikimedia','deep','consumed',0,0);
    ALTER TABLE enrichment_jobs ADD COLUMN release_id TEXT;
    ALTER TABLE enrichment_jobs ADD COLUMN deferrals INTEGER DEFAULT 0;
    ALTER TABLE enrichment_jobs ADD COLUMN last_error TEXT;
    INSERT INTO enrichment_job_evidence VALUES(3),(4);
    INSERT INTO tracks VALUES(1,1),(1,1),(2,0);
    INSERT INTO enrichment_album_state VALUES(1,'needs_review',0,NULL,NULL),(2,'auto_applied',0,NULL,NULL);
    INSERT INTO enrichment_batches VALUES('queued'),('ready'),('running'),('stale');").unwrap();
    let result = snapshot(&db, 100).unwrap();
    assert_eq!(result["jobs"].as_array().unwrap().len(), 3);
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
