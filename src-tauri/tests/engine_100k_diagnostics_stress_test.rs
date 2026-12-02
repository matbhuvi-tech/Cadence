use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use cadence_core_lib::core_runtime::doctor::run_engine_doctor_fast;
use cadence_core_lib::core_runtime::enrichment::forensics::{
    analyze_enrichment_and_genres, ForensicsQuery,
};
use cadence_core_lib::core_runtime::{
    HeadlessConfig, HeadlessCoreRuntime, MemoryLocker, DEFAULT_CONTAINER_HEADROOM_BYTES,
};
use cadence_core_lib::core_session::{Output, Renderer, RendererAction, RendererError};
use cadence_core_lib::db::AppDb;
use cadence_core_lib::diagnostics::{self, DiagCategory};
use cadence_core_lib::support_bundle::{
    generate_support_bundle_to_dir, submit_support_bundle_to_dir, SupportBundleRequest,
};
use rusqlite::params;
use serde_json::json;

#[derive(Clone, Default)]
struct DummyRenderer;

impl Renderer for DummyRenderer {
    fn apply(&mut self, _action: &RendererAction) -> Result<(), RendererError> {
        Ok(())
    }
}

struct NoopLocker(AtomicUsize);
impl MemoryLocker for NoopLocker {
    fn lock_and_prefault(&self, data: &mut [u8]) -> bool {
        self.0.fetch_add(data.len(), Ordering::Relaxed);
        true
    }
    fn unlock(&self, data: &[u8]) {
        self.0.fetch_sub(data.len(), Ordering::Relaxed);
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "cadence_100k_{}_{}_{}",
        tag,
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn seed_100k_database(dir: &PathBuf, first_audio_path: &PathBuf) {
    fs::write(
        dir.join("node-identity.json"),
        json!({
            "engineId": "eng_100k",
            "libraryId": "lib_100k",
            "label": "TrueNAS 100k Engine",
            "pinnedRs130Udn": null,
            "schemaVersion": 2,
            "appVersion": "0.1.0",
            "createdAt": "2026-12-01T00:00:00Z"
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        dir.join("tls-cert.json"),
        json!({
            "sha256Fingerprint": "00:11:22",
            "subjectCn": "cadence-core",
            "sanIps": ["127.0.0.1"],
            "certPem": "CERT",
            "keyPemPath": dir.join("tls-key.pem").to_string_lossy(),
            "createdAt": "2026-12-01T00:00:00Z"
        })
        .to_string(),
    )
    .unwrap();
    fs::write(dir.join("tls-cert.pem"), "CERT").unwrap();
    fs::write(dir.join("tls-key.pem"), "KEY").unwrap();
    fs::write(dir.join("pairing-token"), "test-token").unwrap();

    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path).unwrap();
    let mut conn = db.conn.lock();
    cadence_core_lib::core_runtime::enrichment::schema::ensure_schema(&conn).unwrap();

    let tx = conn.transaction().unwrap();
    tx.execute(
        "INSERT OR REPLACE INTO storage_mounts (id, name, mount_path, mount_type, file_system, status, last_seen_timestamp)
         VALUES ('mnt_1', 'TrueNAS Pool', '/music', 'smb', 'zfs', 'online', '2026-12-01T00:00:00Z')",
        [],
    )
    .unwrap();
    tx.execute(
        "INSERT OR REPLACE INTO watched_folders (id, mount_id, folder_path, display_name, scan_mode, is_enabled)
         VALUES ('wf_1', 'mnt_1', '/music/library', 'Library', 'manual', 1)",
        [],
    )
    .unwrap();

    {
        let mut rel_stmt = tx
            .prepare(
                "INSERT INTO releases (
                    id, title, folder_path, folder_name, artist_credit, release_year, genre_tags,
                    is_compilation, scan_cover_hash, scan_cover_source, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, 'embedded', '2026-12-01T00:00:00Z')",
            )
            .unwrap();
        let mut trk_stmt = tx
            .prepare(
                "INSERT INTO tracks (
                    id, release_id, mount_id, folder_path, folder_name, file_path, file_name,
                    file_size, mtime, title, artist_credit, album_title, release_year, track_number,
                    genre, duration_secs, format, sample_rate, bit_depth, channels, is_online, created_at
                ) VALUES (?1, ?2, 'mnt_1', ?3, ?4, ?5, ?6, 1024, 1700000000, ?7, ?8, ?9, 2020, ?10, ?11, 240.0, 'FLAC', 96000, 24, 2, 1, '2026-12-01T00:00:00Z')",
            )
            .unwrap();
        let mut enr_stmt = tx
            .prepare(
                "INSERT INTO enrichment_album_state (
                    release_id, status, provider, external_release_id, distance, runner_up_distance,
                    vetoes_json, attempt_count, enrichment_route
                ) VALUES (?1, ?2, 'musicbrainz', ?3, ?4, 0.35, '[]', 1, 'standard')",
            )
            .unwrap();
        let mut ovl_stmt = tx
            .prepare(
                "INSERT INTO metadata_overlays (
                    entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked
                ) VALUES ('release', ?1, 'genre', ?2, 'auto', 'musicbrainz', 0.88, 0.12, 0)",
            )
            .unwrap();

        let genres = ["Jazz", "Classical", "Rock", "Electronic", "Ambient", "Blues"];
        let mut track_counter: usize = 0;

        // 8,000 releases x 12-13 tracks = 100,000 tracks
        for r_idx in 0..8000usize {
            let rid = format!("rel_{r_idx:05}");
            let (title, artist, raw_genre, status, distance) = if r_idx == 42 {
                (
                    "Kind of Blue".to_string(),
                    "Miles Davis".to_string(),
                    "Jazz".to_string(),
                    "needs_review",
                    0.26_f64,
                )
            } else {
                (
                    format!("Album Title {r_idx}"),
                    format!("Artist {}", r_idx % 400),
                    genres[r_idx % genres.len()].to_string(),
                    if r_idx % 20 == 0 {
                        "needs_review"
                    } else {
                        "auto_applied"
                    },
                    0.06_f64,
                )
            };
            let folder_path = format!("/music/library/artist_{}/{rid}", r_idx % 400);
            let folder_name = format!("{title} ({rid})");
            let cover_hash = format!("hash_{r_idx}");

            rel_stmt
                .execute(params![
                    rid,
                    title,
                    folder_path,
                    folder_name,
                    artist,
                    1959 + (r_idx % 65) as i64,
                    raw_genre,
                    cover_hash
                ])
                .unwrap();

            let enr_genre = if r_idx == 42 || r_idx % 500 == 0 {
                "Synthpop"
            } else {
                raw_genre.as_str()
            };
            enr_stmt
                .execute(params![rid, status, format!("mb_{r_idx}"), distance])
                .unwrap();
            ovl_stmt.execute(params![rid, enr_genre]).unwrap();

            let tracks_in_release = if r_idx < 4000 { 13 } else { 12 };
            for t_idx in 0..tracks_in_release {
                let tid = format!("trk_{track_counter:06}");
                let file_path = if track_counter == 0 {
                    first_audio_path.to_string_lossy().to_string()
                } else {
                    format!("{folder_path}/track_{t_idx:02}.flac")
                };
                let file_name = format!("track_{t_idx:02}.flac");
                let trk_title = format!("Track {t_idx} of {title}");
                trk_stmt
                    .execute(params![
                        tid,
                        rid,
                        folder_path,
                        folder_name,
                        file_path,
                        file_name,
                        trk_title,
                        artist,
                        title,
                        (t_idx + 1) as i64,
                        raw_genre
                    ])
                    .unwrap();
                track_counter += 1;
            }
        }
        assert_eq!(track_counter, 100_000);
    }

    tx.execute(
        "INSERT INTO curation_decision_traces (
            album_id, outcome_status, headline_summary, field_traces_json, candidate_telemetry_json, engine_version, updated_at
        ) VALUES ('rel_00042', 'needs_review', 'Matched with high genre drift', '{\"genre\":\"Synthpop\"}', '{}', '0.1.0', '2026-12-01T00:00:00Z')",
        [],
    )
    .unwrap();
    tx.commit().unwrap();
}

#[test]
fn engine_diagnostics_doctor_forensics_and_hygiene_scale_to_100k_tracks() {
    let dir = temp_dir("scale");
    let audio_path = dir.join("sample.flac");
    fs::write(&audio_path, vec![0x66, 0x4c, 0x61, 0x43, 0, 0, 0, 0]).unwrap();

    let seed_t0 = Instant::now();
    seed_100k_database(&dir, &audio_path);
    eprintln!("[100k-stress] seeded 100,000 tracks / 8,000 releases in {:?}", seed_t0.elapsed());

    // Simulate a flight-recorder event and a crash breadcrumb on disk
    diagnostics::record_flight_fmt(
        DiagCategory::UpnpLifecycle,
        101,
        "upnp_premature_stop",
        format_args!("track=trk_000000 reason=stress_test"),
    );
    let _ = diagnostics::write_crash_report_to_dir(
        &dir.join("logs"),
        "cadence-headless",
        "pacer",
        "upnp_session.rs:100",
        "simulated remote panic",
        None,
        &[],
    )
    .unwrap();

    // 1. Offline doctor fast check timing
    let doc_t0 = Instant::now();
    let doc_report = run_engine_doctor_fast(&dir, 4040);
    let doc_elapsed = doc_t0.elapsed();
    eprintln!("[100k-stress] run_engine_doctor_fast took {:?}", doc_elapsed);
    assert!(doc_report.is_healthy(), "{}", doc_report.format_text());
    assert!(
        doc_elapsed.as_millis() < 2500,
        "fast doctor took too long on 100k DB: {:?}",
        doc_elapsed
    );

    // 2. Offline forensics check timing
    {
        let conn = rusqlite::Connection::open(dir.join("cadence.db")).unwrap();
        let f_t0 = Instant::now();
        let album_forensics = analyze_enrichment_and_genres(
            &conn,
            &ForensicsQuery {
                album_query: Some("Kind of Blue".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let f_elapsed = f_t0.elapsed();
        let payload_len = serde_json::to_vec(&album_forensics).unwrap().len();
        eprintln!(
            "[100k-stress] analyze_enrichment_and_genres(album) took {:?}, payload={} bytes",
            f_elapsed, payload_len
        );
        assert_eq!(album_forensics["matchedCount"], 1);
        assert_eq!(
            album_forensics["matchedReleases"][0]["genreAnalysis"]["genreOverwrittenByEnrichment"],
            true
        );
        assert!(payload_len < 256 * 1024);

        let g_t0 = Instant::now();
        let genre_forensics = analyze_enrichment_and_genres(
            &conn,
            &ForensicsQuery {
                genre_query: Some("Synthpop".into()),
                limit: Some(10),
                ..Default::default()
            },
        )
        .unwrap();
        let g_elapsed = g_t0.elapsed();
        eprintln!(
            "[100k-stress] analyze_enrichment_and_genres(genre) took {:?}, mismatches={}",
            g_elapsed, genre_forensics["genreSummary"]["genreMismatchCount"]
        );
        assert!(genre_forensics["matchedCount"].as_u64().unwrap_or(0) >= 1);
        assert!(genre_forensics["genreSummary"]["genreMismatchCount"].as_i64().unwrap_or(0) >= 16);
    }

    // 3. Live HeadlessCoreRuntime diagnostics.snapshot & diagnostics.enrichment.forensics
    let mut rt = HeadlessCoreRuntime::open_with_platform(
        HeadlessConfig {
            db_path: dir.join("cadence.db"),
            engine_id: "eng_100k".into(),
            library_id: "lib_100k".into(),
            label: "TrueNAS 100k Engine".into(),
            output: Some(Output {
                id: "upnp-1".into(),
                label: "Rose RS130".into(),
                transport: "upnp".into(),
            }),
            headroom_bytes: DEFAULT_CONTAINER_HEADROOM_BYTES,
        },
        DummyRenderer,
        cadence_core_lib::core_runtime::SystemPlatformProbe,
        NoopLocker(AtomicUsize::new(0)),
    )
    .unwrap();

    let snap_t0 = Instant::now();
    let snap_resp = rt.request(
        &serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_100k",
            "libraryId": "lib_100k",
            "operation": "diagnostics.snapshot",
        }))
        .unwrap(),
    );
    let snap_elapsed = snap_t0.elapsed();
    eprintln!("[100k-stress] diagnostics.snapshot (default) took {:?}", snap_elapsed);
    assert_eq!(snap_resp["ok"], true, "{snap_resp}");
    assert!(snap_resp["data"]["enrichmentAudit"].is_null());
    assert_eq!(snap_resp["data"]["database"]["tracksCount"], 100_000);
    assert_eq!(snap_resp["data"]["database"]["releasesCount"], 8_000);
    assert!(snap_resp["data"]["doctor"]["healthy"].as_bool() == Some(true));
    assert!(snap_resp["data"]["crashLogs"].as_array().is_some_and(|a| !a.is_empty()));
    assert!(snap_resp["data"]["flightRecorderLogs"].as_array().is_some_and(|a| !a.is_empty()));
    assert!(
        snap_elapsed.as_millis() < 2500,
        "diagnostics.snapshot too slow on 100k tracks: {:?}",
        snap_elapsed
    );

    let foren_t0 = Instant::now();
    let foren_resp = rt.request(
        &serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_100k",
            "libraryId": "lib_100k",
            "operation": "diagnostics.enrichment.forensics",
            "albumQuery": "Kind of Blue",
        }))
        .unwrap(),
    );
    eprintln!(
        "[100k-stress] diagnostics.enrichment.forensics took {:?}",
        foren_t0.elapsed()
    );
    assert_eq!(foren_resp["ok"], true, "{foren_resp}");

    // 4. Support bundle generation from remote 100k snapshot + forensics
    let bundle_out = dir.join("bundles");
    let bundle = generate_support_bundle_to_dir(
        &bundle_out,
        SupportBundleRequest {
            scenario_id: "wrong_genre_classification".into(),
            user_notes: Some("100k stress test bundle".into()),
            contact_email: None,
            webhook_url: None,
            redact_paths: Some(true),
            consent_granted: true,
            active_engine_url: Some("https://192.168.1.50:4040".into()),
            active_engine_reachable: Some(true),
            active_engine_probe_error: None,
            engine_snapshot: Some(snap_resp["data"].clone()),
            enrichment_forensics: Some(foren_resp["data"].clone()),
            frontend_context: None,
        },
    )
    .unwrap();
    assert!(bundle.size_bytes < 2 * 1024 * 1024);
    assert!(bundle.files_included.contains(&"remote-doctor-report.json".to_string()));
    assert!(bundle.files_included.contains(&"enrichment-forensics.json".to_string()));
    assert!(bundle.files_included.contains(&"logs/engine-flight-recorder.log".to_string()));
    assert!(bundle
        .files_included
        .iter()
        .any(|f| f.starts_with("logs/remote-crash-")));

    // 5. Audio hygiene silence during active playback
    let page = rt.request(
        &serde_json::to_vec(&json!({
            "protocolVersion": 1,
            "engineId": "eng_100k",
            "libraryId": "lib_100k",
            "operation": "session.snapshot",
        }))
        .unwrap(),
    );
    assert_eq!(page["ok"], true, "{page}");
    let pub_track_id = page["data"]["catalog"]["tracks"][0]["id"]
        .as_str()
        .expect("expected first track id in session.snapshot")
        .to_string();
    rt.admit_tracks(&[pub_track_id.clone()]).unwrap();
    let play_resp = rt.request(
        &serde_json::to_vec(&json!({
            "protocolVersion": 1,
            "engineId": "eng_100k",
            "libraryId": "lib_100k",
            "operation": "playback.control",
            "action": "play",
            "trackId": pub_track_id,
            "commandId": "cmd-100k-play",
            "expectedRevision": 0,
        }))
        .unwrap(),
    );
    assert_eq!(play_resp["ok"], true, "{play_resp}");

    let playing_snap = rt.request(
        &serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_100k",
            "libraryId": "lib_100k",
            "operation": "diagnostics.snapshot",
            "includeEnrichmentAudit": true,
        }))
        .unwrap(),
    );
    assert_eq!(playing_snap["ok"], true);
    assert_eq!(playing_snap["data"]["idle"], false);
    assert!(playing_snap["data"]["database"].is_null(), "must not query DB while playing");
    assert!(playing_snap["data"]["doctor"].is_null(), "must not run doctor while playing");
    assert!(playing_snap["data"]["enrichmentAudit"].is_null(), "must not run audit while playing");
    assert_eq!(playing_snap["data"]["persistedLogTail"], "");

    let playing_forensics = rt.request(
        &serde_json::to_vec(&json!({
            "protocolVersion": 2,
            "engineId": "eng_100k",
            "libraryId": "lib_100k",
            "operation": "diagnostics.enrichment.forensics",
        }))
        .unwrap(),
    );
    assert_eq!(playing_forensics["ok"], false);
    assert_eq!(playing_forensics["error"]["code"], "deferred_until_idle");

    let _ = rt.shutdown();
    drop(rt);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
#[ignore = "Live network test hitting DEFAULT_SUPPORT_WEBHOOK_URL -> matbhuvitech@gmail.com"]
async fn live_webhook_e2e_submits_remote_support_bundle() {
    let dir = temp_dir("live_webhook_e2e");
    let snap = json!({
        "idle": true,
        "activity": "idle",
        "runtime": {
            "os": "linux",
            "arch": "x86_64",
            "engineId": "eng_truenas_e2e",
            "libraryId": "lib_truenas_e2e",
            "isContainer": true,
            "uptimeSecs": 7200
        },
        "build": { "display": "0.1.0-e2e-test" },
        "database": {
            "path": "/var/lib/cadence/cadence.db",
            "tracksCount": 100000,
            "releasesCount": 8000,
            "playlistsCount": 18
        },
        "doctor": {
            "label": "Engine (linux)",
            "dataDir": "/var/lib/cadence",
            "healthy": true,
            "checks": [
                { "name": "data_directory", "status": "OK", "detail": "/var/lib/cadence exists" },
                { "name": "sqlite_integrity", "status": "OK", "detail": "PRAGMA quick_check passed (ok)" },
                { "name": "identity_and_tls", "status": "OK", "detail": "tls/token files present" },
                { "name": "memory_lock_limits", "status": "OK", "detail": "cap_ipc_lock=true" }
            ]
        },
        "flightRecorderLogs": [
            "2026-12-02T14:00:00.000Z | #1 | upnp | UPNP_LIFECYCLE | upnp_session_play | cid=0 | wait_us=0 | exec_us=0 | ext=flac rate=96000 ch=2 bits=24"
        ],
        "recentLogs": [
            "2026-12-02T14:00:01.000Z | #2 | engine | ENRICHMENT | enrichment_complete | cid=0 | wait_us=0 | exec_us=120 | album=Kind of Blue"
        ]
    });

    let forensics = json!({
        "query": { "albumQuery": "Kind of Blue", "limit": 10 },
        "matchedCount": 1,
        "matchedReleases": [{
            "release": { "id": "rel_00042", "title": "Kind of Blue", "artistCredit": "Miles Davis", "genreTags": "Jazz" },
            "enrichmentState": { "status": "needs_review", "provider": "musicbrainz", "distance": 0.26 },
            "genreAnalysis": { "rawReleaseGenre": "Jazz", "enrichedGenreOverlay": "Synthpop", "genreOverwrittenByEnrichment": true }
        }],
        "genreSummary": { "genreMismatchCount": 1 }
    });

    let res = submit_support_bundle_to_dir(
        &dir,
        SupportBundleRequest {
            scenario_id: "wrong_genre_classification".into(),
            user_notes: Some("[E2E TEST] Engine-First Support & Forensics Verification (synthetic 100k TrueNAS remote engine + genre forensics)".into()),
            contact_email: Some("matbhuvitech@gmail.com".into()),
            webhook_url: None, // Uses DEFAULT_SUPPORT_WEBHOOK_URL
            redact_paths: Some(true),
            consent_granted: true,
            active_engine_url: Some("https://192.168.1.50:4040".into()),
            active_engine_reachable: Some(true),
            active_engine_probe_error: None,
            engine_snapshot: Some(snap),
            enrichment_forensics: Some(forensics),
            frontend_context: Some(json!({ "testRun": "live_webhook_e2e" })),
        },
    )
    .await
    .expect("live webhook submission should succeed");

    println!(
        "[LIVE-WEBHOOK-E2E] submitted={} ticket_id={} message={} drive_url={:?} zip_file={} size={}",
        res.submitted,
        res.ticket_id,
        res.message,
        res.drive_file_url,
        res.bundle.file_name,
        res.bundle.size_bytes
    );
    assert!(res.submitted);
    assert!(!res.ticket_id.trim().is_empty());

    let _ = fs::remove_dir_all(&dir);
}
