//! Tauri-independent headless Cadence Core executable.
//! Operates without GUI, WebView, local WASAPI output, cpal, or rodio dependencies.
//!
//! Modes:
//! - Default stdio mode: `--db <path> [--engine-id ...] ...`
//! - Dragonfish container daemon mode: `--dragonfish` (reads `CADENCE_*` env vars & CLI flags)
//! - Container healthcheck: `--healthcheck [--control-port <port>]`
//! - Versioned backup / rollback: `--backup <tag>` / `--restore <tag>`
//! - Phase 9 snapshot migration: `--export-snapshot`, `--preview-import`, `--import-snapshot`, `--rollback-import`
//! - Recipe validator: `--validate-dragonfish-recipe <yaml> [--validate-dockerfile <dockerfile>]`

use cadence_core_lib::core_runtime::doctor::run_engine_doctor;
use cadence_core_lib::core_runtime::enrichment::forensics::{
    analyze_enrichment_and_genres, ForensicsQuery,
};
use cadence_core_lib::core_runtime::dragonfish::{
    post_local_core_v2_operation, probe_healthcheck_with_data_dir, resolve_env_data_dir,
    validate_dragonfish_custom_app_yaml, validate_dragonfish_dockerfile, DragonfishConfig,
    DragonfishNode, DEFAULT_CONTROL_PORT, DEFAULT_MEDIA_PORT,
};
use cadence_core_lib::core_runtime::migration::{
    export_consistent_snapshot, import_snapshot_into_core, preview_snapshot_import,
    rollback_snapshot_import, RootMapping, SnapshotImportOptions,
};
use cadence_core_lib::core_runtime::{
    HeadlessConfig, HeadlessCoreRuntime, DEFAULT_CONTAINER_HEADROOM_BYTES,
};
use cadence_core_lib::core_session::{Output, Renderer, RendererAction, RendererError};
use std::io::{self, BufRead, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn handle_unix_signal(_sig: libc::c_int) {
    SHUTDOWN_REQUESTED.store(true, Ordering::Release);
}

#[cfg(unix)]
fn install_signal_handlers() {
    unsafe {
        libc::signal(
            libc::SIGTERM,
            handle_unix_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGINT,
            handle_unix_signal as *const () as libc::sighandler_t,
        );
    }
}

#[cfg(not(unix))]
fn install_signal_handlers() {}

struct HeadlessMailboxRenderer;

impl Renderer for HeadlessMailboxRenderer {
    fn apply(&mut self, _action: &RendererAction) -> Result<(), RendererError> {
        Ok(())
    }
}

enum CliMode {
    Help,
    Version,
    Stdio(HeadlessConfig),
    Dragonfish(DragonfishConfig),
    Healthcheck {
        app_data_dir: Option<PathBuf>,
        control_port: u16,
    },
    Doctor {
        app_data_dir: PathBuf,
        control_port: u16,
    },
    AnalyzeDb {
        db_path: PathBuf,
        album_query: Option<String>,
        genre_query: Option<String>,
        release_id: Option<String>,
        limit: usize,
    },
    Backup {
        app_data_dir: PathBuf,
        tag: String,
    },
    Restore {
        app_data_dir: PathBuf,
        tag: String,
    },
    ValidateRecipe {
        recipe_path: Option<PathBuf>,
        dockerfile_path: Option<PathBuf>,
    },
    ExportSnapshot {
        source_db_path: PathBuf,
        dest_snapshot_path: PathBuf,
    },
    PreviewImport {
        snapshot_path: PathBuf,
        mappings: Vec<RootMapping>,
        verify_filesystem_case: bool,
    },
    ImportSnapshot {
        snapshot_path: PathBuf,
        core_db_path: PathBuf,
        rollback_dir: PathBuf,
        options: SnapshotImportOptions,
    },
    RollbackImport {
        core_db_path: PathBuf,
        rollback_snapshot_path: PathBuf,
    },
    FoldersList {
        app_data_dir: PathBuf,
        control_port: u16,
    },
    FoldersAdd {
        app_data_dir: PathBuf,
        control_port: u16,
        path: String,
        scan_mode: String,
        display_name: Option<String>,
        trigger_scan: bool,
    },
    FoldersRemove {
        app_data_dir: PathBuf,
        control_port: u16,
        folder_id: String,
    },
    FoldersScan {
        app_data_dir: PathBuf,
        control_port: u16,
        folder_id: Option<String>,
    },
    FoldersScanStatus {
        app_data_dir: PathBuf,
        control_port: u16,
    },
    PacerStatus {
        app_data_dir: PathBuf,
        control_port: u16,
        renderer_id: Option<String>,
    },
    PacerPreset {
        app_data_dir: PathBuf,
        control_port: u16,
        preset: String,
        renderer_id: Option<String>,
    },
}

fn env_u16(key: &str, default: u16) -> Result<u16, String> {
    match std::env::var(key) {
        Ok(val) if !val.trim().is_empty() => val
            .trim()
            .parse::<u16>()
            .map_err(|_| format!("invalid {} value '{}'", key, val)),
        _ => Ok(default),
    }
}

fn env_u64(key: &str) -> Result<Option<u64>, String> {
    match std::env::var(key) {
        Ok(val) if !val.trim().is_empty() => val
            .trim()
            .parse::<u64>()
            .map(Some)
            .map_err(|_| format!("invalid {} value '{}'", key, val)),
        _ => Ok(None),
    }
}

fn env_bool(key: &str, default: bool) -> bool {
    match std::env::var(key) {
        Ok(val) => match val.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => true,
            "0" | "false" | "no" => false,
            _ => default,
        },
        Err(_) => default,
    }
}

fn print_usage() {
    println!(
        "Cadence Headless Playback Engine\n\
         Usage:\n\
         \tcadence-headless --dragonfish [--data-dir <path>] [--music-dir <path>] [--tmp-dir <path>] [--advertised-ip <ipv4>] [--port <u16>] [--media-port <u16>] [--label <name>] [--headroom-mb <mb>]\n\
         \tcadence-headless --healthcheck [--data-dir <path>] [--port <u16>]\n\
         \tcadence-headless --doctor [--data-dir <path>] [--port <u16>]\n\
         \tcadence-headless --folders-list [--data-dir <path>] [--port <u16>]\n\
         \tcadence-headless --folders-add <path> [--scan-mode manual|startup] [--display-name <name>] [--scan] [--data-dir <path>] [--port <u16>]\n\
         \tcadence-headless --folders-remove <folder-id> [--data-dir <path>] [--port <u16>]\n\
         \tcadence-headless --folders-scan [folder-id] [--data-dir <path>] [--port <u16>]\n\
         \tcadence-headless --folders-scan-status [--data-dir <path>] [--port <u16>]\n\
         \tcadence-headless --pacer-status [--renderer-id <udn>] [--data-dir <path>] [--port <u16>]\n\
         \tcadence-headless --pacer-preset <ethernet|wifi> [--renderer-id <udn>] [--data-dir <path>] [--port <u16>]\n\
         \tcadence-headless --analyze-db <cadence.db> [--album <query>] [--genre <query>] [--release-id <id>] [--limit <n>]\n\
         \tcadence-headless --backup <tag> [--data-dir <path>] | --restore <tag> [--data-dir <path>]\n\
         \tcadence-headless --export-snapshot <src.db> <dest.db> | --preview-import ... | --import-snapshot ... | --rollback-import ...\n\
         \tcadence-headless --validate-dragonfish-recipe <yaml> [--validate-dockerfile <dockerfile>]\n\
         \tcadence-headless --db <path> [stdio flags...]\n\
         \tcadence-headless --version | --help\n\
         Note: --app-data-dir and --control-port are accepted as aliases for --data-dir and --port."
    );
}

fn parse_args() -> Result<CliMode, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(CliMode::Help);
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        return Ok(CliMode::Version);
    }

    let is_dragonfish = args.iter().any(|a| a == "--dragonfish");
    let is_healthcheck = args.iter().any(|a| a == "--healthcheck");
    let is_doctor = args.iter().any(|a| a == "--doctor");
    let is_analyze_db = args.iter().any(|a| a == "--analyze-db");
    let has_recipe = args
        .iter()
        .any(|a| a == "--validate-dragonfish-recipe" || a == "--validate-dockerfile");
    let has_backup = args.iter().any(|a| a == "--backup");
    let has_restore = args.iter().any(|a| a == "--restore");
    let has_migration = args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--export-snapshot" | "--preview-import" | "--import-snapshot" | "--rollback-import"
        )
    });

    if has_migration {
        return parse_migration_args(&args);
    }

    if args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--folders-list"
                | "--folders-add"
                | "--folders-remove"
                | "--folders-scan"
                | "--folders-scan-status"
        )
    }) {
        return parse_folder_cli_args(&args);
    }

    if args
        .iter()
        .any(|a| matches!(a.as_str(), "--pacer-status" | "--pacer-preset"))
    {
        return parse_pacer_cli_args(&args);
    }

    if has_recipe {
        let mut recipe_path: Option<PathBuf> = None;
        let mut dockerfile_path: Option<PathBuf> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--validate-dragonfish-recipe" => {
                    i += 1;
                    let val = args
                        .get(i)
                        .ok_or("missing path for --validate-dragonfish-recipe")?;
                    recipe_path = Some(PathBuf::from(val));
                }
                "--validate-dockerfile" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing path for --validate-dockerfile")?;
                    dockerfile_path = Some(PathBuf::from(val));
                }
                other => return Err(format!("unknown argument: {}", other)),
            }
            i += 1;
        }
        return Ok(CliMode::ValidateRecipe {
            recipe_path,
            dockerfile_path,
        });
    }

    if is_healthcheck {
        let mut control_port = env_u16("CADENCE_CONTROL_PORT", DEFAULT_CONTROL_PORT)?;
        let mut app_data_dir: Option<PathBuf> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--healthcheck" => {}
                "--app-data-dir" | "--data-dir" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing value for --data-dir")?;
                    app_data_dir = Some(PathBuf::from(val));
                }
                "--control-port" | "--port" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing value for --port")?;
                    control_port = val
                        .parse::<u16>()
                        .map_err(|_| "invalid --port value")?;
                }
                other => return Err(format!("unknown argument: {}", other)),
            }
            i += 1;
        }
        return Ok(CliMode::Healthcheck {
            app_data_dir,
            control_port,
        });
    }

    if is_doctor {
        let mut app_data_dir = resolve_env_data_dir(PathBuf::from("/var/lib/cadence"));
        let mut control_port = env_u16("CADENCE_CONTROL_PORT", DEFAULT_CONTROL_PORT)?;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--doctor" => {}
                "--app-data-dir" | "--data-dir" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing value for --data-dir")?;
                    app_data_dir = PathBuf::from(val);
                }
                "--control-port" | "--port" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing value for --port")?;
                    control_port = val
                        .parse::<u16>()
                        .map_err(|_| "invalid --port value")?;
                }
                other => return Err(format!("unknown argument: {}", other)),
            }
            i += 1;
        }
        return Ok(CliMode::Doctor {
            app_data_dir,
            control_port,
        });
    }

    if is_analyze_db {
        let mut db_path: Option<PathBuf> = None;
        let mut album_query: Option<String> = None;
        let mut genre_query: Option<String> = None;
        let mut release_id: Option<String> = None;
        let mut limit: usize = 10;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--analyze-db" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing path for --analyze-db")?;
                    db_path = Some(PathBuf::from(val));
                }
                "--album" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing value for --album")?;
                    album_query = Some(val.clone());
                }
                "--genre" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing value for --genre")?;
                    genre_query = Some(val.clone());
                }
                "--release-id" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing value for --release-id")?;
                    release_id = Some(val.clone());
                }
                "--limit" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing value for --limit")?;
                    limit = val.parse::<usize>().map_err(|_| "invalid --limit value")?;
                }
                other => return Err(format!("unknown argument: {}", other)),
            }
            i += 1;
        }
        let db_path = db_path.ok_or("missing path for --analyze-db")?;
        return Ok(CliMode::AnalyzeDb {
            db_path,
            album_query,
            genre_query,
            release_id,
            limit,
        });
    }

    if has_backup || has_restore {
        let mut app_data_dir = resolve_env_data_dir(PathBuf::from("/var/lib/cadence"));
        let mut backup_tag: Option<String> = None;
        let mut restore_tag: Option<String> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--app-data-dir" | "--data-dir" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing value for --data-dir")?;
                    app_data_dir = PathBuf::from(val);
                }
                "--backup" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing tag for --backup")?;
                    backup_tag = Some(val.clone());
                }
                "--restore" => {
                    i += 1;
                    let val = args.get(i).ok_or("missing tag for --restore")?;
                    restore_tag = Some(val.clone());
                }
                other => return Err(format!("unknown argument: {}", other)),
            }
            i += 1;
        }
        if let Some(tag) = backup_tag {
            return Ok(CliMode::Backup { app_data_dir, tag });
        }
        if let Some(tag) = restore_tag {
            return Ok(CliMode::Restore { app_data_dir, tag });
        }
    }

    if is_dragonfish {
        let mut cfg = DragonfishConfig::default();
        cfg.app_data_dir = resolve_env_data_dir(cfg.app_data_dir);
        if let Ok(v) = std::env::var("CADENCE_MUSIC_DIR") {
            if !v.trim().is_empty() {
                cfg.music_mount_dir = PathBuf::from(v);
            }
        }
        if let Ok(v) = std::env::var("CADENCE_TMP_DIR") {
            if !v.trim().is_empty() {
                cfg.tmp_dir = PathBuf::from(v);
            }
        }
        if let Ok(v) = std::env::var("CADENCE_ADVERTISED_IP") {
            cfg.advertised_ip = v;
        }
        if let Ok(v) = std::env::var("CADENCE_LABEL") {
            if !v.trim().is_empty() {
                cfg.label = v;
            }
        }
        for key in ["CADENCE_UPNP_RENDERER_UDN", "CADENCE_PINNED_RS130_UDN"] {
            if let Ok(v) = std::env::var(key) {
                if !v.trim().is_empty() {
                    cfg.pinned_rs130_udn = Some(v);
                    break;
                }
            }
        }
        cfg.music_read_only = env_bool("CADENCE_MUSIC_READ_ONLY", true);
        cfg.allow_loopback_for_tests = env_bool("CADENCE_ALLOW_LOOPBACK", false);
        let control_port = env_u16("CADENCE_CONTROL_PORT", DEFAULT_CONTROL_PORT)?;
        let media_port = env_u16("CADENCE_MEDIA_PORT", DEFAULT_MEDIA_PORT)?;
        cfg.control_bind_addr = SocketAddr::from(([0, 0, 0, 0], control_port));
        cfg.media_bind_addr = SocketAddr::from(([0, 0, 0, 0], media_port));
        if let Some(mb) = env_u64("CADENCE_HEADROOM_MB")? {
            cfg.headroom_bytes = mb.saturating_mul(1024 * 1024);
        }
        if let Some(mb) = env_u64("CADENCE_MIN_LOCKABLE_MB")? {
            cfg.min_lockable_bytes = mb.saturating_mul(1024 * 1024);
        }

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--dragonfish" => {}
                "--app-data-dir" | "--data-dir" => {
                    i += 1;
                    cfg.app_data_dir =
                        PathBuf::from(args.get(i).ok_or("missing --data-dir")?);
                }
                "--music-dir" => {
                    i += 1;
                    cfg.music_mount_dir =
                        PathBuf::from(args.get(i).ok_or("missing --music-dir")?);
                }
                "--tmp-dir" => {
                    i += 1;
                    cfg.tmp_dir = PathBuf::from(args.get(i).ok_or("missing --tmp-dir")?);
                }
                "--advertised-ip" => {
                    i += 1;
                    cfg.advertised_ip = args.get(i).ok_or("missing --advertised-ip")?.clone();
                }
                "--control-port" | "--port" => {
                    i += 1;
                    let p: u16 = args
                        .get(i)
                        .ok_or("missing --port")?
                        .parse()
                        .map_err(|_| "invalid --port")?;
                    cfg.control_bind_addr = SocketAddr::from(([0, 0, 0, 0], p));
                }
                "--media-port" => {
                    i += 1;
                    let p: u16 = args
                        .get(i)
                        .ok_or("missing --media-port")?
                        .parse()
                        .map_err(|_| "invalid --media-port")?;
                    cfg.media_bind_addr = SocketAddr::from(([0, 0, 0, 0], p));
                }
                "--label" => {
                    i += 1;
                    cfg.label = args.get(i).ok_or("missing --label")?.clone();
                }
                "--headroom-mb" => {
                    i += 1;
                    let mb: u64 = args
                        .get(i)
                        .ok_or("missing --headroom-mb")?
                        .parse()
                        .map_err(|_| "invalid --headroom-mb")?;
                    cfg.headroom_bytes = mb.saturating_mul(1024 * 1024);
                }
                other => return Err(format!("unknown argument: {}", other)),
            }
            i += 1;
        }

        return Ok(CliMode::Dragonfish(cfg));
    }

    // Legacy Phase 4 stdio mode
    let mut db_path: Option<PathBuf> = None;
    let mut engine_id = String::from("cadence-core");
    let mut library_id = String::from("default-library");
    let mut label = String::from("Cadence Headless Core");
    let mut output_id = String::from("upnp-renderer");
    let mut output_label = String::from("UPnP Renderer");
    let mut headroom_bytes = DEFAULT_CONTAINER_HEADROOM_BYTES;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--db" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --db")?;
                db_path = Some(PathBuf::from(val));
            }
            "--engine-id" => {
                i += 1;
                engine_id = args.get(i).ok_or("missing value for --engine-id")?.clone();
            }
            "--library-id" => {
                i += 1;
                library_id = args.get(i).ok_or("missing value for --library-id")?.clone();
            }
            "--label" => {
                i += 1;
                label = args.get(i).ok_or("missing value for --label")?.clone();
            }
            "--output-id" => {
                i += 1;
                output_id = args.get(i).ok_or("missing value for --output-id")?.clone();
            }
            "--output-label" => {
                i += 1;
                output_label = args
                    .get(i)
                    .ok_or("missing value for --output-label")?
                    .clone();
            }
            "--headroom-mb" => {
                i += 1;
                let mb: u64 = args
                    .get(i)
                    .ok_or("missing value for --headroom-mb")?
                    .parse()
                    .map_err(|_| "invalid --headroom-mb value")?;
                headroom_bytes = mb.saturating_mul(1024 * 1024);
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
        i += 1;
    }

    let db_path = db_path.ok_or("missing required --db <path> argument")?;
    Ok(CliMode::Stdio(HeadlessConfig {
        db_path,
        engine_id,
        library_id,
        label,
        output: Some(Output {
            id: output_id,
            label: output_label,
            transport: "upnp".into(),
        }),
        headroom_bytes,
    }))
}

fn parse_migration_args(args: &[String]) -> Result<CliMode, String> {
    let mut app_data_dir = PathBuf::from(
        std::env::var("CADENCE_APP_DATA_DIR").unwrap_or_else(|_| "/var/lib/cadence".into()),
    );
    let mut core_db_override: Option<PathBuf> = None;
    let mut rollback_dir_override: Option<PathBuf> = None;
    let mut export_paths: Option<(PathBuf, PathBuf)> = None;
    let mut preview_snapshot: Option<PathBuf> = None;
    let mut import_snapshot: Option<PathBuf> = None;
    let mut rollback_snapshot: Option<PathBuf> = None;
    let mut mappings: Vec<RootMapping> = Vec::new();
    let mut enforce_case_sensitive = true;
    let mut include_unmapped = false;
    let mut rollback_tag = String::from("pre-import");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--export-snapshot" => {
                let src = args
                    .get(i + 1)
                    .ok_or("missing source_db_path for --export-snapshot")?;
                let dst = args
                    .get(i + 2)
                    .ok_or("missing dest_snapshot_path for --export-snapshot")?;
                export_paths = Some((PathBuf::from(src), PathBuf::from(dst)));
                i += 2;
            }
            "--preview-import" => {
                i += 1;
                let path = args
                    .get(i)
                    .ok_or("missing snapshot_path for --preview-import")?;
                preview_snapshot = Some(PathBuf::from(path));
            }
            "--import-snapshot" => {
                i += 1;
                let path = args
                    .get(i)
                    .ok_or("missing snapshot_path for --import-snapshot")?;
                import_snapshot = Some(PathBuf::from(path));
            }
            "--rollback-import" => {
                i += 1;
                let path = args
                    .get(i)
                    .ok_or("missing rollback_snapshot_path for --rollback-import")?;
                rollback_snapshot = Some(PathBuf::from(path));
            }
            "--app-data-dir" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --app-data-dir")?;
                app_data_dir = PathBuf::from(val);
            }
            "--core-db" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --core-db")?;
                core_db_override = Some(PathBuf::from(val));
            }
            "--rollback-dir" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --rollback-dir")?;
                rollback_dir_override = Some(PathBuf::from(val));
            }
            "--map-root" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --map-root")?;
                let (win, core) = val
                    .split_once('=')
                    .ok_or("--map-root must use <windows_prefix>=<core_prefix> syntax")?;
                if win.trim().is_empty() || core.trim().is_empty() {
                    return Err("--map-root requires non-empty windows and core prefixes".into());
                }
                mappings.push(RootMapping {
                    windows_prefix: win.to_string(),
                    core_prefix: core.to_string(),
                });
            }
            "--no-case-check" => {
                enforce_case_sensitive = false;
            }
            "--include-unmapped" => {
                include_unmapped = true;
            }
            "--rollback-tag" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --rollback-tag")?;
                rollback_tag = val.clone();
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
        i += 1;
    }

    let action_count = usize::from(export_paths.is_some())
        + usize::from(preview_snapshot.is_some())
        + usize::from(import_snapshot.is_some())
        + usize::from(rollback_snapshot.is_some());
    if action_count != 1 {
        return Err("specify exactly one of --export-snapshot, --preview-import, --import-snapshot, or --rollback-import".into());
    }

    if let Some((source_db_path, dest_snapshot_path)) = export_paths {
        return Ok(CliMode::ExportSnapshot {
            source_db_path,
            dest_snapshot_path,
        });
    }
    if let Some(snapshot_path) = preview_snapshot {
        return Ok(CliMode::PreviewImport {
            snapshot_path,
            mappings,
            verify_filesystem_case: enforce_case_sensitive,
        });
    }

    let core_db_path = core_db_override.unwrap_or_else(|| app_data_dir.join("cadence.db"));
    let rollback_dir = rollback_dir_override
        .unwrap_or_else(|| app_data_dir.join("backups").join("imports"));

    if let Some(snapshot_path) = import_snapshot {
        return Ok(CliMode::ImportSnapshot {
            snapshot_path,
            core_db_path,
            rollback_dir,
            options: SnapshotImportOptions {
                mappings,
                enforce_case_sensitive,
                include_unmapped,
                rollback_tag,
            },
        });
    }
    if let Some(rollback_snapshot_path) = rollback_snapshot {
        return Ok(CliMode::RollbackImport {
            core_db_path,
            rollback_snapshot_path,
        });
    }

    Err("invalid migration arguments".into())
}

fn main() {
    cadence_core_lib::diagnostics::init_from_env();
    let mode = match parse_args() {
        Ok(m) => m,
        Err(err) => {
            eprintln!("[cadence-headless] argument error: {}", err);
            std::process::exit(2);
        }
    };

    match mode {
        CliMode::Help => {
            print_usage();
        }
        CliMode::Version => {
            println!("cadence-headless {}", env!("CADENCE_BUILD_DISPLAY"));
        }
        CliMode::ValidateRecipe {
            recipe_path,
            dockerfile_path,
        } => {
            if let Some(path) = recipe_path {
                let text = match std::fs::read_to_string(&path) {
                    Ok(t) => t,
                    Err(e) => {
                        eprintln!(
                            "[cadence-headless] failed to read {}: {}",
                            path.display(),
                            e
                        );
                        std::process::exit(1);
                    }
                };
                if let Err(err) = validate_dragonfish_custom_app_yaml(&text) {
                    eprintln!("[cadence-headless] {}", err.user_message());
                    std::process::exit(1);
                }
            }
            if let Some(path) = dockerfile_path {
                let text = match std::fs::read_to_string(&path) {
                    Ok(t) => t,
                    Err(e) => {
                        eprintln!(
                            "[cadence-headless] failed to read {}: {}",
                            path.display(),
                            e
                        );
                        std::process::exit(1);
                    }
                };
                if let Err(err) = validate_dragonfish_dockerfile(&text) {
                    eprintln!("[cadence-headless] {}", err.user_message());
                    std::process::exit(1);
                }
            }
            println!("dragonfish recipe validation ok");
        }
        CliMode::Healthcheck {
            app_data_dir,
            control_port,
        } => {
            if let Err(err) = probe_healthcheck_with_data_dir(control_port, app_data_dir.as_deref()) {
                eprintln!("[cadence-headless] healthcheck failed: {}", err);
                std::process::exit(1);
            }
            println!("ok");
        }
        CliMode::Doctor {
            app_data_dir,
            control_port,
        } => {
            let report = run_engine_doctor(&app_data_dir, control_port);
            println!("{}", report.format_text());
            if !report.is_healthy() {
                std::process::exit(1);
            }
        }
        CliMode::FoldersList {
            app_data_dir,
            control_port,
        } => {
            run_local_folder_op(&app_data_dir, control_port, "folders.list", serde_json::json!({}));
        }
        CliMode::FoldersAdd {
            app_data_dir,
            control_port,
            path,
            scan_mode,
            display_name,
            trigger_scan,
        } => {
            let mut extra = serde_json::json!({
                "path": path,
                "scanMode": scan_mode,
            });
            if let Some(name) = display_name {
                extra["displayName"] = serde_json::json!(name);
            }
            match post_local_core_v2_operation(&app_data_dir, control_port, "folders.add", extra) {
                Ok(added) => {
                    if trigger_scan {
                        let folder_id = added["id"].as_str().map(str::to_string);
                        let scan_extra = match folder_id {
                            Some(id) => serde_json::json!({ "folderId": id }),
                            None => serde_json::json!({}),
                        };
                        match post_local_core_v2_operation(
                            &app_data_dir,
                            control_port,
                            "folders.scan",
                            scan_extra,
                        ) {
                            Ok(scan) => print_json_and_exit(&serde_json::json!({
                                "folder": added,
                                "scan": scan,
                            })),
                            Err(err) => {
                                eprintln!("[cadence-headless] folders.scan failed: {}", err);
                                std::process::exit(1);
                            }
                        }
                    } else {
                        print_json_and_exit(&added);
                    }
                }
                Err(err) => {
                    eprintln!("[cadence-headless] folders.add failed: {}", err);
                    std::process::exit(1);
                }
            }
        }
        CliMode::FoldersRemove {
            app_data_dir,
            control_port,
            folder_id,
        } => {
            run_local_folder_op(
                &app_data_dir,
                control_port,
                "folders.remove",
                serde_json::json!({ "folderId": folder_id }),
            );
        }
        CliMode::FoldersScan {
            app_data_dir,
            control_port,
            folder_id,
        } => {
            let extra = match folder_id {
                Some(id) => serde_json::json!({ "folderId": id }),
                None => serde_json::json!({}),
            };
            run_local_folder_op(&app_data_dir, control_port, "folders.scan", extra);
        }
        CliMode::FoldersScanStatus {
            app_data_dir,
            control_port,
        } => {
            run_local_folder_op(
                &app_data_dir,
                control_port,
                "folders.scan.status",
                serde_json::json!({}),
            );
        }
        CliMode::PacerStatus {
            app_data_dir,
            control_port,
            renderer_id,
        } => {
            if let Err(err) = run_local_pacer_cli(&app_data_dir, control_port, renderer_id, None) {
                eprintln!("[cadence-headless] pacer-status failed: {}", err);
                std::process::exit(1);
            }
        }
        CliMode::PacerPreset {
            app_data_dir,
            control_port,
            preset,
            renderer_id,
        } => {
            if let Err(err) =
                run_local_pacer_cli(&app_data_dir, control_port, renderer_id, Some(&preset))
            {
                eprintln!("[cadence-headless] pacer-preset failed: {}", err);
                std::process::exit(1);
            }
        }
        CliMode::AnalyzeDb {
            db_path,
            album_query,
            genre_query,
            release_id,
            limit,
        } => {
            let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let conn = match rusqlite::Connection::open_with_flags(&db_path, flags) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!(
                        "[cadence-headless] failed to open {} read-only: {}",
                        db_path.display(),
                        err
                    );
                    std::process::exit(1);
                }
            };
            match analyze_enrichment_and_genres(
                &conn,
                &ForensicsQuery {
                    album_query,
                    genre_query,
                    release_id,
                    limit: Some(limit),
                },
            ) {
                Ok(report) => match serde_json::to_string_pretty(&report) {
                    Ok(json) => println!("{}", json),
                    Err(err) => {
                        eprintln!("[cadence-headless] failed to serialize report: {}", err);
                        std::process::exit(1);
                    }
                },
                Err(err) => {
                    eprintln!("[cadence-headless] analyze-db failed: {}", err);
                    std::process::exit(1);
                }
            }
        }
        CliMode::Backup { app_data_dir, tag } => {
            match DragonfishNode::create_versioned_backup_offline(
                &app_data_dir,
                env!("CARGO_PKG_VERSION"),
                &tag,
            ) {
                Ok(dir) => println!("backup created: {}", dir.display()),
                Err(err) => {
                    eprintln!("[cadence-headless] backup failed: {}", err.user_message());
                    std::process::exit(1);
                }
            }
        }
        CliMode::Restore { app_data_dir, tag } => {
            match DragonfishNode::restore_versioned_backup(&app_data_dir, &tag) {
                Ok(manifest) => println!(
                    "backup restored: tag={} appVersion={} schemaVersion={}",
                    manifest.tag, manifest.app_version, manifest.schema_version
                ),
                Err(err) => {
                    eprintln!("[cadence-headless] restore failed: {}", err.user_message());
                    std::process::exit(1);
                }
            }
        }
        CliMode::ExportSnapshot {
            source_db_path,
            dest_snapshot_path,
        } => {
            if let Err(err) = export_consistent_snapshot(&source_db_path, &dest_snapshot_path) {
                eprintln!("[cadence-headless] export-snapshot failed: {}", err);
                std::process::exit(1);
            }
            println!(
                "snapshot exported: {}",
                dest_snapshot_path.display()
            );
        }
        CliMode::PreviewImport {
            snapshot_path,
            mappings,
            verify_filesystem_case,
        } => {
            match preview_snapshot_import(&snapshot_path, &mappings, verify_filesystem_case) {
                Ok(preview) => match serde_json::to_string_pretty(&preview) {
                    Ok(json) => println!("{}", json),
                    Err(err) => {
                        eprintln!("[cadence-headless] failed to serialize preview: {}", err);
                        std::process::exit(1);
                    }
                },
                Err(err) => {
                    eprintln!("[cadence-headless] preview-import failed: {}", err);
                    std::process::exit(1);
                }
            }
        }
        CliMode::ImportSnapshot {
            snapshot_path,
            core_db_path,
            rollback_dir,
            options,
        } => {
            match import_snapshot_into_core(&snapshot_path, &core_db_path, &rollback_dir, options) {
                Ok(result) => match serde_json::to_string_pretty(&result) {
                    Ok(json) => println!("{}", json),
                    Err(err) => {
                        eprintln!("[cadence-headless] failed to serialize import result: {}", err);
                        std::process::exit(1);
                    }
                },
                Err(err) => {
                    eprintln!("[cadence-headless] import-snapshot failed: {}", err);
                    std::process::exit(1);
                }
            }
        }
        CliMode::RollbackImport {
            core_db_path,
            rollback_snapshot_path,
        } => {
            if let Err(err) = rollback_snapshot_import(&core_db_path, &rollback_snapshot_path) {
                eprintln!("[cadence-headless] rollback-import failed: {}", err);
                std::process::exit(1);
            }
            println!(
                "import rolled back: {} <- {}",
                core_db_path.display(),
                rollback_snapshot_path.display()
            );
        }
        CliMode::Dragonfish(cfg) => {
            install_signal_handlers();
            let mut node = match DragonfishNode::bootstrap(cfg) {
                Ok(n) => n,
                Err(err) => {
                    eprintln!(
                        "[cadence-headless] dragonfish readiness failed: {}",
                        err.user_message()
                    );
                    std::process::exit(1);
                }
            };
            println!(
                "[cadence-headless] dragonfish ready engineId={} libraryId={} advertisedIp={} control={} media={} tlsSha256={}",
                node.identity().engine_id,
                node.identity().library_id,
                node.advertised_ip(),
                node.control_listen_addr(),
                node.media_listen_addr(),
                node.tls_certificate().sha256_fingerprint
            );
            while !SHUTDOWN_REQUESTED.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(200));
            }
            if let Err(err) = node.shutdown() {
                eprintln!(
                    "[cadence-headless] dragonfish shutdown error: {}",
                    err.user_message()
                );
                std::process::exit(1);
            }
        }
        CliMode::Stdio(config) => {
            let mut runtime = match HeadlessCoreRuntime::open(config, HeadlessMailboxRenderer) {
                Ok(rt) => rt,
                Err(err) => {
                    eprintln!("[cadence-headless] failed to open runtime: {:?}", err);
                    std::process::exit(1);
                }
            };

            let stdin = io::stdin();
            let mut stdout = io::stdout();
            for line_res in stdin.lock().lines() {
                let Ok(line) = line_res else { break };
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let response = runtime.request(trimmed.as_bytes());
                if let Ok(serialized) = serde_json::to_string(&response) {
                    let _ = writeln!(stdout, "{}", serialized);
                    let _ = stdout.flush();
                }
            }

            if let Err(err) = runtime.shutdown() {
                eprintln!("[cadence-headless] shutdown error: {:?}", err);
                std::process::exit(1);
            }
        }
    }
}

fn default_cli_data_dir() -> PathBuf {
    #[cfg(windows)]
    let fallback = std::env::var("LOCALAPPDATA")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| PathBuf::from(s).join("CadenceEngine"))
        .unwrap_or_else(|| PathBuf::from(".cadence-engine"));
    #[cfg(not(windows))]
    let fallback = PathBuf::from("/var/lib/cadence");
    resolve_env_data_dir(fallback)
}

fn parse_folder_cli_args(args: &[String]) -> Result<CliMode, String> {
    let mut app_data_dir = default_cli_data_dir();
    let mut control_port = env_u16("CADENCE_CONTROL_PORT", DEFAULT_CONTROL_PORT)?;
    let mut mode: Option<&str> = None;
    let mut add_path: Option<String> = None;
    let mut remove_id: Option<String> = None;
    let mut scan_id: Option<String> = None;
    let mut scan_mode = String::from("manual");
    let mut display_name: Option<String> = None;
    let mut trigger_scan = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--folders-list" | "--folders-scan-status" => {
                if mode.is_some() {
                    return Err("conflicting folder subcommands".into());
                }
                mode = Some(args[i].as_str());
            }
            "--folders-add" => {
                if mode.is_some() {
                    return Err("conflicting folder subcommands".into());
                }
                mode = Some("--folders-add");
                i += 1;
                let val = args.get(i).ok_or("missing path for --folders-add")?;
                add_path = Some(val.clone());
            }
            "--folders-remove" => {
                if mode.is_some() {
                    return Err("conflicting folder subcommands".into());
                }
                mode = Some("--folders-remove");
                i += 1;
                let val = args.get(i).ok_or("missing folder id for --folders-remove")?;
                remove_id = Some(val.clone());
            }
            "--folders-scan" => {
                if mode.is_some() {
                    return Err("conflicting folder subcommands".into());
                }
                mode = Some("--folders-scan");
                if let Some(next) = args.get(i + 1) {
                    if !next.starts_with("--") {
                        scan_id = Some(next.clone());
                        i += 1;
                    }
                }
            }
            "--scan-mode" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --scan-mode")?;
                if !matches!(val.as_str(), "manual" | "startup") {
                    return Err("supported --scan-mode values: manual or startup".into());
                }
                scan_mode = val.clone();
            }
            "--display-name" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --display-name")?;
                display_name = Some(val.clone());
            }
            "--scan" => {
                trigger_scan = true;
            }
            "--app-data-dir" | "--data-dir" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --data-dir")?;
                app_data_dir = PathBuf::from(val);
            }
            "--control-port" | "--port" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --port")?;
                control_port = val
                    .parse::<u16>()
                    .map_err(|_| "invalid --port value")?;
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
        i += 1;
    }

    match mode {
        Some("--folders-list") => Ok(CliMode::FoldersList {
            app_data_dir,
            control_port,
        }),
        Some("--folders-add") => Ok(CliMode::FoldersAdd {
            app_data_dir,
            control_port,
            path: add_path.ok_or("missing path for --folders-add")?,
            scan_mode,
            display_name,
            trigger_scan,
        }),
        Some("--folders-remove") => Ok(CliMode::FoldersRemove {
            app_data_dir,
            control_port,
            folder_id: remove_id.ok_or("missing folder id for --folders-remove")?,
        }),
        Some("--folders-scan") => Ok(CliMode::FoldersScan {
            app_data_dir,
            control_port,
            folder_id: scan_id,
        }),
        Some("--folders-scan-status") => Ok(CliMode::FoldersScanStatus {
            app_data_dir,
            control_port,
        }),
        _ => Err("missing folder command".into()),
    }
}

fn print_json_and_exit(value: &serde_json::Value) {
    match serde_json::to_string_pretty(value) {
        Ok(text) => println!("{}", text),
        Err(err) => {
            eprintln!("[cadence-headless] failed to serialize response: {}", err);
            std::process::exit(1);
        }
    }
}

fn run_local_folder_op(
    app_data_dir: &PathBuf,
    control_port: u16,
    operation: &str,
    extra: serde_json::Value,
) {
    match post_local_core_v2_operation(app_data_dir, control_port, operation, extra) {
        Ok(data) => print_json_and_exit(&data),
        Err(err) => {
            eprintln!("[cadence-headless] {} failed: {}", operation, err);
            std::process::exit(1);
        }
    }
}

fn parse_pacer_cli_args(args: &[String]) -> Result<CliMode, String> {
    let mut app_data_dir = default_cli_data_dir();
    let mut control_port = env_u16("CADENCE_CONTROL_PORT", DEFAULT_CONTROL_PORT)?;
    let mut mode: Option<&str> = None;
    let mut preset: Option<String> = None;
    let mut renderer_id: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--pacer-status" => {
                if mode.is_some() {
                    return Err("conflicting pacer subcommands".into());
                }
                mode = Some("--pacer-status");
            }
            "--pacer-preset" => {
                if mode.is_some() {
                    return Err("conflicting pacer subcommands".into());
                }
                mode = Some("--pacer-preset");
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or("missing preset for --pacer-preset (expected ethernet or wifi)")?
                    .trim()
                    .to_ascii_lowercase();
                let normalized = match raw.as_str() {
                    "ethernet" | "wired" => "ethernet",
                    "wifi" | "wi-fi" | "wireless" => "wifi",
                    _ => return Err("supported --pacer-preset values: ethernet or wifi".into()),
                };
                preset = Some(normalized.to_string());
            }
            "--renderer-id" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --renderer-id")?;
                if val.trim().is_empty() {
                    return Err("--renderer-id cannot be empty".into());
                }
                renderer_id = Some(val.trim().to_string());
            }
            "--app-data-dir" | "--data-dir" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --data-dir")?;
                app_data_dir = PathBuf::from(val);
            }
            "--control-port" | "--port" => {
                i += 1;
                let val = args.get(i).ok_or("missing value for --port")?;
                control_port = val
                    .parse::<u16>()
                    .map_err(|_| "invalid --port value")?;
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
        i += 1;
    }

    match mode {
        Some("--pacer-status") => Ok(CliMode::PacerStatus {
            app_data_dir,
            control_port,
            renderer_id,
        }),
        Some("--pacer-preset") => Ok(CliMode::PacerPreset {
            app_data_dir,
            control_port,
            preset: preset.ok_or("missing preset for --pacer-preset")?,
            renderer_id,
        }),
        _ => Err("missing pacer command".into()),
    }
}

fn resolve_active_upnp_renderer_id(
    app_data_dir: &PathBuf,
    control_port: u16,
    explicit_id: Option<String>,
) -> Result<String, String> {
    if let Some(id) = explicit_id {
        return Ok(id);
    }
    let snap = post_local_core_v2_operation(
        app_data_dir,
        control_port,
        "session.snapshot",
        serde_json::json!({}),
    )?;
    let output = &snap["output"];
    let id = output["id"].as_str().unwrap_or_default().trim();
    let transport = output["transport"].as_str().unwrap_or_default().trim();
    if id.is_empty() || id == "upnp-unselected" || transport != "upnp" {
        return Err(
            "no active UPnP renderer is selected on this engine; select one in Mobile Remote or pass --renderer-id <udn>"
                .into(),
        );
    }
    Ok(id.to_string())
}

fn classify_pacing_preset(settings: &serde_json::Value) -> &'static str {
    let saved = &settings["savedConfig"];
    if saved == &settings["wiredRecommendation"] {
        "ethernet"
    } else if saved == &settings["wifiRecommendation"] {
        "wifi"
    } else {
        "custom"
    }
}

fn run_local_pacer_cli(
    app_data_dir: &PathBuf,
    control_port: u16,
    explicit_renderer_id: Option<String>,
    apply_preset: Option<&str>,
) -> Result<(), String> {
    let renderer_id =
        resolve_active_upnp_renderer_id(app_data_dir, control_port, explicit_renderer_id)?;
    let current = post_local_core_v2_operation(
        app_data_dir,
        control_port,
        "renderer.pacing.get",
        serde_json::json!({ "rendererId": renderer_id }),
    )?;
    if let Some(target_preset) = apply_preset {
        let target_cfg = match target_preset {
            "ethernet" => current["wiredRecommendation"].clone(),
            "wifi" => current["wifiRecommendation"].clone(),
            other => return Err(format!("unsupported preset '{}'", other)),
        };
        if target_cfg.is_null() {
            return Err("engine did not return pacing recommendation values".into());
        }
        let saved = post_local_core_v2_operation(
            app_data_dir,
            control_port,
            "renderer.pacing.save",
            serde_json::json!({
                "rendererId": renderer_id,
                "config": target_cfg,
            }),
        )?;
        print_json_and_exit(&serde_json::json!({
            "rendererId": saved["rendererId"].as_str().unwrap_or(&renderer_id),
            "activePreset": target_preset,
            "savedConfig": saved["savedConfig"],
            "applyStatus": saved["applyStatus"],
        }));
    } else {
        let active_preset = classify_pacing_preset(&current);
        print_json_and_exit(&serde_json::json!({
            "rendererId": current["rendererId"],
            "activePreset": active_preset,
            "savedConfig": current["savedConfig"],
            "wiredRecommendation": current["wiredRecommendation"],
            "wifiRecommendation": current["wifiRecommendation"],
        }));
    }
    Ok(())
}