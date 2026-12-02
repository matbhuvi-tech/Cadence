//! Consent-first diagnostic support bundle builder, multi-DB lineage auditor,
//! actionable self-diagnosis engine, PII/secret redactor, and pure-Rust ZIP writer.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::core_runtime::doctor::run_engine_doctor;
use crate::core_runtime::dragonfish::DEFAULT_CONTROL_PORT;
use crate::diagnostics::{self, list_crash_logs, read_log_tail_from_dir, DebugLogState};

pub const SUPPORT_EMAIL: &str = "matbhuvitech@gmail.com";
pub const DEFAULT_SUPPORT_WEBHOOK_URL: &str =
    "https://script.google.com/macros/s/AKfycbzdnWVHCUtReC9EPOYDVIvUBbZy-9IoItxPwu5JlEY0-DVz9pTYMQQ5SA3RXss9d2L_wg/exec";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupportScenarioInfo {
    pub id: String,
    pub label: String,
    pub description: String,
}

pub fn support_scenarios() -> Vec<SupportScenarioInfo> {
    vec![
        SupportScenarioInfo {
            id: "engine_not_connecting".into(),
            label: "Cannot connect to Playback Engine".into(),
            description: "Desktop app cannot reach, pair with, or stay connected to your Playback Engine.".into(),
        },
        SupportScenarioInfo {
            id: "upnp_discovery_failed".into(),
            label: "Speakers or audio output devices not showing".into(),
            description: "UPnP renderers or Windows audio output devices are missing from your output list.".into(),
        },
        SupportScenarioInfo {
            id: "enrichment_stuck".into(),
            label: "Album metadata or cover art enrichment is stuck".into(),
            description: "Automatic metadata or cover art matching stopped progressing or stays paused.".into(),
        },
        SupportScenarioInfo {
            id: "enrichment_slow".into(),
            label: "Metadata or cover art matching is running slowly".into(),
            description: "Album matching or artwork fetching is taking unusually long.".into(),
        },
        SupportScenarioInfo {
            id: "app_crashed".into(),
            label: "Cadence closed unexpectedly or crashed".into(),
            description: "Desktop app or Playback Engine closed abruptly or generated a crash report.".into(),
        },
        SupportScenarioInfo {
            id: "mobile_not_connecting".into(),
            label: "Mobile Remote cannot connect to Playback Engine".into(),
            description: "Cadence Remote on your phone or tablet cannot find, trust, or pair with the engine.".into(),
        },
        SupportScenarioInfo {
            id: "smb_mount_failed".into(),
            label: "Cannot add or access a network (SMB / NAS) music folder".into(),
            description: "Adding or connecting to a network shared folder fails or reports permission errors.".into(),
        },
        SupportScenarioInfo {
            id: "lost_library_after_upgrade".into(),
            label: "Missing tracks, albums, or playlists after an update".into(),
            description: "Your music library or playlists disappeared after updating or switching engine mode.".into(),
        },
        SupportScenarioInfo {
            id: "wasapi_exclusive_failed".into(),
            label: "WASAPI Exclusive playback failed".into(),
            description: "Bit-perfect audio device initialization or sample-rate switching fails.".into(),
        },
        SupportScenarioInfo {
            id: "upnp_dropouts".into(),
            label: "Music playback stutters, drops out, or stops early".into(),
            description: "Streaming to a network speaker pauses, skips, or cuts off mid-track.".into(),
        },
        SupportScenarioInfo {
            id: "ram_lock_admission_failed".into(),
            label: "Large hi-res or DSD track failed to load into memory".into(),
            description: "Playback fails with memory lock or track-not-ready errors on large hi-res or DSD files.".into(),
        },
        SupportScenarioInfo {
            id: "scanner_skipped_files".into(),
            label: "Library scan skipped files or shows wrong audio format".into(),
            description: "Some audio files are missing after scanning or DSD/PCM format details look wrong.".into(),
        },
        SupportScenarioInfo {
            id: "tag_commit_stuck".into(),
            label: "Saving metadata edits to audio files is stuck or failing".into(),
            description: "Approved tag changes stay queued or fail to write to your audio files.".into(),
        },
        SupportScenarioInfo {
            id: "gemini_provenance_failed".into(),
            label: "Gemini AI album or soundtrack lookup failed".into(),
            description: "AI metadata resolution or soundtrack lookup returned errors.".into(),
        },
        SupportScenarioInfo {
            id: "missing_artwork".into(),
            label: "Album covers or artist portraits are missing".into(),
            description: "Albums or artists show placeholders even when local or online artwork exists.".into(),
        },
        SupportScenarioInfo {
            id: "cooldown_deadlock".into(),
            label: "Background actions stay paused ('deferred until idle')".into(),
            description: "Folder scans, speaker discovery, or metadata saving remain blocked after playback stops.".into(),
        },
        SupportScenarioInfo {
            id: "catalogue_duplicate_art_or_tags".into(),
            label: "Albums share corrupted duplicate cover art or wrong album titles".into(),
            description: "Multiple unrelated albums show the same cover art or identical album name caused by polluted tags and need folder-path evidence enrichment.".into(),
        },
        SupportScenarioInfo {
            id: "wrong_album_enrichment".into(),
            label: "Album matched to the wrong release, artist, or cover art".into(),
            description: "Inspect raw file tags, folder path evidence, provider scores, and decision traces in cadence.db for mismatched albums.".into(),
        },
        SupportScenarioInfo {
            id: "wrong_genre_classification".into(),
            label: "Album or tracks placed in the wrong genre".into(),
            description: "Compare original scanned file genre tags against enrichment overlays and provider decisions in cadence.db.".into(),
        },
    ]
}

pub fn resolve_scenario_from_input(raw_scenario_or_text: &str) -> SupportScenarioInfo {
    let trimmed = raw_scenario_or_text.trim();
    let scenarios = support_scenarios();

    if let Some(exact) = scenarios
        .iter()
        .find(|s| s.id == trimmed || s.label.eq_ignore_ascii_case(trimmed))
    {
        return exact.clone();
    }

    let lower = trimmed.to_ascii_lowercase();
    let contains_any = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));

    let inferred_id = if contains_any(&[
        "wrong genre",
        "bad genre",
        "genre",
        "misclassified",
    ]) {
        Some("wrong_genre_classification")
    } else if contains_any(&[
        "wrong album",
        "wrong artist",
        "wrong match",
        "enriched wrongly",
        "mismatched album",
    ]) {
        Some("wrong_album_enrichment")
    } else if contains_any(&[
        "duplicate",
        "same album art",
        "same cover",
        "wrong cover",
        "corrupted",
        "folder path",
        "curate bug",
    ]) {
        Some("catalogue_duplicate_art_or_tags")
    } else if contains_any(&["stutter", "dropout", "drop out", "skip", "cut off", "cuts off", "glitch"]) {
        Some("upnp_dropouts")
    } else if contains_any(&["vanish", "disappear", "upgrade", "empty library", "lost library", "missing track", "missing album", "missing playlist"]) {
        Some("lost_library_after_upgrade")
    } else if contains_any(&["smb", "nas", "unc", "network folder", "network share", "cifs", "share"]) {
        Some("smb_mount_failed")
    } else if contains_any(&["wasapi", "exclusive", "bit-perfect", "bit perfect", "dac"]) {
        Some("wasapi_exclusive_failed")
    } else if contains_any(&["virtuallock", "memlock", "ram", "dsd load", "memory lock", "not_ready"]) {
        Some("ram_lock_admission_failed")
    } else if contains_any(&["enrich", "musicbrainz", "metadata stuck"]) {
        Some("enrichment_stuck")
    } else if contains_any(&["artwork", "cover", "portrait", "album art"]) {
        Some("missing_artwork")
    } else if contains_any(&["tag", "commit", "curate write"]) {
        Some("tag_commit_stuck")
    } else if contains_any(&["gemini", "provenance", "ai lookup"]) {
        Some("gemini_provenance_failed")
    } else if contains_any(&["deferred", "cooldown", "until idle"]) {
        Some("cooldown_deadlock")
    } else if contains_any(&["mobile", "phone", "android", "ios", "pin", "qr"]) {
        Some("mobile_not_connecting")
    } else if contains_any(&["upnp", "speaker", "renderer", "discover", "output device"]) {
        Some("upnp_discovery_failed")
    } else if contains_any(&["connect", "unreachable", "port 4040", "engine"]) {
        Some("engine_not_connecting")
    } else if contains_any(&["crash", "panic", "closed unexpectedly"]) {
        Some("app_crashed")
    } else {
        None
    };

    let resolved_id = inferred_id
        .map(str::to_string)
        .unwrap_or_else(|| sanitize_scenario_slug(trimmed));
    let description = scenarios
        .iter()
        .find(|s| s.id == resolved_id)
        .map(|s| s.description.clone())
        .unwrap_or_default();

    SupportScenarioInfo {
        id: resolved_id,
        label: if trimmed.is_empty() {
            "General troubleshooting".to_string()
        } else {
            trimmed.to_string()
        },
        description,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseLineageEntry {
    pub label: String,
    pub path: String,
    pub exists: bool,
    pub db_exists: bool,
    pub db_size_bytes: Option<u64>,
    pub db_modified_utc: Option<String>,
    pub tracks_count: Option<i64>,
    pub releases_count: Option<i64>,
    pub playlists_count: Option<i64>,
    pub watched_folders_count: Option<i64>,
    pub curation_drafts_count: Option<i64>,
    pub engine_id: Option<String>,
    pub library_id: Option<String>,
    pub schema_version: Option<u32>,
    pub has_localhost_pairing: bool,
    pub crash_log_count: usize,
    pub migration_history: Value,
    pub inspect_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfDiagnosisHint {
    pub severity: String, // "error" | "warn" | "info"
    pub code: String,
    pub title: String,
    pub detail: String,
    pub recommended_action: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupportDiagnosticsPreview {
    pub scenario_id: String,
    pub scenario_label: String,
    pub generated_at_utc: String,
    pub support_email: String,
    pub desktop_version: String,
    pub os_info: String,
    pub windows_service_running: bool,
    pub active_engine_url: Option<String>,
    pub active_engine_reachable: bool,
    pub active_engine_probe_error: Option<String>,
    #[serde(default)]
    pub is_remote_engine: bool,
    #[serde(default)]
    pub remote_engine_summary: Option<Value>,
    pub desktop_debug_state: DebugLogState,
    pub hints: Vec<SelfDiagnosisHint>,
    pub database_lineage: Vec<DatabaseLineageEntry>,
    pub doctor_reports: Vec<Value>,
    pub planned_bundle_files: Vec<String>,
    pub email_subject: String,
    pub email_body: String,
    pub mailto_url: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupportBundleRequest {
    pub scenario_id: String,
    pub user_notes: Option<String>,
    pub contact_email: Option<String>,
    pub webhook_url: Option<String>,
    pub redact_paths: Option<bool>,
    pub consent_granted: bool,
    pub active_engine_url: Option<String>,
    pub active_engine_reachable: Option<bool>,
    pub active_engine_probe_error: Option<String>,
    pub engine_snapshot: Option<Value>,
    #[serde(default)]
    pub enrichment_forensics: Option<Value>,
    pub frontend_context: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupportWebhookConfig {
    pub webhook_url: Option<String>,
    pub source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupportSubmissionResult {
    pub submitted: bool,
    pub ticket_id: String,
    pub message: String,
    pub drive_file_url: Option<String>,
    pub bundle: GeneratedSupportBundle,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedSupportBundle {
    pub zip_path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub files_included: Vec<String>,
    pub email_to: String,
    pub email_subject: String,
    pub email_body: String,
    pub mailto_url: String,
    pub preview: SupportDiagnosticsPreview,
}

fn sanitize_scenario_slug(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    if cleaned.is_empty() {
        "general_issue".to_string()
    } else {
        cleaned
    }
}

pub fn redact_sensitive_text(input: &str, redact_paths: bool) -> String {
    let mut out = input.to_string();

    for key in [
        "token",
        "pairingToken",
        "pairing_token",
        "password",
        "apiKey",
        "api_key",
        "geminiApiKey",
    ] {
        out = redact_json_string_field(&out, key);
    }

    for header in ["x-cadence-token:", "Authorization:", "PASSWD="] {
        out = redact_line_after_prefix(&out, header);
    }

    out = redact_prefixed_token(&out, "AIza", 35);
    out = redact_pem_private_keys(&out);

    if redact_paths {
        if let Ok(user) = std::env::var("USERNAME").or_else(|_| std::env::var("USER")) {
            let trimmed = user.trim();
            if trimmed.len() >= 2 {
                out = out.replace(&format!("\\Users\\{trimmed}\\"), "\\Users\\<USER>\\");
                out = out.replace(&format!("/Users/{trimmed}/"), "/Users/<USER>/");
                out = out.replace(&format!("/home/{trimmed}/"), "/home/<USER>/");
                out = out.replace(&format!("\\Users\\{trimmed}"), "\\Users\\<USER>");
            }
        }
    }

    out
}

fn redact_json_string_field(text: &str, field: &str) -> String {
    let pattern = format!("\"{field}\"");
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.find(&pattern) {
        let after_key = &rest[idx + pattern.len()..];
        let Some(colon_pos) = after_key.find(':') else {
            result.push_str(&rest[..idx + pattern.len()]);
            rest = after_key;
            continue;
        };
        let between = &after_key[..colon_pos + 1];
        if !between[..colon_pos].trim().is_empty() {
            result.push_str(&rest[..idx + pattern.len()]);
            rest = after_key;
            continue;
        }
        let after_colon = &after_key[colon_pos + 1..];
        let ws_len = after_colon.len() - after_colon.trim_start().len();
        let val_start = &after_colon[ws_len..];
        if let Some(stripped) = val_start.strip_prefix('"') {
            if let Some(end_quote) = find_unescaped_quote(stripped) {
                result.push_str(&rest[..idx + pattern.len()]);
                result.push_str(between);
                result.push_str(&after_colon[..ws_len]);
                result.push_str("\"[REDACTED]\"");
                rest = &stripped[end_quote + 1..];
                continue;
            }
        }
        result.push_str(&rest[..idx + pattern.len()]);
        rest = after_key;
    }
    result.push_str(rest);
    result
}

fn find_unescaped_quote(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn redact_line_after_prefix(text: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (idx, line) in text.split_inclusive('\n').enumerate() {
        let _ = idx;
        if let Some(pos) = line.find(prefix) {
            out.push_str(&line[..pos + prefix.len()]);
            out.push_str(" [REDACTED]");
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

fn redact_prefixed_token(text: &str, prefix: &str, min_tail: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(prefix) {
        out.push_str(&rest[..pos]);
        let cand = &rest[pos..];
        let token_len = cand
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
            .count();
        if token_len >= prefix.len() + min_tail.saturating_sub(5) {
            out.push_str("[REDACTED_KEY]");
            rest = &cand[token_len..];
        } else {
            out.push_str(prefix);
            rest = &cand[prefix.len()..];
        }
    }
    out.push_str(rest);
    out
}

fn redact_pem_private_keys(text: &str) -> String {
    const BEGIN: &str = "-----BEGIN ";
    const END_MARKER: &str = "PRIVATE KEY-----";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(BEGIN) {
        let after = &rest[start..];
        let Some(first_line_end) = after.find('\n') else {
            break;
        };
        if !after[..first_line_end].contains(END_MARKER) {
            out.push_str(&rest[..start + BEGIN.len()]);
            rest = &rest[start + BEGIN.len()..];
            continue;
        }
        out.push_str(&rest[..start]);
        if let Some(end_pos) = after.find("-----END ") {
            if let Some(tail_nl) = after[end_pos..].find('\n') {
                out.push_str("[REDACTED_PRIVATE_KEY]\n");
                rest = &after[end_pos + tail_nl + 1..];
                continue;
            }
        }
        out.push_str("[REDACTED_PRIVATE_KEY]");
        rest = "";
        break;
    }
    out.push_str(rest);
    out
}

pub fn candidate_database_directories() -> Vec<(String, PathBuf)> {
    let mut raw_dirs: Vec<(String, PathBuf)> = Vec::new();

    if let Ok(explicit) = std::env::var("CADENCE_DATA_DIR") {
        let t = explicit.trim();
        if !t.is_empty() {
            raw_dirs.push(("Env CADENCE_DATA_DIR".into(), PathBuf::from(t)));
        }
    }

    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let t = local.trim();
            if !t.is_empty() {
                raw_dirs.push((
                    "Windows Engine (User Tray)".into(),
                    PathBuf::from(t).join("CadenceEngine"),
                ));
            }
        }
        #[cfg(any(feature = "desktop", feature = "engine-audio"))]
        if let Some(svc_dir) = crate::core_runtime::windows_engine::installed_windows_service_data_dir()
        {
            raw_dirs.push(("Windows Engine (Configured Service)".into(), svc_dir));
        }
        let prog_data = std::env::var("ProgramData")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| r"C:\ProgramData".to_string());
        raw_dirs.push((
            "Windows Engine (Default Service)".into(),
            PathBuf::from(prog_data).join("CadenceEngine"),
        ));
        if let Ok(app_data) = std::env::var("APPDATA") {
            let base = PathBuf::from(app_data.trim());
            raw_dirs.push(("Desktop AppData (com.cadence.core)".into(), base.join("com.cadence.core")));
            raw_dirs.push(("Desktop Legacy (com.cadence.app)".into(), base.join("com.cadence.app")));
            raw_dirs.push(("Desktop Legacy (Cadence)".into(), base.join("Cadence")));
            raw_dirs.push(("Desktop Legacy (AppData Root)".into(), base));
        }
    }

    #[cfg(not(windows))]
    {
        raw_dirs.push(("Linux Core (/var/lib/cadence)".into(), PathBuf::from("/var/lib/cadence")));
        if let Ok(home) = std::env::var("HOME") {
            let h = PathBuf::from(home);
            raw_dirs.push(("User Local Data".into(), h.join(".local/share/com.cadence.core")));
            raw_dirs.push(("User Engine Data".into(), h.join(".local/share/CadenceEngine")));
        }
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut deduped: Vec<(String, PathBuf)> = Vec::new();
    for (label, dir) in raw_dirs {
        let key = dir.to_string_lossy().to_ascii_lowercase();
        if seen.insert(key) {
            deduped.push((label, dir));
        }
    }
    deduped
}

pub fn inspect_single_database_dir(label: &str, dir: &Path) -> DatabaseLineageEntry {
    let exists = dir.is_dir();
    let db_path = dir.join("cadence.db");
    let db_exists = exists && db_path.is_file();

    let (db_size_bytes, db_modified_utc) = if db_exists {
        match fs::metadata(&db_path) {
            Ok(meta) => {
                let mtime = meta.modified().ok().map(|st| {
                    let dt: DateTime<Utc> = st.into();
                    dt.to_rfc3339()
                });
                (Some(meta.len()), mtime)
            }
            Err(_) => (None, None),
        }
    } else {
        (None, None)
    };

    let (mut tracks_count, mut releases_count, mut playlists_count, mut watched_folders_count, mut curation_drafts_count) =
        (None, None, None, None, None);
    let mut inspect_error = None;

    if db_exists {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        match Connection::open_with_flags(&db_path, flags) {
            Ok(conn) => {
                let count_table = |tbl: &str| -> Option<i64> {
                    conn.query_row(&format!("SELECT COUNT(*) FROM {tbl}"), [], |r| r.get(0))
                        .ok()
                };
                tracks_count = count_table("tracks");
                releases_count = count_table("releases");
                playlists_count = count_table("playlists");
                watched_folders_count = count_table("watched_folders");
                curation_drafts_count = count_table("curation_drafts");
            }
            Err(e) => {
                inspect_error = Some(e.to_string());
            }
        }
    }

    let id_path = dir.join("node-identity.json");
    let mut engine_id = None;
    let mut library_id = None;
    let mut schema_version = None;
    if id_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&id_path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                engine_id = v.get("engineId").and_then(Value::as_str).map(str::to_string);
                library_id = v.get("libraryId").and_then(Value::as_str).map(str::to_string);
                schema_version = v
                    .get("schemaVersion")
                    .and_then(Value::as_u64)
                    .map(|n| n as u32);
            }
        }
    }

    let migration_history = fs::read_to_string(dir.join("migration-history.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null);

    let crash_log_count = list_crash_logs(&dir.join("logs")).len();

    DatabaseLineageEntry {
        label: label.to_string(),
        path: dir.to_string_lossy().to_string(),
        exists,
        db_exists,
        db_size_bytes,
        db_modified_utc,
        tracks_count,
        releases_count,
        playlists_count,
        watched_folders_count,
        curation_drafts_count,
        engine_id,
        library_id,
        schema_version,
        has_localhost_pairing: dir.join("localhost-pairing.json").is_file(),
        crash_log_count,
        migration_history,
        inspect_error,
    }
}

pub fn inspect_database_lineage_for_dirs(dirs: &[(String, PathBuf)]) -> Vec<DatabaseLineageEntry> {
    let mut out = Vec::new();
    for (label, dir) in dirs {
        out.push(inspect_single_database_dir(label, dir));
        for sub in ["backups", "rollback"] {
            let sub_dir = dir.join(sub);
            if let Ok(entries) = fs::read_dir(&sub_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() && p.join("cadence.db").is_file() {
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| sub.to_string());
                        out.push(inspect_single_database_dir(
                            &format!("{label} ({sub}/{name})"),
                            &p,
                        ));
                    }
                }
            }
        }
    }
    out
}

pub fn is_remote_engine_url(url: Option<&str>) -> bool {
    let Some(raw) = url.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let without_scheme = raw
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(raw);
    let authority = without_scheme.split('/').next().unwrap_or("");
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let lower = host.trim().to_ascii_lowercase();
    !lower.is_empty() && !matches!(lower.as_str(), "localhost" | "127.0.0.1" | "::1")
}

fn remote_crash_log_count(engine_snapshot: Option<&Value>) -> usize {
    engine_snapshot
        .and_then(|s| s.get("crashLogs"))
        .and_then(Value::as_array)
        .map(|arr| arr.len())
        .unwrap_or(0)
}

fn build_remote_engine_summary(
    active_engine_url: Option<&str>,
    engine_snapshot: Option<&Value>,
) -> Option<Value> {
    let snap = engine_snapshot?;
    let runtime = snap.get("runtime");
    let database = snap.get("database");
    let debug_state = snap.get("debugState");
    let build = snap.get("build");
    let os = runtime.and_then(|r| r.get("os")).and_then(Value::as_str);
    let arch = runtime.and_then(|r| r.get("arch")).and_then(Value::as_str);
    let is_container = runtime
        .and_then(|r| r.get("isContainer"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let version = build
        .and_then(|b| b.get("display").or_else(|| b.get("version")))
        .and_then(Value::as_str);
    Some(json!({
        "url": active_engine_url,
        "os": os,
        "arch": arch,
        "isContainer": is_container,
        "version": version,
        "uptimeSecs": runtime.and_then(|r| r.get("uptimeSecs")).and_then(Value::as_u64),
        "idle": snap.get("idle").and_then(Value::as_bool),
        "activity": snap.get("activity").and_then(Value::as_str),
        "tracksCount": database.and_then(|d| d.get("tracksCount")).and_then(Value::as_i64),
        "releasesCount": database.and_then(|d| d.get("releasesCount")).and_then(Value::as_i64),
        "playlistsCount": database.and_then(|d| d.get("playlistsCount")).and_then(Value::as_i64),
        "debugMode": debug_state.and_then(|d| d.get("mode")).and_then(Value::as_str),
        "crashLogCount": remote_crash_log_count(Some(snap)),
    }))
}

fn build_remote_lineage_entry(engine_snapshot: &Value) -> Option<DatabaseLineageEntry> {
    let db = engine_snapshot.get("database")?;
    if !db.is_object() {
        return None;
    }
    let os = engine_snapshot
        .get("runtime")
        .and_then(|r| r.get("os"))
        .and_then(Value::as_str)
        .unwrap_or("remote");
    let is_container = engine_snapshot
        .get("runtime")
        .and_then(|r| r.get("isContainer"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let label = if is_container {
        format!("Remote Engine ({os} container)")
    } else {
        format!("Remote Engine ({os})")
    };
    Some(DatabaseLineageEntry {
        label,
        path: db
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("/var/lib/cadence/cadence.db")
            .to_string(),
        exists: true,
        db_exists: true,
        db_size_bytes: db.get("dbSizeBytes").and_then(Value::as_u64),
        db_modified_utc: db
            .get("dbModifiedUtc")
            .and_then(Value::as_str)
            .map(str::to_string),
        tracks_count: db.get("tracksCount").and_then(Value::as_i64),
        releases_count: db.get("releasesCount").and_then(Value::as_i64),
        playlists_count: db.get("playlistsCount").and_then(Value::as_i64),
        watched_folders_count: db.get("watchedFoldersCount").and_then(Value::as_i64),
        curation_drafts_count: db.get("curationDraftsCount").and_then(Value::as_i64),
        engine_id: engine_snapshot
            .get("runtime")
            .and_then(|r| r.get("engineId"))
            .and_then(Value::as_str)
            .map(str::to_string),
        library_id: engine_snapshot
            .get("runtime")
            .and_then(|r| r.get("libraryId"))
            .and_then(Value::as_str)
            .map(str::to_string),
        schema_version: db
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .map(|v| v as u32),
        has_localhost_pairing: false,
        crash_log_count: remote_crash_log_count(Some(engine_snapshot)),
        migration_history: db.get("migrationHistory").cloned().unwrap_or(Value::Null),
        inspect_error: None,
    })
}

pub fn compute_self_diagnosis_hints(
    scenario_id: &str,
    lineage: &[DatabaseLineageEntry],
    doctor_reports: &[Value],
    windows_service_running: bool,
    active_engine_reachable: bool,
    active_engine_probe_error: Option<&str>,
    engine_snapshot: Option<&Value>,
    desktop_debug_state: &DebugLogState,
) -> Vec<SelfDiagnosisHint> {
    compute_self_diagnosis_hints_with_options(
        scenario_id,
        lineage,
        doctor_reports,
        windows_service_running,
        active_engine_reachable,
        active_engine_probe_error,
        engine_snapshot,
        None,
        false,
        desktop_debug_state,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn compute_self_diagnosis_hints_with_options(
    scenario_id: &str,
    lineage: &[DatabaseLineageEntry],
    doctor_reports: &[Value],
    windows_service_running: bool,
    active_engine_reachable: bool,
    active_engine_probe_error: Option<&str>,
    engine_snapshot: Option<&Value>,
    enrichment_forensics: Option<&Value>,
    is_remote_engine: bool,
    desktop_debug_state: &DebugLogState,
) -> Vec<SelfDiagnosisHint> {
    let mut hints = Vec::new();

    // 1. Crash log detection (desktop, local engine dirs, or remote engine crashLogs)
    let remote_crashes = remote_crash_log_count(engine_snapshot);
    let lineage_crashes: usize = lineage.iter().map(|e| e.crash_log_count).sum();
    let total_crashes: usize = desktop_debug_state.crash_log_count + lineage_crashes.max(remote_crashes);
    if total_crashes > 0 {
        hints.push(SelfDiagnosisHint {
            severity: "error".into(),
            code: "CRASH_LOG_DETECTED".into(),
            title: format!("Detected {total_crashes} crash/panic report(s) from an earlier session"),
            detail: "A crash breadcrumb file was captured on disk and will be included in the support bundle.".into(),
            recommended_action: "Attach the generated support bundle when reporting the crash so we can inspect the panic stack and ring buffer tail.".into(),
        });
    }

    // 1b. Corrupt / unreadable database inspection errors (works for both Engine and Desktop DBs)
    for entry in lineage {
        if let Some(ref err) = entry.inspect_error {
            hints.push(SelfDiagnosisHint {
                severity: "warn".into(),
                code: "DATABASE_INSPECT_ERROR".into(),
                title: format!("Database could not be inspected cleanly in {}", entry.label),
                detail: format!("{}: {err}", entry.path),
                recommended_action: "Check file permissions or restore a backup if this database fails to open.".into(),
            });
        }
    }

    // 2. Split or unmigrated library detection (local engine topologies only; remote engines own their own DB)
    if !is_remote_engine {
        let primary_engine = lineage.iter().find(|e| {
            e.db_exists
                && !e.label.contains("(backups/")
                && !e.label.contains("(rollback/")
                && ((windows_service_running && e.label.contains("Service"))
                    || (!windows_service_running && e.label.contains("User Tray"))
                    || e.label.contains("Linux Core")
                    || e.label.contains("CADENCE_DATA_DIR"))
        });
        let richest_other = lineage
            .iter()
            .filter(|e| e.tracks_count.unwrap_or(0) > 0)
            .filter(|e| primary_engine.map_or(true, |p| p.path != e.path))
            .max_by_key(|e| e.tracks_count.unwrap_or(0));

        if let Some(other) = richest_other {
            let other_tracks = other.tracks_count.unwrap_or(0);
            let primary_tracks = primary_engine.and_then(|p| p.tracks_count).unwrap_or(0);
            if primary_tracks == 0 || other_tracks > primary_tracks.saturating_mul(2) {
                let active_desc = primary_engine
                    .map(|p| format!("{} ({} tracks)", p.path, primary_tracks))
                    .unwrap_or_else(|| "no active engine database".to_string());
                hints.push(SelfDiagnosisHint {
                    severity: "warn".into(),
                    code: "SPLIT_OR_UNMIGRATED_LIBRARY_DETECTED".into(),
                    title: format!(
                        "Found a library with {other_tracks} tracks in {}",
                        other.label
                    ),
                    detail: format!(
                        "Database at '{}' has {other_tracks} tracks, while the current engine database is {active_desc}. Switching between User Tray mode and Windows Service mode changes the data directory.",
                        other.path
                    ),
                    recommended_action: "Verify whether Cadence is running in User Tray vs. Windows Service mode, or restore/migrate from the database containing your tracks.".into(),
                });
            }
        }
    }

    // 3. Engine connection probe & Windows Service checks
    if !active_engine_reachable {
        let has_any_pairing = lineage.iter().any(|e| e.has_localhost_pairing);
        let err_desc = active_engine_probe_error.unwrap_or("unreachable");
        hints.push(SelfDiagnosisHint {
            severity: "error".into(),
            code: "ENGINE_NOT_REACHABLE".into(),
            title: "Playback Engine is currently unreachable from Desktop UI".into(),
            detail: format!(
                "Probe status: {err_desc}. Windows Service running: {windows_service_running}. Pairing metadata found: {has_any_pairing}."
            ),
            recommended_action: if !has_any_pairing && !windows_service_running {
                "Start the Cadence Playback Engine (system tray or Windows Service) or verify port 4040 is not blocked by another process.".into()
            } else {
                "Check Playback Engine status in Settings → Playback Engine, and verify firewall/port 4040 or re-pair if the TLS certificate changed.".into()
            },
        });
    }

    // 4. Doctor check failures / warnings
    for rep in doctor_reports {
        let dir = rep
            .get("dataDir")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        if let Some(checks) = rep.get("checks").and_then(Value::as_array) {
            for check in checks {
                let status = check.get("status").and_then(Value::as_str).unwrap_or("");
                let name = check.get("name").and_then(Value::as_str).unwrap_or("");
                let detail = check.get("detail").and_then(Value::as_str).unwrap_or("");
                if status == "FAIL" {
                    hints.push(SelfDiagnosisHint {
                        severity: "error".into(),
                        code: "DOCTOR_CHECK_FAILED".into(),
                        title: format!("Engine Doctor FAIL: {name}"),
                        detail: format!("{dir}: {detail}"),
                        recommended_action: "Review the failed check detail (such as SQLite integrity or identity files) and consider restoring a pre-upgrade backup.".into(),
                    });
                } else if status == "WARN" && name == "memory_lock_limits" {
                    hints.push(SelfDiagnosisHint {
                        severity: "warn".into(),
                        code: "LOW_MEMORY_LOCK_BUDGET".into(),
                        title: "Locked memory budget is constrained".into(),
                        detail: format!("{dir}: {detail}"),
                        recommended_action: "Increase container memory limit / RLIMIT_MEMLOCK or grant CAP_IPC_LOCK on Linux.".into(),
                    });
                }
            }
        }
    }

    // 5. Enrichment & Cooldown / Gate diagnostics from live engine snapshot
    if let Some(snap) = engine_snapshot {
        let idle = snap.get("idle").and_then(Value::as_bool).unwrap_or(true);
        let activity = snap
            .get("activity")
            .and_then(Value::as_str)
            .unwrap_or("idle");
        if !idle
            && matches!(
                scenario_id,
                "enrichment_stuck"
                    | "enrichment_slow"
                    | "cooldown_deadlock"
                    | "upnp_discovery_failed"
                    | "tag_commit_stuck"
            )
        {
            hints.push(SelfDiagnosisHint {
                severity: "info".into(),
                code: "AUDIO_HYGIENE_GUARD_ACTIVE".into(),
                title: format!("Your music takes priority (playback protection active · {activity})"),
                detail: "Cadence intentionally pauses background enrichment, folder scans, speaker discovery, and tag writes during playback and for 30 seconds afterward to protect audio quality.".into(),
                recommended_action: "Stop playback and wait 30 seconds for background processing to resume automatically.".into(),
            });
        }

        if let Some(enr) = snap.get("enrichment") {
            let rt_state = enr
                .get("runtimeState")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            if matches!(rt_state, "disabled" | "user_paused") {
                hints.push(SelfDiagnosisHint {
                    severity: "warn".into(),
                    code: "ENRICHMENT_GATE_BLOCKED".into(),
                    title: format!("Enrichment is currently {rt_state}"),
                    detail: "Auto-enrichment will not process pending albums while disabled or user-paused.".into(),
                    recommended_action: "Resume or enable metadata enrichment in Curate / Enrichment status.".into(),
                });
            }
            if let Some(gates) = enr.get("providerGates").and_then(Value::as_array) {
                for gate in gates {
                    let circuit = gate.get("circuit").and_then(Value::as_str).unwrap_or("closed");
                    if circuit != "closed" {
                        let prov = gate.get("provider").and_then(Value::as_str).unwrap_or("provider");
                        let retry = gate.get("retryAfterSecs").and_then(Value::as_u64);
                        hints.push(SelfDiagnosisHint {
                            severity: "warn".into(),
                            code: "ENRICHMENT_PROVIDER_BREAKER_OPEN".into(),
                            title: format!("Provider circuit breaker '{circuit}' for {prov}"),
                            detail: format!(
                                "External metadata lookups to {prov} are temporarily deferred (retry_after_secs={retry:?}) due to rate limits or transient errors."
                            ),
                            recommended_action: "Wait for the backoff window to clear; check internet/DNS connectivity if errors persist.".into(),
                        });
                    }
                }
            }
        }

        if let Some(audit_summary) = snap.get("enrichmentAudit").and_then(|a| a.get("summary")) {
            let dup_clusters = audit_summary
                .get("duplicateCoverClusterCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let flagged_count = audit_summary
                .get("flaggedReleaseCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if dup_clusters > 0 || flagged_count > 0 {
                hints.push(SelfDiagnosisHint {
                    severity: "warn".into(),
                    code: "DUPLICATE_COVER_ART_CLUSTERS_DETECTED".into(),
                    title: format!(
                        "Detected {dup_clusters} duplicate cover art cluster(s) affecting {flagged_count} album(s)"
                    ),
                    detail: "Multiple unrelated album folders share identical embedded cover art hashes or polluted album names. Folder-path & filename evidence enrichment can re-match these albums without trusting corrupted tags.".into(),
                    recommended_action: "Run Re-enrich (duplicate clusters / folder evidence route) and include enrichment-audit.json when contacting support.".into(),
                });
            }
        }

        // 6. SMB checks
        if scenario_id == "smb_mount_failed" {
            if let Some(smb_support) = snap.get("smb").and_then(|s| s.get("support")) {
                let supported = smb_support
                    .get("supported")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !supported {
                    let reason = smb_support
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("Runtime SMB mount not supported on this host OS.");
                    hints.push(SelfDiagnosisHint {
                        severity: "info".into(),
                        code: "SMB_PLATFORM_GUIDANCE".into(),
                        title: if windows_service_running {
                            "Windows Service (Session 0) SMB drive visibility"
                        } else {
                            "Runtime SMB mount status"
                        }
                        .into(),
                        detail: if windows_service_running {
                            format!("{reason} Note: Windows Services run in Session 0 under LocalSystem and cannot see user-mapped drive letters (like Z:\\); use UNC paths (\\\\server\\share) or User Tray mode.")
                        } else {
                            reason.to_string()
                        },
                        recommended_action: if windows_service_running {
                            "Add UNC paths (\\\\NAS\\Music) with service share permissions, or switch to User Tray mode for mapped Windows drives.".into()
                        } else {
                            "On Windows, mount the share in Explorer or use a UNC path (\\\\server\\share). On Linux Core, ensure root + CAP_SYS_ADMIN + CAP_DAC_READ_SEARCH + cifs-utils.".into()
                        },
                    });
                }
            }
        }

        // 6a. Scenario-specific engine telemetry hints for remaining troubleshooting cases
        if scenario_id == "enrichment_slow" {
            if let Some(enr) = snap.get("enrichment") {
                let pending = enr
                    .pointer("/albumStatusCounts/pending")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let needs_review = enr
                    .pointer("/albumStatusCounts/needs_review")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let curate_prep = enr
                    .get("curatePrepInFlight")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if pending > 0 || curate_prep {
                    hints.push(SelfDiagnosisHint {
                        severity: "info".into(),
                        code: "ENRICHMENT_BACKLOG_OR_THROTTLED".into(),
                        title: format!(
                            "Enrichment backlog ({pending} pending, {needs_review} needs review)"
                        ),
                        detail: format!(
                            "Metadata enrichment has {pending} pending release(s) and {needs_review} release(s) needing review (curatePrepInFlight={curate_prep}). External provider rate limits and playback cooldowns throttle throughput to preserve audio stability."
                        ),
                        recommended_action: "Leave Cadence idle (stopped for >30s) so enrichment workers can drain the backlog, or open Curate to review flagged albums.".into(),
                    });
                }
            }
        }

        if scenario_id == "scanner_skipped_files" {
            let scan_errors_arr = snap
                .pointer("/libraryScan/errors")
                .and_then(Value::as_array);
            let scan_error_count = snap
                .pointer("/libraryScan/errorCount")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| scan_errors_arr.map(|a| a.len() as u64).unwrap_or(0));
            let db_skipped_arr = snap
                .pointer("/scanner/recentSkippedFiles")
                .and_then(Value::as_array);
            let db_skipped_count = snap
                .pointer("/scanner/skippedFilesCount")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| db_skipped_arr.map(|a| a.len() as u64).unwrap_or(0));

            if scan_error_count > 0 || db_skipped_count > 0 {
                let sample = db_skipped_arr
                    .and_then(|arr| arr.first())
                    .map(|item| {
                        let name = item
                            .get("fileName")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        let cat = item
                            .get("category")
                            .and_then(Value::as_str)
                            .unwrap_or("skipped");
                        let err = item
                            .get("diagnosticError")
                            .and_then(Value::as_str)
                            .unwrap_or("no detail");
                        format!("{name} [{cat}]: {err}")
                    })
                    .or_else(|| {
                        scan_errors_arr.and_then(|arr| arr.first()).map(|item| {
                            let path = item
                                .get("path")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown");
                            let msg = item
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("scan error");
                            format!("{path}: {msg}")
                        })
                    })
                    .unwrap_or_else(|| "See engine snapshot for details".to_string());

                hints.push(SelfDiagnosisHint {
                    severity: "warn".into(),
                    code: "SCANNER_SKIPPED_OR_CORRUPT_FILES".into(),
                    title: format!(
                        "Scanner reported {scan_error_count} scan error(s) and {db_skipped_count} skipped file(s)"
                    ),
                    detail: format!(
                        "One or more audio files could not be parsed cleanly or were flagged during library scanning. Sample: {sample}"
                    ),
                    recommended_action: "Verify file permissions and container headers for the affected files, then rescan your music folder.".into(),
                });
            }
        }

        if scenario_id == "missing_artwork" {
            if let Some(enr) = snap.get("enrichment") {
                let artwork_queue = enr
                    .get("artworkQueueCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let artwork_errors = enr
                    .get("recentArtworkErrors")
                    .and_then(Value::as_array)
                    .map(|a| a.as_slice())
                    .unwrap_or(&[]);
                if !artwork_errors.is_empty() {
                    let first = &artwork_errors[0];
                    let kind = first
                        .get("entityKind")
                        .and_then(Value::as_str)
                        .unwrap_or("entity");
                    let id = first
                        .get("entityId")
                        .and_then(Value::as_str)
                        .unwrap_or("?");
                    let err = first
                        .get("lastError")
                        .and_then(Value::as_str)
                        .unwrap_or("artwork fetch failed");
                    hints.push(SelfDiagnosisHint {
                        severity: "warn".into(),
                        code: "ARTWORK_FETCH_ERRORS_DETECTED".into(),
                        title: format!(
                            "{} recent artwork download failure(s) recorded",
                            artwork_errors.len()
                        ),
                        detail: format!(
                            "Artwork fetching failed for {kind} '{id}': {err} (queued={artwork_queue})."
                        ),
                        recommended_action: "Check outbound internet/DNS access to Cover Art Archive/iTunes/Discogs or supply local folder.jpg artwork.".into(),
                    });
                } else if artwork_queue > 0 {
                    hints.push(SelfDiagnosisHint {
                        severity: "info".into(),
                        code: "ARTWORK_QUEUE_BACKLOG".into(),
                        title: format!("{artwork_queue} artwork item(s) waiting in download queue"),
                        detail: "Cover art downloads are queued and processed while playback is idle to avoid network and disk contention.".into(),
                        recommended_action: "Pause or stop playback for >30 seconds so the artwork worker can finish draining the queue.".into(),
                    });
                }
            }
        }

        if scenario_id == "tag_commit_stuck" {
            if let Some(curate) = snap.get("curate") {
                let read_only = curate
                    .get("musicReadOnly")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if read_only {
                    hints.push(SelfDiagnosisHint {
                        severity: "error".into(),
                        code: "MUSIC_MOUNT_READ_ONLY".into(),
                        title: "Music library mount is read-only".into(),
                        detail: "The engine detected that the configured music folder/share does not allow file writes, preventing tag commits from modifying audio files.".into(),
                        recommended_action: "Remount the NAS/SMB/TrueNAS music dataset with read-write permissions (or grant write access to the Cadence engine user).".into(),
                    });
                }

                let failed_jobs = curate
                    .get("failedJobs")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let commit_failed = curate
                    .get("commitQueueFailed")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if failed_jobs > 0 || commit_failed > 0 {
                    let sample_err = curate
                        .get("recentFailedJobs")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                        .and_then(|j| j.get("errorMessage"))
                        .and_then(Value::as_str)
                        .unwrap_or("tag commit failed");
                    hints.push(SelfDiagnosisHint {
                        severity: "error".into(),
                        code: "TAG_COMMIT_FAILURES_DETECTED".into(),
                        title: format!(
                            "Tag commit failures detected ({failed_jobs} failed job(s), {commit_failed} failed queue item(s))"
                        ),
                        detail: format!("Recent commit error: {sample_err}"),
                        recommended_action: "Ensure audio files are not locked by another application and the engine has write permissions, then retry from Curate.".into(),
                    });
                }

                let pending_jobs = curate
                    .get("pendingJobs")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let commit_pending = curate
                    .get("commitQueuePending")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if pending_jobs > 0 || commit_pending > 0 {
                    hints.push(SelfDiagnosisHint {
                        severity: "info".into(),
                        code: "TAG_COMMITS_QUEUED".into(),
                        title: format!(
                            "Tag writes queued ({pending_jobs} pending job(s), {commit_pending} queued item(s))"
                        ),
                        detail: "Pending tag commits are deferred while audio playback or the 30-second cooldown is active.".into(),
                        recommended_action: "Stop playback for >30 seconds to allow queued tag writes to complete safely.".into(),
                    });
                }
            }
        }

        if scenario_id == "mobile_not_connecting" {
            if let Some(net) = snap.get("network") {
                if net.get("hasPairingToken").and_then(Value::as_bool) == Some(false) {
                    hints.push(SelfDiagnosisHint {
                        severity: "error".into(),
                        code: "MOBILE_PAIRING_TOKEN_MISSING".into(),
                        title: "Mobile Remote pairing token is not configured on engine".into(),
                        detail: "The Playback Engine has no pairing token initialized, so Mobile Remote pairing/authentication requests cannot be authorized.".into(),
                        recommended_action: "Open Mobile Remote pairing in Settings to generate a fresh pairing token / QR code.".into(),
                    });
                }
                if let Some(san_ips) = net.get("tlsSanIps").and_then(Value::as_array) {
                    let ips: Vec<&str> = san_ips.iter().filter_map(Value::as_str).collect();
                    let has_non_loopback = ips.iter().any(|ip| {
                        !ip.starts_with("127.")
                            && *ip != "::1"
                            && !ip.eq_ignore_ascii_case("localhost")
                    });
                    if !has_non_loopback {
                        hints.push(SelfDiagnosisHint {
                            severity: "warn".into(),
                            code: "MOBILE_TLS_CERT_LOCALHOST_ONLY".into(),
                            title: "Engine TLS certificate only lists loopback addresses".into(),
                            detail: format!(
                                "Current engine TLS SAN IPs ({}) do not include a LAN IP, which causes Mobile Remote HTTPS connections from a phone to fail certificate validation.",
                                if ips.is_empty() { "none".to_string() } else { ips.join(", ") }
                            ),
                            recommended_action: "Restart or regenerate the engine TLS certificate while connected to your LAN so the host LAN IP is included in SANs.".into(),
                        });
                    } else {
                        hints.push(SelfDiagnosisHint {
                            severity: "info".into(),
                            code: "MOBILE_REMOTE_NETWORK_CHECK".into(),
                            title: format!("Engine TLS certificate advertises {} SAN address(es)", ips.len()),
                            detail: format!(
                                "Engine TLS SAN IPs: {}. Confirm your phone is on the same subnet/VLAN and can reach port 4040.",
                                ips.join(", ")
                            ),
                            recommended_action: "Verify Wi-Fi client isolation is off and firewall rules allow TCP 4040 (HTTPS/WSS) from your phone.".into(),
                        });
                    }
                }
            }
        }

        if scenario_id == "upnp_dropouts" {
            let matching_events: Vec<&str> = snap
                .get("flightRecorderLogs")
                .and_then(Value::as_array)
                .map(|logs| {
                    logs.iter()
                        .filter_map(Value::as_str)
                        .filter(|line| {
                            line.contains("upnp_premature_stop")
                                || line.contains("upnp_renderer_unreachable")
                                || line.contains("upnp_play_soap_failed")
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !matching_events.is_empty() {
                let latest = matching_events.last().copied().unwrap_or("");
                hints.push(SelfDiagnosisHint {
                    severity: "warn".into(),
                    code: "UPNP_DROPOUT_EVENTS_RECORDED".into(),
                    title: format!(
                        "Detected {} UPnP transport dropout/error event(s) in flight recorder",
                        matching_events.len()
                    ),
                    detail: format!("Latest recorded UPnP transport event: {latest}"),
                    recommended_action: "Check Ethernet/Wi-Fi stability between the engine and UPnP renderer, disable router IGMP snooping issues if applicable, and attach the diagnostic report if dropouts persist.".into(),
                });
            }
        }

        if scenario_id == "ram_lock_admission_failed" {
            let avail_bytes = snap
                .get("playback")
                .and_then(|p| p.get("memoryArena"))
                .or_else(|| snap.get("memoryArena"))
                .and_then(|m| m.get("availableBudgetBytes"))
                .and_then(Value::as_u64);
            if let Some(avail) = avail_bytes {
                if avail < 128 * 1024 * 1024 {
                    let avail_mib = avail / (1024 * 1024);
                    hints.push(SelfDiagnosisHint {
                        severity: "warn".into(),
                        code: "RAM_LOCK_HEADROOM_LOW".into(),
                        title: format!("Available RAM lock budget is low ({avail_mib} MiB remaining)"),
                        detail: format!(
                            "The engine memory arena has only {avail_mib} MiB of remaining headroom (< 128 MiB), which can block VirtualLock/mlock admission for large DSD or high-res PCM tracks."
                        ),
                        recommended_action: "Close memory-heavy background apps or raise container/ulimit memlock limits on Linux/TrueNAS before loading large hi-res tracks.".into(),
                    });
                }
            }
        }

        if scenario_id == "gemini_provenance_failed" {
            if snap
                .pointer("/gemini/apiKeyConfigured")
                .and_then(Value::as_bool)
                == Some(false)
            {
                hints.push(SelfDiagnosisHint {
                    severity: "warn".into(),
                    code: "GEMINI_API_KEY_NOT_CONFIGURED_ON_ENGINE".into(),
                    title: "Gemini API key is not configured on the Playback Engine".into(),
                    detail: "AI-assisted album and soundtrack provenance lookups cannot run until a valid Gemini API key is saved on the engine host.".into(),
                    recommended_action: "Add your Gemini API key in Settings -> Enrichment & AI, then retry the lookup.".into(),
                });
            }
            if let Some(album_errors) = snap
                .pointer("/enrichment/recentAlbumErrors")
                .and_then(Value::as_array)
            {
                let gemini_errors: Vec<&str> = album_errors
                    .iter()
                    .filter_map(|e| e.get("lastError").and_then(Value::as_str))
                    .filter(|msg| {
                        let lower = msg.to_ascii_lowercase();
                        lower.contains("gemini") || lower.contains("429") || lower.contains("quota")
                    })
                    .collect();
                if !gemini_errors.is_empty() {
                    hints.push(SelfDiagnosisHint {
                        severity: "warn".into(),
                        code: "GEMINI_ENRICHMENT_ERRORS".into(),
                        title: format!(
                            "{} Gemini/rate-limit enrichment error(s) recorded",
                            gemini_errors.len()
                        ),
                        detail: format!("Latest matching error: {}", gemini_errors[0]),
                        recommended_action: "Verify your Gemini API quota/billing status and key validity if 429/quota errors continue.".into(),
                    });
                }
            }
        }

        if scenario_id == "wasapi_exclusive_failed" {
            if is_remote_engine {
                hints.push(SelfDiagnosisHint {
                    severity: "info".into(),
                    code: "WASAPI_NOT_APPLICABLE_ON_REMOTE_LINUX".into(),
                    title: "WASAPI Exclusive is Windows-local only (connected to remote engine)".into(),
                    detail: "You are connected to a remote Playback Engine (typically Linux/TrueNAS), which streams via UPnP/ALSA rather than local Windows WASAPI.".into(),
                    recommended_action: "Switch to the Local Desktop Engine in Settings if you want local Windows WASAPI Exclusive DAC output, or select a UPnP network renderer.".into(),
                });
            } else {
                let wasapi_errs: Vec<&str> = snap
                    .get("flightRecorderLogs")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .chain(
                        snap.get("recentLogs")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten(),
                    )
                    .filter_map(Value::as_str)
                    .filter(|line| line.to_ascii_lowercase().contains("wasapi"))
                    .collect();
                if !wasapi_errs.is_empty() {
                    let latest = wasapi_errs.last().copied().unwrap_or("");
                    hints.push(SelfDiagnosisHint {
                        severity: "warn".into(),
                        code: "WASAPI_ERRORS_RECORDED".into(),
                        title: format!("Recorded {} WASAPI event(s) in engine logs", wasapi_errs.len()),
                        detail: format!("Latest WASAPI log line: {latest}"),
                        recommended_action: "Enable 'Allow applications to take exclusive control of this device' in Windows Sound Properties and match sample rate/bit depth support.".into(),
                    });
                }
            }
        }

        if scenario_id == "upnp_discovery_failed" {
            let no_active_output = snap
                .get("playback")
                .and_then(|p| p.get("activeOutput"))
                .is_none_or(Value::is_null);
            if no_active_output {
                hints.push(SelfDiagnosisHint {
                    severity: "info".into(),
                    code: "NO_ACTIVE_OUTPUT_SELECTED".into(),
                    title: "No active audio output / UPnP renderer is currently selected".into(),
                    detail: "The engine currently reports no active output device. UPnP discovery relies on SSDP multicast (UDP 1900) on the same LAN broadcast domain as the engine.".into(),
                    recommended_action: "Confirm the speaker/streamer is powered on and on the same subnet as the engine, verify host-network mode (Docker/TrueNAS) and UDP 1900 firewall rules, then refresh outputs.".into(),
                });
            }
        }
    }

    // 6b. Outdated remote engine & Enrichment/Genre forensics hints
    if is_remote_engine && active_engine_reachable {
        if let Some(snap) = engine_snapshot {
            let has_runtime = snap.get("runtime").is_some_and(|v| v.is_object());
            let has_doctor = snap.get("doctor").is_some_and(|v| v.is_object());
            if !has_runtime || !has_doctor {
                hints.push(SelfDiagnosisHint {
                    severity: "warn".into(),
                    code: "ENGINE_DIAGNOSTICS_API_OUTDATED".into(),
                    title: "Connected remote Playback Engine is running an older diagnostics API".into(),
                    detail: "The remote engine did not return runtime, database, doctor, or flight-recorder telemetry. Update the remote cadence-headless / cadence-engine binary to match the Desktop app.".into(),
                    recommended_action: "Rebuild and redeploy cadence-headless on your NAS/host, then run Diagnose Problem again.".into(),
                });
            }
        }
    }

    if let Some(forensics) = enrichment_forensics.filter(|v| !v.is_null()) {
        if let Some(err_msg) = forensics.get("error").and_then(Value::as_str) {
            let lower = err_msg.to_ascii_lowercase();
            let recommended = if lower.contains("deferred_until_idle") {
                "Stop playback and wait 30 seconds for the cooldown to expire, then run Diagnose Problem again."
            } else if lower.contains("unsupported_capability") {
                "Update and restart cadence-headless on your remote host so it supports diagnostics.enrichment.forensics."
            } else {
                "Verify the Playback Engine connection and try Diagnose Problem again."
            };
            hints.push(SelfDiagnosisHint {
                severity: "warn".into(),
                code: "FORENSICS_UNAVAILABLE".into(),
                title: "Could not collect cadence.db enrichment & genre forensics".into(),
                detail: format!("Remote engine returned: {err_msg}. enrichment-forensics.json was omitted from this bundle."),
                recommended_action: recommended.into(),
            });
        } else {
            let mismatch_count = forensics
                .get("genreSummary")
                .and_then(|g| g.get("genreMismatchCount"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if mismatch_count > 0 {
                hints.push(SelfDiagnosisHint {
                    severity: "warn".into(),
                    code: "GENRE_OVERWRITTEN_BY_ENRICHMENT".into(),
                    title: format!(
                        "{mismatch_count} album(s) have an enriched genre overlay differing from the file tag genre"
                    ),
                    detail: "Automatic metadata enrichment stored a genre overlay in cadence.db that differs from the scanned file tag genre.".into(),
                    recommended_action: "Inspect the affected albums below (Raw Genre vs Enriched Genre) and revert/lock file tags in Curate if the external provider genre is inaccurate.".into(),
                });
            }
            if let Some(releases) = forensics.get("matchedReleases").and_then(Value::as_array) {
                let suspect_count = releases
                    .iter()
                    .filter(|r| {
                        let st = r
                            .get("enrichmentState")
                            .and_then(|e| e.get("status"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let dist = r
                            .get("enrichmentState")
                            .and_then(|e| e.get("distance"))
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0);
                        st == "needs_review" || dist >= 0.18
                    })
                    .count();
                if suspect_count > 0 {
                    hints.push(SelfDiagnosisHint {
                        severity: "info".into(),
                        code: "LOW_CONFIDENCE_ALBUM_MATCH".into(),
                        title: format!(
                            "{suspect_count} inspected album(s) have high match distance or pending review status"
                        ),
                        detail: "Enrichment scoring recorded a weak match distance or flagged the release for review; full overlays and decision traces are attached in enrichment-forensics.json.".into(),
                        recommended_action: "Include enrichment-forensics.json when reporting wrong album matches so support can inspect the provider candidates and scoring trace.".into(),
                    });
                }
            }
        }
    }

    if hints.is_empty() {
        if matches!(
            scenario_id,
            "upnp_dropouts"
                | "wasapi_exclusive_failed"
                | "ram_lock_admission_failed"
                | "scanner_skipped_files"
                | "gemini_provenance_failed"
                | "missing_artwork"
        ) {
            hints.push(SelfDiagnosisHint {
                severity: "info".into(),
                code: "CAPTURE_RECOMMENDED_FOR_ISSUE".into(),
                title: "Live diagnostic capture recommended for this issue".into(),
                detail: "Local database integrity, engine identity, and configuration checks passed. Investigating this issue requires capturing logs while the problem occurs.".into(),
                recommended_action: "Use Start Diagnostic Capture below, reproduce the issue, then stop capture and send the report to Cadence Support.".into(),
            });
        } else {
            hints.push(SelfDiagnosisHint {
                severity: "info".into(),
                code: "NO_OBVIOUS_LOCAL_FAULT".into(),
                title: "No blocking local fault detected automatically".into(),
                detail: "Database integrity, engine identity, and local configuration checks completed without fatal errors.".into(),
                recommended_action: "If the issue continues, share a diagnostic report with Cadence Support below so we can investigate further.".into(),
            });
        }
    }

    hints
}

fn should_run_engine_doctor(label: &str, dir: &Path) -> bool {
    (!label.starts_with("Desktop ") && dir.join("cadence.db").is_file())
        || dir.join("node-identity.json").is_file()
}

pub fn collect_doctor_reports(dirs: &[(String, PathBuf)]) -> Vec<Value> {
    let mut doctor_reports = Vec::new();
    for (label, dir) in dirs {
        if should_run_engine_doctor(label, dir) {
            let report = run_engine_doctor(dir, DEFAULT_CONTROL_PORT);
            let checks_json: Vec<Value> = report
                .checks
                .iter()
                .map(|c| {
                    json!({
                        "name": c.name,
                        "status": c.status.label(),
                        "detail": c.detail,
                    })
                })
                .collect();
            doctor_reports.push(json!({
                "label": label,
                "dataDir": dir.to_string_lossy(),
                "healthy": report.is_healthy(),
                "checks": checks_json,
            }));
        }
    }
    doctor_reports
}

pub fn build_support_preview(
    scenario_id: &str,
    active_engine_url: Option<&str>,
    active_engine_reachable: bool,
    active_engine_probe_error: Option<&str>,
    engine_snapshot: Option<&Value>,
) -> SupportDiagnosticsPreview {
    build_support_preview_with_forensics(
        scenario_id,
        active_engine_url,
        active_engine_reachable,
        active_engine_probe_error,
        engine_snapshot,
        None,
    )
}

pub fn build_support_preview_with_forensics(
    scenario_id: &str,
    active_engine_url: Option<&str>,
    active_engine_reachable: bool,
    active_engine_probe_error: Option<&str>,
    engine_snapshot: Option<&Value>,
    enrichment_forensics: Option<&Value>,
) -> SupportDiagnosticsPreview {
    let scenario_info = resolve_scenario_from_input(scenario_id);
    let is_remote_engine = is_remote_engine_url(active_engine_url);

    let dirs = if is_remote_engine {
        Vec::new()
    } else {
        candidate_database_directories()
    };
    let mut lineage = if is_remote_engine {
        Vec::new()
    } else {
        inspect_database_lineage_for_dirs(&dirs)
    };
    let mut doctor_reports = if is_remote_engine {
        Vec::new()
    } else {
        collect_doctor_reports(&dirs)
    };

    if let Some(snap) = engine_snapshot {
        if is_remote_engine {
            if let Some(remote_entry) = build_remote_lineage_entry(snap) {
                lineage.insert(0, remote_entry);
            }
        }
        if let Some(remote_doc) = snap.get("doctor").filter(|d| d.is_object() && d.get("checks").is_some()) {
            if is_remote_engine || doctor_reports.is_empty() {
                doctor_reports.insert(0, remote_doc.clone());
            }
        }
    }

    let remote_engine_summary = build_remote_engine_summary(active_engine_url, engine_snapshot);

    #[cfg(any(feature = "desktop", feature = "engine-audio"))]
    let windows_service_running = if is_remote_engine {
        false
    } else {
        crate::core_runtime::windows_engine::is_windows_service_running()
    };
    #[cfg(not(any(feature = "desktop", feature = "engine-audio")))]
    let windows_service_running = false;

    let desktop_debug_state = diagnostics::get_state();
    let hints = compute_self_diagnosis_hints_with_options(
        &scenario_info.id,
        &lineage,
        &doctor_reports,
        windows_service_running,
        active_engine_reachable,
        active_engine_probe_error,
        engine_snapshot,
        enrichment_forensics,
        is_remote_engine,
        &desktop_debug_state,
    );

    let build_info = crate::build_info::current_build_info();
    let os_info = format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH);
    let generated_at_utc = Utc::now().to_rfc3339();

    let mut planned_bundle_files = vec![
        "manifest.json".to_string(),
        "self-diagnosis.json".to_string(),
        "doctor-report.json".to_string(),
        "database-lineage.json".to_string(),
        "engine-snapshot.json".to_string(),
        "logs/desktop-debug.log".to_string(),
        "logs/engine-debug.log".to_string(),
    ];
    if engine_snapshot
        .and_then(|s| s.get("doctor"))
        .is_some_and(|v| !v.is_null())
    {
        planned_bundle_files.push("remote-doctor-report.json".to_string());
    }
    if engine_snapshot
        .and_then(|s| s.get("flightRecorderLogs"))
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty())
    {
        planned_bundle_files.push("logs/engine-flight-recorder.log".to_string());
    }
    if engine_snapshot
        .and_then(|s| s.get("enrichmentAudit"))
        .is_some_and(|v| !v.is_null())
    {
        planned_bundle_files.push("enrichment-audit.json".to_string());
    }
    if enrichment_forensics.is_some_and(|v| !v.is_null() && v.get("error").is_none()) {
        planned_bundle_files.push("enrichment-forensics.json".to_string());
    }
    for (_, dir) in &dirs {
        if dir.join("service.log").is_file() {
            planned_bundle_files.push("logs/service.log".to_string());
            break;
        }
    }
    if desktop_debug_state.crash_log_count > 0
        || lineage.iter().any(|l| l.crash_log_count > 0)
        || remote_crash_log_count(engine_snapshot) > 0
    {
        planned_bundle_files.push("logs/crash-*.log".to_string());
    }

    let email_subject = format!(
        "[Cadence Support] {} (v{})",
        scenario_info.label, build_info.display
    );
    let hint_lines: Vec<String> = hints
        .iter()
        .take(5)
        .map(|h| format!("- [{}] {}: {}", h.severity.to_uppercase(), h.code, h.title))
        .collect();
    let email_body = format!(
        "Issue Category: {}\nCadence Version: {}\nOS: {}\nRemote Engine: {}\nWindows Service Running: {}\nEngine Reachable: {}\n\nSelf-Diagnosis Findings:\n{}\n\nPlease attach the generated .zip support bundle highlighted in your folder.",
        scenario_info.label,
        build_info.display,
        os_info,
        is_remote_engine,
        windows_service_running,
        active_engine_reachable,
        hint_lines.join("\n")
    );
    let mailto_url = format!(
        "mailto:{SUPPORT_EMAIL}?subject={}&body={}",
        percent_encode_mailto(&email_subject),
        percent_encode_mailto(&email_body)
    );

    SupportDiagnosticsPreview {
        scenario_id: scenario_info.id,
        scenario_label: scenario_info.label,
        generated_at_utc,
        support_email: SUPPORT_EMAIL.to_string(),
        desktop_version: build_info.display,
        os_info,
        windows_service_running,
        active_engine_url: active_engine_url.map(str::to_string),
        active_engine_reachable,
        active_engine_probe_error: active_engine_probe_error.map(str::to_string),
        is_remote_engine,
        remote_engine_summary,
        desktop_debug_state,
        hints,
        database_lineage: lineage,
        doctor_reports,
        planned_bundle_files,
        email_subject,
        email_body,
        mailto_url,
    }
}

pub fn generate_support_bundle_to_dir(
    output_dir: &Path,
    req: SupportBundleRequest,
) -> Result<GeneratedSupportBundle, String> {
    if !req.consent_granted {
        return Err("Explicit user consent is required before packaging diagnostic data.".to_string());
    }
    let redact_paths = req.redact_paths.unwrap_or(true);
    let preview = build_support_preview_with_forensics(
        &req.scenario_id,
        req.active_engine_url.as_deref(),
        req.active_engine_reachable.unwrap_or(false),
        req.active_engine_probe_error.as_deref(),
        req.engine_snapshot.as_ref(),
        req.enrichment_forensics.as_ref(),
    );

    const MAX_ENTRY_BYTES: usize = 256 * 1024;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut push_redacted = |name: String, raw: String| {
        let mut cleaned = redact_sensitive_text(&raw, redact_paths);
        if cleaned.len() > MAX_ENTRY_BYTES {
            let mut start = cleaned.len() - MAX_ENTRY_BYTES;
            while start < cleaned.len() && !cleaned.is_char_boundary(start) {
                start += 1;
            }
            cleaned = format!("...[truncated to tail 256 KiB]\n{}", &cleaned[start..]);
        }
        entries.push((name, cleaned.into_bytes()));
    };

    let forensics_error = req
        .enrichment_forensics
        .as_ref()
        .and_then(|v| v.get("error"))
        .and_then(Value::as_str);

    let manifest = json!({
        "scenarioId": preview.scenario_id,
        "scenarioLabel": preview.scenario_label,
        "generatedAtUtc": preview.generated_at_utc,
        "desktopVersion": preview.desktop_version,
        "osInfo": preview.os_info,
        "isRemoteEngine": preview.is_remote_engine,
        "remoteEngineSummary": preview.remote_engine_summary,
        "windowsServiceRunning": preview.windows_service_running,
        "activeEngineUrl": preview.active_engine_url,
        "activeEngineReachable": preview.active_engine_reachable,
        "activeEngineProbeError": preview.active_engine_probe_error,
        "forensicsError": forensics_error,
        "redactPaths": redact_paths,
        "userNotes": req.user_notes.as_deref().unwrap_or(""),
        "frontendContext": req.frontend_context.clone().unwrap_or(Value::Null),
    });
    push_redacted(
        "manifest.json".into(),
        serde_json::to_string_pretty(&manifest).unwrap_or_default(),
    );
    push_redacted(
        "self-diagnosis.json".into(),
        serde_json::to_string_pretty(&preview.hints).unwrap_or_default(),
    );
    push_redacted(
        "doctor-report.json".into(),
        serde_json::to_string_pretty(&preview.doctor_reports).unwrap_or_default(),
    );
    push_redacted(
        "database-lineage.json".into(),
        serde_json::to_string_pretty(&preview.database_lineage).unwrap_or_default(),
    );
    push_redacted(
        "engine-snapshot.json".into(),
        serde_json::to_string_pretty(&req.engine_snapshot.clone().unwrap_or(Value::Null))
            .unwrap_or_default(),
    );
    if let Some(remote_doctor) = req
        .engine_snapshot
        .as_ref()
        .and_then(|s| s.get("doctor"))
        .filter(|v| !v.is_null())
    {
        push_redacted(
            "remote-doctor-report.json".into(),
            serde_json::to_string_pretty(remote_doctor).unwrap_or_default(),
        );
    }
    if let Some(audit) = req
        .engine_snapshot
        .as_ref()
        .and_then(|s| s.get("enrichmentAudit"))
        .filter(|v| !v.is_null())
    {
        push_redacted(
            "enrichment-audit.json".into(),
            serde_json::to_string_pretty(audit).unwrap_or_default(),
        );
    }
    if let Some(forensics) = req
        .enrichment_forensics
        .as_ref()
        .filter(|v| !v.is_null() && v.get("error").is_none())
    {
        push_redacted(
            "enrichment-forensics.json".into(),
            serde_json::to_string_pretty(forensics).unwrap_or_default(),
        );
    }

    // Desktop logs
    let mut desktop_log = diagnostics::read_persisted_log_tail(128 * 1024);
    let recent_desktop = diagnostics::get_recent_logs();
    if !recent_desktop.is_empty() {
        desktop_log.push_str("\n--- Recent Desktop Ring Buffer ---\n");
        desktop_log.push_str(&recent_desktop.join("\n"));
    }
    push_redacted("logs/desktop-debug.log".into(), desktop_log);

    // Engine logs & flight recorder (prefer live engine snapshot; fallback to local candidate dirs)
    let mut engine_log = String::new();
    let mut flight_log = String::new();
    if let Some(snap) = req.engine_snapshot.as_ref() {
        if let Some(tail) = snap.get("persistedLogTail").and_then(Value::as_str) {
            engine_log.push_str(tail);
        }
        if let Some(recent) = snap.get("recentLogs").and_then(Value::as_array) {
            if !recent.is_empty() {
                engine_log.push_str("\n--- Recent Engine Ring Buffer ---\n");
                for line in recent {
                    if let Some(s) = line.as_str() {
                        engine_log.push_str(s);
                        engine_log.push('\n');
                    }
                }
            }
        }
        if let Some(flight) = snap.get("flightRecorderLogs").and_then(Value::as_array) {
            for line in flight {
                if let Some(s) = line.as_str() {
                    flight_log.push_str(s);
                    flight_log.push('\n');
                }
            }
        }
    }
    let dirs = if preview.is_remote_engine {
        Vec::new()
    } else {
        candidate_database_directories()
    };
    if engine_log.trim().is_empty() && !preview.is_remote_engine {
        for (label, dir) in &dirs {
            let tail = read_log_tail_from_dir(&dir.join("logs"), 64 * 1024);
            if !tail.is_empty() {
                engine_log.push_str(&format!("=== {label} ===\n{tail}\n"));
            }
        }
    }
    push_redacted("logs/engine-debug.log".into(), engine_log);
    if !flight_log.trim().is_empty() {
        push_redacted("logs/engine-flight-recorder.log".into(), flight_log);
    }

    // Remote crash logs from engine snapshot
    let mut seen_crash_names = HashSet::new();
    if let Some(remote_crashes) = req
        .engine_snapshot
        .as_ref()
        .and_then(|s| s.get("crashLogs"))
        .and_then(Value::as_array)
    {
        for (idx, item) in remote_crashes.iter().take(5).enumerate() {
            let fname = item
                .get("fileName")
                .and_then(Value::as_str)
                .map(|s| s.replace(['/', '\\'], "_"))
                .unwrap_or_else(|| format!("remote-crash-{idx}.log"));
            if let Some(tail) = item.get("tail").and_then(Value::as_str) {
                let entry_name = format!("logs/remote-{fname}");
                if seen_crash_names.insert(entry_name.clone()) {
                    push_redacted(entry_name, tail.to_string());
                }
            }
        }
    }
    for (idx, (_, dir)) in dirs.iter().enumerate() {
        let svc_log = dir.join("service.log");
        if svc_log.is_file() {
            if let Ok(raw) = fs::read_to_string(&svc_log) {
                let tail: String = if raw.len() > 64 * 1024 {
                    raw[raw.len() - 64 * 1024..].to_string()
                } else {
                    raw
                };
                push_redacted(format!("logs/service-{idx}.log"), tail);
            }
        }
        for crash_path in list_crash_logs(&dir.join("logs")).into_iter().take(5) {
            let fname = crash_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "crash.log".to_string());
            if seen_crash_names.insert(fname.clone()) {
                if let Ok(raw) = fs::read_to_string(&crash_path) {
                    push_redacted(format!("logs/{fname}"), raw);
                }
            }
        }
    }
    if let Some(desktop_log_dir) = diagnostics::log_dir_path() {
        for crash_path in list_crash_logs(&desktop_log_dir).into_iter().take(5) {
            let fname = crash_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "crash.log".to_string());
            if seen_crash_names.insert(fname.clone()) {
                if let Ok(raw) = fs::read_to_string(&crash_path) {
                    push_redacted(format!("logs/{fname}"), raw);
                }
            }
        }
    }

    const MAX_BUNDLE_PAYLOAD_BYTES: usize = 3_200_000;
    let mut total_bytes: usize = entries.iter().map(|(_, b)| b.len()).sum();
    if total_bytes > MAX_BUNDLE_PAYLOAD_BYTES {
        for (name, data) in entries.iter_mut().rev() {
            if total_bytes <= MAX_BUNDLE_PAYLOAD_BYTES {
                break;
            }
            if name.starts_with("logs/") && data.len() > 32 * 1024 {
                let keep = 32 * 1024;
                let removed = data.len() - keep;
                let tail = data[data.len() - keep..].to_vec();
                *data = [b"...[trimmed for bundle size budget]\n".as_slice(), &tail].concat();
                total_bytes = total_bytes.saturating_sub(removed);
            }
        }
    }

    fs::create_dir_all(output_dir)
        .map_err(|e| format!("Failed to create support bundle folder: {e}"))?;
    let stamp = Utc::now().format("%Y%m%d-%H%M%S");
    let slug = sanitize_scenario_slug(&preview.scenario_id);
    let file_name = format!("cadence-support-{stamp}-{slug}.zip");
    let zip_path = output_dir.join(&file_name);

    let files_included: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    write_uncompressed_zip(&zip_path, &entries)?;
    let size_bytes = fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);

    let full_email_body = if let Some(notes) = req.user_notes.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        format!("User Notes:\n{}\n\n{}", redact_sensitive_text(notes, redact_paths), preview.email_body)
    } else {
        preview.email_body.clone()
    };
    let mailto_url = format!(
        "mailto:{SUPPORT_EMAIL}?subject={}&body={}",
        percent_encode_mailto(&preview.email_subject),
        percent_encode_mailto(&full_email_body)
    );

    Ok(GeneratedSupportBundle {
        zip_path: zip_path.to_string_lossy().to_string(),
        file_name,
        size_bytes,
        files_included,
        email_to: SUPPORT_EMAIL.to_string(),
        email_subject: preview.email_subject.clone(),
        email_body: full_email_body,
        mailto_url,
        preview,
    })
}

fn validate_webhook_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Support webhook URL is empty.".to_string());
    }
    if !(trimmed.starts_with("https://")
        || trimmed.starts_with("http://127.0.0.1")
        || trimmed.starts_with("http://localhost"))
    {
        return Err("Support webhook URL must start with https://".to_string());
    }
    Ok(trimmed.to_string())
}

fn webhook_config_file_path() -> Option<PathBuf> {
    diagnostics::log_dir_path()
        .and_then(|log_dir| log_dir.parent().map(|p| p.join("support-webhook.json")))
}

pub fn resolve_support_webhook_url(explicit: Option<&str>) -> Option<(String, String)> {
    if let Some(raw) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(valid) = validate_webhook_url(raw) {
            return Some((valid, "request".to_string()));
        }
    }
    if let Ok(env_val) = std::env::var("CADENCE_SUPPORT_WEBHOOK_URL") {
        if let Ok(valid) = validate_webhook_url(&env_val) {
            return Some((valid, "env".to_string()));
        }
    }
    if let Some(path) = webhook_config_file_path() {
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                if let Some(saved) = val.get("webhookUrl").and_then(Value::as_str) {
                    if let Ok(valid) = validate_webhook_url(saved) {
                        return Some((valid, "saved".to_string()));
                    }
                }
            }
        }
    }
    if let Some(compiled) = option_env!("CADENCE_SUPPORT_WEBHOOK_URL") {
        if let Ok(valid) = validate_webhook_url(compiled) {
            return Some((valid, "builtin".to_string()));
        }
    }
    if let Ok(valid) = validate_webhook_url(DEFAULT_SUPPORT_WEBHOOK_URL) {
        return Some((valid, "default".to_string()));
    }
    None
}

pub fn get_support_webhook_config() -> SupportWebhookConfig {
    match resolve_support_webhook_url(None) {
        Some((url, source)) => SupportWebhookConfig {
            webhook_url: Some(url),
            source,
        },
        None => SupportWebhookConfig {
            webhook_url: None,
            source: "unconfigured".to_string(),
        },
    }
}

pub fn save_support_webhook_url(url: &str) -> Result<SupportWebhookConfig, String> {
    let path = webhook_config_file_path()
        .ok_or_else(|| "Diagnostics storage path is not initialized yet.".to_string())?;
    let trimmed = url.trim();
    if trimmed.is_empty() {
        let _ = fs::remove_file(&path);
        return Ok(get_support_webhook_config());
    }
    let valid = validate_webhook_url(trimmed)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating config dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(&json!({ "webhookUrl": valid }))
        .map_err(|e| format!("Failed serializing webhook config: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("Failed saving webhook config: {e}"))?;
    Ok(SupportWebhookConfig {
        webhook_url: Some(valid),
        source: "saved".to_string(),
    })
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[b2 & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

pub async fn submit_support_bundle_to_dir(
    output_dir: &Path,
    req: SupportBundleRequest,
) -> Result<SupportSubmissionResult, String> {
    if !req.consent_granted {
        return Err("Explicit user consent is required before submitting diagnostic data.".to_string());
    }
    let (webhook_url, _) = resolve_support_webhook_url(req.webhook_url.as_deref()).ok_or_else(|| {
        "No Support Webhook URL is configured yet. Paste your Google Apps Script Web App URL in Webhook Settings first.".to_string()
    })?;

    let contact_email = req
        .contact_email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let user_notes = req.user_notes.clone().unwrap_or_default();

    let bundle = generate_support_bundle_to_dir(output_dir, req)?;
    let zip_bytes =
        fs::read(&bundle.zip_path).map_err(|e| format!("Failed reading generated zip bundle: {e}"))?;
    let zip_base64 = encode_base64(&zip_bytes);

    let short_id = uuid::Uuid::new_v4().simple().to_string();
    let default_ticket = format!(
        "CAD-{}-{}",
        Utc::now().format("%Y%m%d"),
        short_id[..4].to_ascii_uppercase()
    );

    let payload = json!({
        "ticketId": default_ticket,
        "source": "cadence-desktop",
        "scenarioId": bundle.preview.scenario_id,
        "scenarioLabel": bundle.preview.scenario_label,
        "contactEmail": contact_email,
        "userNotes": user_notes,
        "desktopVersion": bundle.preview.desktop_version,
        "osInfo": bundle.preview.os_info,
        "windowsServiceRunning": bundle.preview.windows_service_running,
        "activeEngineReachable": bundle.preview.active_engine_reachable,
        "hints": bundle.preview.hints,
        "fileName": bundle.file_name,
        "mimeType": "application/zip",
        "zipBase64": zip_base64,
    });

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed creating HTTP client: {e}"))?;
    let response = client
        .post(&webhook_url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Failed uploading diagnostics to webhook: {e}"))?;

    let status = response.status();
    let body_text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "Support webhook returned HTTP {status}: {}",
            body_text.chars().take(200).collect::<String>()
        ));
    }

    if let Ok(resp_json) = serde_json::from_str::<Value>(&body_text) {
        if resp_json.get("ok").and_then(Value::as_bool) == Some(false) {
            let err_msg = resp_json
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Support webhook rejected submission.");
            return Err(err_msg.to_string());
        }
        let ticket_id = resp_json
            .get("ticketId")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&default_ticket)
            .to_string();
        let message = resp_json
            .get("message")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Diagnostics delivered to {SUPPORT_EMAIL} ({ticket_id})."));
        let drive_file_url = resp_json
            .get("driveFileUrl")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
        return Ok(SupportSubmissionResult {
            submitted: true,
            ticket_id,
            message,
            drive_file_url,
            bundle,
        });
    }

    Ok(SupportSubmissionResult {
        submitted: true,
        ticket_id: default_ticket.clone(),
        message: format!("Diagnostics submitted to {SUPPORT_EMAIL} ({default_ticket})."),
        drive_file_url: None,
        bundle,
    })
}

fn percent_encode_mailto(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() * 2);
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b'\n' => out.push_str("%0D%0A"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320u32 & mask);
        }
    }
    !crc
}

/// Pure-Rust standard PKZIP writer using uncompressed STORE (method 0).
pub fn write_uncompressed_zip(dest: &Path, entries: &[(String, Vec<u8>)]) -> Result<(), String> {
    let mut file = File::create(dest).map_err(|e| format!("Failed to create zip file: {e}"))?;
    let mut central_dir = Vec::new();
    let mut offset: u32 = 0;

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| "Zip entry name too long".to_string())?;
        let data_len = u32::try_from(data.len())
            .map_err(|_| "Zip entry exceeds 4 GiB limit".to_string())?;
        let crc = crc32_ieee(data);

        // Local file header (30 bytes + filename)
        let mut lfh = Vec::with_capacity(30 + name_bytes.len());
        lfh.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        lfh.extend_from_slice(&20u16.to_le_bytes()); // version needed
        lfh.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        lfh.extend_from_slice(&0u16.to_le_bytes()); // method STORE
        lfh.extend_from_slice(&0u16.to_le_bytes()); // mod time
        lfh.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        lfh.extend_from_slice(&crc.to_le_bytes());
        lfh.extend_from_slice(&data_len.to_le_bytes());
        lfh.extend_from_slice(&data_len.to_le_bytes());
        lfh.extend_from_slice(&name_len.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes()); // extra len
        lfh.extend_from_slice(name_bytes);

        file.write_all(&lfh)
            .and_then(|_| file.write_all(data))
            .map_err(|e| format!("Failed writing zip entry: {e}"))?;

        // Central directory header (46 bytes + filename)
        central_dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central_dir.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // method STORE
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0x5421u16.to_le_bytes());
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&data_len.to_le_bytes());
        central_dir.extend_from_slice(&data_len.to_le_bytes());
        central_dir.extend_from_slice(&name_len.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central_dir.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central_dir.extend_from_slice(&offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);

        offset = offset
            .checked_add(lfh.len() as u32)
            .and_then(|v| v.checked_add(data_len))
            .ok_or_else(|| "Zip archive exceeds 4 GiB offset limit".to_string())?;
    }

    let cd_offset = offset;
    let cd_size = central_dir.len() as u32;
    let count = u16::try_from(entries.len())
        .map_err(|_| "Too many entries in zip archive".to_string())?;

    file.write_all(&central_dir)
        .map_err(|e| format!("Failed writing zip central directory: {e}"))?;

    // End of central directory record (22 bytes)
    let mut eocd = Vec::with_capacity(22);
    eocd.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&cd_size.to_le_bytes());
    eocd.extend_from_slice(&cd_offset.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());

    file.write_all(&eocd)
        .and_then(|_| file.flush())
        .map_err(|e| format!("Failed writing zip EOCD: {e}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cadence_support_bundle_{}_{}_{}",
            tag,
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn redactor_strips_secrets_and_os_usernames() {
        let raw = r#"{"pairingToken":"super-secret-pin","password":"my-nas-password","key":"AIzaSyDummyKey123456789012345678901234"}
x-cadence-token: abc12345
-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEF
-----END PRIVATE KEY-----
path=C:\Users\TestUser\Music\album.flac"#;

        std::env::set_var("USERNAME", "TestUser");
        let redacted = redact_sensitive_text(raw, true);
        assert!(!redacted.contains("super-secret-pin"));
        assert!(!redacted.contains("my-nas-password"));
        assert!(!redacted.contains("AIzaSyDummyKey"));
        assert!(!redacted.contains("abc12345"));
        assert!(!redacted.contains("MIIEvQIBADANBgkqhkiG9w0BAQEF"));
        assert!(!redacted.contains("TestUser"));
        assert!(redacted.contains("[REDACTED]"));
        assert!(redacted.contains("[REDACTED_PRIVATE_KEY]"));
        assert!(redacted.contains("<USER>"));
    }

    #[test]
    fn database_lineage_and_self_diagnosis_detects_split_library_after_upgrade() {
        let root = temp_dir("lineage");
        let tray_dir = root.join("tray");
        let svc_dir = root.join("svc");
        fs::create_dir_all(&tray_dir).unwrap();
        fs::create_dir_all(&svc_dir).unwrap();

        {
            let conn = Connection::open(tray_dir.join("cadence.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE tracks (id TEXT PRIMARY KEY);
                 CREATE TABLE releases (id TEXT PRIMARY KEY);
                 CREATE TABLE playlists (id TEXT PRIMARY KEY);
                 CREATE TABLE watched_folders (id TEXT PRIMARY KEY);
                 CREATE TABLE curation_drafts (album_id TEXT PRIMARY KEY);
                 INSERT INTO tracks VALUES ('t1'), ('t2'), ('t3');",
            )
            .unwrap();
        }
        {
            let conn = Connection::open(svc_dir.join("cadence.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE tracks (id TEXT PRIMARY KEY);
                 CREATE TABLE releases (id TEXT PRIMARY KEY);
                 CREATE TABLE playlists (id TEXT PRIMARY KEY);
                 CREATE TABLE watched_folders (id TEXT PRIMARY KEY);
                 CREATE TABLE curation_drafts (album_id TEXT PRIMARY KEY);",
            )
            .unwrap();
        }

        let lineage = inspect_database_lineage_for_dirs(&[
            ("Windows Engine (Default Service)".into(), svc_dir.clone()),
            ("Windows Engine (User Tray)".into(), tray_dir.clone()),
        ]);
        assert_eq!(lineage.len(), 2);
        assert_eq!(lineage[0].tracks_count, Some(0));
        assert_eq!(lineage[1].tracks_count, Some(3));

        let hints = compute_self_diagnosis_hints(
            "lost_library_after_upgrade",
            &lineage,
            &[],
            true,
            true,
            None,
            None,
            &diagnostics::get_state(),
        );
        assert!(
            hints.iter().any(|h| h.code == "SPLIT_OR_UNMIGRATED_LIBRARY_DETECTED"),
            "expected split library hint, got: {hints:?}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn consent_is_enforced_and_zip_archive_has_valid_headers() {
        let root = temp_dir("zip");
        let err = generate_support_bundle_to_dir(
            &root,
            SupportBundleRequest {
                scenario_id: "enrichment_stuck".into(),
                user_notes: None,
                contact_email: None,
                webhook_url: None,
                redact_paths: Some(true),
                consent_granted: false,
                active_engine_url: None,
                active_engine_reachable: Some(false),
                active_engine_probe_error: Some("unavailable".into()),
                engine_snapshot: None,
                enrichment_forensics: None,
                frontend_context: None,
            },
        )
        .unwrap_err();
        assert!(err.contains("consent"));

        let res = generate_support_bundle_to_dir(
            &root,
            SupportBundleRequest {
                scenario_id: "enrichment_stuck".into(),
                user_notes: Some("Stuck at 40%".into()),
                contact_email: None,
                webhook_url: None,
                redact_paths: Some(true),
                consent_granted: true,
                active_engine_url: Some("https://127.0.0.1:4040".into()),
                active_engine_reachable: Some(true),
                active_engine_probe_error: None,
                engine_snapshot: Some(json!({
                    "idle": true,
                    "activity": "idle",
                    "enrichment": {
                        "runtimeState": "user_paused",
                        "providerGates": [
                            { "provider": "MusicBrainz", "circuit": "open", "retryAfterSecs": 45 }
                        ]
                    }
                })),
                enrichment_forensics: None,
                frontend_context: Some(json!({ "route": "curate" })),
            },
        )
        .unwrap();

        assert_eq!(res.email_to, "matbhuvitech@gmail.com");
        assert!(res.mailto_url.starts_with("mailto:matbhuvitech@gmail.com?subject="));
        assert!(res.preview.hints.iter().any(|h| h.code == "ENRICHMENT_GATE_BLOCKED"));
        assert!(res.preview.hints.iter().any(|h| h.code == "ENRICHMENT_PROVIDER_BREAKER_OPEN"));

        let zip_bytes = fs::read(&res.zip_path).unwrap();
        assert!(zip_bytes.starts_with(b"PK\x03\x04"));
        let eocd_sig = [0x50, 0x4b, 0x05, 0x06];
        assert!(zip_bytes.windows(4).any(|w| w == eocd_sig));
        assert!(res.files_included.contains(&"manifest.json".to_string()));
        assert!(res.files_included.contains(&"self-diagnosis.json".to_string()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn desktop_appdata_db_without_node_identity_does_not_trigger_doctor_fail() {
        let root = temp_dir("desktop_appdata");
        let desktop_dir = root.join("com.cadence.core");
        fs::create_dir_all(&desktop_dir).unwrap();
        {
            let conn = Connection::open(desktop_dir.join("cadence.db")).unwrap();
            conn.execute_batch("CREATE TABLE tracks (id TEXT PRIMARY KEY);")
                .unwrap();
        }

        let dirs = vec![("Desktop AppData (com.cadence.core)".into(), desktop_dir.clone())];
        let lineage = inspect_database_lineage_for_dirs(&dirs);
        let doctor_reports = collect_doctor_reports(&dirs);
        assert!(
            doctor_reports.is_empty(),
            "desktop directory without node-identity.json should not be checked by Engine Doctor"
        );

        let hints = compute_self_diagnosis_hints(
            "engine_not_connecting",
            &lineage,
            &doctor_reports,
            false,
            true,
            None,
            None,
            &diagnostics::get_state(),
        );
        assert!(
            !hints.iter().any(|h| h.code == "DOCTOR_CHECK_FAILED"),
            "unexpected DOCTOR_CHECK_FAILED hint: {hints:?}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn submit_support_bundle_posts_base64_zip_to_webhook_and_returns_ticket_id() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let root = temp_dir("webhook_submit");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock webhook");
        let port = listener.local_addr().unwrap().port();
        let captured_body = std::sync::Arc::new(parking_lot::Mutex::new(String::new()));
        let captured_clone = std::sync::Arc::clone(&captured_body);

        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut expected_total: Option<usize> = None;
                let mut header_end: Option<usize> = None;
                loop {
                    let n = stream.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            let content_len = hdr
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    k.eq_ignore_ascii_case("content-length")
                                        .then(|| v.trim().parse::<usize>().ok())?
                                })
                                .unwrap_or(0);
                            header_end = Some(pos + 4);
                            expected_total = Some(pos + 4 + content_len);
                        }
                    }
                    if let Some(total) = expected_total {
                        if buf.len() >= total {
                            break;
                        }
                    }
                }
                if let Some(start) = header_end {
                    *captured_clone.lock() = String::from_utf8_lossy(&buf[start..]).to_string();
                }
                let resp_json = r#"{"ok":true,"ticketId":"CAD-TEST-9001","driveFileUrl":"https://drive.google.com/file/d/abc/view","message":"Saved & emailed"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_json.len(),
                    resp_json
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        let result = submit_support_bundle_to_dir(
            &root,
            SupportBundleRequest {
                scenario_id: "engine_not_connecting".into(),
                user_notes: Some("Cannot reach local engine".into()),
                contact_email: Some("listener@example.com".into()),
                webhook_url: Some(format!("http://127.0.0.1:{port}/exec")),
                redact_paths: Some(true),
                consent_granted: true,
                active_engine_url: None,
                active_engine_reachable: Some(false),
                active_engine_probe_error: Some("unavailable".into()),
                engine_snapshot: None,
                enrichment_forensics: None,
                frontend_context: None,
            },
        )
        .await
        .expect("webhook submission succeeds");

        handle.join().unwrap();
        assert!(result.submitted);
        assert_eq!(result.ticket_id, "CAD-TEST-9001");
        assert_eq!(
            result.drive_file_url.as_deref(),
            Some("https://drive.google.com/file/d/abc/view")
        );

        assert_eq!(encode_base64(b"Man"), "TWFu");
        assert_eq!(encode_base64(b"Ma"), "TWE=");
        assert_eq!(encode_base64(b"M"), "TQ==");

        let body_json: Value = serde_json::from_str(&captured_body.lock()).unwrap();
        assert_eq!(body_json["source"], "cadence-desktop");
        assert_eq!(body_json["contactEmail"], "listener@example.com");
        assert!(body_json["zipBase64"].as_str().is_some_and(|s| s.starts_with("UEsDB")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn custom_problem_text_resolves_keywords_while_preserving_user_label() {
        let matched = resolve_scenario_from_input("WASAPI Exclusive playback fails at 192kHz");
        assert_eq!(matched.id, "wasapi_exclusive_failed");
        assert_eq!(matched.label, "WASAPI Exclusive playback fails at 192kHz");

        let dropout = resolve_scenario_from_input("Music stutters on my living room speaker");
        assert_eq!(dropout.id, "upnp_dropouts");
        assert_eq!(dropout.label, "Music stutters on my living room speaker");

        let custom = resolve_scenario_from_input("Album sorting order looks alphabetical instead of year");
        assert_eq!(custom.id, "album_sorting_order_looks_alphabetical_i");
        assert_eq!(custom.label, "Album sorting order looks alphabetical instead of year");

        let hints = compute_self_diagnosis_hints(
            "upnp_dropouts",
            &[],
            &[],
            false,
            true,
            None,
            None,
            &diagnostics::get_state(),
        );
        assert!(
            hints.iter().any(|h| h.code == "CAPTURE_RECOMMENDED_FOR_ISSUE"),
            "expected CAPTURE_RECOMMENDED_FOR_ISSUE for runtime capture scenario, got: {hints:?}"
        );
    }

    #[test]
    fn support_bundle_includes_duplicate_hash_audit_and_hint() {
        let root = temp_dir("dup_audit_bundle");
        let matched = resolve_scenario_from_input("Many albums show the same cover art after Curate bug");
        assert_eq!(matched.id, "catalogue_duplicate_art_or_tags");

        let snap = json!({
            "idle": true,
            "activity": "idle",
            "enrichmentAudit": {
                "summary": {
                    "duplicateCoverClusterCount": 3,
                    "flaggedReleaseCount": 42,
                },
                "duplicateCoverClusters": [{ "coverHash": "abc123", "releaseCount": 42 }],
            }
        });

        let preview = build_support_preview(
            "catalogue_duplicate_art_or_tags",
            Some("https://192.168.1.6:4040"),
            true,
            None,
            Some(&snap),
        );
        assert!(
            preview
                .hints
                .iter()
                .any(|h| h.code == "DUPLICATE_COVER_ART_CLUSTERS_DETECTED"),
            "expected DUPLICATE_COVER_ART_CLUSTERS_DETECTED hint, got: {:?}",
            preview.hints
        );
        assert!(
            preview
                .planned_bundle_files
                .contains(&"enrichment-audit.json".to_string())
        );

        let gen = generate_support_bundle_to_dir(
            &root,
            SupportBundleRequest {
                scenario_id: "catalogue_duplicate_art_or_tags".into(),
                user_notes: Some("Duplicate cover regression audit".into()),
                contact_email: None,
                webhook_url: None,
                redact_paths: Some(true),
                consent_granted: true,
                active_engine_url: Some("https://192.168.1.6:4040".into()),
                active_engine_reachable: Some(true),
                active_engine_probe_error: None,
                engine_snapshot: Some(snap),
                enrichment_forensics: None,
                frontend_context: None,
            },
        )
        .expect("generate support bundle");
        assert!(gen.files_included.contains(&"enrichment-audit.json".to_string()));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn remote_truenas_engine_uses_remote_doctor_crashes_and_genre_forensics() {
        let root = temp_dir("remote_truenas");
        let snap = json!({
            "idle": true,
            "activity": "idle",
            "runtime": {
                "os": "linux",
                "arch": "x86_64",
                "engineId": "eng_truenas",
                "libraryId": "lib_truenas",
                "isContainer": true,
                "uptimeSecs": 3600
            },
            "build": { "display": "0.1.0-truenas" },
            "database": {
                "path": "/var/lib/cadence/cadence.db",
                "tracksCount": 102400,
                "releasesCount": 8200,
                "playlistsCount": 24
            },
            "doctor": {
                "label": "Engine (linux)",
                "dataDir": "/var/lib/cadence",
                "healthy": true,
                "checks": [
                    { "name": "data_directory", "status": "OK", "detail": "/var/lib/cadence exists" },
                    { "name": "sqlite_integrity", "status": "OK", "detail": "PRAGMA quick_check passed (ok)" },
                    { "name": "memory_lock_limits", "status": "WARN", "detail": "rlimit_memlock=64 MiB" }
                ]
            },
            "flightRecorderLogs": [
                "2026-12-02T12:00:00.000Z | #1 | upnp | UPNP_LIFECYCLE | upnp_premature_stop | cid=0 | wait_us=0 | exec_us=0 | saw_playing=true"
            ],
            "crashLogs": [
                { "fileName": "crash-999-cadence-headless.log", "sizeBytes": 120, "tail": "simulated remote panic" }
            ]
        });
        let forensics = json!({
            "matchedCount": 1,
            "matchedReleases": [
                {
                    "release": { "id": "rel_1", "title": "Blue Train", "genreTags": "Jazz" },
                    "enrichmentState": { "status": "needs_review", "distance": 0.25 },
                    "genreAnalysis": { "rawReleaseGenre": "Jazz", "enrichedGenreOverlay": "Pop", "genreOverwrittenByEnrichment": true }
                }
            ],
            "genreSummary": { "genreMismatchCount": 3 }
        });

        let preview = build_support_preview_with_forensics(
            "wrong_genre_classification",
            Some("https://192.168.1.50:4040"),
            true,
            None,
            Some(&snap),
            Some(&forensics),
        );
        assert!(preview.is_remote_engine);
        assert_eq!(preview.database_lineage.len(), 1);
        assert_eq!(preview.database_lineage[0].tracks_count, Some(102400));
        assert!(preview.hints.iter().any(|h| h.code == "CRASH_LOG_DETECTED"));
        assert!(preview.hints.iter().any(|h| h.code == "LOW_MEMORY_LOCK_BUDGET"));
        assert!(preview.hints.iter().any(|h| h.code == "GENRE_OVERWRITTEN_BY_ENRICHMENT"));
        assert!(!preview.hints.iter().any(|h| h.code == "SPLIT_OR_UNMIGRATED_LIBRARY_DETECTED"));
        assert!(preview.planned_bundle_files.contains(&"remote-doctor-report.json".to_string()));
        assert!(preview.planned_bundle_files.contains(&"logs/engine-flight-recorder.log".to_string()));
        assert!(preview.planned_bundle_files.contains(&"enrichment-forensics.json".to_string()));

        let gen = generate_support_bundle_to_dir(
            &root,
            SupportBundleRequest {
                scenario_id: "wrong_genre_classification".into(),
                user_notes: Some("TrueNAS genre mismatch".into()),
                contact_email: None,
                webhook_url: None,
                redact_paths: Some(true),
                consent_granted: true,
                active_engine_url: Some("https://192.168.1.50:4040".into()),
                active_engine_reachable: Some(true),
                active_engine_probe_error: None,
                engine_snapshot: Some(snap),
                enrichment_forensics: Some(forensics),
                frontend_context: None,
            },
        )
        .unwrap();
        assert!(gen.files_included.contains(&"remote-doctor-report.json".to_string()));
        assert!(gen.files_included.contains(&"logs/engine-flight-recorder.log".to_string()));
        assert!(gen.files_included.contains(&"logs/remote-crash-999-cadence-headless.log".to_string()));
        assert!(gen.files_included.contains(&"enrichment-forensics.json".to_string()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn outdated_remote_engine_and_forensics_error_surface_actionable_hints() {
        let root = temp_dir("outdated_remote");
        let old_snap = json!({
            "idle": true,
            "activity": "idle",
            "build": { "display": "v0.1.0" }
        });
        let err_forensics = json!({ "error": "unsupported_capability" });

        let preview = build_support_preview_with_forensics(
            "wrong_genre_classification",
            Some("https://192.168.1.6:4040"),
            true,
            None,
            Some(&old_snap),
            Some(&err_forensics),
        );
        assert!(preview.hints.iter().any(|h| h.code == "ENGINE_DIAGNOSTICS_API_OUTDATED"));
        assert!(preview.hints.iter().any(|h| h.code == "FORENSICS_UNAVAILABLE"));
        assert!(!preview.planned_bundle_files.contains(&"enrichment-forensics.json".to_string()));

        let gen = generate_support_bundle_to_dir(
            &root,
            SupportBundleRequest {
                scenario_id: "wrong_genre_classification".into(),
                user_notes: None,
                contact_email: None,
                webhook_url: None,
                redact_paths: Some(true),
                consent_granted: true,
                active_engine_url: Some("https://192.168.1.6:4040".into()),
                active_engine_reachable: Some(true),
                active_engine_probe_error: None,
                engine_snapshot: Some(old_snap),
                enrichment_forensics: Some(err_forensics),
                frontend_context: None,
            },
        )
        .unwrap();
        assert!(!gen.files_included.contains(&"enrichment-forensics.json".to_string()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scenario_specific_telemetry_hints_cover_remaining_scenarios() {
        let rich_snap = json!({
            "idle": false,
            "activity": "playing",
            "runtime": { "pid": 42 },
            "doctor": { "checks": [] },
            "enrichment": {
                "runtimeState": "running",
                "curatePrepInFlight": true,
                "albumStatusCounts": { "pending": 12, "needs_review": 3 },
                "artworkQueueCount": 5,
                "recentArtworkErrors": [
                    { "entityKind": "release", "entityId": "rel-1", "attempts": 2, "lastError": "404 Not Found" }
                ],
                "recentAlbumErrors": [
                    { "releaseId": "rel-2", "attemptCount": 1, "lastError": "gemini API HTTP 429 quota exceeded" }
                ]
            },
            "libraryScan": {
                "errorCount": 2,
                "errors": [{ "path": "/music/bad.wav", "message": "invalid RIFF chunk" }]
            },
            "scanner": {
                "skippedFilesCount": 1,
                "recentSkippedFiles": [
                    { "fileName": "bad.wav", "category": "corrupt_header", "diagnosticError": "short chunk" }
                ]
            },
            "curate": {
                "musicReadOnly": true,
                "pendingJobs": 2,
                "failedJobs": 1,
                "recentFailedJobs": [{ "jobId": 9, "draftId": 3, "errorMessage": "EROFS: read-only file system" }],
                "commitQueuePending": 4,
                "commitQueueFailed": 1
            },
            "network": {
                "hasPairingToken": false,
                "tlsSanIps": ["127.0.0.1", "::1"]
            },
            "playback": {
                "activeOutput": null,
                "activity": "playing",
                "memoryArena": {
                    "retainedLockedBytes": 64 * 1024 * 1024,
                    "availableBudgetBytes": 32 * 1024 * 1024
                }
            },
            "gemini": {
                "apiKeyConfigured": false,
                "provenanceCacheCount": 0
            },
            "flightRecorderLogs": [
                "[flight] upnp_premature_stop renderer=WiiM elapsed=12s",
                "[flight] wasapi exclusive init failed: AUDCLNT_E_DEVICE_IN_USE"
            ],
            "recentLogs": []
        });

        let has_code = |scenario: &str, remote_url: Option<&str>, snap: &Value, code: &str| {
            let preview = build_support_preview_with_forensics(
                scenario,
                remote_url,
                true,
                None,
                Some(snap),
                None,
            );
            preview.hints.iter().any(|h| h.code == code)
        };

        assert!(has_code("enrichment_slow", Some("https://192.168.1.6:4040"), &rich_snap, "AUDIO_HYGIENE_GUARD_ACTIVE"));
        assert!(has_code("enrichment_slow", Some("https://192.168.1.6:4040"), &rich_snap, "ENRICHMENT_BACKLOG_OR_THROTTLED"));
        assert!(has_code("scanner_skipped_files", Some("https://192.168.1.6:4040"), &rich_snap, "SCANNER_SKIPPED_OR_CORRUPT_FILES"));
        assert!(has_code("missing_artwork", Some("https://192.168.1.6:4040"), &rich_snap, "ARTWORK_FETCH_ERRORS_DETECTED"));
        assert!(has_code("tag_commit_stuck", Some("https://192.168.1.6:4040"), &rich_snap, "MUSIC_MOUNT_READ_ONLY"));
        assert!(has_code("tag_commit_stuck", Some("https://192.168.1.6:4040"), &rich_snap, "TAG_COMMIT_FAILURES_DETECTED"));
        assert!(has_code("tag_commit_stuck", Some("https://192.168.1.6:4040"), &rich_snap, "TAG_COMMITS_QUEUED"));
        assert!(has_code("mobile_not_connecting", Some("https://192.168.1.6:4040"), &rich_snap, "MOBILE_PAIRING_TOKEN_MISSING"));
        assert!(has_code("mobile_not_connecting", Some("https://192.168.1.6:4040"), &rich_snap, "MOBILE_TLS_CERT_LOCALHOST_ONLY"));
        assert!(has_code("upnp_dropouts", Some("https://192.168.1.6:4040"), &rich_snap, "UPNP_DROPOUT_EVENTS_RECORDED"));
        assert!(has_code("ram_lock_admission_failed", Some("https://192.168.1.6:4040"), &rich_snap, "RAM_LOCK_HEADROOM_LOW"));
        assert!(has_code("gemini_provenance_failed", Some("https://192.168.1.6:4040"), &rich_snap, "GEMINI_API_KEY_NOT_CONFIGURED_ON_ENGINE"));
        assert!(has_code("gemini_provenance_failed", Some("https://192.168.1.6:4040"), &rich_snap, "GEMINI_ENRICHMENT_ERRORS"));
        assert!(has_code("wasapi_exclusive_failed", Some("https://192.168.1.6:4040"), &rich_snap, "WASAPI_NOT_APPLICABLE_ON_REMOTE_LINUX"));
        assert!(has_code("wasapi_exclusive_failed", None, &rich_snap, "WASAPI_ERRORS_RECORDED"));
        assert!(has_code("upnp_discovery_failed", Some("https://192.168.1.6:4040"), &rich_snap, "NO_ACTIVE_OUTPUT_SELECTED"));

        // Verify non-error branches: queued artwork without errors + LAN SAN IPs
        let queue_and_lan_snap = json!({
            "idle": true,
            "activity": "idle",
            "runtime": { "pid": 42 },
            "doctor": { "checks": [] },
            "enrichment": {
                "artworkQueueCount": 7,
                "recentArtworkErrors": []
            },
            "network": {
                "hasPairingToken": true,
                "tlsSanIps": ["127.0.0.1", "192.168.1.6"]
            }
        });
        assert!(has_code("missing_artwork", Some("https://192.168.1.6:4040"), &queue_and_lan_snap, "ARTWORK_QUEUE_BACKLOG"));
        assert!(has_code("mobile_not_connecting", Some("https://192.168.1.6:4040"), &queue_and_lan_snap, "MOBILE_REMOTE_NETWORK_CHECK"));
    }
}