#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Standalone Cadence Recommendation Engine launcher (`cadence-recommendation.exe`).
//! Supervises the bundled Python runtime (`server.py`), provides a zero-CLI first-run
//! bootstrap (self-signed TLS cert, ingest token, safe CPU affinity mask, config.json),
//! a Windows System Tray menu, and optional Windows Service mode.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use uuid::Uuid;

const DEFAULT_REC_PORT: u16 = 8443;
const DEFAULT_SETUP_PORT: u16 = 8444;
const RESTART_EXIT_CODE: i32 = 42;
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
const WINDOWS_SERVICE_NAME: &str = "CadenceRecommendationEngine";

static SHUTDOWN: AtomicBool = AtomicBool::new(false);
static RESTART_REQUESTED: AtomicBool = AtomicBool::new(false);
static SERVER_READY: AtomicBool = AtomicBool::new(false);

fn format_tray_status(engine_url: &str, ready: bool) -> String {
    if ready {
        format!("Running — {engine_url}")
    } else {
        "Starting up (loading AI models)...".to_string()
    }
}

fn format_tray_tooltip(engine_url: &str, ready: bool) -> String {
    if ready {
        format!("Cadence Recommendation ({engine_url})")
    } else {
        "Cadence Recommendation — Starting up...".to_string()
    }
}

fn probe_server_ready(host: &str, port: u16) -> bool {
    let connect_host = if host.is_empty() || host == "0.0.0.0" || host == "::" {
        "127.0.0.1"
    } else {
        host
    };
    let Ok(addr) = format!("{connect_host}:{port}").parse::<std::net::SocketAddr>() else {
        return false;
    };
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_ok()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecConfig {
    host: String,
    port: u16,
    setup_port: u16,
    mask: u64,
    origins: Vec<String>,
    cert: String,
    key: String,
    ingest_token: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default = "default_device")]
    device: String,
    #[serde(default)]
    music_context: bool,
    #[serde(default)]
    llm_model: Option<String>,
    #[serde(default = "default_llm_url")]
    llm_url: String,
    #[serde(default)]
    audio_worker_enabled: bool,
    #[serde(default = "default_quota_mib")]
    audio_stage_quota_mib: u64,
    #[serde(default)]
    require_query_key: bool,
    // The Python add-on manager owns these preferences, including searxng.
    #[serde(flatten)]
    addons: std::collections::BTreeMap<String, serde_json::Value>,
}

fn default_device() -> String {
    "cpu".to_string()
}

fn default_llm_url() -> String {
    "http://127.0.0.1:11434".to_string()
}

fn default_quota_mib() -> u64 {
    4096
}

fn default_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("CadenceRecommendation");
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        return PathBuf::from(home)
            .join(".cadence")
            .join("recommendation");
    }
    PathBuf::from(".").join("CadenceRecommendation")
}

fn detect_private_lan_ipv4() -> String {
    if let Ok(ip) = local_ip_address::local_ip() {
        if let IpAddr::V4(v4) = ip {
            if v4.is_private() || v4.is_loopback() {
                return v4.to_string();
            }
        }
    }
    "127.0.0.1".to_string()
}

fn compute_safe_affinity_mask(logical_cpus: usize) -> u64 {
    let clamped = logical_cpus.clamp(1, 63);
    let all = (1u64 << clamped) - 1;
    let isolated = all & !0x3u64;
    if isolated >= 4 {
        isolated
    } else {
        // Fallback for 1-2 core VMs/CI runners so isolate() receives >= 0x4
        0x4u64
    }
}

fn generate_self_signed_cert(cert_path: &Path, key_path: &Path, lan_ip: &str) -> Result<(), String> {
    use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, SanType};
    let mut params = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, "Cadence Recommendation Engine");
    params.distinguished_name = dn;
    params.subject_alt_names = vec![
        SanType::DnsName("localhost".try_into().map_err(|e| format!("{e}"))?),
        SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)),
    ];
    if let Ok(parsed) = lan_ip.parse::<Ipv4Addr>() {
        if !parsed.is_loopback() {
            params.subject_alt_names.push(SanType::IpAddress(IpAddr::V4(parsed)));
        }
    }
    let key_pair = KeyPair::generate().map_err(|e| format!("Key generation failed: {e}"))?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| format!("Certificate signing failed: {e}"))?;
    if let Some(parent) = cert_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir certs failed: {e}"))?;
    }
    fs::write(cert_path, cert.pem()).map_err(|e| format!("write cert failed: {e}"))?;
    fs::write(key_path, key_pair.serialize_pem()).map_err(|e| format!("write key failed: {e}"))?;
    Ok(())
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn bootstrap_data_dir(
    data_dir: &Path,
    port_override: Option<u16>,
    setup_port_override: Option<u16>,
) -> Result<RecConfig, String> {
    for sub in ["certs", "logs", "models", "collection", "audio_staging"] {
        fs::create_dir_all(data_dir.join(sub))
            .map_err(|e| format!("Failed creating {}: {e}", data_dir.join(sub).display()))?;
    }
    let config_path = data_dir.join("config.json");
    let cert_path = data_dir.join("certs").join("server.pem");
    let key_path = data_dir.join("certs").join("server.key");
    let ingest_key_path = data_dir.join("ingest.key");

    let mut cfg: RecConfig = if config_path.is_file() {
        let raw = fs::read_to_string(&config_path)
            .map_err(|e| format!("Failed reading config.json: {e}"))?;
        serde_json::from_str(&raw).map_err(|e| format!("Invalid config.json: {e}"))?
    } else {
        let lan_ip = detect_private_lan_ipv4();
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        RecConfig {
            host: lan_ip.clone(),
            port: port_override.unwrap_or(DEFAULT_REC_PORT),
            setup_port: setup_port_override.unwrap_or(DEFAULT_SETUP_PORT),
            mask: compute_safe_affinity_mask(cpus),
            origins: vec![
                "https://localhost".to_string(),
                "http://tauri.localhost".to_string(),
                "https://tauri.localhost".to_string(),
                "http://localhost:5173".to_string(),
                format!("https://{lan_ip}:4040"),
            ],
            cert: cert_path.to_string_lossy().to_string(),
            key: key_path.to_string_lossy().to_string(),
            ingest_token: token,
            model: None,
            device: default_device(),
            music_context: false,
            llm_model: None,
            llm_url: default_llm_url(),
            audio_worker_enabled: false,
            audio_stage_quota_mib: default_quota_mib(),
            require_query_key: false,
            addons: Default::default(),
        }
    };

    if let Some(p) = port_override {
        cfg.port = p;
    }
    if let Some(sp) = setup_port_override {
        cfg.setup_port = sp;
    }

    if !cert_path.is_file() || !key_path.is_file() {
        generate_self_signed_cert(&cert_path, &key_path, &cfg.host)?;
        cfg.cert = cert_path.to_string_lossy().to_string();
        cfg.key = key_path.to_string_lossy().to_string();
    }

    if cfg.ingest_token.trim().is_empty() {
        cfg.ingest_token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    }
    if !ingest_key_path.is_file() {
        fs::write(&ingest_key_path, sha256_hex(&cfg.ingest_token))
            .map_err(|e| format!("Failed writing ingest.key: {e}"))?;
    }

    let serialized =
        serde_json::to_string_pretty(&cfg).map_err(|e| format!("Serialize config failed: {e}"))?;
    let tmp = config_path.with_extension("json.tmp");
    fs::write(&tmp, serialized).map_err(|e| format!("Failed writing temp config: {e}"))?;
    fs::rename(&tmp, &config_path).map_err(|e| format!("Failed finalizing config.json: {e}"))?;
    Ok(cfg)
}

fn rotate_log_if_large(log_path: &Path) {
    if let Ok(meta) = fs::metadata(log_path) {
        if meta.len() > MAX_LOG_BYTES {
            let old = log_path.with_extension("log.prev");
            let _ = fs::remove_file(&old);
            let _ = fs::rename(log_path, &old);
        }
    }
}

fn append_log(data_dir: &Path, message: &str) {
    let logs = data_dir.join("logs");
    let _ = fs::create_dir_all(&logs);
    let log_path = logs.join("engine.log");
    rotate_log_if_large(&log_path);
    if let Ok(mut fh) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let ts = chrono::Utc::now().to_rfc3339();
        let _ = writeln!(fh, "[{ts}] [launcher] {message}");
    }
}

fn resolve_runtime_paths(
    python_override: Option<&Path>,
    app_dir_override: Option<&Path>,
) -> (PathBuf, PathBuf) {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let python = python_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| {
            let bundled = exe_dir.join("runtime").join("python.exe");
            if bundled.is_file() {
                bundled
            } else {
                PathBuf::from("python")
            }
        });
    let app_dir = app_dir_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| {
            let bundled = exe_dir.join("app");
            if bundled.join("server.py").is_file() {
                bundled
            } else {
                PathBuf::from("recommendation")
            }
        });
    (python, app_dir)
}

#[cfg(windows)]
struct JobObjectGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for JobObjectGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn create_kill_on_close_job() -> Option<JobObjectGuard> {
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            windows_sys::Win32::Foundation::CloseHandle(job);
            return None;
        }
        Some(JobObjectGuard(job))
    }
}

#[cfg(windows)]
fn assign_child_to_job(job: &Option<JobObjectGuard>, child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
    if let Some(guard) = job.as_ref() {
        unsafe {
            let _ = AssignProcessToJobObject(guard.0, child.as_raw_handle() as _);
        }
    }
}

#[cfg(not(windows))]
struct JobObjectGuard;
#[cfg(not(windows))]
fn create_kill_on_close_job() -> Option<JobObjectGuard> {
    None
}
#[cfg(not(windows))]
fn assign_child_to_job(_job: &Option<JobObjectGuard>, _child: &Child) {}

fn spawn_python_server(
    python: &Path,
    app_dir: &Path,
    data_dir: &Path,
    setup_port: u16,
    job: &Option<JobObjectGuard>,
) -> Result<Child, String> {
    let logs = data_dir.join("logs");
    fs::create_dir_all(&logs).map_err(|e| format!("Failed creating logs dir: {e}"))?;
    let log_path = logs.join("engine.log");
    rotate_log_if_large(&log_path);
    let log_out: File = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("Failed opening engine.log: {e}"))?;
    let log_err = log_out
        .try_clone()
        .map_err(|e| format!("Failed cloning log handle: {e}"))?;

    let server_py = app_dir.join("server.py");
    let config_path = data_dir.join("config.json");
    let mut cmd = Command::new(python);
    cmd.arg("-u")
        .arg(&server_py)
        .arg("--data-dir")
        .arg(data_dir)
        .arg("--config")
        .arg(&config_path)
        .arg("--setup-port")
        .arg(setup_port.to_string())
        .current_dir(app_dir)
        .stdout(Stdio::from(log_out))
        .stderr(Stdio::from(log_err));

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }

    let child = cmd.spawn().map_err(|e| {
        format!(
            "Failed to launch Python runtime ({} {}): {e}",
            python.display(),
            server_py.display()
        )
    })?;
    assign_child_to_job(job, &child);
    append_log(
        data_dir,
        &format!("Started server.py (pid={}, setup_port={setup_port})", child.id()),
    );
    Ok(child)
}

#[cfg(windows)]
fn attach_parent_console_if_present() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console_if_present() {}

#[cfg(windows)]
struct HandleGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
const SINGLETON_MUTEX_NAME: &str = "Local\\CadenceRecommendationEngineSingleton\0";
#[cfg(windows)]
const STOP_EVENT_NAME: &str = "Local\\CadenceRecommendationEngineStop\0";

#[cfg(windows)]
fn acquire_single_instance_guard() -> Option<HandleGuard> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = SINGLETON_MUTEX_NAME.encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return None;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(handle);
        }
        return None;
    }
    Some(HandleGuard(handle))
}

#[cfg(windows)]
fn create_stop_event() -> Option<HandleGuard> {
    use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent};
    let name: Vec<u16> = STOP_EVENT_NAME.encode_utf16().collect();
    let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
    if handle.is_null() {
        return None;
    }
    unsafe {
        let _ = ResetEvent(handle);
    }
    Some(HandleGuard(handle))
}

#[cfg(windows)]
fn is_stop_event_signaled(event: &Option<HandleGuard>) -> bool {
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    let Some(guard) = event.as_ref() else {
        return false;
    };
    unsafe { WaitForSingleObject(guard.0, 0) == WAIT_OBJECT_0 }
}

#[cfg(windows)]
fn is_running_instance_present() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::OpenMutexW;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let name: Vec<u16> = SINGLETON_MUTEX_NAME.encode_utf16().collect();
    let mtx = unsafe { OpenMutexW(SYNCHRONIZE, 0, name.as_ptr()) };
    if mtx.is_null() {
        false
    } else {
        unsafe {
            CloseHandle(mtx);
        }
        true
    }
}

#[cfg(windows)]
fn signal_running_stop() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenEventW, OpenMutexW, SetEvent, EVENT_MODIFY_STATE,
    };
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let event_name: Vec<u16> = STOP_EVENT_NAME.encode_utf16().collect();
    let ev = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, event_name.as_ptr()) };
    if ev.is_null() {
        return false;
    }
    unsafe {
        let _ = SetEvent(ev);
        CloseHandle(ev);
    }
    let mutex_name: Vec<u16> = SINGLETON_MUTEX_NAME.encode_utf16().collect();
    for _ in 0..100 {
        let mtx = unsafe { OpenMutexW(SYNCHRONIZE, 0, mutex_name.as_ptr()) };
        if mtx.is_null() {
            return true;
        }
        unsafe {
            CloseHandle(mtx);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[cfg(windows)]
fn open_shell_target(target: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let tgt: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            tgt.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(windows)]
fn copy_to_clipboard(text: &str) {
    use std::os::windows::process::CommandExt;
    if let Ok(mut child) = Command::new("cmd")
        .args(["/C", "clip"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

#[cfg(windows)]
mod tray {
    use super::{
        copy_to_clipboard, format_tray_status, format_tray_tooltip, open_shell_target,
        RESTART_REQUESTED, SERVER_READY, SHUTDOWN,
    };
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW,
        LookupIconIdFromDirectoryEx, PostMessageW, PostQuitMessage, RegisterClassW,
        SetForegroundWindow, TrackPopupMenu, TranslateMessage, IDI_APPLICATION, LR_DEFAULTCOLOR,
        MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_CLOSE,
        WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WNDCLASSW,
    };

    static EMBEDDED_ICO: &[u8] = include_bytes!("../../icons/icon.ico");
    static TRAY_STATE: Mutex<Option<TrayState>> = Mutex::new(None);

    #[derive(Clone)]
    pub struct TrayState {
        pub engine_url: String,
        pub setup_url: String,
        pub ingest_token: String,
        pub data_dir: PathBuf,
        pub log_path: PathBuf,
    }

    const WM_TRAYICON: u32 = WM_APP + 1;
    const WM_REFRESH_TIP: u32 = WM_APP + 2;
    const CMD_STATUS: usize = 1001;
    const CMD_OPEN_SETUP: usize = 1002;
    const CMD_COPY_URL: usize = 1003;
    const CMD_COPY_TOKEN: usize = 1004;
    const CMD_RESTART: usize = 1005;
    const CMD_OPEN_DATA: usize = 1006;
    const CMD_OPEN_LOGS: usize = 1007;
    const CMD_QUIT: usize = 1008;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn load_icon() -> windows_sys::Win32::UI::WindowsAndMessaging::HICON {
        let offset = LookupIconIdFromDirectoryEx(EMBEDDED_ICO.as_ptr(), 1, 32, 32, LR_DEFAULTCOLOR);
        if offset > 0 && (offset as usize) < EMBEDDED_ICO.len() {
            let slice = &EMBEDDED_ICO[offset as usize..];
            let hicon = CreateIconFromResourceEx(
                slice.as_ptr(),
                slice.len() as u32,
                1,
                0x0003_0000,
                32,
                32,
                LR_DEFAULTCOLOR,
            );
            if !hicon.is_null() {
                return hicon;
            }
        }
        LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
    }

    fn current_state() -> Option<TrayState> {
        TRAY_STATE.lock().ok().and_then(|s| s.clone())
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TRAYICON => {
                let ev = lparam as u32;
                if ev == WM_LBUTTONDBLCLK {
                    if let Some(st) = current_state() {
                        open_shell_target(&st.setup_url);
                    }
                } else if ev == WM_RBUTTONUP {
                    let hmenu = CreatePopupMenu();
                    if !hmenu.is_null() {
                        let status = current_state()
                            .map(|s| format_tray_status(&s.engine_url, SERVER_READY.load(Ordering::Acquire)))
                            .unwrap_or_else(|| "Cadence Recommendation Engine".into());
                        let entries = [
                            (MF_STRING | MF_GRAYED, CMD_STATUS, status),
                            (MF_SEPARATOR, 0, String::new()),
                            (MF_STRING, CMD_OPEN_SETUP, "Open Setup && AI Models...".into()),
                            (MF_STRING, CMD_COPY_URL, "Copy Engine Address".into()),
                            (MF_STRING, CMD_COPY_TOKEN, "Copy Ingest Token".into()),
                            (MF_SEPARATOR, 0, String::new()),
                            (MF_STRING, CMD_RESTART, "Restart Engine".into()),
                            (MF_STRING, CMD_OPEN_DATA, "Open Data Folder".into()),
                            (MF_STRING, CMD_OPEN_LOGS, "Open Logs".into()),
                            (MF_SEPARATOR, 0, String::new()),
                            (MF_STRING, CMD_QUIT, "Quit".into()),
                        ];
                        for (flags, id, label) in entries {
                            if flags == MF_SEPARATOR {
                                AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
                            } else {
                                let w = to_wide(&label);
                                AppendMenuW(hmenu, flags, id, w.as_ptr());
                            }
                        }
                        let mut pt = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        SetForegroundWindow(hwnd);
                        TrackPopupMenu(
                            hmenu,
                            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                            pt.x,
                            pt.y,
                            0,
                            hwnd,
                            std::ptr::null(),
                        );
                        DestroyMenu(hmenu);
                    }
                }
                0
            }
            WM_COMMAND => {
                match wparam & 0xffff {
                    CMD_OPEN_SETUP => {
                        if let Some(st) = current_state() {
                            open_shell_target(&st.setup_url);
                        }
                    }
                    CMD_COPY_URL => {
                        if let Some(st) = current_state() {
                            copy_to_clipboard(&st.engine_url);
                        }
                    }
                    CMD_COPY_TOKEN => {
                        if let Some(st) = current_state() {
                            copy_to_clipboard(&st.ingest_token);
                        }
                    }
                    CMD_RESTART => {
                        RESTART_REQUESTED.store(true, Ordering::Release);
                    }
                    CMD_OPEN_DATA => {
                        if let Some(st) = current_state() {
                            open_shell_target(&st.data_dir.to_string_lossy());
                        }
                    }
                    CMD_OPEN_LOGS => {
                        if let Some(st) = current_state() {
                            open_shell_target(&st.log_path.to_string_lossy());
                        }
                    }
                    CMD_QUIT => {
                        SHUTDOWN.store(true, Ordering::Release);
                        PostQuitMessage(0);
                    }
                    _ => {}
                }
                0
            }
            WM_REFRESH_TIP => {
                if let Some(st) = current_state() {
                    let tip = format_tray_tooltip(&st.engine_url, SERVER_READY.load(Ordering::Acquire));
                    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = 1;
                    nid.uFlags = NIF_TIP;
                    let max_len = nid.szTip.len() - 1;
                    for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(max_len)) {
                        *dst = src;
                    }
                    Shell_NotifyIconW(NIM_MODIFY, &nid);
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn spawn_tray_thread(state: TrayState) -> Option<(std::thread::JoinHandle<()>, usize)> {
        let tip = format_tray_tooltip(&state.engine_url, SERVER_READY.load(Ordering::Acquire));
        if let Ok(mut slot) = TRAY_STATE.lock() {
            *slot = Some(state);
        }
        let (tx, rx) = std::sync::mpsc::channel::<usize>();
        let handle = std::thread::Builder::new()
            .name("cadence-rec-tray".into())
            .spawn(move || unsafe {
                let hinstance = GetModuleHandleW(std::ptr::null());
                let class_name = to_wide("CadenceRecommendationTrayClass");
                let wc = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinstance,
                    hIcon: std::ptr::null_mut(),
                    hCursor: std::ptr::null_mut(),
                    hbrBackground: std::ptr::null_mut(),
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: class_name.as_ptr(),
                };
                RegisterClassW(&wc);
                let title = to_wide("Cadence Recommendation Engine");
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    hinstance,
                    std::ptr::null(),
                );
                let _ = tx.send(hwnd as usize);
                if hwnd.is_null() {
                    return;
                }
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd;
                nid.uID = 1;
                nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                nid.uCallbackMessage = WM_TRAYICON;
                nid.hIcon = load_icon();
                let max_len = nid.szTip.len() - 1;
                for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(max_len)) {
                    *dst = src;
                }
                Shell_NotifyIconW(NIM_ADD, &nid);

                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                Shell_NotifyIconW(NIM_DELETE, &nid);
                DestroyWindow(hwnd);
            })
            .ok()?;
        let hwnd = rx.recv().ok().unwrap_or(0);
        Some((handle, hwnd))
    }

    pub fn notify_status_changed(hwnd_val: usize) {
        if hwnd_val != 0 {
            unsafe {
                PostMessageW(hwnd_val as HWND, WM_REFRESH_TIP, 0, 0);
            }
        }
    }

    pub fn close_tray_window(hwnd_val: usize) {
        if hwnd_val != 0 {
            unsafe {
                PostMessageW(hwnd_val as HWND, WM_CLOSE, 0, 0);
            }
        }
    }
}

#[cfg(windows)]
mod win_service {
    use super::{
        bootstrap_data_dir, create_kill_on_close_job, resolve_runtime_paths, spawn_python_server,
        RESTART_EXIT_CODE, SHUTDOWN, WINDOWS_SERVICE_NAME,
    };
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Mutex;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        GetLastError, ERROR_ACCESS_DENIED, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_EXISTS,
        NO_ERROR,
    };
    use windows_sys::Win32::System::Services::{
        ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
        CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
        RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW,
        StartServiceW, SC_HANDLE, SC_MANAGER_ALL_ACCESS, SC_MANAGER_CONNECT,
        SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_ALL_ACCESS, SERVICE_AUTO_START,
        SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONTROL_INTERROGATE,
        SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL,
        SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_START_PENDING,
        SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOP, SERVICE_STOPPED, SERVICE_STOP_PENDING,
        SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
    };

    const SERVICE_DISPLAY: &str = "Cadence Recommendation Engine";
    const SERVICE_DESC: &str =
        "Local Cadence AI search, voice transcription, and acoustic similarity server.";
    const STANDARD_RIGHTS_DELETE: u32 = 0x0001_0000;

    static SVC_PARAMS: Mutex<Option<(PathBuf, Option<u16>, Option<u16>)>> = Mutex::new(None);
    static STATUS_HANDLE: AtomicIsize = AtomicIsize::new(0);

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct ScmHandle(SC_HANDLE);
    impl Drop for ScmHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseServiceHandle(self.0);
                }
            }
        }
    }

    fn quote(s: &str) -> String {
        if s.is_empty() || s.contains([' ', '\t', '"']) {
            format!("\"{}\"", s.replace('"', "\\\""))
        } else {
            s.to_string()
        }
    }

    fn err_msg(op: &str, code: u32) -> String {
        if code == ERROR_ACCESS_DENIED {
            format!("{op} failed: access denied (run as Administrator)")
        } else if code == ERROR_SERVICE_DOES_NOT_EXIST {
            format!("{op} failed: service '{WINDOWS_SERVICE_NAME}' is not installed")
        } else {
            format!("{op} failed with Windows error {code}")
        }
    }

    pub fn install(data_dir: &Path, port: u16, setup_port: u16) -> Result<(), String> {
        std::fs::create_dir_all(data_dir).map_err(|e| format!("create_dir_all failed: {e}"))?;
        let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
        let bin_path = [
            quote(&exe.to_string_lossy()),
            "--service-run".into(),
            "--no-tray".into(),
            "--data-dir".into(),
            quote(&data_dir.to_string_lossy()),
            "--port".into(),
            port.to_string(),
            "--setup-port".into(),
            setup_port.to_string(),
        ]
        .join(" ");

        let scm = ScmHandle(unsafe {
            OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ALL_ACCESS)
        });
        if scm.0.is_null() {
            return Err(err_msg("OpenSCManagerW", unsafe { GetLastError() }));
        }
        let name_w = to_wide(WINDOWS_SERVICE_NAME);
        let disp_w = to_wide(SERVICE_DISPLAY);
        let cmd_w = to_wide(&bin_path);
        let svc_raw = unsafe {
            CreateServiceW(
                scm.0,
                name_w.as_ptr(),
                disp_w.as_ptr(),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                cmd_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        let svc = if svc_raw.is_null() {
            let err = unsafe { GetLastError() };
            if err != ERROR_SERVICE_EXISTS {
                return Err(err_msg("CreateServiceW", err));
            }
            let existing = unsafe {
                OpenServiceW(scm.0, name_w.as_ptr(), SERVICE_CHANGE_CONFIG | SERVICE_QUERY_STATUS)
            };
            if existing.is_null() {
                return Err(err_msg("OpenServiceW", unsafe { GetLastError() }));
            }
            let ok = unsafe {
                ChangeServiceConfigW(
                    existing,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    cmd_w.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    disp_w.as_ptr(),
                )
            };
            if ok == 0 {
                let c = unsafe { GetLastError() };
                unsafe {
                    CloseServiceHandle(existing);
                }
                return Err(err_msg("ChangeServiceConfigW", c));
            }
            ScmHandle(existing)
        } else {
            ScmHandle(svc_raw)
        };

        let mut desc_w = to_wide(SERVICE_DESC);
        let desc = SERVICE_DESCRIPTIONW {
            lpDescription: desc_w.as_mut_ptr(),
        };
        unsafe {
            let _ = ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_DESCRIPTION, &desc as *const _ as _);
        }
        Ok(())
    }

    pub fn start() -> Result<(), String> {
        let scm = ScmHandle(unsafe {
            OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT)
        });
        if scm.0.is_null() {
            return Err(err_msg("OpenSCManagerW", unsafe { GetLastError() }));
        }
        let name_w = to_wide(WINDOWS_SERVICE_NAME);
        let svc = ScmHandle(unsafe {
            OpenServiceW(scm.0, name_w.as_ptr(), SERVICE_START | SERVICE_QUERY_STATUS)
        });
        if svc.0.is_null() {
            return Err(err_msg("OpenServiceW", unsafe { GetLastError() }));
        }
        let ok = unsafe { StartServiceW(svc.0, 0, std::ptr::null()) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code != 1056 {
                return Err(err_msg("StartServiceW", code));
            }
        }
        Ok(())
    }

    pub fn stop() -> Result<(), String> {
        let scm = ScmHandle(unsafe {
            OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT)
        });
        if scm.0.is_null() {
            return Err(err_msg("OpenSCManagerW", unsafe { GetLastError() }));
        }
        let name_w = to_wide(WINDOWS_SERVICE_NAME);
        let svc = ScmHandle(unsafe {
            OpenServiceW(scm.0, name_w.as_ptr(), SERVICE_STOP | SERVICE_QUERY_STATUS)
        });
        if svc.0.is_null() {
            return Err(err_msg("OpenServiceW", unsafe { GetLastError() }));
        }
        let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        let _ = unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status) };
        for _ in 0..40 {
            if unsafe { QueryServiceStatus(svc.0, &mut status) } != 0
                && status.dwCurrentState == SERVICE_STOPPED
            {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    }

    pub fn uninstall() -> Result<(), String> {
        let _ = stop();
        let scm = ScmHandle(unsafe {
            OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT)
        });
        if scm.0.is_null() {
            return Err(err_msg("OpenSCManagerW", unsafe { GetLastError() }));
        }
        let name_w = to_wide(WINDOWS_SERVICE_NAME);
        let svc = ScmHandle(unsafe {
            OpenServiceW(scm.0, name_w.as_ptr(), STANDARD_RIGHTS_DELETE | SERVICE_QUERY_STATUS)
        });
        if svc.0.is_null() {
            return Err(err_msg("OpenServiceW", unsafe { GetLastError() }));
        }
        if unsafe { DeleteService(svc.0) } == 0 {
            return Err(err_msg("DeleteService", unsafe { GetLastError() }));
        }
        Ok(())
    }

    fn set_state(handle: SERVICE_STATUS_HANDLE, state: u32, wait_hint: u32, checkpoint: u32) {
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING {
                SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
            } else {
                0
            },
            dwWin32ExitCode: 0,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: checkpoint,
            dwWaitHint: wait_hint,
        };
        unsafe {
            let _ = SetServiceStatus(handle, &status);
        }
    }

    unsafe extern "system" fn ctrl_handler(
        ctrl: u32,
        _ev_type: u32,
        _ev_data: *mut std::ffi::c_void,
        _ctx: *mut std::ffi::c_void,
    ) -> u32 {
        match ctrl {
            SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
                SHUTDOWN.store(true, Ordering::Release);
                let h = STATUS_HANDLE.load(Ordering::Acquire) as SERVICE_STATUS_HANDLE;
                if !h.is_null() {
                    set_state(h, SERVICE_STOP_PENDING, 10_000, 1);
                }
                NO_ERROR
            }
            SERVICE_CONTROL_INTERROGATE => NO_ERROR,
            _ => NO_ERROR,
        }
    }

    unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
        let name_w = to_wide(WINDOWS_SERVICE_NAME);
        let handle = RegisterServiceCtrlHandlerExW(name_w.as_ptr(), Some(ctrl_handler), std::ptr::null_mut());
        if handle.is_null() {
            return;
        }
        STATUS_HANDLE.store(handle as isize, Ordering::Release);
        set_state(handle, SERVICE_START_PENDING, 10_000, 1);
        let (data_dir, port_opt, setup_opt) = SVC_PARAMS
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_else(|| (super::default_data_dir(), None, None));
        let Ok(cfg) = bootstrap_data_dir(&data_dir, port_opt, setup_opt) else {
            set_state(handle, SERVICE_STOPPED, 0, 0);
            return;
        };
        let (python, app_dir) = resolve_runtime_paths(None, None);
        let job = create_kill_on_close_job();
        let Ok(mut child) = spawn_python_server(&python, &app_dir, &data_dir, cfg.setup_port, &job)
        else {
            set_state(handle, SERVICE_STOPPED, 0, 0);
            return;
        };
        set_state(handle, SERVICE_RUNNING, 0, 0);
        while !SHUTDOWN.load(Ordering::Acquire) {
            if let Ok(Some(status)) = child.try_wait() {
                if status.code() == Some(RESTART_EXIT_CODE) && !SHUTDOWN.load(Ordering::Acquire) {
                    if let Ok(next) =
                        spawn_python_server(&python, &app_dir, &data_dir, cfg.setup_port, &job)
                    {
                        child = next;
                        continue;
                    }
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        set_state(handle, SERVICE_STOP_PENDING, 10_000, 2);
        let _ = child.kill();
        let _ = child.wait();
        set_state(handle, SERVICE_STOPPED, 0, 0);
    }

    pub fn run_as_service(
        data_dir: PathBuf,
        port_override: Option<u16>,
        setup_port_override: Option<u16>,
    ) -> Result<(), String> {
        if let Ok(mut slot) = SVC_PARAMS.lock() {
            *slot = Some((data_dir, port_override, setup_port_override));
        }
        let mut name_w = to_wide(WINDOWS_SERVICE_NAME);
        let table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: name_w.as_mut_ptr(),
                lpServiceProc: Some(service_main),
            },
            SERVICE_TABLE_ENTRYW {
                lpServiceName: std::ptr::null_mut(),
                lpServiceProc: None,
            },
        ];
        if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
            return Err(err_msg("StartServiceCtrlDispatcherW", unsafe {
                GetLastError()
            }));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod win_service {
    use std::path::{Path, PathBuf};
    pub fn install(_: &Path, _: u16, _: u16) -> Result<(), String> {
        Err("Windows Service management is only supported on Windows.".into())
    }
    pub fn start() -> Result<(), String> {
        Err("Windows Service management is only supported on Windows.".into())
    }
    pub fn stop() -> Result<(), String> {
        Err("Windows Service management is only supported on Windows.".into())
    }
    pub fn uninstall() -> Result<(), String> {
        Err("Windows Service management is only supported on Windows.".into())
    }
    pub fn run_as_service(_: PathBuf, _: Option<u16>, _: Option<u16>) -> Result<(), String> {
        Err("Windows Service mode is only supported on Windows.".into())
    }
}

fn print_usage() {
    eprintln!(
        "Cadence Recommendation Engine\n\
         Usage:\n\
         \tcadence-recommendation [--data-dir <path>] [--port <8443>] [--setup-port <8444>] [--no-tray] [--autostart]\n\
         \tcadence-recommendation --stop\n\
         \tcadence-recommendation --doctor [--data-dir <path>]\n\
         \tcadence-recommendation service <install|start|stop|uninstall> [--data-dir <path>] [--port <8443>] [--setup-port <8444>]\n\
         \tcadence-recommendation --version | --help"
    );
}

fn run_doctor(data_dir: &Path, python_override: Option<&Path>, app_dir_override: Option<&Path>) -> i32 {
    let cfg = match bootstrap_data_dir(data_dir, None, None) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Cadence Recommendation Engine Doctor: FAILED ({e})");
            return 1;
        }
    };
    let (python, app_dir) = resolve_runtime_paths(python_override, app_dir_override);
    println!("Cadence Recommendation Engine Doctor");
    println!("  Data Dir: {}", data_dir.display());
    println!("  Config:   {}", data_dir.join("config.json").display());
    println!("  Endpoint: https://{}:{}", cfg.host, cfg.port);
    println!("  Setup UI: http://127.0.0.1:{}/", cfg.setup_port);
    println!("  Mask:     0x{:x}", cfg.mask);
    println!("  Cert:     {} (exists={})", cfg.cert, Path::new(&cfg.cert).is_file());
    println!("  Python:   {} (exists={})", python.display(), python.is_file());
    println!(
        "  Server:   {} (exists={})",
        app_dir.join("server.py").display(),
        app_dir.join("server.py").is_file()
    );
    println!("  Status:   OK");
    0
}

fn main() {
    attach_parent_console_if_present();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut data_dir = default_data_dir();
    let mut port_override: Option<u16> = None;
    let mut setup_port_override: Option<u16> = None;
    let mut python_override: Option<PathBuf> = None;
    let mut app_dir_override: Option<PathBuf> = None;
    let mut stop_only = false;
    let mut doctor = false;
    let mut no_tray = false;
    let mut service_run = false;
    let mut service_action: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_usage();
                return;
            }
            "--version" | "-V" => {
                println!("cadence-recommendation {}", env!("CADENCE_BUILD_DISPLAY"));
                return;
            }
            "--stop" => stop_only = true,
            "--doctor" => doctor = true,
            "--no-tray" => no_tray = true,
            "--autostart" => {}
            "--service-run" => service_run = true,
            "--data-dir" if i + 1 < args.len() => {
                i += 1;
                data_dir = PathBuf::from(&args[i]);
            }
            "--port" if i + 1 < args.len() => {
                i += 1;
                port_override = args[i].parse::<u16>().ok();
            }
            "--setup-port" if i + 1 < args.len() => {
                i += 1;
                setup_port_override = args[i].parse::<u16>().ok();
            }
            "--python" if i + 1 < args.len() => {
                i += 1;
                python_override = Some(PathBuf::from(&args[i]));
            }
            "--app-dir" if i + 1 < args.len() => {
                i += 1;
                app_dir_override = Some(PathBuf::from(&args[i]));
            }
            "service" if i + 1 < args.len() => {
                i += 1;
                service_action = Some(args[i].clone());
            }
            other => {
                eprintln!("Unknown argument: {other}");
                print_usage();
                std::process::exit(2);
            }
        }
        i += 1;
    }

    if stop_only {
        #[cfg(windows)]
        {
            let stopped = signal_running_stop();
            if !stopped && is_running_instance_present() {
                eprintln!("Timed out waiting for Cadence Recommendation Engine to stop.");
                std::process::exit(1);
            }
        }
        return;
    }

    if doctor {
        std::process::exit(run_doctor(
            &data_dir,
            python_override.as_deref(),
            app_dir_override.as_deref(),
        ));
    }

    if let Some(action) = service_action.as_deref() {
        let port = port_override.unwrap_or(DEFAULT_REC_PORT);
        let setup_port = setup_port_override.unwrap_or(DEFAULT_SETUP_PORT);
        let res = match action {
            "install" => win_service::install(&data_dir, port, setup_port),
            "start" => win_service::start(),
            "stop" => win_service::stop(),
            "uninstall" => win_service::uninstall(),
            other => Err(format!("Unknown service action: {other}")),
        };
        if let Err(e) = res {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }

    if service_run {
        if let Err(e) = win_service::run_as_service(data_dir, port_override, setup_port_override) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }

    #[cfg(windows)]
    let _instance_guard = match acquire_single_instance_guard() {
        Some(g) => g,
        None => {
            if let Ok(cfg) = bootstrap_data_dir(&data_dir, None, None) {
                open_shell_target(&format!("http://127.0.0.1:{}/", cfg.setup_port));
            }
            return;
        }
    };
    #[cfg(windows)]
    let stop_event = create_stop_event();

    let cfg = match bootstrap_data_dir(&data_dir, port_override, setup_port_override) {
        Ok(c) => c,
        Err(e) => {
            append_log(&data_dir, &format!("Bootstrap failed: {e}"));
            eprintln!("Bootstrap failed: {e}");
            std::process::exit(1);
        }
    };
    let (python, app_dir) =
        resolve_runtime_paths(python_override.as_deref(), app_dir_override.as_deref());
    let job = create_kill_on_close_job();
    SERVER_READY.store(false, Ordering::Release);
    let mut child = match spawn_python_server(&python, &app_dir, &data_dir, cfg.setup_port, &job) {
        Ok(c) => c,
        Err(e) => {
            append_log(&data_dir, &e);
            eprintln!("{e}");
            std::process::exit(1);
        }
    };

    #[cfg(windows)]
    let tray_handle = if !no_tray {
        tray::spawn_tray_thread(tray::TrayState {
            engine_url: format!("https://{}:{}", cfg.host, cfg.port),
            setup_url: format!("http://127.0.0.1:{}/", cfg.setup_port),
            ingest_token: cfg.ingest_token.clone(),
            data_dir: data_dir.clone(),
            log_path: data_dir.join("logs").join("engine.log"),
        })
    } else {
        None
    };

    let mut readiness_ticks: u8 = 0;

    loop {
        if SHUTDOWN.load(Ordering::Acquire) {
            break;
        }
        #[cfg(windows)]
        if is_stop_event_signaled(&stop_event) {
            SHUTDOWN.store(true, Ordering::Release);
            break;
        }
        if RESTART_REQUESTED.swap(false, Ordering::AcqRel) {
            append_log(&data_dir, "Restarting server.py (tray request)");
            SERVER_READY.store(false, Ordering::Release);
            readiness_ticks = 0;
            #[cfg(windows)]
            if let Some((_, hwnd)) = tray_handle {
                tray::notify_status_changed(hwnd);
            }
            let _ = child.kill();
            let _ = child.wait();
            match spawn_python_server(&python, &app_dir, &data_dir, cfg.setup_port, &job) {
                Ok(next) => child = next,
                Err(e) => {
                    append_log(&data_dir, &format!("Restart failed: {e}"));
                    break;
                }
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.code() == Some(RESTART_EXIT_CODE) && !SHUTDOWN.load(Ordering::Acquire) {
                    append_log(&data_dir, "Restarting server.py (Setup UI request)");
                    SERVER_READY.store(false, Ordering::Release);
                    readiness_ticks = 0;
                    #[cfg(windows)]
                    if let Some((_, hwnd)) = tray_handle {
                        tray::notify_status_changed(hwnd);
                    }
                    match spawn_python_server(&python, &app_dir, &data_dir, cfg.setup_port, &job) {
                        Ok(next) => {
                            child = next;
                            continue;
                        }
                        Err(e) => {
                            append_log(&data_dir, &format!("Restart failed: {e}"));
                            break;
                        }
                    }
                }
                append_log(&data_dir, &format!("server.py exited with status {status}"));
                break;
            }
            Ok(None) => {}
            Err(e) => {
                append_log(&data_dir, &format!("try_wait error: {e}"));
                break;
            }
        }
        if !SERVER_READY.load(Ordering::Acquire) {
            readiness_ticks = readiness_ticks.wrapping_add(1);
            if readiness_ticks >= 4 {
                readiness_ticks = 0;
                if probe_server_ready(&cfg.host, cfg.port) {
                    SERVER_READY.store(true, Ordering::Release);
                    #[cfg(windows)]
                    if let Some((_, hwnd)) = tray_handle {
                        tray::notify_status_changed(hwnd);
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    let _ = child.kill();
    let _ = child.wait();

    #[cfg(windows)]
    if let Some((handle, hwnd)) = tray_handle {
        tray::close_tray_window(hwnd);
        let _ = handle.join();
    }
    append_log(&data_dir, "Launcher exited cleanly");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_affinity_mask_reserves_cores_0_and_1() {
        assert_eq!(compute_safe_affinity_mask(2), 0x4);
        assert_eq!(compute_safe_affinity_mask(4), 0b1100);
        assert_eq!(compute_safe_affinity_mask(8), 0b1111_1100);
        assert_eq!(compute_safe_affinity_mask(8) & 0x3, 0);
    }

    #[test]
    fn bootstrap_creates_config_cert_and_ingest_key() {
        let dir = std::env::temp_dir().join(format!("cadence-rec-test-{}", Uuid::new_v4()));
        let cfg = bootstrap_data_dir(&dir, Some(9443), Some(9444)).expect("bootstrap ok");
        assert_eq!(cfg.port, 9443);
        assert_eq!(cfg.setup_port, 9444);
        assert!(dir.join("config.json").is_file());
        assert!(dir.join("certs").join("server.pem").is_file());
        assert!(dir.join("certs").join("server.key").is_file());
        let stored_hash = fs::read_to_string(dir.join("ingest.key")).expect("ingest.key");
        assert_eq!(stored_hash.trim(), sha256_hex(&cfg.ingest_token));

        let path = dir.join("config.json");
        for enabled in [true, false] {
            let mut doc: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            doc["searxng"] = enabled.into();
            doc["future_pack"] = serde_json::json!({"level": 2});
            fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
            bootstrap_data_dir(&dir, None, None).unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["searxng"], enabled);
            assert_eq!(saved["future_pack"], doc["future_pack"]);
        }
        // Second bootstrap preserves existing token and cert
        let cfg2 = bootstrap_data_dir(&dir, None, None).expect("second bootstrap ok");
        assert_eq!(cfg2.ingest_token, cfg.ingest_token);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tray_status_and_tooltip_reflect_startup_readiness() {
        let url = "https://192.168.1.120:8443";
        assert_eq!(
            format_tray_status(url, false),
            "Starting up (loading AI models)..."
        );
        assert_eq!(format_tray_status(url, true), format!("Running — {url}"));
        assert_eq!(
            format_tray_tooltip(url, false),
            "Cadence Recommendation — Starting up..."
        );
        assert_eq!(
            format_tray_tooltip(url, true),
            format!("Cadence Recommendation ({url})")
        );
    }

    #[test]
    fn probe_server_ready_tracks_listener_state() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let port = listener.local_addr().expect("local_addr").port();
        assert!(probe_server_ready("127.0.0.1", port));
        drop(listener);
        assert!(!probe_server_ready("127.0.0.1", port));
    }
}
