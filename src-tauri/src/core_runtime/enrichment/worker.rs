use super::artwork_worker::{process_album_artwork_item, process_artist_artwork_item, ArtworkProcessOutcome};
use super::gate::GateRegistry;
use super::image_store::ImageStore;
use super::matcher::{
    clean_folder_album_title, evaluate_album_candidates, evaluate_recording_candidates_for_track,
    is_defective_copied_artist, is_missing_track_artist, is_placeholder_value, is_va_artist,
    normalize_alnum_string, parse_filename_evidence, parse_folder_path_evidence,
    phonetic_text_dist, CandidateAlbum, CatalogueFolderVocabulary, CreditProvenance, LocalAlbum,
    LocalTrack, MatchOutcome, ParsedFolderEvidence, TrackProposal, TrackResolutionDecision,
    TrackResolutionOutcome,
};
use super::providers::{
    AcoustIdClient, AcoustIdProvider, AppleMusicProvider, ExternalArtworkProvider,
    MetadataProvider, MusicBrainzProvider, ProviderError, RecordingCandidate,
};
use super::schema::{
    build_catalogue_folder_vocabulary, compute_release_raw_signature, ensure_schema,
    enqueue_folder_evidence_candidates, epoch_secs, get_enrichment_config,
    get_strict_track_auto_apply, is_entity_or_field_user_locked,
    is_release_in_corrupted_duplicate_cluster, list_watched_root_paths,
    mark_curate_queue_projection_stale, reconcile_release_effective_credits,
    reconcile_track_effective_credits, resolve_acoustid_api_key,
    run_incremental_track_artist_requeue_step_with_stats, seed_pending_albums_and_artwork,
    ProviderGateSnapshot,
};
use crate::db::AppDb;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::{watch, Notify};

pub const COOLDOWN_MS: u64 = 30_000;
const COALESCE_BATCH_SIZE: usize = 5;
const COALESCE_QUIET_SECS: u64 = 2;
const MAX_SSE_EVENTS: usize = 64;

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub struct EnrichmentIdleGate {
    pub(super) review_window: Mutex<Option<super::ReviewWindow>>,
    transport_active: AtomicBool,
    transport_state_confirmed: AtomicBool,
    last_stopped_ms: AtomicU64,
    enrichment_idle_since_ms: AtomicU64,
    production_enrichment_gate: AtomicBool,
    cooldown_ms: AtomicU64,
    user_paused: AtomicBool,
    enabled: AtomicBool,
    shutdown: AtomicBool,
    catalog_dirty_version: AtomicU64,
    curate_prep_in_flight: AtomicUsize,
    last_curate_prep_done_ms: AtomicU64,
    pub(super) seed_error: Mutex<Option<String>>,
    current_album: Mutex<Option<(String, String)>>,
    wake_sequence: AtomicU64,
    catalogue_revision: AtomicU64,
    deep_revision: AtomicU64,
    deep_preemptible: AtomicBool,
    wake_lock: Mutex<()>,
    wake_cond: Condvar,
    curate_wake_lock: Mutex<()>,
    curate_wake_cond: Condvar,
    cancel_notify: Notify,
    permit_lock: Mutex<()>,
    permit_generation: AtomicU64,
    permit_watch_tx: watch::Sender<u64>,
    events: Mutex<VecDeque<Value>>,
    abandoned_provider: Mutex<Option<super::schedule::ProviderAlbumLease>>,
    abandoned_deep: Mutex<Option<super::schedule::DeepAlbumJob>>,
    abandoned_artwork: Mutex<Option<super::schedule::ArtworkLease>>,
    pub(super) gates: Arc<GateRegistry>,
}

/// Revocable export permit tied to a monotonic transport-idle generation.
/// Registered for cancellation *before* eligibility is confirmed so playback intent
/// cannot race or lose wakeups between eligibility check and chunk dispatch.
pub struct ExportPermit {
    gate: Arc<EnrichmentIdleGate>,
    generation: u64,
    watch_rx: watch::Receiver<u64>,
}

impl ExportPermit {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_valid(&self) -> bool {
        self.gate.permit_generation.load(Ordering::Acquire) == self.generation
            && self.gate.is_audio_export_eligible()
    }

    /// Resolves as soon as this permit is revoked or transport is no longer strictly idle.
    pub async fn cancelled(&mut self) {
        loop {
            if !self.is_valid() {
                return;
            }
            if self.watch_rx.changed().await.is_err() {
                return;
            }
        }
    }
}

impl EnrichmentIdleGate {
    pub fn new(gates: Arc<GateRegistry>) -> Self {
        let (permit_watch_tx, _rx) = watch::channel(0u64);
        Self {
            review_window: Mutex::new(None),
            transport_active: AtomicBool::new(false),
            transport_state_confirmed: AtomicBool::new(false),
            last_stopped_ms: AtomicU64::new(0),
            enrichment_idle_since_ms: AtomicU64::new(0),
            production_enrichment_gate: AtomicBool::new(false),
            cooldown_ms: AtomicU64::new(COOLDOWN_MS),
            user_paused: AtomicBool::new(false),
            enabled: AtomicBool::new(true),
            shutdown: AtomicBool::new(false),
            catalog_dirty_version: AtomicU64::new(0),
            curate_prep_in_flight: AtomicUsize::new(0),
            last_curate_prep_done_ms: AtomicU64::new(0),
            seed_error: Mutex::new(None),
            current_album: Mutex::new(None),
            wake_sequence: AtomicU64::new(0),
            catalogue_revision: AtomicU64::new(0),
            deep_revision: AtomicU64::new(0),
            deep_preemptible: AtomicBool::new(false),
            wake_lock: Mutex::new(()),
            wake_cond: Condvar::new(),
            curate_wake_lock: Mutex::new(()),
            curate_wake_cond: Condvar::new(),
            cancel_notify: Notify::new(),
            permit_lock: Mutex::new(()),
            permit_generation: AtomicU64::new(0),
            permit_watch_tx,
            events: Mutex::new(VecDeque::new()),
            abandoned_provider: Mutex::new(None),
            abandoned_deep: Mutex::new(None),
            abandoned_artwork: Mutex::new(None),
            gates,
        }
    }

    // Only the serialized worker records abandoned leases; no DB access on
    // playback/cancellation paths. Drain before claiming another job.
    pub(super) fn abandon_provider(&self, lease: super::schedule::ProviderAlbumLease) {
        *self.abandoned_provider.lock().unwrap() = Some(lease);
    }

    pub(super) fn drain_abandoned_jobs(&self, conn: &Connection) -> rusqlite::Result<()> {
        if !self.is_idle_now() { return Ok(()); }
        let mut abandoned = self.abandoned_provider.lock().unwrap();
        if let Some(lease) = *abandoned {
            super::schedule::release_provider_lease(conn,lease,epoch_secs())?;
            *abandoned=None;
        }
        drop(abandoned);
        if !self.is_idle_now() { return Ok(()); }
        let mut parent = self.abandoned_deep.lock().unwrap();
        if let Some(job)=parent.as_ref() {
            super::schedule::finish_deep_album(conn,job,epoch_secs(),false)?;
            *parent=None;
        }
        drop(parent);
        if !self.is_idle_now() {return Ok(());}
        let mut artwork=self.abandoned_artwork.lock().unwrap();
        if let Some(lease)=artwork.as_ref(){super::schedule::release_artwork(conn,lease)?;*artwork=None;}
        Ok(())
    }

    /// Confirm that transport state is known and currently idle (fail-closed startup gate).
    pub fn confirm_transport_idle(&self) {
        let _guard = self.permit_lock.lock();
        self.transport_state_confirmed.store(true, Ordering::Release);
        self.wake();
        self.wake_curate();
    }

    pub fn is_transport_state_confirmed(&self) -> bool {
        self.transport_state_confirmed.load(Ordering::Acquire)
    }

    /// Strictly fail-closed eligibility for Phase 5 NAS audio export.
    /// Blocks Unknown startup state, Shutdown, Loading, Playing, Paused, and the 30s post-stop cooldown.
    pub fn is_audio_export_eligible(&self) -> bool {
        self.transport_state_confirmed.load(Ordering::Acquire)
            && self.is_transport_storage_idle()
    }

    /// Atomically register for cancellation and verify strict idle eligibility under the
    /// same coordination lock that playback intent uses to revoke permits.
    pub fn try_acquire_export_permit(self: &Arc<Self>) -> Option<ExportPermit> {
        let _guard = self.permit_lock.lock().ok()?;
        let watch_rx = self.permit_watch_tx.subscribe();
        let generation = self.permit_generation.load(Ordering::Acquire);
        if !self.is_audio_export_eligible() {
            return None;
        }
        Some(ExportPermit {
            gate: Arc::clone(self),
            generation,
            watch_rx,
        })
    }

    fn revoke_export_permits_locked(&self) {
        let next = self.permit_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.permit_watch_tx.send(next);
    }

    pub fn set_cooldown_ms(&self, ms: u64) {
        self.cooldown_ms.store(ms, Ordering::Release);
        self.wake();
        self.wake_curate();
    }

    pub fn set_transport_active(&self, active: bool) {
        {
            let _guard = self.permit_lock.lock();
            self.transport_state_confirmed.store(true, Ordering::Release);
            let was_active = self.transport_active.swap(active, Ordering::AcqRel);
            if active {
                self.revoke_export_permits_locked();
                self.cancel_notify.notify_waiters();
            } else if was_active {
                let now = now_epoch_ms();
                self.last_stopped_ms.store(now, Ordering::Release);
                self.enrichment_idle_since_ms.store(now, Ordering::Release);
            }
        }
        self.wake();
        self.wake_curate();
    }

    pub fn apply_recovery_cooldown(&self, remaining_ms: u64) {
        if remaining_ms == 0 {
            return;
        }
        let cooldown = self.cooldown_ms.load(Ordering::Acquire);
        let elapsed = cooldown.saturating_sub(remaining_ms.min(cooldown));
        let stop_ts = now_epoch_ms().saturating_sub(elapsed);
        self.last_stopped_ms.store(stop_ts, Ordering::Release);
        self.enrichment_idle_since_ms.store(now_epoch_ms(), Ordering::Release);
        self.wake();
        self.wake_curate();
    }

    pub fn clear_cooldown(&self) {
        self.last_stopped_ms.store(0, Ordering::Release);
        self.wake();
        self.wake_curate();
    }

    pub fn sync_config(&self, enabled: bool, user_paused: bool) {
        let old_enabled = self.enabled.swap(enabled, Ordering::AcqRel);
        let old_paused = self.user_paused.swap(user_paused, Ordering::AcqRel);
        if old_enabled != enabled || old_paused != user_paused {
            if !enabled || user_paused { self.cancel_notify.notify_waiters(); }
            self.wake();
        }
    }

    pub fn shutdown(&self) {
        {
            let _guard = self.permit_lock.lock();
            self.shutdown.store(true, Ordering::Release);
            self.revoke_export_permits_locked();
            self.cancel_notify.notify_waiters();
        }
        self.wake();
        self.wake_curate();
    }

    pub fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }

    pub fn wake(&self) {
        if let Ok(_g) = self.wake_lock.lock() {
            self.wake_sequence.fetch_add(1, Ordering::AcqRel);
            self.wake_cond.notify_all();
        }
    }

    /// Only actual scan completion calls this; ordinary transport/config wakes do not preempt.
    pub(crate) fn catalogue_changed(&self) {
        self.catalogue_revision.fetch_add(1,Ordering::AcqRel);
        if self.gates.is_deep_pass() && self.deep_preemptible.load(Ordering::Acquire) {
            self.cancel_notify.notify_waiters();
        }
        self.wake();
    }

    pub(crate) fn start_deep_pass(&self, preemptible: bool) {
        self.deep_revision.store(self.catalogue_revision.load(Ordering::Acquire),Ordering::Release);
        self.deep_preemptible.store(preemptible,Ordering::Release);
        self.gates.set_pass(false,true);
    }

    pub(crate) fn deep_work_current(&self)->bool {
        !self.gates.is_deep_pass() || !self.deep_preemptible.load(Ordering::Acquire)
            || self.deep_revision.load(Ordering::Acquire)==self.catalogue_revision.load(Ordering::Acquire)
    }

    pub fn wake_curate(&self) {
        if let Ok(_g) = self.curate_wake_lock.lock() {
            self.curate_wake_cond.notify_all();
        }
    }

    pub fn wait_curate(&self, max_wait: Duration) {
        if let Ok(guard) = self.curate_wake_lock.lock() {
            let _ = self.curate_wake_cond.wait_timeout(guard, max_wait);
        }
    }

    pub fn is_transport_active(&self) -> bool {
        self.transport_active.load(Ordering::Acquire)
    }

    pub fn is_transport_storage_idle(&self) -> bool {
        !self.shutdown.load(Ordering::Acquire)
            && !self.transport_active.load(Ordering::Acquire)
            && self.cooldown_remaining_ms() == 0
    }

    pub fn begin_curate_prep(&self) {
        self.curate_prep_in_flight.fetch_add(1, Ordering::AcqRel);
    }

    pub fn end_curate_prep(&self) {
        self.last_curate_prep_done_ms
            .store(now_epoch_ms(), Ordering::Release);
        self.curate_prep_in_flight.fetch_sub(1, Ordering::AcqRel);
        self.wake_curate();
    }

    pub fn curate_prep_settle_remaining_ms(&self, settle_ms: u64) -> u64 {
        if self.curate_prep_in_flight.load(Ordering::Acquire) > 0 {
            return settle_ms;
        }
        let last = self.last_curate_prep_done_ms.load(Ordering::Acquire);
        if last == 0 {
            return 0;
        }
        settle_ms.saturating_sub(now_epoch_ms().saturating_sub(last))
    }

    pub fn cooldown_remaining_ms(&self) -> u64 {
        if self.transport_active.load(Ordering::Acquire) {
            return self.cooldown_ms.load(Ordering::Acquire);
        }
        let stopped = self.last_stopped_ms.load(Ordering::Acquire);
        if stopped == 0 {
            return 0;
        }
        let cooldown = self.cooldown_ms.load(Ordering::Acquire);
        let elapsed = now_epoch_ms().saturating_sub(stopped);
        cooldown.saturating_sub(elapsed)
    }

    /// Independent background cooldown: interactive immediate-stop must not clear it.
    fn enrichment_cooldown_remaining_ms(&self) -> u64 {
        let since = self.enrichment_idle_since_ms.load(Ordering::Acquire);
        if since == 0 { return 0; }
        self.cooldown_ms.load(Ordering::Acquire).saturating_sub(now_epoch_ms().saturating_sub(since))
    }

    #[cfg(test)]
    pub(super) fn set_test_idle_elapsed(&self, ms:u64) {
        self.enrichment_idle_since_ms.store(now_epoch_ms().saturating_sub(ms),Ordering::Release);
    }

    fn continuous_idle_ms(&self) -> u64 {
        if self.is_transport_active() { return 0; }
        let since = self.enrichment_idle_since_ms.load(Ordering::Acquire);
        if since == 0 { return 0; }
        now_epoch_ms().saturating_sub(since)
    }

    pub(crate) fn provider_transport_eligible(&self) -> bool {
        self.is_transport_storage_idle() && self.enrichment_cooldown_remaining_ms() == 0
            && (!self.production_enrichment_gate.load(Ordering::Acquire) || self.is_transport_state_confirmed())
    }

    pub(super) fn gemini_ready(&self, research_deferred: bool) -> bool {
        self.is_idle_now() && !self.gates.is_quick_pass() && !research_deferred
    }

    pub fn is_idle_now(&self) -> bool {
        !self.shutdown.load(Ordering::Acquire)
            && self.enabled.load(Ordering::Acquire)
            && !self.user_paused.load(Ordering::Acquire)
            && !self.transport_active.load(Ordering::Acquire)
            && self.cooldown_remaining_ms() == 0
            && self.enrichment_cooldown_remaining_ms() == 0
            && (!self.production_enrichment_gate.load(Ordering::Acquire) || self.is_transport_state_confirmed())
            && self.deep_work_current()
    }

    pub fn runtime_state(&self) -> (&'static str, Option<u64>) {
        if !self.enabled.load(Ordering::Acquire) {
            return ("disabled", None);
        }
        if self.user_paused.load(Ordering::Acquire) {
            return ("user_paused", None);
        }
        if self.transport_active.load(Ordering::Acquire) {
            return ("paused_playback", None);
        }
        let rem = self.cooldown_remaining_ms().max(self.enrichment_cooldown_remaining_ms());
        if rem > 0 {
            return ("cooldown", Some(rem.div_ceil(1000).max(1)));
        }
        ("active", None)
    }

    pub fn current_album(&self) -> Option<(String, String)> {
        self.current_album.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_current_album(&self, album: Option<(String, String)>) {
        if let Ok(mut g) = self.current_album.lock() {
            *g = album;
        }
    }

    pub fn mark_catalog_dirty(&self) {
        self.catalog_dirty_version.fetch_add(1, Ordering::AcqRel);
    }

    pub fn catalog_dirty_version(&self) -> u64 {
        self.catalog_dirty_version.load(Ordering::Acquire)
    }

    pub fn push_event(&self, event: &str, data: Value) {
        if let Ok(mut q) = self.events.lock() {
            if q.len() >= MAX_SSE_EVENTS {
                q.pop_front();
            }
            q.push_back(json!({ "event": event, "data": data }));
        }
    }

    pub fn take_events(&self) -> Vec<Value> {
        self.events
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default()
    }

    pub fn provider_gates_snapshot(&self) -> Vec<ProviderGateSnapshot> {
        self.gates.snapshot()
    }

    pub fn cancel_notify(&self) -> &Notify {
        &self.cancel_notify
    }
}

pub struct CuratePrepGuard {
    gate: Arc<EnrichmentIdleGate>,
}

impl CuratePrepGuard {
    pub fn acquire(gate: Arc<EnrichmentIdleGate>) -> Self {
        gate.begin_curate_prep();
        Self { gate }
    }
}

impl Drop for CuratePrepGuard {
    fn drop(&mut self) {
        self.gate.end_curate_prep();
    }
}

pub struct EnrichmentWorkerConfig {
    pub db_path: PathBuf,
    pub artwork_dir: PathBuf,
    pub enable_external: bool,
}

pub struct EnrichmentWorker {
    gate: Arc<EnrichmentIdleGate>,
    join: Option<JoinHandle<()>>,
}

impl EnrichmentWorker {
    pub fn start(
        db: &AppDb,
        config: EnrichmentWorkerConfig,
        gate: Arc<EnrichmentIdleGate>,
        gates: Arc<GateRegistry>,
    ) -> Self {
        {
            let conn = db.conn.lock();
            let _ = ensure_schema(&conn);
            if let Ok((enabled, user_paused, _)) = get_enrichment_config(&conn) {
                gate.sync_config(enabled, user_paused);
            }
        }

        gate.enrichment_idle_since_ms.store(now_epoch_ms(), Ordering::Release);
        gate.production_enrichment_gate.store(true, Ordering::Release);
        let mut providers: Vec<Arc<dyn MetadataProvider>> = if config.enable_external {
            vec![
                Arc::new(AppleMusicProvider::new(Arc::clone(&gates))),
                Arc::new(MusicBrainzProvider::new(Arc::clone(&gates))),
                Arc::new(super::wikimedia::WikimediaProvider::new(Arc::clone(&gates))),
            ]
        } else {
            Vec::new()
        };
        if config.enable_external {
            if let Some(provider) = super::qwen::QwenProvider::from_env(Arc::clone(&gates)) {
                providers.push(Arc::new(provider));
            }
        }
        let ext_art: Option<Arc<dyn ExternalArtworkProvider>> = if config.enable_external {
            Some(Arc::new(super::providers::CompositeArtworkProvider::new(
                Arc::clone(&gates),
            )))
        } else {
            None
        };
        let acoustid_client: Option<Arc<dyn AcoustIdClient>> = if config.enable_external {
            Some(Arc::new(AcoustIdProvider::new(Arc::clone(&gates))))
        } else {
            None
        };

        Self::start_with_providers_and_acoustid(
            config,
            gate,
            providers,
            ext_art,
            acoustid_client,
        )
    }

    pub fn start_with_providers(
        config: EnrichmentWorkerConfig,
        gate: Arc<EnrichmentIdleGate>,
        providers: Vec<Arc<dyn MetadataProvider>>,
        external_artwork: Option<Arc<dyn ExternalArtworkProvider>>,
    ) -> Self {
        Self::start_with_providers_and_acoustid(config, gate, providers, external_artwork, None)
    }

    pub fn start_with_providers_and_acoustid(
        config: EnrichmentWorkerConfig,
        gate: Arc<EnrichmentIdleGate>,
        providers: Vec<Arc<dyn MetadataProvider>>,
        external_artwork: Option<Arc<dyn ExternalArtworkProvider>>,
        acoustid_client: Option<Arc<dyn AcoustIdClient>>,
    ) -> Self {
        let gate_thread = Arc::clone(&gate);
        let join = thread::Builder::new()
            .name("cadence-enrichment".into())
            .spawn(move || {
                apply_background_thread_isolation();
                run_worker_loop(
                    config,
                    gate_thread,
                    providers,
                    external_artwork,
                    acoustid_client,
                );
            })
            .ok();

        Self { gate, join }
    }

    pub fn gate(&self) -> &Arc<EnrichmentIdleGate> {
        &self.gate
    }

    pub fn shutdown(&mut self) {
        self.gate.shutdown();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for EnrichmentWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub(crate) fn configure_background_thread() {
    apply_background_thread_isolation();
}

fn apply_background_thread_isolation() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadAffinityMask, SetThreadPriority,
            THREAD_MODE_BACKGROUND_BEGIN, THREAD_PRIORITY_BELOW_NORMAL,
        };
        if SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) == 0 {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        let cores = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(usize::BITS as usize);
        if cores >= 4 {
            let all = if cores == usize::BITS as usize {
                usize::MAX
            } else {
                (1usize << cores) - 1
            };
            let _ = SetThreadAffinityMask(GetCurrentThread(), all & !0b11);
        }
    }
    #[cfg(unix)]
    unsafe {
        let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        #[cfg(target_os = "linux")]
        {
            // Set idle I/O scheduling class (fallback to lowest best-effort level 7 if unprivileged).
            const IOPRIO_WHO_PROCESS: libc::c_int = 1;
            const IOPRIO_CLASS_BE: libc::c_int = 2;
            const IOPRIO_CLASS_IDLE: libc::c_int = 3;
            const IOPRIO_CLASS_SHIFT: libc::c_int = 13;
            let idle_prio = (IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT) | 0;
            if libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, 0, idle_prio) != 0 {
                let low_be = (IOPRIO_CLASS_BE << IOPRIO_CLASS_SHIFT) | 7;
                let _ = libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, 0, low_be);
            }
            // Pin away from Cores 0/1 and the streaming pacer core when >= 4 CPUs are available.
            let cores = thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1);
            let available: Vec<usize> = (0..cores).collect();
            let partition = crate::core_runtime::partition_truenas_cpus(&available);
            let bg_cores: Vec<usize> = partition
                .control_cores
                .into_iter()
                .filter(|&c| c >= 2 && Some(c) != partition.pacer_core)
                .collect();
            if !bg_cores.is_empty() {
                let mut set: libc::cpu_set_t = std::mem::zeroed();
                libc::CPU_ZERO(&mut set);
                for cpu in bg_cores {
                    if cpu < libc::CPU_SETSIZE as usize {
                        libc::CPU_SET(cpu, &mut set);
                    }
                }
                let _ = libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
            }
        }
    }
}

fn open_worker_db(db_path: &PathBuf) -> rusqlite::Result<Connection> {
    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;",
    )?;
    ensure_schema(&conn)?;
    Ok(conn)
}

fn run_worker_loop(
    config: EnrichmentWorkerConfig,
    gate: Arc<EnrichmentIdleGate>,
    providers: Vec<Arc<dyn MetadataProvider>>,
    external_artwork: Option<Arc<dyn ExternalArtworkProvider>>,
    acoustid_client: Option<Arc<dyn AcoustIdClient>>,
) {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let Ok(mut conn) = open_worker_db(&config.db_path) else {
        return;
    };
    let store = ImageStore::new(config.artwork_dir);
    let data_dir = config.db_path.parent().map(Path::to_path_buf);

    let mut pending_catalog_flush = 0usize;
    let mut last_change_at: Option<Instant> = None;
    let mut folder_evidence_seeded = false;
    let mut restored_provider_state = false;
    let mut recovery_complete = false;
    let mut track_retry_repaired = false;
    let mut wikimedia_priority_repaired = false;
    let mut album_handoff_repaired = false;
    let mut recovery_check_at = Instant::now();
    let mut batch_check = None::<Instant>;
    let mut miss_check_at: Option<Instant> = None;
    let mut quick_slots = 0u64;
    let mut deep_slots = 0u64;
    let mut last_seed: Option<(i64, u64, Instant)> = None;
    let _ = gate.enrichment_idle_since_ms.compare_exchange(0, now_epoch_ms(), Ordering::AcqRel, Ordering::Acquire);

    let flush_coalesced_if_needed =
        |force: bool, count: &mut usize, last_at: &mut Option<Instant>| {
            if *count == 0 {
                return;
            }
            let quiet_elapsed = last_at
                .map(|t| t.elapsed() >= Duration::from_secs(COALESCE_QUIET_SECS))
                .unwrap_or(false);
            if force || *count >= COALESCE_BATCH_SIZE || quiet_elapsed {
                *count = 0;
                *last_at = None;
                gate.mark_catalog_dirty();
            }
        };

    while !gate.is_shutdown() {
        let wake_sequence = gate.wake_sequence.load(Ordering::Acquire);
        let catalogue_at_loop = gate.catalogue_revision.load(Ordering::Acquire);
        // Restore and flush provider restrictions before any idle network dispatch,
        // including staged cover overrides while automatic enrichment is disabled.
        let transport_eligible = gate.is_transport_storage_idle() && gate.enrichment_cooldown_remaining_ms() == 0
            && (!gate.production_enrichment_gate.load(Ordering::Acquire) || gate.is_transport_state_confirmed());
        if transport_eligible {
            let restored = restored_provider_state || Connection::open(&config.db_path).and_then(|journal| gate.gates.attach_journal(journal, &gate)).is_ok();
            restored_provider_state = restored;
            if !restored || gate.gates.flush_journal().is_err() {
                if let Ok(guard) = gate.wake_lock.lock() { let _ = gate.wake_cond.wait_timeout(guard, Duration::from_secs(5)); }
                continue;
            }
        }
        // Wait while playback, cooldown, pause, or disable is active
        if !gate.is_idle_now() {
            gate.set_current_album(None);
            flush_coalesced_if_needed(true, &mut pending_catalog_flush, &mut last_change_at);

            // User-staged cover art overrides (priority 0) still finish downloading when
            // Auto-Enrichment is paused or disabled, provided transport/storage are strictly idle.
            if gate.is_transport_storage_idle() && gate.enrichment_cooldown_remaining_ms() == 0 && (!gate.production_enrichment_gate.load(Ordering::Acquire) || gate.is_transport_state_confirmed()) {
                if let Some((_kind, entity_id, _prio, enq_at, attempts)) =
                    next_user_override_artwork_item(&conn)
                {
                    let is_transport_idle_closure = || gate.is_transport_storage_idle() && gate.enrichment_cooldown_remaining_ms() == 0;
                    let outcome = rt.block_on(process_album_artwork_item(
                        &mut conn, &gate.gates,
                        &store,
                        external_artwork.as_ref(),
                        &entity_id,
                        enq_at,
                        attempts,
                        500,
                        false,
                        &is_transport_idle_closure,
                        gate.cancel_notify(),
                    ));
                    match outcome {
                        ArtworkProcessOutcome::Found => {
                            gate.push_event(
                                "enrichment.updated",
                                json!({ "releaseId": entity_id, "artworkOutcome": "Found" }),
                            );
                            gate.mark_catalog_dirty();
                        }
                        ArtworkProcessOutcome::RetryLater(_) | ArtworkProcessOutcome::Absent => {
                            gate.push_event(
                                "enrichment.updated",
                                json!({ "releaseId": entity_id, "artworkOutcome": format!("{outcome:?}") }),
                            );
                        }
                        _ => {}
                    }
                    continue;
                }
            }

            let wait_dur = if !gate.enabled.load(Ordering::Acquire)
                || gate.user_paused.load(Ordering::Acquire)
                || gate.transport_active.load(Ordering::Acquire)
                || (gate.production_enrichment_gate.load(Ordering::Acquire) && !gate.is_transport_state_confirmed())
            {
                Duration::from_secs(5)
            } else {
                let rem = gate.cooldown_remaining_ms().max(gate.enrichment_cooldown_remaining_ms());
                Duration::from_millis(rem.clamp(50, 5000))
            };
            if let Ok(guard) = gate.wake_lock.lock() {
                let _ = gate.wake_cond.wait_timeout(guard, wait_dur);
            }
            continue;
        }

        if !gate.is_idle_now() { continue; }
        if gate.drain_abandoned_jobs(&conn).is_err() { continue; }
        if !gate.is_idle_now() { continue; }
        // Sync config & seed new/changed releases
        if let Ok((enabled, user_paused, min_local_px)) = get_enrichment_config(&conn) {
            gate.sync_config(enabled, user_paused);
            if !gate.is_idle_now() {
                continue;
            }
            let seed_started = Instant::now();
            let data_version = conn.pragma_query_value(None, "data_version", |r|r.get::<_,i64>(0)).unwrap_or(-1);
            let should_seed = last_seed.is_none_or(|(version, wake, at)| wake != wake_sequence || (version != data_version && at.elapsed() >= Duration::from_secs(15)) || at.elapsed() >= Duration::from_secs(60));
            let seeded = if should_seed { match seed_pending_albums_and_artwork(&conn) {
                Ok(counts) => {
                    last_seed=Some((data_version,wake_sequence,Instant::now()));
                    if gate.seed_error.lock().unwrap().take().is_some() {
                        gate.push_event("enrichment.updated", json!({ "queueRecovered": true }));
                    }
                    counts
                }
                Err(error) => {
                    let message = error.to_string();
                    let mut last_seed_error = gate.seed_error.lock().unwrap();
                    if last_seed_error.as_ref() != Some(&message) {
                        let sqlite_code = match &error {
                            rusqlite::Error::SqliteFailure(code, _) => Some(code.extended_code),
                            _ => None,
                        };
                        eprintln!(
                            "Auto-Enrichment could not queue catalogue albums: {message} (sqlite_extended_code={sqlite_code:?}, elapsed_ms={})",
                            seed_started.elapsed().as_millis()
                        );
                        *last_seed_error = Some(message);
                        gate.push_event("enrichment.updated", json!({ "queueFailed": true }));
                    }
                    drop(last_seed_error);
                    if let Ok(guard) = gate.wake_lock.lock() {
                        let _ = gate.wake_cond.wait_timeout(guard, Duration::from_secs(5));
                    }
                    continue;
                }
            } } else { (0,0) };
            if gate.is_idle_now() && (!folder_evidence_seeded || seeded.0 > 0) {
                if let Ok(queued) = enqueue_folder_evidence_candidates(&mut conn) {
                    folder_evidence_seeded = true;
                    if queued > 0 {
                        gate.push_event(
                            "enrichment.updated",
                            json!({ "queuedFolderEvidence": queued }),
                        );
                    }
                }
            }
            if seeded.0 > 0 || seeded.1 > 0 {
            }

            let mut did_work = false;

            // Step A: Local-only artwork pass & priority-0 user cover overrides
            if let Some((art_kind, entity_id, prio, enq_at, attempts)) =
                next_artwork_item(&conn, true)
            {
                did_work = true;
                if art_kind == "album" {
                    let is_idle_closure = || gate.is_idle_now();
                    let outcome = rt.block_on(process_album_artwork_item(
                        &mut conn, &gate.gates,
                        &store,
                        external_artwork.as_ref(),
                        &entity_id,
                        enq_at,
                        attempts,
                        min_local_px,
                        false,
                        &is_idle_closure,
                        gate.cancel_notify(),
                    ));
                    if matches!(
                        outcome,
                        ArtworkProcessOutcome::Found | ArtworkProcessOutcome::FoundStale
                    ) {
                        pending_catalog_flush += 1;
                        last_change_at = Some(Instant::now());
                        gate.push_event(
                            "enrichment.updated",
                            json!({ "releaseId": entity_id, "artworkOutcome": format!("{outcome:?}") }),
                        );
                        if prio == 0 && outcome == ArtworkProcessOutcome::Found {
                            flush_coalesced_if_needed(
                                true,
                                &mut pending_catalog_flush,
                                &mut last_change_at,
                            );
                        }
                    } else if prio == 0
                        && matches!(
                            outcome,
                            ArtworkProcessOutcome::RetryLater(_) | ArtworkProcessOutcome::Absent
                        )
                    {
                        gate.push_event(
                            "enrichment.updated",
                            json!({ "releaseId": entity_id, "artworkOutcome": format!("{outcome:?}") }),
                        );
                    }
                    if outcome == ArtworkProcessOutcome::FoundStale && gate.is_idle_now() {
                        // Bump priority slightly above 10 so external pass upgrades it
                        let _ = conn.execute(
                            "UPDATE artwork_queue SET priority = 20, next_retry_at = ?2 WHERE entity_kind='album' AND entity_id=?1",
                            params![entity_id, epoch_secs()],
                        );
                    }
                }
            }

            if !gate.is_idle_now() {
                continue;
            }

            // Step A2: Incremental 100-track cursor migration & track-artist requeue
            if gate.is_idle_now() {
                match run_incremental_track_artist_requeue_step_with_stats(&mut conn, 100) {
                    Ok((more_remain, requeued, cleaned)) => {
                        if more_remain || requeued > 0 || cleaned > 0 {
                            did_work = true;
                        }
                        if requeued > 0 || cleaned > 0 {
                            pending_catalog_flush += 1;
                            last_change_at = Some(Instant::now());
                            gate.push_event(
                                "enrichment.updated",
                                json!({
                                    "migration": "track_artist_enrichment_v1",
                                    "requeuedTracks": requeued,
                                    "cleanedInferredOverlays": cleaned,
                                }),
                            );
                        }
                    }
                    Err(error) => {
                        crate::diag_log!(
                            crate::diagnostics::DiagCategory::Enrichment,
                            0,
                            0,
                            0,
                            "track_artist_migration_error",
                            "error={error}"
                        );
                    }
                }
            }

            if !gate.is_idle_now() {
                continue;
            }

            // Historical transient recovery runs in bounded idle batches only.
            if recovery_complete && recovery_check_at.elapsed() >= Duration::from_secs(86400) {
                recovery_complete = false;
            }
            if !recovery_complete && gate.is_idle_now() {
                if let Ok(preview) = super::schema::recover_historical_transients(&mut conn, 100, epoch_secs(), true) {
                    if !preview.is_empty() { gate.push_event("enrichment.updated",json!({"historicalRecoveryPreview":preview})); }
                }
                if !gate.is_idle_now() { continue; }
                if let Ok(counts) = super::schema::recover_historical_transients(&mut conn, 100, epoch_secs(), false) {
                    recovery_complete = counts.is_empty();
                    if recovery_complete { recovery_check_at = Instant::now(); }
                    if !recovery_complete { did_work = true; gate.push_event("enrichment.updated", json!({"historicalRecovery": counts})); }
                }
            }
            if !gate.is_idle_now() { continue; }
            if !providers.is_empty() && batch_check.is_none_or(|last|last.elapsed()>=Duration::from_secs(30)) {
                batch_check=Some(Instant::now());
                let model=data_dir.as_deref().and_then(super::grounded::config).map(|c|c.model).unwrap_or_default();
                match super::lifecycle::advance(&mut conn,epoch_secs(),&model,||gate.is_idle_now()){
                    Ok(n)=>did_work |= n>0,
                    Err(e)=>eprintln!("Enrichment channel migration deferred: {e}"),
                }
                if !gate.is_idle_now(){continue}
                if let Some(dir)=data_dir.as_deref() {
                    if rt.block_on(super::grounded::batch::tick(&conn,&gate,dir)).is_err(){
                        eprintln!("Cadence: Gemini batch queue unavailable");
                    }
                    if !gate.is_idle_now(){continue}
                }
            }
            // Age alone cannot reopen a completed investigation.
            if gate.continuous_idle_ms() >= super::schedule::DEEP_IDLE_MS && miss_check_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(3600)) && gate.is_idle_now() {
                if let Ok(retired)=super::schedule::reap_orphan_provider_jobs(&mut conn,epoch_secs()) {
                    if retired==0 {miss_check_at=Some(Instant::now())} else {did_work=true;}
                }
            }
            if !gate.is_idle_now() { continue; }
            // Provider recovery is independent of legacy per-entity deadlines.
            // Only the existing idle worker may wake a bounded investigation;
            // actual HTTP admission still uses the live shared provider gate.
            for state in gate.gates.snapshot() {
                if !gate.is_idle_now() { break; }
                let configured = match state.provider.as_str() {
                    "gemini" => data_dir.is_some(),
                    "acoustid" => acoustid_client.is_some(),
                    name => providers.iter().any(|p|p.name()==name),
                };
                if state.circuit == "open" || !configured { continue; }
                let now=epoch_secs();
                for _ in 0..8 {
                    if !matches!(super::schedule::wake_provider_recovery(
                        &mut conn,&state.provider,now,true,||gate.is_idle_now(),
                    ),Ok(true)) {break;}
                    did_work=true;
                }
            }
            if !gate.is_idle_now() { continue; }
            // Step B: Text Metadata Enrichment (1 album per step)
            if !providers.is_empty() {
                if let Some(release_id) = next_pending_album(&conn, super::schedule::reserved_backlog_slot(quick_slots)) {
                    quick_slots=quick_slots.wrapping_add(1);
                    did_work = true;
                    gate.gates.set_pass(true, false);
                    let changed = rt.block_on(process_text_enrichment_album(
                        &mut conn,
                        &release_id,
                        &providers,
                        &gate,
                        None,
                    ));
                    gate.gates.set_pass(false, false);
                    gate.set_current_album(None);
                    if gate.is_idle_now() && gate.gates.flush_journal().is_err() { continue; }
                    if changed {
                        pending_catalog_flush += 1;
                        last_change_at = Some(Instant::now());
                    }
                }
            }

            if !gate.is_idle_now() {
                continue;
            }

            if gate.drain_abandoned_jobs(&conn).is_err() { continue; }
            if !gate.is_idle_now() { continue; }
            // Reserve a deep slot after quick work so backlog cannot starve.
            let deep_eligible = gate.continuous_idle_ms() >= super::schedule::DEEP_IDLE_MS;
            if deep_eligible && !album_handoff_repaired && gate.is_idle_now() {
                if let Ok(complete)=super::schedule::repair_album_handoff_idle(&mut conn,epoch_secs(),||gate.is_idle_now()) {
                    album_handoff_repaired=complete;
                    did_work |= !complete;
                }
            }
            if !providers.is_empty() && gate.is_idle_now() {
                if let Ok(Some(job)) = super::schedule::claim_deep_album(&mut conn, epoch_secs()) {
                    did_work = true;
                    gate.start_deep_pass(!super::schedule::reserved_backlog_slot(deep_slots));
                    deep_slots=deep_slots.wrapping_add(1);
                    let changed = rt.block_on(process_text_enrichment_album_inner(&mut conn, &job.release_id, &providers, &gate, data_dir.as_deref(), Some(&job)));
                    gate.gates.set_pass(false, false);
                    gate.set_current_album(None);
                    if gate.is_idle_now() {
                        if super::schedule::finish_deep_album(&conn, &job, epoch_secs(), false).is_err() { *gate.abandoned_deep.lock().unwrap()=Some(job); }
                        let _ = gate.gates.flush_journal();
                    } else { *gate.abandoned_deep.lock().unwrap()=Some(job); }
                    if changed { pending_catalog_flush += 1; last_change_at=Some(Instant::now()); }
                }
            }
            if !gate.is_idle_now() { continue; }
            if catalogue_at_loop != gate.catalogue_revision.load(Ordering::Acquire) { continue; }
            if gate.drain_abandoned_jobs(&conn).is_err() { continue; }
            if !gate.is_idle_now() { continue; }
            if !track_retry_repaired && gate.is_idle_now() && (!providers.is_empty() || acoustid_client.is_some()) {
                if let Ok(complete)=super::schedule::repair_track_retry_batch(&mut conn,epoch_secs()) {
                    track_retry_repaired=complete;
                    did_work |= !complete;
                }
            }
            if !wikimedia_priority_repaired && gate.is_idle_now()
                && providers.iter().any(|p| p.supports_soundtrack_credits()) {
                if let Ok(complete) = super::schedule::wake_wikimedia_track_batch(&mut conn, epoch_secs(), || gate.is_idle_now()) {
                    wikimedia_priority_repaired = complete;
                    did_work |= !complete;
                }
            }
            if !gate.is_idle_now() { continue; }
            // Step B2: Individual Track-Artist Resolution (1 track per idle tick)
            if !providers.is_empty() || acoustid_client.is_some() {
                if let Some((track_id, release_id)) = next_pending_track(&conn) {
                    did_work = true;
                    gate.start_deep_pass(!super::schedule::reserved_backlog_slot(deep_slots));
                    deep_slots=deep_slots.wrapping_add(1);
                    let strict_holdout = get_strict_track_auto_apply(&conn);
                    let changed = rt.block_on(process_track_artist_resolution_with_acoustid(
                        &mut conn,
                        &track_id,
                        &release_id,
                        &providers,
                        acoustid_client.as_ref(),
                        &gate,
                        strict_holdout,
                        data_dir.as_deref(),
                    ));
                    gate.gates.set_pass(false, false);
                    if changed {
                        pending_catalog_flush += 1;
                        last_change_at = Some(Instant::now());
                    }
                }
            }

            if !gate.is_idle_now() {
                continue;
            }

            if did_work && gate.gates.flush_journal().is_err() { continue; }
            if !gate.is_idle_now() { continue; }
            if catalogue_at_loop != gate.catalogue_revision.load(Ordering::Acquire) { continue; }
            // Step C: External Artwork pass (albums needing art/upgrade, then artist portraits)
            if deep_eligible && external_artwork.is_some() {
                gate.start_deep_pass(!super::schedule::reserved_backlog_slot(deep_slots));
                    deep_slots=deep_slots.wrapping_add(1);
                if let Some((art_kind, entity_id, _prio, enq_at, attempts)) =
                    next_artwork_item(&conn, false)
                {
                    if !gate.is_idle_now() {continue;}
                    let Ok(Some(lease))=super::schedule::claim_artwork(&conn,&art_kind,&entity_id,epoch_secs()) else {continue;};
                    did_work = true;
                    let is_idle_closure = || gate.is_idle_now();
                    let outcome = if art_kind == "album" {
                        rt.block_on(process_album_artwork_item(
                            &mut conn, &gate.gates,
                            &store,
                            external_artwork.as_ref(),
                            &entity_id,
                            enq_at,
                            attempts,
                            min_local_px,
                            true,
                            &is_idle_closure,
                            gate.cancel_notify(),
                        ))
                    } else {
                        rt.block_on(process_artist_artwork_item(
                            &mut conn,
                            &store,
                            external_artwork.as_ref(),
                            &entity_id,
                            enq_at,
                            attempts,
                            &is_idle_closure,
                            gate.cancel_notify(),
                        ))
                    };
                    if !gate.is_idle_now() || super::schedule::release_artwork(&conn,&lease).is_err() {*gate.abandoned_artwork.lock().unwrap()=Some(lease);}
                    if matches!(
                        outcome,
                        ArtworkProcessOutcome::Found | ArtworkProcessOutcome::FoundStale
                    ) {
                        if art_kind == "album" {
                            pending_catalog_flush += 1;
                            last_change_at = Some(Instant::now());
                            gate.push_event(
                                "enrichment.updated",
                                json!({ "releaseId": entity_id, "artworkOutcome": format!("{outcome:?}") }),
                            );
                        } else {
                            gate.push_event(
                                "enrichment.updated",
                                json!({ "artistId": entity_id, "artworkOutcome": format!("{outcome:?}") }),
                            );
                        }
                    }
                    if matches!(outcome, ArtworkProcessOutcome::RetryLater(_) | ArtworkProcessOutcome::Absent) {
                        crate::diag_log!(
                            crate::diagnostics::DiagCategory::Enrichment,
                            0,
                            0,
                            0,
                            "artwork_external_outcome",
                            "kind={} id={} outcome={:?}",
                            art_kind,
                            entity_id,
                            outcome
                        );
                    }
                }
            }

            gate.gates.set_pass(false, false);
            if did_work && gate.is_idle_now() { let _ = gate.gates.flush_journal(); }
            flush_coalesced_if_needed(
                !did_work,
                &mut pending_catalog_flush,
                &mut last_change_at,
            );

            if !did_work {
                let delay = next_worker_wait(&conn, gate.continuous_idle_ms(), epoch_secs());
                if let Ok(guard) = gate.wake_lock.lock() {
                    if gate.wake_sequence.load(Ordering::Acquire) == wake_sequence {
                        let _ = gate.wake_cond.wait_timeout(guard, delay);
                    }
                }
            }
        } else {
            thread::sleep(Duration::from_secs(2));
        }
    }
}

fn next_worker_wait(conn: &Connection, idle_ms: u64, now: i64) -> Duration {
    // Legacy mutation paths may not wake the worker, so retain a bounded safety wake.
    let mut delay = 60_000u64;
    for threshold in [super::schedule::DEEP_IDLE_MS, super::schedule::EXPENSIVE_IDLE_MS] {
        if threshold > idle_ms { delay=delay.min(threshold-idle_ms); }
    }
    let due: Option<i64> = conn.query_row("SELECT MIN(due) FROM (SELECT next_retry_at AS due FROM enrichment_album_state WHERE (status IN ('pending','needs_review','auto_applied')) AND next_retry_at>?1 UNION ALL SELECT next_retry_at FROM enrichment_track_state WHERE status IN ('pending','needs_review') AND next_retry_at>?1 UNION ALL SELECT next_attempt_at FROM enrichment_jobs WHERE status='pending' AND next_attempt_at>?1 UNION ALL SELECT lease_expiry FROM enrichment_jobs WHERE status='leased' AND lease_expiry>?1 UNION ALL SELECT next_retry_at FROM artwork_queue WHERE next_retry_at>?1 UNION ALL SELECT lease_expiry FROM artwork_queue WHERE lease_expiry>?1 UNION ALL SELECT p.deadline FROM enrichment_provider_state p WHERE p.deadline>?1 AND EXISTS(SELECT 1 FROM enrichment_jobs j WHERE j.provider=p.provider AND j.status='pending' AND j.last_error IN ('rate_limited','circuit_open')))",[now],|r|r.get(0)).unwrap_or(None);
    if let Some(due)=due { delay=delay.min((due.saturating_sub(now) as u64).saturating_mul(1000)); }
    Duration::from_millis(delay.max(50))
}

pub(crate) fn next_user_override_artwork_item(
    conn: &Connection,
) -> Option<(String, String, i64, i64, i64)> {
    let now = epoch_secs();
    conn.query_row(
        "SELECT entity_kind, entity_id, priority, enqueued_at, attempts
         FROM artwork_queue
         WHERE entity_kind = 'album'
           AND override_url IS NOT NULL
           AND TRIM(override_url) != ''
           AND next_retry_at <= ?1
         ORDER BY priority ASC, enqueued_at ASC
         LIMIT 1",
        params![now],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )
    .optional()
    .ok()
    .flatten()
}

fn next_artwork_item(conn: &Connection, local_only_priority: bool) -> Option<(String, String, i64, i64, i64)> {
    let now = epoch_secs();
    let max_prio = if local_only_priority { 15 } else { 100 };
    conn.query_row(
        "SELECT entity_kind, entity_id, priority, enqueued_at, attempts
         FROM artwork_queue
         WHERE next_retry_at <= ?1 AND priority <= ?2 AND lease_expiry <= ?1
         ORDER BY priority ASC, enqueued_at ASC
         LIMIT 1",
        params![now, max_prio],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )
    .optional()
    .ok()
    .flatten()
}

pub(crate) fn next_pending_album(conn: &Connection, backlog_slot: bool) -> Option<String> {
    let now = epoch_secs();
    conn.query_row(
        "SELECT e.release_id
         FROM enrichment_album_state e
         JOIN releases r ON r.id = e.release_id
         WHERE (e.status = 'pending' OR (
                 e.status='needs_review' AND e.next_retry_at > 0
                 AND EXISTS(SELECT 1 FROM enrichment_jobs j WHERE j.release_id=e.release_id AND j.pass='quick'
                     AND j.strategy='provider_album_lookup' AND j.status='pending'
                     AND substr(j.evidence_signature,1,length(e.raw_signature)+1)=e.raw_signature||':')
               ))
           AND NOT EXISTS(SELECT 1 FROM enrichment_jobs j JOIN enrichment_jobs d ON d.release_id=j.release_id AND d.pass='deep' AND d.strategy='provider_album_lookup' AND substr(d.evidence_signature,1,length(j.evidence_signature)+1)=j.evidence_signature||':'
                     WHERE j.release_id=e.release_id AND j.pass='deep' AND j.strategy='album_lookup' AND j.status IN ('pending','leased') AND j.evidence_signature=e.raw_signature)
           AND e.next_retry_at <= ?1
           AND EXISTS(SELECT 1 FROM tracks t WHERE t.release_id = e.release_id AND t.is_online != 0)
         ORDER BY
           CASE WHEN ?2 THEN e.updated_at END ASC,
           CASE WHEN NOT ?2 THEN e.attempt_count>0 END ASC,
           CASE WHEN NOT ?2 THEN e.updated_at END ASC,
           e.release_id ASC
         LIMIT 1",
        params![now,backlog_slot],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub(crate) fn next_pending_track(conn: &Connection) -> Option<(String, String)> {
    let now = epoch_secs();
    conn.query_row(
        "SELECT ets.track_id, ets.release_id
         FROM enrichment_track_state ets
         JOIN tracks t ON t.id = ets.track_id
         WHERE (ets.status = 'pending' OR (ets.status='needs_review' AND ets.next_retry_at>0))
           AND ets.next_retry_at <= ?1
           AND t.is_online != 0
           AND NOT EXISTS(SELECT 1 FROM enrichment_album_state a WHERE a.release_id=ets.release_id AND a.status IN ('pending','user_locked'))
           AND NOT EXISTS(SELECT 1 FROM enrichment_jobs d WHERE d.release_id=ets.release_id AND d.strategy='album_lookup' AND d.status IN ('pending','leased'))
           AND NOT EXISTS(SELECT 1 FROM enrichment_batches b WHERE b.release_id=ets.release_id AND b.state IN ('queued','sending','running','ready'))
         ORDER BY
           CASE WHEN CAST(strftime('%s',ets.updated_at) AS INTEGER)<=?1-3600 THEN 0 ELSE 1 END,
           ets.updated_at ASC,
           CASE WHEN NULLIF(TRIM(t.musicbrainz_recording_id), '') IS NOT NULL THEN 0 ELSE 1 END ASC,
           ets.track_id ASC
         LIMIT 1",
        params![now],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .ok()
    .flatten()
}

fn has_explicit_rip_noise(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    lower.contains("cd rip")
        || lower.contains("cd-rip")
        || lower.contains("cdrip")
        || lower.contains("[pggb")
        || lower.contains("(pggb")
}

fn extract_missing_featured_artists(track_title: &str, current_artist: &str) -> Option<String> {
    let lower = track_title.to_ascii_lowercase();
    let (marker_pos, marker_len) = ["featuring ", "feat. ", "feat ", "ft. ", "ft "]
        .iter()
        .filter_map(|m| {
            lower.find(m).and_then(|pos| {
                let prev_ok = pos == 0
                    || !track_title[..pos]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric());
                prev_ok.then_some((pos, m.len()))
            })
        })
        .min_by_key(|&(pos, _)| pos)?;
    let tail = &track_title[marker_pos + marker_len..];
    let end = tail.find([')', ']', '(' , '[']).unwrap_or(tail.len());
    let raw_list = tail[..end].trim();
    if raw_list.is_empty() {
        return None;
    }
    let norm_current = normalize_alnum_string(current_artist);
    let mut missing = Vec::new();
    for part in raw_list.split([',', ';', '&']) {
        for sub in part.split(" and ") {
            let candidate = sub.trim().trim_matches(|c: char| matches!(c, '.' | '-' | ' '));
            let norm_cand = normalize_alnum_string(candidate);
            if !norm_cand.is_empty() && !norm_current.contains(&norm_cand) {
                missing.push(candidate.to_string());
            }
        }
    }
    if missing.is_empty() {
        return None;
    }
    let base = if is_missing_track_artist(current_artist) {
        String::new()
    } else {
        current_artist.trim().to_string()
    };
    if base.is_empty() {
        Some(missing.join(", "))
    } else {
        Some(format!("{base}, {}", missing.join(", ")))
    }
}

fn backfill_missing_fields_from_siblings(
    local: &LocalAlbum,
    eval: &mut super::matcher::MatchEvaluation,
    all_candidates: &[CandidateAlbum],
) {
    let Some(ref mut prop) = eval.proposal else {
        return;
    };
    if prop.genre.is_some() && prop.year.is_some() && prop.composer.is_some() {
        return;
    }
    let target_album = prop.album.as_deref().unwrap_or(&local.title);
    let allow_auto = eval.outcome == MatchOutcome::AutoApply
        || !prop.auto_apply_release_fields.is_empty();

    for cand in all_candidates {
        if cand.provider == prop.provider || cand.tracks.is_empty() {
            continue;
        }
        if phonetic_text_dist(target_album, &cand.album) > 0.12 {
            continue;
        }
        let mut corroborated_tracks = 0usize;
        for lt in &local.tracks {
            if is_placeholder_value(&lt.title) || lt.duration_secs <= 0.0 {
                continue;
            }
            if cand.tracks.iter().any(|ct| {
                phonetic_text_dist(&lt.title, &ct.title) <= 0.12
                    && ct.duration_secs
                        .is_some_and(|cd| cd > 0.0 && (lt.duration_secs - cd).abs() <= 5.0)
            }) {
                corroborated_tracks += 1;
            }
        }
        if corroborated_tracks < 2 {
            continue;
        }
        if prop.genre.is_none() {
            if let Some(g) = cand.genre.as_ref().filter(|s| !s.trim().is_empty()) {
                prop.genre = Some(g.clone());
                if allow_auto
                    && !local.has_genre
                    && !local.locked_release_fields.contains("genre")
                    && !local.album_locked
                    && !prop.auto_apply_release_fields.iter().any(|f| f == "genre")
                {
                    prop.auto_apply_release_fields.push("genre".to_string());
                }
            }
        }
        if prop.year.is_none() {
            if let Some(y) = cand.year.or(cand.original_year) {
                prop.year = Some(y);
                if allow_auto
                    && local.year.unwrap_or(0) < 1889
                    && !local.locked_release_fields.contains("year")
                    && !local.album_locked
                    && !prop.auto_apply_release_fields.iter().any(|f| f == "year")
                {
                    prop.auto_apply_release_fields.push("year".to_string());
                }
            }
        }
        if prop.composer.is_none() {
            if let Some(c) = cand.composer.as_ref().filter(|s| !s.trim().is_empty()) {
                prop.composer = Some(c.clone());
                if allow_auto
                    && !local.has_composer
                    && !local.locked_release_fields.contains("composer")
                    && !local.album_locked
                    && !prop.auto_apply_release_fields.iter().any(|f| f == "composer")
                {
                    prop.auto_apply_release_fields.push("composer".to_string());
                }
            }
        }
        if prop.genre.is_some() && prop.year.is_some() && prop.composer.is_some() {
            break;
        }
    }
}

pub fn load_local_album_for_matching(
    conn: &Connection,
    release_id: &str,
) -> rusqlite::Result<Option<LocalAlbum>> {
    let rel: Option<(String, String, Option<i64>, Option<i64>, Option<String>, Option<String>)> =
        conn.query_row(
            "SELECT title, artist_credit, release_year, is_compilation, genre_tags, composer_name
             FROM releases WHERE id = ?1",
            params![release_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let Some((title, artist, year, is_comp, genre_tags, composer_name)) = rel else {
        return Ok(None);
    };

    let has_genre = genre_tags
        .as_deref()
        .map(str::trim)
        .is_some_and(|g| {
            !g.is_empty()
                && g != "[]"
                && !is_placeholder_value(g)
                && !g.eq_ignore_ascii_case("unclassified")
                && !g.eq_ignore_ascii_case("library import")
        });
    let has_composer = composer_name
        .as_deref()
        .is_some_and(|c| !is_placeholder_value(c));

    let album_locked = is_entity_or_field_user_locked(conn, "release", release_id, "*")?;
    let mut locked_release_fields = HashSet::new();
    for f in ["album", "album_artist", "year", "composer", "genre"] {
        if is_entity_or_field_user_locked(conn, "release", release_id, f)? {
            locked_release_fields.insert(f.to_string());
        }
    }

    let mut tracks = Vec::new();
    let mut placeholder_title_track_ids = HashSet::new();
    let mut max_disc = 1u32;
    let mut languages = HashSet::new();
    let mut stmt = conn.prepare(
        "SELECT id, title, artist_credit, album_artist, track_number, disc_number,
                duration_secs, release_year, musicbrainz_recording_id, original_album,
                is_compilation, file_name, folder_path
         FROM tracks
         WHERE release_id = ?1 AND is_online != 0
         ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC, title ASC, id ASC",
    )?;
    for row in stmt.query_map(params![release_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<i64>>(4)?.map(|v| v.max(0) as u32),
            r.get::<_, Option<i64>>(5)?.map(|v| v.max(0) as u32),
            r.get::<_, f64>(6)?,
            r.get::<_, Option<i64>>(7)?.map(|v| v as i32),
            r.get::<_, Option<String>>(8)?,
            r.get::<_, Option<String>>(9)?,
            r.get::<_, Option<i64>>(10)?.unwrap_or(0) != 0,
            r.get::<_, String>(11)?,
            r.get::<_, Option<String>>(12)?,
        ))
    })? {
        let (
            track_id,
            mut t_title,
            t_artist,
            t_album_artist,
            track_number,
            disc_number,
            duration_secs,
            release_year,
            mb_recording_id,
            original_album,
            is_track_comp,
            file_name, path,
        ) = row?;
        languages.extend(super::matcher::extract_language_tokens_from_text(path.as_deref().unwrap_or_default()));
        if is_placeholder_value(&t_title) {
            placeholder_title_track_ids.insert(track_id.clone());
            let fn_ev = parse_filename_evidence(&file_name);
            if !is_placeholder_value(&fn_ev.clean_title) {
                t_title = fn_ev.clean_title;
            }
        }
        if let Some(d) = disc_number {
            max_disc = max_disc.max(d);
        }
        let mut locked_fields = HashSet::new();
        for f in ["track_title", "track_artist", "year", "original_album", "original_year"] {
            if is_entity_or_field_user_locked(conn, "track", &track_id, f)? {
                locked_fields.insert(f.to_string());
            }
        }
        tracks.push(LocalTrack {
            track_id,
            title: t_title,
            artist: t_artist,
            album_artist: t_album_artist,
            track_number,
            disc_number,
            duration_secs,
            release_year,
            mb_recording_id,
            original_album,
            is_compilation: is_track_comp,
            locked_fields,
        });
    }

    if tracks.is_empty() {
        return Ok(None);
    }

    let raw_effective_artist = if is_placeholder_value(&artist) {
        tracks
            .iter()
            .find_map(|t| t.album_artist.as_deref().filter(|a| !is_placeholder_value(a)))
            .unwrap_or(&artist)
            .to_string()
    } else {
        artist
    };
    let effective_artist = if !is_placeholder_value(&raw_effective_artist)
        && !is_defective_copied_artist(&raw_effective_artist, &title, None)
    {
        build_catalogue_folder_vocabulary(conn)
            .ok()
            .and_then(|vocab| vocab.match_artist(&raw_effective_artist))
            .unwrap_or(raw_effective_artist)
    } else {
        raw_effective_artist
    };

    Ok(Some(LocalAlbum {
        release_id: release_id.to_string(),
        title,
        artist: effective_artist,
        year: year.map(|y| y as i32),
        is_compilation: is_comp.unwrap_or(0) != 0 || tracks.iter().any(|t| t.is_compilation),
        discs_total: max_disc,
        locked_release_fields,
        album_locked,
        tracks,
        placeholder_title_track_ids,
        language_hint: (languages.len()==1).then(|| languages.into_iter().next().unwrap().to_owned()),
        has_genre,
        has_composer,
        ..Default::default()
    }))
}

pub fn load_local_album_from_folder_evidence(
    conn: &Connection,
    release_id: &str,
    watched_roots: &[String],
    vocab: &CatalogueFolderVocabulary,
) -> rusqlite::Result<Option<(LocalAlbum, ParsedFolderEvidence)>> {
    let folder_path: Option<String> = conn
        .query_row(
            "SELECT folder_path FROM releases WHERE id = ?1",
            params![release_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(folder_path) = folder_path else {
        return Ok(None);
    };

    let album_locked = is_entity_or_field_user_locked(conn, "release", release_id, "*")?;
    let mut locked_release_fields = HashSet::new();
    for f in ["album", "album_artist", "year", "composer", "genre"] {
        if is_entity_or_field_user_locked(conn, "release", release_id, f)? {
            locked_release_fields.insert(f.to_string());
        }
    }

    let folder_ev = parse_folder_path_evidence(&folder_path, watched_roots, vocab);

    let mut tracks = Vec::new();
    let mut max_disc = folder_ev.disc_number.unwrap_or(1);
    let mut stmt = conn.prepare(
        "SELECT id, file_name, folder_path, duration_secs, musicbrainz_recording_id
         FROM tracks
         WHERE release_id = ?1 AND is_online != 0
         ORDER BY file_name ASC, id ASC",
    )?;
    for row in stmt.query_map(params![release_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, f64>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    })? {
        let (track_id, file_name, track_folder_path, duration_secs, mb_recording_id) = row?;
        let fn_ev = parse_filename_evidence(&file_name);
        let track_disc = fn_ev
            .disc_number
            .or_else(|| parse_folder_path_evidence(&track_folder_path, watched_roots, vocab).disc_number)
            .or(folder_ev.disc_number);
        if let Some(d) = track_disc {
            max_disc = max_disc.max(d);
        }
        let mut locked_fields = HashSet::new();
        for f in ["track_title", "track_artist", "year"] {
            if is_entity_or_field_user_locked(conn, "track", &track_id, f)? {
                locked_fields.insert(f.to_string());
            }
        }
        tracks.push(LocalTrack {
            track_id,
            title: fn_ev.clean_title,
            artist: fn_ev.artist_hint.unwrap_or_default(),
            album_artist: folder_ev.album_artist.clone(),
            track_number: fn_ev.track_number,
            disc_number: track_disc,
            duration_secs,
            release_year: folder_ev.year_hint,
            mb_recording_id,
            original_album: None,
            is_compilation: folder_ev.is_compilation_hint,
            locked_fields,
        });
    }

    if tracks.is_empty() {
        return Ok(None);
    }

    let effective_artist = if folder_ev.is_compilation_hint {
        "Various Artists".to_string()
    } else {
        folder_ev.album_artist.clone().unwrap_or_default()
    };

    let local = LocalAlbum {
        release_id: release_id.to_string(),
        title: folder_ev.album_title.clone(),
        artist: effective_artist,
        year: folder_ev.year_hint,
        is_compilation: folder_ev.is_compilation_hint,
        discs_total: max_disc,
        locked_release_fields,
        album_locked,
        tracks,
        language_hint: folder_ev.language.clone(),
        raw_artist_alias: folder_ev.raw_artist_folder.clone(),
        folder_evidence_mode: true,
        ..Default::default()
    };

    Ok(Some((local, folder_ev)))
}

// Keep verified paid evidence through automatic passes for this exact
// revision. User edits and explicit rejections remain independent.
fn recovered_field(db:&Connection, entity:&str, field:&str, revision:&(String,i64))->bool {
    db.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_recovery_history h
        JOIN enrichment_batches b ON b.id=h.batch_id
        JOIN metadata_overlays m ON m.entity_id=h.entity_id AND m.field_name=h.field
        WHERE h.entity_id=?1 AND h.field=?2 AND b.raw=?3 AND b.revision=?4
        AND m.origin='auto' AND m.value_text=h.value)",
        params![entity,field,revision.0,revision.1], |row|row.get(0)).unwrap_or(false)
}

pub(super) fn enrichment_evidence_revision(conn: &Connection, release_id: &str) -> rusqlite::Result<(String,i64)> {
    let sig = compute_release_raw_signature(conn,release_id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let revision = conn.query_row("SELECT COALESCE(MAX(id),0) FROM metadata_user_actions WHERE (entity_type='release' AND entity_id=?1) OR (entity_type='track' AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1))",[release_id],|r|r.get(0))?;
    Ok((sig,revision))
}

pub async fn process_text_enrichment_album(
    conn: &mut Connection,
    release_id: &str,
    providers: &[Arc<dyn MetadataProvider>],
    gate: &EnrichmentIdleGate,
    gemini_data_dir: Option<&std::path::Path>,
) -> bool {
    process_text_enrichment_album_inner(conn,release_id,providers,gate,gemini_data_dir,None).await
}

pub(super) async fn process_text_enrichment_album_inner(
    conn: &mut Connection,
    release_id: &str,
    providers: &[Arc<dyn MetadataProvider>],
    gate: &EnrichmentIdleGate,
    gemini_data_dir: Option<&std::path::Path>,
    deep_job: Option<&super::schedule::DeepAlbumJob>,
) -> bool {
    if !gate.is_idle_now() {
        return false;
    }

    let route: String = conn
        .query_row(
            "SELECT COALESCE(enrichment_route, 'standard') FROM enrichment_album_state WHERE release_id = ?1",
            params![release_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None)
        .unwrap_or_else(|| "standard".into());

    let (mut local, folder_evidence_json) = if route == "folder_evidence" {
        let watched_roots = list_watched_root_paths(conn).unwrap_or_default();
        let vocab = build_catalogue_folder_vocabulary(conn).unwrap_or_default();
        match load_local_album_from_folder_evidence(conn, release_id, &watched_roots, &vocab) {
            Ok(Some((loc, fe))) => (loc, serde_json::to_string(&fe).ok()),
            _ => {
                let _ = conn.execute(
                    "DELETE FROM enrichment_album_state WHERE release_id = ?1",
                    params![release_id],
                );
                return false;
            }
        }
    } else {
        match load_local_album_for_matching(conn, release_id) {
            Ok(Some(loc)) => (loc, None),
            _ => {
                let _ = conn.execute(
                    "DELETE FROM enrichment_album_state WHERE release_id = ?1",
                    params![release_id],
                );
                return false;
            }
        }
    };

    if local.album_locked {
        let _ = conn.execute(
            "UPDATE enrichment_album_state SET status='user_locked', updated_at=CURRENT_TIMESTAMP WHERE release_id=?1",
            params![release_id],
        );
        return false;
    }

    gate.set_current_album(Some((release_id.to_string(), local.title.clone())));
    let enrich_t0 = crate::diagnostics::is_active().then(Instant::now);

    let Ok(source_revision) = enrichment_evidence_revision(conn, release_id) else { return false; };
    let scheduled_pass = if gate.gates.is_quick_pass() { Some("quick") } else if gate.gates.is_deep_pass() { Some("deep") } else { None };
    let provider_signature = format!("{}:{}:{}", source_revision.0, source_revision.1, route);
    if let Some(job)=deep_job {
        let Ok(tx)=conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) else {return false;};
        if !gate.is_idle_now() || enrichment_evidence_revision(&tx,release_id).ok().as_ref()!=Some(&source_revision) {return false;}
        if !super::schedule::handoff_quick_album(&tx,job,&source_revision.0,&provider_signature,epoch_secs()).unwrap_or(false) || tx.commit().is_err(){return false;}
    }
    let mut cached_providers=std::collections::HashSet::new();
    let mut all_candidates: Vec<CandidateAlbum> = Vec::new();
    let mut transient_error: Option<(String, Option<Duration>)> = None;
    let mut mb_retry = None;
    let mut any_provider_succeeded = false;

    for provider in providers.iter().filter(|p| p.supports_album_lookup() && (!p.fingerprint_only() || (deep_job.is_some() && super::lifecycle::mb_deep()))) {
        if !gate.is_idle_now() {
            return false;
        }
        let result = if let Some(pass)=scheduled_pass {
            match super::schedule::claim_provider_album(conn,release_id,provider.name(),pass,&provider_signature,epoch_secs()) {
                Ok(super::schedule::ProviderAlbumAdmission::Blocked) => continue,
                Ok(super::schedule::ProviderAlbumAdmission::Cached(candidates)) => {
                    if pass=="deep"{cached_providers.insert(provider.name().to_owned());}
                    Ok(candidates)
                },
                Ok(super::schedule::ProviderAlbumAdmission::Deferred(seconds)) => Err(ProviderError::CircuitOpen(Duration::from_secs(seconds as u64))),
                Ok(super::schedule::ProviderAlbumAdmission::Ready(lease)) => {
                    gate.gates.set_active_provider_job(Some(lease));
                    let result=provider.lookup_album(&local,gate.cancel_notify()).await;
                    gate.gates.set_active_provider_job(None);
                    if !gate.is_idle_now() || enrichment_evidence_revision(conn,release_id).ok().as_ref()!=Some(&source_revision) {gate.abandon_provider(lease); return false;}
                    if !super::schedule::finish_provider_album(conn,lease,epoch_secs(),&result).unwrap_or(false) {gate.abandon_provider(lease); return false;}
                    result
                }
                Err(_) => return false,
            }
        } else { provider.lookup_album(&local,gate.cancel_notify()).await };
        // A previously completed quick pass remains useful evidence while
        // the corresponding extended deep search waits on its provider.
        if deep_job.is_some() && matches!(&result,Err(e) if *e!=ProviderError::Cancelled && *e!=ProviderError::NotFound) {
            let Ok(seed)=super::schedule::deferred_album_seed(conn,release_id,provider.name(),&provider_signature) else {return false;};
            any_provider_succeeded |= !seed.is_empty();
            all_candidates.extend(seed);
        }
        // Keep optional lookup failures separate so they cannot hide a required retry.
        if scheduled_pass.is_some() && provider.name()=="musicbrainz" {
            match &result {
                Err(ProviderError::RetryLater(d) | ProviderError::CircuitOpen(d)) => {
                    mb_retry=Some(("MusicBrainz deferred".to_string(),Some(*d)));
                    continue;
                }
                Err(ProviderError::Transient(msg)) => {mb_retry=Some((msg.clone(),None));continue;}
                Err(ProviderError::InvalidCredentials) => {mb_retry=Some(("invalid provider credentials".into(),None));continue;}
                _=>{}
            }
        }
        match result {
            Ok(cands) => {
                any_provider_succeeded = true;
                all_candidates.extend(cands);
            }
            Err(ProviderError::Cancelled) => return false,
            Err(ProviderError::NotFound) => {
                any_provider_succeeded = true;
            }
            Err(ProviderError::RetryLater(d)) | Err(ProviderError::CircuitOpen(d)) => {
                transient_error = Some((format!("rate/breaker deferred {}s", d.as_secs()), Some(d)));
            }
            Err(ProviderError::InvalidCredentials) => { transient_error = Some(("invalid provider credentials".into(), None)); }
            Err(ProviderError::Transient(msg)) => {
                transient_error = Some((msg, None));
            }
        }
    }

    if !gate.is_idle_now() {
        return false;
    }

    super::soundtrack::infer_language(&mut local, &all_candidates);
    let mut eval = evaluate_album_candidates(&local, &all_candidates);
    backfill_missing_fields_from_siblings(&local, &mut eval, &all_candidates);
    let mut identity_conflict = if local.folder_evidence_mode && super::soundtrack::researchable(&local,&all_candidates) {
        let Ok(conflict)=super::discovery::identity_conflict(conn,&local) else {return false;};
        conflict
    } else {false};
    if identity_conflict {super::discovery::hold_identity(&mut eval);}
    // A quick miss can still have an independent research route. Deep misses
    // retain their retry until another source supplies a proposal or Batch finishes.
    let handoff = gate.gates.is_quick_pass() && !identity_conflict &&
        (super::soundtrack::researchable(&local,&all_candidates) ||
         (gemini_data_dir.is_some() && super::grounded::should_lookup(&local,eval.outcome)));
    // Preserve the quick child for deep admission so its rate limit survives handoff.
    if deep_job.is_none() && (eval.proposal.is_some() || !handoff) {
        transient_error=transient_error.or_else(||mb_retry.take());
    }

    if eval.outcome != MatchOutcome::AutoApply && deep_job.is_none()
        && !(scheduled_pass.is_some() && eval.outcome==MatchOutcome::NeedsReview && eval.proposal.is_some()) {
        if let Some((err_msg, retry_delay)) = transient_error.as_ref() {
            let attempts: i64 = conn
                .query_row(
                    "SELECT attempt_count FROM enrichment_album_state WHERE release_id = ?1",
                    params![release_id],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if let Some(delay) =
                compute_transient_defer_secs(attempts, *retry_delay, any_provider_succeeded)
            {
                let now = epoch_secs();
                let next_retry = scheduled_pass.and_then(|pass| super::schedule::next_album_provider_retry(conn,release_id,pass,&provider_signature,None).ok().flatten())
                    .map(|due| due.max(now+1))
                    .unwrap_or_else(|| now + delay + retry_jitter(release_id, delay));
                let Ok(tx) = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) else { return false; };
                if !gate.is_idle_now() || enrichment_evidence_revision(&tx, release_id).ok().as_ref() != Some(&source_revision) { return false; }
                if tx.execute(
                    "UPDATE enrichment_album_state
                     SET attempt_count = ?2, next_retry_at = ?3, last_error = ?4, raw_signature=?5, updated_at = CURRENT_TIMESTAMP
                     WHERE release_id = ?1",
                    params![release_id, attempts + 1, next_retry, err_msg, source_revision.0],
                ).is_err() { return false; }
                if gate.gates.is_quick_pass() {
                    if super::schedule::enqueue_deep_album(&tx, release_id, &source_revision.0, now).is_err() { return false; }
                    let _=tx.execute("INSERT OR REPLACE INTO enrichment_steps VALUES('quick','decision',?,'','handoff',?)",params![release_id,now]);
                }
                if tx.commit().is_err() { return false; }
                let dur_us = enrich_t0.map(|t| t.elapsed().as_micros() as u64).unwrap_or(0);
                crate::diag_flight!(
                    crate::diagnostics::DiagCategory::Enrichment,
                    0,
                    "enrichment_album_deferred",
                    "release={} attempts={} retry_s={} err={}",
                    release_id,
                    attempts + 1,
                    delay,
                    err_msg
                );
                crate::diag_log!(
                    crate::diagnostics::DiagCategory::Enrichment,
                    0,
                    0,
                    dur_us,
                    "enrichment_album_deferred",
                    "release={} attempts={} retry_s={} err={}",
                    release_id,
                    attempts + 1,
                    delay,
                    err_msg
                );
                return false;
            }
        }
    }

    // Complete local discovery before spending a grounded request.
    let mut moves=super::outcomes::Transfers::default();
    moves.cached=cached_providers;
    let mut film_rows=Vec::new();
    let mut research_deferred = false;
    let mut soundtrack_sources = Vec::new();
    let mut discovery=None;
    let mut alignment_audit=None;
    let mut aligned_selected=Vec::new();
    // Check risky Apple fields before deciding whether to spend an idle research slot.
    if let Some(p)=eval.proposal.as_mut().filter(|p|p.provider=="apple_music") {
        match super::listening::guard(conn,release_id,p) {
            Ok(true)=>eval.outcome=MatchOutcome::NeedsReview,
            Ok(false)=>{},
            Err(_)=>return false,
        }
    }
    let mut verified_singers=std::collections::HashSet::new();
    if !gate.is_idle_now(){return false;}
    if scheduled_pass.is_some() && eval.outcome != MatchOutcome::AutoApply
        && super::soundtrack::researchable(&local,&all_candidates) {
        let mut matching = local.clone();
        // Prefer current-revision catalog titles to a rip's abbreviated filenames.
        if matching.folder_evidence_mode {
            let Ok(mut stmt)=conn.prepare("SELECT m.entity_id,m.value_text FROM metadata_overlays m JOIN tracks t ON m.entity_id=t.id WHERE t.release_id=?1 AND m.entity_type='track' AND m.field_name='track_title' AND m.source_signature=?2 AND m.provider='apple_music' AND length(m.value_text) BETWEEN 1 AND 180") else{return false;};
            let Ok(values)=stmt.query_map(params![release_id,source_revision.0],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))) else{return false;};
            for pair in values {
                let Ok((id,name))=pair else{return false;};
                if let Some(t)=matching.tracks.iter_mut().find(|t|t.track_id==id && !t.locked_fields.contains("track_title")
                    && super::soundtrack::version(&t.title)==super::soundtrack::version(&name)) {
                    t.title=name;
                }
            }
        }
        super::discovery::clean_tracks(&mut matching);
        if let Some(wiki) = providers.iter().find(|p| p.supports_soundtrack_credits()) {
            let evidence = scheduled_strategy(conn,gate,Some(&mut moves),release_id,"","album_metadata",wiki.name(),
                "film_soundtrack",&provider_signature,&source_revision,
                wiki.lookup_film(&matching,&all_candidates,providers.iter().find(|p|p.supports_model_credit_review()).map(|p|p.as_ref()),gate.cancel_notify())).await;
            if !gate.is_idle_now() {return false;}
            moves.advance("wikimedia",eval.proposal.as_ref());
            match evidence {
                Ok(rows) => {

                    if !rows.is_empty() {
                        film_rows=rows.clone();
                        discovery=rows[0].discovery.clone();
                        let mut film=matching.clone();
                        if super::soundtrack::protect_existing(conn,&mut film).is_err() || !gate.is_idle_now(){return false}
                        if film.folder_evidence_mode {
                            let Ok(mut stmt)=conn.prepare("SELECT id,title FROM tracks WHERE release_id=?1 AND is_online<>0 AND title IS NOT NULL LIMIT 129") else{return false;};
                            let Ok(raw)=stmt.query_map([release_id], |r|Ok((r.get(0)?,r.get(1)?))) else{return false;};
                            let Ok(raw)=raw.collect::<rusqlite::Result<std::collections::HashMap<String,String>>>() else{return false;};
                            super::soundtrack::corroborate_titles(&mut film,&rows,&raw);
                        }
                        super::soundtrack::reconcile(&film,&all_candidates,&rows,&mut eval);
                        if eval.outcome!=MatchOutcome::AutoApply && eval.proposal.as_ref().is_none_or(|p|p.provider!="wikimedia" || p.tracks.len()<film.tracks.len() || p.tracks.iter().any(|t|!t.review_fields.is_empty())) {
                            if let (Some(model),Some(body))=(providers.iter().find(|p|p.supports_model_credit_review()),
                                super::soundtrack::alignment_input(&film,&all_candidates,&rows)) {
                                let picks=scheduled_strategy(conn,gate,Some(&mut moves),release_id,"","album_metadata","qwen","album_alignment",
                                    &provider_signature,&source_revision,model.align_album(body,gate.cancel_notify())).await;
                                // Alignment only examines song identities, not release metadata.
                                if let Some(p)=eval.proposal.as_ref(){
                                    for ((id,f),auto) in super::outcomes::proposed(p){
                                        if !auto && !id.is_empty() && matches!(f.as_str(),"track_artist"|"track_title"){
                                            moves.visit(&id,&f,"alignment");
                                        }
                                    }
                                }
                                if !gate.is_idle_now(){return false}
                                if let Err(ProviderError::Cancelled)=&picks {return false}
                                if let Err(ProviderError::CircuitOpen(delay)|ProviderError::RetryLater(delay))=&picks {
                                    // Unavailable optional Qwen must not prevent cloud fallback.
                                    transient_error=Some(("Qwen album review deferred".into(),Some(*delay)));
                                }
                                if let Err(ProviderError::Transient(msg))=&picks {
                                    transient_error=Some((msg.clone(),None));
                                }
                                if let Ok(picks)=picks {

                                    alignment_audit=Some(json!({"indices":picks,"validated":0}));
                                    if let Some((aligned,selected))=super::soundtrack::aligned(&film,&all_candidates,&rows,&picks) {
                                        alignment_audit=Some(json!({"indices":picks,"validated":selected.len()}));
                                        aligned_selected=selected.clone();
                                        let mut trial=eval.clone();
                                        super::soundtrack::reconcile(&aligned,&all_candidates,&rows,&mut trial);
                                        if trial.outcome==MatchOutcome::AutoApply || eval.proposal.as_ref().is_none_or(|old|
                                            trial.proposal.as_ref().is_some_and(|new| old.tracks.iter().all(|t|new.tracks.iter().any(|n| n.local_track_id==t.local_track_id && t.auto_apply_fields.iter().all(|f|n.auto_apply_fields.contains(f)))))) {eval=trial;}
                                        verified_singers=super::soundtrack::supplement(&film,&all_candidates,&selected,&mut eval);
                                        moves.aligned.extend(verified_singers.iter().cloned());
                                        if !verified_singers.is_empty(){soundtrack_sources.push(rows[0].source_url.clone());}
                                    }
                                }
                            }
                        }
                    }
                    if let Some(proposal)=eval.proposal.as_ref().filter(|p|p.provider=="wikimedia") {
                        soundtrack_sources.push(proposal.external_release_id.clone());
                    }
                }
                Err(ProviderError::Cancelled)=>return false,
                Err(ProviderError::RetryLater(delay)|ProviderError::CircuitOpen(delay))=>{
                    research_deferred=true;
                    transient_error=Some(("Soundtrack research deferred".into(),Some(delay)));
                }
                Err(ProviderError::Transient(msg))=>{
                    research_deferred=true;
                    transient_error=Some((msg,None));
                }
                Err(ProviderError::NotFound|ProviderError::InvalidCredentials)=>{}
            }
        }
    }
    if !gate.is_idle_now(){return false;}
    if identity_conflict {
        if eval.proposal.as_ref().is_some_and(|p| p.provider=="wikimedia" && p.tracks.len()==local.tracks.len() && p.tracks.len()>=3 && p.tracks.iter().all(|t| t.review_fields.is_empty()))
            && !eval.vetoes.iter().any(|v|v.code==super::matcher::VetoCode::SevereTextDivergence) {
            identity_conflict=false;
        } else {
            super::discovery::hold_identity(&mut eval);
        }
    }
    // A soundtrack with an existing proposal cannot consume a grounded replacement.
    let mut effective=local.clone();
    let film_research=super::soundtrack::eligible(&local);
    if film_research {
        if super::soundtrack::protect_existing(conn,&mut effective).is_err(){return false;}
        effective.has_composer |= conn.query_row("SELECT EXISTS(SELECT 1 FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name='composer' AND length(trim(value_text))>0)",[release_id],|r|r.get::<_,bool>(0)).unwrap_or(true);
    }
    let mut web_verified=std::collections::HashSet::new();
    let mut gemini_fields=std::collections::HashSet::new();
    let mut wiki_lyrics=std::collections::HashSet::new();
    let tamil_rule=!identity_conflict && super::outcomes::prepare(&effective,&mut eval,&film_rows,&mut wiki_lyrics);
    if gate.gates.is_deep_pass() && film_research {
        if let Some(base)=eval.proposal.as_mut(){
            for (k,missing) in [("year",effective.year.is_none()),("composer",!effective.has_composer)]{
                if missing && !effective.locked_release_fields.contains(k)
                    && !base.auto_apply_release_fields.iter().chain(base.review_release_fields.iter()).any(|f|f==k)
                    && eval.outcome!=MatchOutcome::AutoApply{
                    base.review_release_fields.push(k.into());
                }
            }
        }
    }
    let mut local_fields=std::collections::HashSet::new();
    let mut research_audit=None;
    let mut research_due=None;
    if gate.gates.is_deep_pass() && !identity_conflict && film_research && gate.is_idle_now(){
        if let Some(plan)=super::field_research::plan_with_context(&effective,Some(&aligned_selected),&eval,&film_rows,&all_candidates,&mut moves){
            let det_applied = eval
                .proposal
                .as_mut()
                .map(|p| plan.apply_deterministic(p, &mut moves))
                .unwrap_or_default();
            if !plan.has_model_tasks() {
                research_audit = Some(json!({"deterministic": true, "resolved": det_applied.len()}));
            } else if let Some(model)=providers.iter().find(|p|p.supports_model_credit_review()){
                use sha2::{Digest,Sha256};
                let signature=format!("{}:{:x}",provider_signature,Sha256::digest(plan.body.to_string().as_bytes()));
                let mut stage=super::outcomes::Transfers::default();
                let reply=scheduled_strategy(conn,gate,Some(&mut stage),release_id,"","album_metadata","qwen","field_research",
                    &signature,&source_revision,model.research_fields(plan.body.clone(),gate.cancel_notify())).await;
                if !gate.is_idle_now() || matches!(reply,Err(ProviderError::Cancelled)){return false;}
                // Alignment can consume the same provider's ten-second permit.
                // Requeue a short pacing denial twice, never wait on an outage.
                if matches!(&reply,Err(ProviderError::CircuitOpen(delay)) if delay.as_secs()<=11){
                    research_due=conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE release_id=? AND strategy='field_research' AND evidence_signature=? AND status='pending' AND last_error='pacing' AND deferrals<=2",
                        params![release_id,signature],|r|r.get::<_,i64>(0)).ok();
                    if research_due.is_some(){
                        transient_error=Some(("Waiting for local field research".into(),None));
                        plan.deferred(&mut moves);
                    }
                }
                if let (Some(answer),Some(p))=(reply.ok().and_then(|r|r.into_iter().next()),eval.proposal.as_mut()){
                    let cached=stage.cached.contains("qwen");
                    local_fields = super::field_research::apply_model(&plan,&answer,p,&mut moves,cached);
                    research_audit=Some(json!({"cached":cached,"deterministic":det_applied.len(),"tasks":plan.body["fields"],"result":answer}));
                }
            }
        }
    }
    if !gate.is_idle_now(){return false;}
    let gaps=super::grounded::gaps(&effective,&eval);
    let release_gap=eval.proposal.as_ref().is_some_and(|p|p.review_release_fields.iter().any(|k|!effective.locked_release_fields.contains(k)))
        && super::field_research::permitted(&eval);
    let can_use_grounding=(if film_research {gate.gates.is_deep_pass() && (!gaps.is_empty() || release_gap)} else {soundtrack_sources.is_empty()})
        && !local.tracks.iter().any(|t|t.is_compilation)
        && !super::matcher::has_multi_soundtrack_cues(&local)
        && !eval.vetoes.iter().any(|v|matches!(v.code,super::matcher::VetoCode::CompilationOrVaFlip | super::matcher::VetoCode::UserHistoryLocked));
    let mut grounding_sources = Vec::new();
    let mut batch_pending=false;
    let mut batch_finished=false;
    let mut batch_failed=false;
    let mut cycle_model=String::new();
    let eligible_for_batch=research_due.is_none() && can_use_grounding && !identity_conflict && super::grounded::should_lookup(&local,eval.outcome)
        && super::grounded::batch::can_research(conn,&local,&gaps,&film_rows,&source_revision);
    if let Some(config) = gemini_data_dir.filter(|_| eligible_for_batch && gate.gemini_ready(research_deferred && deep_job.is_none())).and_then(super::grounded::config) {
        cycle_model=config.model.clone();
        let config_signature=config.signature();
        let grounded=super::grounded::batch::lookup(conn,&local,&config,gate,&gaps,&film_rows,&source_revision,&provider_signature);
        if !gate.is_idle_now(){return false;}
        moves.advance("gemini",eval.proposal.as_ref());
        for item in &gaps {moves.visit(item,"track_artist","gemini");}
        match grounded {
            Err(ProviderError::CircuitOpen(delay))=>{
                batch_pending=true;
                transient_error=Some(("Awaiting Gemini batch".into(),Some(delay)));
            }
            Ok(results)=>{

                batch_finished=true; if let Some((grounded_eval,sources))=results.into_iter().next() {
                if film_research && eval.proposal.is_some() && !sources.is_empty() {
                    // Do not displace the local album, Wikipedia singers or version holds.
                    if let (Some(base),Some(extra))=(eval.proposal.as_mut(),grounded_eval.proposal){
                        if super::outcomes::supplement(&effective,base,&extra,&mut gemini_fields){grounding_sources=sources.clone();}
                        for suggestion in extra.tracks.into_iter().filter(|t|gaps.contains(&t.local_track_id) && t.proposed_artist.is_some()){
                            if let Some(t)=base.tracks.iter_mut().find(|t|t.local_track_id==suggestion.local_track_id){
                                if t.auto_apply_fields.iter().any(|f|f=="track_artist") || t.review_reason.as_deref().is_some_and(|r|!matches!(r,"unverified_performer_roles"|"soundtrack_composer_as_track_artist_suspect")) {continue}
                                if !(base.provider=="wikimedia" && sources.contains(&base.external_release_id))
                                    && super::grounded::corroborated(&effective,&base.provider,t,&suggestion)
                                    && conn.query_row("SELECT coalesce(m.value_text,t.artist_credit,'') FROM tracks t LEFT JOIN metadata_overlays m ON m.entity_type='track' AND m.entity_id=t.id AND m.field_name='track_artist' WHERE t.id=?1 AND t.release_id=?2",params![t.local_track_id,release_id],|r|r.get::<_,String>(0))
                                        .is_ok_and(|v|super::matcher::is_missing_track_artist(&v) || super::listening::role_alias(&super::discovery::base(&effective.title),&v)) {
                                    t.proposed_artist=suggestion.proposed_artist;
                                    t.review_fields.retain(|f|f!="track_artist");
                                    t.auto_apply_fields.push("track_artist".into());
                                    t.review_reason=None;
                                    web_verified.insert(t.local_track_id.clone());
                                    grounding_sources=sources.clone();
                                    continue
                                }
                                t.proposed_artist=suggestion.proposed_artist;
                                t.review_reason=suggestion.review_reason;
                                if !t.review_fields.iter().any(|f|f=="track_artist"){t.review_fields.push("track_artist".into())}
                            } else {base.tracks.push(suggestion)}
                            grounding_sources=sources.clone();
                        }
                    }
                } else if eval.outcome==MatchOutcome::NoMatch || (eval.proposal.is_none() && super::soundtrack::eligible(&local)) || (grounded_eval.outcome==MatchOutcome::AutoApply && !super::soundtrack::eligible(&local)) {eval=grounded_eval;grounding_sources=sources;}
            }}
            Err(ProviderError::Cancelled)=>return false,
            Err(ProviderError::Transient(_))=>{
                batch_failed=true;
            }
            Err(error)=>{
                if error==ProviderError::InvalidCredentials && conn.execute("INSERT INTO enrichment_credential_rejection(provider,credential_digest) VALUES('gemini',?1) ON CONFLICT(provider) DO UPDATE SET credential_digest=excluded.credential_digest",[&config_signature]).is_err(){return false;}
                let restriction=match error {ProviderError::RetryLater(d)|ProviderError::CircuitOpen(d)=>Some(d),ProviderError::InvalidCredentials=>Some(Duration::from_secs(3600)),_=>None};
                if scheduled_pass.is_none() {
                    let attempts=conn.query_row("SELECT attempt_count FROM enrichment_album_state WHERE release_id=?1",[release_id],|r|r.get::<_,i64>(0)).unwrap_or(0);
                    let delay=compute_transient_defer_secs(attempts,restriction,false).unwrap_or(86400);
                    let _=conn.execute("UPDATE enrichment_album_state SET attempt_count=?2,next_retry_at=?3,last_error='Gemini is temporarily unavailable',updated_at=CURRENT_TIMESTAMP WHERE release_id=?1",params![release_id,attempts.saturating_add(1),epoch_secs()+delay+retry_jitter(release_id,delay)]);
                    return false;
                }
                if transient_error.is_none() {
                    transient_error = Some(("Gemini is temporarily unavailable".into(), restriction));
                }
            }
        }
    }

    let sig = compute_release_raw_signature(conn, release_id)
        .ok()
        .flatten()
        .unwrap_or_default();

    let is_dup_cluster = is_release_in_corrupted_duplicate_cluster(conn, release_id);

    if !gate.is_idle_now() {return false;}
    if let Some(p)=eval.proposal.as_mut() {
        match super::listening::guard_verified(conn,release_id,p,&verified_singers) {
            Ok(true)=>eval.outcome=MatchOutcome::NeedsReview,
            Ok(false)=>{},
            Err(_)=>return false,
        }
    }
    let vetoes_json = serde_json::to_string(&eval.vetoes).unwrap_or_else(|_| "[]".into());
    let proposal_json = eval
        .proposal
        .as_ref()
        .and_then(|proposal| {
            let mut value = serde_json::to_value(proposal).ok()?;
            if proposal.provider=="wikimedia" || !verified_singers.is_empty(){value["filmDiscovery"]=json!(discovery);}
            if let Some(audit)=&research_audit{value["fieldResearch"]=audit.clone();}
            if let Some(audit)=&alignment_audit {
                value["qwenAlignment"]=audit.clone();
                value["qwenAlignment"]["supplemented"]=json!(verified_singers);
                value["qwenAlignment"]["autoApplied"]=json!(eval.outcome==MatchOutcome::AutoApply);
            }
            if proposal.provider == "wikimedia" || !verified_singers.is_empty() {
                value["groundingSources"] = json!(soundtrack_sources);
            } else if proposal.provider == "gemini" {
                value["groundingSources"] = json!(grounding_sources);
            }
            if !grounding_sources.is_empty(){value["geminiSources"]=json!(grounding_sources);value["webCorroborated"]=json!(web_verified);}
            if !gaps.is_empty(){value["researchGaps"]=json!(gaps);}
            serde_json::to_string(&value).ok()
        });

    // Only unresolved albums need another pass when a provider recovers.
    if deep_job.is_none() || eval.proposal.is_none() {
        transient_error=transient_error.or(mb_retry);
    }
    let partial_retry = if !batch_finished && !batch_failed && scheduled_pass.is_some() && eval.outcome != MatchOutcome::AutoApply {
        transient_error.as_ref().map(|(reason, restriction)| {
            let attempts: i64 = conn.query_row("SELECT attempt_count FROM enrichment_album_state WHERE release_id=?1",[release_id],|r|r.get(0)).unwrap_or(0);
            let delay = compute_transient_defer_secs(attempts,*restriction,true).unwrap_or(60);
            let now = epoch_secs();
            let due = scheduled_pass.and_then(|pass| super::schedule::next_album_provider_retry(conn,release_id,pass,&provider_signature,None).ok().flatten())
                .map(|due|due.max(now+1)).unwrap_or_else(||now + delay + retry_jitter(release_id,delay));
            let due=research_due.map(|d|d.max(now+1)).unwrap_or_else(||if batch_pending {due.min(now+600)} else {due});
            (attempts + 1, due, reason.clone())
        })
    } else { None };
    let mut applied_any = false;
    let mut wrote_release_album = false;
    let mut wrote_release_artist = false;
    let Ok(tx) = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) else {
        return false;
    };

    if !gate.is_idle_now() || enrichment_evidence_revision(&tx, release_id).ok().as_ref() != Some(&source_revision) { return false; }
    let Ok(prior_fields)=super::outcomes::read(&tx,release_id,None) else { return false; };
    if let Some(job) = deep_job {
        if !super::schedule::acknowledge_deep_album(&tx, job, &source_revision.0, epoch_secs()).unwrap_or(false) { return false; }
    }
    if let Some(ref prop) = eval.proposal {
        let conf = (1.0 - eval.effective_distance).clamp(0.0, 1.0);
        for field in &prop.auto_apply_release_fields {
            if recovered_field(&tx,release_id,field,&source_revision){continue}
            if is_entity_or_field_user_locked(&tx, "release", release_id, field).unwrap_or(true) {
                continue;
            }
            let val: Option<String> = match field.as_str() {
                "album" => prop.album.clone(),
                "album_artist" => prop.album_artist.clone(),
                "year" => prop.year.map(|y| y.to_string()),
                "composer" => prop.composer.clone(),
                "genre" => prop.genre.clone(),
                _ => None,
            };
            if let Some(v) = val.filter(|s| !s.trim().is_empty()) {
                if tx.execute(
                    "INSERT INTO metadata_overlays
                        (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, updated_at)
                     VALUES('release', ?1, ?2, ?3, 'auto', ?4, ?5, ?6, 0, ?7, CURRENT_TIMESTAMP)
                     ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                        value_text = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.value_text ELSE excluded.value_text END,
                        origin = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.origin ELSE 'auto' END,
                        provider = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.provider ELSE excluded.provider END,
                        confidence = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.confidence ELSE excluded.confidence END,
                        distance = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.distance ELSE excluded.distance END,
                        source_signature = excluded.source_signature,
                        updated_at = CURRENT_TIMESTAMP",
                    params![release_id, field, v, if local_fields.contains(&(String::new(),field.clone())){"qwen"}else if tamil_rule && field=="genre" {"tamil_genre"} else if gemini_fields.contains(field.as_str()){"gemini"}else{moves.consensus.get(&(String::new(),field.clone())).copied().unwrap_or(prop.provider.as_str())}, conf, eval.distance, sig],
                ).is_err() { return false; }
                if field == "album" {
                    wrote_release_album = true;
                } else if field == "album_artist" {
                    wrote_release_artist = true;
                }
                applied_any = true;
            }
        }

        for tr in &prop.tracks {
            if let Some(name)=tr.lyricist.as_ref().filter(|_|!identity_conflict && !local.album_locked
                && !is_entity_or_field_user_locked(&tx,"track",&tr.local_track_id,"lyricist").unwrap_or(true)
                && local.tracks.iter().any(|t| t.track_id==tr.local_track_id && !super::soundtrack::ambiguous(&local,t))){
                match tx.execute("INSERT OR IGNORE INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,source_signature)
                    VALUES('track',?1,'lyricist',?2,'auto',?3,?4)",params![tr.local_track_id,name,if wiki_lyrics.contains(&tr.local_track_id){"wikimedia"}else{"gemini"},sig]){
                    Ok(n)=>applied_any|=n>0,Err(_)=>return false
                }
            }
            for field in &tr.auto_apply_fields {
                if recovered_field(&tx,&tr.local_track_id,field,&source_revision){continue}
                if is_entity_or_field_user_locked(&tx, "track", &tr.local_track_id, field).unwrap_or(true) {
                    continue;
                }
                let val: Option<&String> = match field.as_str() {
                    "track_artist" => tr.proposed_artist.as_ref(),
                    "track_title" => tr.proposed_title.as_ref(),
                    _ => None,
                };
                if let Some(v) = val.filter(|s| !s.trim().is_empty()) {
                    let (prov_opt, credits_json_opt): (Option<String>, Option<String>) =
                        if field == "track_artist" {
                            let prov = serde_json::to_value(tr.artist_provenance)
                                .ok()
                                .and_then(|val| val.as_str().map(str::to_string));
                            let cj = (!tr.structured_credits.is_empty())
                                .then(|| serde_json::to_string(&tr.structured_credits).ok())
                                .flatten();
                            (prov, cj)
                        } else {
                            (None, None)
                        };
                    if tx.execute(
                        "INSERT INTO metadata_overlays
                            (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, credit_provenance, structured_credits_json, updated_at)
                         VALUES('track', ?1, ?2, ?3, 'auto', ?4, ?5, ?6, 0, ?7, ?8, ?9, CURRENT_TIMESTAMP)
                         ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                            value_text = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.value_text ELSE excluded.value_text END,
                            origin = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.origin ELSE 'auto' END,
                            provider = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.provider ELSE excluded.provider END,
                            confidence = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.confidence ELSE excluded.confidence END,
                            distance = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.distance ELSE excluded.distance END,
                            credit_provenance = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.credit_provenance ELSE excluded.credit_provenance END,
                            structured_credits_json = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.structured_credits_json ELSE excluded.structured_credits_json END,
                            source_signature = excluded.source_signature,
                            updated_at = CURRENT_TIMESTAMP",
                        params![
                            tr.local_track_id,
                            field,
                            v,
                            if local_fields.contains(&(tr.local_track_id.clone(),field.clone())){"qwen"}else if field=="track_artist" && web_verified.contains(&tr.local_track_id) {"gemini_corrob"}else if field=="track_artist" && verified_singers.contains(&tr.local_track_id) {"wikimedia"}else{moves.consensus.get(&(tr.local_track_id.clone(),field.clone())).copied().unwrap_or(prop.provider.as_str())},
                            conf,
                            tr.track_distance,
                            sig,
                            prov_opt,
                            credits_json_opt
                        ],
                    ).is_err() { return false; }
                    applied_any = true;
                }
            }
        }
    }

    // Folder-path fallback overlay: when in folder_evidence mode, never leave polluted duplicate album titles/artists
    // in place just because an online provider returned NeedsReview or NoMatch.
    if route == "folder_evidence" && !local.album_locked && !identity_conflict {
        if !wrote_release_album
            && !tx.query_row("SELECT EXISTS(SELECT 1 FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name='album' AND provider!='folder_evidence')",[release_id],|r|r.get::<_,bool>(0)).unwrap_or(true)
            && !recovered_field(&tx,release_id,"album",&source_revision)
            && !is_placeholder_value(&local.title)
            && !is_entity_or_field_user_locked(&tx, "release", release_id, "album").unwrap_or(true)
        {
            let _ = tx.execute(
                "INSERT INTO metadata_overlays
                    (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, updated_at)
                 VALUES('release', ?1, 'album', ?2, 'auto', 'folder_evidence', 0.72, ?3, 0, ?4, CURRENT_TIMESTAMP)
                 ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                    value_text = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.value_text ELSE excluded.value_text END,
                    origin = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.origin ELSE 'auto' END,
                    provider = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.provider ELSE excluded.provider END,
                    confidence = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.confidence ELSE excluded.confidence END,
                    distance = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.distance ELSE excluded.distance END,
                    source_signature = excluded.source_signature,
                    updated_at = CURRENT_TIMESTAMP",
                params![release_id, local.title.trim(), eval.distance, sig],
            );
            applied_any = true;
        }
        if !wrote_release_artist
            && !tx.query_row("SELECT EXISTS(SELECT 1 FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name='album_artist' AND provider!='folder_evidence')",[release_id],|r|r.get::<_,bool>(0)).unwrap_or(true)
            && !recovered_field(&tx,release_id,"album_artist",&source_revision)
            && !is_placeholder_value(&local.artist)
            && !is_entity_or_field_user_locked(&tx, "release", release_id, "album_artist").unwrap_or(true)
        {
            let _ = tx.execute(
                "INSERT INTO metadata_overlays
                    (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, updated_at)
                 VALUES('release', ?1, 'album_artist', ?2, 'auto', 'folder_evidence', 0.72, ?3, 0, ?4, CURRENT_TIMESTAMP)
                 ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                    value_text = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.value_text ELSE excluded.value_text END,
                    origin = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.origin ELSE 'auto' END,
                    provider = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.provider ELSE excluded.provider END,
                    confidence = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.confidence ELSE excluded.confidence END,
                    distance = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.distance ELSE excluded.distance END,
                    source_signature = excluded.source_signature,
                    updated_at = CURRENT_TIMESTAMP",
                params![release_id, local.artist.trim(), eval.distance, sig],
            );
            applied_any = true;
        }
    }

    // Deterministic local hygiene overlays: strip explicit CD RIP / [PGGB] suffixes
    // and merge inline (feat. ...) credits into missing/incomplete track_artist tags.
    if !local.album_locked && !identity_conflict {
        if !wrote_release_album
            && !recovered_field(&tx,release_id,"album",&source_revision)
            && !is_entity_or_field_user_locked(&tx, "release", release_id, "album").unwrap_or(true)
        {
            let cur_title: Option<String> = tx
                .query_row(
                    "SELECT COALESCE(
                        (SELECT value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name='album'),
                        (SELECT title FROM releases WHERE id=?1)
                    )",
                    params![release_id],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            if let Some(cur) = cur_title.filter(|t| has_explicit_rip_noise(t)) {
                let cleaned = clean_folder_album_title(&cur).0;
                if !cleaned.trim().is_empty() && cleaned.trim() != cur.trim() {
                    let _ = tx.execute(
                        "INSERT INTO metadata_overlays
                            (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, updated_at)
                         VALUES('release', ?1, 'album', ?2, 'auto', 'local_hygiene', 0.99, 0.0, 0, ?3, CURRENT_TIMESTAMP)
                         ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                            value_text = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.value_text ELSE excluded.value_text END,
                            origin = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.origin ELSE 'auto' END,
                            provider = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.provider ELSE excluded.provider END,
                            confidence = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.confidence ELSE excluded.confidence END,
                            distance = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.distance ELSE excluded.distance END,
                            source_signature = excluded.source_signature,
                            updated_at = CURRENT_TIMESTAMP",
                        params![release_id, cleaned.trim(), sig],
                    );
                    applied_any = true;
                }
            }
        }

        let track_hygiene_rows: Vec<(String, String, String)> = tx
            .prepare(
                "SELECT t.id,
                        COALESCE((SELECT value_text FROM metadata_overlays WHERE entity_type='track' AND entity_id=t.id AND field_name='track_title'), t.title),
                        COALESCE((SELECT value_text FROM metadata_overlays WHERE entity_type='track' AND entity_id=t.id AND field_name='track_artist'), t.artist_credit)
                 FROM tracks t
                 WHERE t.release_id = ?1 AND t.is_online != 0",
            )
            .and_then(|mut stmt| {
                let rows = stmt.query_map(params![release_id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    ))
                })?;
                Ok(rows.filter_map(Result::ok).collect())
            })
            .unwrap_or_default();
        for (tid, eff_title, eff_artist) in track_hygiene_rows {
            if recovered_field(&tx,&tid,"track_artist",&source_revision){continue}
            if is_entity_or_field_user_locked(&tx, "track", &tid, "track_artist").unwrap_or(true) {
                continue;
            }
            if let Some(merged) = extract_missing_featured_artists(&eff_title, &eff_artist) {
                let _ = tx.execute(
                    "INSERT INTO metadata_overlays
                        (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, updated_at)
                     VALUES('track', ?1, 'track_artist', ?2, 'auto', 'local_hygiene', 0.96, 0.0, 0, ?3, CURRENT_TIMESTAMP)
                     ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                        value_text = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.value_text ELSE excluded.value_text END,
                        origin = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.origin ELSE 'auto' END,
                        provider = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.provider ELSE excluded.provider END,
                        confidence = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.confidence ELSE excluded.confidence END,
                        distance = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.distance ELSE excluded.distance END,
                        source_signature = excluded.source_signature,
                        updated_at = CURRENT_TIMESTAMP",
                    params![tid, merged, sig],
                );
                applied_any = true;
            }
        }
    }

    let blocked=deep_job.is_some() && !batch_finished && partial_retry.is_none() &&
        (batch_failed || tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_jobs WHERE release_id=? AND field='album_metadata' AND evidence_signature=? AND status='blocked')",params![release_id,provider_signature],|r|r.get::<_,bool>(0)).unwrap_or(true));
    let status_str = match eval.outcome {
        MatchOutcome::AutoApply => "auto_applied",
        _ if blocked => "failed",
        MatchOutcome::NeedsReview => "needs_review",
        MatchOutcome::NoMatch if batch_finished || gate.gates.is_quick_pass() || partial_retry.is_some() => "needs_review",
        MatchOutcome::NoMatch => "no_match",
    };

    let (prov_opt, ext_opt) = eval
        .proposal
        .as_ref()
        .map(|p| (Some(p.provider.as_str()), Some(p.external_release_id.as_str())))
        .unwrap_or((None, None));

    let _ = tx.execute(
        "INSERT INTO enrichment_album_state
            (release_id, status, provider, external_release_id, distance, runner_up_distance, vetoes_json, proposal_json, raw_signature, enrichment_route, folder_evidence_json, attempt_count, next_retry_at, last_error, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, 0, NULL, CURRENT_TIMESTAMP)
         ON CONFLICT(release_id) DO UPDATE SET
            status = excluded.status,
            provider = excluded.provider,
            external_release_id = excluded.external_release_id,
            distance = excluded.distance,
            runner_up_distance = excluded.runner_up_distance,
            vetoes_json = excluded.vetoes_json,
            proposal_json = excluded.proposal_json,
            raw_signature = excluded.raw_signature,
            enrichment_route = excluded.enrichment_route,
            folder_evidence_json = COALESCE(excluded.folder_evidence_json, enrichment_album_state.folder_evidence_json),
            attempt_count = 0,
            next_retry_at = 0,
            last_error = NULL,
            updated_at = CURRENT_TIMESTAMP",
        params![
            release_id,
            status_str,
            prov_opt,
            ext_opt,
            eval.distance,
            eval.runner_up_distance,
            vetoes_json,
            proposal_json,
            sig,
            route,
            folder_evidence_json
        ],
    );

    if applied_any || (status_str=="needs_review" && eval.proposal.is_some()) {
        if mark_curate_queue_projection_stale(&tx, release_id).is_err(){return false;}
    }

    if blocked && status_str=="failed" && tx.execute("UPDATE enrichment_album_state SET last_error='Research blocked. Check providers and re-enrich.' WHERE release_id=?",[release_id]).is_err(){return false;}

    if let Some((attempts, due, reason)) = partial_retry {
        if tx.execute("UPDATE enrichment_album_state SET attempt_count=?2,next_retry_at=?3,last_error=?4 WHERE release_id=?1",params![release_id,attempts,due,reason]).is_err() { return false; }
        if let Some(job)=deep_job {
            // The acknowledgement above validated this lease in the same transaction.
            if !matches!(tx.execute("UPDATE enrichment_jobs SET status='pending',next_attempt_at=?2,deferrals=deferrals+1 WHERE job_id=?1 AND status='completed'",params![job.id,due]),Ok(1)) { return false; }
        }
    } else if let Some(pass)=scheduled_pass {
        if deep_job.is_some() && super::lifecycle::finish(&tx,release_id,&sig,&cycle_model,eligible_for_batch,epoch_secs()).is_err(){return false;}
        if !(pass=="quick" && status_str=="needs_review") && super::schedule::consume_provider_album_evidence(&tx,release_id,pass,&provider_signature,epoch_secs()).is_err() {return false;}
        // Quick may finish while a deep handoff is pending.
        if pass=="quick" && status_str=="auto_applied" && super::schedule::consume_provider_album_evidence(&tx,release_id,"deep",&provider_signature,epoch_secs()).is_err() {return false;}
        // Retain raw provider JSON responses in enrichment_album_request_evidence
        // for 365 days (pruned by age, release deletion, or raw_signature change).
    }
    // A committed deep evaluation now owns the retries. Retire the quick
    // lane so its pending children cannot be stranded under a review parent.
    if deep_job.is_some() && super::schedule::consume_provider_album_evidence(&tx,release_id,"quick",&provider_signature,epoch_secs()).is_err() { return false; }
    if gate.gates.is_quick_pass() && status_str == "needs_review" {
        if super::schedule::enqueue_deep_album(&tx, release_id, &sig, epoch_secs()).is_err() { return false; }
    }
    sync_release_track_states_after_album(&tx, release_id, &local, &eval, prov_opt, &mut moves);

    if is_dup_cluster {
        // Demote polluted local artwork so artwork worker fetches authentic artwork instead of keeping a shared corrupted cover
        let updated_art = tx
            .execute(
                "UPDATE artwork_items SET status = 'found_stale'
                 WHERE entity_kind='album' AND entity_id=?1
                   AND source IN ('embedded', 'folder', 'sidecar')
                   AND status = 'found'",
                params![release_id],
            )
            .unwrap_or(0);
        if updated_art > 0 {
            applied_any = true;
        }
    }

    let matched_art_url = eval
        .proposal
        .as_ref()
        .and_then(|p| p.artwork_url.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let grounded_album_applied = !grounding_sources.is_empty() && wrote_release_album;
    if matched_art_url.is_some() || is_dup_cluster || grounded_album_applied {
        let art_status: Option<String> = tx
            .query_row(
                "SELECT status FROM artwork_items WHERE entity_kind='album' AND entity_id=?1",
                params![release_id],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        let should_queue = is_dup_cluster
            || matches!(art_status.as_deref(), None | Some("absent" | "found_stale"));
        if should_queue {
            let now = epoch_secs();
            let prio = if eval.outcome == MatchOutcome::AutoApply {
                5i64
            } else {
                15i64
            };
            let _ = tx.execute(
                "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, last_error)
                 VALUES('album', ?1, ?2, 0, 0, ?3, NULL)
                 ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
                    priority = MIN(artwork_queue.priority, excluded.priority),
                    attempts = 0,
                    next_retry_at = 0,
                    last_error = NULL",
                params![release_id, prio, now],
            );
        }
    }

    if !gate.is_idle_now() || (!identity_conflict && super::listening::audited_fields(&tx,release_id,&sig).is_err()) || (!identity_conflict && status_str=="needs_review" && super::reconciliation::finish(&tx,release_id,&sig).is_err()) {return false;}
    if let Some(pass)=scheduled_pass {
        if super::outcomes::record(&tx,release_id,None,pass,prior_fields,eval.proposal.as_ref(),moves).is_err(){return false;}
        let _=tx.execute("INSERT OR REPLACE INTO enrichment_steps
          SELECT ?1, 'decision',release_id,'',CASE WHEN status='auto_applied' THEN 'applied'
            WHEN ?1='quick' THEN 'handoff' WHEN next_retry_at>0 THEN 'waiting'
            WHEN status='failed' THEN 'error' ELSE 'review' END,?3
          FROM enrichment_album_state WHERE release_id=?2",params![pass,release_id,epoch_secs()]);
    }
    if reconcile_release_effective_credits(&tx, release_id).is_err() {
        return false;
    }

    if tx.commit().is_err() {
        return false;
    }

    let dur_us = enrich_t0.map(|t| t.elapsed().as_micros() as u64).unwrap_or(0);
    crate::diag_log!(
        crate::diagnostics::DiagCategory::Enrichment,
        0,
        0,
        dur_us,
        "enrichment_album_evaluated",
        "release={} status={} provider={} dist={:.3} applied={}",
        release_id,
        status_str,
        prov_opt.unwrap_or("none"),
        eval.distance,
        applied_any
    );

    gate.push_event(
        "enrichment.updated",
        json!({
            "releaseId": release_id,
            "status": status_str,
            "appliedOverlay": applied_any,
        }),
    );

    applied_any
}

/// Persistent entity retry delay. Temporary failures never become factual misses.
/// The existing attempt_count is an entity deferral count, not HTTP requests.
pub(crate) fn compute_transient_defer_secs(
    deferrals: i64,
    retry_delay: Option<Duration>,
    _any_provider_succeeded: bool,
) -> Option<i64> {
    const BACKOFF: [i64; 4] = [60, 300, 900, 1800];
    let delay = BACKOFF[deferrals.clamp(0, 3) as usize];
    let restriction = retry_delay.map(|d| d.as_secs().min(i64::MAX as u64 / 2) as i64).unwrap_or(0);
    Some(delay.max(restriction))
}

fn retry_jitter(entity_id: &str, delay: i64) -> i64 {
    if delay >= 1800 {return 0;}
    let max_jitter = (delay / 10).clamp(1, 60).min(1800-delay) as u64;
    (entity_id.bytes().fold(0u64, |a,b|a.wrapping_mul(31).wrapping_add(b as u64)) % max_jitter) as i64
}

fn upsert_track_state(
    tx: &rusqlite::Transaction<'_>,
    track_id: &str,
    release_id: &str,
    status: &str,
    resolution_route: &str,
    reason_code: Option<&str>,
    provider: Option<&str>,
    matched_recording_id: Option<&str>,
    confidence: Option<f64>,
    proposal_json: Option<&str>,
    last_error: Option<&str>,
) {
    let _ = tx.execute(
        "INSERT INTO enrichment_track_state
            (track_id, release_id, status, resolution_route, reason_code, provider, matched_recording_id, confidence, proposal_json, attempt_count, next_retry_at, last_error, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, 0, ?10, CURRENT_TIMESTAMP)
         ON CONFLICT(track_id) DO UPDATE SET
            release_id = excluded.release_id,
            status = excluded.status,
            resolution_route = excluded.resolution_route,
            reason_code = excluded.reason_code,
            provider = excluded.provider,
            matched_recording_id = excluded.matched_recording_id,
            confidence = excluded.confidence,
            proposal_json = excluded.proposal_json,
            attempt_count = CASE WHEN excluded.status = 'pending' AND enrichment_track_state.status = 'pending' THEN enrichment_track_state.attempt_count ELSE 0 END,
            next_retry_at = CASE WHEN excluded.status = 'pending' AND enrichment_track_state.status = 'pending' THEN enrichment_track_state.next_retry_at ELSE 0 END,
            last_error = CASE WHEN excluded.status = 'pending' AND enrichment_track_state.status = 'pending' THEN enrichment_track_state.last_error ELSE excluded.last_error END,
            updated_at = CURRENT_TIMESTAMP",
        params![
            track_id,
            release_id,
            status,
            resolution_route,
            reason_code,
            provider,
            matched_recording_id,
            confidence,
            proposal_json,
            last_error
        ],
    );
}

fn sync_release_track_states_after_album(
    tx: &rusqlite::Transaction<'_>,
    release_id: &str,
    local: &LocalAlbum,
    eval: &super::matcher::MatchEvaluation,
    prov_opt: Option<&str>,
    moves: &mut super::outcomes::Transfers,
) {
    let rows: Vec<(String, String)> = {
        let Ok(mut stmt) = tx.prepare(
            "SELECT t.id, COALESCE(NULLIF(TRIM(ov.value_text), ''), TRIM(t.artist_credit), '')
             FROM tracks t
             LEFT JOIN metadata_overlays ov
                 ON ov.entity_type = 'track'
                AND ov.entity_id = t.id
                AND ov.field_name = 'track_artist'
             WHERE t.release_id = ?1 AND t.is_online != 0",
        ) else {
            return;
        };
        let Ok(mapped) = stmt.query_map(params![release_id], |r| Ok((r.get(0)?, r.get(1)?))) else {
            return;
        };
        mapped.filter_map(Result::ok).collect()
    };

    let track_prop_map: HashMap<&str, &TrackProposal> = eval
        .proposal
        .as_ref()
        .map(|p| {
            p.tracks
                .iter()
                .map(|tp| (tp.local_track_id.as_str(), tp))
                .collect()
        })
        .unwrap_or_default();

    for (tid, eff_artist) in rows {
        let locked = local.album_locked
            || is_entity_or_field_user_locked(tx, "track", &tid, "track_artist").unwrap_or(false);
        if locked {
            upsert_track_state(
                tx,
                &tid,
                release_id,
                "user_locked",
                "album_pair",
                None,
                None,
                None,
                None,
                None,
                None,
            );
            continue;
        }

        if !is_defective_copied_artist(&eff_artist, &local.title, None) {
            let tp_opt = track_prop_map.get(tid.as_str()).copied();
            let auto_by_pair = tp_opt.is_some_and(|tp| {
                tp.auto_apply_fields.iter().any(|f| f == "track_artist")
            });
            if auto_by_pair {
                upsert_track_state(
                    tx,
                    &tid,
                    release_id,
                    "resolved_auto",
                    "album_pair",
                    None,
                    prov_opt,
                    tp_opt.and_then(|tp| tp.matched_recording_id.as_deref()),
                    Some((1.0 - eval.effective_distance).clamp(0.0, 1.0)),
                    None,
                    None,
                );
            } else {
                // Track already had a known artist; clear stale non-resolved queue state
                // without inflating trackArtistsAutoApplied / resolvedByRoute.album_pair.
                let _ = tx.execute(
                    "DELETE FROM enrichment_track_state
                     WHERE track_id = ?1
                       AND status IN ('pending', 'needs_review', 'no_match', 'failed')",
                    params![tid],
                );
            }
        } else if tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_track_state WHERE track_id=?1 AND status='needs_review' AND next_retry_at>0 AND resolution_route<>'album_pair')",[&tid],|r|r.get::<_,bool>(0)).unwrap_or(false) {
            moves.pending_tracks.insert(tid.clone());
            // An independent track review remains visible until its own
            // corroboration completes (or album matching actually applies).
            continue;
        } else if let Some(tp) = track_prop_map
            .get(tid.as_str())
            .copied()
            .filter(|tp| tp.review_fields.iter().any(|f| f == "track_artist"))
        {
            let tp_json = serde_json::to_string(tp).ok();
            let conf = Some((1.0 - tp.track_distance).clamp(0.0, 1.0));
            upsert_track_state(
                tx,
                &tid,
                release_id,
                "needs_review",
                "album_pair",
                tp.review_reason.as_deref(),
                prov_opt,
                tp.matched_recording_id.as_deref(),
                conf,
                tp_json.as_deref(),
                None,
            );
        } else {
            moves.pending_tracks.insert(tid.clone());
            upsert_track_state(
                tx,
                &tid,
                release_id,
                "pending",
                "album_pair",
                None,
                None,
                None,
                None,
                None,
                None,
            );
        }
    }
}

const ACOUSTID_MIN_SCORE: f64 = 0.85;
const ACOUSTID_STRICT_AUTO_SCORE: f64 = 0.95;
const ACOUSTID_MAX_DURATION_DELTA_SECS: f64 = 5.0;
const ACOUSTID_POSITIVE_CACHE_TTL_SECS: i64 = 30 * 86_400;
const ACOUSTID_NEGATIVE_CACHE_TTL_SECS: i64 = 7 * 86_400;

fn is_valid_cached_fingerprint(fp: &str) -> bool {
    let trimmed = fp.trim();
    !trimmed.is_empty() && trimmed != "ERROR_UNREADABLE" && trimmed != "UNSUPPORTED_DSD"
}

enum LocalFingerprintResult {
    Ok(String, i32),
    Cancelled,
    UnsupportedDsd,
    Failed(String),
}

#[cfg(feature = "bundled-sqlite")]
fn generate_local_fingerprint(
    path: &Path,
    max_duration_secs: u32,
    gate: &EnrichmentIdleGate,
) -> LocalFingerprintResult {
    match crate::fingerprint::generate_fingerprint_cancellable(path, max_duration_secs, || {
        !gate.is_idle_now()
    }) {
        Ok((fp, dur)) => LocalFingerprintResult::Ok(fp, dur),
        Err(crate::fingerprint::FingerprintError::Cancelled) => LocalFingerprintResult::Cancelled,
        Err(crate::fingerprint::FingerprintError::UnsupportedDsd) => {
            LocalFingerprintResult::UnsupportedDsd
        }
        Err(crate::fingerprint::FingerprintError::Io(msg))
        | Err(crate::fingerprint::FingerprintError::Decode(msg)) => {
            LocalFingerprintResult::Failed(msg)
        }
    }
}

#[cfg(not(feature = "bundled-sqlite"))]
fn generate_local_fingerprint(
    _path: &Path,
    _max_duration_secs: u32,
    _gate: &EnrichmentIdleGate,
) -> LocalFingerprintResult {
    LocalFingerprintResult::Failed("Fingerprinting feature not enabled in this build".into())
}

enum AcoustIdFallbackOutcome {
    Aborted,
    Deferred,
    Decision(TrackResolutionDecision),
    TerminalState {
        status: &'static str,
        reason_code: &'static str,
        last_error: Option<String>,
    },
}

/// Publish an existing reviewable decision without consuming sibling jobs or
/// clearing their retry. The scheduler treats a review row with a positive
/// deadline as still investigable; ordinary terminal review rows remain idle.
fn publish_track_review_retry(
    conn:&mut Connection, gate:&EnrichmentIdleGate, track_id:&str,release_id:&str,
    signature:&str, revision:&(String,i64),decision:&TrackResolutionDecision,
    reason:&str, restriction:Option<Duration>,
)->bool {
    if decision.outcome!=TrackResolutionOutcome::NeedsReview || !gate.is_idle_now(){return false;}
    let Ok(proposal)=serde_json::to_string(decision) else {return false;};
    let now=epoch_secs();
    let attempts=conn.query_row("SELECT attempt_count FROM enrichment_track_state WHERE track_id=?1",[track_id],|r|r.get::<_,i64>(0)).unwrap_or(0);
    let fallback=compute_transient_defer_secs(attempts,restriction,true).unwrap_or(60);
    let Ok(child_due)=super::schedule::next_track_provider_retry(conn,track_id,signature) else {return false;};
    let mut due=child_due.map(|d|d.max(now+1)).unwrap_or(now+fallback+retry_jitter(track_id,fallback));
    let remaining=super::schedule::EXPENSIVE_IDLE_MS.saturating_sub(gate.continuous_idle_ms()).div_ceil(1000) as i64;
    if gate.gates.is_deep_pass() && remaining>0 {due=due.min(now+remaining);}
    let Ok(tx)=conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) else {return false;};
    if !gate.is_idle_now() || enrichment_evidence_revision(&tx,release_id).ok().as_ref()!=Some(revision)
        || is_entity_or_field_user_locked(&tx,"release",release_id,"*").unwrap_or(true)
        || is_entity_or_field_user_locked(&tx,"track",track_id,"track_artist").unwrap_or(true) {return false;}
    if !matches!(tx.execute("UPDATE enrichment_track_state SET status='needs_review',resolution_route=?2,reason_code=?3,provider=?4,matched_recording_id=?5,confidence=?6,proposal_json=?7,next_retry_at=?8,last_error=?9,updated_at=CURRENT_TIMESTAMP WHERE track_id=?1 AND status IN ('pending','needs_review')",params![track_id,decision.resolution_route,decision.reason_code,decision.provider,decision.matched_recording_id,decision.confidence,proposal,due,reason]),Ok(1)) {return false;}
    if mark_curate_queue_projection_stale(&tx,release_id).is_err() || tx.commit().is_err(){return false;}
    if gate.is_idle_now(){gate.push_event("enrichment.updated",json!({"releaseId":release_id,"trackId":track_id,"trackStatus":"needs_review","appliedOverlay":false}));}
    true
}

fn defer_track_transient(
    conn: &Connection,
    track_id: &str,
    signature: &str,
    err_msg: &str,
    retry_delay: Option<Duration>,
    any_provider_succeeded: bool,
) -> bool {
    let attempts: i64 = conn
        .query_row(
            "SELECT attempt_count FROM enrichment_track_state WHERE track_id = ?1",
            params![track_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if let Some(delay) =
        compute_transient_defer_secs(attempts, retry_delay, any_provider_succeeded)
    {
        let now = epoch_secs();
        let next_retry = super::schedule::next_track_provider_retry(conn,track_id,signature).ok().flatten()
            .map(|due|due.max(now+1)).unwrap_or_else(||now + delay + retry_jitter(track_id, delay));
        let _ = conn.execute(
            "UPDATE enrichment_track_state
             SET attempt_count = ?2, next_retry_at = ?3, last_error = ?4, updated_at = CURRENT_TIMESTAMP
             WHERE track_id = ?1",
            params![track_id, attempts + 1, next_retry, err_msg],
        );
        return true;
    }
    false
}

fn store_acoustid_cache(
    conn: &Connection,
    fingerprint: &str,
    duration_secs: i32,
    results: &[(f64, Vec<RecordingCandidate>)],
) {
    let has_usable = results
        .iter()
        .any(|(score, recs)| *score >= ACOUSTID_MIN_SCORE && !recs.is_empty());
    let (status, ttl) = if has_usable {
        ("matched", ACOUSTID_POSITIVE_CACHE_TTL_SECS)
    } else {
        ("no_match", ACOUSTID_NEGATIVE_CACHE_TTL_SECS)
    };
    let top_rec = results.iter().find_map(|(score, recs)| {
        recs.first().map(|rec| (*score, rec))
    });
    let mbid = top_rec.map(|(_, r)| r.recording_id.as_str());
    let canonical_title = top_rec
        .map(|(_, r)| r.title.trim())
        .filter(|s| !s.is_empty());
    let top_score = top_rec.map(|(s, _)| s);
    let recordings_json = serde_json::to_string(results).ok();
    let expires_at = epoch_secs() + ttl;
    let _ = conn.execute(
        "INSERT OR REPLACE INTO acoustid_cache
            (fingerprint, duration, mbid, canonical_title, canonical_year, score, status, recordings_json, expires_at, resolved_at)
         VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7, ?8, CURRENT_TIMESTAMP)",
        params![
            fingerprint,
            duration_secs.max(1),
            mbid,
            canonical_title,
            top_score,
            status,
            recordings_json,
            expires_at
        ],
    );
}

fn evaluate_acoustid_candidates(
    surviving: Vec<(f64, RecordingCandidate)>,
    strict_holdout: bool,
) -> TrackResolutionDecision {
    if surviving.is_empty() {
        return TrackResolutionDecision {
            outcome: TrackResolutionOutcome::NoMatch,
            resolution_route: "acoustid".to_string(),
            reason_code: Some("acoustid_no_match".to_string()),
            provider: None,
            matched_recording_id: None,
            proposed_artist: None,
            artist_provenance: CreditProvenance::Missing,
            structured_credits: Vec::new(),
            confidence: 0.0,
            wikimedia_credit: None,
            qwen_credit: None,
        };
    }

    let mut groups: BTreeMap<String, Vec<(f64, RecordingCandidate)>> = BTreeMap::new();
    for (score, rec) in surviving {
        let norm_artist = crate::db::DbOperations::normalize_artist_alias(&rec.artist);
        if norm_artist.is_empty() {
            continue;
        }
        groups.entry(norm_artist).or_default().push((score, rec));
    }

    if groups.is_empty() {
        return TrackResolutionDecision {
            outcome: TrackResolutionOutcome::NoMatch,
            resolution_route: "acoustid".to_string(),
            reason_code: Some("acoustid_no_match".to_string()),
            provider: None,
            matched_recording_id: None,
            proposed_artist: None,
            artist_provenance: CreditProvenance::Missing,
            structured_credits: Vec::new(),
            confidence: 0.0,
            wikimedia_credit: None,
            qwen_credit: None,
        };
    }

    if groups.len() > 1 {
        let (best_score, rep) = groups
            .into_values()
            .max_by(|a, b| {
                let sa = a.iter().map(|(s, _)| *s).fold(0.0f64, f64::max);
                let sb = b.iter().map(|(s, _)| *s).fold(0.0f64, f64::max);
                a.len()
                    .cmp(&b.len())
                    .then_with(|| sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal))
            })
            .and_then(|v| {
                v.into_iter().max_by(|a, b| {
                    a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)
                })
            })
            .unwrap();
        return TrackResolutionDecision {
            outcome: TrackResolutionOutcome::NeedsReview,
            resolution_route: "acoustid".to_string(),
            reason_code: Some("acoustid_ambiguous".to_string()),
            provider: Some("acoustid".to_string()),
            matched_recording_id: Some(rep.recording_id),
            proposed_artist: Some(rep.artist),
            artist_provenance: rep.artist_provenance,
            structured_credits: rep.structured_credits,
            confidence: best_score,
            wikimedia_credit: None,
            qwen_credit: None,
        };
    }

    let group = groups.into_values().next().unwrap();
    let (best_score, rep) = group
        .into_iter()
        .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap();

    let (outcome, reason_code) = if !strict_holdout || best_score >= ACOUSTID_STRICT_AUTO_SCORE {
        (TrackResolutionOutcome::ResolvedAuto, None)
    } else {
        (
            TrackResolutionOutcome::NeedsReview,
            Some("acoustid_review_required".to_string()),
        )
    };

    TrackResolutionDecision {
        outcome,
        resolution_route: "acoustid".to_string(),
        reason_code,
        provider: Some("acoustid".to_string()),
        matched_recording_id: Some(rep.recording_id),
        proposed_artist: Some(rep.artist),
        artist_provenance: rep.artist_provenance,
        structured_credits: rep.structured_credits,
        confidence: best_score,
        wikimedia_credit: None,
        qwen_credit: None,
    }
}

async fn resolve_track_via_acoustid(
    moves:&mut super::outcomes::Transfers,
    conn: &mut Connection,
    track_id: &str,
    release_id: &str,
    signature: &str,
    revision: &(String,i64),
    local_track: &LocalTrack,
    providers: &[Arc<dyn MetadataProvider>],
    acoustid_client: Option<&Arc<dyn AcoustIdClient>>,
    gate: &EnrichmentIdleGate,
    strict_holdout: bool,
    data_dir: Option<&Path>,
) -> AcoustIdFallbackOutcome {
    let track_media: Option<(String, String, f64, Option<String>)> = conn
        .query_row(
            "SELECT file_path, format, duration_secs, acoustid_fingerprint
             FROM tracks
             WHERE id = ?1 AND is_online != 0",
            params![track_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .unwrap_or(None);

    let Some((file_path, format, track_duration_secs, cached_fp_opt)) = track_media else {
        return AcoustIdFallbackOutcome::Aborted;
    };

    let is_dsd = crate::scanner::dsd::is_dsd_path(Path::new(&file_path))
        || matches!(
            format.trim().to_ascii_uppercase().as_str(),
            "DSF" | "DFF" | "DSDIFF"
        );
    if is_dsd {
        return AcoustIdFallbackOutcome::TerminalState {
            status: "unsupported_format",
            reason_code: "unsupported_dsd_fingerprint",
            last_error: None,
        };
    }

    let Some(api_key) = resolve_acoustid_api_key(conn, data_dir) else {
        return AcoustIdFallbackOutcome::TerminalState {
            status: "no_match",
            reason_code: "acoustid_unconfigured",
            last_error: None,
        };
    };

    match super::schema::acoustid_credential_rejected(conn, &api_key) {
        Ok(true) => return AcoustIdFallbackOutcome::TerminalState { status: "needs_review", reason_code: "acoustid_invalid_credentials", last_error: None },
        Ok(false) => {},
        Err(_) => return AcoustIdFallbackOutcome::Aborted,
    }
    fn fingerprint_digest(fp:&str)->String { use sha2::{Digest,Sha256}; format!("{:x}",Sha256::digest(fp.as_bytes())) }
    let (fp, fp_dur) = if let Some(existing_fp) = cached_fp_opt
        .as_deref()
        .map(str::trim)
        .filter(|s| is_valid_cached_fingerprint(s))
    {
        (
            existing_fp.to_string(),
            conn.query_row("SELECT duration_secs FROM enrichment_fingerprint_input WHERE track_id=?1 AND fingerprint_digest=?2",params![track_id,fingerprint_digest(existing_fp)],|r|r.get::<_,i32>(0)).optional().ok().flatten().unwrap_or_else(||track_duration_secs.round().max(1.0) as i32),
        )
    } else {
        if !gate.is_idle_now() {
            return AcoustIdFallbackOutcome::Aborted;
        }
        match generate_local_fingerprint(Path::new(&file_path), 120, gate) {
            LocalFingerprintResult::Ok(new_fp, new_dur) => {
                if !gate.is_idle_now() || enrichment_evidence_revision(conn, release_id).ok().as_ref()!=Some(revision) {
                    return AcoustIdFallbackOutcome::Aborted;
                }
                let dur = if track_duration_secs.is_finite() && track_duration_secs > 0.0 {
                    track_duration_secs.round().max(1.0) as i32
                } else { new_dur.max(1) };
                let Ok(tx)=conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) else {return AcoustIdFallbackOutcome::Aborted;};
                if !gate.is_idle_now() || enrichment_evidence_revision(&tx,release_id).ok().as_ref()!=Some(revision) {return AcoustIdFallbackOutcome::Aborted;}
                if tx.execute("UPDATE tracks SET acoustid_fingerprint=?2 WHERE id=?1",params![track_id,new_fp]).is_err()
                    || tx.execute("INSERT INTO enrichment_fingerprint_input(track_id,fingerprint_digest,duration_secs) VALUES(?1,?2,?3) ON CONFLICT(track_id) DO UPDATE SET fingerprint_digest=excluded.fingerprint_digest,duration_secs=excluded.duration_secs",params![track_id,fingerprint_digest(&new_fp),dur]).is_err()
                    || tx.commit().is_err() {return AcoustIdFallbackOutcome::Aborted;}
                (new_fp, dur)
            }
            LocalFingerprintResult::Cancelled => return AcoustIdFallbackOutcome::Aborted,
            LocalFingerprintResult::UnsupportedDsd => {
                return AcoustIdFallbackOutcome::TerminalState {
                    status: "unsupported_format",
                    reason_code: "unsupported_dsd_fingerprint",
                    last_error: None,
                };
            }
            LocalFingerprintResult::Failed(msg) => {
                if !gate.is_idle_now() || enrichment_evidence_revision(conn, release_id).ok().as_ref()!=Some(revision) {return AcoustIdFallbackOutcome::Aborted;}
                let _ = conn.execute(
                    "UPDATE tracks SET acoustid_fingerprint = 'ERROR_UNREADABLE' WHERE id = ?1",
                    params![track_id],
                );
                return AcoustIdFallbackOutcome::TerminalState {
                    status: "failed",
                    reason_code: "fingerprint_decode_error",
                    last_error: Some(msg),
                };
            }
        }
    };

    let now_ts = epoch_secs();
    let cached_row: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT status, recordings_json
             FROM acoustid_cache
             WHERE fingerprint = ?1 AND expires_at > ?2",
            params![fp, now_ts],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .unwrap_or(None);

    // A corrupt cache payload is unavailable evidence, not a confirmed miss.
    let cached_results = cached_row.and_then(|(status, payload)| {
        if status == "no_match" { Some(Vec::new()) }
        else { payload.and_then(|raw| serde_json::from_str::<Vec<(f64, Vec<RecordingCandidate>)>>(&raw).ok()) }
    });
    let fingerprint_signature = {
        format!("{signature}:{}:{fp_dur}",fingerprint_digest(&fp))
    };
    let raw_results: Vec<(f64, Vec<RecordingCandidate>)> = if let Some(results) = cached_results {
        results
    } else {
        let Some(client) = acoustid_client else {
            return AcoustIdFallbackOutcome::TerminalState {
                status: "no_match",
                reason_code: "acoustid_unconfigured",
                last_error: None,
            };
        };
        if !gate.is_idle_now() {
            return AcoustIdFallbackOutcome::Aborted;
        }
        match scheduled_recording_search(conn,gate,release_id,track_id,"acoustid","fingerprint_lookup",&fingerprint_signature,revision,async {client.lookup_fingerprint(&api_key, fp_dur, &fp, gate.cancel_notify()).await}).await
        {
            Ok(results) => {
                if !gate.is_idle_now() { return AcoustIdFallbackOutcome::Aborted; }
                store_acoustid_cache(conn, &fp, fp_dur, &results);
                results
            }
            Err(ProviderError::Cancelled) => return AcoustIdFallbackOutcome::Aborted,
            Err(ProviderError::NotFound) => {
                if !gate.is_idle_now() { return AcoustIdFallbackOutcome::Aborted; }
                store_acoustid_cache(conn, &fp, fp_dur, &[]);
                Vec::new()
            }
            Err(ProviderError::RetryLater(d)) | Err(ProviderError::CircuitOpen(d)) => {
                let err_msg = format!("rate/breaker deferred {}s", d.as_secs());
                if defer_track_transient(conn, track_id, signature, &err_msg, Some(d), false) {
                    return AcoustIdFallbackOutcome::Deferred;
                }
                return AcoustIdFallbackOutcome::TerminalState {
                    status: "no_match",
                    reason_code: "transient_exhausted",
                    last_error: Some(err_msg),
                };
            }
            Err(ProviderError::InvalidCredentials) => {
                if !gate.is_idle_now() || super::schema::reject_acoustid_credential(conn, &api_key).is_err() { return AcoustIdFallbackOutcome::Aborted; }
                return AcoustIdFallbackOutcome::TerminalState { status: "needs_review", reason_code: "acoustid_invalid_credentials", last_error: None };
            }
            Err(ProviderError::Transient(msg)) => {
                if defer_track_transient(conn, track_id, signature, &msg, None, false) {
                    return AcoustIdFallbackOutcome::Deferred;
                }
                return AcoustIdFallbackOutcome::TerminalState {
                    status: "no_match",
                    reason_code: "transient_exhausted",
                    last_error: Some(msg),
                };
            }
        }
    };

    let local_dur = if local_track.duration_secs > 0.0 {
        local_track.duration_secs
    } else {
        fp_dur as f64
    };

    let mut candidate_pairs: Vec<(f64, RecordingCandidate)> = Vec::new();
    for (score, recs) in raw_results {
        if score < ACOUSTID_MIN_SCORE {
            continue;
        }
        for rec in recs {
            let dur_ok = rec.duration_secs.is_none_or(|cd| {
                cd <= 0.0
                    || local_dur <= 0.0
                    || (local_dur - cd).abs() <= ACOUSTID_MAX_DURATION_DELTA_SECS
            });
            if dur_ok {
                candidate_pairs.push((score, rec));
            }
        }
    }

    if candidate_pairs.is_empty() {
        return AcoustIdFallbackOutcome::Decision(evaluate_acoustid_candidates(
            Vec::new(),
            strict_holdout,
        ));
    }

    // Hydrate top recording MBIDs when artist credits or duration are missing
    let mut hydrated_map: HashMap<String, RecordingCandidate> = HashMap::new();
    let mut hydration_transient: Option<(String, Option<Duration>)> = None;
    let mut any_hydration_succeeded = false;
    let mut hydrated_attempts = 0usize;

    for (_, rec) in &candidate_pairs {
        if hydrated_attempts >= 3 {
            break;
        }
        let needs_hydration = is_missing_track_artist(&rec.artist)
            || rec.structured_credits.is_empty()
            || rec.duration_secs.is_none();
        if !needs_hydration
            || !crate::scanner::media::is_valid_uuid(&rec.recording_id)
            || hydrated_map.contains_key(&rec.recording_id)
        {
            continue;
        }
        hydrated_attempts += 1;
        for provider in providers {
            if !provider.supports_recording_id_lookup() { continue; }
            if !gate.is_idle_now() {
                return AcoustIdFallbackOutcome::Aborted;
            }
            let hydration_signature = format!("{fingerprint_signature}:{}",rec.recording_id);
            // Three stable slots per track; each recording has its own evidence signature.
            let strategy = format!("fingerprint_hydrate_{hydrated_attempts}");
            moves.visit(track_id,"track_artist",provider.name());
            match scheduled_recording_search(conn,gate,release_id,track_id,provider.name(),&strategy,&hydration_signature,revision,async { provider.lookup_recording_by_id(&rec.recording_id,gate.cancel_notify()).await.map(|recording|recording.into_iter().collect()) }).await.map(|candidates|candidates.into_iter().next())
            {
                Ok(Some(hydrated)) => {
                    any_hydration_succeeded = true;
                    hydrated_map.insert(rec.recording_id.clone(), hydrated);
                    break;
                }
                Ok(None) => {
                    any_hydration_succeeded = true;
                }
                Err(ProviderError::Cancelled) => return AcoustIdFallbackOutcome::Aborted,
                Err(ProviderError::NotFound) => {
                    any_hydration_succeeded = true;
                }
                Err(ProviderError::RetryLater(d)) | Err(ProviderError::CircuitOpen(d)) => {
                    hydration_transient =
                        Some((format!("rate/breaker deferred {}s", d.as_secs()), Some(d)));
                }
                Err(ProviderError::InvalidCredentials) => { hydration_transient = Some(("invalid provider credentials".into(), None)); }
                Err(ProviderError::Transient(msg)) => {
                    hydration_transient = Some((msg, None));
                }
            }
        }
    }

    let mut surviving: Vec<(f64, RecordingCandidate)> = Vec::new();
    for (score, mut rec) in candidate_pairs {
        if let Some(h) = hydrated_map.get(&rec.recording_id) {
            if !h.title.is_empty() {
                rec.title = h.title.clone();
            }
            if !is_missing_track_artist(&h.artist) {
                rec.artist = h.artist.clone();
                rec.artist_provenance = h.artist_provenance;
            }
            if !h.structured_credits.is_empty() {
                rec.structured_credits = h.structured_credits.clone();
            }
            if h.duration_secs.is_some() {
                rec.duration_secs = h.duration_secs;
            }
            if !h.release_titles.is_empty() {
                rec.release_titles = h.release_titles.clone();
            }
        }

        let dur_ok = rec.duration_secs.is_none_or(|cd| {
            cd <= 0.0
                || local_dur <= 0.0
                || (local_dur - cd).abs() <= ACOUSTID_MAX_DURATION_DELTA_SECS
        });
        let artist_ok = !is_missing_track_artist(&rec.artist)
            && !matches!(
                rec.artist_provenance,
                CreditProvenance::ReleaseInferred | CreditProvenance::Missing
            );
        if dur_ok && artist_ok {
            surviving.push((score, rec));
        }
    }

    if surviving.is_empty() {
        if let Some((err_msg, retry_delay)) = hydration_transient {
            if defer_track_transient(conn, track_id, signature, &err_msg, retry_delay, any_hydration_succeeded)
            {
                return AcoustIdFallbackOutcome::Deferred;
            }
            return AcoustIdFallbackOutcome::TerminalState {
                status: "no_match",
                reason_code: "transient_exhausted",
                last_error: Some(err_msg),
            };
        }
    }

    AcoustIdFallbackOutcome::Decision(evaluate_acoustid_candidates(surviving, strict_holdout))
}

pub async fn process_track_artist_resolution(
    conn: &mut Connection,
    track_id: &str,
    release_id: &str,
    providers: &[Arc<dyn MetadataProvider>],
    gate: &EnrichmentIdleGate,
    strict_holdout: bool,
) -> bool {
    process_track_artist_resolution_with_acoustid(
        conn,
        track_id,
        release_id,
        providers,
        None,
        gate,
        strict_holdout,
        None,
    )
    .await
}

async fn scheduled_recording_search<T,F>(conn:&mut Connection,gate:&EnrichmentIdleGate,release_id:&str,track_id:&str,provider:&str,strategy:&str,signature:&str,revision:&(String,i64),future:F)->Result<Vec<T>,ProviderError>
where T:serde::Serialize+serde::de::DeserializeOwned, F:std::future::Future<Output=Result<Vec<T>,ProviderError>> {
    scheduled_strategy(conn,gate,None,release_id,track_id,"track_artist",provider,strategy,signature,revision,future).await
}

async fn scheduled_strategy<T,F>(conn:&mut Connection,gate:&EnrichmentIdleGate,moves:Option<&mut super::outcomes::Transfers>,release_id:&str,track_id:&str,field:&str,provider:&str,strategy:&str,signature:&str,revision:&(String,i64),future:F)->Result<Vec<T>,ProviderError>
where T:serde::Serialize+serde::de::DeserializeOwned, F:std::future::Future<Output=Result<Vec<T>,ProviderError>> {
    if !gate.gates.is_deep_pass() && !gate.gates.is_quick_pass(){return future.await;}
    let pass=if gate.gates.is_quick_pass() {"quick"} else {"deep"};
    if !gate.is_idle_now(){return Err(ProviderError::Cancelled);}
    match super::schedule::claim_provider_search(conn,release_id,track_id,field,strategy,provider,pass,signature,epoch_secs()) {
        Ok(super::schedule::ProviderAlbumAdmission::Blocked)=>Err(ProviderError::NotFound),
        Ok(super::schedule::ProviderAlbumAdmission::Cached(cached))=>{
            if let Some(m)=moves.filter(|_|pass=="deep"){m.cached.insert(provider.into());}
            Ok(cached)
        },
        Ok(super::schedule::ProviderAlbumAdmission::Deferred(seconds))=>Err(ProviderError::CircuitOpen(Duration::from_secs(seconds as u64))),
        Ok(super::schedule::ProviderAlbumAdmission::Ready(lease))=>{
            gate.gates.set_active_provider_job(Some(lease));
            let result=future.await;
            gate.gates.set_active_provider_job(None);
            if !gate.is_idle_now() || enrichment_evidence_revision(conn,release_id).ok().as_ref()!=Some(revision){gate.abandon_provider(lease);return Err(ProviderError::Cancelled);}
            if !super::schedule::finish_provider_album(conn,lease,epoch_secs(),&result).unwrap_or(false){gate.abandon_provider(lease);return Err(ProviderError::Cancelled);}
            result
        }
        Err(_)=>Err(ProviderError::Cancelled),
    }
}

pub async fn process_track_artist_resolution_with_acoustid(
    conn: &mut Connection,
    track_id: &str,
    release_id: &str,
    providers: &[Arc<dyn MetadataProvider>],
    acoustid_client: Option<&Arc<dyn AcoustIdClient>>,
    gate: &EnrichmentIdleGate,
    strict_holdout: bool,
    data_dir: Option<&Path>,
) -> bool {
    if !gate.is_idle_now() {
        return false;
    }

    let eff_artist: Option<String> = conn
        .query_row(
            "SELECT COALESCE(NULLIF(TRIM(ov.value_text), ''), TRIM(t.artist_credit), '')
             FROM tracks t
             LEFT JOIN metadata_overlays ov
                 ON ov.entity_type = 'track'
                AND ov.entity_id = t.id
                AND ov.field_name = 'track_artist'
             WHERE t.id = ?1 AND t.is_online != 0",
            params![track_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None);

    let Some(eff_artist) = eff_artist else {
        let _ = conn.execute(
            "DELETE FROM enrichment_track_state WHERE track_id = ?1",
            params![track_id],
        );
        return false;
    };

    let route: String = conn
        .query_row(
            "SELECT COALESCE(enrichment_route, 'standard') FROM enrichment_album_state WHERE release_id = ?1",
            params![release_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None)
        .unwrap_or_else(|| "standard".into());

    let local_album = if route == "folder_evidence" {
        let watched_roots = list_watched_root_paths(conn).unwrap_or_default();
        let vocab = build_catalogue_folder_vocabulary(conn).unwrap_or_default();
        match load_local_album_from_folder_evidence(conn, release_id, &watched_roots, &vocab) {
            Ok(Some((loc, _))) => loc,
            _ => {
                let _ = conn.execute(
                    "DELETE FROM enrichment_track_state WHERE track_id = ?1",
                    params![track_id],
                );
                return false;
            }
        }
    } else {
        match load_local_album_for_matching(conn, release_id) {
            Ok(Some(loc)) => loc,
            _ => {
                let _ = conn.execute(
                    "DELETE FROM enrichment_track_state WHERE track_id = ?1",
                    params![track_id],
                );
                return false;
            }
        }
    };

    let Some(local_track) = local_album
        .tracks
        .iter()
        .find(|t| t.track_id == track_id)
        .cloned()
    else {
        let _ = conn.execute(
            "DELETE FROM enrichment_track_state WHERE track_id = ?1",
            params![track_id],
        );
        return false;
    };

    let track_locked = local_album.album_locked
        || local_track.locked_fields.contains("track_artist")
        || is_entity_or_field_user_locked(conn, "track", track_id, "track_artist").unwrap_or(false);
    if track_locked {
        let _ = conn.execute(
            "UPDATE enrichment_track_state SET status = 'user_locked', updated_at = CURRENT_TIMESTAMP WHERE track_id = ?1",
            params![track_id],
        );
        return false;
    }

    if !is_missing_track_artist(&eff_artist) {
        let _ = conn.execute(
            "UPDATE enrichment_track_state SET status = 'resolved_auto', updated_at = CURRENT_TIMESTAMP WHERE track_id = ?1",
            params![track_id],
        );
        return false;
    }

    let Ok(source_revision) = enrichment_evidence_revision(conn, release_id) else { return false; };
    let mut track_moves=super::outcomes::Transfers::default();
    let track_provider_signature=format!("{}:{}:{}:{}",source_revision.0,source_revision.1,route,local_track.mb_recording_id.as_deref().unwrap_or(""));
    let account_retry=|db:&Connection,m:&super::outcomes::Transfers|{
        if gate.is_idle_now() && enrichment_evidence_revision(db,release_id).ok().as_ref()==Some(&source_revision){
            let _=m.finish_track(db,track_id,"pending");
        }
    };
    let mut by_id: Option<RecordingCandidate> = None;
    let mut search_cands: Vec<RecordingCandidate> = Vec::new();
    let mut transient_error: Option<(String, Option<Duration>)> = None;
    let mut any_provider_succeeded = false;
    let album_sig=format!("{}:{}:{}",source_revision.0,source_revision.1,route);
    let saved=|provider,strategy|super::schedule::stage_cache(conn,release_id,provider,strategy,&album_sig,epoch_secs());
    let apple_saved=saved("apple_music","provider_album_lookup").is_some();
    let film_saved=saved("wikimedia","film_soundtrack").and_then(|v|serde_json::from_str::<Vec<super::wikimedia::SoundtrackCredit>>(&v).ok());
    let aligned=saved("qwen","album_alignment").is_some();
    for provider in providers.iter().filter(|p| !p.fingerprint_only() && !(apple_saved && p.name()=="apple_music") && !p.supports_soundtrack_credits() && !p.supports_model_credit_review()) {
        if !gate.is_idle_now() {
            return false;
        }
        if by_id.is_none() && provider.supports_recording_id_lookup() {
            if let Some(mbid) = local_track
                .mb_recording_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                track_moves.visit(track_id,"track_artist",provider.name());
                match scheduled_recording_search(conn,gate,release_id,track_id,provider.name(),"recording_by_id",&track_provider_signature,&source_revision,async { provider.lookup_recording_by_id(mbid,gate.cancel_notify()).await.map(|recording| recording.into_iter().collect()) }).await.map(|candidates|candidates.into_iter().next())
                {
                    Ok(Some(rec)) => {
                        any_provider_succeeded = true;
                        by_id = Some(rec);
                    }
                    Ok(None) => {
                        any_provider_succeeded = true;
                    }
                    Err(ProviderError::Cancelled) => return false,
                    Err(ProviderError::NotFound) => {
                        any_provider_succeeded = true;
                    }
                    Err(ProviderError::RetryLater(d)) | Err(ProviderError::CircuitOpen(d)) => {
                        transient_error =
                            Some((format!("rate/breaker deferred {}s", d.as_secs()), Some(d)));
                    }
                    Err(ProviderError::InvalidCredentials) => { transient_error = Some(("invalid provider credentials".into(), None)); }
                    Err(ProviderError::Transient(msg)) => {
                        transient_error = Some((msg, None));
                    }
                }
            }
        }

        let by_id_has_explicit_artist = by_id
            .as_ref()
            .is_some_and(|rec| !is_missing_track_artist(&rec.artist));
        if provider.supports_recording_search() && !by_id_has_explicit_artist && !is_placeholder_value(&local_track.title) {
            if !gate.is_idle_now() {
                return false;
            }
            // A compilation's own identity stays intact. The source movie
            // constrains the recording search only.
            let album_hint = local_track.original_album.as_deref()
                .filter(|title| !is_placeholder_value(title))
                .filter(|_| local_track.is_compilation || local_album.is_compilation)
                .or_else(|| (!is_placeholder_value(&local_album.title)).then_some(local_album.title.as_str()));
            let artist_hint = (!is_placeholder_value(&local_album.artist)
                && !is_va_artist(&local_album.artist))
            .then_some(local_album.artist.as_str());
            track_moves.visit(track_id,"track_artist",provider.name());
            match scheduled_recording_search(conn,gate,release_id,track_id,provider.name(),"recording_search",&track_provider_signature,&source_revision,async {provider.search_recordings_by_evidence(&local_track.title,album_hint,artist_hint,local_track.duration_secs,gate.cancel_notify()).await}).await
            {
                Ok(cands) => {
                    any_provider_succeeded = true;
                    search_cands.extend(cands);
                }
                Err(ProviderError::Cancelled) => return false,
                Err(ProviderError::NotFound) => {
                    any_provider_succeeded = true;
                }
                Err(ProviderError::RetryLater(d)) | Err(ProviderError::CircuitOpen(d)) => {
                    transient_error =
                        Some((format!("rate/breaker deferred {}s", d.as_secs()), Some(d)));
                }
                Err(ProviderError::InvalidCredentials) => { transient_error = Some(("invalid provider credentials".into(), None)); }
                Err(ProviderError::Transient(msg)) => {
                    transient_error = Some((msg, None));
                }
            }
        }
    }

    if !gate.is_idle_now() {
        return false;
    }

    let wiki = providers.iter().find(|p| p.supports_soundtrack_credits());
    let qwen = providers.iter().find(|p| p.supports_model_credit_review());
    // With evidence fallbacks available, a weak single-provider proposal must
    // remain reviewable until the fallback sequence has been evaluated.
    let mut decision = evaluate_recording_candidates_for_track(
        &local_album, &local_track, by_id.as_ref(), &search_cands,
        strict_holdout || wiki.is_some() || qwen.is_some(),
    );
    let ambiguous_version = super::soundtrack::ambiguous(&local_album,&local_track);
    if ambiguous_version && decision.outcome == TrackResolutionOutcome::ResolvedAuto && decision.resolution_route != "mb_recording_id" {
        decision.outcome = TrackResolutionOutcome::NeedsReview;
        decision.reason_code = Some("duplicate_title_on_release".into());
    }
    let fingerprint_needed = decision.outcome == TrackResolutionOutcome::NoMatch
        || (ambiguous_version && decision.outcome == TrackResolutionOutcome::NeedsReview);
    if gate.gates.is_deep_pass() && !ambiguous_version && decision.outcome != TrackResolutionOutcome::ResolvedAuto
        && !is_placeholder_value(&local_track.title) && !is_placeholder_value(&local_album.title) {
        let mut evidence = Vec::new();
        let mut selected = None;
        let has_film=film_saved.is_some();
        if let Some(rows)=film_saved {
            track_moves.visit(track_id,"track_artist","reuse");
            track_moves.cached.insert("wikimedia".into());
            selected=super::wikimedia::unique_credit(&rows,track_id).cloned().map(|c|("wikimedia",c));
            evidence=rows;
        } else if let Some(provider) = wiki.filter(|_| !local_album.is_compilation && local_album.tracks.len() >= 2) {
            track_moves.visit(track_id,"track_artist",provider.name());
            let result = scheduled_recording_search(conn, gate, release_id, track_id, provider.name(),
                "soundtrack_credits", &track_provider_signature, &source_revision,
                async { provider.lookup_soundtrack_credits(&local_album, gate.cancel_notify()).await }).await;
            match result {
                Ok(credits) => {
                    any_provider_succeeded = true;
                    selected = super::wikimedia::unique_credit(&credits, track_id).cloned().map(|c| ("wikimedia", c));
                    evidence = credits;
                }
                Err(ProviderError::Cancelled) => return false,
                Err(ProviderError::NotFound) => any_provider_succeeded = true,
                Err(ProviderError::RetryLater(d) | ProviderError::CircuitOpen(d)) => {
                    transient_error = Some(("Wikimedia deferred".into(), Some(d)));
                }
                Err(error) => transient_error = Some((format!("Wikimedia: {error:?}"), None)),
            }
        }
        if selected.is_none() {
            if let Some(provider) = qwen.filter(|_| !aligned) {
                evidence.extend(by_id.iter().chain(search_cands.iter())
                    .filter_map(|candidate| super::qwen::recording_evidence(&local_album, &local_track, candidate)));
                if !evidence.iter().any(|row| super::qwen::usable_evidence(&local_track, row)) {
                    if let Some(source) = wiki.filter(|_| !has_film && !local_album.is_compilation && local_album.tracks.len() >= 2) {
                        track_moves.visit(track_id,"track_artist",source.name());
                        let result = scheduled_recording_search(conn, gate, release_id, track_id, source.name(),
                            "soundtrack_targeted_credits", &track_provider_signature, &source_revision,
                            async { source.lookup_targeted_soundtrack_credits(&local_album, &local_track, gate.cancel_notify()).await }).await;
                        match result {
                            Ok(credits) => {
                                any_provider_succeeded = true;
                                selected = super::wikimedia::unique_credit(&credits, track_id).cloned().map(|c| ("wikimedia", c));
                                evidence.extend(credits);
                            }
                            Err(ProviderError::Cancelled) => return false,
                            Err(ProviderError::NotFound) => any_provider_succeeded = true,
                            Err(ProviderError::RetryLater(d) | ProviderError::CircuitOpen(d)) => transient_error = Some(("Targeted Wikimedia lookup deferred".into(), Some(d))),
                            Err(error) => transient_error = Some((format!("Targeted Wikimedia: {error:?}"), None)),
                        }
                    }
                }
                if selected.is_none() && evidence.iter().any(|row| super::qwen::usable_evidence(&local_track, row)) {
                    use sha2::{Digest, Sha256};
                    let signature = format!("{}:{:x}", track_provider_signature, Sha256::digest(serde_json::to_vec(&evidence).unwrap_or_default()));
                    track_moves.visit(track_id,"track_artist",provider.name());
                    let result = scheduled_recording_search(conn, gate, release_id, track_id, provider.name(),
                        "qwen_credit_review", &signature, &source_revision,
                        async { provider.review_track_credits(&local_album, &local_track, &evidence, gate.cancel_notify()).await }).await;
                    match result {
                        Ok(credits) => {
                            any_provider_succeeded = true;
                            selected = super::wikimedia::unique_credit(&credits, track_id).cloned().map(|c| ("qwen", c));
                        }
                        Err(ProviderError::Cancelled) => return false,
                        Err(ProviderError::NotFound) => any_provider_succeeded = true,
                        Err(ProviderError::RetryLater(d) | ProviderError::CircuitOpen(d)) => transient_error = Some(("Qwen deferred".into(), Some(d))),
                        Err(error) => transient_error = Some((format!("Qwen: {error:?}"), None)),
                    }
                }
            }
        }
        if let Some((provider, credit)) = selected {
            let missing_artist =
                is_defective_copied_artist(&local_track.artist, &local_album.title, None);
            let auto_apply = missing_artist && (!super::soundtrack::eligible(&local_album)
                || (provider=="wikimedia" && super::soundtrack::safe_row(&credit)
                    && normalize_alnum_string(&credit.title)==normalize_alnum_string(&local_track.title)))
                && match provider {
                    "wikimedia" => super::soundtrack::safe_row(&credit),
                    "qwen" => {
                        super::matcher::flexible_text_dist(&local_track.title, &credit.title) <= 0.25
                    }
                    _ => false,
                };
            let confidence = match (provider, auto_apply) {
                ("wikimedia", true) => 0.94,
                ("qwen", true) => 0.90,
                ("wikimedia", false) => 0.80,
                _ => 0.72,
            };
            decision = TrackResolutionDecision {
                outcome: if auto_apply {
                    TrackResolutionOutcome::ResolvedAuto
                } else {
                    TrackResolutionOutcome::NeedsReview
                },
                resolution_route: if auto_apply {
                    format!("{provider}_credit_auto")
                } else {
                    format!("{provider}_credit_review")
                },
                reason_code: (!auto_apply).then(|| format!("{provider}_credit_review")),
                provider: Some(provider.into()),
                matched_recording_id: None,
                proposed_artist: Some(credit.artist.clone()),
                artist_provenance: CreditProvenance::ExplicitTrack,
                structured_credits: Vec::new(),
                confidence,
                wikimedia_credit: (provider == "wikimedia").then(|| credit.clone()),
                qwen_credit: (provider == "qwen").then_some(credit),
            };
        }
    }
    // A reviewable proposal is useful immediately, even when another
    // provider or the expensive-idle fingerprint window is unavailable.
    if decision.outcome==TrackResolutionOutcome::NeedsReview {
        if let Some((ref reason,restriction))=transient_error {
            if !publish_track_review_retry(conn,gate,track_id,release_id,&track_provider_signature,&source_revision,&decision,reason,restriction){return false;}
        }
    }

    // A deferred sibling does not prohibit an independent fingerprint attempt.
    // Unscheduled callers retain their prior behavior; the deep worker owns retries.
    if decision.outcome != TrackResolutionOutcome::ResolvedAuto && !gate.gates.is_deep_pass() {
        if let Some((ref err_msg, retry_delay)) = transient_error {
            if defer_track_transient(conn, track_id, &track_provider_signature, err_msg, retry_delay, any_provider_succeeded) { account_retry(conn,&track_moves);return false; }
        }
    }

    if decision.outcome != TrackResolutionOutcome::ResolvedAuto
        && (fingerprint_needed
            || decision.outcome == TrackResolutionOutcome::NoMatch
            || (decision.outcome == TrackResolutionOutcome::NeedsReview
                && transient_error.is_some()
                && gate.gates.is_deep_pass()))
    {
        if gate.gates.is_deep_pass() && gate.continuous_idle_ms() < super::schedule::EXPENSIVE_IDLE_MS {
            let remaining = super::schedule::EXPENSIVE_IDLE_MS.saturating_sub(gate.continuous_idle_ms()).div_ceil(1000) as i64;
            if decision.outcome == TrackResolutionOutcome::NeedsReview && transient_error.is_none() {
                if !publish_track_review_retry(conn, gate, track_id, release_id, &track_provider_signature,
                    &source_revision, &decision, "Waiting for fingerprint evidence", Some(Duration::from_secs(remaining as u64))) {
                    return false;
                }
            }
            let now=epoch_secs();
            let due=super::schedule::next_track_provider_retry(conn,track_id,&track_provider_signature).ok().flatten().map(|d| d.max(now+1).min(now+remaining)).unwrap_or(now+remaining);
            let _ = conn.execute("UPDATE enrichment_track_state SET next_retry_at=?2 WHERE track_id=?1",params![track_id,due]);
            account_retry(conn,&track_moves);return false;
        }
        track_moves.visit(track_id,"track_artist","acoustid");
        match resolve_track_via_acoustid(
            &mut track_moves,
            conn,
            track_id,
            release_id,
            &track_provider_signature,
            &source_revision,
            &local_track,
            providers,
            acoustid_client,
            gate,
            strict_holdout,
            data_dir,
        )
        .await
        {
            AcoustIdFallbackOutcome::Aborted => {
                return false;
            }
            AcoustIdFallbackOutcome::Deferred => {
                account_retry(conn,&track_moves);
                if decision.wikimedia_credit.is_some() || decision.qwen_credit.is_some() {
                    publish_track_review_retry(conn, gate, track_id, release_id, &track_provider_signature,
                        &source_revision, &decision, "Waiting for fingerprint evidence", None);
                }
                return false;
            }
            AcoustIdFallbackOutcome::Decision(mut acoustid_decision) => {
                if acoustid_decision.outcome == TrackResolutionOutcome::ResolvedAuto
                    || decision.outcome == TrackResolutionOutcome::NoMatch
                    || (fingerprint_needed && acoustid_decision.outcome == TrackResolutionOutcome::NeedsReview) {
                    if acoustid_decision.outcome == TrackResolutionOutcome::NeedsReview {
                        acoustid_decision.wikimedia_credit = decision.wikimedia_credit.take();
                        acoustid_decision.qwen_credit = decision.qwen_credit.take();
                    }
                    decision = acoustid_decision;
                }
            }
            AcoustIdFallbackOutcome::TerminalState {
                status,
                reason_code,
                last_error,
            } => {
                if !gate.is_idle_now() { return false; }
                // Preserve a separately sourced review even if fingerprinting
                // is unavailable or inconclusive.
                if decision.wikimedia_credit.is_none() && decision.qwen_credit.is_none() {
                    if let Some((ref err_msg, retry_delay)) = transient_error {
                        defer_track_transient(conn, track_id, &track_provider_signature, err_msg, retry_delay, any_provider_succeeded);
                        account_retry(conn,&track_moves);return false;
                    }
                    if let Ok(tx) = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) {
                        if !gate.is_idle_now() || enrichment_evidence_revision(&tx, release_id).ok().as_ref() != Some(&source_revision) { return false; }
                        upsert_track_state(
                            &tx,
                            track_id,
                            release_id,
                            status,
                            "acoustid",
                            Some(reason_code),
                            None,
                            None,
                            None,
                            None,
                            last_error.as_deref(),
                        );
                        if gate.gates.is_deep_pass() && super::schedule::consume_track_provider_evidence(&tx, track_id, &track_provider_signature, epoch_secs()).is_err() { return false; }
                        if !gate.is_idle_now() || track_moves.finish_track(&tx,track_id,if status=="failed"{"blocked"}else{"unmatched"}).is_err(){return false;}
                        let _ = tx.commit();
                    }
                    return false;
                }
            }
        }
    }

    if decision.outcome != TrackResolutionOutcome::ResolvedAuto {
        if let Some((ref err_msg, retry_delay)) = transient_error {
            if decision.outcome==TrackResolutionOutcome::NeedsReview {
                if !publish_track_review_retry(conn,gate,track_id,release_id,&track_provider_signature,&source_revision,&decision,err_msg,retry_delay){return false;}
            }
            if defer_track_transient(conn, track_id, &track_provider_signature, err_msg, retry_delay, any_provider_succeeded) { account_retry(conn,&track_moves);return false; }
        }
    }
    let sig = compute_release_raw_signature(conn, release_id)
        .ok()
        .flatten()
        .unwrap_or_default();

    let Ok(tx) = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) else {
        return false;
    };

    if !gate.is_idle_now() || enrichment_evidence_revision(&tx, release_id).ok().as_ref() != Some(&source_revision) { return false; }
    let Ok(prior_fields)=super::outcomes::read(&tx,release_id,Some(track_id)) else { return false; };
    if decision.outcome==TrackResolutionOutcome::ResolvedAuto && decision.provider.as_deref()==Some("apple_music")
        && decision.proposed_artist.as_deref().is_some_and(|v|super::soundtrack::singer_risk(&local_album,&local_track,v) || (super::listening::mixed(v) && local_album.language_hint.as_deref().is_some_and(|l|l.eq_ignore_ascii_case("Tamil")) && !super::soundtrack::equivalent_credit(v,&local_track.artist))){
        decision.outcome=TrackResolutionOutcome::NeedsReview;
        decision.reason_code=Some("soundtrack_composer_as_track_artist_suspect".into());
    }
    if decision.outcome==TrackResolutionOutcome::ResolvedAuto {
        if let Some(artist)=decision.proposed_artist.as_deref() {
            if super::listening::track_hold(&tx,release_id,track_id,&local_track.title,artist).unwrap_or(true) {
                decision.outcome=TrackResolutionOutcome::NeedsReview;
                decision.reason_code=Some("duplicate_title_on_release".into());
            }
        }
    }
    let mut applied_overlay = false;
    match decision.outcome {
        TrackResolutionOutcome::ResolvedAuto => {
            if let Some(ref artist_val) = decision
                .proposed_artist
                .as_ref()
                .filter(|s| !is_missing_track_artist(s))
            {
                let still_unlocked = !recovered_field(&tx,track_id,"track_artist",&source_revision)
                    && !is_entity_or_field_user_locked(&tx, "release", release_id, "*")
                    .unwrap_or(true)
                    && !is_entity_or_field_user_locked(&tx, "track", track_id, "track_artist")
                        .unwrap_or(true);
                if still_unlocked {
                    let prov_str = serde_json::to_value(decision.artist_provenance)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_string));
                    let credits_json = (!decision.structured_credits.is_empty())
                        .then(|| serde_json::to_string(&decision.structured_credits).ok())
                        .flatten();
                    let dist = (1.0 - decision.confidence).clamp(0.0, 1.0);
                    let _ = tx.execute(
                        "INSERT INTO metadata_overlays
                            (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, credit_provenance, structured_credits_json, updated_at)
                         VALUES('track', ?1, 'track_artist', ?2, 'auto', ?3, ?4, ?5, 0, ?6, ?7, ?8, CURRENT_TIMESTAMP)
                         ON CONFLICT(entity_type, entity_id, field_name) DO UPDATE SET
                            value_text = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.value_text ELSE excluded.value_text END,
                            origin = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.origin ELSE 'auto' END,
                            provider = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.provider ELSE excluded.provider END,
                            confidence = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.confidence ELSE excluded.confidence END,
                            distance = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.distance ELSE excluded.distance END,
                            credit_provenance = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.credit_provenance ELSE excluded.credit_provenance END,
                            structured_credits_json = CASE WHEN metadata_overlays.origin = 'user' OR metadata_overlays.locked = 1 THEN metadata_overlays.structured_credits_json ELSE excluded.structured_credits_json END,
                            source_signature = excluded.source_signature,
                            updated_at = CURRENT_TIMESTAMP",
                        params![
                            track_id,
                            artist_val,
                            decision.provider.as_deref().unwrap_or("musicbrainz"),
                            decision.confidence,
                            dist,
                            sig,
                            prov_str,
                            credits_json
                        ],
                    );
                    if let Some(ref rec_id) = decision.matched_recording_id {
                        if matches!(decision.provider.as_deref(), Some("musicbrainz" | "acoustid"))
                            && crate::scanner::media::is_valid_uuid(rec_id)
                        {
                            let _ = tx.execute(
                                "UPDATE tracks
                                 SET musicbrainz_recording_id = COALESCE(NULLIF(TRIM(musicbrainz_recording_id), ''), ?2)
                                 WHERE id = ?1",
                                params![track_id, rec_id.to_ascii_lowercase()],
                            );
                        }
                    }
                    applied_overlay = true;
                }
            }
            let prop_json = (decision.wikimedia_credit.is_some() || decision.qwen_credit.is_some())
                .then(|| serde_json::to_string(&decision).ok())
                .flatten();
            upsert_track_state(
                &tx,
                track_id,
                release_id,
                if applied_overlay {
                    "resolved_auto"
                } else {
                    "user_locked"
                },
                &decision.resolution_route,
                None,
                decision.provider.as_deref(),
                decision.matched_recording_id.as_deref(),
                Some(decision.confidence),
                prop_json.as_deref(),
                None,
            );
            if applied_overlay {
                if let Some(credit) = decision
                    .wikimedia_credit
                    .as_ref()
                    .or(decision.qwen_credit.as_ref())
                {
                    if !is_entity_or_field_user_locked(&tx, "release", release_id, "*").unwrap_or(true) {
                        let provider_name = decision.provider.as_deref().unwrap_or("wikimedia");
                        let dist = (1.0 - decision.confidence).clamp(0.0, 1.0);
                        let insert_release_field = |field: &str, value: &str| {
                            if !is_entity_or_field_user_locked(&tx, "release", release_id, field)
                                .unwrap_or(true)
                            {
                                let _ = tx.execute(
                                    "INSERT INTO metadata_overlays
                                        (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, updated_at)
                                     VALUES('release', ?1, ?2, ?3, 'auto', ?4, ?5, ?6, 0, ?7, CURRENT_TIMESTAMP)
                                     ON CONFLICT(entity_type, entity_id, field_name) DO NOTHING",
                                    params![release_id, field, value, provider_name, decision.confidence, dist, sig],
                                );
                            }
                        };
                        if let Some(yr) = credit.release_year {
                            if local_album.year.is_none() {
                                insert_release_field("year", &yr.to_string());
                            }
                        }
                        if let Some(ref comp) = credit.composer {
                            if !is_missing_track_artist(comp) {
                                let existing_composer: String = tx
                                    .query_row(
                                        "SELECT COALESCE(composer_name, '') FROM releases WHERE id = ?1",
                                        params![release_id],
                                        |r| r.get(0),
                                    )
                                    .unwrap_or_default();
                                if is_missing_track_artist(&existing_composer) {
                                    insert_release_field("composer", comp);
                                }
                                if is_missing_track_artist(&local_album.artist) {
                                    insert_release_field("album_artist", comp);
                                }
                            }
                        }
                    }
                }
                let _ = mark_curate_queue_projection_stale(&tx, release_id);
            }
        }
        TrackResolutionOutcome::NeedsReview => {
            if mark_curate_queue_projection_stale(&tx,release_id).is_err(){return false;}
            let prop_json = serde_json::to_string(&decision).ok();
            upsert_track_state(
                &tx,
                track_id,
                release_id,
                "needs_review",
                &decision.resolution_route,
                decision.reason_code.as_deref(),
                decision.provider.as_deref(),
                decision.matched_recording_id.as_deref(),
                Some(decision.confidence),
                prop_json.as_deref(),
                None,
            );
        }
        TrackResolutionOutcome::NoMatch if tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_jobs WHERE track_id=? AND status='blocked' AND evidence_signature=?)", params![track_id,track_provider_signature], |r| r.get::<_,bool>(0)).unwrap_or(false) => {
            upsert_track_state(&tx,track_id,release_id,"failed",&decision.resolution_route,Some("provider_blocked"),None,None,None,None,Some("Research blocked. Check providers and re-enrich."));
        }
        TrackResolutionOutcome::NoMatch => {
            let err_str = transient_error.as_ref().map(|(m, _)| m.as_str());
            let reason = if err_str.is_some() {
                Some("transient_exhausted")
            } else {
                decision.reason_code.as_deref()
            };
            upsert_track_state(
                &tx,
                track_id,
                release_id,
                "no_match",
                &decision.resolution_route,
                reason,
                decision.provider.as_deref(),
                decision.matched_recording_id.as_deref(),
                Some(decision.confidence),
                None,
                err_str,
            );
        }
    }

    if !gate.is_idle_now() || (applied_overlay && super::reconciliation::finish(&tx,release_id,&sig).is_err()){return false;}
    if reconcile_track_effective_credits(&tx, track_id).is_err() {
        return false;
    }
    if gate.gates.is_deep_pass() && super::schedule::consume_track_provider_evidence(&tx,track_id,&track_provider_signature,epoch_secs()).is_err(){return false;}
    track_moves.track_result=Some(match decision.outcome{
        TrackResolutionOutcome::NeedsReview=>"review",
        TrackResolutionOutcome::ResolvedAuto=>"accepted",
        TrackResolutionOutcome::NoMatch if tx.query_row("SELECT status='failed' FROM enrichment_track_state WHERE track_id=?",[track_id],|r|r.get::<_,bool>(0)).unwrap_or(false)=>"blocked",
        TrackResolutionOutcome::NoMatch=>"unmatched",
    });
    if track_moves.is_empty(){track_moves.visit(track_id,"track_artist",decision.provider.as_deref().unwrap_or("tracks"));}
    if !gate.is_idle_now() || super::outcomes::record(&tx,release_id,Some(track_id),"deep",prior_fields,None,track_moves).is_err(){return false;}
    let _=tx.execute("INSERT OR REPLACE INTO enrichment_steps VALUES('deep','tracks',?,?,?,?)",
        params![release_id,track_id,if applied_overlay {"passed"} else {"empty"},epoch_secs()]);

    if tx.commit().is_err() {
        return false;
    }

    if applied_overlay || decision.outcome==TrackResolutionOutcome::NeedsReview {
        gate.push_event(
            "enrichment.updated",
            json!({
                "releaseId": release_id,
                "trackId": track_id,
                "trackStatus": if applied_overlay {"resolved_auto"} else {"needs_review"},
                "appliedOverlay": applied_overlay,
            }),
        );
    }

    applied_overlay
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_runtime::enrichment::matcher::AlbumProposal;

    #[test]
    fn sync_release_track_states_does_not_mark_already_known_tracks_as_resolved_auto() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::schema::initialize_schema(&conn).unwrap();
        ensure_schema(&conn).unwrap();

        conn.execute(
            "INSERT INTO storage_mounts (id, name, mount_path, mount_type, file_system, last_seen_timestamp)
             VALUES ('m1', 'Local', '/music', 'local', 'ext4', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases (id, title, artist_credit, folder_path, folder_name, created_at)
             VALUES ('rel-1', 'Album One', 'A. R. Rahman', '/music/rel-1', 'rel-1', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks (id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, duration_secs, format, sample_rate, bit_depth, channels, is_online, created_at)
             VALUES ('t-known', 'rel-1', 'm1', '/music/rel-1', 'rel-1', '/music/rel-1/01.flac', '01.flac', 1000, 0, 'Track One', 'Hariharan', 'Album One', 1, 240.0, 'FLAC', 44100, 16, 2, 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks (id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, duration_secs, format, sample_rate, bit_depth, channels, is_online, created_at)
             VALUES ('t-auto', 'rel-1', 'm1', '/music/rel-1', 'rel-1', '/music/rel-1/02.flac', '02.flac', 1000, 0, 'Track Two', '', 'Album One', 2, 240.0, 'FLAC', 44100, 16, 2, 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        // Simulate an overlay applied during album_pair for t-auto, and a stale pending row for t-known.
        conn.execute(
            "INSERT INTO metadata_overlays (entity_type, entity_id, field_name, value_text, origin, provider, locked)
             VALUES ('track', 't-auto', 'track_artist', 'Sadhana Sargam', 'auto', 'apple_music', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO enrichment_track_state (track_id, release_id, status, resolution_route)
             VALUES ('t-known', 'rel-1', 'pending', 'album_pair')",
            [],
        )
        .unwrap();

        let local = LocalAlbum {
            release_id: "rel-1".to_string(),
            title: "Album One".to_string(),
            artist: "A. R. Rahman".to_string(),
            year: Some(2000),
            is_compilation: false,
            discs_total: 1,
            locked_release_fields: HashSet::new(),
            album_locked: false,
            tracks: Vec::new(),
            language_hint: None,
            raw_artist_alias: None,
            folder_evidence_mode: false,
            ..Default::default()
        };
        let eval = super::super::matcher::MatchEvaluation {
            outcome: MatchOutcome::AutoApply,
            distance: 0.05,
            effective_distance: 0.05,
            runner_up_distance: None,
            vetoes: Vec::new(),
            proposal: Some(AlbumProposal {
                provider: "apple_music".to_string(),
                external_release_id: "am-1".to_string(),
                album: Some("Album One".to_string()),
                album_artist: Some("A. R. Rahman".to_string()),
                year: Some(2000),
                composer: None,
                genre: None,
                artwork_url: None,
                auto_apply_release_fields: Vec::new(),
                review_release_fields: Vec::new(),
                tracks: vec![
                    TrackProposal { lyricist:None,
                        local_track_id: "t-known".to_string(),
                        candidate_title: "Track One".to_string(),
                        candidate_artist: "Hariharan".to_string(),
                        proposed_title: None,
                        proposed_artist: None,
                        track_distance: 0.02,
                        auto_apply_fields: Vec::new(),
                        review_fields: Vec::new(),
                        matched_recording_id: None,
                        artist_provenance: CreditProvenance::ExplicitTrack,
                        inferred_release_artist: None,
                        structured_credits: Vec::new(),
                        review_reason: None,
                    },
                    TrackProposal { lyricist:None,
                        local_track_id: "t-auto".to_string(),
                        candidate_title: "Track Two".to_string(),
                        candidate_artist: "Sadhana Sargam".to_string(),
                        proposed_title: None,
                        proposed_artist: Some("Sadhana Sargam".to_string()),
                        track_distance: 0.02,
                        auto_apply_fields: vec!["track_artist".to_string()],
                        review_fields: Vec::new(),
                        matched_recording_id: None,
                        artist_provenance: CreditProvenance::ExplicitTrack,
                        inferred_release_artist: None,
                        structured_credits: Vec::new(),
                        review_reason: None,
                    },
                ],
                penalties: BTreeMap::new(),
            }),
        };

        let tx = conn.transaction().unwrap();
        sync_release_track_states_after_album(&tx, "rel-1", &local, &eval, Some("apple_music"), &mut Default::default());
        tx.commit().unwrap();

        let known_row: Option<String> = conn
            .query_row(
                "SELECT status FROM enrichment_track_state WHERE track_id = 't-known'",
                [],
                |r| r.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(
            known_row, None,
            "already-known track must clear stale pending state and not be counted as resolved_auto"
        );

        let auto_row: Option<(String, String)> = conn
            .query_row(
                "SELECT status, resolution_route FROM enrichment_track_state WHERE track_id = 't-auto'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .unwrap();
        assert_eq!(
            auto_row,
            Some(("resolved_auto".to_string(), "album_pair".to_string()))
        );
    }
}
