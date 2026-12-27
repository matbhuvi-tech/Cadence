//! Phase 6: TrueNAS SCALE Dragonfish 24.04 packaging, container bootstrap,
//! state persistence, mount/ACL validation, fixed listener readiness (`4040` / `18890`),
//! pre-flight memory & `CAP_IPC_LOCK` verification, and versioned backup/rollback.
//!
//! Invariants enforced:
//! 1. **Zero Disk I/O during playback:** identity, certificate, and SQLite initialization,
//!    plus pre-upgrade snapshot backups, run strictly at startup/shutdown while transport
//!    is `Idle`. `/music` is mounted read-only (`ro`) by default.
//! 2. **Explicit Advertised LAN Address & Fixed Port Readiness:** validates `CADENCE_ADVERTISED_IP`
//!    (rejecting loopback, unspecified, link-local, multicast, and CGNAT/VPN `100.64.0.0/10`)
//!    and binds fixed listeners (`4040` control, `18890` media). Any port conflict fails
//!    readiness immediately rather than binding an unadvertised fallback port.
//! 3. **TrueNAS Dragonfish Mount & Non-Root ACL Hygiene:** verifies `/var/lib/cadence` is
//!    writable by the non-root `568:568` (`apps`) user/group, separate from `/music` and
//!    bounded `/tmp`, and enforces read-only `/music` access by default.
//! 4. **Pre-Flight Memory Lock & Cgroup Admission Verification:** checks `CAP_IPC_LOCK` vs
//!    `RLIMIT_MEMLOCK` and cgroup v2 memory headroom before accepting controller sessions.
//! 5. **Versioned State Backup & Rollback:** creates consistent pre-upgrade backups of
//!    `cadence.db`, `node-identity.json`, and `tls-cert.json`, blocks incompatible future
//!    schemas, and restores matching backups cleanly on rollback.

use super::SharedTrackBuffers;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::renderer_discovery::{
    DiscoveredRendererEndpoint, RendererDiscovery, SsdpRendererDiscovery,
};
use super::upnp_session::{
    apply_reconcile_probe_to_runtime, inspect_rs130_description, load_or_seed_renderer_profiles,
    load_track_media_meta, query_renderer_state, send_simple_avtransport_action,
    validate_advertised_lan_ip, ActiveMediaSession, CoreMediaServer, CorePacerConfig,
    RendererPacerProfileFile, RendererPacingValues, Rs130DeviceDescriptor, TrackMediaMeta,
    TransportReport, UpnpBridgeRenderer,
};
use super::{
    AsyncDiscoveryTask, DiscoveryRequestKind, HeadlessConfig, HeadlessCoreRuntime, MemoryLocker,
    PlatformProbe, RuntimeError, SystemMemoryLocker, SystemPlatformProbe,
    DEFAULT_CONTAINER_HEADROOM_BYTES,
};
use crate::core_session::{
    Output, Renderer, RendererAction, RendererError, MAX_MESSAGE_BYTES,
};

/// Default HTTPS/WSS controller port for TrueNAS Dragonfish deployments.
pub const DEFAULT_CONTROL_PORT: u16 = 4040;

/// Default HTTP UPnP media port for paced UPnP renderer delivery.
pub const DEFAULT_MEDIA_PORT: u16 = 18890;

/// Stable v1 output slot identifier for Linux UPnP renderer projections.
const DEFAULT_UPNP_OUTPUT_ID: &str = "upnp-renderer";

/// Current persistent Dragonfish state/schema version.
pub const DRAGONFISH_SCHEMA_VERSION: u32 = 1;

/// Default TrueNAS SCALE `apps` user/group ID.
pub const DEFAULT_TRUENAS_APPS_UID: u32 = 568;
pub const DEFAULT_TRUENAS_APPS_GID: u32 = 568;

#[derive(Clone, Debug)]
pub struct DragonfishConfig {
    pub app_data_dir: PathBuf,
    pub music_mount_dir: PathBuf,
    pub tmp_dir: PathBuf,
    pub music_read_only: bool,
    pub expected_uid: u32,
    pub expected_gid: u32,
    pub advertised_ip: String,
    pub allow_loopback_for_tests: bool,
    pub control_bind_addr: SocketAddr,
    pub media_bind_addr: SocketAddr,
    pub label: String,
    pub pinned_rs130_udn: Option<String>,
    pub headroom_bytes: u64,
    pub min_lockable_bytes: u64,
    pub app_version: String,
    pub schema_version: u32,
}

impl Default for DragonfishConfig {
    fn default() -> Self {
        Self {
            app_data_dir: PathBuf::from("/var/lib/cadence"),
            music_mount_dir: PathBuf::from("/music"),
            tmp_dir: PathBuf::from("/tmp"),
            music_read_only: true,
            expected_uid: DEFAULT_TRUENAS_APPS_UID,
            expected_gid: DEFAULT_TRUENAS_APPS_GID,
            advertised_ip: String::new(),
            allow_loopback_for_tests: false,
            control_bind_addr: SocketAddr::from(([0, 0, 0, 0], DEFAULT_CONTROL_PORT)),
            media_bind_addr: SocketAddr::from(([0, 0, 0, 0], DEFAULT_MEDIA_PORT)),
            label: "Cadence Core".into(),
            pinned_rs130_udn: None,
            headroom_bytes: DEFAULT_CONTAINER_HEADROOM_BYTES,
            min_lockable_bytes: 64 * 1024 * 1024,
            app_version: env!("CARGO_PKG_VERSION").into(),
            schema_version: DRAGONFISH_SCHEMA_VERSION,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedNodeIdentity {
    pub engine_id: String,
    pub library_id: String,
    pub label: String,
    pub pinned_rs130_udn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_renderer_udn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_renderer_label: Option<String>,
    pub schema_version: u32,
    pub app_version: String,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedTlsCertificate {
    pub sha256_fingerprint: String,
    pub subject_cn: String,
    pub san_ips: Vec<String>,
    pub cert_pem: String,
    pub key_pem_path: String,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupManifest {
    pub tag: String,
    pub app_version: String,
    pub schema_version: u32,
    pub engine_id: String,
    pub library_id: String,
    pub tls_fingerprint_sha256: String,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragonfishError {
    InvalidAdvertisedAddress(String),
    MountValidation(String),
    MusicMountReadOnly,
    InsufficientLockLimit {
        available_lock_bytes: u64,
        required_lock_bytes: u64,
        cap_ipc_lock: bool,
    },
    InsufficientMemoryBudget {
        available_budget_bytes: u64,
        required_budget_bytes: u64,
        headroom_bytes: u64,
    },
    PortConflict {
        role: &'static str,
        addr: SocketAddr,
        detail: String,
    },
    IncompatibleSchemaVersion {
        found_version: u32,
        supported_version: u32,
    },
    StatePersistence(String),
    Runtime(RuntimeError),
    RecipeValidation(String),
}

impl DragonfishError {
    pub fn user_message(&self) -> String {
        match self {
            Self::InvalidAdvertisedAddress(msg) => format!(
                "Invalid CADENCE_ADVERTISED_IP: {}. Configure a reachable wired LAN IPv4 address on TrueNAS Dragonfish.",
                msg
            ),
            Self::MountValidation(msg) => format!(
                "TrueNAS Dragonfish mount/ACL validation failed: {}",
                msg
            ),
            Self::MusicMountReadOnly => {
                "Music dataset (/music) is mounted read-only in playback-only mode; file writes are prohibited.".into()
            }
            Self::InsufficientLockLimit {
                available_lock_bytes,
                required_lock_bytes,
                ..
            } => format!(
                "Container locked-memory limit ({} bytes) is below minimum required ({} bytes). Add capability CAP_IPC_LOCK (securityContext.capabilities.add: [\"IPC_LOCK\"]) in the TrueNAS Dragonfish Custom App.",
                available_lock_bytes, required_lock_bytes
            ),
            Self::InsufficientMemoryBudget {
                available_budget_bytes,
                required_budget_bytes,
                headroom_bytes,
            } => format!(
                "Container available lockable memory budget ({} bytes after {} bytes headroom) is below minimum required ({} bytes). Increase the container memory limit in TrueNAS Dragonfish.",
                available_budget_bytes, headroom_bytes, required_budget_bytes
            ),
            Self::PortConflict { role, addr, detail } => format!(
                "Fixed {} listener failed to bind on {}: {}. Ensure no conflicting app occupies the port on TrueNAS.",
                role, addr, detail
            ),
            Self::IncompatibleSchemaVersion {
                found_version,
                supported_version,
            } => format!(
                "Persistent state at /var/lib/cadence uses schema version {} which is newer than supported version {}. Restore the matching versioned backup before rolling back the image.",
                found_version, supported_version
            ),
            Self::StatePersistence(msg) => format!("Persistent state error: {}", msg),
            Self::Runtime(err) => format!("Core runtime initialization failed: {:?}", err),
            Self::RecipeValidation(msg) => format!("Dragonfish recipe validation error: {}", msg),
        }
    }
}

struct DragonfishRenderer {
    bridge: Arc<Mutex<Option<UpnpBridgeRenderer>>>,
    registry: Arc<Mutex<LinuxRendererRegistry>>,
    ssdp_interface_ip: Option<Ipv4Addr>,
    allow_loopback_for_tests: bool,
    require_selected_renderer: Arc<AtomicBool>,
    track_meta: Arc<Mutex<HashMap<String, TrackMediaMeta>>>,
    db_path: PathBuf,
}

impl DragonfishRenderer {
    fn ensure_track_meta_loaded(&self, track_id: &str) {
        let missing = self
            .track_meta
            .lock()
            .map(|g| !g.contains_key(track_id))
            .unwrap_or(true);
        if missing {
            if let Ok(fresh) = load_track_media_meta(&self.db_path) {
                if let Ok(mut guard) = self.track_meta.lock() {
                    *guard = fresh;
                }
            }
        }
    }
}

struct LinuxRendererRegistry {
    app_data_dir: PathBuf,
    renderer_profiles: RendererPacerProfileFile,
    renderer_pacing_overrides: HashMap<String, RendererPacingValues>,
    media_server_addr: SocketAddr,
    advertised_ip: Ipv4Addr,
    active_session: Arc<Mutex<Option<Arc<ActiveMediaSession>>>>,
    paused_flag: Arc<AtomicBool>,
    shared_buffers: SharedTrackBuffers,
    track_meta: Arc<Mutex<HashMap<String, TrackMediaMeta>>>,
    discovered_control_url: Arc<Mutex<Option<String>>>,
    bridge_slot: Arc<Mutex<Option<UpnpBridgeRenderer>>>,
    selected_udn: Option<String>,
    selected_label: Option<String>,
    discovered: HashMap<String, DiscoveredRendererEndpoint>,
    manual_override: Option<Rs130DeviceDescriptor>,
    allow_loopback_for_tests: bool,
}

fn format_descriptor_label(desc: &Rs130DeviceDescriptor) -> String {
    match desc
        .model_name
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        Some(model) if !desc.friendly_name.contains(model) => {
            format!("{} ({})", desc.friendly_name, model)
        }
        _ => desc.friendly_name.clone(),
    }
}

fn offline_renderer_label(saved_label: &Option<String>) -> String {
    match saved_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(label) => {
            if label.ends_with(" (Offline)") {
                label.to_string()
            } else {
                format!("{label} (Offline)")
            }
        }
        None => "UPnP Renderer (Offline)".into(),
    }
}

impl LinuxRendererRegistry {
    fn device_from_endpoint(ep: &DiscoveredRendererEndpoint) -> Rs130DeviceDescriptor {
        Rs130DeviceDescriptor {
            udn: ep.renderer.udn.clone(),
            friendly_name: ep.renderer.label.clone(),
            model_name: ep.renderer.model.clone(),
            model_description: ep.model_description.clone(),
            manufacturer: ep.renderer.manufacturer.clone(),
            description_url: ep.description_url.clone(),
            control_url: ep.control_url.clone(),
        }
    }

    fn build_bridge(&self, device: Rs130DeviceDescriptor) -> UpnpBridgeRenderer {
        let (_profile_id, base_config) = self.renderer_profiles.resolve_for_device(&device);
        let pacer_config = self
            .renderer_pacing_overrides
            .get(&normalize_renderer_udn(&device.udn))
            .copied()
            .map(|values| values.apply_to(base_config))
            .unwrap_or(base_config);
        UpnpBridgeRenderer {
            device,
            established_uri: None,
            pacer_config,
            media_server_addr: self.media_server_addr,
            advertised_ip: self.advertised_ip,
            active_session: Arc::clone(&self.active_session),
            paused_flag: Arc::clone(&self.paused_flag),
            shared_buffers: Arc::clone(&self.shared_buffers),
            track_meta: Arc::clone(&self.track_meta),
        }
    }

    fn bind_device(&mut self, device: Rs130DeviceDescriptor, label: String) {
        let norm_udn = normalize_renderer_udn(&device.udn);
        if let Ok(mut ctrl) = self.discovered_control_url.lock() {
            *ctrl = Some(device.control_url.clone());
        }
        let bridge = self.build_bridge(device);
        if let Ok(mut guard) = self.bridge_slot.lock() {
            *guard = Some(bridge);
        }
        self.selected_udn = Some(norm_udn);
        self.selected_label = Some(label);
    }

    fn clear_active_bridge(&self) {
        if let Ok(mut ctrl) = self.discovered_control_url.lock() {
            *ctrl = None;
        }
        if let Ok(mut guard) = self.bridge_slot.lock() {
            *guard = None;
        }
    }

    fn active_bridge_udn(&self) -> Option<String> {
        self.bridge_slot
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|b| normalize_renderer_udn(&b.device.udn)))
    }

    fn list_outputs_json(&self) -> Vec<Value> {
        let active_udn = self.active_bridge_udn().or_else(|| self.selected_udn.clone());
        let mut items: Vec<(String, String, Value)> = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for (norm_udn, ep) in &self.discovered {
            seen.insert(norm_udn.clone());
            let is_active = active_udn.as_deref() == Some(norm_udn.as_str());
            items.push((
                ep.renderer.label.clone(),
                ep.renderer.udn.clone(),
                json!({
                    "id": ep.renderer.udn,
                    "udn": ep.renderer.udn,
                    "displayName": ep.renderer.label,
                    "label": ep.renderer.label,
                    "transport": "upnp",
                    "isActive": is_active,
                    "isAvailable": true,
                    "manufacturer": ep.renderer.manufacturer,
                    "model": ep.renderer.model,
                    "capability": {
                        "evidence": if ep.renderer.capability.from_sink_protocol_info { "sink_protocol_info" } else { "none" },
                        "pcm": ep.renderer.capability.pcm.as_str(),
                        "dsd": ep.renderer.capability.dsd.as_str(),
                    }
                }),
            ));
        }

        if let Some(desc) = &self.manual_override {
            let norm_udn = normalize_renderer_udn(&desc.udn);
            if seen.insert(norm_udn.clone()) {
                let label = format_descriptor_label(desc);
                let is_active = active_udn.as_deref() == Some(norm_udn.as_str());
                items.push((
                    label.clone(),
                    desc.udn.clone(),
                    json!({
                        "id": desc.udn,
                        "udn": desc.udn,
                        "displayName": label,
                        "label": label,
                        "transport": "upnp",
                        "isActive": is_active,
                        "isAvailable": true,
                        "manufacturer": desc.manufacturer,
                        "model": desc.model_name,
                    }),
                ));
            }
        }

        items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        items.into_iter().map(|(_, _, value)| value).collect()
    }

    fn verify_bound_selected_endpoint(
        &self,
        selected_norm: &str,
    ) -> Option<DiscoveredRendererEndpoint> {
        let desc_url = self
            .bridge_slot
            .lock()
            .ok()
            .and_then(|g| {
                g.as_ref()
                    .filter(|b| normalize_renderer_udn(&b.device.udn) == selected_norm)
                    .map(|b| b.device.description_url.clone())
            })?;
        let policy = super::renderer_discovery::DestinationPolicy {
            allow_loopback: self.allow_loopback_for_tests,
        };
        let limits = super::renderer_discovery::DiscoveryLimits {
            ssdp_window: Duration::ZERO,
            io_timeout: Duration::from_millis(1500),
            total_deadline: Duration::from_secs(2),
            max_candidates: 1,
        };
        match super::renderer_discovery::probe_description_url(&desc_url, policy, &limits) {
            Ok(ep) if normalize_renderer_udn(&ep.renderer.udn) == selected_norm => Some(ep),
            _ => None,
        }
    }

    fn apply_discovery_endpoints(
        &mut self,
        endpoints: Vec<DiscoveredRendererEndpoint>,
        can_rebind_idle: bool,
    ) -> Option<Output> {
        self.discovered.clear();
        for ep in endpoints {
            self.discovered
                .insert(normalize_renderer_udn(&ep.renderer.udn), ep);
        }
        if !can_rebind_idle || self.manual_override.is_some() {
            return None;
        }
        let selected_norm = self.selected_udn.clone()?;
        let verified = self.discovered.get(&selected_norm).cloned().or_else(|| {
            let ep = self.verify_bound_selected_endpoint(&selected_norm)?;
            self.discovered.insert(selected_norm.clone(), ep.clone());
            Some(ep)
        });
        if let Some(ep) = verified {
            let label = ep.renderer.label.clone();
            let device = Self::device_from_endpoint(&ep);
            self.bind_device(device, label.clone());
            Some(Output {
                id: DEFAULT_UPNP_OUTPUT_ID.into(),
                label,
                transport: "upnp".into(),
            })
        } else {
            self.clear_active_bridge();
            Some(Output {
                id: DEFAULT_UPNP_OUTPUT_ID.into(),
                label: offline_renderer_label(&self.selected_label),
                transport: "upnp".into(),
            })
        }
    }

    fn rebind_selected_from_endpoints(
        &mut self,
        endpoints: Vec<DiscoveredRendererEndpoint>,
    ) -> Option<Output> {
        for ep in endpoints {
            self.discovered
                .insert(normalize_renderer_udn(&ep.renderer.udn), ep);
        }
        if self.manual_override.is_some() {
            return None;
        }
        let selected_norm = self.selected_udn.clone()?;
        let ep = self.discovered.get(&selected_norm).cloned()?;
        let label = ep.renderer.label.clone();
        let device = Self::device_from_endpoint(&ep);
        self.bind_device(device, label.clone());
        Some(Output {
            id: DEFAULT_UPNP_OUTPUT_ID.into(),
            label,
            transport: "upnp".into(),
        })
    }

    fn selected_udn_status(&self) -> (Option<String>, bool) {
        (self.selected_udn.clone(), self.active_bridge_udn().is_some())
    }

    fn select_output(&mut self, target_id: &str) -> Result<Output, Value> {
        let target_norm = normalize_renderer_udn(target_id);
        if target_norm.is_empty() {
            return Err(json!({
                "ok": false,
                "error": { "code": "invalid_payload", "message": "Output identifier is required." }
            }));
        }
        let found = if let Some(ep) = self.discovered.get(&target_norm) {
            Some((Self::device_from_endpoint(ep), ep.renderer.label.clone()))
        } else if let Some(desc) = &self.manual_override {
            if normalize_renderer_udn(&desc.udn) == target_norm
                || target_id == DEFAULT_UPNP_OUTPUT_ID
            {
                Some((desc.clone(), format_descriptor_label(desc)))
            } else {
                None
            }
        } else {
            None
        };

        let Some((device, label)) = found else {
            return Err(json!({
                "ok": false,
                "error": {
                    "code": "not_found",
                    "message": "Selected UPnP renderer is unavailable. Refresh devices and try again."
                }
            }));
        };

        let raw_udn = device.udn.clone();
        if let Err(err) = persist_selected_renderer(&self.app_data_dir, Some(&raw_udn), Some(&label))
        {
            return Err(json!({
                "ok": false,
                "error": { "code": "unavailable", "message": err.user_message() }
            }));
        }
        self.bind_device(device, label.clone());
        Ok(Output {
            id: DEFAULT_UPNP_OUTPUT_ID.into(),
            label,
            transport: "upnp".into(),
        })
    }

    fn current_pacing_context(
        &self,
    ) -> Option<(
        String,
        RendererPacingValues,
        RendererPacingValues,
        CorePacerConfig,
    )> {
        let active_udn = self.active_bridge_udn().or_else(|| self.selected_udn.clone())?;
        if let Ok(guard) = self.bridge_slot.lock() {
            if let Some(bridge) = guard.as_ref() {
                let (wired, wifi, base) =
                    self.renderer_profiles.recommendations_for_device(&bridge.device);
                return Some((active_udn, wired, wifi, base));
            }
        }
        if let Some(ep) = self.discovered.get(&active_udn) {
            let desc = Self::device_from_endpoint(ep);
            let (wired, wifi, base) = self.renderer_profiles.recommendations_for_device(&desc);
            return Some((active_udn, wired, wifi, base));
        }
        let (_, base) = self.renderer_profiles.resolve_generic();
        Some((
            active_udn,
            RendererPacingValues::default(),
            RendererPacingValues::default(),
            base,
        ))
    }
}

fn persist_selected_renderer(
    app_data_dir: &Path,
    udn: Option<&str>,
    label: Option<&str>,
) -> Result<(), DragonfishError> {
    let id_path = app_data_dir.join("node-identity.json");
    if !id_path.is_file() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(&id_path)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    let mut id: PersistedNodeIdentity = serde_json::from_str(&raw)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    id.selected_renderer_udn = udn.map(str::to_string);
    id.selected_renderer_label = label.map(str::to_string);
    let bytes = serde_json::to_vec_pretty(&id)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    write_atomic_file(&id_path, &bytes)
}

fn normalize_renderer_udn(udn: &str) -> String {
    udn.trim()
        .strip_prefix("uuid:")
        .or_else(|| udn.trim().strip_prefix("UUID:"))
        .unwrap_or(udn.trim())
        .trim()
        .to_ascii_lowercase()
}

/// Read saved renderer settings once during startup. The pacer thread never accesses SQLite.
fn load_renderer_pacing_overrides(db_path: &Path) -> HashMap<String, RendererPacingValues> {
    if !db_path.is_file() { return HashMap::new(); }
    let Ok(conn) = rusqlite::Connection::open(db_path) else { return HashMap::new() };
    let _ = conn.execute(
        "CREATE TABLE IF NOT EXISTS renderer_pacing_settings (
            renderer_id TEXT PRIMARY KEY,
            config_json TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        )",
        [],
    );
    let Ok(mut statement) = conn.prepare("SELECT renderer_id, config_json FROM renderer_pacing_settings") else {
        return HashMap::new();
    };
    let Ok(rows) = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) else { return HashMap::new() };
    rows.filter_map(|row| row.ok())
        .filter_map(|(id, json)| {
            let values = serde_json::from_str::<RendererPacingValues>(&json).ok()?;
            values.is_valid().then(|| (normalize_renderer_udn(&id), values))
        })
        .collect()
}

impl Renderer for DragonfishRenderer {
    fn apply(&mut self, action: &RendererAction) -> Result<(), RendererError> {
        let initial_err = {
            let mut guard = self
                .bridge
                .lock()
                .map_err(|_| RendererError::DispatchFailed)?;
            if let Some(ref mut bridge) = *guard {
                if let RendererAction::Play { entry, .. } = action {
                    self.ensure_track_meta_loaded(&entry.track_id);
                }
                match bridge.apply(action) {
                    Ok(()) => return Ok(()),
                    Err(err) => err,
                }
            } else if matches!(action, RendererAction::Stop) {
                return Ok(());
            } else if self.allow_loopback_for_tests
                && !self.require_selected_renderer.load(Ordering::Acquire)
            {
                return Ok(());
            } else {
                RendererError::NotSelected
            }
        };

        if let RendererAction::Play { entry, .. } = action {
            if !self.allow_loopback_for_tests
                && matches!(
                    initial_err,
                    RendererError::NotSelected | RendererError::DispatchFailed
                )
            {
                let can_rebind = self
                    .registry
                    .lock()
                    .ok()
                    .is_some_and(|reg| {
                        reg.selected_udn.is_some() && reg.manual_override.is_none()
                    });
                if can_rebind {
                    let (_, endpoints) = SsdpRendererDiscovery::system_on_interface(
                        false,
                        self.ssdp_interface_ip,
                    )
                    .discover_with_endpoints();
                    let rebound = self
                        .registry
                        .lock()
                        .ok()
                        .and_then(|mut reg| reg.rebind_selected_from_endpoints(endpoints))
                        .is_some();
                    if rebound {
                        crate::diag_flight!(
                            crate::diagnostics::DiagCategory::UpnpLifecycle,
                            0,
                            "upnp_play_rebind_retry",
                            "track={}",
                            entry.track_id
                        );
                        let mut guard = self
                            .bridge
                            .lock()
                            .map_err(|_| RendererError::DispatchFailed)?;
                        if let Some(ref mut bridge) = *guard {
                            self.ensure_track_meta_loaded(&entry.track_id);
                            return bridge.apply(action);
                        }
                    }
                }
            }
        }

        Err(initial_err)
    }
}

fn explicit_upnp_desc_url() -> Option<String> {
    for key in ["CADENCE_UPNP_DESC_URL", "CADENCE_RS130_DESC_URL"] {
        if let Ok(url) = std::env::var(key) {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn resolve_explicit_desc_override(pinned_udn: Option<&str>) -> Option<Rs130DeviceDescriptor> {
    let url = explicit_upnp_desc_url()?;
    inspect_rs130_description(&url, pinned_udn).ok()
}

pub struct DragonfishNode<
    P: PlatformProbe = SystemPlatformProbe,
    L: MemoryLocker = SystemMemoryLocker,
> {
    config: DragonfishConfig,
    advertised_ip: Ipv4Addr,
    identity: PersistedNodeIdentity,
    tls_cert: PersistedTlsCertificate,
    runtime: Arc<Mutex<HeadlessCoreRuntime<DragonfishRenderer, P, L>>>,
    media_server: CoreMediaServer,
    control_listen_addr: SocketAddr,
    stop_control: Arc<AtomicBool>,
    control_join: Option<std::thread::JoinHandle<()>>,
    reconcile_join: Option<std::thread::JoinHandle<()>>,
    enrichment_worker: Option<super::enrichment::worker::EnrichmentWorker>,
    curate_worker: Option<super::curate::CurateJobWorker>,
    rec_sync_worker: Option<super::rec_sync::RecSyncWorker>,
    audio_export_worker: Option<super::audio_export::AudioExportWorker>,
    renderer_registry: Arc<Mutex<LinuxRendererRegistry>>,
    require_selected_renderer: Arc<AtomicBool>,
}

impl DragonfishNode<SystemPlatformProbe, SystemMemoryLocker> {
    pub fn bootstrap(config: DragonfishConfig) -> Result<Self, DragonfishError> {
        Self::bootstrap_with_platform(config, SystemPlatformProbe, SystemMemoryLocker)
    }

    /// Creates a consistent, version-tagged backup bundle offline from `/var/lib/cadence`
    /// (for pre-upgrade hooks or CLI `--backup <tag>`).
    pub fn create_versioned_backup_offline(
        app_data_dir: &Path,
        app_version: &str,
        tag: &str,
    ) -> Result<PathBuf, DragonfishError> {
        let id_path = app_data_dir.join("node-identity.json");
        let id_raw = std::fs::read_to_string(&id_path)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        let identity: PersistedNodeIdentity = serde_json::from_str(&id_raw)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;

        let cert_path = app_data_dir.join("tls-cert.json");
        let cert_raw = std::fs::read_to_string(&cert_path)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        let tls_cert: PersistedTlsCertificate = serde_json::from_str(&cert_raw)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;

        create_versioned_backup_at(app_data_dir, app_version, &identity, &tls_cert, tag)
    }

    /// Restores a previously created versioned backup bundle from
    /// `/var/lib/cadence/backups/<tag>/` back into `/var/lib/cadence/`.
    pub fn restore_versioned_backup(
        app_data_dir: &Path,
        tag: &str,
    ) -> Result<BackupManifest, DragonfishError> {
        let safe_tag = sanitize_backup_tag(tag)?;
        let backup_dir = app_data_dir.join("backups").join(&safe_tag);
        let manifest_path = backup_dir.join("backup-manifest.json");
        let manifest_raw = std::fs::read_to_string(&manifest_path).map_err(|e| {
            DragonfishError::StatePersistence(format!(
                "missing backup manifest at {}: {}",
                manifest_path.display(),
                e
            ))
        })?;
        let manifest: BackupManifest = serde_json::from_str(&manifest_raw)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;

        for required in ["cadence.db", "node-identity.json"] {
            let src = backup_dir.join(required);
            if !src.is_file() {
                return Err(DragonfishError::StatePersistence(format!(
                    "backup '{}' is incomplete (missing {})",
                    safe_tag,
                    src.display()
                )));
            }
        }

        // Remove stale WAL/SHM sidecars before restoring the clean VACUUM INTO snapshot
        let _ = std::fs::remove_file(app_data_dir.join("cadence.db-wal"));
        let _ = std::fs::remove_file(app_data_dir.join("cadence.db-shm"));

        for file_name in [
            "cadence.db",
            "node-identity.json",
            "tls-cert.json",
            "tls-cert.pem",
            "tls-key.pem",
            "pairing-token",
            "localhost-pairing.json",
        ] {
            let src = backup_dir.join(file_name);
            if src.is_file() {
                let dest = app_data_dir.join(file_name);
                std::fs::copy(&src, &dest)
                    .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
                if matches!(
                    file_name,
                    "tls-key.pem" | "pairing-token" | "localhost-pairing.json"
                ) {
                    set_private_file_perms(&dest)?;
                }
            }
        }

        Ok(manifest)
    }

    /// Test helper to simulate an incompatible schema upgrade in `node-identity.json`.
    pub fn write_schema_version_for_test(
        app_data_dir: &Path,
        schema_version: u32,
    ) -> Result<(), DragonfishError> {
        let id_path = app_data_dir.join("node-identity.json");
        let raw = std::fs::read_to_string(&id_path)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        let mut id: PersistedNodeIdentity = serde_json::from_str(&raw)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        id.schema_version = schema_version;
        let bytes = serde_json::to_vec_pretty(&id)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        write_atomic_file(&id_path, &bytes)
    }
}

impl<P: PlatformProbe + Clone + 'static, L: MemoryLocker + Clone + 'static> DragonfishNode<P, L> {
    pub fn bootstrap_with_platform(
        config: DragonfishConfig,
        probe: P,
        locker: L,
    ) -> Result<Self, DragonfishError> {
        // 1. Validate advertised reachable LAN IP
        let advertised_ip = validate_advertised_lan_ip(
            &config.advertised_ip,
            config.allow_loopback_for_tests,
        )
        .map_err(DragonfishError::InvalidAdvertisedAddress)?;

        // 2. Validate mounts, non-overlapping paths, and writable `/var/lib/cadence` ACLs
        validate_mounts_and_acls(&config)?;

        // 3. Pre-flight check on CAP_IPC_LOCK / RLIMIT_MEMLOCK and cgroup v2 memory budget
        validate_preflight_memory_and_lock(&config, &probe)?;

        // 4. Load or initialize persistent node identity & check schema compatibility
        let identity = load_or_create_identity(&config)?;

        // 5. Load or initialize persistent TLS certificate metadata + PEM material
        let tls_cert = load_or_create_tls_certificate(&config, advertised_ip, &identity)?;

        // 5b. Load or seed persisted renderer pacing profiles (`/var/lib/cadence/renderer-profiles.json`)
        let renderer_profiles = load_or_seed_renderer_profiles(&config.app_data_dir);

        // 6. Bind fixed media HTTP listener (default 18890) - fail readiness on conflict
        let media_server = CoreMediaServer::bind_with_config(
            config.media_bind_addr,
            advertised_ip.to_string(),
            config.allow_loopback_for_tests,
            2,
            renderer_profiles.resolve_generic().1,
        )
        .map_err(|detail| DragonfishError::PortConflict {
            role: "media",
            addr: config.media_bind_addr,
            detail,
        })?;

        // 7. Bind fixed control listener (default 4040) - fail readiness on conflict
        let control_listener =
            TcpListener::bind(config.control_bind_addr).map_err(|e| DragonfishError::PortConflict {
                role: "control",
                addr: config.control_bind_addr,
                detail: e.to_string(),
            })?;
        let control_listen_addr = control_listener
            .local_addr()
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        let _ = control_listener.set_nonblocking(true);

        // 8. Resolve manual override or persisted UDN target using general AVTransport discovery
        let ssdp_interface_ip = super::renderer_discovery::resolve_ssdp_interface_ip(
            config.advertised_ip.trim().parse::<std::net::Ipv4Addr>().ok(),
        );
        let manual_override = resolve_explicit_desc_override(identity.pinned_rs130_udn.as_deref());
        let saved_udn = identity
            .selected_renderer_udn
            .as_deref()
            .or(identity.pinned_rs130_udn.as_deref())
            .map(normalize_renderer_udn);
        let mut initial_discovered: HashMap<String, DiscoveredRendererEndpoint> = HashMap::new();
        let initial_device = if let Some(ref desc) = manual_override {
            Some(desc.clone())
        } else if !config.allow_loopback_for_tests {
            let (_, endpoints) = SsdpRendererDiscovery::system_on_interface(false, ssdp_interface_ip)
                .discover_with_endpoints();
            for ep in endpoints {
                initial_discovered.insert(normalize_renderer_udn(&ep.renderer.udn), ep);
            }
            saved_udn.as_ref().and_then(|target_udn| {
                initial_discovered
                    .get(target_udn)
                    .map(LinuxRendererRegistry::device_from_endpoint)
            })
        } else {
            None
        };
        let initial_selected_udn = initial_device
            .as_ref()
            .map(|d| normalize_renderer_udn(&d.udn))
            .or(saved_udn.clone());
        let initial_selected_label = initial_device
            .as_ref()
            .map(format_descriptor_label)
            .or_else(|| identity.selected_renderer_label.clone());
        let output_label = if let Some(ref desc) = initial_device {
            format_descriptor_label(desc)
        } else if saved_udn.is_some() {
            offline_renderer_label(&identity.selected_renderer_label)
        } else {
            "No UPnP Renderer Selected".into()
        };

        // 9. Open persistent WAL SQLite database at `/var/lib/cadence/cadence.db`
        let db_path = config.app_data_dir.join("cadence.db");
        let renderer_pacing_overrides = load_renderer_pacing_overrides(&db_path);
        let shared_buffers = Arc::new(Mutex::new(HashMap::new()));
        let track_meta = Arc::new(Mutex::new(HashMap::new()));
        let discovered_control_url = Arc::new(Mutex::new(
            initial_device.as_ref().map(|d| d.control_url.clone()),
        ));
        let active_session = media_server.active_session_arc();
        let paused_flag = media_server.paused_flag_arc();
        let bridge_slot = Arc::new(Mutex::new(None));
        let require_selected_renderer = Arc::new(AtomicBool::new(false));
        let mut registry = LinuxRendererRegistry {
            app_data_dir: config.app_data_dir.clone(),
            renderer_profiles,
            renderer_pacing_overrides,
            media_server_addr: media_server.listen_addr(),
            advertised_ip: media_server.advertised_ip_addr(),
            active_session: Arc::clone(&active_session),
            paused_flag: Arc::clone(&paused_flag),
            shared_buffers: Arc::clone(&shared_buffers),
            track_meta: Arc::clone(&track_meta),
            discovered_control_url: Arc::clone(&discovered_control_url),
            bridge_slot: Arc::clone(&bridge_slot),
            selected_udn: initial_selected_udn,
            selected_label: initial_selected_label,
            discovered: initial_discovered,
            manual_override,
            allow_loopback_for_tests: config.allow_loopback_for_tests,
        };
        if let Some(device) = initial_device {
            let label = format_descriptor_label(&device);
            registry.bind_device(device, label);
        }
        let renderer_registry = Arc::new(Mutex::new(registry));
        let renderer = DragonfishRenderer {
            bridge: Arc::clone(&bridge_slot),
            registry: Arc::clone(&renderer_registry),
            ssdp_interface_ip,
            allow_loopback_for_tests: config.allow_loopback_for_tests,
            require_selected_renderer: Arc::clone(&require_selected_renderer),
            track_meta: Arc::clone(&track_meta),
            db_path: db_path.clone(),
        };

        let headless_cfg = HeadlessConfig {
            db_path: db_path.clone(),
            engine_id: identity.engine_id.clone(),
            library_id: identity.library_id.clone(),
            label: identity.label.clone(),
            output: Some(Output {
                id: DEFAULT_UPNP_OUTPUT_ID.into(),
                label: output_label,
                transport: "upnp".into(),
            }),
            headroom_bytes: config.headroom_bytes,
        };
        let mut rt = HeadlessCoreRuntime::open_with_platform(headless_cfg, renderer, probe, locker)
            .map_err(DragonfishError::Runtime)?;
        rt.set_music_read_only(config.music_read_only);
        // Explicit, authenticated-on-request renderer discovery. Hermetic (loopback) test
        // nodes never emit LAN multicast.
        rt.set_renderer_discovery(Box::new(
            super::renderer_discovery::SsdpRendererDiscovery::system_on_interface(
                config.allow_loopback_for_tests,
                ssdp_interface_ip,
            ),
        ));
        let browse_roots = std::env::var_os("CADENCE_BROWSE_ROOTS")
            .map(|v| std::env::split_paths(&v).collect::<Vec<_>>())
            .unwrap_or_else(|| vec![config.music_mount_dir.clone()]);
        rt.configure_library(browse_roots).map_err(DragonfishError::Runtime)?;
        let pairing_token = load_pairing_token(&config.app_data_dir)?;
        let tls_config=parse_tls(&tls_cert.cert_pem,Path::new(&tls_cert.key_pem_path))?;
        let allow_plaintext_tests=config.allow_loopback_for_tests && std::env::var("CADENCE_TEST_TLS").as_deref()!=Ok("true");
        if let Ok(loaded_meta) = load_track_media_meta(&db_path) {
            if let Ok(mut guard) = track_meta.lock() {
                *guard = loaded_meta;
            }
        }

        let enrichment_worker = if std::env::var("CADENCE_DISABLE_ENRICHMENT").as_deref() != Ok("1") {
            rt.db().map(|db_ref| {
                super::enrichment::worker::EnrichmentWorker::start(
                    db_ref,
                    super::enrichment::worker::EnrichmentWorkerConfig {
                        db_path: db_path.clone(),
                        artwork_dir: rt.artwork_dir(),
                        enable_external: !config.allow_loopback_for_tests
                            && std::env::var("CADENCE_DISABLE_ENRICHMENT_EXTERNAL").as_deref() != Ok("1"),
                    },
                    rt.enrichment_idle_gate(),
                    rt.enrichment_gate_registry(),
                )
            })
        } else {
            None
        };

        let rec_sync_worker = if let Some(rec_cfg) = super::rec_sync::RecSyncConfig::from_env(
            identity.library_id.clone(),
            identity.engine_id.clone(),
        ) {
            let unclean = rt.enrichment_idle_gate().cooldown_remaining_ms() > 0;
            crate::db::AppDb::open_dedicated(&db_path).ok().and_then(|worker_db| {
                super::rec_sync::RecSyncWorker::start(
                    worker_db,
                    rt.listening_events(),
                    rt.enrichment_idle_gate(),
                    rec_cfg,
                    unclean,
                )
                .ok()
            })
        } else {
            None
        };

        // Confirm initial transport idle state only after runtime/recovery cooldown initialization.
        rt.enrichment_idle_gate().confirm_transport_idle();

        let audio_export_worker = if let Some(export_cfg) =
            super::audio_export::AudioExportConfig::from_env(
                identity.library_id.clone(),
                identity.engine_id.clone(),
            )
        {
            crate::db::AppDb::open_dedicated(&db_path).ok().and_then(|worker_db| {
                super::audio_export::AudioExportWorker::start(
                    worker_db,
                    rt.enrichment_idle_gate(),
                    export_cfg,
                )
                .ok()
            })
        } else {
            None
        };

        rt.set_curate_worker_active(true);
        if !config.allow_loopback_for_tests {
            crate::diagnostics::install_panic_hook("cadence-headless", config.app_data_dir.clone());
            let gate_for_diag = rt.enrichment_idle_gate();
            let _ = crate::diagnostics::configure_persistence(
                config.app_data_dir.clone(),
                Arc::new(move || {
                    if gate_for_diag.is_transport_active() {
                        crate::diagnostics::HygieneState::Playing
                    } else {
                        let rem_ms = gate_for_diag.cooldown_remaining_ms();
                        if rem_ms > 0 {
                            crate::diagnostics::HygieneState::Cooldown {
                                remaining_secs: rem_ms.div_ceil(1000).max(1),
                            }
                        } else {
                            crate::diagnostics::HygieneState::Idle
                        }
                    }
                }),
            );
        }
        let curate_worker = Some(super::curate::CurateJobWorker::start(
            db_path.clone(),
            config.music_read_only,
            rt.enrichment_idle_gate(),
        ));

        let idle_gate_rec = rt.enrichment_idle_gate();
        let runtime = Arc::new(Mutex::new(rt));
        let stop_control = Arc::new(AtomicBool::new(false));
        let media_port = media_server.listen_addr().port();

        let rt_ref = Arc::clone(&runtime);
        let stop_ref = Arc::clone(&stop_control);
        let id_copy = identity.clone();
        let cert_copy = tls_cert.clone();
        let music_ro = config.music_read_only;
        let adv_ip_str = advertised_ip.to_string();
        let buffers_ctrl = Arc::clone(&shared_buffers);

        let pacing_metrics = media_server.pacing_metrics_arc();
        let expected_engine = identity.engine_id.clone();
        let expected_library = identity.library_id.clone();
        let registry_for_ops = Arc::clone(&renderer_registry);
        let delivery_ops: ExtraV1OpHandler<_, _, _> = Arc::new(move |req, rt| {
            let op = req["operation"].as_str()?;
            if !matches!(
                op,
                "outputs.list"
                    | "output.select"
                    | "player.upnp_delivery"
                    | "player.upnp_pacer"
                    | "renderer.pacing.get"
                    | "renderer.pacing.save"
            ) {
                return None;
            }
            if req["engineId"].as_str() != Some(expected_engine.as_str()) ||
                req["libraryId"].as_str() != Some(expected_library.as_str()) {
                return Some(json!({"ok": false, "error": {"code": "identity_mismatch"}}));
            }
            if op == "outputs.list" {
                let Ok(reg) = registry_for_ops.lock() else {
                    return Some(json!({"ok": false, "error": {"code": "unavailable"}}));
                };
                return Some(json!({"ok": true, "data": { "outputs": reg.list_outputs_json() }}));
            }
            if op == "output.select" {
                if !rt.output_selection_is_idle() || !rt.output_discovery_is_allowed() {
                    return Some(json!({"ok": false, "error": {"code": "not_ready", "message": "Stop playback and wait for the cooldown before switching UPnP renderers."}}));
                }
                let target_id = req
                    .get("outputId")
                    .or_else(|| req.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                let Ok(mut reg) = registry_for_ops.lock() else {
                    return Some(json!({"ok": false, "error": {"code": "unavailable"}}));
                };
                match reg.select_output(target_id) {
                    Ok(output) => {
                        if rt.set_output(output.clone()).is_err() {
                            return Some(json!({"ok": false, "error": {"code": "not_ready"}}));
                        }
                        return Some(json!({"ok": true, "data": { "output": output }}));
                    }
                    Err(err_val) => return Some(err_val),
                }
            }
            if matches!(op, "renderer.pacing.get" | "renderer.pacing.save") {
                let pacing_ctx = registry_for_ops
                    .lock()
                    .ok()
                    .and_then(|reg| reg.current_pacing_context());
                let Some((renderer_id, wired_rec, wifi_rec, base_cfg)) = pacing_ctx else {
                    return Some(json!({"ok": false, "error": {"code": "not_ready", "message": "Renderer identity is unavailable."}}));
                };
                if req["rendererId"].as_str() != rt.selected_output().map(|output| output.id.as_str()) {
                    return Some(json!({"ok": false, "error": {"code": "not_found", "message": "Select the active UPnP renderer first."}}));
                }
                if op == "renderer.pacing.save" {
                    if !rt.output_selection_is_idle() || !rt.output_discovery_is_allowed() {
                        return Some(json!({
                            "ok": false,
                            "error": {
                                "code": "deferred_until_idle",
                                "message": "Stop playback and wait for the 30s storage cooldown before saving UPnP pacing settings."
                            }
                        }));
                    }
                    let Some(values) = req.get("config").cloned()
                        .and_then(|value| serde_json::from_value::<RendererPacingValues>(value).ok())
                        .filter(|values| values.is_valid()) else {
                        return Some(json!({"ok": false, "error": {"code": "invalid_payload"}}));
                    };
                    let Ok(encoded) = serde_json::to_string(&values) else {
                        return Some(json!({"ok": false, "error": {"code": "invalid_payload"}}));
                    };
                    let Some(db) = rt.db() else {
                        return Some(json!({"ok": false, "error": {"code": "not_ready"}}));
                    };
                    let saved = db.conn.lock().execute(
                        "INSERT INTO renderer_pacing_settings(renderer_id, config_json, updated_at)
                         VALUES (?1, ?2, CURRENT_TIMESTAMP)
                         ON CONFLICT(renderer_id) DO UPDATE SET config_json=excluded.config_json, updated_at=excluded.updated_at",
                        rusqlite::params![renderer_id, encoded],
                    ).is_ok();
                    if !saved {
                        return Some(json!({"ok": false, "error": {"code": "unavailable", "message": "Could not save renderer settings."}}));
                    }
                    if let Ok(mut reg) = registry_for_ops.lock() {
                        reg.renderer_pacing_overrides.insert(renderer_id.clone(), values);
                    }
                    return Some(json!({"ok": true, "data": {
                        "rendererId": renderer_id,
                        "savedConfig": values,
                        "applyStatus": "restart_required"
                    }}));
                }
                let stored = rt.db().and_then(|db| {
                    db.conn.lock().query_row(
                        "SELECT config_json FROM renderer_pacing_settings WHERE renderer_id=?1",
                        rusqlite::params![renderer_id],
                        |row| row.get::<_, String>(0),
                    ).ok()
                }).and_then(|raw| serde_json::from_str::<RendererPacingValues>(&raw).ok());
                let saved_config = stored.unwrap_or_else(|| RendererPacingValues::from_config(base_cfg));
                return Some(json!({"ok": true, "data": {
                    "rendererId": renderer_id,
                    "savedConfig": saved_config,
                    "wiredRecommendation": wired_rec,
                    "wifiRecommendation": wifi_rec
                }}));
            }
            if op == "player.upnp_pacer" {
                if let Some(enabled) = req["enabled"].as_bool() {
                    pacing_metrics.pacer_disabled.store(!enabled, Ordering::Relaxed);
                }
                return Some(json!({"ok": true, "data": {"pacerEnabled": !pacing_metrics.pacer_disabled.load(Ordering::Relaxed)}}));
            }
            Some(json!({"ok": true, "data": pacing_metrics.delivery_snapshot(req)}))
        });

        let registry_for_discovery = Arc::clone(&renderer_registry);
        let discover_complete_handler: DiscoveryCompleteHandler<_, _, _> = Arc::new(
            move |rt, kind, report, endpoints| {
                let can_rebind_idle = rt.output_selection_is_idle();
                let mut outputs_json = Vec::new();
                if let Ok(mut reg) = registry_for_discovery.lock() {
                    let updated_output = reg.apply_discovery_endpoints(endpoints, can_rebind_idle);
                    if let Some(out) = updated_output {
                        let _ = rt.set_output(out);
                    }
                    if matches!(kind, DiscoveryRequestKind::OutputsScan) {
                        outputs_json = reg.list_outputs_json();
                    }
                }
                match kind {
                    DiscoveryRequestKind::OutputsScan => {
                        json!({ "ok": true, "data": { "outputs": outputs_json } })
                    }
                    DiscoveryRequestKind::RendererDiscover { request_id } => {
                        let mut data = report.to_json();
                        if let (Some(d), Some(id)) = (data.as_object_mut(), request_id) {
                            d.insert("requestId".into(), id);
                        }
                        json!({ "ok": true, "data": data })
                    }
                }
            },
        );

        let control_join = std::thread::Builder::new()
            .name("cadence-dragonfish-control".into())
            .spawn(move || {
                run_control_listener_loop_with_discovery(
                    control_listener,
                    rt_ref,
                    buffers_ctrl,
                    stop_ref,
                    id_copy,
                    cert_copy,
                    adv_ip_str,
                    control_listen_addr.port(),
                    media_port,
                    music_ro,
                    pairing_token,
                    tls_config,
                    allow_plaintext_tests,
                    false,
                    Some(delivery_ops),
                    Some(discover_complete_handler),
                );
            })
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;

        let has_explicit_desc = explicit_upnp_desc_url().is_some();
        let reconcile_join = if !config.allow_loopback_for_tests || has_explicit_desc {
            let rt_rec = Arc::clone(&runtime);
            let stop_rec = Arc::clone(&stop_control);
            let session_rec = Arc::clone(&active_session);
            let paused_rec = Arc::clone(&paused_flag);
            let ctrl_url_rec = Arc::clone(&discovered_control_url);
            let buffers_rec = Arc::clone(&shared_buffers);
            let reg_rec = Arc::clone(&renderer_registry);
            let allow_loopback_rec = config.allow_loopback_for_tests;
            Some(
                std::thread::Builder::new()
                    .name("cadence-dragonfish-reconcile".into())
                    .spawn(move || {
                        run_reconcile_loop(
                            rt_rec,
                            stop_rec,
                            session_rec,
                            paused_rec,
                            ctrl_url_rec,
                            buffers_rec,
                            reg_rec,
                            idle_gate_rec,
                            ssdp_interface_ip,
                            allow_loopback_rec,
                        );
                    })
                    .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?,
            )
        } else {
            None
        };

        Ok(Self {
            config,
            advertised_ip,
            identity,
            tls_cert,
            runtime,
            media_server,
            control_listen_addr,
            stop_control,
            control_join: Some(control_join),
            reconcile_join,
            enrichment_worker,
            curate_worker,
            rec_sync_worker,
            audio_export_worker,
            renderer_registry,
            require_selected_renderer,
        })
    }

    /// Test seam: forces `DragonfishRenderer::apply` to require a bound renderer
    /// even when `allow_loopback_for_tests` is true.
    pub fn set_require_selected_renderer_for_test(&self, required: bool) {
        self.require_selected_renderer
            .store(required, Ordering::Release);
    }

    /// Test seam: seeds discovered renderer endpoints directly into the Linux registry.
    pub fn seed_discovered_renderers_for_test(&self, endpoints: Vec<DiscoveredRendererEndpoint>) {
        if let (Ok(mut rt), Ok(mut reg)) = (self.runtime.lock(), self.renderer_registry.lock()) {
            let idle = rt.output_selection_is_idle();
            if let Some(out) = reg.apply_discovery_endpoints(endpoints, idle) {
                let _ = rt.set_output(out);
            }
        }
    }

    pub fn identity(&self) -> &PersistedNodeIdentity {
        &self.identity
    }

    pub fn tls_certificate(&self) -> &PersistedTlsCertificate {
        &self.tls_cert
    }

    pub fn advertised_ip(&self) -> Ipv4Addr {
        self.advertised_ip
    }

    pub fn control_listen_addr(&self) -> SocketAddr {
        self.control_listen_addr
    }

    pub fn media_listen_addr(&self) -> SocketAddr {
        self.media_server.listen_addr()
    }

    /// Test seam: replaces the renderer-discovery backend of the running node.
    pub fn set_renderer_discovery_for_test(
        &self,
        discovery: Box<dyn super::renderer_discovery::RendererDiscovery>,
    ) {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.set_renderer_discovery(discovery);
        }
    }

    /// Guard verifying whether writes to `/music` are allowed.
    /// Playback-only deployments (`music_read_only = true`) always refuse writes.
    pub fn verify_music_write_allowed(&self) -> Result<(), DragonfishError> {
        if self.config.music_read_only {
            return Err(DragonfishError::MusicMountReadOnly);
        }
        Ok(())
    }

    /// Seeds a catalog track into the persistent `cadence.db` while `Idle` and reloads
    /// the in-memory catalog projection (used by integration tests).
    pub fn seed_track_for_test(
        &mut self,
        track_id: &str,
        title: &str,
        file_path: &Path,
        duration_secs: f64,
    ) -> Result<(), DragonfishError> {
        let db_path = self.config.app_data_dir.join("cadence.db");
        let conn = rusqlite::Connection::open(&db_path)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        let mount_str = self.config.music_mount_dir.to_string_lossy().to_string();
        let file_str = file_path.to_string_lossy().to_string();
        let file_len = std::fs::metadata(file_path).map(|m| m.len() as i64).unwrap_or(0);

        conn.execute(
            "INSERT OR IGNORE INTO storage_mounts (id, name, mount_path, mount_type, file_system, last_seen_timestamp)
             VALUES ('mount-dragonfish', 'Network Music', ?1, 'nas', 'zfs', '2026-11-15T00:00:00Z')",
            rusqlite::params![mount_str],
        )
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;

        conn.execute(
            "INSERT OR IGNORE INTO releases (id, title, folder_path, folder_name, artist_credit, created_at)
             VALUES ('rel-dragonfish', 'Dragonfish Master', ?1, 'Dragonfish Master', 'Cadence', '2026-11-15T00:00:00Z')",
            rusqlite::params![mount_str],
        )
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;

        conn.execute(
            "INSERT OR REPLACE INTO tracks (
                id, release_id, mount_id, folder_path, folder_name, file_path, file_name,
                file_size, mtime, title, artist_credit, album_title, track_number,
                duration_secs, format, sample_rate, bit_depth, channels, created_at
            ) VALUES (?1, 'rel-dragonfish', 'mount-dragonfish', ?2, 'Dragonfish Master', ?3, 'track.flac',
                      ?4, 1700000000, ?5, 'Cadence Artist', 'Dragonfish Master', 1,
                      ?6, 'FLAC', 96000, 24, 2, '2026-11-15T00:00:00Z')",
            rusqlite::params![track_id, mount_str, file_str, file_len, title, duration_secs],
        )
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        drop(conn);

        let mut rt = self
            .runtime
            .lock()
            .map_err(|_| DragonfishError::StatePersistence("mutex poisoned".into()))?;
        rt.reload_catalog().map_err(DragonfishError::Runtime)?;
        Ok(())
    }

    /// Creates a consistent, version-tagged backup bundle under `/var/lib/cadence/backups/<tag>/`
    /// containing an atomic `VACUUM INTO` snapshot of `cadence.db`, `node-identity.json`,
    /// `tls-cert.json`, `tls-cert.pem`, `tls-key.pem`, and `backup-manifest.json`.
    pub fn create_versioned_backup(&self, tag: &str) -> Result<PathBuf, DragonfishError> {
        create_versioned_backup_at(
            &self.config.app_data_dir,
            &self.config.app_version,
            &self.identity,
            &self.tls_cert,
            tag,
        )
    }

}

impl<P: PlatformProbe, L: MemoryLocker> DragonfishNode<P, L> {
    pub fn shutdown(&mut self) -> Result<(), DragonfishError> {
        self.stop_control.store(true, Ordering::Release);
        if let Some(mut ew) = self.enrichment_worker.take() {
            ew.shutdown();
        }
        if let Some(mut cw) = self.curate_worker.take() {
            cw.shutdown();
        }
        drop(self.audio_export_worker.take());
        drop(self.rec_sync_worker.take());
        if let Some(join) = self.control_join.take() {
            let wake_addr = if self.control_listen_addr.ip().is_unspecified() {
                SocketAddr::from(([127, 0, 0, 1], self.control_listen_addr.port()))
            } else {
                self.control_listen_addr
            };
            let _ = TcpStream::connect_timeout(&wake_addr, Duration::from_millis(50));
            let _ = join.join();
        }
        if let Some(join) = self.reconcile_join.take() {
            let _ = join.join();
        }
        self.media_server.shutdown();
        if let Ok(mut rt) = self.runtime.lock() {
            rt.shutdown().map_err(DragonfishError::Runtime)?;
        }
        Ok(())
    }
}

impl<P: PlatformProbe, L: MemoryLocker> std::fmt::Debug for DragonfishNode<P, L> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragonfishNode")
            .field("engine_id", &self.identity.engine_id)
            .field("library_id", &self.identity.library_id)
            .field("advertised_ip", &self.advertised_ip)
            .field("control_listen_addr", &self.control_listen_addr)
            .finish()
    }
}

impl<P: PlatformProbe, L: MemoryLocker> Drop for DragonfishNode<P, L> {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

pub fn resolve_env_data_dir(default_dir: PathBuf) -> PathBuf {
    for key in ["CADENCE_DATA_DIR", "CADENCE_APP_DATA_DIR"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
    }
    default_dir
}

fn set_private_dir_perms(path: &Path) -> Result<(), DragonfishError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn set_private_file_perms(path: &Path) -> Result<(), DragonfishError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn create_versioned_backup_at(
    app_data_dir: &Path,
    app_version: &str,
    identity: &PersistedNodeIdentity,
    tls_cert: &PersistedTlsCertificate,
    tag: &str,
) -> Result<PathBuf, DragonfishError> {
    let safe_tag = sanitize_backup_tag(tag)?;
    let backup_dir = app_data_dir.join("backups").join(&safe_tag);
    if backup_dir.exists() {
        std::fs::remove_dir_all(&backup_dir)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    }
    std::fs::create_dir_all(&backup_dir)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    set_private_dir_perms(&backup_dir)?;

    let db_path = app_data_dir.join("cadence.db");
    let backup_db_path = backup_dir.join("cadence.db");
    let conn = rusqlite::Connection::open(&db_path)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    let escaped_dest = backup_db_path.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!("VACUUM INTO '{}';", escaped_dest))
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    drop(conn);

    for file_name in [
        "node-identity.json",
        "tls-cert.json",
        "tls-cert.pem",
        "tls-key.pem",
        "pairing-token",
        "localhost-pairing.json",
    ] {
        let src = app_data_dir.join(file_name);
        if src.is_file() {
            let dest = backup_dir.join(file_name);
            std::fs::copy(&src, &dest)
                .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
            if matches!(
                file_name,
                "tls-key.pem" | "pairing-token" | "localhost-pairing.json"
            ) {
                set_private_file_perms(&dest)?;
            }
        }
    }

    let manifest = BackupManifest {
        tag: safe_tag,
        app_version: app_version.to_string(),
        schema_version: identity.schema_version,
        engine_id: identity.engine_id.clone(),
        library_id: identity.library_id.clone(),
        tls_fingerprint_sha256: tls_cert.sha256_fingerprint.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    write_atomic_file(&backup_dir.join("backup-manifest.json"), &manifest_bytes)?;

    Ok(backup_dir)
}

fn resolve_local_data_dir(app_data_dir: Option<&Path>) -> PathBuf {
    match app_data_dir {
        Some(dir) => dir.to_path_buf(),
        None => {
            #[cfg(windows)]
            let platform_default = std::env::var("LOCALAPPDATA")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .map(|s| PathBuf::from(s).join("CadenceEngine"))
                .unwrap_or_else(|| PathBuf::from(".cadence-engine"));
            #[cfg(not(windows))]
            let platform_default = PathBuf::from("/var/lib/cadence");
            resolve_env_data_dir(platform_default)
        }
    }
}

fn open_local_control_stream(
    app_data_dir: Option<&Path>,
    control_port: u16,
    timeout: Duration,
) -> Result<(Box<dyn ControlIo>, PathBuf), String> {
    let data_dir = resolve_local_data_dir(app_data_dir);
    let addr = SocketAddr::from(([127, 0, 0, 1], control_port));
    let tcp = TcpStream::connect_timeout(&addr, timeout).map_err(|e| e.to_string())?;
    let _ = tcp.set_read_timeout(Some(timeout));
    let _ = tcp.set_write_timeout(Some(timeout));
    let plain = std::env::var("CADENCE_ALLOW_LOOPBACK").as_deref() == Ok("true")
        && std::env::var("CADENCE_TEST_TLS").as_deref() != Ok("true");
    let stream: Box<dyn ControlIo> = if plain {
        Box::new(tcp)
    } else {
        let pem = std::fs::read(data_dir.join("tls-cert.pem")).map_err(|e| e.to_string())?;
        let mut roots = rustls::RootCertStore::empty();
        for cert in rustls_pemfile::certs(&mut pem.as_slice()) {
            roots
                .add(cert.map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        }
        let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let name = rustls::pki_types::ServerName::try_from("localhost")
            .map_err(|e| e.to_string())?;
        let conn = rustls::ClientConnection::new(Arc::new(cfg), name)
            .map_err(|e| e.to_string())?;
        Box::new(rustls::StreamOwned::new(conn, tcp))
    };
    Ok((stream, data_dir))
}

fn read_existing_pairing_token(data_dir: &Path) -> Result<String, String> {
    if let Ok(value) = std::env::var("CADENCE_PAIRING_TOKEN") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }
    let path = data_dir.join("pairing-token");
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("failed to read pairing token at {}: {}", path.display(), e))?;
    let token = raw.trim().to_string();
    if token.is_empty() {
        return Err(format!("pairing token at {} is empty", path.display()));
    }
    Ok(token)
}

/// Sends an authenticated local `/v1/core` v2 operation against the running engine using the
/// pinned `tls-cert.pem`, `node-identity.json`, and `pairing-token` inside `app_data_dir`.
pub fn post_local_core_v2_operation(
    app_data_dir: &Path,
    control_port: u16,
    operation: &str,
    extra: Value,
) -> Result<Value, String> {
    let identity_path = app_data_dir.join("node-identity.json");
    let identity_raw = std::fs::read_to_string(&identity_path)
        .map_err(|e| format!("failed to read {}: {}", identity_path.display(), e))?;
    let identity: PersistedNodeIdentity = serde_json::from_str(&identity_raw)
        .map_err(|e| format!("invalid {}: {}", identity_path.display(), e))?;
    let token = read_existing_pairing_token(app_data_dir)?;

    let mut payload = serde_json::Map::new();
    if let Value::Object(map) = extra {
        payload.extend(map);
    }
    payload.insert("protocolVersion".into(), json!(2));
    payload.insert("engineId".into(), json!(identity.engine_id));
    payload.insert("libraryId".into(), json!(identity.library_id));
    payload.insert("operation".into(), json!(operation));
    let body = serde_json::to_string(&Value::Object(payload))
        .map_err(|e| format!("failed to encode request: {}", e))?;

    let (mut stream, _) =
        open_local_control_stream(Some(app_data_dir), control_port, Duration::from_secs(10))?;
    let req = format!(
        "POST /v1/core HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        control_port,
        token,
        body.len(),
        body
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("failed to write {} request: {}", operation, e))?;
    let _ = stream.flush();
    let mut raw = String::new();
    stream
        .read_to_string(&mut raw)
        .map_err(|e| format!("failed to read {} response: {}", operation, e))?;
    let (hdr, resp_body) = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response".to_string())?;
    if !hdr.starts_with("HTTP/1.1 200") {
        return Err(format!(
            "non-200 status for {}: {}",
            operation,
            hdr.lines().next().unwrap_or("")
        ));
    }
    let parsed: Value = serde_json::from_str(resp_body)
        .map_err(|e| format!("invalid JSON response for {}: {}", operation, e))?;
    if parsed.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(parsed.get("data").cloned().unwrap_or(Value::Null))
    } else {
        let code = parsed["error"]["code"].as_str().unwrap_or("unknown");
        let msg = parsed["error"]["message"].as_str().unwrap_or("");
        if msg.is_empty() {
            Err(format!("{} failed ({})", operation, code))
        } else {
            Err(format!("{} failed ({}): {}", operation, code, msg))
        }
    }
}

/// Performs a local HTTP/HTTPS `/healthz` readiness check against an explicit or env-resolved data dir.
pub fn probe_healthcheck_with_data_dir(
    control_port: u16,
    app_data_dir: Option<&Path>,
) -> Result<(), String> {
    let (mut stream, _) =
        open_local_control_stream(app_data_dir, control_port, Duration::from_secs(2))?;
    let req = format!(
        "GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        control_port
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("failed to write healthcheck request: {}", e))?;
    let mut raw = String::new();
    stream
        .read_to_string(&mut raw)
        .map_err(|e| format!("failed to read healthcheck response: {}", e))?;
    let (hdr, body) = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response".to_string())?;
    if !hdr.starts_with("HTTP/1.1 200") {
        return Err(format!("non-200 healthcheck status: {}", hdr.lines().next().unwrap_or("")));
    }
    let parsed: Value =
        serde_json::from_str(body).map_err(|e| format!("invalid healthcheck JSON: {}", e))?;
    if parsed.get("ready").and_then(Value::as_bool) == Some(true) {
        Ok(())
    } else {
        Err(format!("node reported not ready: {}", body))
    }
}

/// Performs a local HTTP `/healthz` readiness check for container `HEALTHCHECK` probes.
pub fn probe_healthcheck(control_port: u16) -> Result<(), String> {
    probe_healthcheck_with_data_dir(control_port, None)
}

fn validate_mounts_and_acls(config: &DragonfishConfig) -> Result<(), DragonfishError> {
    if config.expected_uid == 0 || config.expected_gid == 0 {
        return Err(DragonfishError::MountValidation(
            "Container must run as non-root UID/GID (e.g. 568:568 apps on TrueNAS SCALE)".into(),
        ));
    }

    if !config.app_data_dir.is_dir() {
        return Err(DragonfishError::MountValidation(format!(
            "persistent app-data directory '{}' does not exist",
            config.app_data_dir.display()
        )));
    }
    if !config.music_mount_dir.is_dir() {
        return Err(DragonfishError::MountValidation(format!(
            "music mount directory '{}' does not exist",
            config.music_mount_dir.display()
        )));
    }
    if !config.tmp_dir.is_dir() {
        return Err(DragonfishError::MountValidation(format!(
            "temporary directory '{}' does not exist",
            config.tmp_dir.display()
        )));
    }

    let app_canon = config
        .app_data_dir
        .canonicalize()
        .map_err(|e| DragonfishError::MountValidation(e.to_string()))?;
    let music_canon = config
        .music_mount_dir
        .canonicalize()
        .map_err(|e| DragonfishError::MountValidation(e.to_string()))?;

    if app_canon == music_canon
        || app_canon.starts_with(&music_canon)
        || music_canon.starts_with(&app_canon)
    {
        return Err(DragonfishError::MountValidation(format!(
            "app_data_dir ('{}') and music_mount_dir ('{}') must be separate datasets and must not overlap",
            config.app_data_dir.display(),
            config.music_mount_dir.display()
        )));
    }

    // Verify write permission on `/var/lib/cadence` (ACL check for non-root container user)
    let probe_file = config.app_data_dir.join(".cadence_acl_probe");
    std::fs::write(&probe_file, b"ok").map_err(|e| {
        DragonfishError::MountValidation(format!(
            "app_data_dir '{}' is not writable by UID:GID {}:{} ({})",
            config.app_data_dir.display(),
            config.expected_uid,
            config.expected_gid,
            e
        ))
    })?;
    let _ = std::fs::remove_file(&probe_file);

    // Verify `/music` read access
    std::fs::read_dir(&config.music_mount_dir).map_err(|e| {
        DragonfishError::MountValidation(format!(
            "music_mount_dir '{}' is not readable by UID:GID {}:{} ({})",
            config.music_mount_dir.display(),
            config.expected_uid,
            config.expected_gid,
            e
        ))
    })?;

    Ok(())
}

fn validate_preflight_memory_and_lock<P: PlatformProbe>(
    config: &DragonfishConfig,
    probe: &P,
) -> Result<(), DragonfishError> {
    let limits = probe.query_limits();
    if !limits.cap_ipc_lock {
        if let Some(rlimit) = limits.rlimit_memlock_bytes {
            if rlimit < config.min_lockable_bytes {
                return Err(DragonfishError::InsufficientLockLimit {
                    available_lock_bytes: rlimit,
                    required_lock_bytes: config.min_lockable_bytes,
                    cap_ipc_lock: false,
                });
            }
        }
    }

    let cgroup_ceiling = match (limits.cgroup.max_bytes, limits.cgroup.high_bytes) {
        (Some(max), Some(high)) => Some(max.min(high)),
        (Some(max), None) => Some(max),
        (None, Some(high)) => Some(high),
        (None, None) => None,
    };
    let cgroup_avail = cgroup_ceiling.map(|ceiling| {
        let current = limits.cgroup.current_bytes.unwrap_or(0);
        ceiling
            .saturating_sub(current)
            .saturating_sub(config.headroom_bytes)
    });
    let host_pool = limits
        .host
        .available_bytes
        .saturating_add(limits.host.zfs_arc_reclaimable_bytes);
    let host_avail = host_pool.saturating_sub(config.headroom_bytes);
    let available_budget_bytes = match cgroup_avail {
        Some(cg) => cg.min(host_avail),
        None => host_avail,
    };

    if available_budget_bytes < config.min_lockable_bytes {
        return Err(DragonfishError::InsufficientMemoryBudget {
            available_budget_bytes,
            required_budget_bytes: config.min_lockable_bytes,
            headroom_bytes: config.headroom_bytes,
        });
    }

    Ok(())
}

pub(crate) fn load_or_create_identity(
    config: &DragonfishConfig,
) -> Result<PersistedNodeIdentity, DragonfishError> {
    let id_path = config.app_data_dir.join("node-identity.json");
    if id_path.is_file() {
        let raw = std::fs::read_to_string(&id_path)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        let mut persisted: PersistedNodeIdentity = serde_json::from_str(&raw)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        if persisted.schema_version > config.schema_version {
            return Err(DragonfishError::IncompatibleSchemaVersion {
                found_version: persisted.schema_version,
                supported_version: config.schema_version,
            });
        }
        if persisted.pinned_rs130_udn.is_none() && config.pinned_rs130_udn.is_some() {
            persisted.pinned_rs130_udn = config.pinned_rs130_udn.clone();
            let bytes = serde_json::to_vec_pretty(&persisted)
                .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
            write_atomic_file(&id_path, &bytes)?;
        }
        return Ok(persisted);
    }

    let engine_uuid = uuid::Uuid::new_v4().simple().to_string();
    let lib_uuid = uuid::Uuid::new_v4().simple().to_string();
    let identity = PersistedNodeIdentity {
        engine_id: format!("core_{}", &engine_uuid[..16]),
        library_id: format!("lib_{}", &lib_uuid[..16]),
        label: if config.label.trim().is_empty() {
            "Cadence Core".into()
        } else {
            config.label.trim().to_string()
        },
        pinned_rs130_udn: config.pinned_rs130_udn.clone(),
        selected_renderer_udn: None,
        selected_renderer_label: None,
        schema_version: config.schema_version,
        app_version: config.app_version.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    let bytes = serde_json::to_vec_pretty(&identity)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    write_atomic_file(&id_path, &bytes)?;
    Ok(identity)
}

pub(crate) fn load_or_create_tls_certificate(
    config: &DragonfishConfig,
    advertised_ip: Ipv4Addr,
    identity: &PersistedNodeIdentity,
) -> Result<PersistedTlsCertificate, DragonfishError> {
    let meta_path = config.app_data_dir.join("tls-cert.json");
    let cert_pem_path = config.app_data_dir.join("tls-cert.pem");
    let key_pem_path = config.app_data_dir.join("tls-key.pem");

    if meta_path.is_file() && cert_pem_path.is_file() && key_pem_path.is_file() {
        let raw = std::fs::read_to_string(&meta_path)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        let mut persisted: PersistedTlsCertificate = serde_json::from_str(&raw)
            .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
        if parse_tls(&persisted.cert_pem,&key_pem_path).is_ok() {
            if let Some(Ok(cert))=rustls_pemfile::certs(&mut persisted.cert_pem.as_bytes()).next(){
                persisted.sha256_fingerprint=hex_encode(&Sha256::digest(cert.as_ref()));
            }
            write_atomic_file(&meta_path,&serde_json::to_vec_pretty(&persisted).map_err(|e|DragonfishError::StatePersistence(e.to_string()))?)?;
            return Ok(persisted);
        }
    }

    let rcgen::CertifiedKey { cert, key_pair } = rcgen::generate_simple_self_signed(vec![advertised_ip.to_string(), "127.0.0.1".into(), "localhost".into()])
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    let cert_pem=cert.pem();
    let key_pem=key_pair.serialize_pem();

    let mut fp_hasher = Sha256::new();
    fp_hasher.update(cert.der().as_ref());
    let sha256_fingerprint = hex_encode(&fp_hasher.finalize());

    write_atomic_file(&cert_pem_path, cert_pem.as_bytes())?;
    write_atomic_file(&key_pem_path, key_pem.as_bytes())?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&key_pem_path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o600);
            let _ = std::fs::set_permissions(&key_pem_path, perms);
        }
    }

    let tls = PersistedTlsCertificate {
        sha256_fingerprint,
        subject_cn: format!("cadence-core.{}", identity.engine_id),
        san_ips: vec![advertised_ip.to_string()],
        cert_pem,
        key_pem_path: key_pem_path.to_string_lossy().to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let meta_bytes = serde_json::to_vec_pretty(&tls)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    write_atomic_file(&meta_path, &meta_bytes)?;

    Ok(tls)
}

#[allow(clippy::too_many_arguments)]
pub(crate) type ExtraV1OpHandler<R, P, L> =
    Arc<dyn Fn(&Value, &mut HeadlessCoreRuntime<R, P, L>) -> Option<Value> + Send + Sync>;

pub(crate) type DiscoveryCompleteHandler<R, P, L> = Arc<
    dyn Fn(
            &mut HeadlessCoreRuntime<R, P, L>,
            DiscoveryRequestKind,
            super::renderer_discovery::DiscoveryReport,
            Vec<DiscoveredRendererEndpoint>,
        ) -> Value
        + Send
        + Sync,
>;

fn default_discovery_response(
    kind: DiscoveryRequestKind,
    report: super::renderer_discovery::DiscoveryReport,
) -> Value {
    match kind {
        DiscoveryRequestKind::OutputsScan => {
            json!({ "ok": true, "data": { "outputs": [] } })
        }
        DiscoveryRequestKind::RendererDiscover { request_id } => {
            let mut data = report.to_json();
            if let (Some(d), Some(id)) = (data.as_object_mut(), request_id) {
                d.insert("requestId".into(), id);
            }
            json!({ "ok": true, "data": data })
        }
    }
}

#[cfg_attr(not(feature = "engine-audio"), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_control_listener_loop<
    R: Renderer + 'static,
    P: PlatformProbe + 'static,
    L: MemoryLocker + 'static,
>(
    listener: TcpListener,
    runtime: Arc<Mutex<HeadlessCoreRuntime<R, P, L>>>,
    shared_buffers: SharedTrackBuffers,
    stop_flag: Arc<AtomicBool>,
    identity: PersistedNodeIdentity,
    tls_cert: PersistedTlsCertificate,
    advertised_ip: String,
    control_port: u16,
    media_port: u16,
    music_read_only: bool,
    pairing_token: String,
    tls_config: Arc<rustls::ServerConfig>,
    allow_plaintext_tests: bool,
    require_idle_admission: bool,
    extra_op_handler: Option<ExtraV1OpHandler<R, P, L>>,
) {
    run_control_listener_loop_with_discovery(
        listener,
        runtime,
        shared_buffers,
        stop_flag,
        identity,
        tls_cert,
        advertised_ip,
        control_port,
        media_port,
        music_read_only,
        pairing_token,
        tls_config,
        allow_plaintext_tests,
        require_idle_admission,
        extra_op_handler,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_control_listener_loop_with_discovery<
    R: Renderer + 'static,
    P: PlatformProbe + 'static,
    L: MemoryLocker + 'static,
>(
    listener: TcpListener,
    runtime: Arc<Mutex<HeadlessCoreRuntime<R, P, L>>>,
    shared_buffers: SharedTrackBuffers,
    stop_flag: Arc<AtomicBool>,
    identity: PersistedNodeIdentity,
    tls_cert: PersistedTlsCertificate,
    advertised_ip: String,
    control_port: u16,
    media_port: u16,
    music_read_only: bool,
    _pairing_token: String,
    tls_config: Arc<rustls::ServerConfig>,
    allow_plaintext_tests: bool,
    require_idle_admission: bool,
    extra_op_handler: Option<ExtraV1OpHandler<R, P, L>>,
    discover_complete_handler: Option<DiscoveryCompleteHandler<R, P, L>>,
) {
    let mut event_clients:Vec<ControlConnection>=Vec::new();
    let mut last_heartbeat=std::time::Instant::now();
    let (discover_tx, discover_rx) =
        std::sync::mpsc::sync_channel::<(ControlConnection, AsyncDiscoveryTask)>(2);
    let rt_for_discover = Arc::clone(&runtime);
    let discover_handler_for_worker = discover_complete_handler.clone();
    let discover_join = std::thread::Builder::new()
        .name("cadence-renderer-discover".into())
        .spawn(move || {
            super::enrichment::worker::configure_background_thread();
            while let Ok((mut stream, mut task)) = discover_rx.recv() {
                // Run bounded SSDP/HTTP network probes outside runtime.lock() so
                // /healthz, snapshots, and other control calls remain responsive.
                let (report, endpoints) = task.discovery.discover_with_endpoints();
                let resp_val = match rt_for_discover.lock() {
                    Ok(mut rt) => {
                        rt.finish_renderer_discovery(task.discovery);
                        if let Some(handler) = &discover_handler_for_worker {
                            handler(&mut rt, task.kind, report, endpoints)
                        } else {
                            default_discovery_response(task.kind, report)
                        }
                    }
                    Err(_) => json!({ "ok": false, "error": { "code": "not_ready" } }),
                };
                write_json_response(&mut stream, 200, "OK", &resp_val);
                stream.finish();
            }
        })
        .ok();
    let (curate_prep_tx, curate_prep_rx) = std::sync::mpsc::sync_channel::<(
        ControlConnection,
        super::CurateAsyncPrepTask,
        super::enrichment::worker::CuratePrepGuard,
    )>(8);
    let curate_prep_join = std::thread::Builder::new()
        .name("cadence-curate-prep".into())
        .spawn(move || {
            super::enrichment::worker::configure_background_thread();
            let mut cached_db: Option<(PathBuf, crate::db::AppDb)> = None;
            while let Ok((mut stream, task, _guard)) = curate_prep_rx.recv() {
                let db_ok = match &cached_db {
                    Some((path, _)) if path == &task.db_path => true,
                    _ => match crate::db::AppDb::new(task.db_path.clone()) {
                        Ok(db) => {
                            cached_db = Some((task.db_path.clone(), db));
                            true
                        }
                        Err(_) => {
                            cached_db = None;
                            false
                        }
                    },
                };
                let resp_val = if db_ok {
                    if let Some((_, db)) = cached_db.as_ref() {
                        super::execute_async_curate_prep(db, &task)
                    } else {
                        json!({ "ok": false, "error": { "code": "not_ready" } })
                    }
                } else {
                    json!({ "ok": false, "error": { "code": "not_ready" } })
                };
                write_json_response(&mut stream, 200, "OK", &resp_val);
                stream.finish();
            }
        })
        .ok();
    while !stop_flag.load(Ordering::Acquire) {
        // Bounded event-driven SSE subscribers share this control dispatcher;
        // no extra worker or progress polling is required. Slow readers drop.
        let mut events=runtime.lock().map(|mut rt|rt.take_library_events()).unwrap_or_default();
        let heartbeat=last_heartbeat.elapsed()>=Duration::from_secs(10);
        if heartbeat {last_heartbeat=std::time::Instant::now();}
        // Piggyback compact sender counters on the existing slow heartbeat.
        // No subscriber means no diagnostic snapshot or serialization work.
        if heartbeat && !event_clients.is_empty() {
            if let Some(handler) = &extra_op_handler {
                if let Ok(mut rt) = runtime.lock() {
                    // Keep non-UPnP playback free of diagnostic heartbeat payloads.
                    if rt.config.output.as_ref().is_some_and(|output| output.transport == "upnp") {
                        let request = json!({"operation": "player.upnp_delivery", "engineId": identity.engine_id,
                            "libraryId": identity.library_id, "protocolVersion": 2});
                        if let Some(response) = handler(&request, &mut rt) {
                            if response["ok"].as_bool() == Some(true) {
                                events.push(json!({"event": "upnp.delivery", "data": response["data"]}));
                            }
                        }
                    }
                }
            }
        }
        if !events.is_empty() || heartbeat {
            let payload=if events.is_empty(){": keepalive\n\n".to_string()}else{events.iter().map(|e|format!("event: engine\ndata: {e}\n\n")).collect::<String>()};
            event_clients.retain_mut(|client|client.write_all(payload.as_bytes()).and_then(|_|client.flush()).is_ok());
        }
        match listener.accept() {
            Ok((stream, peer)) => {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_nodelay(true);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                let tls=if allow_plaintext_tests && peer.ip().is_loopback(){None}else{match rustls::ServerConnection::new(Arc::clone(&tls_config)){Ok(c)=>Some(c),Err(_)=>continue}};
                let mut stream=ControlConnection{tcp:stream,tls};

                let mut buf = vec![0u8; 64 * 1024];
                let mut total = 0usize;
                let mut payload_too_large = false;
                loop {
                    match stream.read(&mut buf[total..]) {
                        Ok(0) => break,
                        Ok(n) => {
                            total += n;
                            let text = String::from_utf8_lossy(&buf[..total]);
                            if let Some(hdr_end) = text.find("\r\n\r\n") {
                                let body_start = hdr_end + 4;
                                let content_len = text[..hdr_end]
                                    .lines()
                                    .find_map(|l| {
                                        l.to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                            .and_then(|v| v.trim().parse::<usize>().ok())
                                    })
                                    .unwrap_or(0);
                                if content_len > MAX_MESSAGE_BYTES {
                                    payload_too_large = true;
                                    break;
                                }
                                if total >= body_start + content_len {
                                    break;
                                }
                                if body_start + content_len > buf.len() {
                                    buf.resize(body_start + content_len, 0);
                                }
                            }
                            if total == buf.len() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                if total == 0 {
                    continue;
                }
                if payload_too_large {
                    write_json_response(
                        &mut stream,
                        413,
                        "Payload Too Large",
                        &json!({ "ok": false, "error": { "code": "invalid_payload" } }),
                    );
                    continue;
                }

                let req_str = String::from_utf8_lossy(&buf[..total]);
                let first_line = req_str.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("");

                if method == "OPTIONS" {
                    let header = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization, x-cadence-token, X-Cadence-Client\r\nAccess-Control-Allow-Private-Network: true\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.flush();
                } else if method == "GET" && (path == "/healthz" || path == "/readyz") {
                    let build_info = crate::build_info::current_build_info();
                    let payload = json!({
                        "ready": true,
                        "engineId": identity.engine_id,
                        "libraryId": identity.library_id,
                        "label": identity.label,
                        "schemaVersion": identity.schema_version,
                        "appVersion": env!("CARGO_PKG_VERSION"),
                        "protocolVersion": 2,
                        "protocolRevision": crate::build_info::CORE_PROTOCOL_V2_REVISION,
                        "build": build_info,
                        "advertisedIp": advertised_ip,
                        "controlPort": control_port,
                        "mediaPort": media_port,
                        "tlsFingerprintSha256": tls_cert.sha256_fingerprint,
                        "selectedRendererUdn": identity.selected_renderer_udn,
                        "pinnedRs130Udn": identity.pinned_rs130_udn,
                        "musicReadOnly": music_read_only,
                    });
                    write_json_response(&mut stream, 200, "OK", &payload);
                } else if method == "GET" && path == "/v1/events" {
                    if event_clients.len()>=4{write_json_response(&mut stream,429,"Too Many Requests",&json!({"ok":false}));}
                    else {
                        let header="HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: keep-alive\r\n\r\n: connected\n\n";
                        if stream.write_all(header.as_bytes()).and_then(|_|stream.flush()).is_ok(){
                            let _=stream.tcp.set_nonblocking(true);
                            event_clients.push(stream);
                            continue;
                        }
                    }
                } else if method == "GET" && path.starts_with("/v1/artwork/artist/") {
                    let raw_tail = path.strip_prefix("/v1/artwork/artist/").unwrap_or("");
                    let artist_id = raw_tail.split('?').next().unwrap_or("");
                    let result = runtime
                        .lock()
                        .map_err(|_| "Unavailable".to_string())
                        .and_then(|rt| rt.serve_artist_artwork(artist_id));
                    match result {
                        Ok((etag, mime, bytes)) => {
                            let etag = format!("\"{etag}\"");
                            let not_modified = req_str
                                .lines()
                                .filter_map(|l| l.split_once(':'))
                                .any(|(k, v)| k.eq_ignore_ascii_case("if-none-match") && v.trim() == etag);
                            let (status, reason, size) = if not_modified {
                                (304, "Not Modified", 0)
                            } else {
                                (200, "OK", bytes.len())
                            };
                            let header = format!(
                                "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {size}\r\nETag: {etag}\r\nCache-Control: private, max-age=3600\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Expose-Headers: ETag\r\nConnection: close\r\n\r\n"
                            );
                            let _ = stream.write_all(header.as_bytes());
                            if !not_modified {
                                let _ = stream.write_all(&bytes);
                            }
                        }
                        Err(error) => write_json_response(
                            &mut stream,
                            if error == "deferred_until_idle" { 503 } else { 404 },
                            "Unavailable",
                            &json!({ "ok": false, "error": { "code": error } }),
                        ),
                    }
                } else if method == "GET" && (path.starts_with("/v1/artwork/") || path.starts_with("/api/remote/library/artwork/")) {
                    let raw_tail = path
                        .strip_prefix("/v1/artwork/")
                        .or_else(|| path.strip_prefix("/api/remote/library/artwork/"))
                        .unwrap_or("");
                    let raw_id = raw_tail.split('?').next().unwrap_or("");
                    let id = raw_id.strip_prefix("core_rel_").unwrap_or(raw_id);
                    let result=runtime.lock().map_err(|_|"Unavailable".to_string()).and_then(|mut rt|rt.artwork_at(id,std::time::Instant::now()));
                    match result {
                        Ok((etag,bytes))=>{
                            let etag=format!("\"{etag}\"");
                            let not_modified=req_str.lines().filter_map(|l|l.split_once(':')).any(|(k,v)|k.eq_ignore_ascii_case("if-none-match")&&v.trim()==etag);
                            let (status,reason,size)=if not_modified{(304,"Not Modified",0)}else{(200,"OK",bytes.len())};
                            let header=format!("HTTP/1.1 {status} {reason}\r\nContent-Type: image/jpeg\r\nContent-Length: {size}\r\nETag: {etag}\r\nCache-Control: private, max-age=3600\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Expose-Headers: ETag\r\nConnection: close\r\n\r\n");
                            let _=stream.write_all(header.as_bytes());
                            if !not_modified {let _=stream.write_all(&bytes);}
                        }
                        Err(error)=>write_json_response(&mut stream,if error=="deferred_until_idle"{503}else{404},"Unavailable",&json!({"ok":false,"error":{"code":error}})),
                    }
                } else if method == "POST" && path == "/v1/core" {
                    let body_bytes = if let Some(idx) = buf[..total]
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                    {
                        &buf[idx + 4..total]
                    } else {
                        &[][..]
                    };
                    let async_discovery = match runtime.lock() {
                        Ok(mut rt) => rt.try_prepare_async_discovery(body_bytes, std::time::Instant::now()),
                        Err(_) => Some(Err(json!({ "ok": false, "error": { "code": "not_ready" } }))),
                    };
                    if let Some(disc_res) = async_discovery {
                        match disc_res {
                            Ok(task) => match discover_tx.try_send((stream, task)) {
                                Ok(()) => continue,
                                Err(std::sync::mpsc::TrySendError::Full((mut stream, task)))
                                | Err(std::sync::mpsc::TrySendError::Disconnected((
                                    mut stream,
                                    task,
                                ))) => {
                                    if let Ok(mut rt) = runtime.lock() {
                                        rt.finish_renderer_discovery(task.discovery);
                                    }
                                    write_json_response(
                                        &mut stream,
                                        200,
                                        "OK",
                                        &json!({ "ok": false, "error": { "code": "discovery_deferred", "reason": "in_progress" } }),
                                    );
                                    stream.finish();
                                    continue;
                                }
                            },
                            Err(err_val) => {
                                write_json_response(&mut stream, 200, "OK", &err_val);
                                stream.finish();
                                continue;
                            }
                        }
                    }
                    let async_prep = match runtime.lock() {
                        Ok(rt) => rt.try_prepare_async_curate(body_bytes, std::time::Instant::now()),
                        Err(_) => Some(Err(json!({ "ok": false, "error": { "code": "not_ready" } }))),
                    };
                    if let Some(prep_res) = async_prep {
                        match prep_res {
                            Ok(task) => {
                                let guard = super::enrichment::worker::CuratePrepGuard::acquire(
                                    Arc::clone(&task.idle_gate),
                                );
                                match curate_prep_tx.try_send((stream, task, guard)) {
                                    Ok(()) => continue,
                                    Err(std::sync::mpsc::TrySendError::Full((
                                        mut stream,
                                        _,
                                        _guard,
                                    )))
                                    | Err(std::sync::mpsc::TrySendError::Disconnected((
                                        mut stream,
                                        _,
                                        _guard,
                                    ))) => {
                                        write_json_response(
                                            &mut stream,
                                            503,
                                            "Service Unavailable",
                                            &json!({ "ok": false, "error": { "code": "busy" } }),
                                        );
                                        stream.finish();
                                        continue;
                                    }
                                }
                            }
                            Err(err_val) => {
                                write_json_response(&mut stream, 200, "OK", &err_val);
                                stream.finish();
                                continue;
                            }
                        }
                    }
                    let resp_val = match runtime.lock() {
                        Ok(mut rt) => {
                            if let Some(handled) = extra_op_handler.as_ref().and_then(|handler| {
                                serde_json::from_slice::<Value>(body_bytes)
                                    .ok()
                                    .and_then(|parsed| handler(&parsed, &mut rt))
                            }) {
                                handled
                            } else if rt.is_external_playback_blocking_play(body_bytes) {
                                rt.request(body_bytes)
                            } else {
                                if let Err(err_val) = admit_requested_tracks_for_v1_command(
                                    &mut rt,
                                    &shared_buffers,
                                    body_bytes,
                                    require_idle_admission,
                                ) {
                                    err_val
                                } else {
                                    rt.request(body_bytes)
                                }
                            }
                        }
                        Err(_) => json!({ "ok": false, "error": { "code": "not_ready" } }),
                    };
                    write_json_response(&mut stream, 200, "OK", &resp_val);
                } else if (method == "GET" || method == "HEAD")
                    && try_write_embedded_pwa_response(&mut stream, method == "HEAD", path)
                {
                    // Served embedded Mobile Remote Web PWA asset
                } else {
                    write_json_response(
                        &mut stream,
                        404,
                        "Not Found",
                        &json!({ "ok": false, "error": "not_found" }),
                    );
                }
                stream.finish();
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if let Ok(mut rt)=runtime.lock(){let _=rt.library_step_at(std::time::Instant::now());}
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    drop(discover_tx);
    if let Some(join) = discover_join {
        let _ = join.join();
    }
    drop(curate_prep_tx);
    if let Some(join) = curate_prep_join {
        let _ = join.join();
    }
}

fn admit_requested_tracks_for_v1_command<R: Renderer, P: PlatformProbe, L: MemoryLocker>(
    rt: &mut HeadlessCoreRuntime<R, P, L>,
    shared_buffers: &SharedTrackBuffers,
    body_bytes: &[u8],
    require_idle_admission: bool,
) -> Result<(), Value> {
    let Ok(parsed) = serde_json::from_slice::<Value>(body_bytes) else {
        return Ok(());
    };
    let Some(op) = parsed.get("operation").and_then(Value::as_str) else {
        return Ok(());
    };
    if require_idle_admission
        && (parsed["protocolVersion"].as_f64() != Some(1.0)
            || parsed["engineId"].as_str() != Some(rt.config.engine_id.as_str())
            || parsed["libraryId"].as_str() != Some(rt.config.library_id.as_str())
            || ((op == "queue.replace" || (op == "playback.control" && parsed["action"] == "play_selection")) && rt.current_activity() != "idle"))
    {
        return Ok(());
    }
    let mut ids_to_admit: Vec<String> = Vec::new();
    let mut keep_ids: HashSet<String> = HashSet::new();

    if op == "playback.control"
        && parsed.get("action").and_then(Value::as_str) == Some("play")
    {
        if let Some(tid) = parsed.get("trackId").and_then(Value::as_str) {
            ids_to_admit.push(tid.to_string());
            keep_ids.insert(tid.to_string());
        }
        let next_id = if require_idle_admission {
            parsed["trackId"].as_str().and_then(|id| rt.owner.successor_for_track(id))
        } else {
            rt.peek_next_queue_track_id()
        };
        if let Some(next_id) = next_id {
            keep_ids.insert(next_id.clone());
            ids_to_admit.push(next_id);
        }
    } else if op == "queue.replace" || (op == "playback.control" && parsed["action"] == "play_selection") {
        if let Some(entries) = parsed.get("entries").and_then(Value::as_array) {
            for (idx, entry) in entries.iter().enumerate() {
                if let Some(tid) = entry.get("trackId").and_then(Value::as_str) {
                    if idx < 2 && !ids_to_admit.iter().any(|existing| existing == tid) {
                        ids_to_admit.push(tid.to_string());
                    }
                    if idx < 4 {
                        keep_ids.insert(tid.to_string());
                    }
                }
            }
        }
        if let Some(current_id) = rt.current_queue_track_id() {
            keep_ids.insert(current_id.clone());
            if !require_idle_admission && ids_to_admit.is_empty() {
                ids_to_admit.push(current_id);
            }
        }
    } else if op == "queue.control" {
        if let Some(action) = parsed.get("action").and_then(Value::as_str) {
            if matches!(action, "next" | "previous" | "jump") {
                let entry_id = parsed.get("entryId").and_then(Value::as_str);
                for tid in rt.resolve_queue_transition_targets(action, entry_id) {
                    if !ids_to_admit.iter().any(|existing| existing == &tid) {
                        ids_to_admit.push(tid.clone());
                    }
                    keep_ids.insert(tid);
                }
            } else {
                return Ok(());
            }
        } else {
            return Ok(());
        }
    } else {
        return Ok(());
    }

    if ids_to_admit.is_empty() {
        return Ok(());
    }

    let (admitted, effective_keep) =
        match rt.admit_tracks_for_explicit_user_play(&ids_to_admit, &keep_ids, require_idle_admission) {
            Ok(bufs) => (bufs, keep_ids),
            Err(err) if ids_to_admit.len() > 1 => {
                // Fall back to admitting only the immediate primary track if lookahead exceeds locked-RAM headroom.
                let primary_only = vec![ids_to_admit[0].clone()];
                let mut primary_keep = HashSet::new();
                primary_keep.insert(ids_to_admit[0].clone());
                if let Some(current_id) = rt.current_queue_track_id() {
                    primary_keep.insert(current_id);
                }
                match rt.admit_tracks_for_explicit_user_play(&primary_only, &primary_keep, require_idle_admission) {
                    Ok(bufs) => (bufs, primary_keep),
                    Err(primary_err) => {
                        let folder_name = admission_error_folder_name(rt, &primary_err);
                        self_heal_missing_track(rt, &primary_err);
                        let _ = err;
                        return Err(admission_error_json(&primary_err, folder_name.as_deref()));
                    }
                }
            }
            Err(err) => {
                let folder_name = admission_error_folder_name(rt, &err);
                self_heal_missing_track(rt, &err);
                return Err(admission_error_json(&err, folder_name.as_deref()));
            }
        };
    if let Ok(mut guard) = shared_buffers.lock() {
        guard.retain(|id, _| effective_keep.contains(id) || admitted.iter().any(|(a, _)| a == id));
        for (id, buf) in admitted {
            guard.insert(id, Arc::downgrade(&buf));
        }
    }
    Ok(())
}

fn admission_error_folder_name<R: Renderer, P: PlatformProbe, L: MemoryLocker>(
    rt: &HeadlessCoreRuntime<R, P, L>,
    err: &RuntimeError,
) -> Option<String> {
    match err {
        RuntimeError::Admission(super::platform::AdmissionError::FileNotFound {
            track_id, ..
        })
        | RuntimeError::Admission(super::platform::AdmissionError::StorageUnreachable {
            track_id, ..
        }) => rt.track_root_display_name(track_id),
        _ => None,
    }
}

fn admission_error_json(err: &RuntimeError, folder_name: Option<&str>) -> Value {
    let clean_folder = folder_name.map(str::trim).filter(|s| !s.is_empty());
    let (code, message): (&str, String) = match err {
        RuntimeError::Admission(super::platform::AdmissionError::FileNotFound { .. }) => (
            "track_file_missing",
            match clean_folder {
                Some(name) => format!(
                    "Audio file not found in \"{name}\". It may have been moved or deleted — rescan \"{name}\" in Storage & Folders."
                ),
                None => "Audio file not found in storage. It may have been moved or deleted — rescan the folder in Storage & Folders.".into(),
            },
        ),
        RuntimeError::Admission(super::platform::AdmissionError::StorageUnreachable { .. }) => (
            "storage_unreachable",
            match clean_folder {
                Some(name) => format!(
                    "Storage folder \"{name}\" is offline or unreachable. Check the drive or network share and try again."
                ),
                None => "Storage folder is offline or unreachable. Check the drive or network share and try again.".into(),
            },
        ),
        RuntimeError::Admission(
            super::platform::AdmissionError::LockLimitTooLow { .. }
            | super::platform::AdmissionError::OverBudget { .. }
            | super::platform::AdmissionError::LockUnavailable,
        ) => (
            "insufficient_memory",
            "Track exceeds the Playback Engine's available locked-RAM headroom.".into(),
        ),
        RuntimeError::TransportNotIdle | RuntimeError::CooldownActive { .. } => (
            "deferred_until_idle",
            "Storage is paused during playback and the 30-second cooldown. Stop playback and try again.".into(),
        ),
        _ => (
            "not_ready",
            "Playback Engine is not ready yet. Check engine health in Settings.".into(),
        ),
    };
    let mut error = json!({ "code": code, "message": message });
    if matches!(code, "track_file_missing" | "storage_unreachable") {
        if let Some(name) = clean_folder {
            error["folderName"] = json!(name);
        }
    }
    json!({ "ok": false, "error": error })
}

fn self_heal_missing_track<R: Renderer, P: PlatformProbe, L: MemoryLocker>(
    rt: &mut HeadlessCoreRuntime<R, P, L>,
    err: &RuntimeError,
) {
    if let RuntimeError::Admission(super::platform::AdmissionError::FileNotFound {
        track_id, ..
    }) = err
    {
        let _ = rt.mark_track_offline_if_mount_online(track_id);
    }
}

fn run_reconcile_loop<P: PlatformProbe, L: MemoryLocker>(
    runtime: Arc<Mutex<HeadlessCoreRuntime<DragonfishRenderer, P, L>>>,
    stop_flag: Arc<AtomicBool>,
    active_session: Arc<Mutex<Option<Arc<ActiveMediaSession>>>>,
    paused_flag: Arc<AtomicBool>,
    control_url_ref: Arc<Mutex<Option<String>>>,
    shared_buffers: SharedTrackBuffers,
    renderer_registry: Arc<Mutex<LinuxRendererRegistry>>,
    idle_gate: Arc<super::enrichment::worker::EnrichmentIdleGate>,
    ssdp_interface_ip: Option<Ipv4Addr>,
    allow_loopback_for_tests: bool,
) {
    let mut consecutive_failures: u32 = 0;
    let mut idle_probe_failures: u32 = 0;
    let mut last_rediscovery_at: Option<std::time::Instant> = None;
    let mut rediscovery_backoff_secs: u64 = 30;
    let started_at = std::time::Instant::now();
    let mut last_root_check_at: Option<std::time::Instant> = None;
    const AUTO_IDLE_INITIAL_DELAY: Duration = Duration::from_secs(60);
    const AUTO_IDLE_CHECK_INTERVAL: Duration = Duration::from_secs(900);
    while !stop_flag.load(Ordering::Acquire) {
        let session = active_session.lock().ok().and_then(|g| g.clone());
        let control_url = control_url_ref.lock().ok().and_then(|g| g.clone());
        let is_active = session.is_some();

        if let Some(control_url) = control_url.as_deref() {
            let probe_result = query_renderer_state(control_url);
            if !is_active {
                if probe_result.is_ok() {
                    idle_probe_failures = 0;
                    rediscovery_backoff_secs = 30;
                } else {
                    idle_probe_failures = idle_probe_failures.saturating_add(1);
                }
            } else {
                idle_probe_failures = 0;
            }
            let report = if let Ok(mut rt) = runtime.lock() {
                apply_reconcile_probe_to_runtime(
                    &mut rt,
                    &active_session,
                    &paused_flag,
                    &shared_buffers,
                    session.as_ref(),
                    probe_result,
                    &mut consecutive_failures,
                )
            } else {
                TransportReport::Steady
            };
            if matches!(report, TransportReport::PausedTimeout) {
                let _ = send_simple_avtransport_action(control_url, "Stop", "");
            }
        } else {
            consecutive_failures = 0;
        }

        // Audiophile quiescence gate: automatic SSDP recovery runs ONLY while completely
        // idle and after the 30s post-playback cooldown has elapsed.
        if !is_active
            && !allow_loopback_for_tests
            && !idle_gate.is_transport_active()
            && idle_gate.cooldown_remaining_ms() == 0
        {
            let has_selected = renderer_registry
                .lock()
                .ok()
                .is_some_and(|reg| {
                    let (udn, _bound) = reg.selected_udn_status();
                    udn.is_some() && reg.manual_override.is_none()
                });
            let need_recovery = control_url.is_none() || idle_probe_failures >= 3;
            let backoff_elapsed = last_rediscovery_at
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(rediscovery_backoff_secs));
            if has_selected && need_recovery && backoff_elapsed {
                last_rediscovery_at = Some(std::time::Instant::now());
                let (_, endpoints) =
                    SsdpRendererDiscovery::system_on_interface(false, ssdp_interface_ip)
                        .discover_with_endpoints();
                let mut recovered = false;
                if let (Ok(mut rt), Ok(mut reg)) = (runtime.lock(), renderer_registry.lock()) {
                    if rt.output_selection_is_idle() && !idle_gate.is_transport_active() {
                        if let Some(out) = reg.rebind_selected_from_endpoints(endpoints) {
                            let _ = rt.set_output(out);
                            recovered = true;
                        }
                    }
                }
                if recovered {
                    idle_probe_failures = 0;
                    rediscovery_backoff_secs = 30;
                } else {
                    rediscovery_backoff_secs = (rediscovery_backoff_secs * 2).min(300);
                }
            }

            // Idle-gated watched-root mtime reconciliation (local disks and SMB/CIFS shares).
            let initial_ready = started_at.elapsed() >= AUTO_IDLE_INITIAL_DELAY;
            let interval_ready = last_root_check_at
                .is_none_or(|t| t.elapsed() >= AUTO_IDLE_CHECK_INTERVAL);
            if initial_ready && interval_ready {
                last_root_check_at = Some(std::time::Instant::now());
                if let Ok(mut rt) = runtime.lock() {
                    if !idle_gate.is_transport_active() && idle_gate.cooldown_remaining_ms() == 0 {
                        let _ = rt.check_auto_idle_roots_and_queue_scan(std::time::Instant::now());
                    }
                }
            }
        }

        let sleep_ms = if is_active { 800 } else { 5000 };
        let deadline = std::time::Instant::now() + Duration::from_millis(sleep_ms);
        while !stop_flag.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

fn try_write_embedded_pwa_response(stream: &mut impl Write, head_only: bool, raw_target: &str) -> bool {
    let clean_path = raw_target.split('?').next().unwrap_or("/");
    if clean_path.starts_with("/v1/")
        || clean_path == "/v1"
        || clean_path.starts_with("/api/")
        || clean_path == "/api"
        || clean_path.contains("..")
    {
        return false;
    }
    let trimmed = clean_path.trim_start_matches('/');
    let primary = if trimmed.is_empty() { "index.html" } else { trimmed };
    let resolved = if let Some(file) = crate::pwa_assets::PwaAssets::get(primary) {
        Some((primary, file))
    } else if !primary.contains('.') {
        crate::pwa_assets::PwaAssets::get("index.html").map(|file| ("index.html", file))
    } else {
        None
    };
    let Some((served_path, file)) = resolved else {
        return false;
    };
    let mime = mime_guess::from_path(served_path).first_or_octet_stream();
    let cache = if served_path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache, must-revalidate"
    };
    let bytes = file.data.as_ref();
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nCache-Control: {}\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        mime.as_ref(),
        cache,
        bytes.len()
    );
    let _ = stream.write_all(header.as_bytes());
    if !head_only {
        let _ = stream.write_all(bytes);
    }
    let _ = stream.flush();
    true
}

fn write_json_response(stream: &mut impl Write, status: u16, reason: &str, body: &Value) {
    let bytes = serde_json::to_vec(body).unwrap_or_default();
    let header = format!(
        "HTTP/1.1 {} {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization, x-cadence-token, X-Cadence-Client\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status,
        reason,
        bytes.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&bytes);
    let _ = stream.flush();
}

fn sanitize_backup_tag(tag: &str) -> Result<String, DragonfishError> {
    let trimmed = tag.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || trimmed.contains("..")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(DragonfishError::StatePersistence(format!(
            "invalid backup tag '{}'",
            tag
        )));
    }
    Ok(trimmed.to_string())
}

fn write_atomic_file(dest: &Path, content: &[u8]) -> Result<(), DragonfishError> {
    let tmp = dest.with_extension("tmp");
    std::fs::write(&tmp, content)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    std::fs::rename(&tmp, dest)
        .map_err(|e| DragonfishError::StatePersistence(e.to_string()))?;
    Ok(())
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{:02x}", b);
    }
    s
}

#[allow(dead_code)]
fn secret_matches(supplied: &str, expected: &str) -> bool {
    let left=Sha256::digest(supplied.as_bytes());
    let right=Sha256::digest(expected.as_bytes());
    left.iter().zip(right).fold(0u8,|diff,(a,b)|diff | (a^b))==0
}

pub(crate) fn load_pairing_token(app_data: &Path) -> Result<String, DragonfishError> {
    if let Ok(value)=std::env::var("CADENCE_PAIRING_TOKEN") {
        if value.len()<32 || value.len()>256 || !value.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_') {
            return Err(DragonfishError::StatePersistence("CADENCE_PAIRING_TOKEN must contain 32–256 URL-safe random characters".into()));
        }
        return Ok(value);
    }
    let path=app_data.join("pairing-token");
    if path.exists(){
        let value=std::fs::read_to_string(path).map_err(|e|DragonfishError::StatePersistence(e.to_string()))?;
        if value.len()<32 || value.len()>256 || !value.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){return Err(DragonfishError::StatePersistence("Invalid persisted pairing token".into()));}
        return Ok(value);
    }
    let value=format!("{}{}",uuid::Uuid::new_v4().simple(),uuid::Uuid::new_v4().simple());
    use std::fs::OpenOptions;
    let mut options=OpenOptions::new();options.write(true).create_new(true);
    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
    let mut file=options.open(path).map_err(|e|DragonfishError::StatePersistence(e.to_string()))?;
    file.write_all(value.as_bytes()).and_then(|_|file.sync_all()).map_err(|e|DragonfishError::StatePersistence(e.to_string()))?;
    Ok(value)
}

/// Validates that the TrueNAS Dragonfish `Dockerfile` enforces a headless `linux/amd64`
/// release build without GUI/Tauri dependencies, runs as non-root `568:568` (`apps`),
/// exposes `4040` and `18890`, and defines a healthcheck.
pub fn validate_dragonfish_dockerfile(dockerfile_text: &str) -> Result<(), DragonfishError> {
    let required_tokens = [
        "--no-default-features",
        "bundled-sqlite",
        "cadence-headless",
        "568:568",
        "4040",
        "18890",
        "HEALTHCHECK",
        "/var/lib/cadence",
        "/music",
    ];
    for token in required_tokens {
        if !dockerfile_text.contains(token) {
            return Err(DragonfishError::RecipeValidation(format!(
                "Dockerfile is missing required Dragonfish token '{}'",
                token
            )));
        }
    }
    Ok(())
}

/// Validates that the TrueNAS SCALE Dragonfish 24.04 Custom App YAML manifest enforces:
/// - `replicas: 1` and `Recreate` replacement upgrade strategy (never two instances on one WAL DB)
/// - `hostNetwork: true` for SSDP UDP 1900 and direct wired RS130 HTTP 18890 reachability
/// - non-root `568` (`apps`) UID/GID/fsGroup
/// - `IPC_LOCK` capability for `mlock` pinned audio buffers
/// - persistent `/var/lib/cadence` mount and read-only `/music` (`readOnly: true`)
/// - bounded `/tmp` `emptyDir` (`Memory`) and container memory limit
/// - explicit `CADENCE_ADVERTISED_IP`, `4040`, and `18890` ports
pub fn validate_dragonfish_custom_app_yaml(yaml_text: &str) -> Result<(), DragonfishError> {
    let required_snippets = [
        "replicas: 1",
        "type: Recreate",
        "hostNetwork: true",
        "runAsNonRoot: true",
        "runAsUser: 568",
        "runAsGroup: 568",
        "fsGroup: 568",
        "IPC_LOCK",
        "mountPath: /var/lib/cadence",
        "mountPath: /music",
        "readOnly: true",
        "mountPath: /tmp",
        "CADENCE_ADVERTISED_IP",
        "4040",
        "18890",
        "1900",
    ];
    for snippet in required_snippets {
        if !yaml_text.contains(snippet) {
            return Err(DragonfishError::RecipeValidation(format!(
                "Dragonfish 24.04 Custom App recipe is missing required setting '{}'",
                snippet
            )));
        }
    }
    Ok(())
}

trait ControlIo: Read+Write {}
impl<T:Read+Write> ControlIo for T {}

struct ControlConnection {tcp:TcpStream,tls:Option<rustls::ServerConnection>}
impl Read for ControlConnection {
    fn read(&mut self,buf:&mut[u8])->std::io::Result<usize>{match &mut self.tls{Some(tls)=>rustls::Stream::new(tls,&mut self.tcp).read(buf),None=>self.tcp.read(buf)}}
}
impl Write for ControlConnection {
    fn write(&mut self,buf:&[u8])->std::io::Result<usize>{match &mut self.tls{Some(tls)=>rustls::Stream::new(tls,&mut self.tcp).write(buf),None=>self.tcp.write(buf)}}
    fn flush(&mut self)->std::io::Result<()>{match &mut self.tls{Some(tls)=>rustls::Stream::new(tls,&mut self.tcp).flush(),None=>self.tcp.flush()}}
}
impl ControlConnection {
    fn finish(&mut self){if let Some(tls)=&mut self.tls{tls.send_close_notify();let _=rustls::Stream::new(tls,&mut self.tcp).flush();}}
}
pub(crate) fn parse_tls(pem:&str,key_path:&Path)->Result<Arc<rustls::ServerConfig>,DragonfishError>{
    let error=|e:String|DragonfishError::StatePersistence(format!("Invalid TLS identity: {e}"));
    let certs=rustls_pemfile::certs(&mut pem.as_bytes()).collect::<std::result::Result<Vec<_>,_>>().map_err(|e|error(e.to_string()))?;
    let key=std::fs::read(key_path).map_err(|e|error(e.to_string()))?;
    let key=rustls_pemfile::private_key(&mut key.as_slice()).map_err(|e|error(e.to_string()))?.ok_or_else(||error("Private key missing".into()))?;
    let cfg=rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().map_err(|e|error(e.to_string()))?.with_no_client_auth().with_single_cert(certs,key).map_err(|e|error(e.to_string()))?;
    Ok(Arc::new(cfg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_runtime::renderer_discovery::{CapabilityEvidence, DiscoveredRenderer};

    fn test_registry(app_data_dir: PathBuf) -> LinuxRendererRegistry {
        LinuxRendererRegistry {
            app_data_dir,
            renderer_profiles: RendererPacerProfileFile::built_in_defaults(),
            renderer_pacing_overrides: HashMap::new(),
            media_server_addr: "127.0.0.1:0".parse().unwrap(),
            advertised_ip: Ipv4Addr::LOCALHOST,
            active_session: Arc::new(Mutex::new(None)),
            paused_flag: Arc::new(AtomicBool::new(false)),
            shared_buffers: Arc::new(Mutex::new(HashMap::new())),
            track_meta: Arc::new(Mutex::new(HashMap::new())),
            discovered_control_url: Arc::new(Mutex::new(None)),
            bridge_slot: Arc::new(Mutex::new(None)),
            selected_udn: None,
            selected_label: None,
            discovered: HashMap::new(),
            manual_override: None,
            allow_loopback_for_tests: true,
        }
    }

    fn make_endpoint(udn: &str, label: &str, desc_url: &str, ctrl_url: &str) -> DiscoveredRendererEndpoint {
        DiscoveredRendererEndpoint {
            renderer: DiscoveredRenderer {
                udn: udn.to_string(),
                label: label.to_string(),
                manufacturer: Some("CITECH".into()),
                model: Some("RS130".into()),
                rendering_control: false,
                connection_manager: false,
                capability: CapabilityEvidence::NONE,
            },
            model_description: Some("HiFi ROSE".into()),
            description_url: desc_url.to_string(),
            control_url: ctrl_url.to_string(),
        }
    }

    #[test]
    fn apply_discovery_endpoints_preserves_bound_renderer_via_unicast_and_clears_when_unreachable() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let _ = listener.set_nonblocking(true);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let udn = "uuid:rose-67-preserve";
        let xml = format!(
            "<?xml version=\"1.0\"?><root><device><deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType><friendlyName>ROSE-67</friendlyName><manufacturer>CITECH</manufacturer><modelName>RS130</modelName><UDN>{udn}</UDN><serviceList><service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/av</controlURL></service></serviceList></device></root>"
        );
        let server = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let mut buf = [0u8; 1024];
                        let _ = stream.read(&mut buf);
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            xml.len(),
                            xml
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let temp_dir = std::env::temp_dir().join(format!("cadence-df-preserve-{}", uuid::Uuid::new_v4()));
        let mut reg = test_registry(temp_dir);
        let desc_url = format!("http://{addr}/desc.xml");
        let ctrl_url = format!("http://{addr}/av");
        let ep = make_endpoint(udn, "ROSE-67", &desc_url, &ctrl_url);
        let dev = LinuxRendererRegistry::device_from_endpoint(&ep);
        reg.bind_device(dev, "ROSE-67".into());

        // SSDP misses ROSE-67, but unicast probe succeeds -> stays bound and online
        let out_alive = reg.apply_discovery_endpoints(vec![], true).unwrap();
        assert_eq!(out_alive.label, "ROSE-67");
        assert!(reg.active_bridge_udn().is_some());
        assert_eq!(
            reg.discovered_control_url.lock().unwrap().as_deref(),
            Some(ctrl_url.as_str())
        );

        // Shut down fixture -> unicast probe fails -> transitions cleanly to Offline
        stop.store(true, Ordering::Release);
        let _ = server.join();
        let out_offline = reg.apply_discovery_endpoints(vec![], true).unwrap();
        assert_eq!(out_offline.label, "ROSE-67 (Offline)");
        assert!(reg.active_bridge_udn().is_none());
        assert!(reg.discovered_control_url.lock().unwrap().is_none());
    }

    #[test]
    fn rebind_selected_from_endpoints_updates_control_url_on_port_rotation() {
        let temp_dir = std::env::temp_dir().join(format!("cadence-df-rotate-{}", uuid::Uuid::new_v4()));
        let mut reg = test_registry(temp_dir);
        let udn = "uuid:rose-67-rotate";
        let old_ep = make_endpoint(udn, "ROSE-67", "http://127.0.0.1:30001/desc", "http://127.0.0.1:30001/av");
        reg.bind_device(LinuxRendererRegistry::device_from_endpoint(&old_ep), "ROSE-67".into());
        assert_eq!(
            reg.discovered_control_url.lock().unwrap().as_deref(),
            Some("http://127.0.0.1:30001/av")
        );

        let new_ep = make_endpoint(udn, "ROSE-67", "http://127.0.0.1:38952/desc", "http://127.0.0.1:38952/av");
        let other_ep = make_endpoint("uuid:other-tv", "TV", "http://127.0.0.1:9197/dmr", "http://127.0.0.1:9197/av");
        let out = reg.rebind_selected_from_endpoints(vec![other_ep, new_ep]).unwrap();
        assert_eq!(out.label, "ROSE-67");
        assert_eq!(
            reg.discovered_control_url.lock().unwrap().as_deref(),
            Some("http://127.0.0.1:38952/av")
        );
        assert_eq!(
            reg.bridge_slot.lock().unwrap().as_ref().unwrap().device.control_url,
            "http://127.0.0.1:38952/av"
        );
        assert!(reg.discovered.contains_key("other-tv"));
    }
}
