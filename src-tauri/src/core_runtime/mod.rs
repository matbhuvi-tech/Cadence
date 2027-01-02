//! Tauri-independent headless Core runtime, SQLite catalog projection,
//! strict locked-RAM admission, and 30-second post-playback storage silence.

pub mod artwork_changes;
pub mod audio_export;
pub mod curate;
pub mod doctor;
pub mod dragonfish;
pub mod enrichment;
pub mod migration;
pub mod library;
pub mod platform;
pub mod rec_sync;
pub mod renderer_discovery;
pub mod smb;
pub mod upnp_session;
pub mod upnp_delivery;
#[cfg(feature = "engine-audio")]
pub mod windows_engine;

pub use platform::{
    normalize_linux_getsockopt_sndbuf, normalize_linux_setsockopt_sndbuf, parse_cgroup_limit_bytes,
    parse_cpuset_list, parse_meminfo_bytes, parse_proc_status_cap_ipc_lock,
    parse_zfs_arc_reclaimable_bytes, partition_truenas_cpus, AdmissionError, CgroupMemoryLimits,
    CpuPartition, HostMemoryLimits, LockedBytesArena, LockedTrack, MemoryLocker, PlatformLimits, PlatformProbe,
    SystemMemoryLocker, SystemPlatformProbe, DEFAULT_CONTAINER_HEADROOM_BYTES,
};

#[cfg(feature = "engine-audio")]
pub(crate) use platform::LockedTrackReader;

use crate::core_session::{
    CatalogTrack, CatalogTrackCredit, ErrorCode, ExternalPlaybackInfo, Output, Renderer,
    RendererAction, RendererError, RendererEvent, RunToken, SessionConfig, SessionOwner,
    MAX_MESSAGE_BYTES,
};
use crate::db::AppDb;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

type SharedTrackBuffers = Arc<Mutex<HashMap<String, Weak<LockedTrack>>>>;
use std::time::{Duration, Instant};

/// Mandatory post-playback storage-bus silence window (30 seconds).
pub const COOLDOWN_DURATION: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub struct HeadlessConfig {
    pub db_path: PathBuf,
    pub engine_id: String,
    pub library_id: String,
    pub label: String,
    pub output: Option<Output>,
    pub headroom_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    Database(String),
    SessionInit(ErrorCode),
    TransportNotIdle,
    CooldownActive { remaining_ms: u64 },
    Admission(AdmissionError),
    Closed,
}

struct SharedRenderer<R> {
    inner: Arc<Mutex<R>>,
    admitted_ids: Arc<Mutex<HashSet<String>>>,
}

impl<R> Clone for SharedRenderer<R> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            admitted_ids: Arc::clone(&self.admitted_ids),
        }
    }
}

impl<R: Renderer> Renderer for SharedRenderer<R> {
    fn apply(&mut self, action: &RendererAction) -> Result<(), RendererError> {
        if let RendererAction::Play { entry, .. } = action {
            let admitted = self.admitted_ids.lock().map_err(|_| RendererError::DispatchFailed)?;
            if !admitted.contains(&entry.track_id) {
                return Err(RendererError::DispatchFailed);
            }
        }
        let mut guard = self.inner.lock().map_err(|_| RendererError::DispatchFailed)?;
        guard.apply(action)
    }
}

#[derive(Clone, Debug)]
pub struct DiagnosticsSnapshotOptions {
    pub include_enrichment_audit: bool,
    pub include_doctor: bool,
    pub include_crash_logs: bool,
    pub log_tail_bytes: usize,
}

impl Default for DiagnosticsSnapshotOptions {
    fn default() -> Self {
        Self {
            include_enrichment_audit: false,
            include_doctor: true,
            include_crash_logs: true,
            log_tail_bytes: 64 * 1024,
        }
    }
}

impl DiagnosticsSnapshotOptions {
    fn from_request(parsed: &Value) -> Self {
        let mut opts = Self::default();
        if let Some(v) = parsed.get("includeEnrichmentAudit").and_then(Value::as_bool) {
            opts.include_enrichment_audit = v;
        }
        if let Some(v) = parsed.get("includeDoctor").and_then(Value::as_bool) {
            opts.include_doctor = v;
        }
        if let Some(v) = parsed.get("includeCrashLogs").and_then(Value::as_bool) {
            opts.include_crash_logs = v;
        }
        if let Some(v) = parsed.get("logTailBytes").and_then(Value::as_u64) {
            opts.log_tail_bytes = (v as usize).min(128 * 1024);
        }
        opts
    }
}

pub(crate) enum DiscoveryRequestKind {
    RendererDiscover { request_id: Option<Value> },
    OutputsScan,
}

pub(crate) struct AsyncDiscoveryTask {
    pub kind: DiscoveryRequestKind,
    pub discovery: Box<dyn renderer_discovery::RendererDiscovery>,
}

pub struct HeadlessCoreRuntime<
    R: Renderer,
    P: PlatformProbe = SystemPlatformProbe,
    L: MemoryLocker = SystemMemoryLocker,
> {
    config: HeadlessConfig,
    db: Option<AppDb>,
    renderer: SharedRenderer<R>,
    owner: SessionOwner<SharedRenderer<R>>,
    track_files: HashMap<String, PathBuf>,
    arena: LockedBytesArena<P, L>,
    last_stopped_at: Option<Instant>,
    music_read_only: bool,
    library: Option<library::Library>,
    catalog_extras: HashMap<String, Value>,
    track_index: Vec<(usize, String)>,
    curate_pending: bool,
    curate_worker_active: bool,
    track_db_ids: HashMap<String,String>,
    public_track_ids: HashMap<String,String>,
    renderer_discovery: Option<Box<dyn renderer_discovery::RendererDiscovery>>,
    discovery_in_flight: bool,
    last_discovery_at: Option<Instant>,
    idle_gate: Arc<enrichment::worker::EnrichmentIdleGate>,
    enrichment_gates: Arc<enrichment::gate::GateRegistry>,
    last_enrichment_dirty_version: u64,
    listening_events: Arc<rec_sync::ListeningEventBuffer>,
    started_at: Instant,
}

impl<R: Renderer> HeadlessCoreRuntime<R, SystemPlatformProbe, SystemMemoryLocker> {
    pub fn open(config: HeadlessConfig, renderer: R) -> Result<Self, RuntimeError> {
        Self::open_with_platform(
            config,
            renderer,
            SystemPlatformProbe,
            SystemMemoryLocker,
        )
    }
}

impl<R: Renderer, P: PlatformProbe, L: MemoryLocker> HeadlessCoreRuntime<R, P, L> {
    pub fn open_with_platform(
        config: HeadlessConfig,
        renderer: R,
        probe: P,
        locker: L,
    ) -> Result<Self, RuntimeError> {
        let db = AppDb::new(config.db_path.clone()).map_err(RuntimeError::Database)?;
        {
            let conn = db.conn.lock();
            enrichment::schema::ensure_schema(&conn)
                .map_err(|e| RuntimeError::Database(e.to_string()))?;
            artwork_changes::ensure_schema(&conn)
                .map_err(|e| RuntimeError::Database(e.to_string()))?;
        }
        curate::ensure_schema(&db).map_err(|e| RuntimeError::Database(format!("{e:?}")))?;
        let (catalog, track_files) = load_catalog_projection(&db)?;
        let shared_renderer = SharedRenderer {
            inner: Arc::new(Mutex::new(renderer)),
            admitted_ids: Arc::new(Mutex::new(HashSet::new())),
        };
        let owner = SessionOwner::new(
            SessionConfig {
                engine_id: config.engine_id.clone(),
                library_id: config.library_id.clone(),
                label: config.label.clone(),
                output: config.output.clone(),
            },
            catalog,
            shared_renderer.clone(),
        )
        .map_err(RuntimeError::SessionInit)?;

        let headroom = if config.headroom_bytes == 0 {
            DEFAULT_CONTAINER_HEADROOM_BYTES
        } else {
            config.headroom_bytes
        };

        let track_db_ids=load_track_identifiers(&db,&track_files)?;
        let public_track_ids=track_db_ids.iter().map(|(public,raw)|(raw.clone(),public.clone())).collect();
        let enrichment_gates = Arc::new(enrichment::gate::GateRegistry::new());
        let idle_gate = Arc::new(enrichment::worker::EnrichmentIdleGate::new(Arc::clone(
            &enrichment_gates,
        )));
        // Bound interactive control-listener SQLite lock waits to 250 ms so
        // background write contention cannot stall /healthz or remote commands.
        // Background workers use dedicated connections with a 5000 ms timeout.
        let _ = db.conn.lock().busy_timeout(Duration::from_millis(250));
        Ok(Self {
            config,
            db: Some(db),
            renderer: shared_renderer,
            track_index: build_track_index(owner.catalog_tracks(), &HashMap::new()),
            owner,
            track_files,
            arena: LockedBytesArena::new(probe, locker, headroom),
            last_stopped_at: None,
            music_read_only: true,
            library: None,
            catalog_extras: HashMap::new(),
            curate_pending: false,
            curate_worker_active: false,
            track_db_ids,
            public_track_ids,
            renderer_discovery: None,
            discovery_in_flight: false,
            last_discovery_at: None,
            idle_gate,
            enrichment_gates,
            last_enrichment_dirty_version: 0,
            listening_events: Arc::new(rec_sync::ListeningEventBuffer::new()),
            started_at: Instant::now(),
        })
    }

    pub fn enrichment_idle_gate(&self) -> Arc<enrichment::worker::EnrichmentIdleGate> {
        Arc::clone(&self.idle_gate)
    }

    pub fn listening_events(&self) -> Arc<rec_sync::ListeningEventBuffer> {
        Arc::clone(&self.listening_events)
    }

    pub fn enrichment_gate_registry(&self) -> Arc<enrichment::gate::GateRegistry> {
        Arc::clone(&self.enrichment_gates)
    }

    pub fn set_curate_worker_active(&mut self, active: bool) {
        self.curate_worker_active = active;
    }

    pub fn artwork_dir(&self) -> PathBuf {
        self.config
            .db_path
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .join("artwork")
    }

    pub fn serve_artist_artwork(&self, artist_id: &str) -> Result<(String, String, Vec<u8>), String> {
        let db = self.db.as_ref().ok_or("runtime closed")?;
        enrichment::serve_artist_artwork(db, &self.artwork_dir(), artist_id)
    }

    /// Installs the explicit renderer-discovery backend (`renderer.discover`).
    /// Without one the operation reports `discovery_unavailable`.
    pub fn set_renderer_discovery(&mut self, discovery: Box<dyn renderer_discovery::RendererDiscovery>) {
        self.renderer_discovery = Some(discovery);
    }

    /// `renderer.discover` (v1, authenticated by the control listener). Read-only: it
    /// never issues a playback transport command. Temporary policy: refused while the
    /// transport is not idle and during the 30-second post-playback cooldown, and
    /// spaced by `MIN_DISCOVERY_INTERVAL`.
    fn handle_renderer_discover_at(&mut self, parsed: &Value, now: Instant) -> Value {
        let fail = |code: &str, extra: Value| {
            let mut error = json!({ "code": code });
            if let (Some(e), Some(x)) = (error.as_object_mut(), extra.as_object()) {
                e.extend(x.clone());
            }
            json!({ "ok": false, "error": error })
        };
        if parsed.get("protocolVersion").and_then(Value::as_u64) != Some(1) {
            return fail("incompatible_protocol", json!({}));
        }
        // Closed field set: the API takes no URLs, addresses or other free-form input.
        let allowed = ["protocolVersion", "operation", "engineId", "libraryId", "requestId"];
        let object = parsed.as_object();
        let well_formed = object.is_some_and(|o| {
            o.keys().all(|k| allowed.contains(&k.as_str()))
                && o.get("requestId").map_or(true, |v| v.as_str().is_some_and(|s| s.len() <= 64))
                && o.get("engineId").map_or(true, |v| v.as_str() == Some(self.config.engine_id.as_str()))
                && o.get("libraryId").map_or(true, |v| v.as_str() == Some(self.config.library_id.as_str()))
        });
        if !well_formed {
            return fail("invalid_payload", json!({}));
        }
        if self.discovery_in_flight {
            return fail("discovery_deferred", json!({ "reason": "in_progress" }));
        }
        if self.renderer_discovery.is_none() {
            return fail("discovery_unavailable", json!({}));
        }
        match self.ensure_storage_idle_at(now) {
            Ok(()) => {}
            Err(RuntimeError::TransportNotIdle) => {
                return fail("discovery_deferred", json!({ "reason": "playback_active" }))
            }
            Err(RuntimeError::CooldownActive { remaining_ms }) => {
                return fail(
                    "discovery_deferred",
                    json!({ "reason": "cooldown_active", "retryAfterMs": remaining_ms }),
                )
            }
            Err(_) => return fail("not_ready", json!({})),
        }
        if let Some(last) = self.last_discovery_at {
            let elapsed = now.saturating_duration_since(last);
            if elapsed < renderer_discovery::MIN_DISCOVERY_INTERVAL {
                let retry = (renderer_discovery::MIN_DISCOVERY_INTERVAL - elapsed).as_millis() as u64;
                return fail(
                    "discovery_deferred",
                    json!({ "reason": "rate_limited", "retryAfterMs": retry.max(1) }),
                );
            }
        }
        self.last_discovery_at = Some(now);
        let report = match self.renderer_discovery.as_mut() {
            Some(discovery) => discovery.discover(),
            None => return fail("discovery_unavailable", json!({})),
        };
        let mut data = report.to_json();
        if let (Some(d), Some(id)) = (data.as_object_mut(), parsed.get("requestId")) {
            d.insert("requestId".into(), id.clone());
        }
        json!({ "ok": true, "data": data })
    }

    /// Verifies that the persistent Core SQLite connection is operating in WAL mode.
    pub fn wal_enabled(&self) -> Result<bool, RuntimeError> {
        let db = self.db.as_ref().ok_or(RuntimeError::Closed)?;
        let conn = db.conn.lock();
        let mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
            .map_err(|e| RuntimeError::Database(e.to_string()))?;
        Ok(mode.eq_ignore_ascii_case("wal"))
    }

    pub fn retained_locked_bytes(&self) -> u64 {
        self.arena.retained_locked_bytes()
    }

    pub fn available_budget_bytes(&self) -> u64 {
        self.arena.available_budget_bytes()
    }

    pub fn shared_track_buffer(&self, track_id: &str) -> Option<Arc<LockedTrack>> {
        self.arena.get_shared_buffer(track_id)
    }

    pub(crate) fn mark_track_offline_if_mount_online(&mut self, public_track_id: &str) -> bool {
        let Some(raw_id) = self.track_db_ids.get(public_track_id).cloned() else {
            return false;
        };
        let Some(db) = self.db.as_ref() else {
            return false;
        };
        let mount_path: Option<String> = db
            .conn
            .lock()
            .query_row(
                "SELECT m.mount_path FROM tracks t JOIN storage_mounts m ON m.id = t.mount_id WHERE t.id = ?1",
                rusqlite::params![raw_id],
                |r| r.get(0),
            )
            .ok();
        let Some(mount_path) = mount_path else {
            return false;
        };
        if !std::path::Path::new(&mount_path).is_dir() {
            return false;
        }
        let updated = db
            .conn
            .lock()
            .execute(
                "UPDATE tracks SET is_online = 0 WHERE id = ?1 AND is_online != 0",
                rusqlite::params![raw_id],
            )
            .unwrap_or(0);
        if updated > 0 {
            self.idle_gate.catalogue_changed();
            return true;
        }
        false
    }

    /// Returns a safe, user-facing watched-root label for a track without leaking raw host paths.
    pub(crate) fn track_root_display_name(&self, public_track_id: &str) -> Option<String> {
        let raw_id = self.track_db_ids.get(public_track_id)?;
        let db = self.db.as_ref()?;
        let conn = db.conn.lock();
        let (label, mount_path): (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT COALESCE(NULLIF(TRIM(w.display_name), ''), NULLIF(TRIM(m.name), '')), m.mount_path
                 FROM tracks t
                 LEFT JOIN watched_folders w ON w.mount_id = t.mount_id
                 LEFT JOIN storage_mounts m ON m.id = t.mount_id
                 WHERE t.id = ?1
                 LIMIT 1",
                rusqlite::params![raw_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()?;
        let display_name = label.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        if let Some(ref mp) = mount_path {
            let share_info: Option<(String, String)> = conn
                .query_row(
                    "SELECT server, share FROM engine_network_shares WHERE mount_path = ?1 LIMIT 1",
                    rusqlite::params![mp],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            if let Some((server, share)) = share_info {
                let unc = format!("//{}/{}", server.trim(), share.trim());
                return Some(match display_name {
                    Some(name) if name.to_ascii_lowercase().contains(&share.trim().to_ascii_lowercase()) => name,
                    Some(name) => format!("{name} ({unc})"),
                    None => unc,
                });
            }
        }
        display_name
    }

    pub(crate) fn check_auto_idle_roots_and_queue_scan(&mut self, now: Instant) -> bool {
        if self.ensure_storage_idle_at(now).is_err() {
            return false;
        }
        let Some(library) = &mut self.library else {
            return false;
        };
        library.check_auto_idle_roots_and_queue_scan().unwrap_or(false)
    }

    /// Bounded explicit user-action admission helper used by live Core nodes so
    /// manual track/album switches work immediately without relaxing background
    /// `admit_tracks` / `reload_catalog` cooldown enforcement.
    pub(crate) fn admit_tracks_for_explicit_user_play(
        &mut self,
        track_ids: &[String],
        keep_ids: &HashSet<String>,
        require_storage_idle: bool,
    ) -> Result<Vec<(String, Arc<LockedTrack>)>, RuntimeError> {
        const MAX_WINDOW_TRACKS: usize = 4;
        let mut bounded: Vec<String> = Vec::with_capacity(MAX_WINDOW_TRACKS);
        for id in track_ids {
            if self.track_files.contains_key(id) && !bounded.contains(id) {
                bounded.push(id.clone());
                if bounded.len() >= MAX_WINDOW_TRACKS {
                    break;
                }
            }
        }
        if bounded.is_empty() {
            return Ok(Vec::new());
        }

        let mut retain_set = keep_ids.clone();
        for id in &bounded {
            retain_set.insert(id.clone());
        }

        let needs_load = bounded.iter().any(|id| !self.arena.is_admitted(id));
        if needs_load {
            if require_storage_idle {
                self.ensure_storage_idle_at(Instant::now())?;
            }
            if self.arena.admit_files(&self.track_files, &bounded).is_err() {
                self.arena.retain_keys(&retain_set);
                if let Ok(mut admitted) = self.renderer.admitted_ids.lock() {
                    admitted.retain(|id| retain_set.contains(id));
                }
                self.arena
                    .admit_files(&self.track_files, &bounded)
                    .map_err(RuntimeError::Admission)?;
            }
            if let Ok(mut admitted) = self.renderer.admitted_ids.lock() {
                for id in &bounded {
                    if self.arena.is_admitted(id) {
                        admitted.insert(id.clone());
                    }
                }
            }
        }

        if require_storage_idle {
            self.arena.retain_keys(&retain_set);
            if let Ok(mut admitted) = self.renderer.admitted_ids.lock() {
                admitted.retain(|id| retain_set.contains(id));
            }
        }

        let mut out = Vec::with_capacity(bounded.len());
        for id in bounded {
            if let Some(buf) = self.arena.get_shared_buffer(&id) {
                out.push((id, buf));
            }
        }
        Ok(out)
    }

    pub(crate) fn current_queue_track_id(&self) -> Option<String> {
        self.owner.current_track_id()
    }

    pub(crate) fn resolve_queue_transition_targets(
        &self,
        action: &str,
        entry_id: Option<&str>,
    ) -> Vec<String> {
        self.owner.resolve_queue_transition_targets(action, entry_id)
    }

    pub(crate) fn peek_next_queue_track_id(&self) -> Option<String> {
        let req = json!({
            "protocolVersion": 1,
            "engineId": self.config.engine_id,
            "libraryId": self.config.library_id,
            "operation": "session.snapshot"
        });
        let resp = self.owner.request(&serde_json::to_vec(&req).unwrap_or_default());
        let data = resp.get("data")?;
        let current_entry_id = data["queue"]["currentEntryId"].as_str()?;
        let entries = data["queue"]["entries"].as_array()?;
        let cur_idx = entries
            .iter()
            .position(|e| e["entryId"].as_str() == Some(current_entry_id))?;
        entries
            .get(cur_idx + 1)
            .and_then(|e| e["trackId"].as_str())
            .map(ToString::to_string)
    }

    pub fn admit_tracks(&mut self, track_ids: &[String]) -> Result<(), RuntimeError> {
        self.admit_tracks_at(track_ids, Instant::now())
    }

    pub fn admit_tracks_at(
        &mut self,
        track_ids: &[String],
        now: Instant,
    ) -> Result<(), RuntimeError> {
        self.ensure_storage_idle_at(now)?;
        self.arena
            .admit_files(&self.track_files, track_ids)
            .map_err(RuntimeError::Admission)?;
        if let Ok(mut admitted) = self.renderer.admitted_ids.lock() {
            for id in track_ids {
                if self.arena.is_admitted(id) {
                    admitted.insert(id.clone());
                }
            }
        }
        Ok(())
    }

    pub fn reload_catalog(&mut self) -> Result<usize, RuntimeError> {
        self.reload_catalog_at(Instant::now())
    }

    pub fn reload_catalog_at(&mut self, now: Instant) -> Result<usize, RuntimeError> {
        self.ensure_storage_idle_at(now)?;
        let db = self.db.as_ref().ok_or(RuntimeError::Closed)?;
        let (catalog, track_files) = load_catalog_projection(db)?;
        let count = catalog.len();
        self.owner.replace_catalog(catalog).map_err(RuntimeError::SessionInit)?;
        self.track_files = track_files;
        self.track_db_ids=load_track_identifiers(db,&self.track_files)?;
        self.public_track_ids=self.track_db_ids.iter().map(|(public,raw)|(raw.clone(),public.clone())).collect();
        if let Some(library) = &self.library {
            let extras=library.enriched_tracks().map_err(RuntimeError::Database)?;
            self.catalog_extras=self.track_db_ids.iter().filter_map(|(public,raw)|extras.get(raw).map(|e|(public.clone(),e.clone()))).collect();
        }
        self.track_index = build_track_index(self.owner.catalog_tracks(), &self.catalog_extras);
        Ok(count)
    }

    pub fn request(&mut self, input: &[u8]) -> Value {
        self.request_at(input, Instant::now())
    }

    pub fn request_at(&mut self, input: &[u8], now: Instant) -> Value {
        if input.len() <= MAX_MESSAGE_BYTES {
            if let Ok(parsed) = serde_json::from_slice::<Value>(input) {
                if parsed.get("protocolVersion").and_then(Value::as_u64) == Some(2) {
                    return self.request_v2_at(parsed, now);
                }
                if let Some(op) = parsed.get("operation").and_then(Value::as_str) {
                    if op == "renderer.discover" {
                        return self.handle_renderer_discover_at(&parsed, now);
                    }
                    if op.starts_with("diagnostics.") {
                        return self.handle_diagnostics_request_at(&parsed, now);
                    }
                    if op.starts_with("curate.") {
                        if parsed["protocolVersion"].as_u64()!=Some(1){return json!({"ok":false,"error":{"code":"incompatible_protocol"}});}
                        return self.handle_curate_request_at(&parsed, now);
                    }
                }
                if self.rejects_unadmitted_target(&parsed) {
                    return json!({
                        "ok": false,
                        "error": { "code": "not_ready" }
                    });
                }
            }
        }
        let was_active = self.current_activity() != "idle";
        let parsed_ctrl = serde_json::from_slice::<Value>(input)
            .ok()
            .filter(|v| v.get("operation").and_then(Value::as_str) == Some("playback.control"));
        let playback_action = parsed_ctrl
            .as_ref()
            .and_then(|v| v.get("action").and_then(Value::as_str).map(ToString::to_string));
        let immediate_idle = parsed_ctrl
            .as_ref()
            .and_then(|v| v.get("immediateIdle"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let response = self.owner.request(input);
        self.track_activity_change(was_active, now);
        if response.get("ok").and_then(Value::as_bool) == Some(true) {
            if let Some(action) = playback_action.as_deref() {
                match action {
                    "play" | "play_selection" | "jump" | "next" | "previous" => {
                        if let Some(tid) = self.owner.current_track_id() {
                            self.listening_events
                                .on_track_started(&tid, "remote", action, now);
                        } else if matches!(action, "next" | "previous") {
                            self.listening_events.on_stopped("remote", action, now);
                        }
                    }
                    "pause" => self.listening_events.on_paused(now),
                    "resume" => self.listening_events.on_resumed(now),
                    "stop" => {
                        self.listening_events.on_stopped("remote", "stop", now);
                        if immediate_idle && self.current_activity() == "idle" {
                            self.last_stopped_at = None;
                            self.idle_gate.clear_cooldown();
                        }
                    }
                    _ => {}
                }
            }
        }
        response
    }

    pub fn on_renderer_event(&mut self, event: RendererEvent) -> Result<bool, ErrorCode> {
        self.on_renderer_event_at(event, Instant::now())
    }

    pub fn on_renderer_event_at(
        &mut self,
        event: RendererEvent,
        now: Instant,
    ) -> Result<bool, ErrorCode> {
        let was_active = self.current_activity() != "idle";
        let is_completed = matches!(event, RendererEvent::Completed(_));
        let is_non_feedback_abort = matches!(
            event,
            RendererEvent::Failed(_) | RendererEvent::ExternalTakeover(_)
        );
        let applied = self.owner.on_renderer_event(event)?;
        if applied {
            self.track_activity_change(was_active, now);
            if is_completed {
                self.listening_events.on_completed(now);
                if self.current_activity() != "idle" {
                    if let Some(tid) = self.owner.current_track_id() {
                        self.listening_events
                            .on_track_started(&tid, "core", "auto_advance", now);
                    }
                }
            } else if is_non_feedback_abort {
                self.listening_events.on_non_feedback_abort();
            }
        }
        Ok(applied)
    }

    #[cfg(feature = "engine-audio")]
    fn on_windows_renderer_completed(&mut self, token: RunToken) -> Result<bool, ErrorCode> {
        let was_active = self.current_activity() != "idle";
        let now = Instant::now();
        let applied = self.owner.on_renderer_event_with_admission(
            RendererEvent::Completed(token),
            |id| self.arena.is_admitted(id),
        )?;
        if applied {
            self.track_activity_change(was_active, now);
            self.listening_events.on_completed(now);
            if self.current_activity() != "idle" {
                if let Some(tid) = self.owner.current_track_id() {
                    self.listening_events
                        .on_track_started(&tid, "core", "auto_advance", now);
                }
            }
        }
        Ok(applied)
    }

    pub fn sync_external_renderer(&mut self, info: Option<ExternalPlaybackInfo>) -> Result<bool, ErrorCode> {
        let was_active=self.owner.activity()!="idle";
        let result=self.owner.sync_external_renderer(info);
        if result.is_ok(){self.track_activity_change(was_active,Instant::now());}
        result
    }

    pub fn on_renderer_external_takeover_at(
        &mut self,
        token: RunToken,
        transport_state: String,
        current_uri: Option<String>,
        position_seconds: Option<f64>,
        now: Instant,
    ) -> Result<bool, ErrorCode> {
        let was_active = self.current_activity() != "idle";
        let applied = self
            .owner
            .on_renderer_external_takeover(token, transport_state, current_uri, position_seconds)?;
        if applied {
            self.track_activity_change(was_active, now);
            self.listening_events.on_non_feedback_abort();
        }
        Ok(applied)
    }

    pub fn sync_active_playback(
        &mut self,
        token: &RunToken,
        transport_state: &str,
        position_seconds: Option<f64>,
    ) -> Result<bool, ErrorCode> {
        self.owner
            .sync_active_playback(token, transport_state, position_seconds)
    }

    pub(crate) fn is_external_playback_blocking_play(&self, body_bytes: &[u8]) -> bool {
        let Ok(parsed) = serde_json::from_slice::<Value>(body_bytes) else {
            return false;
        };
        if parsed.get("operation").and_then(Value::as_str) != Some("playback.control")
            || !matches!(parsed.get("action").and_then(Value::as_str), Some("play" | "play_selection"))
        {
            return false;
        }
        let force = parsed
            .get("forceTakeover")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.owner.is_external_playback_blocking_play(force)
    }

    /// Deterministically stops any active session, unlocks all pinned RAM buffers,
    /// checkpoints WAL, and closes the SQLite handle cleanly.
    pub fn shutdown(&mut self) -> Result<(), RuntimeError> {
        self.idle_gate.shutdown();
        if self.owner.activity()!="idle"{if let Some(library)=&self.library{library.record_activity(false).map_err(RuntimeError::Database)?;}}
        let _ = self.renderer.apply(&RendererAction::Stop);
        self.arena.clear();
        if let Ok(mut admitted) = self.renderer.admitted_ids.lock() {
            admitted.clear();
        }
        if let Some(db) = self.db.take() {
            if let Some(conn_mutex) = Arc::into_inner(db.conn) {
                let conn = conn_mutex.into_inner();
                let _ = conn.busy_timeout(Duration::from_millis(5_000));
                let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
                let _ = conn.close();
            }
        }
        Ok(())
    }

    fn ensure_storage_idle_at(&self, now: Instant) -> Result<(), RuntimeError> {
        if self.db.is_none() {
            return Err(RuntimeError::Closed);
        }
        if self.owner.activity() != "idle" {
            return Err(RuntimeError::TransportNotIdle);
        }
        if let Some(stopped_at) = self.last_stopped_at {
            let elapsed = now.saturating_duration_since(stopped_at);
            if elapsed < COOLDOWN_DURATION {
                let remaining_ms = (COOLDOWN_DURATION - elapsed).as_millis() as u64;
                return Err(RuntimeError::CooldownActive {
                    remaining_ms: remaining_ms.max(1),
                });
            }
        }
        Ok(())
    }

    fn track_activity_change(&mut self,was_active:bool,now:Instant){
        let active=self.owner.activity()!="idle";
        if was_active && !active{self.last_stopped_at=Some(now);}
        self.idle_gate.set_transport_active(active);
        if active!=was_active{if let Some(library)=&self.library{let _=library.record_activity(active);}}
    }

    fn current_activity(&self) -> String {
        self.owner.activity().to_owned()
    }

    fn rejects_unadmitted_target(&self, parsed: &Value) -> bool {
        let Some(op) = parsed.get("operation").and_then(Value::as_str) else {
            return false;
        };
        if op == "playback.control"
            && parsed.get("action").and_then(Value::as_str) == Some("play")
        {
            if let Some(track_id) = parsed.get("trackId").and_then(Value::as_str) {
                if self.track_files.contains_key(track_id) && !self.arena.is_admitted(track_id) {
                    return true;
                }
            }
        } else if op == "queue.replace" || (op == "playback.control" && parsed["action"] == "play_selection") {
            if self.current_activity() == "idle" || op == "playback.control" {
                if let Some(first_track_id) = parsed
                    .get("entries")
                    .and_then(Value::as_array)
                    .and_then(|entries| entries.first())
                    .and_then(|entry| entry.get("trackId"))
                    .and_then(Value::as_str)
                {
                    if self.track_files.contains_key(first_track_id)
                        && !self.arena.is_admitted(first_track_id)
                    {
                        return true;
                    }
                }
            }
        } else if op == "queue.control" {
            if let Some(action) = parsed.get("action").and_then(Value::as_str) {
                if matches!(action, "next" | "previous" | "jump") {
                    let entry_id = parsed.get("entryId").and_then(Value::as_str);
                    if let Some(target_track_id) =
                        self.resolve_queue_transition_targets(action, entry_id).first()
                    {
                        if self.track_files.contains_key(target_track_id)
                            && !self.arena.is_admitted(target_track_id)
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    pub fn db(&self) -> Option<&AppDb> {
        self.db.as_ref()
    }

    pub fn selected_output(&self) -> Option<&crate::core_session::Output> {
        self.config.output.as_ref()
    }

    pub fn track_file_path(&self, public_id: &str) -> Option<&PathBuf> {
        self.track_files.get(public_id)
    }

    pub fn output_discovery_is_allowed(&self) -> bool {
        self.ensure_storage_idle_at(Instant::now()).is_ok()
    }

    pub fn output_selection_is_idle(&self) -> bool {
        self.owner.activity() == "idle"
    }

    pub fn set_output(&mut self, output: Output) -> Result<(), ErrorCode> {
        self.owner.set_output(output.clone())?;
        self.config.output = Some(output);
        Ok(())
    }

    pub fn set_music_read_only(&mut self, read_only: bool) {
        self.music_read_only = read_only;
    }

    pub fn configure_library(&mut self, roots: Vec<PathBuf>) -> Result<(), RuntimeError> {
        self.ensure_storage_idle_at(Instant::now())?;
        let data_root=self.config.db_path.parent().ok_or_else(||RuntimeError::Database("Missing app-data root".into()))?.canonicalize().map_err(|e|RuntimeError::Database(e.to_string()))?;
        for root in &roots {
            let root = root.canonicalize().unwrap_or_else(|_| root.clone());
            let is_volume_root = root.parent().is_none();
            if root.starts_with(&data_root) || (!is_volume_root && data_root.starts_with(&root)) {
                return Err(RuntimeError::Database("Browse roots and persistent app data must not overlap".into()));
            }
        }
        let db = self.db.as_ref().ok_or(RuntimeError::Closed)?.clone();
        curate::ensure_schema(&db).map_err(|e| RuntimeError::Database(format!("{e:?}")))?;
        let mut all_roots = roots;
        for smb_root in smb::remount_persisted_shares(&db) {
            if !all_roots.contains(&smb_root) {
                all_roots.push(smb_root);
            }
        }
        if let Ok(shares) = smb::list_shares(&db) {
            for share in shares {
                let pb = PathBuf::from(&share.mount_path);
                if pb.exists() && !all_roots.contains(&pb) {
                    all_roots.push(pb);
                }
            }
        }
        let library = library::Library::open(db, all_roots).map_err(RuntimeError::Database)?;
        let extras=library.enriched_tracks().map_err(RuntimeError::Database)?;
        self.catalog_extras=self.track_db_ids.iter().filter_map(|(public,raw)|extras.get(raw).map(|e|(public.clone(),e.clone()))).collect();
        self.track_index = build_track_index(self.owner.catalog_tracks(), &self.catalog_extras);
        let remaining=library.recovery_cooldown().map_err(RuntimeError::Database)?;
        if !remaining.is_zero(){
            self.last_stopped_at=Some(Instant::now()-(COOLDOWN_DURATION-remaining.min(COOLDOWN_DURATION)));
            self.idle_gate.apply_recovery_cooldown(remaining.min(COOLDOWN_DURATION).as_millis() as u64);
        }
        self.library = Some(library);
        self.curate_pending = !curate::list_active_jobs(self.db.as_ref().unwrap()).map_err(|e|RuntimeError::Database(format!("{e:?}")))?.is_empty();
        Ok(())
    }

    /// Existing control dispatcher calls this only after pending controller
    /// commands, one scan operation at a time; no new timer/worker is introduced.
    pub fn library_step_at(&mut self, now: Instant) -> Result<(), RuntimeError> {
        if self.ensure_storage_idle_at(now).is_err() { return Ok(()); }
        let mut scanned_completed = false;
        if let Some(library) = &mut self.library {
            if library.step().map_err(RuntimeError::Database)? {
                self.reload_catalog_at(now)?;
                scanned_completed = true;
            }
        }
        let dirty_ver = self.idle_gate.catalog_dirty_version();
        if dirty_ver != self.last_enrichment_dirty_version {
            self.last_enrichment_dirty_version = dirty_ver;
            if let Some(library) = &mut self.library {
                library.metadata_changed().map_err(RuntimeError::Database)?;
            }
            if !scanned_completed {
                let _ = self.reload_catalog_at(now);
            }
        }
        if scanned_completed {
            self.idle_gate.catalogue_changed();
        }
        if !self.curate_worker_active && !self.music_read_only && self.curate_pending {
            self.execute_pending_curate_jobs_at(now).map_err(|e|RuntimeError::Database(format!("{e:?}")))?;
        }
        Ok(())
    }

    pub fn artwork_at(&mut self, id: &str, now: Instant) -> Result<(String, Vec<u8>), String> {
        if id.len()>128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b==b'_' || b==b'-') { return Err("Invalid release ID".into()); }
        let idle = self.ensure_storage_idle_at(now).is_ok();
        let dirty_ver = self.idle_gate.catalog_dirty_version();
        if dirty_ver != self.last_enrichment_dirty_version {
            if idle {
                self.last_enrichment_dirty_version = dirty_ver;
                if let Some(library) = &mut self.library {
                    let _ = library.metadata_changed();
                }
                let _ = self.reload_catalog_at(now);
            } else if let Some(library) = &mut self.library {
                library.clear_art_cache();
            }
        }
        self.library.as_mut().ok_or("Library unavailable")?.artwork(id,idle)
    }

    pub fn take_library_events(&mut self) -> Vec<Value> {
        let mut events = self
            .library
            .as_mut()
            .map(|l| l.take_events())
            .unwrap_or_default();
        events.extend(self.idle_gate.take_events());
        events
    }

    fn request_v2_at(&mut self, mut request: Value, now: Instant) -> Value {
        if request["engineId"].as_str()!=Some(&self.config.engine_id) || request["libraryId"].as_str()!=Some(&self.config.library_id) {
            return json!({"ok":false,"error":{"code":"identity_mismatch"}});
        }
        let operation=request["operation"].as_str().unwrap_or_default().to_string();
        if operation == "catalog.search" {
            let (Some(query), Some(offset)) = (request["query"].as_str(), request["offset"].as_u64()) else {
                return json!({"ok":false,"error":{"code":"invalid_payload"}});
            };
            if query.len() > 1024 || offset > self.track_index.len() as u64 {
                return json!({"ok":false,"error":{"code":"invalid_payload"}});
            }
            let revision = self.library.as_ref().map(|lib| lib.revision()).unwrap_or(0);
            let needle = compact_search(query);
            let mut page = Vec::new();
            let mut bytes = 512;
            let mut total = 0;
            let mut full = false;
            for (index, text) in &self.track_index {
                if !needle.is_empty() && !text.contains(&needle) { continue; }
                total += 1u64;
                if total <= offset || full || page.len() >= 100 { continue; }
                let track = &self.owner.catalog_tracks()[*index];
                let mut value = json!(track);
                if let Some(extra) = self.catalog_extras.get(&track.id) {
                    for field in ["composerName","folderName","dynamicRange","hasCoverArt"] {
                        if let Some(v) = extra.get(field) { value[field] = v.clone(); }
                    }
                }
                bytes += serde_json::to_vec(&value).map_or(MAX_MESSAGE_BYTES, |v| v.len()+1);
                full = bytes > MAX_MESSAGE_BYTES;
                if !full { page.push(value); }
            }
            if full && page.is_empty() { return json!({"ok":false,"error":{"code":"invalid_payload"}}); }
            return json!({"ok":true,"data":{"revision":revision,"total":total,"tracks":page}});
        }
        let public_ids=&self.public_track_ids;
        if operation=="curate.draft.save"{
            if let Some(raw)=request["draft"]["trackId"].as_str().and_then(|id|self.track_db_ids.get(id)){
                request["draft"]["trackId"]=json!(raw);
            }
        }
        if operation.starts_with("curate.") && operation!="curate.draft.list" {
            let storage_idle = self.ensure_storage_idle_at(now).is_ok()
                && self.idle_gate.is_transport_storage_idle();
            // Authorize the stored path, never trust a frontend-supplied file path.
            // During active playback or cooldown, authorize purely against the in-memory
            // track map with zero music-drive syscalls; `execute_pending_jobs` verifies
            // `authorized_target` on disk once idle + cooldown complete.
            let track_id = if operation=="curate.draft.save" {request["draft"]["trackId"].as_str().map(str::to_string)} else if operation=="curate.job.status" {None} else {
                self.db.as_ref().and_then(|db| db.conn.lock().query_row("SELECT track_id FROM remote_curate_drafts WHERE draft_id=?1",rusqlite::params![request["draftId"].as_str().unwrap_or_default()],|r|r.get::<_,String>(0)).ok())
            };
            if let Some(id)=track_id {
                let public=public_ids.get(&id).unwrap_or(&id);
                let authorized = if storage_idle {
                    self.track_files.get(public).and_then(|path| self.library.as_ref().map(|lib|lib.open_path(path).is_ok())).unwrap_or(false)
                } else {
                    self.track_files.contains_key(public)
                };
                if !authorized {return json!({"ok":false,"error":{"code":"unauthorized_path"}});}
            }
            let mut response=self.handle_curate_request_at(&request,now);
            project_track_tokens(&mut response,&self.public_track_ids);
            return response;
        }
        if operation.starts_with("enrichment.") {
            if matches!(
                operation.as_str(),
                "enrichment.review.list"
                    | "enrichment.decisions.undo"
                    | "enrichment.restore.preview"
            ) && self.ensure_storage_idle_at(now).is_err()
            {
                return json!({ "ok": false, "error": { "code": "transport_busy", "message": "Enrichment operation requires idle transport and cooldown" } });
            }
            let Some(db) = self.db.as_ref() else {
                return json!({ "ok": false, "error": { "code": "not_ready" } });
            };
            let (mut response, catalog_changed) = enrichment::handle_enrichment_request(
                db,
                &self.idle_gate,
                &operation,
                &request,
                &self.track_db_ids,
            );
            if catalog_changed {
                if self.ensure_storage_idle_at(now).is_ok()
                    && self.idle_gate.is_transport_storage_idle()
                {
                    if let Some(library) = &mut self.library {
                        library.clear_art_cache();
                        let _ = library.metadata_changed();
                    }
                    let _ = self.reload_catalog_at(now);
                    self.last_enrichment_dirty_version = self.idle_gate.catalog_dirty_version();
                } else {
                    self.idle_gate.mark_catalog_dirty();
                }
            }
            if operation == "enrichment.review.list" {
                // A catalog refresh may be pending. Never send a raw track identifier
                // when the public token for it is absent from the current catalog.
                if let Some(items) = response["data"]["items"].as_array() {
                    if items.iter().filter_map(|item| item["trackId"].as_str()).any(|id| !self.public_track_ids.contains_key(id)) {
                        return json!({ "ok": false, "error": { "code": "not_ready", "message": "Catalog changed. Refresh and retry the review page." } });
                    }
                }
            }
            project_track_tokens(&mut response, &self.public_track_ids);
            return response;
        }
        if operation.starts_with("diagnostics.") {
            return self.handle_diagnostics_request_at(&request, now);
        }
        if operation.starts_with("fs.") || operation.starts_with("folders.") || operation.starts_with("shares.") || operation.starts_with("playlists.") || operation.starts_with("releases.split.") || operation=="engine.events" || operation=="curate.draft.list" || operation=="artwork.changes" {
            let idle=self.ensure_storage_idle_at(now).is_ok();
            if operation=="playlists.setTracks"{if let Some(ids)=request["trackIds"].as_array_mut(){for id in ids{if let Some(raw)=id.as_str().and_then(|id|self.track_db_ids.get(id)){*id=json!(raw);}}}}
            return match self.library.as_mut().ok_or("Library unavailable".to_string()).and_then(|lib|lib.request(&operation,&request,idle)) {
                Ok(mut value)=>{
                    if operation == "engine.events" {
                        let extra = self.idle_gate.take_events();
                        if !extra.is_empty() {
                            if let Some(arr) = value.get_mut("events").and_then(Value::as_array_mut) {
                                arr.extend(extra);
                            }
                        }
                    }
                    project_track_tokens(&mut value,public_ids);
                    if matches!(operation.as_str(), "folders.remove" | "shares.remove") {
                        let _ = self.reload_catalog_at(now);
                        self.idle_gate.catalogue_changed();
                    }
                    json!({"ok":true,"data":value})
                },
                Err(error)=>json!({"ok":false,"error":{"code":if error=="deferred_until_idle"{"deferred_until_idle"}else{"invalid_payload"},"message":error}}),
            };
        }
        request["protocolVersion"]=json!(1);
        let mut response=self.request_at(&serde_json::to_vec(&request).unwrap_or_default(),now);
        let revision=self.library.as_ref().map(|lib|lib.revision()).unwrap_or(0);
        if operation=="core.hello" && response["ok"]==true {
            response["data"]["protocolVersion"]=json!(2);
            response["data"]["protocolRevision"]=json!(crate::build_info::CORE_PROTOCOL_V2_REVISION);
            response["data"]["build"]=serde_json::to_value(crate::build_info::current_build_info()).unwrap_or(Value::Null);
            if let Some(caps)=response["data"]["capabilities"].as_array_mut(){if self.track_index.len() > 20000 { caps.push(json!("catalog.paged_search")); }
                caps.extend(["fs.browse","folders.manage","playlists.manage","artwork.read","artwork.changes","curate.write","enrichment.manage","diagnostics.manage"].iter().map(|s|json!(s)));}
        }
        let catalog=if operation=="catalog.page" {response.get_mut("data")} else if operation=="session.snapshot"{response.get_mut("data").and_then(|v|v.get_mut("catalog"))} else {None};
        if let Some(catalog)=catalog {
            catalog["revision"]=json!(revision);
            if let Some(tracks)=catalog["tracks"].as_array_mut(){for track in tracks{if let Some(extra)=track["id"].as_str().and_then(|id|self.catalog_extras.get(id)).and_then(Value::as_object){track.as_object_mut().unwrap().extend(extra.clone());}}}
        }
        // Enrichment must respect the same bounded wire size as v1, including
        // large lyric fields and snapshots containing a substantial queue.
        if matches!(operation.as_str(),"catalog.page"|"session.snapshot") {
            loop {
                if serde_json::to_vec(&response).map_or(false,|b|b.len()<=MAX_MESSAGE_BYTES){break;}
                let catalog=if operation=="catalog.page"{&mut response["data"]}else{&mut response["data"]["catalog"]};
                let Some(tracks)=catalog["tracks"].as_array_mut()else{break};
                if tracks.pop().is_none(){return json!({"ok":false,"error":{"code":"invalid_payload"}});}
                let count=tracks.len();
                let start=request["cursor"].as_str().and_then(|c|c.strip_prefix("page_")).and_then(|c|c.parse::<usize>().ok()).unwrap_or(0);
                catalog["nextCursor"]=json!(format!("page_{}",start+count));
            }
        }
        response
    }

    pub fn register_writable_root(
        &mut self,
        root_path: &std::path::Path,
    ) -> Result<curate::RootWriterLease, curate::RemoteCurateError> {
        let db = self
            .db
            .as_ref()
            .ok_or_else(|| curate::RemoteCurateError::Database("runtime closed".into()))?;
        curate::register_writable_root(db, root_path, &self.config.engine_id)
    }

    pub fn save_curate_draft(
        &mut self,
        input: curate::CurateDraftInput,
    ) -> Result<curate::CurateDraftRecord, curate::RemoteCurateError> {
        let db = self
            .db
            .as_ref()
            .ok_or_else(|| curate::RemoteCurateError::Database("runtime closed".into()))?;
        curate::save_draft(db, input)
    }

    pub fn dry_run_curate_draft_at(
        &mut self,
        draft_id: &str,
        now: Instant,
    ) -> Result<curate::CurateDryRunReport, curate::RemoteCurateError> {
        let storage_idle = self.ensure_storage_idle_at(now).is_ok();
        let db = self
            .db
            .as_ref()
            .ok_or_else(|| curate::RemoteCurateError::Database("runtime closed".into()))?;
        if storage_idle {
            curate::dry_run_draft(db, draft_id, self.music_read_only)
        } else {
            curate::dry_run_draft_deferred(db, draft_id, self.music_read_only)
        }
    }

    pub fn approve_curate_draft_at(
        &mut self,
        draft_id: &str,
        expected_approval_hash: &str,
        command_id: &str,
        now: Instant,
    ) -> Result<curate::CurateApprovalReceipt, curate::RemoteCurateError> {
        // When idle, approval rereads the source for optimistic concurrency.
        // During active/paused playback or cooldown, queue the job in SQLite only
        // (`deferred_until_idle`); the worker flushes and verifies on disk after cooldown.
        let storage_idle = self.ensure_storage_idle_at(now).is_ok();
        let db = self
            .db
            .as_ref()
            .ok_or_else(|| curate::RemoteCurateError::Database("runtime closed".into()))?;
        let receipt = if storage_idle {
            curate::approve_draft(
                db,
                draft_id,
                expected_approval_hash,
                command_id,
                self.music_read_only,
            )?
        } else {
            curate::approve_draft_deferred(
                db,
                draft_id,
                expected_approval_hash,
                command_id,
                self.music_read_only,
            )?
        };
        self.curate_pending = true;
        self.idle_gate.wake_curate();
        Ok(receipt)
    }

    pub fn execute_pending_curate_jobs_at(
        &mut self,
        now: Instant,
    ) -> Result<Vec<curate::CurateApprovalReceipt>, curate::RemoteCurateError> {
        let db = self
            .db
            .as_ref()
            .ok_or_else(|| curate::RemoteCurateError::Database("runtime closed".into()))?;
        match self.ensure_storage_idle_at(now) {
            Ok(()) => {
                let receipts = curate::execute_pending_jobs(db, self.music_read_only)?;
                self.curate_pending = !curate::list_active_jobs(db)?.is_empty();
                if !receipts.is_empty() {
                    if let Some(library)=&mut self.library{library.metadata_changed().map_err(curate::RemoteCurateError::Database)?;}
                    let _ = self.reload_catalog_at(now);
                }
                Ok(receipts)
            }
            Err(RuntimeError::TransportNotIdle) => curate::list_active_jobs(db),
            Err(RuntimeError::CooldownActive { .. }) => curate::mark_pending_jobs_cooling_down(db),
            Err(RuntimeError::Closed) => Err(curate::RemoteCurateError::Database("runtime closed".into())),
            Err(e) => Err(curate::RemoteCurateError::Database(format!("{:?}", e))),
        }
    }

    pub fn get_curate_job(
        &self,
        job_id: &str,
    ) -> Result<Option<curate::CurateApprovalReceipt>, curate::RemoteCurateError> {
        let db = self
            .db
            .as_ref()
            .ok_or_else(|| curate::RemoteCurateError::Database("runtime closed".into()))?;
        curate::get_job(db, job_id)
    }

    fn build_diagnostics_snapshot_data_with_opts(
        &mut self,
        now: Instant,
        opts: &DiagnosticsSnapshotOptions,
    ) -> Value {
        let idle = self.ensure_storage_idle_at(now).is_ok();
        let debug_state = crate::diagnostics::get_state();
        let recent_logs = crate::diagnostics::get_recent_logs();
        let flight_recorder_logs = crate::diagnostics::get_flight_recorder_logs();
        let persisted_log_tail = if idle {
            crate::diagnostics::read_persisted_log_tail(opts.log_tail_bytes)
        } else {
            String::new()
        };

        let (rt_state, cooldown_secs) = self.idle_gate.runtime_state();
        let current_album = self.idle_gate.current_album();
        let provider_gates = self.idle_gate.provider_gates_snapshot();
        let curate_prep_in_flight = self.idle_gate.curate_prep_settle_remaining_ms(1) > 0;

        let mut enrichment_counts: HashMap<String, i64> = HashMap::new();
        let mut enrichment_errors: Vec<Value> = Vec::new();
        let mut track_errors: Vec<Value> = Vec::new();
        let mut artwork_queue_count: i64 = 0;
        let mut artwork_errors: Vec<Value> = Vec::new();
        let mut shares: Vec<smb::NetworkShareRecord> = Vec::new();
        let mut enrichment_audit: Value = Value::Null;
        let mut database_summary: Value = Value::Null;
        let mut doctor_report_json: Value = Value::Null;
        let mut crash_logs_json: Vec<Value> = Vec::new();
        let mut curate_summary: Value = Value::Null;
        let mut scanner_summary: Value = Value::Null;
        let mut gemini_summary: Value = Value::Null;
        let mut network_summary: Value = Value::Null;

        let app_data_dir = self.config.db_path.parent().map(std::path::Path::to_path_buf);

        if idle {
            if let Some(db) = self.db.as_ref() {
                let (
                    tracks_count,
                    releases_count,
                    playlists_count,
                    watched_folders_count,
                    curation_drafts_count,
                    journal_mode,
                    curate_pending_jobs,
                    curate_failed_jobs,
                    recent_curate_errors,
                    commit_queue_pending,
                    commit_queue_failed,
                    skipped_files_count,
                    recent_skipped_files,
                    provenance_cache_count,
                ) = {
                    let conn = db.conn.lock();
                    let tracks_count: i64 = conn.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0)).unwrap_or(0);
                    let releases_count: i64 = conn.query_row("SELECT COUNT(*) FROM releases", [], |r| r.get(0)).unwrap_or(0);
                    let playlists_count: i64 = conn.query_row("SELECT COUNT(*) FROM playlists", [], |r| r.get(0)).unwrap_or(0);
                    let watched_folders_count: i64 = conn.query_row("SELECT COUNT(*) FROM watched_folders", [], |r| r.get(0)).unwrap_or(0);
                    let curation_drafts_count: i64 = conn.query_row("SELECT COUNT(*) FROM curation_drafts", [], |r| r.get(0)).unwrap_or(0);
                    let journal_mode: String = conn.query_row("PRAGMA journal_mode;", [], |r| r.get::<_, String>(0)).unwrap_or_default();

                    let curate_pending_jobs: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM remote_curate_jobs WHERE status IN ('approved_waiting_idle', 'cooling_down', 'applying')",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    let curate_failed_jobs: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM remote_curate_jobs WHERE status = 'failed'",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    let mut recent_curate_errors: Vec<Value> = Vec::new();
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT job_id, draft_id, error_message, updated_at
                         FROM remote_curate_jobs
                         WHERE status = 'failed'
                         ORDER BY updated_at DESC LIMIT 5",
                    ) {
                        if let Ok(rows) = stmt.query_map([], |r| {
                            Ok(json!({
                                "jobId": r.get::<_, String>(0)?,
                                "draftId": r.get::<_, String>(1)?,
                                "errorMessage": r.get::<_, Option<String>>(2)?,
                                "updatedAt": r.get::<_, String>(3)?,
                            }))
                        }) {
                            recent_curate_errors.extend(rows.flatten());
                        }
                    }
                    let commit_queue_pending: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM commit_queue_items WHERE status IN ('pending', 'in_flight')",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    let commit_queue_failed: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM commit_queue_items WHERE status = 'failed'",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    let skipped_files_count: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM skipped_files WHERE is_ignored = 0",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    let mut recent_skipped_files: Vec<Value> = Vec::new();
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT file_name, category, diagnostic_error
                         FROM skipped_files
                         WHERE is_ignored = 0
                         ORDER BY timestamp DESC LIMIT 10",
                    ) {
                        if let Ok(rows) = stmt.query_map([], |r| {
                            Ok(json!({
                                "fileName": r.get::<_, String>(0)?,
                                "category": r.get::<_, String>(1)?,
                                "diagnosticError": r.get::<_, String>(2)?,
                            }))
                        }) {
                            recent_skipped_files.extend(rows.flatten());
                        }
                    }
                    let provenance_cache_count: i64 = conn
                        .query_row("SELECT COUNT(*) FROM compilation_provenance_cache", [], |r| r.get(0))
                        .unwrap_or(0);

                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT status, COUNT(*) FROM enrichment_album_state GROUP BY status",
                    ) {
                        if let Ok(rows) = stmt.query_map([], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                        }) {
                            for (st, cnt) in rows.flatten() {
                                enrichment_counts.insert(st, cnt);
                            }
                        }
                    }
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT release_id, attempt_count, next_retry_at, last_error, updated_at
                         FROM enrichment_album_state
                         WHERE last_error IS NOT NULL AND TRIM(last_error) != ''
                         ORDER BY updated_at DESC LIMIT 15",
                    ) {
                        if let Ok(rows) = stmt.query_map([], |r| {
                            Ok(json!({
                                "releaseId": r.get::<_, String>(0)?,
                                "attemptCount": r.get::<_, i64>(1)?,
                                "nextRetryAt": r.get::<_, i64>(2)?,
                                "lastError": r.get::<_, String>(3)?,
                                "updatedAt": r.get::<_, String>(4)?,
                            }))
                        }) {
                            enrichment_errors.extend(rows.flatten());
                        }
                    }
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT track_id, release_id, status, resolution_route, attempt_count, next_retry_at, reason_code, last_error, updated_at
                         FROM enrichment_track_state
                         WHERE last_error IS NOT NULL AND TRIM(last_error) != ''
                         ORDER BY updated_at DESC LIMIT 15",
                    ) {
                        if let Ok(rows) = stmt.query_map([], |r| {
                            Ok(json!({
                                "trackId": r.get::<_, String>(0)?,
                                "releaseId": r.get::<_, String>(1)?,
                                "status": r.get::<_, String>(2)?,
                                "route": r.get::<_, String>(3)?,
                                "attemptCount": r.get::<_, i64>(4)?,
                                "nextRetryAt": r.get::<_, i64>(5)?,
                                "reasonCode": r.get::<_, Option<String>>(6)?,
                                "lastError": r.get::<_, String>(7)?,
                                "updatedAt": r.get::<_, String>(8)?,
                            }))
                        }) {
                            track_errors.extend(rows.flatten());
                        }
                    }
                    artwork_queue_count = conn
                        .query_row("SELECT COUNT(*) FROM artwork_queue", [], |r| r.get(0))
                        .unwrap_or(0);
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT entity_kind, entity_id, attempts, next_retry_at, last_error
                         FROM artwork_queue
                         WHERE last_error IS NOT NULL AND TRIM(last_error) != ''
                         ORDER BY enqueued_at DESC LIMIT 15",
                    ) {
                        if let Ok(rows) = stmt.query_map([], |r| {
                            Ok(json!({
                                "entityKind": r.get::<_, String>(0)?,
                                "entityId": r.get::<_, String>(1)?,
                                "attempts": r.get::<_, i64>(2)?,
                                "nextRetryAt": r.get::<_, i64>(3)?,
                                "lastError": r.get::<_, String>(4)?,
                            }))
                        }) {
                            artwork_errors.extend(rows.flatten());
                        }
                    };
                    if opts.include_enrichment_audit {
                        if let Ok(audit) = enrichment::schema::build_enrichment_support_audit(&conn) {
                            enrichment_audit = audit;
                        }
                    }
                    (
                        tracks_count,
                        releases_count,
                        playlists_count,
                        watched_folders_count,
                        curation_drafts_count,
                        journal_mode,
                        curate_pending_jobs,
                        curate_failed_jobs,
                        recent_curate_errors,
                        commit_queue_pending,
                        commit_queue_failed,
                        skipped_files_count,
                        recent_skipped_files,
                        provenance_cache_count,
                    )
                };
                shares = smb::list_shares(db).unwrap_or_default();
                curate_summary = json!({
                    "musicReadOnly": self.music_read_only,
                    "pendingJobs": curate_pending_jobs,
                    "failedJobs": curate_failed_jobs,
                    "recentFailedJobs": recent_curate_errors,
                    "commitQueuePending": commit_queue_pending,
                    "commitQueueFailed": commit_queue_failed,
                });
                scanner_summary = json!({
                    "skippedFilesCount": skipped_files_count,
                    "recentSkippedFiles": recent_skipped_files,
                });
                let api_key_configured = std::env::var("GEMINI_API_KEY")
                    .is_ok_and(|v| !v.trim().is_empty())
                    || app_data_dir
                        .as_deref()
                        .is_some_and(|d| d.join("gemini-api-key").is_file());
                gemini_summary = json!({
                    "apiKeyConfigured": api_key_configured,
                    "provenanceCacheCount": provenance_cache_count,
                });
                let tls_san_ips = app_data_dir
                    .as_deref()
                    .and_then(|d| std::fs::read_to_string(d.join("tls-cert.json")).ok())
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .and_then(|v| v.get("sanIps").cloned())
                    .unwrap_or_else(|| json!([]));
                let has_pairing_token = app_data_dir
                    .as_deref()
                    .is_some_and(|d| d.join("pairing-token").is_file());
                network_summary = json!({
                    "tlsSanIps": tls_san_ips,
                    "hasPairingToken": has_pairing_token,
                });

                let db_meta = std::fs::metadata(&self.config.db_path).ok();
                let db_size_bytes = db_meta.as_ref().map(|m| m.len());
                let db_modified_utc = db_meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .map(|st| {
                        let dt: chrono::DateTime<chrono::Utc> = st.into();
                        dt.to_rfc3339()
                    });
                let wal_path = std::path::PathBuf::from(format!("{}-wal", self.config.db_path.display()));
                let wal_size_bytes = std::fs::metadata(&wal_path).ok().map(|m| m.len());
                let schema_version = app_data_dir
                    .as_deref()
                    .and_then(|d| std::fs::read_to_string(d.join("node-identity.json")).ok())
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .and_then(|v| v.get("schemaVersion").and_then(Value::as_u64));
                let migration_history = app_data_dir
                    .as_deref()
                    .and_then(|d| std::fs::read_to_string(d.join("migration-history.json")).ok())
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .unwrap_or(Value::Null);

                database_summary = json!({
                    "path": self.config.db_path.to_string_lossy(),
                    "dbSizeBytes": db_size_bytes,
                    "walSizeBytes": wal_size_bytes,
                    "dbModifiedUtc": db_modified_utc,
                    "journalMode": journal_mode,
                    "schemaVersion": schema_version,
                    "tracksCount": tracks_count,
                    "releasesCount": releases_count,
                    "playlistsCount": playlists_count,
                    "watchedFoldersCount": watched_folders_count,
                    "curationDraftsCount": curation_drafts_count,
                    "migrationHistory": migration_history,
                });
            }

            if opts.include_doctor {
                if let Some(dir) = app_data_dir.as_deref() {
                    let rep = doctor::run_engine_doctor_fast(dir, dragonfish::DEFAULT_CONTROL_PORT);
                    doctor_report_json = json!({
                        "label": format!("Engine ({})", std::env::consts::OS),
                        "dataDir": rep.app_data_dir.to_string_lossy(),
                        "healthy": rep.is_healthy(),
                        "checks": rep.checks,
                    });
                }
            }

            if opts.include_crash_logs {
                if let Some(dir) = app_data_dir.as_deref() {
                    let log_dir = dir.join("logs");
                    for crash_path in crate::diagnostics::list_crash_logs(&log_dir).into_iter().take(5) {
                        let fname = crash_path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "crash.log".to_string());
                        let size_bytes = std::fs::metadata(&crash_path).map(|m| m.len()).unwrap_or(0);
                        if let Ok(raw) = std::fs::read_to_string(&crash_path) {
                            let tail = if raw.len() > 16 * 1024 {
                                let mut start = raw.len() - 16 * 1024;
                                while start < raw.len() && !raw.is_char_boundary(start) {
                                    start += 1;
                                }
                                raw[start..].to_string()
                            } else {
                                raw
                            };
                            crash_logs_json.push(json!({
                                "fileName": fname,
                                "sizeBytes": size_bytes,
                                "tail": tail,
                            }));
                        }
                    }
                }
            }
        }

        let scan_status = self
            .library
            .as_mut()
            .and_then(|lib| lib.request("folders.scan.status", &json!({}), idle).ok())
            .unwrap_or(Value::Null);
        let watched_folders = if idle {
            self.library
                .as_mut()
                .and_then(|lib| lib.request("folders.list", &json!({}), true).ok())
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        };

        let is_container = std::path::Path::new("/.dockerenv").exists()
            || app_data_dir
                .as_deref()
                .is_some_and(|p| p.to_string_lossy().starts_with("/var/lib/cadence"));
        let cpu_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);

        json!({
            "idle": idle,
            "activity": self.owner.activity(),
            "runtime": {
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "engineId": self.config.engine_id,
                "libraryId": self.config.library_id,
                "label": self.config.label,
                "appDataDir": app_data_dir.as_ref().map(|p| p.to_string_lossy().to_string()),
                "isContainer": is_container,
                "uptimeSecs": now.saturating_duration_since(self.started_at).as_secs(),
                "cpuCount": cpu_count,
            },
            "debugState": debug_state,
            "recentLogs": recent_logs,
            "flightRecorderLogs": flight_recorder_logs,
            "persistedLogTail": persisted_log_tail,
            "database": database_summary,
            "doctor": doctor_report_json,
            "crashLogs": crash_logs_json,
            "curate": curate_summary,
            "scanner": scanner_summary,
            "gemini": gemini_summary,
            "network": network_summary,
            "playback": {
                "activeOutput": self.selected_output(),
                "activity": self.owner.activity(),
                "memoryArena": {
                    "retainedLockedBytes": self.arena.retained_locked_bytes(),
                    "availableBudgetBytes": self.arena.available_budget_bytes(),
                },
            },
            "enrichment": {
                "runtimeState": rt_state,
                "cooldownRemainingSecs": cooldown_secs,
                "currentAlbum": current_album.map(|(id, title)| json!({ "releaseId": id, "title": title })),
                "curatePrepInFlight": curate_prep_in_flight,
                "providerGates": provider_gates,
                "albumStatusCounts": enrichment_counts,
                "recentAlbumErrors": enrichment_errors,
                "recentTrackErrors": track_errors,
                "artworkQueueCount": artwork_queue_count,
                "recentArtworkErrors": artwork_errors,
            },
            "enrichmentAudit": enrichment_audit,
            "smb": {
                "support": smb::get_smb_mount_support(),
                "shares": shares,
            },
            "libraryScan": scan_status,
            "watchedFolders": watched_folders,
            "memoryArena": {
                "retainedLockedBytes": self.arena.retained_locked_bytes(),
                "availableBudgetBytes": self.arena.available_budget_bytes(),
            },
            "build": crate::build_info::current_build_info(),
            "appDataDir": app_data_dir.map(|p| p.to_string_lossy().to_string()),
        })
    }

    fn handle_diagnostics_request_at(&mut self, parsed: &Value, now: Instant) -> Value {
        if parsed.get("engineId").and_then(Value::as_str) != Some(self.config.engine_id.as_str())
            || parsed.get("libraryId").and_then(Value::as_str)
                != Some(self.config.library_id.as_str())
        {
            return json!({ "ok": false, "error": { "code": "identity_mismatch" } });
        }
        let op = parsed.get("operation").and_then(Value::as_str).unwrap_or_default();
        match op {
            "diagnostics.status" => {
                json!({ "ok": true, "data": crate::diagnostics::get_state() })
            }
            "diagnostics.control" => {
                let action = parsed
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("set_mode");
                match action {
                    "set_mode" => {
                        let raw_mode = parsed
                            .get("mode")
                            .and_then(Value::as_str)
                            .unwrap_or("off");
                        let mode = match raw_mode {
                            "debug" => crate::diagnostics::CaptureMode::Debug,
                            "diagnostic_capture" => crate::diagnostics::CaptureMode::DiagnosticCapture,
                            "off" => crate::diagnostics::CaptureMode::Off,
                            _ => return json!({ "ok": false, "error": { "code": "invalid_payload", "message": "Invalid diagnostics mode" } }),
                        };
                        let state = crate::diagnostics::set_mode(mode);
                        json!({ "ok": true, "data": state })
                    }
                    "flush_if_idle" => match crate::diagnostics::flush_if_idle() {
                        Ok(state) => json!({ "ok": true, "data": state }),
                        Err(msg) => json!({ "ok": false, "error": { "code": "deferred_until_idle", "message": msg } }),
                    },
                    "clear_logs" => match crate::diagnostics::clear_logs() {
                        Ok(state) => json!({ "ok": true, "data": state }),
                        Err(msg) => json!({ "ok": false, "error": { "code": "invalid_payload", "message": msg } }),
                    },
                    _ => json!({ "ok": false, "error": { "code": "invalid_payload", "message": "Unsupported diagnostics.control action" } }),
                }
            }
            "diagnostics.snapshot" => {
                let opts = DiagnosticsSnapshotOptions::from_request(parsed);
                let snapshot = self.build_diagnostics_snapshot_data_with_opts(now, &opts);
                json!({ "ok": true, "data": snapshot })
            }
            "diagnostics.enrichment.forensics" => {
                if self.ensure_storage_idle_at(now).is_err() {
                    return json!({
                        "ok": false,
                        "error": {
                            "code": "deferred_until_idle",
                            "message": "Playback or cooldown is active; stop playback and wait 30s to inspect cadence.db."
                        }
                    });
                }
                let Some(db) = self.db.as_ref() else {
                    return json!({
                        "ok": false,
                        "error": { "code": "not_ready", "message": "Database is not open." }
                    });
                };
                let query = enrichment::forensics::ForensicsQuery {
                    album_query: parsed.get("albumQuery").and_then(Value::as_str).map(str::to_string),
                    genre_query: parsed.get("genreQuery").and_then(Value::as_str).map(str::to_string),
                    release_id: parsed.get("releaseId").and_then(Value::as_str).map(str::to_string),
                    limit: parsed.get("limit").and_then(Value::as_u64).map(|n| n as usize),
                };
                let conn = db.conn.lock();
                match enrichment::forensics::analyze_enrichment_and_genres(&conn, &query) {
                    Ok(report) => json!({ "ok": true, "data": report }),
                    Err(msg) => json!({ "ok": false, "error": { "code": "invalid_payload", "message": msg } }),
                }
            }
            "diagnostics.support.scenarios" => {
                json!({
                    "ok": true,
                    "data": {
                        "scenarios": crate::support_bundle::support_scenarios(),
                    }
                })
            }
            "diagnostics.support.preview" => {
                let scenario = parsed
                    .get("scenarioId")
                    .and_then(Value::as_str)
                    .unwrap_or("catalogue_duplicate_art_or_tags");
                let engine_url = parsed.get("activeEngineUrl").and_then(Value::as_str);
                let mut opts = DiagnosticsSnapshotOptions::default();
                opts.include_enrichment_audit = scenario == "catalogue_duplicate_art_or_tags";
                let snapshot = self.build_diagnostics_snapshot_data_with_opts(now, &opts);
                let preview = crate::support_bundle::build_support_preview(
                    scenario,
                    engine_url,
                    true,
                    None,
                    Some(&snapshot),
                );
                json!({ "ok": true, "data": preview })
            }
            "diagnostics.support.bundle" => {
                let scenario = parsed
                    .get("scenarioId")
                    .and_then(Value::as_str)
                    .unwrap_or("catalogue_duplicate_art_or_tags")
                    .to_string();
                let consent_granted = parsed
                    .get("consentGranted")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let redact_paths = parsed.get("redactPaths").and_then(Value::as_bool);
                let include_base64 = parsed
                    .get("includeBase64")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let user_notes = parsed
                    .get("userNotes")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let mut opts = DiagnosticsSnapshotOptions::default();
                opts.include_enrichment_audit = scenario == "catalogue_duplicate_art_or_tags";
                let snapshot = self.build_diagnostics_snapshot_data_with_opts(now, &opts);
                let output_dir = self
                    .config
                    .db_path
                    .parent()
                    .map(|p| p.join("logs").join("support-bundles"))
                    .unwrap_or_else(|| std::env::temp_dir().join("cadence-support-bundles"));
                let req = crate::support_bundle::SupportBundleRequest {
                    scenario_id: scenario,
                    user_notes,
                    contact_email: parsed
                        .get("contactEmail")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    webhook_url: None,
                    redact_paths,
                    consent_granted,
                    active_engine_url: parsed
                        .get("activeEngineUrl")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    active_engine_reachable: Some(true),
                    active_engine_probe_error: None,
                    engine_snapshot: Some(snapshot),
                    enrichment_forensics: None,
                    frontend_context: parsed.get("frontendContext").cloned(),
                };
                match crate::support_bundle::generate_support_bundle_to_dir(&output_dir, req) {
                    Ok(bundle) => {
                        let encoded_zip = if include_base64 {
                            std::fs::read(&bundle.zip_path).ok().and_then(|bytes| {
                                if bytes.len() <= 500_000 {
                                    Some(encode_base64_bytes(&bytes))
                                } else {
                                    None
                                }
                            })
                        } else {
                            None
                        };
                        json!({
                            "ok": true,
                            "data": {
                                "bundle": bundle,
                                "bundleBase64": encoded_zip,
                            }
                        })
                    }
                    Err(msg) => json!({ "ok": false, "error": { "code": "invalid_payload", "message": msg } }),
                }
            }
            _ => json!({ "ok": false, "error": { "code": "unsupported_capability" } }),
        }
    }

    fn handle_curate_request_at(&mut self, parsed: &Value, now: Instant) -> Value {
        let engine_ok = parsed.get("engineId").and_then(Value::as_str) == Some(self.config.engine_id.as_str());
        let library_ok = parsed.get("libraryId").and_then(Value::as_str) == Some(self.config.library_id.as_str());
        if !engine_ok || !library_ok {
            return json!({ "ok": false, "error": { "code": "identity_mismatch" } });
        }
        let op = parsed.get("operation").and_then(Value::as_str).unwrap_or("");
        match op {
            "curate.draft.save" => {
                let Ok(input) = serde_json::from_value::<curate::CurateDraftInput>(parsed["draft"].clone()) else {
                    return json!({ "ok": false, "error": { "code": "invalid_payload" } });
                };
                match self.save_curate_draft(input) {
                    Ok(rec) => json!({ "ok": true, "data": rec }),
                    Err(e) => curate_err_json(e),
                }
            }
            "curate.dry_run" => {
                let Some(draft_id) = parsed.get("draftId").and_then(Value::as_str) else {
                    return json!({ "ok": false, "error": { "code": "invalid_payload" } });
                };
                match self.dry_run_curate_draft_at(draft_id, now) {
                    Ok(rep) => json!({ "ok": true, "data": rep }),
                    Err(e) => curate_err_json(e),
                }
            }
            "curate.approve" => {
                let (Some(draft_id), Some(hash), Some(cmd_id)) = (
                    parsed.get("draftId").and_then(Value::as_str),
                    parsed.get("approvalHash").and_then(Value::as_str),
                    parsed.get("commandId").and_then(Value::as_str),
                ) else {
                    return json!({ "ok": false, "error": { "code": "invalid_payload" } });
                };
                match self.approve_curate_draft_at(draft_id, hash, cmd_id, now) {
                    Ok(rec) => json!({ "ok": true, "data": rec }),
                    Err(e) => curate_err_json(e),
                }
            }
            "curate.job.status" => {
                let Some(job_id) = parsed.get("jobId").and_then(Value::as_str) else {
                    return json!({ "ok": false, "error": { "code": "invalid_payload" } });
                };
                match self.get_curate_job(job_id) {
                    Ok(Some(rec)) => json!({ "ok": true, "data": rec }),
                    Ok(None) => json!({ "ok": false, "error": { "code": "not_found" } }),
                    Err(e) => curate_err_json(e),
                }
            }
            _ => json!({ "ok": false, "error": { "code": "unsupported_capability" } }),
        }
    }

    pub(crate) fn try_prepare_async_discovery(
        &mut self,
        body_bytes: &[u8],
        now: Instant,
    ) -> Option<Result<AsyncDiscoveryTask, Value>> {
        if body_bytes.len() > MAX_MESSAGE_BYTES {
            return None;
        }
        let parsed = serde_json::from_slice::<Value>(body_bytes).ok()?;
        let op = parsed.get("operation").and_then(Value::as_str)?;
        let fail = |code: &str, extra: Value| {
            let mut error = json!({ "code": code });
            if let (Some(e), Some(x)) = (error.as_object_mut(), extra.as_object()) {
                e.extend(x.clone());
            }
            json!({ "ok": false, "error": error })
        };

        let kind = match op {
            "renderer.discover" => {
                if parsed.get("protocolVersion").and_then(Value::as_u64) != Some(1) {
                    return Some(Err(fail("incompatible_protocol", json!({}))));
                }
                let allowed = ["protocolVersion", "operation", "engineId", "libraryId", "requestId"];
                let well_formed = parsed.as_object().is_some_and(|o| {
                    o.keys().all(|k| allowed.contains(&k.as_str()))
                        && o.get("requestId")
                            .map_or(true, |v| v.as_str().is_some_and(|s| s.len() <= 64))
                        && o.get("engineId")
                            .map_or(true, |v| v.as_str() == Some(self.config.engine_id.as_str()))
                        && o.get("libraryId")
                            .map_or(true, |v| v.as_str() == Some(self.config.library_id.as_str()))
                });
                if !well_formed {
                    return Some(Err(fail("invalid_payload", json!({}))));
                }
                DiscoveryRequestKind::RendererDiscover {
                    request_id: parsed.get("requestId").cloned(),
                }
            }
            "outputs.scan" => {
                if !self.discovery_in_flight && self.renderer_discovery.is_none() {
                    // Windows Engine handles outputs.scan synchronously via its own extra_op_handler.
                    return None;
                }
                if parsed.get("protocolVersion").and_then(Value::as_u64) != Some(2) {
                    return Some(Err(fail("incompatible_protocol", json!({}))));
                }
                if parsed.get("engineId").and_then(Value::as_str) != Some(self.config.engine_id.as_str())
                    || parsed.get("libraryId").and_then(Value::as_str)
                        != Some(self.config.library_id.as_str())
                {
                    return Some(Err(fail("identity_mismatch", json!({}))));
                }
                DiscoveryRequestKind::OutputsScan
            }
            _ => return None,
        };

        if self.discovery_in_flight {
            return Some(Err(fail("discovery_deferred", json!({ "reason": "in_progress" }))));
        }
        if self.renderer_discovery.is_none() {
            return Some(Err(fail("discovery_unavailable", json!({}))));
        }
        match self.ensure_storage_idle_at(now) {
            Ok(()) => {}
            Err(RuntimeError::TransportNotIdle) => {
                return Some(Err(fail(
                    "discovery_deferred",
                    json!({ "reason": "playback_active" }),
                )))
            }
            Err(RuntimeError::CooldownActive { remaining_ms }) => {
                return Some(Err(fail(
                    "discovery_deferred",
                    json!({ "reason": "cooldown_active", "retryAfterMs": remaining_ms }),
                )))
            }
            Err(_) => return Some(Err(fail("not_ready", json!({})))),
        }
        if let Some(last) = self.last_discovery_at {
            let elapsed = now.saturating_duration_since(last);
            if elapsed < renderer_discovery::MIN_DISCOVERY_INTERVAL {
                let retry = (renderer_discovery::MIN_DISCOVERY_INTERVAL - elapsed).as_millis() as u64;
                return Some(Err(fail(
                    "discovery_deferred",
                    json!({ "reason": "rate_limited", "retryAfterMs": retry.max(1) }),
                )));
            }
        }
        let Some(discovery) = self.renderer_discovery.take() else {
            return Some(Err(fail("discovery_unavailable", json!({}))));
        };
        self.discovery_in_flight = true;
        self.last_discovery_at = Some(now);
        Some(Ok(AsyncDiscoveryTask { kind, discovery }))
    }

    pub(crate) fn finish_renderer_discovery(
        &mut self,
        discovery: Box<dyn renderer_discovery::RendererDiscovery>,
    ) {
        self.renderer_discovery = Some(discovery);
        self.discovery_in_flight = false;
    }

    pub(crate) fn try_prepare_async_curate(
        &self,
        body_bytes: &[u8],
        now: Instant,
    ) -> Option<Result<CurateAsyncPrepTask, Value>> {
        if !self.curate_worker_active || body_bytes.len() > MAX_MESSAGE_BYTES {
            return None;
        }
        let parsed = serde_json::from_slice::<Value>(body_bytes).ok()?;
        let op = parsed.get("operation").and_then(Value::as_str)?;
        if !matches!(op, "curate.dry_run" | "curate.approve") {
            return None;
        }
        let protocol_version = parsed.get("protocolVersion").and_then(Value::as_u64)?;
        if protocol_version != 1 && protocol_version != 2 {
            return None;
        }
        if parsed.get("engineId").and_then(Value::as_str) != Some(self.config.engine_id.as_str())
            || parsed.get("libraryId").and_then(Value::as_str)
                != Some(self.config.library_id.as_str())
        {
            return Some(Err(json!({ "ok": false, "error": { "code": "identity_mismatch" } })));
        }
        if self.ensure_storage_idle_at(now).is_err() {
            // Fall through to the synchronous, zero-music-disk-I/O deferred path
            // in `handle_curate_request_at` so commits queue in SQLite immediately.
            return None;
        }

        let Some(draft_id) = parsed.get("draftId").and_then(Value::as_str) else {
            return Some(Err(json!({ "ok": false, "error": { "code": "invalid_payload" } })));
        };
        let kind = match op {
            "curate.dry_run" => CurateAsyncPrepKind::DryRun {
                draft_id: draft_id.to_string(),
            },
            "curate.approve" => {
                let (Some(hash), Some(cmd_id)) = (
                    parsed.get("approvalHash").and_then(Value::as_str),
                    parsed.get("commandId").and_then(Value::as_str),
                ) else {
                    return Some(Err(json!({ "ok": false, "error": { "code": "invalid_payload" } })));
                };
                CurateAsyncPrepKind::Approve {
                    draft_id: draft_id.to_string(),
                    approval_hash: hash.to_string(),
                    command_id: cmd_id.to_string(),
                }
            }
            _ => return None,
        };

        let track_id: Option<String> = self.db.as_ref().and_then(|db| {
            db.conn
                .lock()
                .query_row(
                    "SELECT track_id FROM remote_curate_drafts WHERE draft_id=?1",
                    rusqlite::params![draft_id],
                    |r| r.get::<_, String>(0),
                )
                .ok()
        });
        let public_track_pair = track_id.as_ref().and_then(|raw| {
            self.public_track_ids
                .get(raw)
                .map(|pub_id| (raw.clone(), pub_id.clone()))
        });
        let v2_auth_check = if protocol_version == 2 {
            if let Some(raw) = track_id.as_ref() {
                let public = self.public_track_ids.get(raw).unwrap_or(raw);
                let Some(path) = self.track_files.get(public) else {
                    return Some(Err(json!({ "ok": false, "error": { "code": "unauthorized_path" } })));
                };
                let Some(lib) = self.library.as_ref() else {
                    return Some(Err(json!({ "ok": false, "error": { "code": "unauthorized_path" } })));
                };
                Some((lib.roots().to_vec(), path.clone()))
            } else {
                None
            }
        } else {
            None
        };

        Some(Ok(CurateAsyncPrepTask {
            db_path: self.config.db_path.clone(),
            music_read_only: self.music_read_only,
            idle_gate: Arc::clone(&self.idle_gate),
            protocol_version,
            public_track_pair,
            v2_auth_check,
            kind,
        }))
    }
}

pub(crate) fn execute_async_curate_prep(db: &AppDb, task: &CurateAsyncPrepTask) -> Value {
    if !task.idle_gate.is_transport_storage_idle() {
        let code = if task.protocol_version == 2 {
            "deferred_until_idle"
        } else {
            "not_ready"
        };
        return json!({ "ok": false, "error": { "code": code } });
    }
    if let Some((roots, path)) = &task.v2_auth_check {
        if library::open_authorized(roots, path).is_err() {
            return json!({ "ok": false, "error": { "code": "unauthorized_path" } });
        }
    }

    let mut response = match &task.kind {
        CurateAsyncPrepKind::DryRun { draft_id } => {
            match curate::dry_run_draft(db, draft_id, task.music_read_only) {
                Ok(rep) => json!({ "ok": true, "data": rep }),
                Err(e) => curate_err_json(e),
            }
        }
        CurateAsyncPrepKind::Approve {
            draft_id,
            approval_hash,
            command_id,
        } => match curate::approve_draft(
            db,
            draft_id,
            approval_hash,
            command_id,
            task.music_read_only,
        ) {
            Ok(rec) => {
                task.idle_gate.wake_curate();
                json!({ "ok": true, "data": rec })
            }
            Err(e) => curate_err_json(e),
        },
    };

    if task.protocol_version == 2 {
        if let Some((raw, pub_id)) = &task.public_track_pair {
            let map = HashMap::from([(raw.clone(), pub_id.clone())]);
            project_track_tokens(&mut response, &map);
        }
    }
    response
}

pub(crate) enum CurateAsyncPrepKind {
    DryRun {
        draft_id: String,
    },
    Approve {
        draft_id: String,
        approval_hash: String,
        command_id: String,
    },
}

pub(crate) struct CurateAsyncPrepTask {
    pub db_path: PathBuf,
    pub music_read_only: bool,
    pub idle_gate: Arc<enrichment::worker::EnrichmentIdleGate>,
    pub protocol_version: u64,
    pub public_track_pair: Option<(String, String)>,
    pub v2_auth_check: Option<(Vec<PathBuf>, PathBuf)>,
    pub kind: CurateAsyncPrepKind,
}

fn curate_err_json(err: curate::RemoteCurateError) -> Value {
    let code = match err {
        curate::RemoteCurateError::RevisionConflict => "stale_revision",
        curate::RemoteCurateError::DraftNotFound | curate::RemoteCurateError::TrackNotFound => "not_found",
        curate::RemoteCurateError::ReadOnlyRoot(_) => "read_only_root",
        curate::RemoteCurateError::ExternalFileChanged => "external_file_changed",
        curate::RemoteCurateError::DuplicateApproval => "duplicate_approval",
        curate::RemoteCurateError::TransportNotIdle | curate::RemoteCurateError::CooldownActive { .. } => "not_ready",
        curate::RemoteCurateError::RootLeasedByOtherWriter(_) => "root_leased",
        _ => "invalid_payload",
    };
    json!({ "ok": false, "error": { "code": code } })
}

fn load_track_identifiers(db:&AppDb,files:&HashMap<String,PathBuf>)->Result<HashMap<String,String>,RuntimeError>{
    let conn=db.conn.lock();
    let mut stmt=conn.prepare("SELECT id,file_path FROM tracks").map_err(|e|RuntimeError::Database(e.to_string()))?;
    let rows=stmt.query_map([],|r|Ok((PathBuf::from(r.get::<_,String>(1)?),r.get::<_,String>(0)?))).map_err(|e|RuntimeError::Database(e.to_string()))?.collect::<Result<HashMap<_,_>,_>>().map_err(|e|RuntimeError::Database(e.to_string()))?;
    Ok(files.iter().filter_map(|(public,path)|rows.get(path).map(|raw|(public.clone(),raw.clone()))).collect())
}

fn load_catalog_projection(
    db: &AppDb,
) -> Result<(Vec<CatalogTrack>, HashMap<String, PathBuf>), RuntimeError> {
    let conn = db.conn.lock();
    let mut credits_by_track: HashMap<String, Vec<CatalogTrackCredit>> = HashMap::new();
    {
        let mut cstmt = conn
            .prepare(
                "SELECT tac.track_id, tac.canonical_artist_id, ca.name, tac.role, NULLIF(TRIM(ca.mbid), '')
                 FROM track_artist_credits tac
                 JOIN canonical_artists ca ON ca.id = tac.canonical_artist_id
                 JOIN tracks t ON t.id = tac.track_id
                 WHERE t.is_online != 0
                 ORDER BY tac.track_id ASC, tac.credit_order ASC, tac.rowid ASC",
            )
            .map_err(|e| RuntimeError::Database(e.to_string()))?;
        let credit_rows = cstmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })
            .map_err(|e| RuntimeError::Database(e.to_string()))?;
        for row in credit_rows {
            let (track_id, artist_id, name, role, mbid) =
                row.map_err(|e| RuntimeError::Database(e.to_string()))?;
            let clean_name = name.trim();
            if clean_name.is_empty() || enrichment::matcher::is_missing_track_artist(clean_name) {
                continue;
            }
            let entry = credits_by_track.entry(track_id).or_default();
            if entry.len() < 12 {
                entry.push(CatalogTrackCredit {
                    artist_id,
                    name: clean_name.to_string(),
                    role,
                    mbid: mbid.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                });
            }
        }
    }

    let mut stmt = conn
        .prepare(
            "SELECT t.id,
                    COALESCE(NULLIF(TRIM(ov_trk_title.value_text), ''), t.title),
                    COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), t.artist_credit),
                    COALESCE(NULLIF(TRIM(ov_album.value_text), ''), t.album_title),
                    t.duration_secs,
                    t.file_path,
                    t.format,
                    t.sample_rate,
                    t.bit_depth,
                    t.track_number,
                    t.disc_number,
                    COALESCE(
                        CAST(NULLIF(TRIM(ov_trk_year.value_text), '') AS INTEGER),
                        CAST(NULLIF(TRIM(ov_rel_year.value_text), '') AS INTEGER),
                        t.release_year,
                        r.release_year
                    ),
                    t.release_id,
                    COALESCE(
                        NULLIF(TRIM(ov_album_artist.value_text), ''),
                        NULLIF(TRIM(t.album_artist), ''),
                        NULLIF(TRIM(r.artist_credit), '')
                    ),
                    CASE WHEN COALESCE(r.is_compilation, 0) != 0 OR COALESCE(t.is_compilation, 0) != 0 THEN 1 ELSE 0 END,
                    COALESCE(NULLIF(TRIM(r.folder_name), ''), NULLIF(TRIM(t.folder_name), '')),
                    CASE WHEN ov_album.value_text IS NOT NULL AND TRIM(ov_album.value_text) != '' THEN 1 ELSE 0 END,
                    NULLIF(TRIM(ov_trk_artist.credit_provenance), '')
             FROM tracks t
             LEFT JOIN releases r ON t.release_id = r.id
             LEFT JOIN metadata_overlays ov_album
                 ON ov_album.entity_type = 'release' AND ov_album.entity_id = t.release_id AND ov_album.field_name = 'album'
             LEFT JOIN metadata_overlays ov_album_artist
                 ON ov_album_artist.entity_type = 'release' AND ov_album_artist.entity_id = t.release_id AND ov_album_artist.field_name = 'album_artist'
             LEFT JOIN metadata_overlays ov_rel_year
                 ON ov_rel_year.entity_type = 'release' AND ov_rel_year.entity_id = t.release_id AND ov_rel_year.field_name = 'year'
             LEFT JOIN metadata_overlays ov_trk_title
                 ON ov_trk_title.entity_type = 'track' AND ov_trk_title.entity_id = t.id AND ov_trk_title.field_name = 'track_title'
             LEFT JOIN metadata_overlays ov_trk_artist
                 ON ov_trk_artist.entity_type = 'track' AND ov_trk_artist.entity_id = t.id AND ov_trk_artist.field_name = 'track_artist'
             LEFT JOIN metadata_overlays ov_trk_year
                 ON ov_trk_year.entity_type = 'track' AND ov_trk_year.entity_id = t.id AND ov_trk_year.field_name = 'year'
             WHERE t.is_online != 0
             ORDER BY COALESCE(NULLIF(TRIM(ov_album.value_text), ''), t.album_title) ASC,
                      t.release_id ASC,
                      COALESCE(t.disc_number, 1) ASC,
                      COALESCE(t.track_number, 0) ASC,
                      COALESCE(NULLIF(TRIM(ov_trk_title.value_text), ''), t.title) ASC,
                      t.id ASC",
        )
        .map_err(|e| RuntimeError::Database(e.to_string()))?;

    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, f64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<i64>>(7)?,
                row.get::<_, Option<i64>>(8)?,
                row.get::<_, Option<i64>>(9)?,
                row.get::<_, Option<i64>>(10)?,
                row.get::<_, Option<i64>>(11)?,
                row.get::<_, Option<String>>(12)?,
                row.get::<_, Option<String>>(13)?,
                row.get::<_, i64>(14)?,
                row.get::<_, Option<String>>(15)?,
                row.get::<_, i64>(16)? != 0,
                row.get::<_, Option<String>>(17)?,
            ))
        })
        .map_err(|e| RuntimeError::Database(e.to_string()))?;

    let mut catalog = Vec::new();
    let mut track_files = HashMap::new();
    let mut used_ids = HashSet::new();

    for row in rows {
        let (
            raw_id,
            title,
            artist,
            album,
            duration_secs,
            file_path,
            raw_format,
            raw_sample_rate,
            raw_bit_depth,
            raw_track_number,
            raw_disc_number,
            raw_release_year,
            raw_release_id,
            raw_album_artist,
            raw_is_compilation,
            raw_folder_name,
            has_album_overlay,
            raw_artist_provenance,
        ) = row.map_err(|e| RuntimeError::Database(e.to_string()))?;
        let token_id = sanitize_or_hash_token(&raw_id, &mut used_ids);
        let safe_duration = if duration_secs.is_finite() && (0.001..=86_400.0).contains(&duration_secs) {
            duration_secs
        } else {
            1.0
        };
        let normalized_format = raw_format
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_uppercase())
            .or_else(|| {
                std::path::Path::new(&file_path)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_ascii_uppercase())
            });
        let sample_rate = raw_sample_rate
            .filter(|&v| v > 0 && v <= u32::MAX as i64)
            .map(|v| v as u32);
        let bit_depth = raw_bit_depth
            .filter(|&v| v > 0 && v <= u16::MAX as i64)
            .map(|v| v as u16);
        let track_number = raw_track_number
            .filter(|&v| v > 0 && v <= u32::MAX as i64)
            .map(|v| v as u32);
        let disc_number = raw_disc_number
            .filter(|&v| v > 0 && v <= u16::MAX as i64)
            .map(|v| v as u16);
        let release_year = raw_release_year
            .filter(|&v| (1..=u16::MAX as i64).contains(&v))
            .map(|v| v as u16);
        let clean_title = sanitize_display_text(&title, "Untitled");
        let clean_artist = sanitize_display_text(&artist, "Unknown Artist");
        let clean_album = sanitize_display_text(&album, "Unknown Album");
        let release_id = raw_release_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(sanitize_group_token);
        let album_artist = raw_album_artist
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(&clean_artist))
            .map(|s| sanitize_display_text(s, ""))
            .filter(|s| !s.is_empty());
        let edition = derive_clean_edition(
            raw_folder_name.as_deref(),
            &clean_album,
            has_album_overlay,
        );
        let credits = credits_by_track.remove(&raw_id).unwrap_or_default();
        let artist_provenance = raw_artist_provenance
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        catalog.push(CatalogTrack {
            id: token_id.clone(),
            title: clean_title,
            artist: clean_artist,
            album: clean_album,
            duration_seconds: safe_duration,
            release_id,
            album_artist,
            is_compilation: Some(raw_is_compilation != 0),
            edition,
            format: normalized_format,
            sample_rate,
            bit_depth,
            track_number,
            disc_number,
            release_year,
            credits,
            artist_provenance,
        });
        track_files.insert(token_id, PathBuf::from(file_path));
    }

    Ok((catalog, track_files))
}

fn is_valid_v1_token(value: &str) -> bool {
    let bytes = value.as_bytes();
    (1..=128).contains(&bytes.len())
        && value != "local"
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn hash_token_with_prefix(prefix: &str, raw_id: &str, counter: u32) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw_id.as_bytes());
    if counter > 0 {
        hasher.update(counter.to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(prefix.len() + 24);
    hex.push_str(prefix);
    for byte in &digest[..12] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{:02x}", byte);
    }
    hex
}

fn sanitize_group_token(raw_id: &str) -> String {
    if is_valid_v1_token(raw_id) {
        raw_id.to_string()
    } else {
        hash_token_with_prefix("rel_", raw_id, 0)
    }
}

fn sanitize_or_hash_token(raw_id: &str, used_ids: &mut HashSet<String>) -> String {
    if is_valid_v1_token(raw_id) && used_ids.insert(raw_id.to_string()) {
        return raw_id.to_string();
    }
    let mut counter = 0u32;
    loop {
        let hex = hash_token_with_prefix("trk_", raw_id, counter);
        if used_ids.insert(hex.clone()) {
            return hex;
        }
        counter += 1;
    }
}

fn sanitize_display_text(value: &str, fallback: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\t' | '\n'))
        .take(1024)
        .collect();
    if cleaned.trim().is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

fn strip_rip_noise_tokens(input: &str) -> String {
    const TOKENS: &[&str] = &[
        "lossless rip",
        "flac rip",
        "wav rip",
        "eac rip",
        "web rip",
        "cd rip",
        "cd-rip",
        "cdrip",
    ];
    let mut s = input.to_string();
    loop {
        let lower = s.to_ascii_lowercase();
        let mut removed = false;
        for token in TOKENS {
            let mut search_from = 0usize;
            while let Some(rel_idx) = lower[search_from..].find(token) {
                let start = search_from + rel_idx;
                let end = start + token.len();
                let left_ok = start == 0
                    || !lower[..start]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_ascii_alphanumeric());
                let right_ok = end == lower.len()
                    || !lower[end..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphanumeric());
                if left_ok && right_ok {
                    s.replace_range(start..end, " ");
                    removed = true;
                    break;
                }
                search_from = start + token.len();
            }
            if removed {
                break;
            }
        }
        if !removed {
            break;
        }
    }
    // Remove empty brackets created when a rip token was the only text inside `()` or `[]`
    loop {
        let mut trimmed = s.split_whitespace().collect::<Vec<_>>().join(" ");
        for empty in ["()", "[]", "( )", "[ ]", "( - )", "[ - ]"] {
            trimmed = trimmed.replace(empty, " ");
        }
        trimmed = trimmed
            .replace(" )", ")")
            .replace("( ", "(")
            .replace(" ]", "]")
            .replace("[ ", "[")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if trimmed == s {
            break;
        }
        s = trimmed;
    }
    s.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '–' | '—' | '_' | ':')
    })
    .to_string()
}

pub(crate) fn derive_clean_edition(
    raw_folder_name: Option<&str>,
    clean_album: &str,
    has_album_overlay: bool,
) -> Option<String> {
    if has_album_overlay {
        return None;
    }
    let raw = raw_folder_name?.trim();
    if raw.is_empty() {
        return None;
    }
    let sanitized = sanitize_display_text(raw, "");
    let mut cleaned = strip_rip_noise_tokens(&sanitized);
    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case(clean_album.trim()) {
        return None;
    }

    let album_trimmed = clean_album.trim();
    if !album_trimmed.is_empty() {
        let lower_cleaned = cleaned.to_ascii_lowercase();
        let lower_album = album_trimmed.to_ascii_lowercase();
        if let Some(rest) = lower_cleaned.strip_prefix(&lower_album) {
            let boundary_ok = rest.is_empty()
                || rest
                    .chars()
                    .next()
                    .is_some_and(|c| !c.is_ascii_alphanumeric());
            if boundary_ok {
                let offset = cleaned.len().saturating_sub(rest.len());
                let suffix = cleaned[offset..].trim();
                let suffix = suffix
                    .trim_matches(|c: char| {
                        c.is_whitespace() || matches!(c, '-' | '–' | '—' | '_' | ':')
                    })
                    .trim();
                let unwrapped = if (suffix.starts_with('(') && suffix.ends_with(')'))
                    || (suffix.starts_with('[') && suffix.ends_with(']'))
                {
                    suffix[1..suffix.len() - 1].trim()
                } else {
                    suffix
                };
                cleaned = unwrapped.to_string();
            }
        }
    }

    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case(album_trimmed) {
        None
    } else {
        Some(cleaned)
    }
}

fn project_track_tokens(value:&mut Value,ids:&HashMap<String,String>){
    match value{
        Value::Object(object)=>{
            if let Some(id)=object.get_mut("trackId"){if let Some(public)=id.as_str().and_then(|id|ids.get(id)){*id=json!(public);}}
            if let Some(id)=object.get_mut("localTrackId"){if let Some(public)=id.as_str().and_then(|id|ids.get(id)){*id=json!(public);}}
            if object.get("entityType").and_then(Value::as_str)==Some("track"){
                if let Some(id)=object.get_mut("entityId"){if let Some(public)=id.as_str().and_then(|id|ids.get(id)){*id=json!(public);}}
            }
            if let Some(Value::Array(tracks))=object.get_mut("trackIds"){for id in tracks{if let Some(public)=id.as_str().and_then(|id|ids.get(id)){*id=json!(public);}}}
            for nested in object.values_mut(){project_track_tokens(nested,ids);}
        }
        Value::Array(values)=>{for nested in values{project_track_tokens(nested,ids);}}
        _=>{}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestRenderer;
    impl Renderer for TestRenderer {
        fn apply(&mut self, _action: &RendererAction) -> Result<(), RendererError> {
            Ok(())
        }
    }

    #[test]
    fn track_search_pages_cover_a_hundred_thousand_without_storage_reads() {
        let dir = std::env::temp_dir().join(format!("cadence_search_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = HeadlessConfig {
            db_path: dir.join("cadence.db"),
            engine_id: "eng_search".into(), library_id: "lib_search".into(),
            label: "Search test".into(), output: None, headroom_bytes: DEFAULT_CONTAINER_HEADROOM_BYTES,
        };
        let mut rt = HeadlessCoreRuntime::open(config, TestRenderer).unwrap();
        let tracks = (0..100_000).map(|i| CatalogTrack {
            id: format!("t_{i}"), title: format!("Song {i}"), album: "Album".into(),
            artist: "S.Janaki".into(), duration_seconds: 10., ..Default::default()
        }).collect();
        rt.owner.replace_catalog(tracks).unwrap();
        rt.track_index = build_track_index(rt.owner.catalog_tracks(), &rt.catalog_extras);
        rt.last_stopped_at = Some(Instant::now());
        let request = json!({"engineId":"eng_search","libraryId":"lib_search","operation":"catalog.search",
            "protocolVersion":2, "query":"S. Jana","offset":99990});
        let response = rt.request_v2_at(request.clone(),Instant::now());
        assert_eq!(response["data"]["total"],100000);
        assert_eq!(response["data"]["tracks"][9]["id"],"t_99999");
        let mut first = request.clone();
        first["offset"] = json!(0);
        let response = rt.request_v2_at(first,Instant::now());
        assert!(response["data"]["tracks"].as_array().unwrap().len() <= 100);
        assert!(serde_json::to_vec(&response).unwrap().len() <= MAX_MESSAGE_BYTES);
        let mut bad = request;
        bad["libraryId"] = json!("wrong");
        assert_eq!(rt.request_v2_at(bad,Instant::now())["error"]["code"],"identity_mismatch");
        drop(rt);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn playback_stop_immediate_idle_clears_cooldown_while_normal_stop_keeps_it() {
        let dir = std::env::temp_dir().join(format!("cadence_stop_idle_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = HeadlessConfig {
            db_path: dir.join("cadence.db"),
            engine_id: "eng_stop".into(),
            library_id: "lib_stop".into(),
            label: "Stop test".into(),
            output: Some(Output {
                id: "out1".into(),
                label: "Test Out".into(),
                transport: "upnp".into(),
            }),
            headroom_bytes: DEFAULT_CONTAINER_HEADROOM_BYTES,
        };
        let mut rt = HeadlessCoreRuntime::open(config, TestRenderer).unwrap();
        rt.owner.replace_catalog(vec![CatalogTrack {
            id: "t1".into(),
            title: "Song 1".into(),
            album: "Album".into(),
            artist: "Artist".into(),
            duration_seconds: 10.0,
            ..Default::default()
        }]).unwrap();
        rt.renderer.admitted_ids.lock().unwrap().insert("t1".into());
        let now = Instant::now();
        let snap = rt.owner.request(br#"{"protocolVersion":1,"engineId":"eng_stop","libraryId":"lib_stop","operation":"session.snapshot"}"#);
        let mut rev = snap["data"]["revision"].as_u64().unwrap();

        let play_req = json!({
            "protocolVersion": 1,
            "engineId": "eng_stop",
            "libraryId": "lib_stop",
            "operation": "playback.control",
            "commandId": "cmd_play_1",
            "expectedRevision": rev,
            "action": "play",
            "trackId": "t1"
        });
        let play_res = rt.request_at(&serde_json::to_vec(&play_req).unwrap(), now);
        assert_eq!(play_res["ok"], true, "play failed: {play_res}");
        rev = play_res["data"]["revision"].as_u64().unwrap();

        let normal_stop = json!({
            "protocolVersion": 1,
            "engineId": "eng_stop",
            "libraryId": "lib_stop",
            "operation": "playback.control",
            "commandId": "cmd_stop_1",
            "expectedRevision": rev,
            "action": "stop"
        });
        let stop_res = rt.request_at(&serde_json::to_vec(&normal_stop).unwrap(), now);
        assert_eq!(stop_res["ok"], true, "normal stop failed: {stop_res}");
        assert!(matches!(rt.ensure_storage_idle_at(now), Err(RuntimeError::CooldownActive { .. })));
        assert!(rt.idle_gate.cooldown_remaining_ms() > 0);
        rev = stop_res["data"]["revision"].as_u64().unwrap();

        let play_req_2 = json!({
            "protocolVersion": 1,
            "engineId": "eng_stop",
            "libraryId": "lib_stop",
            "operation": "playback.control",
            "commandId": "cmd_play_2",
            "expectedRevision": rev,
            "action": "play",
            "trackId": "t1"
        });
        let play_res_2 = rt.request_at(&serde_json::to_vec(&play_req_2).unwrap(), now);
        assert_eq!(play_res_2["ok"], true, "second play failed: {play_res_2}");
        rev = play_res_2["data"]["revision"].as_u64().unwrap();

        let immediate_stop = json!({
            "protocolVersion": 1,
            "engineId": "eng_stop",
            "libraryId": "lib_stop",
            "operation": "playback.control",
            "commandId": "cmd_stop_2",
            "expectedRevision": rev,
            "action": "stop",
            "immediateIdle": true
        });
        let imm_res = rt.request_at(&serde_json::to_vec(&immediate_stop).unwrap(), now);
        assert_eq!(imm_res["ok"], true, "immediate stop failed: {imm_res}");
        assert!(rt.ensure_storage_idle_at(now).is_ok());
        assert_eq!(rt.idle_gate.cooldown_remaining_ms(), 0);
        drop(rt);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "manual scale measurement"]
    fn enrichment_review_scale_measurement() {
        let dir = std::env::temp_dir().join(format!("cadence_review_scale_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let rt = HeadlessCoreRuntime::open(HeadlessConfig {
            db_path: dir.join("cadence.db"), engine_id: "review".into(), library_id: "library".into(),
            label: "Review".into(), output: None, headroom_bytes: DEFAULT_CONTAINER_HEADROOM_BYTES,
        }, TestRenderer).unwrap();
        {
            let conn = rt.db.as_ref().unwrap().conn.lock();
            conn.execute_batch("BEGIN;
                INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Root','/music','local','native',CURRENT_TIMESTAMP);
                WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<899)
                INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) SELECT printf('r%04d',i),'Album','/music','Album','Artist',CURRENT_TIMESTAMP FROM n;
                WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<5999)
                INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at)
                SELECT printf('t%05d',i),printf('r%04d',i%900),'m','/music','Album',printf('/music/%d.flac',i),printf('%d.flac',i),100,1,'Song','Artist','Album',1,1,180.0,'FLAC',1,CURRENT_TIMESTAMP FROM n;
                INSERT INTO enrichment_album_state(release_id,status,proposal_json) SELECT id,'needs_review','{\"reviewReleaseFields\":[\"year\"]}' FROM releases;
                INSERT INTO enrichment_track_state(track_id,release_id,status,reason_code) SELECT id,release_id,'needs_review','ambiguous_credit' FROM tracks;
                COMMIT;").unwrap();
            let start = Instant::now();
            let mut offset = 0;
            loop {
                let rows = enrichment::schema::list_enrichment_review_items(&conn, 200, offset).unwrap();
                if rows.len() <= 200 { break; }
                offset += 200;
            }
            eprintln!("900 releases, 6000 tracks, all pages: {:?}", start.elapsed());
            assert_eq!(offset, 7600);
        }
        let start = Instant::now();
        let mut request = json!({"offset":0, "limit":200});
        let mut count = 0;
        loop {
            let (page, _) = enrichment::handle_enrichment_request(
                rt.db.as_ref().unwrap(), &rt.enrichment_idle_gate(), "enrichment.review.list",
                &request, &std::collections::HashMap::new(),
            );
            assert_eq!(page["ok"], true, "{page}");
            count += page["data"]["items"].as_array().unwrap().len();
            if page["data"]["nextOffset"].is_null() { break; }
            request["offset"] = page["data"]["nextOffset"].clone();
            request["snapshotId"] = page["data"]["snapshotId"].clone();
        }
        assert_eq!(count, 7800);
        eprintln!("Windowed review pages: {:?}", start.elapsed());
        drop(rt);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn enrichment_review_pages_are_idle_guarded_and_project_public_track_ids() {
        let dir = std::env::temp_dir().join(format!("cadence_review_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut rt = HeadlessCoreRuntime::open(HeadlessConfig {
            db_path: dir.join("cadence.db"),
            engine_id: "review".into(),
            library_id: "library".into(),
            label: "Review".into(),
            output: None,
            headroom_bytes: DEFAULT_CONTAINER_HEADROOM_BYTES,
        }, TestRenderer).unwrap();
        {
            let conn = rt.db.as_ref().unwrap().conn.lock();
            conn.execute_batch("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Root','/music','local','native',CURRENT_TIMESTAMP);
                INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Album','/music','Album','Artist',CURRENT_TIMESTAMP);
                INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at) VALUES('raw','r','m','/music','Album','/music/t.flac','t.flac',100,1,'Song','Artist','Album',1,1,180.0,'FLAC',1,CURRENT_TIMESTAMP);
                INSERT INTO enrichment_track_state(track_id,release_id,status,reason_code) VALUES('raw','r','needs_review','ambiguous_credit');
                INSERT INTO enrichment_album_state(release_id,status,vetoes_json) VALUES('r','no_match','[{\"code\":\"TRACK_COUNT_MISMATCH\"}]');").unwrap();
        }
        rt.public_track_ids.insert("raw".into(), "public-token".into());
        let request = |offset| json!({"engineId":"review","libraryId":"library","operation":"enrichment.review.list","limit":1,"offset":offset});
        let first = rt.request_v2_at(request(0), Instant::now());
        assert_eq!(first["data"]["items"][0]["field"], "album");
        assert_eq!(first["data"]["items"][0]["status"], "no_match");
        assert_eq!(first["data"]["items"][0]["reason"], "TRACK_COUNT_MISMATCH");
        assert_eq!(first["data"]["nextOffset"], 1);
        let mut continuation = request(1);
        assert!(first["data"]["snapshotId"].is_string());
        continuation["snapshotId"] = first["data"]["snapshotId"].clone();
        let second = rt.request_v2_at(continuation.clone(), Instant::now());
        assert_eq!(second["data"]["items"][0]["trackId"], "public-token");
        assert_eq!(second["data"]["items"][0]["field"], "track_artist");
        assert_eq!(second["data"]["items"][0]["reason"], "ambiguous_credit");
        assert!(second["data"]["nextOffset"].is_null());
        assert_eq!(rt.request_v2_at(request(2), Instant::now())["data"]["items"], json!([]));
        rt.db.as_ref().unwrap().conn.lock().execute(
            "UPDATE enrichment_album_state SET status='needs_review', proposal_json=?1",
            rusqlite::params![json!({"reviewReleaseFields":["year"],"tracks":[{"localTrackId":"raw","reviewFields":["track_title","track_artist"]}]}).to_string()],
        ).unwrap();
        assert_eq!(rt.request_v2_at(continuation, Instant::now())["error"]["code"], "not_ready");
        let title = rt.request_v2_at(request(2), Instant::now());
        assert_eq!(title["data"]["items"][0]["field"], "track_title");
        assert_eq!(title["data"]["items"][0]["trackId"], "public-token");
        let year = rt.request_v2_at(request(3), Instant::now());
        assert_eq!(year["data"]["items"][0]["field"], "year");
        assert!(year["data"]["nextOffset"].is_null());
        rt.db.as_ref().unwrap().conn.lock().execute(
            "UPDATE enrichment_album_state SET proposal_json=?1",
            rusqlite::params![json!({"reviewReleaseFields":["year","year"],"tracks":["invalid",{"localTrackId":"raw","reviewFields":["track_title","track_title"]}]}).to_string()],
        ).unwrap();
        assert_eq!(rt.request_v2_at(request(3), Instant::now())["data"]["items"][0]["field"], "year");
        assert!(rt.request_v2_at(request(3), Instant::now())["data"]["nextOffset"].is_null());
        rt.db.as_ref().unwrap().conn.lock().execute("UPDATE enrichment_album_state SET proposal_json='invalid'", []).unwrap();
        assert_eq!(rt.request_v2_at(request(2), Instant::now())["data"]["items"], json!([]));
        rt.public_track_ids.clear();
        assert_eq!(rt.request_v2_at(request(1), Instant::now())["error"]["code"], "not_ready");
        rt.idle_gate.set_transport_active(true);
        assert_eq!(rt.request_v2_at(request(0), Instant::now())["error"]["code"], "transport_busy");
        rt.idle_gate.set_transport_active(false);
        assert_eq!(rt.request_v2_at(request(0), Instant::now())["error"]["code"], "transport_busy");
        drop(rt);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn headless_decisions_project_public_track_tokens_and_enforce_idle_guard() {
        let dir = std::env::temp_dir().join(format!("cadence_decisions_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut rt = HeadlessCoreRuntime::open(HeadlessConfig {
            db_path: dir.join("cadence.db"),
            engine_id: "dec".into(),
            library_id: "library".into(),
            label: "Dec".into(),
            output: None,
            headroom_bytes: DEFAULT_CONTAINER_HEADROOM_BYTES,
        }, TestRenderer).unwrap();
        {
            let conn = rt.db.as_ref().unwrap().conn.lock();
            conn.execute_batch("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Root','/music','local','native',CURRENT_TIMESTAMP);
                INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','7G','/music','7G','Yuvan',CURRENT_TIMESTAMP);
                INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at) VALUES('raw-t2','r','m','/music','7G','/music/02.wav','02.wav',100,1,'Track 2','Harish','7G',2,1,180.0,'WAV',1,CURRENT_TIMESTAMP);").unwrap();
        }
        let pub_t2 = {
            rt.reload_catalog().unwrap();
            rt.public_track_ids
                .get("raw-t2")
                .cloned()
                .unwrap_or_else(|| {
                    rt.public_track_ids.insert("raw-t2".into(), "pub-t2".into());
                    rt.track_db_ids.insert("pub-t2".into(), "raw-t2".into());
                    "pub-t2".into()
                })
        };

        let detail = rt.request_v2_at(json!({
            "engineId":"dec","libraryId":"library","operation":"enrichment.album.detail","releaseId":"r"
        }), Instant::now());
        assert_eq!(detail["ok"], true, "{detail}");
        let rev = detail["data"]["decisionRevision"].clone();
        let sig = detail["data"]["sourceSignature"].clone();

        let saved = rt.request_v2_at(json!({
            "engineId":"dec","libraryId":"library","operation":"enrichment.decisions.save",
            "releaseId":"r","expectedRevision":rev,"sourceSignature":sig,"idempotencyKey":"hl-t2",
            "changes":[{"trackId": pub_t2,"field":"track_title","operation":"set","value":"Kanaa Kaanum"}]
        }), Instant::now());
        assert_eq!(saved["ok"], true, "{saved}");

        let preview = rt.request_v2_at(json!({
            "engineId":"dec","libraryId":"library","operation":"enrichment.restore.preview",
            "releaseId":"r","scope":"album"
        }), Instant::now());
        assert_eq!(preview["ok"], true, "{preview}");
        let expected_pub = rt.public_track_ids.get("raw-t2").map(String::as_str).unwrap_or("raw-t2");
        assert_eq!(preview["data"]["items"][0]["trackId"], expected_pub);
        assert_eq!(preview["data"]["affectedCount"], 1);

        let undone = rt.request_v2_at(json!({
            "engineId":"dec","libraryId":"library","operation":"enrichment.decisions.undo",
            "releaseId":"r","expectedRevision":saved["data"]["decisionRevision"],
            "decisionId":saved["data"]["lastDecisionId"]
        }), Instant::now());
        assert_eq!(undone["ok"], true, "{undone}");
        assert_eq!(undone["data"]["overlays"].as_array().unwrap().len(), 0);

        // Active playback allows user decision saves into SQLite (deferring catalog reload
        // until idle + cooldown), while restore previews and undo remain idle-gated.
        let dirty_before = rt.idle_gate.catalog_dirty_version();
        rt.idle_gate.set_transport_active(true);
        let saved_during_play = rt.request_v2_at(json!({
            "engineId":"dec","libraryId":"library","operation":"enrichment.decisions.save",
            "releaseId":"r","expectedRevision":undone["data"]["decisionRevision"],"sourceSignature":sig,"idempotencyKey":"hl-during-play",
            "changes":[{"trackId": pub_t2,"field":"track_title","operation":"set","value":"Kanaa While Playing"}]
        }), Instant::now());
        assert_eq!(saved_during_play["ok"], true, "{saved_during_play}");
        assert!(rt.idle_gate.catalog_dirty_version() > dirty_before, "decision save during playback must defer catalog reload via dirty flag");
        assert_eq!(rt.request_v2_at(json!({
            "engineId":"dec","libraryId":"library","operation":"enrichment.restore.preview",
            "releaseId":"r","scope":"album"
        }), Instant::now())["error"]["code"], "transport_busy");
        rt.idle_gate.set_transport_active(false);
        assert_eq!(rt.request_v2_at(json!({
            "engineId":"dec","libraryId":"library","operation":"enrichment.decisions.undo",
            "releaseId":"r","expectedRevision":saved_during_play["data"]["decisionRevision"]
        }), Instant::now())["error"]["code"], "transport_busy");

        drop(rt);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn curate_restart_preserves_the_original_cooldown_deadline() {
        let dir = std::env::temp_dir().join(format!("cadence_guard_{}", uuid::Uuid::new_v4()));
        let data_dir = dir.join("data");
        let music_dir = dir.join("music");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&music_dir).unwrap();
        let config = HeadlessConfig {
            db_path: data_dir.join("cadence.db"),
            engine_id: "eng_guard".into(),
            library_id: "lib_guard".into(),
            label: "Guard Test Engine".into(),
            output: None,
            headroom_bytes: DEFAULT_CONTAINER_HEADROOM_BYTES,
        };
        let mut rt = HeadlessCoreRuntime::open(config.clone(), TestRenderer).unwrap();
        let request = json!({
            "engineId": "eng_guard",
            "libraryId": "lib_guard",
            "operation": "curate.draft.save",
        });
        assert_ne!(
            rt.request_v2_at(request.clone(), Instant::now())["error"]["code"],
            "deferred_until_idle"
        );

        rt.configure_library(vec![music_dir.clone()]).unwrap();
        let stopped_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64 - 15_000;
        rt.db.as_ref().unwrap().conn.lock().execute(
            "INSERT INTO engine_transport_guard VALUES (1, 0, ?1)",
            rusqlite::params![stopped_ms],
        ).unwrap();
        drop(rt);

        let mut rt = HeadlessCoreRuntime::open(config, TestRenderer).unwrap();
        rt.configure_library(vec![music_dir]).unwrap();
        let persisted_stop: u64 = rt.db.as_ref().unwrap().conn.lock().query_row(
            "SELECT stopped_ms FROM engine_transport_guard WHERE id=1",
            [],
            |row| row.get(0),
        ).unwrap();
        let blocked_enrichment = rt.request_v2_at(
            json!({
                "engineId": "eng_guard",
                "libraryId": "lib_guard",
                "operation": "enrichment.restore.preview",
                "releaseId": "r1",
                "scope": "album",
            }),
            Instant::now(),
        );
        // Curate draft/queue operations remain allowed to stage intent in SQLite during cooldown
        // (zero music-drive I/O); execution waits until cooldown completes.
        let during_cooldown = rt.request_v2_at(request.clone(), Instant::now());
        let after_deadline = rt.request_v2_at(request, Instant::now() + Duration::from_secs(16));
        drop(rt);
        std::fs::remove_dir_all(dir).unwrap();

        assert_eq!(persisted_stop, stopped_ms);
        assert_eq!(blocked_enrichment["error"]["code"], "transport_busy");
        assert_ne!(during_cooldown["error"]["code"], "deferred_until_idle");
        assert_ne!(after_deadline["error"]["code"], "deferred_until_idle");
    }

    #[test]
    fn core_protocol_exposes_diagnostics_status_control_and_snapshot() {
        let dir = std::env::temp_dir().join(format!(
            "cadence_core_diag_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("cadence.db");

        let mut rt = HeadlessCoreRuntime::open(
            HeadlessConfig {
                db_path,
                engine_id: "eng_diag".into(),
                library_id: "lib_diag".into(),
                label: "Diag Test Engine".into(),
                output: None,
                headroom_bytes: DEFAULT_CONTAINER_HEADROOM_BYTES,
            },
            TestRenderer,
        )
        .unwrap();

        let status_req = serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_diag",
            "libraryId": "lib_diag",
            "operation": "diagnostics.status",
        }))
        .unwrap();
        let status_resp = rt.request(&status_req);
        assert_eq!(status_resp["ok"], true, "{status_resp}");
        assert!(status_resp["data"]["ringCapacity"].as_u64().unwrap_or(0) > 0);

        let bad_ctrl = serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_diag",
            "libraryId": "lib_diag",
            "operation": "diagnostics.control",
            "action": "set_mode",
            "mode": "invalid_mode",
        }))
        .unwrap();
        let bad_resp = rt.request(&bad_ctrl);
        assert_eq!(bad_resp["ok"], false);
        assert_eq!(bad_resp["error"]["code"], "invalid_payload");

        let snap_req = serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_diag",
            "libraryId": "lib_diag",
            "operation": "diagnostics.snapshot",
        }))
        .unwrap();
        let snap_resp = rt.request(&snap_req);
        assert_eq!(snap_resp["ok"], true, "{snap_resp}");
        assert_eq!(snap_resp["data"]["idle"], true);
        assert!(snap_resp["data"]["enrichment"].is_object());
        assert!(snap_resp["data"]["enrichmentAudit"].is_null());
        assert!(snap_resp["data"]["database"].is_object());
        assert!(snap_resp["data"]["doctor"].is_object());
        assert!(snap_resp["data"]["runtime"].is_object());
        assert!(snap_resp["data"]["smb"].is_object());
        assert!(snap_resp["data"]["memoryArena"].is_object());

        let snap_audit_req = serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_diag",
            "libraryId": "lib_diag",
            "operation": "diagnostics.snapshot",
            "includeEnrichmentAudit": true,
        }))
        .unwrap();
        let snap_audit_resp = rt.request(&snap_audit_req);
        assert_eq!(snap_audit_resp["ok"], true, "{snap_audit_resp}");
        assert!(snap_audit_resp["data"]["enrichmentAudit"].is_object());

        let forensics_req = serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_diag",
            "libraryId": "lib_diag",
            "operation": "diagnostics.enrichment.forensics",
        }))
        .unwrap();
        let forensics_resp = rt.request(&forensics_req);
        assert_eq!(forensics_resp["ok"], true, "{forensics_resp}");
        assert!(forensics_resp["data"]["genreSummary"].is_object());

        let scenarios_req = serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_diag",
            "libraryId": "lib_diag",
            "operation": "diagnostics.support.scenarios",
        }))
        .unwrap();
        let scenarios_resp = rt.request(&scenarios_req);
        assert_eq!(scenarios_resp["ok"], true, "{scenarios_resp}");
        assert!(scenarios_resp["data"]["scenarios"].as_array().is_some_and(|a| !a.is_empty()));

        let preview_req = serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_diag",
            "libraryId": "lib_diag",
            "operation": "diagnostics.support.preview",
            "scenarioId": "catalogue_duplicate_art_or_tags",
        }))
        .unwrap();
        let preview_resp = rt.request(&preview_req);
        assert_eq!(preview_resp["ok"], true, "{preview_resp}");
        assert_eq!(preview_resp["data"]["scenarioId"], "catalogue_duplicate_art_or_tags");

        let bundle_req = serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_diag",
            "libraryId": "lib_diag",
            "operation": "diagnostics.support.bundle",
            "scenarioId": "catalogue_duplicate_art_or_tags",
            "consentGranted": true,
        }))
        .unwrap();
        let bundle_resp = rt.request(&bundle_req);
        assert_eq!(bundle_resp["ok"], true, "{bundle_resp}");
        assert!(bundle_resp["data"]["bundle"]["fileName"].is_string());
        assert!(bundle_resp["data"]["bundleBase64"].as_str().is_some_and(|s| !s.is_empty()));

        let _ = rt.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn encode_base64_bytes(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod artwork_changes_tests;

fn compact_search(input: &str) -> String {
    input.chars().filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
        .flat_map(char::to_lowercase).collect()
}

// Build during catalogue admission only. A search never opens SQLite or music storage.
fn build_track_index(tracks: &[CatalogTrack], extras: &HashMap<String, Value>) -> Vec<(usize, String)> {
    let mut index: Vec<_> = tracks.iter().enumerate().map(|(i, t)| {
        let mut fields = vec![t.title.as_str(), &t.artist, &t.album,
            t.album_artist.as_deref().unwrap_or_default(), t.format.as_deref().unwrap_or_default()];
        fields.extend(t.credits.iter().map(|credit| credit.name.as_str()));
        if let Some(extra) = extras.get(&t.id) {
            fields.extend(["composerName","folderName"].iter().filter_map(|key| extra[*key].as_str()));
        }
        let year = t.release_year.map(|v| v.to_string()).unwrap_or_default();
        fields.push(&year);
        (i, compact_search(&fields.join("\0")))
    }).collect();
    index.sort_unstable_by_key(|(i, _)| {
        let t = &tracks[*i];
        (&t.album, &t.release_id, t.disc_number, t.track_number, *i)
    });
    index
}
