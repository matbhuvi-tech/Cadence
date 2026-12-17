//! Deterministic SQLite lock & contention simulation tests (Issue #89).
//!
//! Verifies:
//! 1. Concurrent read-then-write transactions use `BEGIN IMMEDIATE` and do not fail with
//!    `SQLITE_BUSY_SNAPSHOT`.
//! 2. Interactive Curate requests (`ensure_schema` / `list_active_jobs`) do not stall on
//!    `PRAGMA wal_checkpoint(TRUNCATE)` when a concurrent reader holds a WAL snapshot, and
//!    idle `prune_orphaned_journals` uses a non-blocking `PASSIVE` checkpoint.
//! 3. Under a sustained external `BEGIN IMMEDIATE` write lock, the control listener stays
//!    responsive: `artwork.changes` succeeds (read-only), `playback.control` does not wait
//!    on SQLite (`0 ms` timeout on `record_activity`), interactive writes fail fast within
//!    the `250 ms` timeout, and `GET /healthz` responds quickly instead of timing out.
//! 4. Dedicated background worker connections (`AppDb::open_dedicated`) do not block the
//!    interactive connection's Rust mutex while waiting inside SQLite's busy handler.

use cadence_core_lib::core_runtime::curate::{
    ensure_schema as ensure_curate_schema, list_active_jobs, prune_orphaned_journals, save_draft,
    CurateDraftInput, CurateFieldChange,
};
use cadence_core_lib::core_runtime::dragonfish::{
    DragonfishConfig, DragonfishNode, DRAGONFISH_SCHEMA_VERSION,
};
use cadence_core_lib::core_runtime::enrichment::schema::{
    ensure_schema as ensure_enrichment_schema, lock_album_file_tags, unlock_album_for_enrichment,
};
use cadence_core_lib::core_runtime::{
    CgroupMemoryLimits, HostMemoryLimits, MemoryLocker, PlatformLimits, PlatformProbe,
};
use cadence_core_lib::db::AppDb;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

struct FakeLocker {
    locked_bytes: AtomicUsize,
}

impl FakeLocker {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            locked_bytes: AtomicUsize::new(0),
        })
    }
}

impl MemoryLocker for FakeLocker {
    fn lock_and_prefault(&self, data: &mut [u8]) -> bool {
        for page in data.chunks_mut(4096) {
            std::hint::black_box(&mut page[0]);
        }
        self.locked_bytes.fetch_add(data.len(), Ordering::SeqCst);
        true
    }

    fn unlock(&self, data: &[u8]) {
        self.locked_bytes.fetch_sub(data.len(), Ordering::SeqCst);
    }
}

#[derive(Clone)]
struct GenerousProbe;

impl PlatformProbe for GenerousProbe {
    fn query_limits(&self) -> PlatformLimits {
        PlatformLimits {
            cgroup: CgroupMemoryLimits {
                max_bytes: Some(2 * 1024 * 1024 * 1024),
                high_bytes: Some(1792 * 1024 * 1024),
                current_bytes: Some(64 * 1024 * 1024),
            },
            host: HostMemoryLimits {
                total_bytes: 64 * 1024 * 1024 * 1024,
                available_bytes: 16 * 1024 * 1024 * 1024,
                zfs_arc_reclaimable_bytes: 16 * 1024 * 1024 * 1024,
            },
            rlimit_memlock_bytes: Some(256 * 1024 * 1024),
            cap_ipc_lock: true,
        }
    }
}

fn normalize_test_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{}", rest));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

struct TempTestDir {
    root: PathBuf,
}

impl TempTestDir {
    fn new(label: &str) -> Self {
        let raw = std::env::temp_dir().join(format!(
            "cadence_sqlite_contention_{}_{}_{}",
            label,
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&raw).expect("create temp dir");
        let root = normalize_test_path(std::fs::canonicalize(&raw).unwrap_or(raw));
        Self { root }
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn http_get_json(addr: SocketAddr, path: &str) -> (u16, Value, Duration) {
    let start = Instant::now();
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        path, addr
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let elapsed = start.elapsed();
    let (hdr, body) = raw.split_once("\r\n\r\n").expect("http response split");
    let status = hdr
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);
    let parsed: Value = serde_json::from_str(body).unwrap_or_else(|_| json!({ "raw": body }));
    (status, parsed, elapsed)
}

fn http_post_json(
    app_data: &Path,
    addr: SocketAddr,
    path: &str,
    payload: &Value,
) -> (u16, Value, Duration) {
    let start = Instant::now();
    let pairing_token = std::fs::read_to_string(app_data.join("pairing-token")).unwrap();
    let body_bytes = serde_json::to_vec(payload).unwrap();
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let req = format!(
        "POST {} HTTP/1.1\r\nx-cadence-token: {pairing_token}\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        path,
        addr,
        body_bytes.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    stream.write_all(&body_bytes).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let elapsed = start.elapsed();
    let (hdr, body) = raw.split_once("\r\n\r\n").expect("http response split");
    let status = hdr
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);
    let parsed: Value = serde_json::from_str(body).unwrap_or_else(|_| json!({ "raw": body }));
    (status, parsed, elapsed)
}

#[test]
fn concurrent_read_then_write_immediate_avoids_busy_snapshot() {
    let dir = TempTestDir::new("immediate_tx");
    let db_path = dir.root.join("cadence.db");
    let db = AppDb::new(db_path.clone()).expect("init db");
    ensure_curate_schema(&db).expect("curate schema");
    {
        let conn = db.conn.lock();
        ensure_enrichment_schema(&conn).expect("enrichment schema");
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp)
             VALUES('m1','Root',?1,'local','native',CURRENT_TIMESTAMP)",
            params![dir.root.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at)
             VALUES('rel1','Album 1',?1,'Album 1','Artist',CURRENT_TIMESTAMP)",
            params![dir.root.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,created_at)
             VALUES('trk1','rel1','m1',?1,'Album 1',?2,'t1.flac',100,1,'Song 1','Artist','Album 1',1,1,180.0,'FLAC',CURRENT_TIMESTAMP)",
            params![dir.root.to_string_lossy(), dir.root.join("t1.flac").to_string_lossy()],
        )
        .unwrap();
    }

    let rounds = 20;
    let barrier = Arc::new(Barrier::new(2));

    let p1 = db_path.clone();
    let b1 = Arc::clone(&barrier);
    let t1 = std::thread::spawn(move || {
        let db1 = AppDb::open_dedicated(&p1).expect("open dedicated 1");
        for i in 0..rounds {
            b1.wait();
            let res = save_draft(
                &db1,
                CurateDraftInput {
                    draft_id: format!("draft-{i}"),
                    track_id: "trk1".into(),
                    expected_revision: Some(0),
                    updated_by: "test-1".into(),
                    changes: vec![CurateFieldChange {
                        field: "title".into(),
                        before: "Song 1".into(),
                        after: format!("Song 1 v{i}"),
                    }],
                },
            );
            assert!(
                res.is_ok(),
                "save_draft round {i} failed under contention: {res:?}"
            );
        }
    });

    let p2 = db_path.clone();
    let b2 = Arc::clone(&barrier);
    let t2 = std::thread::spawn(move || {
        let db2 = AppDb::open_dedicated(&p2).expect("open dedicated 2");
        for i in 0..rounds {
            b2.wait();
            let mut conn = db2.conn.lock();
            let res = if i % 2 == 0 {
                lock_album_file_tags(&mut conn, "rel1")
            } else {
                unlock_album_for_enrichment(&mut conn, "rel1")
            };
            assert!(
                res.is_ok(),
                "enrichment lock/unlock round {i} failed under contention: {res:?}"
            );
        }
    });

    t1.join().expect("thread 1");
    t2.join().expect("thread 2");
}

#[test]
fn curate_request_path_does_not_stall_on_wal_truncate_checkpoint() {
    let dir = TempTestDir::new("curate_checkpoint");
    let db_path = dir.root.join("cadence.db");
    let db = AppDb::new(db_path.clone()).expect("init db");
    ensure_curate_schema(&db).expect("curate schema");

    // Seed an orphaned journal BLOB (no matching active job in remote_curate_jobs).
    {
        let conn = db.conn.lock();
        conn.execute(
            "INSERT INTO remote_curate_journal(job_id, original_bytes, result_bytes)
             VALUES('orphan_job_1', X'DEADBEEF', X'CAFEBABE')",
            [],
        )
        .unwrap();
    }

    // Hold an active WAL read snapshot on a second connection.
    // A `PRAGMA wal_checkpoint(TRUNCATE)` on `db` would block for the full 5s busy_timeout.
    let reader = Connection::open(&db_path).expect("open reader");
    reader.execute_batch("BEGIN DEFERRED;").unwrap();
    let _cnt: i64 = reader
        .query_row("SELECT COUNT(*) FROM remote_curate_jobs", [], |r| r.get(0))
        .unwrap();

    // 1. Interactive request path (`ensure_schema` + `list_active_jobs`) must not stall or prune.
    let start = Instant::now();
    ensure_curate_schema(&db).expect("ensure_schema");
    let jobs = list_active_jobs(&db).expect("list_active_jobs");
    let interactive_elapsed = start.elapsed();
    assert!(jobs.is_empty());
    assert!(
        interactive_elapsed < Duration::from_millis(500),
        "interactive curate request stalled for {interactive_elapsed:?} under active reader"
    );

    // 2. Idle maintenance helper (`prune_orphaned_journals`) uses PASSIVE checkpoint so it
    //    reclaims the orphaned row without blocking on the active reader.
    let prune_start = Instant::now();
    let pruned = prune_orphaned_journals(&db).expect("prune_orphaned_journals");
    let prune_elapsed = prune_start.elapsed();
    assert_eq!(pruned, 1);
    assert!(
        prune_elapsed < Duration::from_millis(500),
        "prune_orphaned_journals stalled for {prune_elapsed:?} under active reader"
    );

    reader.execute_batch("ROLLBACK;").unwrap();
}

#[test]
fn control_listener_stays_responsive_under_sustained_sqlite_write_lock() {
    let dir = TempTestDir::new("control_listener_lock");
    let app_data_dir = dir.root.join("var_lib_cadence");
    let music_dir = dir.root.join("music_ro");
    let tmp_dir = dir.root.join("tmp");
    std::fs::create_dir_all(&app_data_dir).unwrap();
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let track_file = music_dir.join("sample.flac");
    std::fs::write(&track_file, vec![0u8; 4096]).unwrap();

    let cfg = DragonfishConfig {
        app_data_dir: app_data_dir.clone(),
        music_mount_dir: music_dir.clone(),
        tmp_dir,
        music_read_only: true,
        expected_uid: 568,
        expected_gid: 568,
        advertised_ip: "127.0.0.1".into(),
        allow_loopback_for_tests: true,
        control_bind_addr: "127.0.0.1:0".parse().unwrap(),
        media_bind_addr: "127.0.0.1:0".parse().unwrap(),
        label: "SQLite Contention Test Core".into(),
        pinned_rs130_udn: None,
        headroom_bytes: 64 * 1024 * 1024,
        min_lockable_bytes: 64 * 1024 * 1024,
        app_version: "0.1.0".into(),
        schema_version: DRAGONFISH_SCHEMA_VERSION,
    };

    let mut node = DragonfishNode::bootstrap_with_platform(cfg, GenerousProbe, FakeLocker::new())
        .expect("start loopback DragonfishNode");
    node.seed_track_for_test("trk_lock_1", "Contention Song", &track_file, 180.0)
        .expect("seed track");

    let addr = node.control_listen_addr();
    let engine_id = node.identity().engine_id.clone();
    let library_id = node.identity().library_id.clone();

    // Acquire and hold a competing SQLite write lock from an external connection.
    let db_path = app_data_dir.join("cadence.db");
    let blocker = Connection::open(&db_path).expect("open blocker");
    blocker.execute_batch("BEGIN IMMEDIATE;").unwrap();

    // 1. Browsing poll (`artwork.changes`) must succeed immediately (100% read-only under WAL).
    let (status, body, elapsed) = http_post_json(
        &app_data_dir,
        addr,
        "/v1/core",
        &json!({
            "protocolVersion": 2,
            "engineId": engine_id,
            "libraryId": library_id,
            "operation": "artwork.changes",
            "after": 0,
            "limit": 32
        }),
    );
    assert_eq!(status, 200);
    assert_eq!(body["ok"], json!(true), "artwork.changes failed under write lock: {body}");
    assert!(
        elapsed < Duration::from_millis(500),
        "artwork.changes took {elapsed:?} under write lock"
    );

    // 2. Playback control must not wait on SQLite (`record_activity` uses 0 ms timeout).
    let (status, _body, play_elapsed) = http_post_json(
        &app_data_dir,
        addr,
        "/v1/core",
        &json!({
            "protocolVersion": 1,
            "engineId": engine_id,
            "libraryId": library_id,
            "operation": "playback.control",
            "action": "play"
        }),
    );
    assert_eq!(status, 200);
    assert!(
        play_elapsed < Duration::from_millis(500),
        "playback.control stalled for {play_elapsed:?} under write lock"
    );

    // 3. Interactive SQLite write (`playlists.create`) must fail fast (~250 ms), never 5 s.
    let (status, write_body, write_elapsed) = http_post_json(
        &app_data_dir,
        addr,
        "/v1/core",
        &json!({
            "protocolVersion": 2,
            "engineId": engine_id,
            "libraryId": library_id,
            "operation": "playlists.create",
            "title": "Blocked Playlist"
        }),
    );
    assert_eq!(status, 200);
    assert_eq!(
        write_body["ok"],
        json!(false),
        "expected playlists.create to fail while write lock is held: {write_body}"
    );
    assert!(
        write_elapsed < Duration::from_millis(1200),
        "interactive write stalled for {write_elapsed:?} (expected ~250 ms fast-fail, not 5 s)"
    );

    // 4. Health check right after must succeed quickly.
    let (status, health, health_elapsed) = http_get_json(addr, "/healthz");
    assert_eq!(status, 200);
    assert_eq!(health["ready"], json!(true));
    assert!(
        health_elapsed < Duration::from_millis(500),
        "/healthz took {health_elapsed:?}"
    );

    // Release the competing write lock and confirm interactive writes immediately recover.
    blocker.execute_batch("ROLLBACK;").unwrap();
    drop(blocker);

    let (status, ok_body, _) = http_post_json(
        &app_data_dir,
        addr,
        "/v1/core",
        &json!({
            "protocolVersion": 2,
            "engineId": engine_id,
            "libraryId": library_id,
            "operation": "playlists.create",
            "title": "Recovered Playlist"
        }),
    );
    assert_eq!(status, 200);
    assert_eq!(
        ok_body["ok"],
        json!(true),
        "playlists.create did not recover after write lock release: {ok_body}"
    );

    node.shutdown().expect("shutdown node");
}

#[test]
fn dedicated_worker_connection_does_not_block_interactive_reads() {
    let dir = TempTestDir::new("dedicated_worker_conn");
    let db_path = dir.root.join("cadence.db");
    let interactive_db = AppDb::new(db_path.clone()).expect("open interactive db");
    let worker_db = AppDb::open_dedicated(&db_path).expect("open dedicated worker db");

    // External blocker holds write lock for 1.5 seconds.
    let blocker = Connection::open(&db_path).expect("open blocker");
    blocker.execute_batch("BEGIN IMMEDIATE;").unwrap();

    let worker_handle = std::thread::spawn(move || {
        let conn = worker_db.conn.lock();
        // This will wait inside SQLite's 5000 ms busy handler until blocker rolls back.
        conn.execute(
            "INSERT INTO playlists(id,title,description,created_at,updated_at)
             VALUES('pl_worker','Worker PL',NULL,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP)",
            [],
        )
    });

    // Give the worker thread time to enter SQLite's busy wait.
    std::thread::sleep(Duration::from_millis(150));

    // Interactive reads on `interactive_db` must NOT block on `worker_db`'s mutex or write wait.
    let start = Instant::now();
    let count: i64 = interactive_db
        .conn
        .lock()
        .query_row("SELECT COUNT(*) FROM playlists", [], |r| r.get(0))
        .expect("interactive read");
    let read_elapsed = start.elapsed();
    assert_eq!(count, 0);
    assert!(
        read_elapsed < Duration::from_millis(200),
        "interactive read blocked for {read_elapsed:?} while dedicated worker waited on SQLite"
    );

    // Release blocker so worker succeeds cleanly.
    blocker.execute_batch("ROLLBACK;").unwrap();
    let worker_res = worker_handle.join().expect("worker join");
    assert!(worker_res.is_ok(), "worker write failed after lock release: {worker_res:?}");
}
