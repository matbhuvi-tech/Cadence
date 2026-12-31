use super::schema::ProviderGateSnapshot;
use super::worker::EnrichmentIdleGate;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

pub const BREAKER_THRESHOLD: u32 = 5;
pub const BREAKER_PROBE_AFTER: Duration = Duration::from_secs(60);
pub const BREAKER_RECOVERIES: u32 = 3;
pub const BREAKER_RECOVERY_INTERVAL: Duration = Duration::from_secs(10);
pub const RAW_RESPONSE_RETENTION_SECS: i64 = 365 * 86_400;
fn unknown_dispatch_quarantine_secs(provider: &str) -> i64 {
    match provider {
        "qwen" => 30,
        "gemini" | "musicbrainz" | "acoustid" => 120,
        _ => 60,
    }
}

// V8 flattened interrupted requests into ordinary breaker state. Only migrate
// audited snapshots, never infer an interruption from the threshold alone.
fn audited_interruption(provider:&str, deadline:i64, dispatched:u64, completed:u64)->bool {
    let observed = match (provider, dispatched, completed) {
        ("gemini", 286, 273) => 1798538608,
        ("wikimedia", 8294, 8265) => 1798524747,
        ("apple_music", 9491, 9487) => 1798506340,
        ("acoustid", 1035, 1034) => 1798471497,
        _ => return false,
    };
    // V8 rounded remaining monotonic time up to seconds at each checkpoint.
    deadline.abs_diff(observed) <= 2
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateOutcome {
    Success,
    NotFound,
    TransientError,
    RetryLater(Duration),
    Restricted(Duration, &'static str),
    Cancelled,
}

#[derive(Debug)]
struct Breaker {
    reason: Option<String>,
    failures: u32,
    opened_at: Option<Instant>,
    recoveries: u32,
    generation: u64,
    probe_after: Option<Duration>,
    probe_in_flight: bool,
}

impl Breaker {
    fn new() -> Self {
        Self {
            reason: None,
            failures: 0,
            opened_at: None,
            recoveries: 0,
            generation: 0,
            probe_after: None,
            probe_in_flight: false,
        }
    }

    fn allow(&mut self, now: Instant) -> (bool, u64) {
        if self.opened_at.is_none() {
            return (true, 0);
        }
        let wait = self.probe_after.unwrap_or(BREAKER_PROBE_AFTER);
        if let Some(opened) = self.opened_at {
            if now.saturating_duration_since(opened) >= wait && !self.probe_in_flight {
                self.probe_in_flight = true;
                return (true, self.generation);
            }
        }
        (false, 0)
    }

    fn probe_backoff(failures: u32) -> Duration {
        const SECONDS: [u64; 4] = [60, 300, 900, 1800];
        Duration::from_secs(SECONDS[failures.saturating_sub(BREAKER_THRESHOLD).min(3) as usize])
    }

    fn record(&mut self, gen: u64, outcome: GateOutcome, now: Instant) {
        if gen != 0 && gen == self.generation {
            self.probe_in_flight = false;
        }
        match outcome {
            GateOutcome::Cancelled => {}
            GateOutcome::RetryLater(delay) | GateOutcome::Restricted(delay, _) => {
                self.reason = Some(match outcome {
                    GateOutcome::Restricted(_, reason) => reason,
                    _ => "provider_retry",
                }.into());
                let repeated = self.opened_at.is_some();
                self.failures = self.failures.saturating_add(1);
                let floor = if repeated && !matches!(outcome, GateOutcome::Restricted(_, "model_fallback")) {
                    Self::probe_backoff(self.failures.saturating_add(BREAKER_THRESHOLD - 1))
                } else {
                    Duration::from_secs(1)
                };
                let d = delay.max(floor);
                self.recoveries = 0;
                self.opened_at = Some(now);
                self.probe_after = Some(d);
                self.generation += 1;
            }
            GateOutcome::TransientError => {
                self.recoveries = 0;
                self.failures = self.failures.saturating_add(1);
                if self.failures >= BREAKER_THRESHOLD || self.opened_at.is_some() {
                    self.reason = Some("transient_error".into());
                    self.opened_at = Some(now);
                    self.probe_after = Some(Self::probe_backoff(self.failures));
                    self.generation += 1;
                }
            }
            GateOutcome::Success | GateOutcome::NotFound => {
                if self.opened_at.is_none() {
                    self.failures = 0;
                    return;
                }
                if gen == 0 || gen != self.generation {
                    return;
                }
                self.recoveries += 1;
                if self.recoveries >= BREAKER_RECOVERIES {
                    self.failures = 0;
                    self.recoveries = 0;
                    self.reason = None;
                    self.opened_at = None;
                    self.probe_after = None;
                } else {
                    self.reason = Some("recovery_probe".into());
                    // A successful probe permits another probe, not a burst of
                    // hydration requests. Persist this deadline just like Retry-After.
                    self.opened_at = Some(now);
                    self.probe_after = Some(BREAKER_RECOVERY_INTERVAL);
                }
            }
        }
    }

    fn snapshot(&self, provider: &str, now: Instant) -> ProviderGateSnapshot {
        let (circuit, retry_after_secs) = if self.opened_at.is_none() {
            ("closed".to_string(), None)
        } else {
            let wait = self.probe_after.unwrap_or(BREAKER_PROBE_AFTER);
            let rem = self
                .opened_at
                .map(|o| wait.saturating_sub(now.saturating_duration_since(o)))
                .unwrap_or(Duration::ZERO);
            if rem.is_zero() {
                ("half_open".to_string(), Some(0))
            } else {
                (
                    "open".to_string(),
                    Some(
                        rem.as_secs()
                            .saturating_add(u64::from(rem.subsec_nanos() != 0))
                            .max(1),
                    ),
                )
            }
        };
        ProviderGateSnapshot {
            provider: provider.to_string(),
            circuit,
            consecutive_failures: self.failures,
            cooldown_reason: self.reason.clone(),
            retry_at: retry_after_secs.map(|secs|super::schema::epoch_secs().saturating_add(secs.min(i64::MAX as u64) as i64)),
            retry_after_secs,
            dispatched_requests: 0,
            local_deferrals: 0,
            completed_requests: 0,
        }
    }
}

#[derive(Debug)]
struct ProviderGateState {
    min_interval: Duration,
    last_call: Option<Instant>,
    dispatched: u64,
    deferrals: u64,
    completed: u64,
    in_flight: bool,
    breaker: Breaker,
}

#[derive(Debug)]
struct ProviderJournal {
    conn: rusqlite::Connection,
    idle: Weak<EnrichmentIdleGate>,
}

#[derive(Debug)]
pub struct GateRegistry {
    providers: Mutex<HashMap<String, ProviderGateState>>,
    dirty: AtomicBool,
    journal: Mutex<Option<ProviderJournal>>,
    active_job: Mutex<Option<super::schedule::ProviderAlbumLease>>,
    first_dispatch: AtomicBool,
    quick_pass: AtomicBool,
    deep_pass: AtomicBool,
    last_deep_call: Mutex<Option<Instant>>,
}

impl Default for GateRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl GateRegistry {
    pub fn new() -> Self {
        let mut map = HashMap::new();
        map.insert(
            "musicbrainz".to_string(),
            ProviderGateState {
                min_interval: Duration::from_millis(1100),
                last_call: None,
                dispatched: 0,
                deferrals: 0,
                completed: 0,
                in_flight: false,
                breaker: Breaker::new(),
            },
        );
        map.insert(
            "coverartarchive".to_string(),
            ProviderGateState {
                min_interval: Duration::from_millis(1100),
                last_call: None,
                dispatched: 0,
                deferrals: 0,
                completed: 0,
                in_flight: false,
                breaker: Breaker::new(),
            },
        );
        map.insert(
            "apple_music".to_string(),
            ProviderGateState {
                min_interval: Duration::from_millis(2500),
                last_call: None,
                dispatched: 0,
                deferrals: 0,
                completed: 0,
                in_flight: false,
                breaker: Breaker::new(),
            },
        );
        map.insert(
            "itunes_cdn".to_string(),
            ProviderGateState {
                min_interval: Duration::from_millis(350),
                last_call: None,
                dispatched: 0,
                deferrals: 0,
                completed: 0,
                in_flight: false,
                breaker: Breaker::new(),
            },
        );
        map.insert(
            "deezer".to_string(),
            ProviderGateState {
                min_interval: Duration::from_millis(350),
                last_call: None,
                dispatched: 0,
                deferrals: 0,
                completed: 0,
                in_flight: false,
                breaker: Breaker::new(),
            },
        );
        map.insert(
            "wikimedia".to_string(),
            ProviderGateState {
                min_interval: Duration::from_millis(500),
                last_call: None,
                dispatched: 0,
                deferrals: 0,
                completed: 0,
                in_flight: false,
                breaker: Breaker::new(),
            },
        );
        map.insert(
            "acoustid".to_string(),
            ProviderGateState {
                min_interval: Duration::from_millis(350),
                last_call: None,
                dispatched: 0,
                deferrals: 0,
                completed: 0,
                in_flight: false,
                breaker: Breaker::new(),
            },
        );
        map.insert("gemini".to_string(), ProviderGateState {
            min_interval: Duration::from_secs(10), last_call: None, dispatched: 0, deferrals: 0, completed: 0, in_flight: false, breaker: Breaker::new(),
        });
        map.insert("qwen".to_string(), ProviderGateState {
            min_interval: Duration::from_secs(10), last_call: None, dispatched: 0, deferrals: 0, completed: 0, in_flight: false, breaker: Breaker::new(),
        });
        map.insert("artwork_override".to_string(), ProviderGateState {
            min_interval: Duration::from_secs(2), last_call: None, dispatched: 0, deferrals: 0, completed: 0, in_flight: false, breaker: Breaker::new(),
        });
        Self {
            providers: Mutex::new(map),
            dirty: AtomicBool::new(false),
            journal: Mutex::new(None),
            active_job: Mutex::new(None),
            first_dispatch: AtomicBool::new(false),
            quick_pass: AtomicBool::new(false),
            deep_pass: AtomicBool::new(false),
            last_deep_call: Mutex::new(None),
        }
    }

    pub fn set_pass(&self, quick: bool, deep: bool) {
        self.quick_pass.store(quick, Ordering::Release);
        self.deep_pass.store(deep, Ordering::Release);
    }
    pub fn is_quick_pass(&self) -> bool {
        self.quick_pass.load(Ordering::Acquire)
    }
    pub fn is_deep_pass(&self) -> bool {
        self.deep_pass.load(Ordering::Acquire)
    }

    pub fn try_acquire_at(
        &self,
        provider: &str,
        now: Instant,
    ) -> Result<(Duration, u64), Duration> {
        let mut guard = self.providers.lock();
        let entry = guard
            .entry(provider.to_string())
            .or_insert_with(|| ProviderGateState {
                min_interval: Duration::from_millis(1100),
                last_call: None,
                dispatched: 0,
                deferrals: 0,
                completed: 0,
                in_flight: false,
                breaker: Breaker::new(),
            });
        // Capacity one per provider. Never let a second caller disturb a probe.
        if entry.in_flight {
            return Err(entry.min_interval.max(Duration::from_secs(1)));
        }
        // Return the first request to its durable channel rather than sleeping
        // on an occupied provider. Do not interrupt multi-request searches mid-page.
        if self.first_dispatch.load(Ordering::Acquire) {
            if let Some(wait)=entry.last_call.map(|t|(t+entry.min_interval).saturating_duration_since(now)).filter(|w|!w.is_zero()) {
                return Err(Duration::from_secs(wait.as_secs()+1));
            }
        }
        let (mut allowed, mut gen) = entry.breaker.allow(now);
        let mut recovery_wait = Duration::ZERO;
        // A successful half-open probe leaves a short pacing interval, not
        // an outage. Reserve exactly one successor and let the existing
        // cancellation-safe request wait honor that interval.
        if !allowed && entry.breaker.recoveries > 0
            && entry.breaker.recoveries < BREAKER_RECOVERIES && !entry.breaker.probe_in_flight {
            if let Some(opened) = entry.breaker.opened_at {
                recovery_wait = entry.breaker.probe_after.unwrap_or(BREAKER_RECOVERY_INTERVAL)
                    .saturating_sub(now.saturating_duration_since(opened));
                // A restored deadline extended by wall-clock skew is not
                // a short pacing slot: leave it deferred rather than blocking
                // the single worker for an unbounded interval.
                if recovery_wait <= BREAKER_RECOVERY_INTERVAL {
                    entry.breaker.probe_in_flight = true;
                    gen = entry.breaker.generation;
                    allowed = true;
                }
            }
        }
        if !allowed {
            entry.deferrals = entry.deferrals.saturating_add(1);
            self.dirty.store(true, Ordering::Release);
            let wait = entry
                .breaker
                .probe_after
                .unwrap_or(BREAKER_PROBE_AFTER)
                .saturating_sub(
                    entry
                        .breaker
                        .opened_at
                        .map(|o| now.saturating_duration_since(o))
                        .unwrap_or_default(),
                );
            return Err(wait.max(Duration::from_secs(1)));
        }
        let mut pace_wait = entry
            .last_call
            .map(|last| (last + entry.min_interval).saturating_duration_since(now))
            .unwrap_or(Duration::ZERO).max(recovery_wait);
        if self.deep_pass.load(Ordering::Acquire) && !self.first_dispatch.load(Ordering::Acquire) {
            let mut last = self.last_deep_call.lock();
            if let Some(previous) = *last {
                pace_wait = pace_wait
                    .max((previous + Duration::from_secs(10)).saturating_duration_since(now));
            }
            *last = Some(now + pace_wait);
        }
        self.first_dispatch.store(false,Ordering::Release);
        entry.last_call = Some(now + pace_wait);
        Ok((pace_wait, gen))
    }

    /// One dedicated idle-worker connection, never accessed by the transport thread.
    pub(crate) fn attach_journal(
        &self,
        mut conn: rusqlite::Connection,
        idle: &Arc<EnrichmentIdleGate>,
    ) -> rusqlite::Result<()> {
        conn.busy_timeout(Duration::ZERO)?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        self.restore(&conn, super::schema::epoch_secs(), Instant::now())?;
        self.checkpoint(&mut conn, super::schema::epoch_secs(), Instant::now())?;
        *self.journal.lock() = Some(ProviderJournal {
            conn,
            idle: Arc::downgrade(idle),
        });
        Ok(())
    }

    /// Admission is fail-closed: persist an unknown-outcome fence before handing the
    /// request to the HTTP client. A crash cannot erase a locally known dispatch.
    /// The 24h recovery quarantine is conservative, not a guessed Retry-After.
    pub(crate) fn set_active_provider_job(&self, job: Option<super::schedule::ProviderAlbumLease>) {
        *self.active_job.lock() = job;
        self.first_dispatch.store(job.is_some(),Ordering::Release);
    }

    /// Checkpoint individual successful album HTTP operations on the same
    /// idle journal connection. The release/signature scope deliberately
    /// spans quick and deep passes, but never different user/source evidence.
    fn album_request_scope(&self, journal: &ProviderJournal, provider: &str) -> Result<Option<(String,String)>,super::providers::ProviderError> {
        use rusqlite::OptionalExtension;
        use super::providers::ProviderError;
        let Some(job)=*self.active_job.lock() else { return Ok(None); };
        let Some(idle)=journal.idle.upgrade() else { return Err(ProviderError::Cancelled); };
        if !idle.is_idle_now() || !idle.deep_work_current() { return Err(ProviderError::Cancelled); }
        let scope: Option<(String,String)> = journal.conn.query_row("SELECT release_id,evidence_signature FROM enrichment_jobs WHERE job_id=?1 AND provider=?2 AND (strategy='provider_album_lookup' OR (provider='wikimedia' AND strategy IN ('soundtrack_credits','soundtrack_targeted_credits'))) AND status='leased' AND lease_expiry=?3 AND lease_expiry>?4",rusqlite::params![job.id,provider,job.expiry,super::schema::epoch_secs()],|r|Ok((r.get(0)?,r.get(1)?))).optional()
            .map_err(|_|ProviderError::Transient("album request checkpoint unavailable".into()))?;
        // The Wikimedia request is album-scoped. Omit the final track MBID
        // component so sibling track jobs can reuse the same revision response.
        Ok(scope.map(|(release, signature)| {
            let signature = if provider == "wikimedia" {
                signature.rsplit_once(':').map(|(album, _)| album.to_string()).unwrap_or(signature)
            } else { signature };
            (release, signature)
        }))
    }

    // Film discovery runs inside a Wikipedia job. Record the nested components
    // separately, using the leased album and no query text or model responses.
    pub(super) fn discovery_step(&self,step:&str,outcome:&str) {
        let Some(job)=*self.active_job.lock() else {return};
        let guard=self.journal.lock();
        let Some(journal)=guard.as_ref() else {return};
        if !journal.idle.upgrade().is_some_and(|g|g.is_idle_now() && g.deep_work_current()){return;}
        let _=journal.conn.execute("INSERT OR REPLACE INTO enrichment_steps
            SELECT pass,?1,release_id,'discovery',?2,?3 FROM enrichment_jobs
            WHERE job_id=?4 AND status='leased' AND lease_expiry=?5 AND lease_expiry>?3",
            rusqlite::params![step,outcome,super::schema::epoch_secs(),job.id,job.expiry]);
    }

    pub(crate) fn cached_album_request(&self, provider:&str, key:&str) -> Result<Option<Option<serde_json::Value>>,super::providers::ProviderError> {
        use rusqlite::OptionalExtension;
        use super::providers::ProviderError;
        if !matches!(provider,"musicbrainz"|"apple_music"|"wikimedia") { return Ok(None); }
        let guard=self.journal.lock();
        let Some(journal)=guard.as_ref() else {return Ok(None);};
        let Some((release,signature))=self.album_request_scope(journal,provider)? else {return Ok(None);};
        let row:Option<(bool,String)>=journal.conn.query_row("SELECT not_found,response_json FROM enrichment_album_request_evidence WHERE release_id=?1 AND provider=?2 AND evidence_signature=?3 AND request_key=?4 AND updated_at>?5",rusqlite::params![release,provider,signature,key,super::schema::epoch_secs()-RAW_RESPONSE_RETENTION_SECS],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(|_|ProviderError::Transient("album request checkpoint unavailable".into()))?;
        // Public URL + query hashes can share pages across rips. Never share
        // a parsed match, track ID, or negative search result between albums.
        if row.is_none() && provider=="wikimedia" {
            let payload:Option<String>=journal.conn.query_row(
                "SELECT response_json FROM enrichment_album_request_evidence
                 WHERE provider='wikimedia' AND not_found=0 AND request_key=?1 AND updated_at>?2
                 ORDER BY updated_at DESC LIMIT 1",
                rusqlite::params![key,super::schema::epoch_secs()-RAW_RESPONSE_RETENTION_SECS],
                |r|r.get(0)).optional().map_err(|_|ProviderError::Transient("Wikimedia checkpoint unavailable".into()))?;
            if let Some(value)=payload.and_then(|s|serde_json::from_str::<serde_json::Value>(&s).ok()) {
                if value.pointer("/parse/text").is_some_and(|v|v.is_string())
                    || value.pointer("/query/search").and_then(|v|v.as_array()).is_some_and(|a|!a.is_empty()) {
                    return Ok(Some(Some(value)));
                }
            }
        }
        Ok(row.and_then(|(missing,payload)| if missing {Some(None)} else {serde_json::from_str(&payload).ok().map(Some)}))
    }

    pub(crate) fn checkpoint_album_request(&self, provider:&str, key:&str, result:Option<&serde_json::Value>) -> Result<(),super::providers::ProviderError> {
        use super::providers::ProviderError;
        if !matches!(provider,"musicbrainz"|"apple_music"|"wikimedia") { return Ok(()); }
        let mut guard=self.journal.lock();
        let Some(journal)=guard.as_mut() else {return Ok(());};
        let Some((release,signature))=self.album_request_scope(journal,provider)? else {return Ok(());};
        let payload=serde_json::to_string(&result).map_err(|_|ProviderError::Transient("album evidence serialization failed".into()))?;
        // Oversized responses cannot be retained safely; keep the request
        // usable for this pass rather than persist unbounded provider data.
        if payload.len()>2*1024*1024 {return Ok(());}
        let now=super::schema::epoch_secs();
        let tx=journal.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|_|ProviderError::Transient("album checkpoint busy".into()))?;
        if !journal.idle.upgrade().is_some_and(|g|g.is_idle_now() && g.deep_work_current()) { return Err(ProviderError::Cancelled); }
        tx.execute("DELETE FROM enrichment_album_request_evidence WHERE release_id=?1 AND provider=?2 AND evidence_signature<>?3",rusqlite::params![release,provider,signature]).map_err(|_|ProviderError::Transient("album checkpoint cleanup failed".into()))?;
        tx.execute("DELETE FROM enrichment_album_request_evidence WHERE rowid IN (SELECT rowid FROM enrichment_album_request_evidence WHERE updated_at<=?1 ORDER BY updated_at LIMIT 16)",[now-RAW_RESPONSE_RETENTION_SECS]).map_err(|_|ProviderError::Transient("album checkpoint cleanup failed".into()))?;
        tx.execute("INSERT INTO enrichment_album_request_evidence(release_id,provider,evidence_signature,request_key,not_found,response_json,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(release_id,provider,evidence_signature,request_key) DO UPDATE SET not_found=excluded.not_found,response_json=excluded.response_json,updated_at=excluded.updated_at",rusqlite::params![release,provider,signature,key,result.is_none(),payload,now]).map_err(|_|ProviderError::Transient("album checkpoint write failed".into()))?;
        tx.execute("DELETE FROM enrichment_album_request_evidence WHERE rowid IN (SELECT rowid FROM enrichment_album_request_evidence WHERE release_id=?1 AND provider=?2 AND evidence_signature=?3 ORDER BY updated_at DESC,rowid DESC LIMIT -1 OFFSET 16)",rusqlite::params![release,provider,signature]).map_err(|_|ProviderError::Transient("album checkpoint bound failed".into()))?;
        tx.commit().map_err(|_|ProviderError::Transient("album checkpoint commit failed".into()))
    }

    /// Check the existing idle boundary during bounded CPU-only provider work.
    pub(crate) fn provider_work_current(&self) -> bool {
        self.journal.lock().as_ref().is_none_or(|journal| {
            journal.idle.upgrade().is_some_and(|idle| idle.is_idle_now())
        })
    }

    pub(crate) fn begin_dispatch(&self, provider: &str) -> bool {
        let mut journal = self.journal.lock();
        let Some(journal) = journal.as_mut() else {
            self.mark_dispatched(provider);
            return true;
        };
        let Some(idle) = journal.idle.upgrade() else {
            return false;
        };
        if !idle.provider_transport_eligible() || !idle.deep_work_current() {
            return false;
        }
        let epoch = super::schema::epoch_secs();
        if self
            .checkpoint(&mut journal.conn, epoch, Instant::now())
            .is_err()
        {
            return false;
        }
        let dispatched = {
            let guard = self.providers.lock();
            let Some(entry) = guard.get(provider) else {
                return false;
            };
            if entry.in_flight {
                return false;
            }
            entry.dispatched.saturating_add(1)
        };
        if !idle.provider_transport_eligible() || !idle.deep_work_current() {
            return false;
        }
        let Ok(tx) = journal
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        else {
            return false;
        };
        if let Some(job) = *self.active_job.lock() {
            if !matches!(tx.execute("UPDATE enrichment_jobs SET dispatched_attempts=dispatched_attempts+1 WHERE job_id=?1 AND status='leased' AND lease_expiry=?2 AND lease_expiry>?3",rusqlite::params![job.id,job.expiry,epoch]),Ok(1)) {return false;}
        }
        if tx.execute("INSERT INTO enrichment_provider_dispatch_fence(provider,unknown_until,dispatched) VALUES(?1,?2,?3) ON CONFLICT(provider) DO UPDATE SET unknown_until=MAX(unknown_until,excluded.unknown_until),dispatched=excluded.dispatched", rusqlite::params![provider,epoch.saturating_add(unknown_dispatch_quarantine_secs(provider)),dispatched]).is_err() || tx.commit().is_err() { return false; }
        self.mark_dispatched(provider);
        idle.provider_transport_eligible() && idle.deep_work_current()
    }

    pub(crate) fn flush_journal(&self) -> rusqlite::Result<()> {
        if let Some(journal) = self.journal.lock().as_mut() {
            if journal
                .idle
                .upgrade()
                .is_some_and(|g| g.provider_transport_eligible())
            {
                self.checkpoint(
                    &mut journal.conn,
                    super::schema::epoch_secs(),
                    Instant::now(),
                )?;
            }
        }
        Ok(())
    }

    /// Count only actual dispatches, after local pacing/circuit admission.
    pub fn mark_dispatched(&self, provider: &str) {
        self.mark_dispatched_at(provider, Instant::now());
    }

    pub(crate) fn mark_dispatched_at(&self, provider: &str, now: Instant) {
        if let Some(entry) = self.providers.lock().get_mut(provider) {
            // Reservation may precede the actual HTTP admission by journal I/O
            // or scheduling latency. Anchor the next slot to the later instant.
            entry.last_call = Some(entry.last_call.map_or(now, |last| last.max(now)));
            if self.deep_pass.load(Ordering::Acquire) {
                let mut last = self.last_deep_call.lock();
                *last = Some(last.map_or(now, |previous| previous.max(now)));
            }
            entry.dispatched = entry.dispatched.saturating_add(1);
            entry.in_flight = true;
            self.dirty.store(true, Ordering::Release);
        }
    }

    pub fn record_at(&self, provider: &str, gen: u64, outcome: GateOutcome, now: Instant) {
        let mut guard = self.providers.lock();
        if let Some(entry) = guard.get_mut(provider) {
            if matches!(outcome, GateOutcome::Success | GateOutcome::NotFound) {
                entry.completed = entry.completed.saturating_add(1);
            }
            entry.in_flight = false;
            entry.breaker.record(gen, outcome, now);
            self.dirty.store(true, Ordering::Release);
        }
        drop(guard);
        // A failed/transport-blocked flush leaves the durable fence intact.
        let _ = self.flush_journal();
    }

    /// Restore persisted cooldowns using wall time; in-memory pacing uses monotonic time.
    pub fn restore(
        &self,
        conn: &rusqlite::Connection,
        epoch: i64,
        now: Instant,
    ) -> rusqlite::Result<()> {
        let mut stmt = conn.prepare("SELECT p.provider,p.deadline,p.failures,p.recoveries,p.dispatched,p.deferrals,p.completed,c.reason FROM enrichment_provider_state p LEFT JOIN enrichment_provider_cooldown c ON c.provider=p.provider AND c.deadline=p.deadline")?;
        let mut guard = self.providers.lock();
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, u32>(2)?,
                r.get::<_, u32>(3)?,
                r.get::<_, u64>(4)?,
                r.get::<_, u64>(5)?,
                r.get::<_, u64>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })? {
            let (provider, deadline, failures, recoveries, dispatched, deferrals, completed, reason) = row?;
            if let Some(entry) = guard.get_mut(&provider) {
                entry.breaker.failures = failures;
                entry.breaker.recoveries = recoveries;
                if failures >= BREAKER_THRESHOLD || reason.is_some() {
                    let mut remaining = deadline.saturating_sub(epoch).max(0) as u64;
                    let legacy = reason.is_none() && failures==BREAKER_THRESHOLD && recoveries==0
                        && (provider=="qwen" || audited_interruption(&provider,deadline,dispatched,completed));
                    entry.breaker.reason=Some(if legacy {
                        remaining=remaining.min(unknown_dispatch_quarantine_secs(&provider) as u64);
                        entry.breaker.failures=0;
                        self.dirty.store(true,Ordering::Release);
                        "interrupted_request".into()
                    } else {reason.unwrap_or_else(||"legacy_cooldown".into())});
                    entry.breaker.opened_at = Some(now);
                    entry.breaker.probe_after = Some(Duration::from_secs(remaining));
                    entry.breaker.generation = 1;
                    entry.breaker.probe_in_flight = false;
                }
                entry.dispatched = dispatched;
                entry.deferrals = deferrals;
                entry.completed = completed;
            }
        }
        let mut fences = conn.prepare(
            "SELECT provider,unknown_until,dispatched FROM enrichment_provider_dispatch_fence",
        )?;
        for row in fences.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, u64>(2)?,
            ))
        })? {
            let (provider, deadline, dispatched) = row?;
            if let Some(entry) = guard.get_mut(&provider) {
                entry.dispatched = entry.dispatched.max(dispatched);
                let previous = entry
                    .breaker
                    .snapshot(&provider, now)
                    .retry_after_secs
                    .unwrap_or(0);
                let remaining = deadline.saturating_sub(epoch).max(0) as u64;
                let remaining=remaining.min(unknown_dispatch_quarantine_secs(&provider) as u64);
                if previous <= remaining && entry.breaker.reason.is_none() {
                    entry.breaker.reason=Some("interrupted_request".into());
                }
                entry.breaker.recoveries = 0;
                entry.breaker.opened_at = Some(now);
                entry.breaker.probe_after = Some(Duration::from_secs(previous.max(remaining)));
                entry.breaker.generation = entry.breaker.generation.saturating_add(1);
                entry.breaker.probe_in_flight = false;
                entry.in_flight = false;
                self.dirty.store(true, Ordering::Release);
            }
        }
        Ok(())
    }

    pub fn checkpoint(
        &self,
        conn: &mut rusqlite::Connection,
        epoch: i64,
        now: Instant,
    ) -> rusqlite::Result<()> {
        if !self.dirty.load(Ordering::Acquire) {
            return Ok(());
        }
        // Snapshot the small registry without holding its mutex across SQLite writes.
        let rows: Vec<_> = self
            .providers
            .lock()
            .iter()
            .map(|(name, entry)| {
                let snap = entry.breaker.snapshot(name, now);
                (
                    name.clone(),
                    epoch.saturating_add(
                        snap.retry_after_secs.unwrap_or(0).min(i64::MAX as u64) as i64
                    ),
                    entry.breaker.failures,
                    entry.breaker.recoveries,
                    entry.dispatched,
                    entry.deferrals,
                    entry.completed,
                    entry.in_flight,
                    snap.cooldown_reason,
                )
            })
            .collect();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for (name, deadline, failures, recoveries, dispatched, deferrals, completed, in_flight, reason) in
            rows
        {
            tx.execute("INSERT INTO enrichment_provider_state(provider,deadline,failures,recoveries,dispatched,deferrals,completed) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(provider) DO UPDATE SET deadline=excluded.deadline,failures=excluded.failures,recoveries=excluded.recoveries,dispatched=excluded.dispatched,deferrals=excluded.deferrals,completed=excluded.completed", rusqlite::params![name,deadline,failures,recoveries,dispatched,deferrals,completed])?;
            if let Some(reason)=reason {
                tx.execute("INSERT OR REPLACE INTO enrichment_provider_cooldown(provider,reason,deadline) VALUES(?1,?2,?3)",rusqlite::params![name,reason,deadline])?;
            } else {
                tx.execute("DELETE FROM enrichment_provider_cooldown WHERE provider=?1",[&name])?;
            }
            if !in_flight {
                tx.execute(
                    "DELETE FROM enrichment_provider_dispatch_fence WHERE provider=?1",
                    [&name],
                )?;
            }
        }
        tx.commit()?;
        self.dirty.store(false, Ordering::Release);
        Ok(())
    }

    pub fn snapshot(&self) -> Vec<ProviderGateSnapshot> {
        let now = Instant::now();
        let guard = self.providers.lock();
        let mut list: Vec<ProviderGateSnapshot> = guard
            .iter()
            .map(|(name, st)| {
                let mut snap = st.breaker.snapshot(name, now);
                snap.dispatched_requests = st.dispatched;
                snap.local_deferrals = st.deferrals;
                snap.completed_requests = st.completed;
                snap
            })
            .collect();
        list.sort_by(|a, b| a.provider.cmp(&b.provider));
        list
    }
}
