use super::artwork_worker::{
    build_override_candidate_urls, handle_retry_budget, process_album_artwork_item,
    process_artist_artwork_item, ArtworkProcessOutcome,
};
use super::gate::{GateOutcome, GateRegistry, BREAKER_PROBE_AFTER, BREAKER_RECOVERIES, BREAKER_THRESHOLD};
use super::image_store::ImageStore;
use super::matcher::{
    assign_tracks, evaluate_album_candidates, evaluate_recording_candidates_for_track,
    is_missing_track_artist, string_dist, CandidateAlbum, CandidateTrack, CreditProvenance,
    LocalAlbum, LocalTrack, MatchOutcome, StructuredArtistCredit, TrackResolutionOutcome, VetoCode,
};
use super::providers::{
    parse_acoustid_response, parse_mb_recording_search, AcoustIdClient, BoxFuture,
    ExternalArtworkProvider, MetadataProvider, ProviderError, RecordingCandidate,
};
use super::schema::{
    accept_album_proposal, apply_user_overlay, build_enrichment_support_audit,
    compute_enrichment_status, enqueue_rerun, ensure_schema, epoch_secs,
    get_enrichment_album_detail, list_enrichment_artist_portraits,
    reconcile_release_effective_credits, reconcile_track_effective_credits,
    record_file_commit_for_tracks, revert_album_to_file_tags,
    run_incremental_track_artist_requeue_step, seed_pending_albums_and_artwork,
    set_acoustid_api_key, unlock_album_for_enrichment, EnrichmentSupportAudit,
    UserTrackOverlayEdit, TRACK_ARTIST_MIGRATION_KEY,
};
use super::worker::{
    next_pending_track, next_user_override_artwork_item, process_text_enrichment_album,
    process_track_artist_resolution, process_track_artist_resolution_with_acoustid,
    EnrichmentIdleGate,
    EnrichmentWorker, EnrichmentWorkerConfig,
};
use crate::core_runtime::{derive_clean_edition, HeadlessConfig, HeadlessCoreRuntime};
use crate::core_session::{Renderer, RendererAction, RendererError};
use crate::db::AppDb;
use image::{ImageFormat, Rgb, RgbImage};
use rusqlite::params;
use serde_json::{json, Map};
use std::collections::HashSet;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

struct DummyRenderer;

#[test]
fn enrichment_recovers_after_another_connection_releases_write_lock() {
    let dir = temp_dir("cadence-enrichment-sqlite-lock");
    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path.clone()).unwrap();
    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Root',?1,'local','native',CURRENT_TIMESTAMP)", params![dir.to_string_lossy()]).unwrap();
        conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Album',?1,'Album','Artist',CURRENT_TIMESTAMP)", params![dir.to_string_lossy()]).unwrap();
        conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,created_at) VALUES('t','r','m',?1,'Album',?2,'t.flac',100,1,'Song','Artist','Album',1,1,180.0,'FLAC',CURRENT_TIMESTAMP)", params![dir.to_string_lossy(), dir.join("t.flac").to_string_lossy()]).unwrap();
    }
    let gates = Arc::new(GateRegistry::new());
    let gate = Arc::new(EnrichmentIdleGate::new(gates));
    gate.set_transport_active(true);
    gate.set_cooldown_ms(0);
    let mut worker = EnrichmentWorker::start_with_providers(
        EnrichmentWorkerConfig { db_path: db_path.clone(), artwork_dir: dir.join("artwork"), enable_external: false },
        Arc::clone(&gate), vec![], None,
    );
    // Let the worker open its own connection before the competing transaction starts.
    std::thread::sleep(Duration::from_millis(250));
    let blocker = rusqlite::Connection::open(&db_path).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    gate.set_transport_active(false);
    let deadline = Instant::now() + Duration::from_secs(9);
    while gate.seed_error.lock().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let failure = gate.seed_error.lock().unwrap().clone();
    blocker.execute_batch("ROLLBACK").unwrap();
    gate.wake();
    let deadline = Instant::now() + Duration::from_secs(9);
    while gate.seed_error.lock().unwrap().is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let recovered = gate.seed_error.lock().unwrap().is_none();
    worker.shutdown();
    assert!(failure.as_deref().is_some_and(|s| s.contains("locked")), "expected a lock error, got {failure:?}");
    assert!(recovered, "worker did not recover after the lock was released");
    let count: i64 = db.conn.lock().query_row("SELECT count(*) FROM enrichment_album_state WHERE release_id='r'", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 1);
}
impl Renderer for DummyRenderer {
    fn apply(&mut self, _action: &RendererAction) -> Result<(), RendererError> {
        Ok(())
    }
}

fn make_png_bytes(w: u32, h: u32, color: [u8; 3]) -> Vec<u8> {
    let img = RgbImage::from_pixel(w, h, Rgb(color));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .unwrap();
    out
}

fn temp_dir(prefix: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn sample_local_track(id: &str, idx: u32, title: &str, artist: &str, dur: f64) -> LocalTrack {
    LocalTrack {
        track_id: id.to_string(),
        title: title.to_string(),
        artist: artist.to_string(),
        album_artist: None,
        track_number: Some(idx),
        disc_number: Some(1),
        duration_secs: dur,
        release_year: Some(1992),
        mb_recording_id: None,
        original_album: None,
        is_compilation: false,
        locked_fields: HashSet::new(),
    }
}

fn sample_cand_track(idx: u32, title: &str, artist: &str, dur: f64) -> CandidateTrack {
    CandidateTrack {
        track_id: Some(format!("mb-rec-{idx}")),
        title: title.to_string(),
        artist: artist.to_string(),
        index: idx,
        medium_index: idx,
        medium: 1,
        duration_secs: Some(dur),
        artist_provenance: if is_missing_track_artist(artist) {
            CreditProvenance::Missing
        } else {
            CreditProvenance::ExplicitTrack
        },
        inferred_release_artist: None,
        structured_credits: Vec::new(),
    }
}

#[test]
fn beets_string_dist_preserves_unicode_and_normalizes_articles() {
    assert_eq!(string_dist(Some("Dark Side of the Moon, The"), Some("The Dark Side of the Moon")), 0.0);
    assert_eq!(string_dist(Some("Simon & Garfunkel"), Some("Simon and Garfunkel")), 0.0);

    // Tamil script should NOT collapse to empty strings (unlike pure ASCII unidecode)
    let d_same = string_dist(Some("இளையராஜா"), Some("இளையராஜா"));
    let d_diff = string_dist(Some("இளையராஜா"), Some("ரகுமான்"));
    assert_eq!(d_same, 0.0);
    assert!(d_diff > 0.7, "distinct Tamil names must stay distant: {d_diff}");

    // Minor parenthetical suffix has reduced Beets penalty
    let d_ep = string_dist(Some("Roja (CD Rip)"), Some("Roja"));
    assert!(d_ep < 0.35 && d_ep > 0.0, "d_ep={d_ep}");
}

#[test]
fn hungarian_assign_tracks_recovers_swapped_track_order() {
    let locals = vec![
        sample_local_track("t1", 2, "Pudhu Vellai Mazhai", "Sujatha", 315.0),
        sample_local_track("t2", 1, "Chinna Chinna Aasai", "Minmini", 295.0),
    ];
    let cands = vec![
        sample_cand_track(1, "Chinna Chinna Aasai", "Minmini", 295.0),
        sample_cand_track(2, "Pudhu Vellai Mazhai", "Sujatha", 315.0),
    ];
    let (pairs, extra_l, extra_c) = assign_tracks(&locals, &cands, true);
    assert!(extra_l.is_empty() && extra_c.is_empty());
    assert_eq!(pairs[0].0, 0);
    assert_eq!(pairs[0].1, 1);
    assert_eq!(pairs[1].0, 1);
    assert_eq!(pairs[1].1, 0);
}

#[test]
fn asymmetric_thresholds_strict_overwrite_vs_relaxed_missing_fill() {
    // 1. Existing non-empty album title with noticeable divergence on small album stays NeedsReview (> 0.05)
    let local_existing = LocalAlbum {
        release_id: "rel1".into(),
        title: "Roja OST Deluxe".into(),
        artist: "A. R. Rahman".into(),
        year: Some(1992),
        is_compilation: false,
        discs_total: 1,
        locked_release_fields: HashSet::new(),
        album_locked: false,
        tracks: vec![
            sample_local_track("t1", 1, "Chinna Chinna Aasai", "Minmini", 295.0),
            sample_local_track("t2", 2, "Rukkumani Rukkumani", "S. P. Balasubrahmanyam", 360.0),
        ],
        ..Default::default()
    };
    let cand = CandidateAlbum {
        provider: "musicbrainz".into(),
        external_release_id: "mb-1".into(),
        album: "Roja".into(),
        artist: "A. R. Rahman".into(),
        is_va: false,
        year: Some(1992),
        original_year: Some(1992),
        mediums: 1,
        composer: None,
        genre: None,
        artwork_url: None,
        tracks: vec![
            sample_cand_track(1, "Chinna Chinna Aasai", "Minmini", 295.0),
            sample_cand_track(2, "Rukkumani Rukkumani", "S. P. Balasubrahmanyam", 360.0),
        ],
    };
    let eval_strict = evaluate_album_candidates(&local_existing, std::slice::from_ref(&cand));
    assert_eq!(eval_strict.outcome, MatchOutcome::NeedsReview);
    assert!(eval_strict.distance > 0.05);

    // 2. Same album with MISSING metadata ("Unknown Album" / "Unknown Artist") auto-fills under relaxed threshold
    let local_missing = LocalAlbum {
        release_id: "rel2".into(),
        title: "Unknown Album".into(),
        artist: "Unknown Artist".into(),
        year: None,
        is_compilation: false,
        discs_total: 1,
        locked_release_fields: HashSet::new(),
        album_locked: false,
        tracks: vec![
            sample_local_track("t1", 1, "Chinna Chinna Aasai", "Unknown Artist", 295.0),
            sample_local_track("t2", 2, "Rukkumani Rukkumani", "Unknown Artist", 360.0),
        ],
        ..Default::default()
    };
    let eval_missing = evaluate_album_candidates(&local_missing, &[cand]);
    assert_eq!(eval_missing.outcome, MatchOutcome::AutoApply);
    let prop = eval_missing.proposal.unwrap();
    assert!(prop.auto_apply_release_fields.contains(&"album".to_string()));
    assert!(prop.auto_apply_release_fields.contains(&"album_artist".to_string()));
    assert!(prop.tracks.iter().all(|t| t.auto_apply_fields.contains(&"track_artist".to_string())));
}

#[test]
fn hard_safety_vetoes_block_unsafe_matches() {
    let base_local = LocalAlbum {
        release_id: "rel".into(),
        title: "Roja".into(),
        artist: "A. R. Rahman".into(),
        year: Some(1992),
        is_compilation: false,
        discs_total: 1,
        locked_release_fields: HashSet::new(),
        album_locked: false,
        tracks: vec![
            sample_local_track("t1", 1, "Chinna Chinna Aasai", "Minmini", 295.0),
            sample_local_track("t2", 2, "Pudhu Vellai Mazhai", "Sujatha", 315.0),
        ],
        ..Default::default()
    };
    let base_cand = CandidateAlbum {
        provider: "musicbrainz".into(),
        external_release_id: "mb-1".into(),
        album: "Roja".into(),
        artist: "A. R. Rahman".into(),
        is_va: false,
        year: Some(1992),
        original_year: Some(1992),
        mediums: 1,
        composer: None,
        genre: None,
        artwork_url: None,
        tracks: vec![
            sample_cand_track(1, "Chinna Chinna Aasai", "Minmini", 295.0),
            sample_cand_track(2, "Pudhu Vellai Mazhai", "Sujatha", 315.0),
        ],
    };

    // 1. TrackCountMismatch
    let mut c_count = base_cand.clone();
    c_count.tracks.push(sample_cand_track(3, "Kaadhal Rojave", "S. P. Balasubrahmanyam", 300.0));
    let ev1 = evaluate_album_candidates(&base_local, &[c_count]);
    assert_eq!(ev1.outcome, MatchOutcome::NeedsReview);
    assert!(ev1.vetoes.iter().any(|v| v.code == VetoCode::TrackCountMismatch));

    // 2. DurationMismatch (>15s diff)
    let mut c_dur = base_cand.clone();
    c_dur.tracks[0].duration_secs = Some(330.0);
    let ev2 = evaluate_album_candidates(&base_local, &[c_dur]);
    assert!(ev2.vetoes.iter().any(|v| v.code == VetoCode::DurationMismatch));

    // 3. AmbiguousRunnerUp
    let mut c_ru = base_cand.clone();
    c_ru.external_release_id = "mb-2".into();
    c_ru.album = "Roja (Special Collectors Pressing)".into();
    let ev3 = evaluate_album_candidates(&base_local, &[base_cand.clone(), c_ru]);
    assert!(ev3.vetoes.iter().any(|v| v.code == VetoCode::AmbiguousRunnerUp));

    // 4. CompilationOrVaFlip
    let mut c_va = base_cand.clone();
    c_va.is_va = true;
    let ev4 = evaluate_album_candidates(&base_local, &[c_va]);
    assert!(ev4.vetoes.iter().any(|v| v.code == VetoCode::CompilationOrVaFlip));

    // 5. DestructiveOrEmptyReplacement
    let mut c_empty = base_cand.clone();
    c_empty.artist = "Unknown Artist".into();
    let ev5 = evaluate_album_candidates(&base_local, &[c_empty]);
    assert!(ev5.vetoes.iter().any(|v| v.code == VetoCode::DestructiveOrEmptyReplacement));

    // 6. SevereTextDivergence
    let mut c_div = base_cand.clone();
    c_div.album = "Completely Unrelated Symphony".into();
    c_div.artist = "Beethoven".into();
    let ev6 = evaluate_album_candidates(&base_local, &[c_div]);
    assert!(ev6.vetoes.iter().any(|v| v.code == VetoCode::SevereTextDivergence));

    // 7. UserHistoryLocked
    let mut l_locked = base_local;
    l_locked.album_locked = true;
    let ev7 = evaluate_album_candidates(&l_locked, &[base_cand]);
    assert!(ev7.vetoes.iter().any(|v| v.code == VetoCode::UserHistoryLocked));
}

#[test]
fn navidrome_circuit_breaker_and_image_store_guards() {
    let reg = GateRegistry::new();
    let t0 = Instant::now();
    for _ in 0..BREAKER_THRESHOLD {
        let (_, gen) = reg.try_acquire_at("musicbrainz", t0).unwrap();
        reg.record_at("musicbrainz", gen, GateOutcome::TransientError, t0);
    }
    // Circuit must now be open
    assert!(reg.try_acquire_at("musicbrainz", t0 + Duration::from_secs(5)).is_err());

    // After probe window, requires 3 consecutive recoveries in current generation
    let t_probe = t0 + BREAKER_PROBE_AFTER + Duration::from_secs(1);
    for i in 0..BREAKER_RECOVERIES {
        let t = t_probe + super::gate::BREAKER_RECOVERY_INTERVAL * i;
        let (_, gen) = reg.try_acquire_at("musicbrainz", t).unwrap();
        assert!(gen > 0);
        reg.record_at("musicbrainz", gen, GateOutcome::Success, t);
        if i + 1 < BREAKER_RECOVERIES {
            let (wait,reserved)=reg.try_acquire_at("musicbrainz", t + Duration::from_secs(1)).unwrap();
            assert_eq!(wait,Duration::from_secs(9));
            assert!(reg.try_acquire_at("musicbrainz", t + Duration::from_secs(1)).is_err());
            reg.record_at("musicbrainz",reserved,GateOutcome::Cancelled,t+Duration::from_secs(1));
            // Still probing until 3 consecutive recoveries
            let snap = reg.snapshot();
            assert_ne!(snap.into_iter().find(|s| s.provider == "musicbrainz").unwrap().circuit, "closed");
        }
    }
    // Closed again
    let (_, gen_after) = reg
        .try_acquire_at("musicbrainz", t_probe + Duration::from_secs(20))
        .unwrap();
    assert_eq!(gen_after, 0);

    // ImageStore content-addressed write & invalid payload guard
    let dir = temp_dir("cadence-imgstore");
    let store = ImageStore::new(dir.join("artwork"));
    let png = make_png_bytes(640, 640, [10, 120, 220]);
    let meta = store.store_bytes(&png).unwrap();
    assert_eq!(meta.width, 640);
    assert_eq!(meta.height, 640);
    assert_eq!(store.open_bytes(&meta.hash, &meta.mime).unwrap(), png);
    assert!(store.store_bytes(b"not-an-image").is_err());
    assert!(store.path_for("../bad", "image/jpeg").is_err());
}

struct MockMetadataProvider {
    cands: Vec<CandidateAlbum>,
    calls: Arc<AtomicUsize>,
    delay: Duration,
}

impl MetadataProvider for MockMetadataProvider {
    fn name(&self) -> &'static str {
        "musicbrainz"
    }

    fn lookup_album<'a>(
        &'a self,
        _local: &'a LocalAlbum,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if !self.delay.is_zero() {
                tokio::select! {
                    biased;
                    _ = cancel.notified() => return Err(ProviderError::Cancelled),
                    _ = tokio::time::sleep(self.delay) => {}
                }
            }
            Ok(self.cands.clone())
        })
    }
}

struct RetryAlbumSibling(AtomicUsize);
impl MetadataProvider for RetryAlbumSibling {
    fn name(&self) -> &'static str { "apple_music" }
    fn lookup_album<'a>(&'a self, _local:&'a LocalAlbum, _cancel:&'a Notify) -> BoxFuture<'a,Result<Vec<CandidateAlbum>,ProviderError>> {
        Box::pin(async move { if self.0.fetch_add(1,Ordering::SeqCst)==0 { Err(ProviderError::RetryLater(Duration::from_secs(21600))) } else { Ok(Vec::new()) } })
    }
}

struct MockArtworkProvider {
    bytes: Vec<u8>,
}

impl ExternalArtworkProvider for MockArtworkProvider {
    fn name(&self) -> &'static str {
        "coverartarchive"
    }

    fn fetch_album_cover<'a>(
        &'a self,
        _local: &'a LocalAlbum,
        _mb_release_id: Option<&'a str>,
        _hint: Option<&'a str>,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        Box::pin(async move { Ok((self.bytes.clone(), "coverartarchive".to_string())) })
    }

    fn fetch_artist_portrait<'a>(
        &'a self,
        _artist_name: &'a str,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        Box::pin(async move { Err(ProviderError::NotFound) })
    }
}

#[test]
fn live_overlay_curate_backlog_sync_user_history_and_watched_root_progress() {
    let dir = temp_dir("cadence-enrichment-e2e");
    let db_path = dir.join("cadence.db");
    let music_a = dir.join("MusicA");
    let music_b = dir.join("MusicB");
    let alb1_dir = music_a.join("Roja [CD Rip]");
    let alb2_dir = music_a.join("PendingAlbum");
    let alb3_dir = music_b.join("JazzAlbum");
    std::fs::create_dir_all(&alb1_dir).unwrap();
    std::fs::create_dir_all(&alb2_dir).unwrap();
    std::fs::create_dir_all(&alb3_dir).unwrap();

    // Seed low-res 200x200 folder cover in alb1_dir so Navidrome upgrades it to 1000x1000 external!
    std::fs::write(alb1_dir.join("cover.png"), make_png_bytes(200, 200, [255, 0, 0])).unwrap();

    let db = AppDb::new(db_path.clone()).unwrap();
    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS engine_artwork (release_id TEXT PRIMARY KEY, etag TEXT NOT NULL, jpeg BLOB NOT NULL);",
        )
        .unwrap();

        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m1','RootA',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![music_a.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m2','RootB',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![music_b.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO watched_folders(id,mount_id,folder_path,display_name,scan_mode) VALUES('wf_a','m1',?1,'Root A','manual')",
            params![music_a.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO watched_folders(id,mount_id,folder_path,display_name,scan_mode) VALUES('wf_b','m2',?1,'Root B','manual')",
            params![music_b.to_string_lossy()],
        ).unwrap();

        // Release 1: dirty title "Roja [CD Rip]", missing artist, no embedded art
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('rel_1','Roja [CD Rip]',?1,'Roja [CD Rip]','Unknown Artist',CURRENT_TIMESTAMP)",
            params![alb1_dir.to_string_lossy()],
        ).unwrap();
        for (idx, tid, title) in [(1, "t1", "Chinna Chinna Aasai"), (2, "t2", "Pudhu Vellai Mazhai"), (3, "t3", "Kaadhal Rojave")] {
            conn.execute(
                "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,has_embedded_art,created_at)
                 VALUES(?1,'rel_1','m1',?2,'Roja [CD Rip]',?3,'t.flac',1000,1,?4,'Unknown Artist','Roja [CD Rip]',?5,1,300.0,'FLAC',0,CURRENT_TIMESTAMP)",
                params![tid, alb1_dir.to_string_lossy(), alb1_dir.join(format!("{tid}.flac")).to_string_lossy(), title, idx],
            ).unwrap();
        }

        // Release 2 under Root A (stays pending)
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('rel_2','Pending',?1,'Pending','Artist2',CURRENT_TIMESTAMP)",
            params![alb2_dir.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,has_embedded_art,created_at)
             VALUES('t4','rel_2','m1',?1,'Pending',?2,'t4.flac',1000,1,'Song 4','Artist2','Pending',1,1,200.0,'FLAC',0,CURRENT_TIMESTAMP)",
            params![alb2_dir.to_string_lossy(), alb2_dir.join("t4.flac").to_string_lossy()],
        ).unwrap();

        // Release 3 under Root B (needs_review)
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('rel_3','Jazz',?1,'Jazz','Miles',CURRENT_TIMESTAMP)",
            params![alb3_dir.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,has_embedded_art,created_at)
             VALUES('t5','rel_3','m2',?1,'Jazz',?2,'t5.flac',1000,1,'So What','Miles','Jazz',1,1,540.0,'FLAC',0,CURRENT_TIMESTAMP)",
            params![alb3_dir.to_string_lossy(), alb3_dir.join("t5.flac").to_string_lossy()],
        ).unwrap();
        seed_pending_albums_and_artwork(&conn).unwrap();
        conn.execute("UPDATE enrichment_album_state SET status='needs_review' WHERE release_id='rel_3'", []).unwrap();
    }

    // Run text enrichment & artwork on rel_1
    let gates = Arc::new(GateRegistry::new());
    let idle_gate = Arc::new(EnrichmentIdleGate::new(gates.clone()));
    let provider_calls = Arc::new(AtomicUsize::new(0));
    let provider: Arc<dyn MetadataProvider> = Arc::new(MockMetadataProvider {
        calls: Arc::clone(&provider_calls),
        delay: Duration::ZERO,
        cands: vec![CandidateAlbum {
            provider: "musicbrainz".into(),
            external_release_id: "mb-roja".into(),
            album: "Roja".into(),
            artist: "A. R. Rahman".into(),
            is_va: false,
            year: Some(1992),
            original_year: Some(1992),
            mediums: 1,
            composer: None,
            genre: Some("Soundtrack".into()),
            artwork_url: Some("https://coverartarchive.org/release/mb-roja/front-1200".into()),
            tracks: vec![
                sample_cand_track(1, "Chinna Chinna Aasai", "Minmini", 300.0),
                sample_cand_track(2, "Pudhu Vellai Mazhai", "Sujatha", 300.0),
                sample_cand_track(3, "Kaadhal Rojave", "S. P. Balasubrahmanyam", 300.0),
            ],
        }],
    });
    let ext_art: Arc<dyn ExternalArtworkProvider> = Arc::new(MockArtworkProvider {
        bytes: make_png_bytes(1000, 1000, [0, 200, 120]),
    });
    let store = ImageStore::new(dir.join("artwork"));

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let changed = {
        let mut conn = db.conn.lock();
        gates.set_pass(true,false);
        let sibling = Arc::new(RetryAlbumSibling(AtomicUsize::new(0)));
        let providers:Vec<Arc<dyn MetadataProvider>> = vec![provider,sibling.clone()];
        let result=rt.block_on(process_text_enrichment_album(&mut conn, "rel_1", &providers, &idle_gate, None));
        let (status,due):(String,i64)=conn.query_row("SELECT status,next_retry_at FROM enrichment_album_state WHERE release_id='rel_1'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(status,"auto_applied");
        assert_eq!(due,0);
        assert_eq!(provider_calls.load(Ordering::SeqCst),1);
        assert_eq!(sibling.0.load(Ordering::SeqCst),1);
        gates.set_pass(false,false);
        result
    };
    assert!(changed, "rel_1 missing album artist + clean Roja title must apply");

    // Low-res local cover upgrades to 1000x1000 external cover and syncs engine_artwork
    let art_out = {
        let mut conn = db.conn.lock();
        let is_idle = || idle_gate.is_idle_now();
        rt.block_on(process_album_artwork_item(
            &mut conn, &GateRegistry::new(),
            &store,
            Some(&ext_art),
            "rel_1",
            0,
            0,
            500,
            true,
            &is_idle,
            idle_gate.cancel_notify(),
        ))
    };
    assert_eq!(art_out, ArtworkProcessOutcome::Found);

    // Check raw DB rows are STILL untouched while overlay & engine_artwork are updated!
    {
        let conn = db.conn.lock();
        let (raw_alb, raw_art): (String, String) = conn
            .query_row("SELECT title, artist_credit FROM releases WHERE id='rel_1'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(raw_alb, "Roja [CD Rip]");
        assert_eq!(raw_art, "Unknown Artist");

        let (art_w, art_src): (i64, String) = conn
            .query_row("SELECT width, source FROM artwork_items WHERE entity_kind='album' AND entity_id='rel_1'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(art_w, 1000);
        assert_eq!(art_src, "external:coverartarchive");

        // Watched-root coverage % check
        let status = compute_enrichment_status(&conn, "active", None, None, None, vec![]).unwrap();
        assert_eq!(status.total_albums, 3);
        assert_eq!(status.covered_albums, 2); // rel_1 auto_applied, rel_3 needs_review
        assert_eq!(status.coverage_percent, 66);
        let root_a = status.roots.iter().find(|r| r.folder_id == "wf_a").unwrap();
        assert_eq!(root_a.total_albums, 2);
        assert_eq!(root_a.covered_albums, 1);
        assert_eq!(root_a.coverage_percent, 50);
        let root_b = status.roots.iter().find(|r| r.folder_id == "wf_b").unwrap();
        assert_eq!(root_b.total_albums, 1);
        assert_eq!(root_b.coverage_percent, 100);
    }

    // Check HeadlessCoreRuntime projection reflects overlay cleanly without dirty folder suffix edition!
    let runtime = HeadlessCoreRuntime::open(
        HeadlessConfig {
            db_path: db_path.clone(),
            engine_id: "eng_1".into(),
            library_id: "lib_1".into(),
            label: "Test".into(),
            output: None,
            headroom_bytes: 0,
        },
        DummyRenderer,
    )
    .unwrap();
    let req = json!({
        "protocolVersion": 1,
        "engineId": "eng_1",
        "libraryId": "lib_1",
        "operation": "catalog.page",
        "cursor": null,
        "limit": 50
    });
    let mut rt_mut = runtime;
    let page = rt_mut.request(req.to_string().as_bytes());
    let tracks_arr = page["data"]["tracks"].as_array().unwrap();
    let t1 = tracks_arr.iter().find(|t| t["id"] == "t1").unwrap();
    assert_eq!(t1["album"], "Roja");
    assert_eq!(t1["artist"], "Minmini");
    assert_eq!(t1["albumArtist"], "A. R. Rahman");
    assert!(t1["edition"].is_null(), "overlaid album must NOT re-inject dirty folder_name as edition");

    // User manual edit & revert history protection
    {
        let mut conn = db.conn.lock();
        let mut fields = Map::new();
        fields.insert("album".into(), json!("Roja (My Cut)"));
        apply_user_overlay(&mut conn, "rel_1", &fields, &[], "manual_edit", None).unwrap();
        revert_album_to_file_tags(&mut conn, "rel_1").unwrap();
        let state: String = conn
            .query_row("SELECT status FROM enrichment_album_state WHERE release_id='rel_1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(state, "user_locked");

        // Unlock & file commit reconciliation
        unlock_album_for_enrichment(&mut conn, "rel_1").unwrap();
        let state_after_unlock: String = conn
            .query_row("SELECT status FROM enrichment_album_state WHERE release_id='rel_1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(state_after_unlock, "pending");
        record_file_commit_for_tracks(&mut conn, &[("t1".into(), "artist".into(), "Minmini".into())]).unwrap();
    }
}

#[test]
fn audiophile_idle_guard_blocks_during_playback_and_cancels_inflight_request() {
    let dir = temp_dir("cadence-audiophile-guard");
    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path.clone()).unwrap();
    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r_guard','Unknown Album',?1,'Unknown','Unknown Artist',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,created_at)
             VALUES('tg1','r_guard','m1',?1,'Unknown',?2,'tg1.flac',100,1,'Song 1','Unknown Artist','Unknown Album',1,1,180.0,'FLAC',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy(), dir.join("tg1.flac").to_string_lossy()],
        ).unwrap();
        seed_pending_albums_and_artwork(&conn).unwrap();
    }

    let gates = Arc::new(GateRegistry::new());
    let idle_gate = Arc::new(EnrichmentIdleGate::new(gates));
    idle_gate.set_cooldown_ms(100);
    // Playback active right before worker starts
    idle_gate.set_transport_active(true);

    let calls = Arc::new(AtomicUsize::new(0));
    let provider: Arc<dyn MetadataProvider> = Arc::new(MockMetadataProvider {
        calls: Arc::clone(&calls),
        delay: Duration::from_millis(500),
        cands: vec![],
    });
    let mut worker = EnrichmentWorker::start_with_providers(
        EnrichmentWorkerConfig {
            db_path: db_path.clone(),
            artwork_dir: dir.join("artwork"),
            enable_external: true,
        },
        Arc::clone(&idle_gate),
        vec![provider],
        None,
    );

    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "must perform ZERO provider calls while playback active");

    // Stop playback -> still blocked during cooldown until cooldown elapses
    idle_gate.set_transport_active(false);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "must stay silent during post-playback cooldown");

    // Wait past 100ms test cooldown -> worker runs, then playback starts mid-request and aborts it!
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while calls.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let started_calls = calls.load(Ordering::SeqCst);
    assert!(started_calls >= 1, "worker should engage once cooldown finishes");
    idle_gate.set_transport_active(true);

    worker.shutdown();
}

fn encode_base64_for_test(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) & 63] as char);
        out.push(TABLE[(n >> 12) & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n & 63] as char } else { '=' });
    }
    out
}

#[test]
fn apply_user_overlay_diff_only_and_preserves_proposal() {
    let dir = temp_dir("cadence-overlay-diff");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute(
        "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    ).unwrap();
    conn.execute(
        "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,release_year,composer_name,genre_tags,created_at)
         VALUES('rel_k','Kizhakku Vasal CD RIP',?1,'Kizhakku Vasal CD RIP','Ilaiyaraaja',1990,'Ilaiyaraaja','Tamil Film Soundtrack',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    ).unwrap();
    conn.execute(
        "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,album_artist,composer,genre,track_number,disc_number,duration_secs,format,created_at)
         VALUES('tk_1','rel_k','m1',?1,'Kizhakku Vasal CD RIP',?2,'01.wav',1000,1,'Song One','Ilaiyaraaja','Kizhakku Vasal CD RIP','Ilaiyaraaja','Ilaiyaraaja','Tamil Film Soundtrack',1,1,240.0,'WAV',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy(), dir.join("01.wav").to_string_lossy()],
    ).unwrap();
    let proposal_json = json!({
        "provider": "apple_music",
        "album": "Kizhakku Vasal (Original Motion Picture Soundtrack)",
        "albumArtist": "Ilaiyaraaja",
        "year": 1990
    }).to_string();
    conn.execute(
        "INSERT INTO enrichment_album_state(release_id,status,provider,external_release_id,distance,proposal_json)
         VALUES('rel_k','needs_review','apple_music','am-99',0.24,?1)",
        params![proposal_json],
    ).unwrap();

    let mut fields = Map::new();
    fields.insert("album".into(), json!("Kizhakku Vasal")); // differs from raw
    fields.insert("album_artist".into(), json!("Ilaiyaraaja")); // matches raw -> must NOT create overlay
    fields.insert("composer".into(), json!("Ilaiyaraaja")); // matches raw
    fields.insert("year".into(), json!("1990")); // matches raw
    apply_user_overlay(&mut conn, "rel_k", &fields, &[], "manual_edit", None).unwrap();

    let detail = get_enrichment_album_detail(&conn, "rel_k").unwrap().unwrap();
    assert_eq!(detail.raw_album_artist.as_deref(), Some("Ilaiyaraaja"));
    assert_eq!(detail.overlays.len(), 1);
    assert_eq!(detail.overlays[0].field_name, "album");
    assert_eq!(detail.overlays[0].value_text.as_deref(), Some("Kizhakku Vasal"));
    assert_eq!(detail.provider.as_deref(), Some("apple_music"));
    assert!(detail.proposal.is_some(), "apply_user_overlay must preserve Apple Music proposal evidence");
}

#[test]
fn apply_user_overlay_stages_cover_art_override_and_replaces_existing() {
    let dir = temp_dir("cadence-art-override");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let store = ImageStore::new(dir.join("artwork"));
    let gates = Arc::new(GateRegistry::new());
    let gate = Arc::new(EnrichmentIdleGate::new(gates));

    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('rel_art','Roja',?1,'Roja','A. R. Rahman',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,has_embedded_art,created_at)
             VALUES('t_art','rel_art','m1',?1,'Roja',?2,'t1.flac',100,1,'Song 1','Minmini','Roja',1,1,200.0,'FLAC',0,CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy(), dir.join("t1.flac").to_string_lossy()],
        ).unwrap();
    }

    let png1 = make_png_bytes(600, 600, [10, 20, 200]);
    let data_url1 = format!("data:image/png;base64,{}", encode_base64_for_test(&png1));
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();

    {
        let mut conn = db.conn.lock();
        apply_user_overlay(&mut conn, "rel_art", &Map::new(), &[], "manual_edit", Some(&data_url1)).unwrap();
        let (prio, ov_url): (i64, String) = conn
            .query_row("SELECT priority, override_url FROM artwork_queue WHERE entity_id='rel_art'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(prio, 0);
        assert_eq!(ov_url, data_url1);

        let is_idle = || gate.is_idle_now();
        let outcome = rt.block_on(process_album_artwork_item(
            &mut conn, &GateRegistry::new(), &store, None, "rel_art", 0, 0, 500, false, &is_idle, gate.cancel_notify(),
        ));
        assert_eq!(outcome, ArtworkProcessOutcome::Found);
    }

    let first_hash: String = {
        let conn = db.conn.lock();
        let (st, hash): (String, String) = conn
            .query_row("SELECT status, image_hash FROM artwork_items WHERE entity_kind='album' AND entity_id='rel_art'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(st, "user_override");
        let has_art: i64 = conn.query_row("SELECT has_embedded_art FROM tracks WHERE id='t_art'", [], |r| r.get(0)).unwrap();
        assert_eq!(has_art, 1);
        hash
    };

    // Second user override replaces existing user_override!
    let png2 = make_png_bytes(800, 800, [220, 40, 30]);
    let data_url2 = format!("data:image/png;base64,{}", encode_base64_for_test(&png2));
    {
        let mut conn = db.conn.lock();
        apply_user_overlay(&mut conn, "rel_art", &Map::new(), &[], "manual_edit", Some(&data_url2)).unwrap();
        let is_idle = || gate.is_idle_now();
        let outcome = rt.block_on(process_album_artwork_item(
            &mut conn, &GateRegistry::new(), &store, None, "rel_art", 0, 0, 500, false, &is_idle, gate.cancel_notify(),
        ));
        assert_eq!(outcome, ArtworkProcessOutcome::Found);
        let second_hash: String = conn
            .query_row("SELECT image_hash FROM artwork_items WHERE entity_kind='album' AND entity_id='rel_art'", [], |r| r.get(0))
            .unwrap();
        assert_ne!(second_hash, first_hash);
    }
}

#[test]
fn record_file_commit_locks_album_and_preserves_proposal() {
    let dir = temp_dir("cadence-commit-lock");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute(
        "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    ).unwrap();
    conn.execute(
        "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('rel_c','Old',?1,'Old','Artist',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    ).unwrap();
    conn.execute(
        "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,created_at)
         VALUES('tc_1','rel_c','m1',?1,'Old',?2,'tc_1.wav',100,1,'Song','Artist','New Album',1,1,120.0,'WAV',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy(), dir.join("tc_1.wav").to_string_lossy()],
    ).unwrap();
    conn.execute(
        "INSERT INTO enrichment_album_state(release_id,status,provider,external_release_id,distance,proposal_json,raw_signature)
         VALUES('rel_c','needs_review','apple_music','am-1',0.21,'{\"provider\":\"apple_music\",\"album\":\"New Album\"}','old_sig')",
        [],
    ).unwrap();
    conn.execute(
        "INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,locked)
         VALUES('release','rel_c','album','New Album','user',1)",
        [],
    ).unwrap();

    record_file_commit_for_tracks(&mut conn, &[("tc_1".into(), "album".into(), "New Album".into())]).unwrap();

    // Commit deletes overlay, locks album against pending reset on seed, and retains Apple Music evidence!
    seed_pending_albums_and_artwork(&conn).unwrap();
    let detail = get_enrichment_album_detail(&conn, "rel_c").unwrap().unwrap();
    assert_eq!(detail.status, "user_locked");
    assert_eq!(detail.provider.as_deref(), Some("apple_music"));
    assert!(detail.proposal.is_some());
    assert!(detail.overlays.is_empty());
    assert_eq!(detail.raw_title, "New Album");
}

#[test]
fn derive_clean_edition_strips_cd_rip_and_preserves_distinct_editions() {
    assert_eq!(
        derive_clean_edition(Some("Kizhakku Vasal CD RIP"), "Kizhakku Vasal", false),
        None
    );
    assert_eq!(
        derive_clean_edition(Some("Roja [CD-RIP]"), "Roja", false),
        None
    );
    assert_eq!(
        derive_clean_edition(Some("Kizhakku Vasal FLAC RIP"), "Kizhakku Vasal", false),
        None
    );
    assert_eq!(
        derive_clean_edition(Some("Kizhakku Vasal [PGGB]"), "Kizhakku Vasal", false),
        Some("PGGB".into())
    );
    assert_eq!(
        derive_clean_edition(Some("Roja (Deluxe Edition)"), "Roja", false),
        Some("Deluxe Edition".into())
    );
    assert_eq!(
        derive_clean_edition(Some("1988"), "Symphony No. 5", false),
        Some("1988".into())
    );
    assert_eq!(
        derive_clean_edition(Some("Roja [PGGB]"), "Roja", true),
        None
    );
}

#[test]
fn build_override_candidate_urls_downscales_apple_3000px_with_fallbacks() {
    let apple_3000 = "https://is1-ssl.mzstatic.com/image/thumb/Music124/v4/ff/cd/fa/18UMGIM53753.rgb.jpg/3000x3000bb.jpg?w=1";
    assert_eq!(
        build_override_candidate_urls(apple_3000),
        vec![
            "https://is1-ssl.mzstatic.com/image/thumb/Music124/v4/ff/cd/fa/18UMGIM53753.rgb.jpg/1200x1200bb.jpg?w=1",
            "https://is1-ssl.mzstatic.com/image/thumb/Music124/v4/ff/cd/fa/18UMGIM53753.rgb.jpg/600x600bb.jpg?w=1",
            apple_3000,
        ]
    );

    let apple_1200 = "https://is1-ssl.mzstatic.com/image/thumb/Music124/v4/aa/bb/cc/cover.jpg/1200x1200bb.jpg";
    assert_eq!(
        build_override_candidate_urls(apple_1200),
        vec![
            apple_1200,
            "https://is1-ssl.mzstatic.com/image/thumb/Music124/v4/aa/bb/cc/cover.jpg/600x600bb.jpg",
        ]
    );

    let apple_600 = "https://is1-ssl.mzstatic.com/image/thumb/Music124/v4/aa/bb/cc/cover.jpg/600x600bb.jpg";
    assert_eq!(
        build_override_candidate_urls(apple_600),
        vec![apple_600]
    );

    let custom_url = "https://example.org/covers/3000x3000bb.jpg";
    assert_eq!(
        build_override_candidate_urls(custom_url),
        vec![custom_url]
    );
}

#[test]
fn enrichment_detail_exposes_pending_artwork_queue_and_last_error() {
    let dir = temp_dir("cadence-pending-art-detail");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute(
        "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    ).unwrap();
    conn.execute(
        "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('rel_p','A Star Is Born',?1,'ASIB','Lady Gaga',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    ).unwrap();
    conn.execute(
        "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,created_at)
         VALUES('tp_1','rel_p','m1',?1,'ASIB',?2,'01.dsf',100,1,'Shallow','Lady Gaga','A Star Is Born',1,1,215.0,'DSD',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy(), dir.join("01.dsf").to_string_lossy()],
    ).unwrap();

    let url = "https://is1-ssl.mzstatic.com/image/thumb/Music124/v4/ff/cd/fa/18UMGIM53753.rgb.jpg/3000x3000bb.jpg";
    apply_user_overlay(&mut conn, "rel_p", &Map::new(), &[], "manual_edit", Some(url)).unwrap();

    let detail0 = get_enrichment_album_detail(&conn, "rel_p").unwrap().unwrap();
    assert_eq!(detail0.pending_artwork_url.as_deref(), Some(url));
    assert_eq!(detail0.pending_artwork_attempts, Some(0));
    assert_eq!(detail0.pending_artwork_error, None);

    let now = super::schema::epoch_secs();
    let outcome = handle_retry_budget(
        &conn,
        "album",
        "rel_p",
        now,
        0,
        5,
        Some("operation timed out"),
        &[],
    );
    assert_eq!(outcome, ArtworkProcessOutcome::RetryLater(5));

    let detail1 = get_enrichment_album_detail(&conn, "rel_p").unwrap().unwrap();
    assert_eq!(detail1.pending_artwork_url.as_deref(), Some(url));
    assert_eq!(detail1.pending_artwork_attempts, Some(1));
    assert_eq!(detail1.pending_artwork_error.as_deref(), Some("operation timed out"));
}

#[test]
fn paused_auto_enrichment_drains_user_override_only_when_transport_idle() {
    let dir = temp_dir("cadence-paused-override");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let conn = db.conn.lock();
    ensure_schema(&conn).unwrap();

    // Auto-enrichment item without override_url must NOT be picked up by next_user_override_artwork_item
    conn.execute(
        "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, override_url)
         VALUES('album', 'rel_auto', 5, 0, 0, 100, NULL)",
        [],
    ).unwrap();
    assert!(next_user_override_artwork_item(&conn).is_none());

    // User-staged override item MUST be picked up
    conn.execute(
        "INSERT INTO artwork_queue(entity_kind, entity_id, priority, attempts, next_retry_at, enqueued_at, override_url)
         VALUES('album', 'rel_user', 0, 0, 0, 101, 'https://example.org/cover.jpg')",
        [],
    ).unwrap();
    let item = next_user_override_artwork_item(&conn).unwrap();
    assert_eq!(item.0, "album");
    assert_eq!(item.1, "rel_user");

    let gate = EnrichmentIdleGate::new(Arc::new(GateRegistry::new()));
    gate.set_cooldown_ms(120);
    gate.sync_config(true, true);
    assert!(!gate.is_idle_now(), "auto-enrichment must report paused when user_paused=true");
    assert!(
        gate.is_transport_storage_idle(),
        "user-staged cover override may drain when user_paused=true and transport is strictly idle"
    );

    gate.set_transport_active(true);
    assert!(!gate.is_transport_storage_idle(), "must halt immediately when playback starts");

    gate.set_transport_active(false);
    assert!(!gate.is_transport_storage_idle(), "must halt during post-playback cooldown");
    std::thread::sleep(Duration::from_millis(150));
    assert!(gate.is_transport_storage_idle(), "may resume once cooldown has elapsed");
}

#[test]
fn empty_and_deep_subfolder_watched_roots_report_accurate_album_counts() {
    let dir = temp_dir("cadence-empty-deep-root-counts");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let conn = db.conn.lock();
    ensure_schema(&conn).unwrap();

    let empty_root = "//nas.local/Music/Master/Tamil";
    let deep_root = "//nas.local/Music/Master/Hindi";
    let deep_album_dir = "//nas.local/Music/Master/Hindi/1990s/AR Rahman/Roja";
    let deep_track_file = format!("{deep_album_dir}/01.flac");

    conn.execute(
        "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp)
         VALUES('m_smb', 'NAS', '//nas.local/Music', 'network_smb', 'cifs', CURRENT_TIMESTAMP)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO watched_folders(id, mount_id, folder_path, display_name, scan_mode, is_enabled)
         VALUES('wf_empty', 'm_smb', ?1, 'Tamil', 'manual', 1),
               ('wf_deep', 'm_smb', ?2, 'Hindi', 'manual', 1)",
        params![empty_root, deep_root],
    )
    .unwrap();

    // Initially empty: both global and per-root coverage must be 0%, never 100%.
    let initial = compute_enrichment_status(&conn, "cooldown", Some(15), None, None, vec![]).unwrap();
    assert_eq!(initial.total_albums, 0);
    assert_eq!(initial.covered_albums, 0);
    assert_eq!(initial.coverage_percent, 0);
    assert_eq!(initial.artwork_coverage_percent, 0);
    let empty_progress = initial.roots.iter().find(|r| r.folder_id == "wf_empty").unwrap();
    assert_eq!(empty_progress.total_albums, 0);
    assert_eq!(empty_progress.covered_albums, 0);
    assert_eq!(empty_progress.coverage_percent, 0);
    assert_eq!(empty_progress.artwork_coverage_percent, 0);

    // Insert a release/track nested several subfolder levels below `wf_deep`.
    conn.execute(
        "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, created_at)
         VALUES('rel_deep', 'Roja', ?1, 'Roja', 'A. R. Rahman', CURRENT_TIMESTAMP)",
        params![deep_album_dir],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, disc_number, duration_secs, format, is_online, created_at)
         VALUES('trk_deep', 'rel_deep', 'm_smb', ?1, 'Roja', ?2, '01.flac', 100, 1, 'Chinna Chinna Aasai', 'A. R. Rahman', 'Roja', 1, 1, 240.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
        params![deep_album_dir, deep_track_file],
    )
    .unwrap();

    let after = compute_enrichment_status(&conn, "cooldown", Some(15), None, None, vec![]).unwrap();
    assert_eq!(after.total_albums, 1);
    assert_eq!(after.coverage_percent, 0);

    let after_empty = after.roots.iter().find(|r| r.folder_id == "wf_empty").unwrap();
    assert_eq!(after_empty.total_albums, 0);
    assert_eq!(after_empty.coverage_percent, 0);
    assert_eq!(after_empty.artwork_coverage_percent, 0);

    let after_deep = after.roots.iter().find(|r| r.folder_id == "wf_deep").unwrap();
    assert_eq!(after_deep.total_albums, 1);
    assert_eq!(after_deep.pending_albums, 1);
    assert_eq!(after_deep.coverage_percent, 0);
}

#[test]
fn accept_proposal_enqueues_artwork_and_revert_to_file_restores_local_art() {
    let dir = temp_dir("cadence-accept-revert-art");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute(
        "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('rel_ar','Old',?1,'Old','Artist',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,created_at)
         VALUES('tar_1','rel_ar','m1',?1,'Old',?2,'01.wav',100,1,'Song','Artist','Old',1,1,120.0,'WAV',CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy(), dir.join("01.wav").to_string_lossy()],
    )
    .unwrap();
    let proposal_url = "https://is1-ssl.mzstatic.com/image/thumb/cover.jpg/1200x1200bb.jpg";
    conn.execute(
        "INSERT INTO enrichment_album_state(release_id,status,provider,external_release_id,distance,proposal_json,raw_signature)
         VALUES('rel_ar','needs_review','apple_music','am-1',0.12,?1,'sig')",
        params![serde_json::json!({"provider":"apple_music","album":"New","artworkUrl":proposal_url}).to_string()],
    )
    .unwrap();

    accept_album_proposal(&mut conn, "rel_ar").unwrap();
    let queued_override: Option<String> = conn
        .query_row(
            "SELECT override_url FROM artwork_queue WHERE entity_kind='album' AND entity_id='rel_ar'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(queued_override.as_deref(), Some(proposal_url));

    // Simulate downloaded user_override artwork, then verify revert_album_to_file_tags clears it and re-queues local art.
    conn.execute(
        "INSERT INTO artwork_items(entity_kind,entity_id,status,image_hash,mime,updated_at) VALUES('album','rel_ar','user_override','h1','image/jpeg',1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO engine_artwork(release_id,etag,jpeg) VALUES('rel_ar','art_h1',X'FFD8FF')",
        [],
    )
    .unwrap();
    revert_album_to_file_tags(&mut conn, "rel_ar").unwrap();

    let item_count: i64 = conn
        .query_row(
            "SELECT count(*) FROM artwork_items WHERE entity_kind='album' AND entity_id='rel_ar'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let art_count: i64 = conn
        .query_row(
            "SELECT count(*) FROM engine_artwork WHERE release_id='rel_ar'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let (prio, reverted_override): (i64, Option<String>) = conn
        .query_row(
            "SELECT priority, override_url FROM artwork_queue WHERE entity_kind='album' AND entity_id='rel_ar'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(item_count, 0);
    assert_eq!(art_count, 0);
    assert_eq!(prio, 5);
    assert_eq!(reverted_override, None);
}

struct MockArtistPortraitProvider {
    bytes: Vec<u8>,
    cancel_on_return: Option<Arc<EnrichmentIdleGate>>,
}

impl ExternalArtworkProvider for MockArtistPortraitProvider {
    fn name(&self) -> &'static str {
        "deezer"
    }

    fn fetch_album_cover<'a>(
        &'a self,
        _local: &'a LocalAlbum,
        _mb_release_id: Option<&'a str>,
        _hint: Option<&'a str>,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        Box::pin(async move { Err(ProviderError::NotFound) })
    }

    fn fetch_artist_portrait<'a>(
        &'a self,
        artist_name: &'a str,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        let target = artist_name.to_string();
        let bytes = self.bytes.clone();
        let gate=self.cancel_on_return.clone();
        Box::pin(async move {
            if let Some(gate)=gate {gate.set_transport_active(true);}
            if target == "A. R. Rahman" {
                Ok((bytes, "deezer".to_string()))
            } else {
                Err(ProviderError::NotFound)
            }
        })
    }
}

#[test]
fn seed_syncs_canonical_artists_queues_portraits_and_tracks_per_root_coverage() {
    let dir = temp_dir("cadence-artist-portrait-seeding");
    let root_a = dir.join("Tamil");
    let root_b = dir.join("Retro");
    let alb_il = root_a.join("Kizhakku Vasal");
    let alb_ar = root_a.join("Roja");
    let alb_de = root_b.join("Baasha");
    std::fs::create_dir_all(&alb_il).unwrap();
    std::fs::create_dir_all(&alb_ar).unwrap();
    std::fs::create_dir_all(&alb_de).unwrap();

    // Local artist.jpg inside Ilaiyaraaja's album folder
    std::fs::write(alb_il.join("artist.jpg"), make_png_bytes(400, 400, [50, 90, 200])).unwrap();

    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let store = ImageStore::new(dir.join("artwork"));
    let gates = Arc::new(GateRegistry::new());
    let gate = Arc::new(EnrichmentIdleGate::new(gates));

    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m1','RootA',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![root_a.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m2','RootB',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![root_b.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO watched_folders(id,mount_id,folder_path,display_name,scan_mode) VALUES('wf_a','m1',?1,'Tamil','manual')",
            params![root_a.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO watched_folders(id,mount_id,folder_path,display_name,scan_mode) VALUES('wf_b','m2',?1,'Retro','manual')",
            params![root_b.to_string_lossy()],
        ).unwrap();

        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,composer_name,created_at)
             VALUES('rel_il','Kizhakku Vasal',?1,'Kizhakku Vasal','Ilaiyaraaja','Ilaiyaraaja',CURRENT_TIMESTAMP)",
            params![alb_il.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,composer,track_number,disc_number,duration_secs,format,is_online,created_at)
             VALUES('t_il','rel_il','m1',?1,'Kizhakku Vasal',?2,'01.flac',100,1,'Song 1','Ilaiyaraaja','Kizhakku Vasal','Ilaiyaraaja',1,1,240.0,'FLAC',1,CURRENT_TIMESTAMP)",
            params![alb_il.to_string_lossy(), alb_il.join("01.flac").to_string_lossy()],
        ).unwrap();

        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,composer_name,created_at)
             VALUES('rel_ar','Roja',?1,'Roja','A. R. Rahman','A. R. Rahman',CURRENT_TIMESTAMP)",
            params![alb_ar.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,composer,track_number,disc_number,duration_secs,format,is_online,created_at)
             VALUES('t_ar','rel_ar','m1',?1,'Roja',?2,'01.flac',100,1,'Chinna','A. R. Rahman','Roja','A. R. Rahman',1,1,240.0,'FLAC',1,CURRENT_TIMESTAMP)",
            params![alb_ar.to_string_lossy(), alb_ar.join("01.flac").to_string_lossy()],
        ).unwrap();

        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,composer_name,created_at)
             VALUES('rel_de','Baasha',?1,'Baasha','Deva','Deva',CURRENT_TIMESTAMP)",
            params![alb_de.to_string_lossy()],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,composer,track_number,disc_number,duration_secs,format,is_online,created_at)
             VALUES('t_de','rel_de','m2',?1,'Baasha',?2,'01.flac',100,1,'Auto','Deva','Baasha','Deva',1,1,240.0,'FLAC',1,CURRENT_TIMESTAMP)",
            params![alb_de.to_string_lossy(), alb_de.join("01.flac").to_string_lossy()],
        ).unwrap();

        let (_, seeded_art) = seed_pending_albums_and_artwork(&conn).unwrap();
        assert!(seeded_art >= 6);

        let status0 = compute_enrichment_status(&conn, "active", None, None, None, vec![]).unwrap();
        assert_eq!(status0.total_artists, 3);
        assert_eq!(status0.artist_artwork_covered, 0);
        assert_eq!(status0.artist_artwork_pending, 3);
        let root_a_p = status0.roots.iter().find(|r| r.folder_id == "wf_a").unwrap();
        assert_eq!(root_a_p.total_artists, 2);
        assert_eq!(root_a_p.artist_artwork_covered, 0);
        assert_eq!(root_a_p.artist_artwork_pending, 2);
        let root_b_p = status0.roots.iter().find(|r| r.folder_id == "wf_b").unwrap();
        assert_eq!(root_b_p.total_artists, 1);
        assert_eq!(root_b_p.artist_artwork_pending, 1);
    }

    let il_id: String = db.conn.lock().query_row(
        "SELECT id FROM canonical_artists WHERE name='Ilaiyaraaja'", [], |r| r.get(0)
    ).unwrap();
    let ar_id: String = db.conn.lock().query_row(
        "SELECT id FROM canonical_artists WHERE name='A. R. Rahman'", [], |r| r.get(0)
    ).unwrap();
    let de_id: String = db.conn.lock().query_row(
        "SELECT id FROM canonical_artists WHERE name='Deva'", [], |r| r.get(0)
    ).unwrap();

    let ext_art: Arc<dyn ExternalArtworkProvider> = Arc::new(MockArtistPortraitProvider {
        bytes: make_png_bytes(600, 600, [20, 180, 90]),
        cancel_on_return:None,
    });
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();

    // Non-idle guard must cancel without DB writes
    {
        let mut conn = db.conn.lock();
        let not_idle = || false;
        let out = rt.block_on(process_artist_artwork_item(
            &mut conn, &store, Some(&ext_art), &il_id, 0, 0, &not_idle, gate.cancel_notify(),
        ));
        assert_eq!(out, ArtworkProcessOutcome::Cancelled);
    }

    // Even a provider returning successful bytes after playback starts cannot persist them.
    {
        let mut conn=db.conn.lock();
        let late:Arc<dyn ExternalArtworkProvider>=Arc::new(MockArtistPortraitProvider{bytes:make_png_bytes(600,600,[20,180,90]),cancel_on_return:Some(gate.clone())});
        let out=rt.block_on(process_artist_artwork_item(&mut conn,&store,Some(&late),&ar_id,0,0,&||gate.is_idle_now(),gate.cancel_notify()));
        assert_eq!(out,ArtworkProcessOutcome::Cancelled);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM artwork_items WHERE entity_kind='artist' AND entity_id=?1",[&ar_id],|r|r.get::<_,i64>(0)).unwrap(),0);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM artwork_queue WHERE entity_kind='artist' AND entity_id=?1",[&ar_id],|r|r.get::<_,i64>(0)).unwrap(),1);
        gate.set_cooldown_ms(0);
        gate.set_transport_active(false);
    }

    // Resolve Ilaiyaraaja via local artist.jpg, A. R. Rahman via external Deezer mock, Deva -> Absent
    {
        let mut conn = db.conn.lock();
        let is_idle = || true;
        assert_eq!(
            rt.block_on(process_artist_artwork_item(
                &mut conn, &store, Some(&ext_art), &il_id, 0, 0, &is_idle, gate.cancel_notify(),
            )),
            ArtworkProcessOutcome::Found
        );
        assert_eq!(
            rt.block_on(process_artist_artwork_item(
                &mut conn, &store, Some(&ext_art), &ar_id, 0, 0, &is_idle, gate.cancel_notify(),
            )),
            ArtworkProcessOutcome::Found
        );
        assert_eq!(
            rt.block_on(process_artist_artwork_item(
                &mut conn, &store, Some(&ext_art), &de_id, 0, 0, &is_idle, gate.cancel_notify(),
            )),
            ArtworkProcessOutcome::Absent
        );

        let portraits = list_enrichment_artist_portraits(&conn).unwrap();
        assert_eq!(portraits.len(), 2);
        let ar_entry = portraits.iter().find(|p| p.id == ar_id).unwrap();
        assert_eq!(ar_entry.alias_norm, "arrahman");
        assert_eq!(ar_entry.artwork_url.as_deref(), Some(format!("cadence-artist-art://{ar_id}").as_str()));

        let status1 = compute_enrichment_status(&conn, "active", None, None, None, vec![]).unwrap();
        assert_eq!(status1.total_artists, 3);
        assert_eq!(status1.artist_artwork_covered, 2);
        assert_eq!(status1.artist_artwork_coverage_percent, 66);
        let root_a_p = status1.roots.iter().find(|r| r.folder_id == "wf_a").unwrap();
        assert_eq!(root_a_p.artist_artwork_covered, 2);
        assert_eq!(root_a_p.artist_artwork_coverage_percent, 100);

        // Re-enrich root B re-queues absent Deva for portrait retry
        enqueue_rerun(&mut conn, None, Some("wf_b"), false).unwrap();
        let de_queued: i64 = conn.query_row(
            "SELECT COUNT(*) FROM artwork_queue WHERE entity_kind='artist' AND entity_id=?1",
            params![de_id],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(de_queued, 1);
    }
}

#[test]
fn universal_folder_path_and_filename_parser_handles_diverse_catalogue_layouts() {
    use super::matcher::{
        canonical_album_folder, parse_filename_evidence, parse_folder_path_evidence,
        CatalogueFolderVocabulary,
    };

    let mut vocab = CatalogueFolderVocabulary::default();
    vocab.add_language("Tamil");
    vocab.add_language("Hindi");
    vocab.add_genre("Jazz");
    vocab.add_genre("Rock");
    vocab.add_artist("Anirudh Ravichander", 10);
    vocab.add_artist_alias("Anirudh", "Anirudh Ravichander", 8);
    vocab.add_artist("Ilaiyaraaja", 12);
    vocab.add_artist_alias("Illayaraja", "Ilaiyaraaja", 6);
    vocab.add_artist("Miles Davis", 10);
    vocab.add_artist("Pink Floyd", 10);

    let roots = vec![
        "//nas.local/Music/Master".to_string(),
        "/srv/audio".to_string(),
    ];

    // 1. Language + Artist + Album
    let ev1 = parse_folder_path_evidence("//nas.local/Music/Master/Tamil/Anirudh/Kaththi", &roots, &vocab);
    assert_eq!(ev1.language.as_deref(), Some("Tamil"));
    assert_eq!(ev1.album_artist.as_deref(), Some("Anirudh Ravichander"));
    assert_eq!(ev1.album_title, "Kaththi");

    // 2. Language + Album (no artist directory)
    let ev2 = parse_folder_path_evidence("//nas.local/Music/Master/Tamil/Kumki", &roots, &vocab);
    assert_eq!(ev2.language.as_deref(), Some("Tamil"));
    assert_eq!(ev2.album_artist, None);
    assert_eq!(ev2.album_title, "Kumki");

    // 3. Genre + Artist + Year prefix + Technical rip bracket
    let ev3 = parse_folder_path_evidence("/srv/audio/Jazz/Miles Davis/1959 - Kind of Blue [FLAC]", &roots, &vocab);
    assert_eq!(ev3.genre_hint.as_deref(), Some("Jazz"));
    assert_eq!(ev3.album_artist.as_deref(), Some("Miles Davis"));
    assert_eq!(ev3.album_title, "Kind of Blue");
    assert_eq!(ev3.year_hint, Some(1959));

    // 4. Single-folder "Artist - Album"
    let ev4 = parse_folder_path_evidence("/srv/audio/Rock/Pink Floyd - The Dark Side of the Moon", &roots, &vocab);
    assert_eq!(ev4.genre_hint.as_deref(), Some("Rock"));
    assert_eq!(ev4.album_artist.as_deref(), Some("Pink Floyd"));
    assert_eq!(ev4.album_title, "The Dark Side of the Moon");

    // 5. Reversed leaf ".../<Album>/<Artist>"
    let ev5 = parse_folder_path_evidence("/srv/audio/Tamil/December Pookal CD RIP/Illayaraja", &roots, &vocab);
    assert_eq!(ev5.language.as_deref(), Some("Tamil"));
    assert_eq!(ev5.album_artist.as_deref(), Some("Ilaiyaraaja"));
    assert_eq!(ev5.album_title, "December Pookal");

    // 6. Multi-CD collapse
    let ev6 = parse_folder_path_evidence("/srv/audio/Hindi/Rockstar/CD 2", &roots, &vocab);
    assert_eq!(ev6.language.as_deref(), Some("Hindi"));
    assert_eq!(ev6.album_title, "Rockstar");
    assert_eq!(ev6.disc_number, Some(2));
    assert_eq!(
        canonical_album_folder("/srv/audio/Hindi/Rockstar/CD 1"),
        canonical_album_folder("/srv/audio/Hindi/Rockstar/CD 2")
    );

    // 7. Semantic qualifiers preserved while rip noise stripped
    let ev7 = parse_folder_path_evidence("/srv/audio/Pop/Ed Sheeran/Shape of You (Acoustic) [CD RIP]", &roots, &vocab);
    assert_eq!(ev7.album_title, "Shape of You (Acoustic)");

    // Filename evidence parsing
    let fn1 = parse_filename_evidence("01 PAKKAM VANTHU - 01 PAKKAM VANTHU (16_44_1_DSD256 PGGB).dsf");
    assert_eq!(fn1.track_number, Some(1));
    assert_eq!(fn1.clean_title, "PAKKAM VANTHU");

    let fn2 = parse_filename_evidence("1-03 Chinna Chinna Aasai.flac");
    assert_eq!(fn2.disc_number, Some(1));
    assert_eq!(fn2.track_number, Some(3));
    assert_eq!(fn2.clean_title, "Chinna Chinna Aasai");

    let fn3 = parse_filename_evidence("01 Karthik - Munbe Vaa.flac");
    assert_eq!(fn3.track_number, Some(1));
    assert_eq!(fn3.artist_hint.as_deref(), Some("Karthik"));
    assert_eq!(fn3.clean_title, "Munbe Vaa");
}

#[test]
fn duplicate_hash_detection_excludes_multicd_split_comps_and_same_stem_editions() {
    use super::schema::detect_corrupted_duplicate_releases;

    let tmp = std::env::temp_dir().join(format!("cadence_dup_detect_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    let db = AppDb::new(tmp.join("cadence.db")).unwrap();

    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp) VALUES('m1', 'Music', '/music', 'local', 'ext4', CURRENT_TIMESTAMP)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO watched_folders(id, mount_id, folder_path, display_name, scan_mode) VALUES('wf1', 'm1', '/music', 'Music', 'manual')",
            [],
        ).unwrap();

        let add_release = |id: &str, title: &str, artist: &str, folder: &str, hash: Option<&str>| {
            let fname = folder.rsplit('/').next().unwrap_or(title);
            conn.execute(
                "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, scan_cover_hash, scan_cover_source, created_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, 'embedded', CURRENT_TIMESTAMP)",
                params![id, title, folder, fname, artist, hash],
            ).unwrap();
            conn.execute(
                "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, duration_secs, format, is_online, created_at)
                 VALUES(?1 || '_t1', ?1, 'm1', ?3, ?4, ?3 || '/' || ?1 || '.flac', ?1 || '.flac', 100, 1, '01 Track', ?5, ?2, 240.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
                params![id, title, folder, fname, artist],
            ).unwrap();
        };

        // 1. Corrupted duplicate cover hash across 2 distinct albums (MUST BE FLAGGED)
        add_release("rel_dup_1", "Raavanan", "A. R. Rahman", "/music/Tamil/Harris Jayaraj/Vaaranam Aayiram", Some("badhash_1111"));
        add_release("rel_dup_2", "Raavanan", "A. R. Rahman", "/music/Tamil/HipHop Tamizha/Thani Oruvan", Some("badhash_1111"));

        // 2. Corrupted duplicate title with NO cover art (MUST BE FLAGGED)
        add_release("rel_title_1", "Alaigal Oyivathillai", "Ilaiyaraaja", "/music/Tamil/Ilaiyaraaja/Andhimantharai", None);
        add_release("rel_title_2", "Alaigal Oyivathillai", "Ilaiyaraaja", "/music/Tamil/Ilaiyaraaja/Amaran", None);

        // 3. Multi-CD album sharing same cover hash across CD1 & CD2 (MUST BE EXCLUDED)
        add_release("rel_cd_1", "Rockstar", "A. R. Rahman", "/music/Hindi/Rockstar/CD1", Some("multicd_hash"));
        add_release("rel_cd_2", "Rockstar", "A. R. Rahman", "/music/Hindi/Rockstar/CD2", Some("multicd_hash"));

        // 4. Split-compilation: 3 distinct releases inside exact same folder sharing folder cover (MUST BE EXCLUDED)
        add_release("rel_comp_1", "Film A", "Artist A", "/music/Compilations/Best Of 90s", Some("comp_hash"));
        add_release("rel_comp_2", "Film B", "Artist B", "/music/Compilations/Best Of 90s", Some("comp_hash"));
        add_release("rel_comp_3", "Film C", "Artist C", "/music/Compilations/Best Of 90s", Some("comp_hash"));

        // 5. Same-stem / semantic edition versions matching their folder names (MUST BE EXCLUDED)
        add_release("rel_ed_1", "Shape of You", "Ed Sheeran", "/music/English/Ed Sheeran/Shape of You", Some("ed_hash"));
        add_release("rel_ed_2", "Shape of You (Acoustic)", "Ed Sheeran", "/music/English/Ed Sheeran/Shape of You (Acoustic)", Some("ed_hash"));

        let report = detect_corrupted_duplicate_releases(&conn).unwrap();
        assert!(report.flagged_release_ids.contains("rel_dup_1"), "expected rel_dup_1 flagged: {report:?}");
        assert!(report.flagged_release_ids.contains("rel_dup_2"), "expected rel_dup_2 flagged: {report:?}");
        assert!(report.flagged_release_ids.contains("rel_title_1"), "expected rel_title_1 flagged");
        assert!(report.flagged_release_ids.contains("rel_title_2"), "expected rel_title_2 flagged");

        assert!(!report.flagged_release_ids.contains("rel_cd_1"), "multi-CD must not be flagged");
        assert!(!report.flagged_release_ids.contains("rel_cd_2"), "multi-CD must not be flagged");
        assert!(!report.flagged_release_ids.contains("rel_comp_1"), "split comp must not be flagged");
        assert!(!report.flagged_release_ids.contains("rel_comp_2"), "split comp must not be flagged");
        assert!(!report.flagged_release_ids.contains("rel_comp_3"), "split comp must not be flagged");
        assert!(!report.flagged_release_ids.contains("rel_ed_1"), "same-stem edition must not be flagged");
        assert!(!report.flagged_release_ids.contains("rel_ed_2"), "same-stem edition must not be flagged");
        assert_eq!(report.split_compilation_excluded_count, 3);
        assert!(report.multi_disc_collapsed_count >= 1);
        assert_eq!(report.safe_edition_excluded_count, 2);

        add_release("same_name_one", "Original Release", "Artist", "/music/Artist/Original Release", Some("cover_a"));
        add_release("same_name_two", "Original Release", "Artist", "/music/Artist/Unrelated Soundtrack", Some("cover_b"));
        let report = detect_corrupted_duplicate_releases(&conn).unwrap();
        assert!(!report.flagged_release_ids.contains("same_name_two"));
        add_release("same_name_three", "original release", "Artist", "/music/Other/Original Release", Some("cover_c"));
        let report = detect_corrupted_duplicate_releases(&conn).unwrap();
        assert!(report.flagged_release_ids.contains("same_name_two"));
        assert!(!report.flagged_release_ids.contains("same_name_one"));
        assert!(!report.flagged_release_ids.contains("same_name_three"));
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

struct FolderEvidenceMockProvider {
    seen_title: Arc<parking_lot::Mutex<Option<String>>>,
    seen_folder_mode: Arc<parking_lot::Mutex<Option<bool>>>,
    seen_track_titles: Arc<parking_lot::Mutex<Vec<String>>>,
}

impl MetadataProvider for FolderEvidenceMockProvider {
    fn name(&self) -> &'static str {
        "apple_music"
    }

    fn lookup_album<'a>(
        &'a self,
        local: &'a LocalAlbum,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        *self.seen_title.lock() = Some(local.title.clone());
        *self.seen_folder_mode.lock() = Some(local.folder_evidence_mode);
        *self.seen_track_titles.lock() = local.tracks.iter().map(|t| t.title.clone()).collect();
        Box::pin(async move {
            Ok(vec![CandidateAlbum {
                provider: "apple_music".into(),
                external_release_id: "am_kaththi_1".into(),
                album: "Kaththi (Original Motion Picture Soundtrack)".into(),
                artist: "Anirudh Ravichander".into(),
                is_va: false,
                year: Some(2014),
                original_year: Some(2014),
                mediums: 1,
                composer: Some("Anirudh Ravichander".into()),
                genre: Some("Tamil Film".into()),
                artwork_url: Some("https://example.invalid/kaththi-cover.jpg".into()),
                tracks: vec![
                    sample_cand_track(1, "Palam", "Anirudh Ravichander", 310.0),
                    sample_cand_track(2, "Selfie Pulla", "Vijay & Sunidhi Chauhan", 290.0),
                ],
            }])
        })
    }
}

struct MockCoverExtProvider {
    bytes: Vec<u8>,
}

impl ExternalArtworkProvider for MockCoverExtProvider {
    fn name(&self) -> &'static str {
        "apple_music"
    }

    fn fetch_album_cover<'a>(
        &'a self,
        _local: &'a LocalAlbum,
        _mb_release_id: Option<&'a str>,
        _artwork_url_hint: Option<&'a str>,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        let bytes = self.bytes.clone();
        Box::pin(async move { Ok((bytes, "apple_music".to_string())) })
    }

    fn fetch_artist_portrait<'a>(
        &'a self,
        _artist_name: &'a str,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        Box::pin(async { Err(ProviderError::NotFound) })
    }
}

#[test]
fn folder_evidence_worker_ignores_polluted_tags_and_replaces_duplicate_cover() {
    use super::handle_enrichment_request;
    use super::schema::enqueue_duplicate_hash_folder_enrichment;
    use std::collections::HashMap;

    let tmp = std::env::temp_dir().join(format!("cadence_fe_worker_{}", uuid::Uuid::new_v4()));
    let folder1 = tmp.join("Master").join("Tamil").join("Anirudh").join("Kaththi");
    let folder2 = tmp.join("Master").join("Tamil").join("Deva").join("Baasha");
    std::fs::create_dir_all(&folder1).unwrap();
    std::fs::create_dir_all(&folder2).unwrap();

    // Put a large local folder.jpg (1000x1000) in folder1 so only duplicate-polluted logic overrides it
    let polluted_png = make_png_bytes(1000, 1000, [200, 10, 10]);
    std::fs::write(folder1.join("folder.jpg"), &polluted_png).unwrap();

    let db = AppDb::new(tmp.join("cadence.db")).unwrap();
    let store = ImageStore::new(tmp.join("artwork"));
    let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));

    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        let watched = tmp.join("Master").to_string_lossy().to_string();
        conn.execute(
            "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp) VALUES('m1', 'Master', ?1, 'local', 'ntfs', CURRENT_TIMESTAMP)",
            params![watched],
        ).unwrap();
        conn.execute(
            "INSERT INTO watched_folders(id, mount_id, folder_path, display_name, scan_mode) VALUES('wf_m', 'm1', ?1, 'Master', 'manual')",
            params![watched],
        ).unwrap();
        conn.execute(
            "INSERT INTO canonical_artists(id, name, portrait_status, created_at) VALUES('ca_ani', 'Anirudh Ravichander', 'pending', CURRENT_TIMESTAMP)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO artist_aliases(alias_norm, canonical_artist_id) VALUES('anirudh', 'ca_ani')",
            [],
        ).unwrap();

        let f1_str = folder1.to_string_lossy().to_string();
        let f2_str = folder2.to_string_lossy().to_string();
        conn.execute(
            "INSERT INTO releases(id, title, artist_credit, folder_path, folder_name, scan_cover_hash, scan_cover_source, created_at)
             VALUES('rel_k', 'Alaigal Oyivathillai', 'Ilaiyaraaja', ?1, 'Kaththi', 'dup_cover_123', 'folder', CURRENT_TIMESTAMP)",
            params![f1_str],
        ).unwrap();
        conn.execute(
            "INSERT INTO releases(id, title, artist_credit, folder_path, folder_name, scan_cover_hash, scan_cover_source, created_at)
             VALUES('rel_b', 'Alaigal Oyivathillai', 'Ilaiyaraaja', ?1, 'Baasha', 'dup_cover_123', 'folder', CURRENT_TIMESTAMP)",
            params![f2_str],
        ).unwrap();

        // Polluted file tags on tracks, but accurate file_name + duration
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, genre, track_number, duration_secs, format, is_online, created_at)
             VALUES('t_k1', 'rel_k', 'm1', ?2, 'Kaththi', ?1, '01 Palam.flac', 100, 1, 'Wrong Tag 1', 'Wrong Artist', 'Alaigal Oyivathillai', 'Tamil', 1, 310.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
            params![folder1.join("01 Palam.flac").to_string_lossy().to_string(), f1_str],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, genre, track_number, duration_secs, format, is_online, created_at)
             VALUES('t_k2', 'rel_k', 'm1', ?2, 'Kaththi', ?1, '02 Selfie Pulla.flac', 100, 1, 'Wrong Tag 2', 'Wrong Artist', 'Alaigal Oyivathillai', 'Tamil', 2, 290.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
            params![folder1.join("02 Selfie Pulla.flac").to_string_lossy().to_string(), f1_str],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, genre, track_number, duration_secs, format, is_online, created_at)
             VALUES('t_b1', 'rel_b', 'm1', ?2, 'Baasha', ?1, '01 Style Style.flac', 100, 1, 'Wrong Tag 3', 'Wrong Artist', 'Alaigal Oyivathillai', 'Tamil', 1, 280.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
            params![folder2.join("01 Style Style.flac").to_string_lossy().to_string(), f2_str],
        ).unwrap();
    }

    // Exercise enrichment.audit and enrichment.control rerun_duplicates APIs
    let track_map = HashMap::new();
    let (audit_resp, _) = handle_enrichment_request(&db, &gate, "enrichment.audit", &json!({}), &track_map);
    assert_eq!(audit_resp["ok"], true, "{audit_resp}");
    assert_eq!(audit_resp["data"]["summary"]["duplicateCoverClusterCount"], 1);
    assert_eq!(audit_resp["data"]["summary"]["flaggedReleaseCount"], 2);

    let (ctrl_resp, _) = handle_enrichment_request(
        &db,
        &gate,
        "enrichment.control",
        &json!({ "action": "rerun_duplicates" }),
        &track_map,
    );
    assert_eq!(ctrl_resp["ok"], true, "{ctrl_resp}");

    {
        let mut conn = db.conn.lock();
        let _ = enqueue_duplicate_hash_folder_enrichment(&mut conn, true, false).unwrap();
        let route: String = conn
            .query_row("SELECT enrichment_route FROM enrichment_album_state WHERE release_id='rel_k'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(route, "folder_evidence");
    }

    let seen_title = Arc::new(parking_lot::Mutex::new(None));
    let seen_folder_mode = Arc::new(parking_lot::Mutex::new(None));
    let seen_track_titles = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let providers: Vec<Arc<dyn MetadataProvider>> = vec![Arc::new(FolderEvidenceMockProvider {
        seen_title: Arc::clone(&seen_title),
        seen_folder_mode: Arc::clone(&seen_folder_mode),
        seen_track_titles: Arc::clone(&seen_track_titles),
    })];
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();

    {
        let mut conn = db.conn.lock();
        let changed = rt.block_on(process_text_enrichment_album(&mut conn, "rel_k", &providers, &gate, None));
        assert!(changed);
    }

    assert_eq!(seen_folder_mode.lock().unwrap(), true);
    assert_eq!(seen_title.lock().as_deref(), Some("Kaththi"));
    assert_eq!(*seen_track_titles.lock(), vec!["Palam".to_string(), "Selfie Pulla".to_string()]);

    {
        let conn = db.conn.lock();
        let detail = get_enrichment_album_detail(&conn, "rel_k").unwrap().unwrap();
        assert_eq!(detail.enrichment_route, "folder_evidence");
        assert!(detail.folder_evidence.is_some());
        let alb_ov = detail.overlays.iter().find(|o| o.entity_type == "release" && o.field_name == "album").unwrap();
        assert!(alb_ov.value_text.as_deref().unwrap_or("").contains("Kaththi"));
    }

    // Verify artwork worker refuses to short-circuit on polluted 1000x1000 local folder.jpg and replaces it externally
    let ext_art: Arc<dyn ExternalArtworkProvider> = Arc::new(MockCoverExtProvider {
        bytes: make_png_bytes(600, 600, [10, 40, 220]),
    });
    {
        let mut conn = db.conn.lock();
        let is_idle = || true;
        let out = rt.block_on(process_album_artwork_item(
            &mut conn, &GateRegistry::new(), &store, Some(&ext_art), "rel_k", 0, 0, 500, true, &is_idle, gate.cancel_notify(),
        ));
        assert_eq!(out, ArtworkProcessOutcome::Found);
        let (art_status, art_source): (String, String) = conn
            .query_row(
                "SELECT status, source FROM artwork_items WHERE entity_kind='album' AND entity_id='rel_k'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(art_status, "found");
        assert_eq!(art_source, "external:apple_music");
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn indic_phonetic_folding_matches_transliteration_variants() {
    use super::matcher::flexible_text_dist;

    assert!(flexible_text_dist("Devar Magan", "Thevar Magan") <= 0.05);
    assert!(flexible_text_dist("Naayagan", "Nayakan") <= 0.05);
    assert!(flexible_text_dist("Ejaman", "Yejaman") <= 0.05);
    assert!(flexible_text_dist("Nattupura Pattu", "Naattupura Paattu") <= 0.05);
    assert!(flexible_text_dist("Alaigal", "Amaran") > 0.5);
}

struct PartialTrackMatchProvider;
impl MetadataProvider for PartialTrackMatchProvider {
    fn name(&self) -> &'static str {
        "apple_music"
    }
    fn lookup_album<'a>(
        &'a self,
        _local: &'a LocalAlbum,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        Box::pin(async move {
            Ok(vec![CandidateAlbum {
                provider: "apple_music".into(),
                external_release_id: "am_devar_1".into(),
                album: "Thevar Magan (Original Motion Picture Soundtrack)".into(),
                artist: "Ilaiyaraaja".into(),
                is_va: false,
                year: Some(1992),
                original_year: Some(1992),
                mediums: 1,
                composer: Some("Ilaiyaraaja".into()),
                genre: Some("Tamil Film".into()),
                artwork_url: Some("https://example.invalid/thevar-magan.jpg".into()),
                tracks: vec![
                    sample_cand_track(1, "Inji Iduppazhaga", "S. Janaki", 220.0),
                    sample_cand_track(2, "Potri Paadadi Penne", "Shivaji Ganesan", 280.0),
                    sample_cand_track(3, "Bonus Theme", "Ilaiyaraaja", 120.0),
                ],
            }])
        })
    }
}

struct EmptyProvider;
impl MetadataProvider for EmptyProvider {
    fn name(&self) -> &'static str {
        "musicbrainz"
    }
    fn lookup_album<'a>(
        &'a self,
        _local: &'a LocalAlbum,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

#[test]
fn folder_evidence_applies_release_overlay_on_track_mismatch_and_nomatch_fallback() {
    let tmp = std::env::temp_dir().join(format!("cadence_fe_fallback_{}", uuid::Uuid::new_v4()));
    let folder_dm = tmp.join("Master").join("Ilaiyaraaja").join("Devar Magan");
    let folder_nm = tmp.join("Master").join("Ilaiyaraaja").join("Bhairavi");
    std::fs::create_dir_all(&folder_dm).unwrap();
    std::fs::create_dir_all(&folder_nm).unwrap();

    let db = AppDb::new(tmp.join("cadence.db")).unwrap();
    let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));

    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        let watched = tmp.join("Master").to_string_lossy().to_string();
        conn.execute(
            "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp) VALUES('m1', 'Master', ?1, 'local', 'ext4', CURRENT_TIMESTAMP)",
            params![watched],
        ).unwrap();
        conn.execute(
            "INSERT INTO watched_folders(id, mount_id, folder_path, display_name, scan_mode) VALUES('wf1', 'm1', ?1, 'Master', 'manual')",
            params![watched],
        ).unwrap();
        conn.execute(
            "INSERT INTO canonical_artists(id, name, portrait_status, created_at) VALUES('ca_il', 'Ilaiyaraaja', 'pending', CURRENT_TIMESTAMP)",
            [],
        ).unwrap();

        let dm_str = folder_dm.to_string_lossy().to_string();
        let nm_str = folder_nm.to_string_lossy().to_string();
        for (rid, fstr) in [("rel_dm", &dm_str), ("rel_nm", &nm_str)] {
            conn.execute(
                "INSERT INTO releases(id, title, artist_credit, folder_path, folder_name, scan_cover_hash, scan_cover_source, created_at)
                 VALUES(?1, 'Alaigal Oyivathillai', 'Ilayaraja', ?2, ?1, 'same_bad_hash', 'embedded', CURRENT_TIMESTAMP)",
                params![rid, fstr],
            ).unwrap();
            conn.execute(
                "INSERT INTO enrichment_album_state(release_id, status, enrichment_route) VALUES(?1, 'pending', 'folder_evidence')",
                params![rid],
            ).unwrap();
        }
        // rel_dm has 2 of 3 tracks (triggers TRACK_COUNT_MISMATCH veto)
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, duration_secs, format, is_online, created_at)
             VALUES('t_dm1', 'rel_dm', 'm1', ?2, 'Devar Magan', ?1, '01 Inji Iduppazhaga.wav', 100, 1, 'Wrong1', 'Wrong', 'Alaigal Oyivathillai', 1, 220.0, 'WAV', 1, CURRENT_TIMESTAMP)",
            params![folder_dm.join("01 Inji Iduppazhaga.wav").to_string_lossy().to_string(), dm_str],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, duration_secs, format, is_online, created_at)
             VALUES('t_dm2', 'rel_dm', 'm1', ?2, 'Devar Magan', ?1, '02 Potri Paadadi Penne.wav', 100, 1, 'Wrong2', 'Wrong', 'Alaigal Oyivathillai', 2, 280.0, 'WAV', 1, CURRENT_TIMESTAMP)",
            params![folder_dm.join("02 Potri Paadadi Penne.wav").to_string_lossy().to_string(), dm_str],
        ).unwrap();
        // rel_nm has tracks that receive 0 candidates online
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, duration_secs, format, is_online, created_at)
             VALUES('t_nm1', 'rel_nm', 'm1', ?2, 'Bhairavi', ?1, '01 Nandu Ooruthu.wav', 100, 1, 'Wrong3', 'Wrong', 'Alaigal Oyivathillai', 1, 250.0, 'WAV', 1, CURRENT_TIMESTAMP)",
            params![folder_nm.join("01 Nandu Ooruthu.wav").to_string_lossy().to_string(), nm_str],
        ).unwrap();
    }

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let partial_provs: Vec<Arc<dyn MetadataProvider>> = vec![Arc::new(PartialTrackMatchProvider)];
    let empty_provs: Vec<Arc<dyn MetadataProvider>> = vec![Arc::new(EmptyProvider)];

    {
        let mut conn = db.conn.lock();
        let changed_dm = rt.block_on(process_text_enrichment_album(&mut conn, "rel_dm", &partial_provs, &gate, None));
        assert!(changed_dm);
        let det_dm = get_enrichment_album_detail(&conn, "rel_dm").unwrap().unwrap();
        assert_eq!(det_dm.status, "needs_review");
        let ov_dm = det_dm.overlays.iter().find(|o| o.entity_type == "release" && o.field_name == "album").unwrap();
        assert_eq!(ov_dm.value_text.as_deref(), Some("Thevar Magan (Original Motion Picture Soundtrack)"));
        assert_eq!(ov_dm.provider.as_deref(), Some("apple_music"));

        let changed_nm = rt.block_on(process_text_enrichment_album(&mut conn, "rel_nm", &empty_provs, &gate, None));
        assert!(changed_nm);
        let det_nm = get_enrichment_album_detail(&conn, "rel_nm").unwrap().unwrap();
        assert_eq!(det_nm.status, "no_match");
        let ov_nm = det_nm.overlays.iter().find(|o| o.entity_type == "release" && o.field_name == "album").unwrap();
        assert_eq!(ov_nm.value_text.as_deref(), Some("Bhairavi"));
        assert_eq!(ov_nm.provider.as_deref(), Some("folder_evidence"));
        let ov_art = det_nm.overlays.iter().find(|o| o.entity_type == "release" && o.field_name == "album_artist").unwrap();
        assert_eq!(ov_art.value_text.as_deref(), Some("Ilaiyaraaja"));
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

struct NotFoundCoverProvider;
impl ExternalArtworkProvider for NotFoundCoverProvider {
    fn name(&self) -> &'static str {
        "apple_music"
    }
    fn fetch_album_cover<'a>(
        &'a self,
        _local: &'a LocalAlbum,
        _mb_release_id: Option<&'a str>,
        _artwork_url_hint: Option<&'a str>,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        Box::pin(async { Err(ProviderError::NotFound) })
    }
    fn fetch_artist_portrait<'a>(
        &'a self,
        _artist_name: &'a str,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        Box::pin(async { Err(ProviderError::NotFound) })
    }
}

#[test]
fn polish_strips_dash_copy_suffix_prefers_canonical_artist_and_suppresses_polluted_cover() {
    use super::matcher::{clean_folder_album_title, CatalogueFolderVocabulary};

    // 1. Copy suffix cleanup: "Sethu - 2" -> "Sethu"
    let (cleaned, y, ed) = clean_folder_album_title("Sethu - 2");
    assert_eq!(cleaned, "Sethu");
    assert_eq!(y, None);
    assert_eq!(ed.as_deref(), Some("2"));

    // 2. Canonical artist priority: higher-weight "Ilaiyaraaja" beats polluted lower-weight exact "Ilayaraja"
    let mut vocab = CatalogueFolderVocabulary::default();
    vocab.add_artist("Ilayaraja", 131);
    vocab.add_artist("Ilaiyaraaja", 500);
    assert_eq!(vocab.match_artist("Ilayaraja").as_deref(), Some("Ilaiyaraaja"));

    // 3. Polluted duplicate local cover is suppressed (status='absent', engine_artwork cleared) when external misses
    let tmp = std::env::temp_dir().join(format!("cadence_suppress_cover_{}", uuid::Uuid::new_v4()));
    let folder1 = tmp.join("Master").join("Ilaiyaraaja").join("Senthamil Pattu");
    let folder2 = tmp.join("Master").join("Ilaiyaraaja").join("Sethu - 2");
    std::fs::create_dir_all(&folder1).unwrap();
    std::fs::create_dir_all(&folder2).unwrap();
    let bad_png = make_png_bytes(600, 600, [220, 40, 20]);
    std::fs::write(folder1.join("folder.jpg"), &bad_png).unwrap();

    let db = AppDb::new(tmp.join("cadence.db")).unwrap();
    let store = ImageStore::new(tmp.join("artwork"));
    let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();

    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        let watched = tmp.join("Master").to_string_lossy().to_string();
        conn.execute(
            "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp) VALUES('m1', 'Master', ?1, 'local', 'ext4', CURRENT_TIMESTAMP)",
            params![watched],
        ).unwrap();
        conn.execute(
            "INSERT INTO watched_folders(id, mount_id, folder_path, display_name, scan_mode) VALUES('wf1', 'm1', ?1, 'Master', 'manual')",
            params![watched],
        ).unwrap();
        let f1 = folder1.to_string_lossy().to_string();
        let f2 = folder2.to_string_lossy().to_string();
        conn.execute(
            "INSERT INTO releases(id, title, artist_credit, folder_path, folder_name, front_cover_url, scan_cover_hash, scan_cover_source, created_at)
             VALUES('rel_sp', 'Alaigal Oyivathillai', 'Ilaiyaraaja', ?1, 'Senthamil Pattu', 'cadence-art://rel_sp', 'dup_alaigal', 'folder', CURRENT_TIMESTAMP)",
            params![f1],
        ).unwrap();
        conn.execute(
            "INSERT INTO releases(id, title, artist_credit, folder_path, folder_name, scan_cover_hash, scan_cover_source, created_at)
             VALUES('rel_s2', 'Alaigal Oyivathillai', 'Ilaiyaraaja', ?1, 'Sethu - 2', 'dup_alaigal', 'folder', CURRENT_TIMESTAMP)",
            params![f2],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, duration_secs, format, is_online, created_at)
             VALUES('t_sp1', 'rel_sp', 'm1', ?2, 'Senthamil Pattu', ?1, '01 Solli Solli.wav', 100, 1, 'Song', 'Ilaiyaraaja', 'Alaigal Oyivathillai', 1, 240.0, 'WAV', 1, CURRENT_TIMESTAMP)",
            params![folder1.join("01 Solli Solli.wav").to_string_lossy().to_string(), f1],
        ).unwrap();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, duration_secs, format, is_online, created_at)
             VALUES('t_s2_1', 'rel_s2', 'm1', ?2, 'Sethu - 2', ?1, '01 Kaana Karunguyile.wav', 100, 1, 'Song2', 'Ilaiyaraaja', 'Alaigal Oyivathillai', 1, 240.0, 'WAV', 1, CURRENT_TIMESTAMP)",
            params![folder2.join("01 Kaana Karunguyile.wav").to_string_lossy().to_string(), f2],
        ).unwrap();
        conn.execute(
            "INSERT INTO enrichment_album_state(release_id, status, enrichment_route, folder_evidence_json)
             VALUES('rel_sp', 'no_match', 'folder_evidence', '{\"albumTitle\":\"Senthamil Pattu\",\"albumArtist\":\"Ilaiyaraaja\"}')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO engine_artwork(release_id, etag, jpeg) VALUES('rel_sp', 'art_bad', X'FFD8FFE0')",
            [],
        ).unwrap();
    }

    let ext_miss: Arc<dyn ExternalArtworkProvider> = Arc::new(NotFoundCoverProvider);
    {
        let mut conn = db.conn.lock();
        let is_idle = || true;
        // First pass with allow_external=false defers instead of persisting corrupted local art
        let pass1 = rt.block_on(process_album_artwork_item(
            &mut conn, &GateRegistry::new(), &store, Some(&ext_miss), "rel_sp", 0, 0, 500, false, &is_idle, gate.cancel_notify(),
        ));
        assert_eq!(pass1, ArtworkProcessOutcome::RetryLater(5));

        // External miss on polluted cover clears engine_artwork & sets status='absent'
        let pass2 = rt.block_on(process_album_artwork_item(
            &mut conn, &GateRegistry::new(), &store, Some(&ext_miss), "rel_sp", 0, 0, 500, true, &is_idle, gate.cancel_notify(),
        ));
        assert_eq!(pass2, ArtworkProcessOutcome::Absent);

        let art_status: String = conn
            .query_row("SELECT status FROM artwork_items WHERE entity_kind='album' AND entity_id='rel_sp'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(art_status, "absent");

        let engine_art_cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM engine_artwork WHERE release_id='rel_sp'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(engine_art_cnt, 0);
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn transient_defer_never_exhausts_and_honors_provider_deadline() {
    use super::worker::compute_transient_defer_secs;
    for (attempt, delay) in [60, 300, 900, 1800, 1800, 1800, 1800].into_iter().enumerate() {
        assert_eq!(compute_transient_defer_secs(attempt as i64, None, false), Some(delay));
        assert_eq!(compute_transient_defer_secs(attempt as i64, None, true), Some(delay));
    }
    assert_eq!(compute_transient_defer_secs(100, None, false), Some(1800));
    assert_eq!(compute_transient_defer_secs(0, Some(Duration::from_secs(21600)), true), Some(21600));
}

#[test]
fn folder_seed_handles_missing_covers_and_unknown_titles_once() {
    use super::schema::{detect_corrupted_duplicate_releases, enqueue_folder_evidence_candidates};
    let db = AppDb::new(temp_dir("coverless-route").join("test.db")).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp) VALUES('m', 'M', 'C:/Music', 'local', 'ntfs', CURRENT_TIMESTAMP)", []).unwrap();
    for (id, title, folder, cover) in [
        ("missing", "Missing Album", "Missing Album", None),
        ("healthy", "Healthy Album", "Healthy Album", Some("valid")),
        ("unknown", "  uNkNoWn Album (Boys)", "Boys", Some("boys-cover")),
        ("blank", " ", "Kaadhalan", Some("kaadhalan-cover")),
    ] {
        conn.execute("INSERT INTO releases(id, title, artist_credit, folder_path, folder_name, scan_cover_hash, created_at) VALUES(?1, ?2, 'Artist', ?3, ?4, ?5, CURRENT_TIMESTAMP)", params![id, title, format!("C:/Music/{folder}"), folder, cover]).unwrap();
        conn.execute("INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, genre, track_number, duration_secs, format, is_online, created_at) VALUES(?1, ?2, 'm', ?3, ?4, ?5, 'song.flac', 100, 1, 'Song', 'Artist', ?4, '', 1, 100, 'FLAC', 1, CURRENT_TIMESTAMP)", params![format!("t-{id}"), id, format!("C:/Music/{folder}"), folder, format!("C:/Music/{folder}/song.flac")]).unwrap();
    }
    let report = detect_corrupted_duplicate_releases(&conn).unwrap();
    assert!(report.coverless_release_ids.contains("missing"));
    assert!(!report.coverless_release_ids.contains("healthy"));
    assert!(!report.flagged_release_ids.contains("missing"));
    assert!(report.missing_title_release_ids.contains("unknown"));
    assert!(report.missing_title_release_ids.contains("blank"));
    assert!(!report.coverless_release_ids.contains("unknown"));
    assert!(!report.flagged_release_ids.contains("unknown"));
    assert_eq!(enqueue_folder_evidence_candidates(&mut conn).unwrap(), 3);
    assert_eq!(enqueue_folder_evidence_candidates(&mut conn).unwrap(), 0);
    let route: String = conn.query_row("SELECT enrichment_route FROM enrichment_album_state WHERE release_id='missing'", [], |r| r.get(0)).unwrap();
    assert_eq!(route, "folder_evidence");
    let gate = EnrichmentIdleGate::new(Arc::new(GateRegistry::new()));
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert!(runtime.block_on(process_text_enrichment_album(&mut conn, "unknown", &[], &gate, None)));
    let (title, cover): (String, String) = conn.query_row(
        "SELECT o.value_text, r.scan_cover_hash FROM releases r JOIN metadata_overlays o
         ON o.entity_type='release' AND o.entity_id=r.id AND o.field_name='album' WHERE r.id='unknown'",
        [], |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    assert_eq!((title.as_str(), cover.as_str()), ("Boys", "boys-cover"));
}

#[test]
fn audit_and_batch_rerun_guard_transport_before_database_access() {
    let db = AppDb::new(temp_dir("audit-guard").join("test.db")).unwrap();
    let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
    gate.set_transport_active(true);
    let (flow, _) = super::handle_enrichment_request(&db, &gate, "enrichment.flow", &json!({}), &std::collections::HashMap::new());
    assert_eq!(flow, json!({"ok":true,"data":null}));
    for (op, request) in [("enrichment.audit", json!({})), ("enrichment.audit", json!({"includeScheduler":true})), ("enrichment.control", json!({"action":"rerun_all"}))] {
        let (response, _) = super::handle_enrichment_request(&db, &gate, op, &request, &std::collections::HashMap::new());
        assert_eq!(response["error"]["code"], "transport_busy");
    }
}

#[test]
fn is_missing_track_artist_detects_placeholders_and_preserves_real_artists() {
    use super::matcher::is_missing_track_artist;

    for missing in [
        "",
        "   ",
        "Unknown",
        "Unknown Artist",
        "unknown album",
        "unknown title",
        "Unknown Performer",
        "Untitled",
        "[Untitled]",
        "Untitled Album",
        "none",
        "N/A",
        "na",
        "null",
        "undefined",
        "blank",
        "Artist",
        "Album",
        "Various",
        "Various Artists",
        "VA",
        "V.A.",
        "v/a",
        "Untagged",
        "0000",
        "1234",
        "---",
        "12-34",
        "?",
        "???",
        "Track 01",
        "Track01",
        "audiotrack 04",
        "track_12",
        "CD 1",
        "Disc 2",
    ] {
        assert!(is_missing_track_artist(missing), "expected missing for {missing:?}");
    }

    for valid in [
        "S. P. Balasubrahmanyam",
        "A. R. Rahman",
        "Track",
        "The Trackers",
        "10cc",
        "2Pac",
        "U2",
    ] {
        assert!(!is_missing_track_artist(valid), "expected valid artist for {valid:?}");
    }
}

#[test]
fn track_artist_coverage_multi_root_bucketing_overlays_and_complete_gate() {
    let dir = temp_dir("cadence-track-artist-coverage");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let conn = db.conn.lock();
    ensure_schema(&conn).unwrap();

    // Two mounts so single-mount fallback does not cross-assign m_nas vs m_local,
    // plus /music/ost vs /music/ost2 on the same mount to verify prefix boundaries.
    conn.execute(
        "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp)
         VALUES('m_nas', 'NAS', '//nas/music', 'network_smb', 'cifs', CURRENT_TIMESTAMP),
               ('m_local', 'Local', '/music', 'local', 'ext4', CURRENT_TIMESTAMP)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO watched_folders(id, mount_id, folder_path, display_name, scan_mode, is_enabled)
         VALUES('wf_unc', 'm_nas', '//?/UNC/nas/music/ost', 'NAS OST', 'manual', 1),
               ('wf_ost', 'm_local', '/music/ost', 'OST', 'manual', 1),
               ('wf_ost2', 'm_local', '/music/ost2', 'OST2', 'manual', 1)",
        [],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, composer_name, created_at)
         VALUES('rel_unc', 'Roja', '//?/UNC/nas/music/ost/Roja', 'Roja', 'A. R. Rahman', 'A. R. Rahman', CURRENT_TIMESTAMP),
               ('rel_ost', 'Mouna Ragam', '/music/ost/Mouna Ragam', 'Mouna Ragam', 'Ilaiyaraaja', 'Ilaiyaraaja', CURRENT_TIMESTAMP),
               ('rel_ost2', 'Thalapathi', '/music/ost2/Thalapathi', 'Thalapathi', 'Ilaiyaraaja', 'Ilaiyaraaja', CURRENT_TIMESTAMP)",
        [],
    )
    .unwrap();

    // Every album starts auto_applied / covered for artwork so album/artwork queues are empty.
    for rid in ["rel_unc", "rel_ost", "rel_ost2"] {
        conn.execute(
            "INSERT INTO enrichment_album_state(release_id, status, raw_signature) VALUES(?1, 'auto_applied', 'sig')",
            params![rid],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO artwork_items(entity_kind, entity_id, status) VALUES('album', ?1, 'found')",
            params![rid],
        )
        .unwrap();
    }

    // Track 1 (wf_unc): raw missing "Unknown Artist", composer-only "Ilaiyaraaja", album_artist "A. R. Rahman",
    // PLUS an auto overlay "S. P. Balasubrahmanyam" -> known!
    conn.execute(
        "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, album_artist, composer, track_number, disc_number, duration_secs, format, is_online, created_at)
         VALUES('t_unc_known', 'rel_unc', 'm_nas', '//?/UNC/nas/music/ost/Roja', 'Roja', '//nas/music/ost/Roja/01.flac', '01.flac', 100, 1, 'Kadhal Rojave', 'Unknown Artist', 'Roja', 'A. R. Rahman', 'A. R. Rahman', 1, 1, 240.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO metadata_overlays(entity_type, entity_id, field_name, value_text, origin, provider, locked)
         VALUES('track', 't_unc_known', 'track_artist', 'S. P. Balasubrahmanyam', 'auto', 'musicbrainz', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO enrichment_track_state(track_id, release_id, status)
         VALUES('t_unc_known', 'rel_unc', 'resolved_auto')",
        [],
    )
    .unwrap();

    // Track 2 (wf_unc): raw "Unknown Artist" with composer + album_artist set, NO overlay -> STILL missing!
    conn.execute(
        "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, album_artist, composer, track_number, disc_number, duration_secs, format, is_online, created_at)
         VALUES('t_unc_missing', 'rel_unc', 'm_nas', '//?/UNC/nas/music/ost/Roja', 'Roja', '//nas/music/ost/Roja/02.flac', '02.flac', 100, 1, 'Chinna Chinna', 'Unknown Artist', 'Roja', 'A. R. Rahman', 'A. R. Rahman', 2, 1, 240.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO enrichment_track_state(track_id, release_id, status)
         VALUES('t_unc_missing', 'rel_unc', 'pending')",
        [],
    )
    .unwrap();

    // Track 3 (wf_ost): missing "Track 01" with needs_review, and empty release_id!
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute(
        "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, album_artist, composer, track_number, disc_number, duration_secs, format, is_online, created_at)
         VALUES('t_ost_norel', '', 'm_local', '/music/ost/Loose', 'Loose', '/music/ost/Loose/01.flac', '01.flac', 100, 1, 'Mandram', 'Track 01', 'Mouna Ragam', 'Ilaiyaraaja', 'Ilaiyaraaja', 1, 1, 240.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    conn.execute(
        "INSERT INTO enrichment_track_state(track_id, release_id, status)
         VALUES('t_ost_norel', '', 'needs_review')",
        [],
    )
    .unwrap();

    // Track 4 (wf_ost2): known performer "K. J. Yesudas" under /music/ost2 (must NOT bleed into /music/ost)
    conn.execute(
        "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, album_artist, composer, track_number, disc_number, duration_secs, format, is_online, created_at)
         VALUES('t_ost2_known', 'rel_ost2', 'm_local', '/music/ost2/Thalapathi', 'Thalapathi', '/music/ost2/Thalapathi/01.flac', '01.flac', 100, 1, 'Kaattu Kuyilu', 'K. J. Yesudas', 'Thalapathi', 'Ilaiyaraaja', 'Ilaiyaraaja', 1, 1, 240.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
        [],
    )
    .unwrap();

    // Seed canonical artists + track_artist_credits:
    // - A. R. Rahman (Composer only, on rel_unc)
    // - S. P. Balasubrahmanyam (Primary, on t_unc_known)
    // - Ilaiyaraaja (Composer only, on t_ost_norel + t_ost2_known)
    // - K. J. Yesudas (Primary, on t_ost2_known)
    // - V.A. (placeholder, must be ignored)
    conn.execute(
        "INSERT INTO canonical_artists(id, name, primary_role, created_at)
         VALUES('art_ar', 'A. R. Rahman', 'Composer', CURRENT_TIMESTAMP),
               ('art_spb', 'S. P. Balasubrahmanyam', 'Primary', CURRENT_TIMESTAMP),
               ('art_il', 'Ilaiyaraaja', 'Composer', CURRENT_TIMESTAMP),
               ('art_kjy', 'K. J. Yesudas', 'Primary', CURRENT_TIMESTAMP),
               ('art_va', 'V.A.', 'Primary', CURRENT_TIMESTAMP)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO track_artist_credits(track_id, canonical_artist_id, role, credit_order)
         VALUES('t_unc_known', 'art_spb', 'Primary', 0),
               ('t_unc_known', 'art_ar', 'Composer', 1),
               ('t_unc_missing', 'art_ar', 'Composer', 0),
               ('t_unc_missing', 'art_va', 'Primary', 1),
               ('t_ost_norel', 'art_il', 'Composer', 0),
               ('t_ost2_known', 'art_kjy', 'Primary', 0),
               ('t_ost2_known', 'art_il', 'Composer', 1)",
        [],
    )
    .unwrap();

    let status = compute_enrichment_status(&conn, "active", None, None, None, vec![]).unwrap();
    // Global track_artists_pending == 1 -> must NOT be "complete" even though albums & artwork are idle!
    assert_eq!(status.state, "active");
    assert_eq!(status.total_tracks, 4);
    assert_eq!(status.known_track_artists, 2);
    assert_eq!(status.missing_track_artists, 2);
    assert_eq!(status.track_artist_coverage_percent, 50);
    assert_eq!(status.track_artists_pending, 1);
    assert_eq!(status.track_artists_needs_review, 1);
    assert_eq!(status.track_artists_auto_applied, 1);
    // Portrait artists: art_ar, art_spb, art_il, art_kjy (art_va ignored; art_il included even with empty release_id)
    assert_eq!(status.total_artists, 4);
    // Performer artists: only art_spb and art_kjy (Primary/Featured/Performer)
    assert_eq!(status.performer_artists_count, 2);

    let r_unc = status.roots.iter().find(|r| r.folder_id == "wf_unc").unwrap();
    assert_eq!(r_unc.total_tracks, 2);
    assert_eq!(r_unc.known_track_artists, 1);
    assert_eq!(r_unc.missing_track_artists, 1);
    assert_eq!(r_unc.track_artist_coverage_percent, 50);
    assert_eq!(r_unc.track_artists_pending, 1);
    assert_eq!(r_unc.track_artists_auto_applied, 1);
    assert_eq!(r_unc.total_artists, 2);
    assert_eq!(r_unc.performer_artists_count, 1);

    let r_ost = status.roots.iter().find(|r| r.folder_id == "wf_ost").unwrap();
    assert_eq!(r_ost.total_tracks, 1);
    assert_eq!(r_ost.known_track_artists, 0);
    assert_eq!(r_ost.missing_track_artists, 1);
    assert_eq!(r_ost.track_artists_needs_review, 1);
    assert_eq!(r_ost.total_artists, 1);
    assert_eq!(r_ost.performer_artists_count, 0);

    let r_ost2 = status.roots.iter().find(|r| r.folder_id == "wf_ost2").unwrap();
    assert_eq!(r_ost2.total_tracks, 1);
    assert_eq!(r_ost2.known_track_artists, 1);
    assert_eq!(r_ost2.missing_track_artists, 0);
    assert_eq!(r_ost2.track_artist_coverage_percent, 100);
    assert_eq!(r_ost2.total_artists, 2);
    assert_eq!(r_ost2.performer_artists_count, 1);

    // Once the pending track resolves, status transitions to "complete".
    conn.execute(
        "UPDATE enrichment_track_state SET status = 'no_match' WHERE track_id = 't_unc_missing'",
        [],
    )
    .unwrap();
    let status_done = compute_enrichment_status(&conn, "active", None, None, None, vec![]).unwrap();
    assert_eq!(status_done.track_artists_pending, 0);
    assert_eq!(status_done.state, "complete");
}

#[test]
fn provenance_gates_route_soundtrack_composer_repeats_to_review_while_solo_studio_auto_applies() {
    use super::providers::parse_apple_collection_response;

    let apple_json = json!({
        "results": [
            {
                "wrapperType": "collection",
                "collectionId": 777,
                "collectionName": "Osthi (Original Motion Picture Soundtrack)",
                "artistName": "S. Thaman",
                "releaseDate": "2011-11-01T00:00:00Z"
            },
            { "wrapperType": "track", "trackId": 1, "trackNumber": 1, "trackName": "Kalasala Kalasala", "artistName": "L. R. Eswari", "artistId": 101, "trackTimeMillis": 240000 },
            { "wrapperType": "track", "trackId": 2, "trackNumber": 2, "trackName": "Pondaati", "artistName": "Ranjith", "artistId": 102, "trackTimeMillis": 250000 },
            { "wrapperType": "track", "trackId": 3, "trackNumber": 3, "trackName": "Neduvaali", "artistName": "Rahul Nambiar", "artistId": 103, "trackTimeMillis": 230000 },
            { "wrapperType": "track", "trackId": 4, "trackNumber": 4, "trackName": "Unnale Unnale", "artistName": "Rita", "artistId": 104, "trackTimeMillis": 260000 },
            { "wrapperType": "track", "trackId": 5, "trackNumber": 5, "trackName": "Vaada Vaada", "artistName": "Shankar Mahadevan", "artistId": 105, "trackTimeMillis": 220000 },
            { "wrapperType": "track", "trackId": 6, "trackNumber": 6, "trackName": "Thaman Theme", "artistName": "Vijay Yesudas", "artistId": 106, "trackTimeMillis": 210000 },
            { "wrapperType": "track", "trackId": 7, "trackNumber": 7, "trackName": "Osthi Theme 1", "artistName": "S. Thaman", "artistId": 100, "trackTimeMillis": 180000 },
            { "wrapperType": "track", "trackId": 8, "trackNumber": 8, "trackName": "Osthi Theme 2", "artistName": "S. Thaman", "artistId": 100, "trackTimeMillis": 190000 }
        ]
    });
    let cand_ost = parse_apple_collection_response(777, &apple_json).unwrap();
    assert_eq!(cand_ost.tracks[6].artist_provenance, CreditProvenance::ExplicitSameAsRelease);
    assert_eq!(cand_ost.tracks[0].artist_provenance, CreditProvenance::ExplicitTrack);

    let local_ost = LocalAlbum {
        release_id: "rel_ost".into(),
        title: "Osthi (Original Motion Picture Soundtrack)".into(),
        artist: "S. Thaman".into(),
        year: Some(2011),
        discs_total: 1,
        tracks: vec![
            sample_local_track("t1", 1, "Kalasala Kalasala", "Unknown Artist", 240.0),
            sample_local_track("t2", 2, "Pondaati", "Unknown Artist", 250.0),
            sample_local_track("t3", 3, "Neduvaali", "Unknown Artist", 230.0),
            sample_local_track("t4", 4, "Unnale Unnale", "Unknown Artist", 260.0),
            sample_local_track("t5", 5, "Vaada Vaada", "Unknown Artist", 220.0),
            sample_local_track("t6", 6, "Thaman Theme", "Unknown Artist", 210.0),
            sample_local_track("t7", 7, "Osthi Theme 1", "Unknown Artist", 180.0),
            sample_local_track("t8", 8, "Osthi Theme 2", "Unknown Artist", 190.0),
        ],
        ..Default::default()
    };
    let eval_ost = evaluate_album_candidates(&local_ost, &[cand_ost]);
    assert_eq!(eval_ost.outcome, MatchOutcome::NeedsReview);
    let prop_ost = eval_ost.proposal.unwrap();
    for i in 0..6 {
        assert!(prop_ost.tracks[i].auto_apply_fields.contains(&"track_artist".to_string()));
    }
    for i in 6..8 {
        assert!(!prop_ost.tracks[i].auto_apply_fields.contains(&"track_artist".to_string()));
        assert!(prop_ost.tracks[i].review_fields.contains(&"track_artist".to_string()));
        assert_eq!(
            prop_ost.tracks[i].review_reason.as_deref(),
            Some("soundtrack_composer_as_track_artist_suspect")
        );
    }

    // Solo studio album: ExplicitSameAsRelease auto-applies when no soundtrack/VA/distinct-vocalist cues exist.
    let solo_json = json!({
        "results": [
            {
                "wrapperType": "collection",
                "collectionId": 888,
                "collectionName": "Blue",
                "artistName": "Joni Mitchell",
                "releaseDate": "1971-06-22T00:00:00Z"
            },
            { "wrapperType": "track", "trackId": 1, "trackNumber": 1, "trackName": "All I Want", "artistName": "Joni Mitchell", "artistId": 200, "trackTimeMillis": 212000 },
            { "wrapperType": "track", "trackId": 2, "trackNumber": 2, "trackName": "My Old Man", "artistName": "Joni Mitchell", "artistId": 200, "trackTimeMillis": 214000 }
        ]
    });
    let cand_solo = parse_apple_collection_response(888, &solo_json).unwrap();
    let local_solo = LocalAlbum {
        release_id: "rel_solo".into(),
        title: "Blue".into(),
        artist: "Joni Mitchell".into(),
        year: Some(1971),
        discs_total: 1,
        tracks: vec![
            sample_local_track("s1", 1, "All I Want", "Unknown Artist", 212.0),
            sample_local_track("s2", 2, "My Old Man", "Unknown Artist", 214.0),
        ],
        ..Default::default()
    };
    let eval_solo = evaluate_album_candidates(&local_solo, &[cand_solo]);
    assert_eq!(eval_solo.outcome, MatchOutcome::AutoApply);
    let prop_solo = eval_solo.proposal.unwrap();
    assert!(prop_solo.tracks.iter().all(|t| t.auto_apply_fields.contains(&"track_artist".to_string())));
}

#[test]
fn release_inferred_credit_never_auto_applies_and_persists_structured_credits_on_explicit_tracks() {
    let dir = temp_dir("cadence-release-inferred-gate");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp)
             VALUES('m1', 'Local', ?1, 'local', 'ntfs', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, created_at)
             VALUES('rel_inf', 'Unknown Album', ?1, 'Roja', 'Unknown Artist', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, disc_number, duration_secs, format, is_online, created_at)
             VALUES('ti_1', 'rel_inf', 'm1', ?1, 'Roja', ?2, '01.flac', 100, 1, 'Theme', 'Unknown Artist', 'Unknown Album', 1, 1, 180.0, 'FLAC', 1, CURRENT_TIMESTAMP),
                   ('ti_2', 'rel_inf', 'm1', ?1, 'Roja', ?3, '02.flac', 100, 1, 'Chinna Chinna Aasai', 'Unknown Artist', 'Unknown Album', 2, 1, 295.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
            params![
                dir.to_string_lossy(),
                dir.join("01.flac").to_string_lossy(),
                dir.join("02.flac").to_string_lossy(),
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO enrichment_album_state(release_id, status) VALUES('rel_inf', 'pending')",
            [],
        )
        .unwrap();
    }

    let cand = CandidateAlbum {
        provider: "musicbrainz".into(),
        external_release_id: "mb-inf".into(),
        album: "Roja".into(),
        artist: "A. R. Rahman".into(),
        is_va: false,
        year: Some(1992),
        original_year: Some(1992),
        mediums: 1,
        composer: None,
        genre: None,
        artwork_url: None,
        tracks: vec![
            CandidateTrack {
                track_id: Some("rec-1".into()),
                title: "Theme".into(),
                artist: String::new(),
                index: 1,
                medium_index: 1,
                medium: 1,
                duration_secs: Some(180.0),
                artist_provenance: CreditProvenance::ReleaseInferred,
                inferred_release_artist: Some("A. R. Rahman".into()),
                structured_credits: Vec::new(),
            },
            CandidateTrack {
                track_id: Some("rec-2".into()),
                title: "Chinna Chinna Aasai".into(),
                artist: "Minmini".into(),
                index: 2,
                medium_index: 2,
                medium: 1,
                duration_secs: Some(295.0),
                artist_provenance: CreditProvenance::ExplicitRecording,
                inferred_release_artist: None,
                structured_credits: vec![StructuredArtistCredit {
                    name: "Minmini".into(),
                    sort_name: Some("Minmini".into()),
                    mbid: Some("mb-minmini".into()),
                    apple_artist_id: None,
                    role: "Primary".into(),
                    join_phrase: String::new(),
                    order: 0,
                }],
            },
        ],
    };

    let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
    let provider: Arc<dyn MetadataProvider> = Arc::new(MockMetadataProvider {
        calls: Arc::new(AtomicUsize::new(0)),
        delay: Duration::ZERO,
        cands: vec![cand],
    });
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let changed = {
        let mut conn = db.conn.lock();
        rt.block_on(process_text_enrichment_album(&mut conn, "rel_inf", &[provider], &gate, None))
    };
    assert!(changed);

    let conn = db.conn.lock();
    let status: String = conn
        .query_row("SELECT status FROM enrichment_album_state WHERE release_id='rel_inf'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(status, "auto_applied");

    // Track 1 (ReleaseInferred) must NOT receive any track_artist overlay
    let t1_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM metadata_overlays WHERE entity_type='track' AND entity_id='ti_1' AND field_name='track_artist'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(t1_count, 0);

    // Track 2 (ExplicitRecording) must persist value, credit_provenance, and structured_credits_json
    let (val, prov, credits_json): (String, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT value_text, credit_provenance, structured_credits_json
             FROM metadata_overlays WHERE entity_type='track' AND entity_id='ti_2' AND field_name='track_artist'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(val, "Minmini");
    assert_eq!(prov.as_deref(), Some("explicit_recording"));
    assert!(credits_json.as_deref().unwrap_or("").contains("mb-minmini"));
}

#[test]
fn granular_user_locks_preserve_sibling_tracks_and_accept_proposal_respects_locks() {
    use super::schema::is_entity_or_field_user_locked;

    let dir = temp_dir("cadence-granular-locks");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute(
        "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp)
         VALUES('m1', 'Local', ?1, 'local', 'ntfs', CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, created_at)
         VALUES('rel_g', 'Roja', ?1, 'Roja', 'A. R. Rahman', CURRENT_TIMESTAMP)",
        params![dir.to_string_lossy()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, disc_number, duration_secs, format, is_online, created_at)
         VALUES('tg_1', 'rel_g', 'm1', ?1, 'Roja', ?2, '01.flac', 100, 1, 'Song 1', 'Unknown Artist', 'Roja', 1, 1, 200.0, 'FLAC', 1, CURRENT_TIMESTAMP),
               ('tg_2', 'rel_g', 'm1', ?1, 'Roja', ?3, '02.flac', 100, 1, 'Song 2', 'Unknown Artist', 'Roja', 2, 1, 210.0, 'FLAC', 1, CURRENT_TIMESTAMP),
               ('tg_3', 'rel_g', 'm1', ?1, 'Roja', ?4, '03.flac', 100, 1, 'Theme', 'Unknown Artist', 'Roja', 3, 1, 150.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
        params![
            dir.to_string_lossy(),
            dir.join("01.flac").to_string_lossy(),
            dir.join("02.flac").to_string_lossy(),
            dir.join("03.flac").to_string_lossy(),
        ],
    )
    .unwrap();

    let proposal_json = json!({
        "provider": "musicbrainz",
        "externalReleaseId": "mb-roja",
        "album": "Roja (Remastered)",
        "albumArtist": "A. R. Rahman",
        "tracks": [
            {
                "localTrackId": "tg_1",
                "proposedArtist": "Wrong Proposed Singer",
                "artistProvenance": "explicit_track"
            },
            {
                "localTrackId": "tg_2",
                "proposedArtist": "Sujatha",
                "artistProvenance": "explicit_recording",
                "structuredCredits": [{ "name": "Sujatha", "mbid": "mb-sujatha", "role": "Primary", "joinPhrase": "", "order": 0 }]
            },
            {
                "localTrackId": "tg_3",
                "proposedArtist": "A. R. Rahman",
                "artistProvenance": "release_inferred"
            }
        ]
    })
    .to_string();
    conn.execute(
        "INSERT INTO enrichment_album_state(release_id, status, provider, external_release_id, distance, proposal_json)
         VALUES('rel_g', 'needs_review', 'musicbrainz', 'mb-roja', 0.10, ?1)",
        params![proposal_json],
    )
    .unwrap();

    // Editing only tg_1 leaves sibling tg_2 unlocked and does NOT force album status to user_locked
    apply_user_overlay(
        &mut conn,
        "rel_g",
        &Map::new(),
        &[UserTrackOverlayEdit {
            track_id: "tg_1".into(),
            title: None,
            artist: Some("Minmini".into()),
            year: None,
        }],
        "manual_edit",
        None,
    )
    .unwrap();

    let status_after_single: String = conn
        .query_row("SELECT status FROM enrichment_album_state WHERE release_id='rel_g'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(status_after_single, "needs_review");
    assert!(is_entity_or_field_user_locked(&conn, "track", "tg_1", "track_artist").unwrap());
    assert!(!is_entity_or_field_user_locked(&conn, "track", "tg_2", "track_artist").unwrap());

    // Accepting the proposal preserves tg_1's user lock, writes tg_2 with provenance/credits, and skips release_inferred tg_3
    accept_album_proposal(&mut conn, "rel_g").unwrap();

    let tg1_val: String = conn
        .query_row(
            "SELECT value_text FROM metadata_overlays WHERE entity_type='track' AND entity_id='tg_1' AND field_name='track_artist'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tg1_val, "Minmini");

    let (tg2_val, tg2_prov, tg2_credits): (String, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT value_text, credit_provenance, structured_credits_json
             FROM metadata_overlays WHERE entity_type='track' AND entity_id='tg_2' AND field_name='track_artist'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(tg2_val, "Sujatha");
    assert_eq!(tg2_prov.as_deref(), Some("explicit_recording"));
    assert!(tg2_credits.as_deref().unwrap_or("").contains("mb-sujatha"));

    let tg3_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM metadata_overlays WHERE entity_type='track' AND entity_id='tg_3' AND field_name='track_artist'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tg3_count, 0);

    // Locking release album + album_artist + all online tracks' track_artist transitions album status to user_locked
    let mut rel_fields = Map::new();
    rel_fields.insert("album".into(), json!("Roja (User Cut)"));
    rel_fields.insert("album_artist".into(), json!("A. R. Rahman (User)"));
    apply_user_overlay(
        &mut conn,
        "rel_g",
        &rel_fields,
        &[UserTrackOverlayEdit {
            track_id: "tg_3".into(),
            title: None,
            artist: Some("Instrumental".into()),
            year: None,
        }],
        "manual_edit",
        None,
    )
    .unwrap();
    let status_after_all: String = conn
        .query_row("SELECT status FROM enrichment_album_state WHERE release_id='rel_g'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(status_after_all, "user_locked");
}

#[test]
fn track_count_mismatch_auto_applies_unambiguous_tracks_while_parking_duplicates_and_drift() {
    let local = LocalAlbum {
        release_id: "rel_2cd".into(),
        title: "Mouna Ragam".into(),
        artist: "Ilaiyaraaja".into(),
        year: Some(1986),
        discs_total: 1,
        tracks: vec![
            sample_local_track("t1", 1, "Mandram Vandha", "Unknown Artist", 280.0),
            sample_local_track("t2", 2, "Nilave Vaa", "Unknown Artist", 260.0),
            sample_local_track("t3", 3, "Nilaave Vaa Duet", "Unknown Artist", 250.0),
            sample_local_track("t4", 4, "Theme Music", "Unknown Artist", 180.0),
        ],
        ..Default::default()
    };

    // 2CD candidate: 6 tracks (triggers TrackCountMismatch), including:
    // - t1: exact match, unique title, duration within 4s -> AUTO APPLY
    // - t2: exact match, unique title, duration drifts by 7s (> 4.0s) -> NEEDS REVIEW ("duration_drift")
    // - t3: exact match, unique title, duration within 4s -> AUTO APPLY on best, but runner-up disagrees -> NEEDS REVIEW ("ambiguous_runner_up_track_artist")
    // - t4: duplicate sibling "Theme Music (Reprise)" on candidate -> NEEDS REVIEW ("duplicate_title_on_release")
    let cand_best = CandidateAlbum {
        provider: "musicbrainz".into(),
        external_release_id: "mb-2cd-best".into(),
        album: "Mouna Ragam".into(),
        artist: "Ilaiyaraaja".into(),
        is_va: false,
        year: Some(1986),
        original_year: Some(1986),
        mediums: 2,
        composer: None,
        genre: None,
        artwork_url: None,
        tracks: vec![
            CandidateTrack {
                track_id: Some("11111111-1111-1111-1111-111111111111".into()),
                title: "Mandram Vandha".into(),
                artist: "S. P. Balasubrahmanyam".into(),
                index: 1,
                medium_index: 1,
                medium: 1,
                duration_secs: Some(281.5),
                artist_provenance: CreditProvenance::ExplicitRecording,
                inferred_release_artist: None,
                structured_credits: vec![StructuredArtistCredit {
                    name: "S. P. Balasubrahmanyam".into(),
                    sort_name: None,
                    mbid: Some("mb-spb".into()),
                    apple_artist_id: None,
                    role: "Primary".into(),
                    join_phrase: String::new(),
                    order: 0,
                }],
            },
            CandidateTrack {
                track_id: Some("22222222-2222-2222-2222-222222222222".into()),
                title: "Nilave Vaa".into(),
                artist: "S. P. Balasubrahmanyam".into(),
                index: 2,
                medium_index: 2,
                medium: 1,
                duration_secs: Some(267.0), // 7.0s drift > 4.0s
                artist_provenance: CreditProvenance::ExplicitRecording,
                inferred_release_artist: None,
                structured_credits: Vec::new(),
            },
            CandidateTrack {
                track_id: Some("33333333-3333-3333-3333-333333333333".into()),
                title: "Nilaave Vaa Duet".into(),
                artist: "S. Janaki".into(),
                index: 3,
                medium_index: 3,
                medium: 1,
                duration_secs: Some(251.0),
                artist_provenance: CreditProvenance::ExplicitRecording,
                inferred_release_artist: None,
                structured_credits: Vec::new(),
            },
            CandidateTrack {
                track_id: Some("44444444-4444-4444-4444-444444444444".into()),
                title: "Theme Music".into(),
                artist: "K. S. Chithra".into(),
                index: 4,
                medium_index: 4,
                medium: 1,
                duration_secs: Some(180.0),
                artist_provenance: CreditProvenance::ExplicitRecording,
                inferred_release_artist: None,
                structured_credits: Vec::new(),
            },
            CandidateTrack {
                track_id: Some("55555555-5555-5555-5555-555555555555".into()),
                title: "Theme Music (Reprise)".into(),
                artist: "Ilaiyaraaja".into(),
                index: 5,
                medium_index: 1,
                medium: 2,
                duration_secs: Some(181.0),
                artist_provenance: CreditProvenance::ExplicitSameAsRelease,
                inferred_release_artist: None,
                structured_credits: Vec::new(),
            },
            CandidateTrack {
                track_id: Some("66666666-6666-6666-6666-666666666666".into()),
                title: "Oho Megam Vandhadho".into(),
                artist: "S. Janaki".into(),
                index: 6,
                medium_index: 2,
                medium: 2,
                duration_secs: Some(275.0),
                artist_provenance: CreditProvenance::ExplicitRecording,
                inferred_release_artist: None,
                structured_credits: Vec::new(),
            },
        ],
    };

    let mut cand_runner_up = cand_best.clone();
    cand_runner_up.external_release_id = "mb-2cd-ru".into();
    cand_runner_up.album = "Mouna Ragam (Special Edition)".into();
    cand_runner_up.tracks[2].artist = "K. J. Yesudas".into(); // disagrees on t3

    let eval = evaluate_album_candidates(&local, &[cand_best, cand_runner_up]);
    assert_eq!(eval.outcome, MatchOutcome::NeedsReview);
    assert!(eval.vetoes.iter().any(|v| v.code == VetoCode::TrackCountMismatch));

    let prop = eval.proposal.expect("proposal must be preserved for per-track auto-apply");
    let t1 = prop.tracks.iter().find(|t| t.local_track_id == "t1").unwrap();
    assert!(t1.auto_apply_fields.contains(&"track_artist".to_string()));
    assert!(t1.review_fields.is_empty());

    let t2 = prop.tracks.iter().find(|t| t.local_track_id == "t2").unwrap();
    assert!(!t2.auto_apply_fields.contains(&"track_artist".to_string()));
    assert!(t2.review_fields.contains(&"track_artist".to_string()));
    assert_eq!(t2.review_reason.as_deref(), Some("duration_drift"));

    let t3 = prop.tracks.iter().find(|t| t.local_track_id == "t3").unwrap();
    assert!(!t3.auto_apply_fields.contains(&"track_artist".to_string()));
    assert!(t3.review_fields.contains(&"track_artist".to_string()));
    assert_eq!(t3.review_reason.as_deref(), Some("ambiguous_runner_up_track_artist"));

    let t4 = prop.tracks.iter().find(|t| t.local_track_id == "t4").unwrap();
    assert!(!t4.auto_apply_fields.contains(&"track_artist".to_string()));
    assert!(t4.review_fields.contains(&"track_artist".to_string()));
    assert_eq!(t4.review_reason.as_deref(), Some("duplicate_title_on_release"));
}

#[test]
fn recording_lookup_mbid_validation_and_scoped_evidence_consensus() {
    let mb_json = json!({
        "recordings": [
            {
                "id": "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
                "title": "Chinna Chinna Aasai",
                "length": 295000,
                "score": 98,
                "artist-credit": [
                    {"name": "Minmini", "joinphrase": "", "artist": {"id": "mb-min", "name": "Minmini", "sort-name": "Minmini"}}
                ],
                "releases": [
                    {"id": "r1", "title": "Roja"},
                    {"id": "r2", "title": "Roja (OST)"}
                ]
            }
        ]
    });
    let parsed = parse_mb_recording_search(&mb_json);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].artist, "Minmini");
    assert_eq!(parsed[0].artist_provenance, CreditProvenance::ExplicitRecording);
    assert_eq!(parsed[0].duration_secs, Some(295.0));
    assert_eq!(parsed[0].release_titles, vec!["Roja", "Roja (OST)"]);

    let local_album = LocalAlbum {
        release_id: "rel_roja".into(),
        title: "Roja (Original Motion Picture Soundtrack)".into(),
        artist: "A. R. Rahman".into(),
        year: Some(1992),
        discs_total: 1,
        tracks: vec![
            sample_local_track("t_roja_1", 1, "Chinna Chinna Aasai", "Unknown Artist", 295.0),
            sample_local_track("t_roja_2", 2, "Kadhal Rojave", "S. P. Balasubrahmanyam", 300.0),
        ],
        ..Default::default()
    };
    let mut trk = local_album.tracks[0].clone();
    trk.mb_recording_id = Some("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into());

    // 1. Direct MBID happy path -> ResolvedAuto at 0.96
    let by_id_ok = parsed[0].clone();
    let d_ok = evaluate_recording_candidates_for_track(&local_album, &trk, Some(&by_id_ok), &[], true);
    assert_eq!(d_ok.outcome, TrackResolutionOutcome::ResolvedAuto);
    assert_eq!(d_ok.resolution_route, "mb_recording_id");
    assert!((d_ok.confidence - 0.96).abs() < 1e-6);

    // 2. Direct MBID title divergence -> NeedsReview("mbid_title_divergence")
    let mut by_id_bad_title = by_id_ok.clone();
    by_id_bad_title.title = "Completely Different Song".into();
    let d_title = evaluate_recording_candidates_for_track(&local_album, &trk, Some(&by_id_bad_title), &[], true);
    assert_eq!(d_title.outcome, TrackResolutionOutcome::NeedsReview);
    assert_eq!(d_title.reason_code.as_deref(), Some("mbid_title_divergence"));

    // 3. Direct MBID duration divergence -> NeedsReview("mbid_duration_divergence")
    let mut by_id_bad_dur = by_id_ok.clone();
    by_id_bad_dur.duration_secs = Some(210.0);
    let d_dur = evaluate_recording_candidates_for_track(&local_album, &trk, Some(&by_id_bad_dur), &[], true);
    assert_eq!(d_dur.outcome, TrackResolutionOutcome::NeedsReview);
    assert_eq!(d_dur.reason_code.as_deref(), Some("mbid_duration_divergence"));

    // 4. Scoped evidence on OST: composer/ExplicitSameAsRelease rejected, 2 real performer recordings -> 0.94 ResolvedAuto
    let composer_cand = RecordingCandidate {
        provider: "musicbrainz".into(),
        recording_id: "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".into(),
        title: "Chinna Chinna Aasai".into(),
        artist: "A. R. Rahman".into(), // matches album artist/composer on OST -> rejected!
        artist_provenance: CreditProvenance::ExplicitSameAsRelease,
        structured_credits: Vec::new(),
        duration_secs: Some(295.0),
        release_titles: vec!["Roja (Original Motion Picture Soundtrack)".into()],
        score: 95,
    };
    let rec_a = RecordingCandidate {
        provider: "musicbrainz".into(),
        recording_id: "cccccccc-cccc-cccc-cccc-cccccccccccc".into(),
        title: "Chinna Chinna Aasai".into(),
        artist: "Minmini".into(),
        artist_provenance: CreditProvenance::ExplicitRecording,
        structured_credits: parsed[0].structured_credits.clone(),
        duration_secs: Some(294.0),
        release_titles: vec!["Roja (Original Motion Picture Soundtrack)".into()],
        score: 99,
    };
    let rec_b = RecordingCandidate {
        provider: "musicbrainz".into(),
        recording_id: "dddddddd-dddd-dddd-dddd-dddddddddddd".into(),
        title: "Chinna Chinna Aasai".into(),
        artist: "Minmini".into(),
        artist_provenance: CreditProvenance::ExplicitRecording,
        structured_credits: parsed[0].structured_credits.clone(),
        duration_secs: Some(296.0),
        release_titles: vec!["Roja".into()],
        score: 92,
    };

    // Single surviving match -> 0.89, held under strict_holdout=true, auto-applied under strict_holdout=false
    let d_single_strict = evaluate_recording_candidates_for_track(
        &local_album,
        &trk,
        None,
        &[composer_cand.clone(), rec_a.clone()],
        true,
    );
    assert_eq!(d_single_strict.outcome, TrackResolutionOutcome::NeedsReview);
    assert!((d_single_strict.confidence - 0.89).abs() < 1e-6);

    let d_single_relaxed = evaluate_recording_candidates_for_track(
        &local_album,
        &trk,
        None,
        &[composer_cand.clone(), rec_a.clone()],
        false,
    );
    assert_eq!(d_single_relaxed.outcome, TrackResolutionOutcome::ResolvedAuto);

    // Two corroborating recordings -> 0.94, ResolvedAuto even under strict_holdout=true
    let d_consensus = evaluate_recording_candidates_for_track(
        &local_album,
        &trk,
        None,
        &[composer_cand, rec_a.clone(), rec_b],
        true,
    );
    assert_eq!(d_consensus.outcome, TrackResolutionOutcome::ResolvedAuto);
    assert!((d_consensus.confidence - 0.94).abs() < 1e-6);
    assert_eq!(d_consensus.proposed_artist.as_deref(), Some("Minmini"));

    // Alternate Apple editions alone must not satisfy strict corroboration.
    let mut apple_a=rec_a.clone();
    apple_a.provider="apple_music".into();
    let mut apple_b=apple_a.clone();
    apple_b.recording_id="different-edition".into();
    assert_eq!(evaluate_recording_candidates_for_track(&local_album,&trk,None,&[apple_a,apple_b],true).outcome,TrackResolutionOutcome::NeedsReview);

    // Conflicting performer artists -> NeedsReview("ambiguous_recording_credits")
    let mut rec_conflict = rec_a.clone();
    rec_conflict.recording_id = "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee".into();
    rec_conflict.artist = "K. S. Chithra".into();
    let d_conflict = evaluate_recording_candidates_for_track(
        &local_album,
        &trk,
        None,
        &[rec_a, rec_conflict],
        true,
    );
    assert_eq!(d_conflict.outcome, TrackResolutionOutcome::NeedsReview);
    assert_eq!(d_conflict.reason_code.as_deref(), Some("ambiguous_recording_credits"));
}

struct StepB2MockProvider {
    transient_left: AtomicUsize,
}

impl MetadataProvider for StepB2MockProvider {
    fn supports_recording_id_lookup(&self) -> bool { true }
    fn supports_recording_search(&self) -> bool { true }
    fn name(&self) -> &'static str {
        "musicbrainz"
    }

    fn lookup_album<'a>(
        &'a self,
        _local: &'a LocalAlbum,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        // Return a 2CD album that causes TrackCountMismatch and does NOT pair t_unmatched
        Box::pin(async {
            Ok(vec![CandidateAlbum {
                provider: "musicbrainz".into(),
                external_release_id: "mb-album-partial".into(),
                album: "Roja".into(),
                artist: "A. R. Rahman".into(),
                is_va: false,
                year: Some(1992),
                original_year: Some(1992),
                mediums: 2,
                composer: None,
                genre: None,
                artwork_url: None,
                tracks: vec![
                    CandidateTrack {
                        track_id: Some("11111111-aaaa-bbbb-cccc-111111111111".into()),
                        title: "Rukkumani Rukkumani".into(),
                        artist: "S. P. Balasubrahmanyam".into(),
                        index: 1,
                        medium_index: 1,
                        medium: 1,
                        duration_secs: Some(360.0),
                        artist_provenance: CreditProvenance::ExplicitRecording,
                        inferred_release_artist: None,
                        structured_credits: Vec::new(),
                    },
                    CandidateTrack {
                        track_id: Some("22222222-aaaa-bbbb-cccc-222222222222".into()),
                        title: "Bonus Instrumental".into(),
                        artist: String::new(),
                        index: 2,
                        medium_index: 2,
                        medium: 1,
                        duration_secs: Some(120.0),
                        artist_provenance: CreditProvenance::ReleaseInferred,
                        inferred_release_artist: Some("A. R. Rahman".into()),
                        structured_credits: Vec::new(),
                    },
                ],
            }])
        })
    }

    fn lookup_recording_by_id<'a>(
        &'a self,
        mbid: &'a str,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Option<RecordingCandidate>, ProviderError>> {
        let mbid = mbid.to_string();
        Box::pin(async move {
            if mbid == "99999999-1111-2222-3333-444444444444" {
                Ok(Some(RecordingCandidate {
                    provider: "musicbrainz".into(),
                    recording_id: mbid,
                    title: "Pudhu Vellai Mazhai".into(),
                    artist: "Sujatha & Unni Menon".into(),
                    artist_provenance: CreditProvenance::ExplicitRecording,
                    structured_credits: vec![StructuredArtistCredit {
                        name: "Sujatha".into(),
                        sort_name: None,
                        mbid: Some("mb-sujatha".into()),
                        apple_artist_id: None,
                        role: "Primary".into(),
                        join_phrase: " & ".into(),
                        order: 0,
                    }],
                    duration_secs: Some(315.0),
                    release_titles: vec!["Roja".into()],
                    score: 100,
                }))
            } else {
                Ok(None)
            }
        })
    }

    fn search_recordings_by_evidence<'a>(
        &'a self,
        track_title: &'a str,
        _album_hint: Option<&'a str>,
        _artist_or_composer_hint: Option<&'a str>,
        _duration_secs: f64,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<RecordingCandidate>, ProviderError>> {
        let title = track_title.to_string();
        let rem = self.transient_left.load(Ordering::Acquire);
        Box::pin(async move {
            if title == "Transient Track" && rem > 0 {
                self.transient_left.fetch_sub(1, Ordering::AcqRel);
                return Err(ProviderError::RetryLater(Duration::from_secs(10)));
            }
            if title == "Chinna Chinna Aasai" {
                Ok(vec![
                    RecordingCandidate {
                        provider: "musicbrainz".into(),
                        recording_id: "aaaaaaaa-2222-3333-4444-555555555555".into(),
                        title: "Chinna Chinna Aasai".into(),
                        artist: "Minmini".into(),
                        artist_provenance: CreditProvenance::ExplicitRecording,
                        structured_credits: vec![StructuredArtistCredit {
                            name: "Minmini".into(),
                            sort_name: None,
                            mbid: Some("mb-minmini".into()),
                            apple_artist_id: None,
                            role: "Primary".into(),
                            join_phrase: String::new(),
                            order: 0,
                        }],
                        duration_secs: Some(295.0),
                        release_titles: vec!["Roja".into()],
                        score: 99,
                    },
                    RecordingCandidate {
                        provider: "musicbrainz".into(),
                        recording_id: "bbbbbbbb-2222-3333-4444-555555555555".into(),
                        title: "Chinna Chinna Aasai".into(),
                        artist: "Minmini".into(),
                        artist_provenance: CreditProvenance::ExplicitRecording,
                        structured_credits: Vec::new(),
                        duration_secs: Some(296.0),
                        release_titles: vec!["Roja (Original Motion Picture Soundtrack)".into()],
                        score: 94,
                    },
                ])
            } else {
                Ok(Vec::new())
            }
        })
    }
}

#[test]
fn step_b2_worker_resolves_pending_track_on_track_count_mismatch_album() {
    let dir = temp_dir("cadence-step-b2");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp)
             VALUES('m1', 'Local', ?1, 'local', 'ntfs', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, created_at)
             VALUES('rel_b2', 'Roja', ?1, 'Roja', 'A. R. Rahman', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        // t_b2_1 pairs cleanly with album track 1 and auto-applies despite TrackCountMismatch
        // t_b2_2 pairs with ReleaseInferred track 2 -> stays missing -> queued as 'pending' for Step B2
        // t_b2_3 has embedded musicbrainz_recording_id -> prioritized first by next_pending_track
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, disc_number, duration_secs, format, musicbrainz_recording_id, is_online, created_at)
             VALUES('t_b2_1', 'rel_b2', 'm1', ?1, 'Roja', ?2, '01.flac', 100, 1, 'Rukkumani Rukkumani', 'Unknown Artist', 'Roja', 1, 1, 360.0, 'FLAC', NULL, 1, CURRENT_TIMESTAMP),
                   ('t_b2_2', 'rel_b2', 'm1', ?1, 'Roja', ?3, '02.flac', 100, 1, 'Chinna Chinna Aasai', 'Unknown Artist', 'Roja', 2, 1, 295.0, 'FLAC', NULL, 1, CURRENT_TIMESTAMP),
                   ('t_b2_3', 'rel_b2', 'm1', ?1, 'Roja', ?4, '03.flac', 100, 1, 'Pudhu Vellai Mazhai', 'Unknown Artist', 'Roja', 3, 1, 315.0, 'FLAC', '99999999-1111-2222-3333-444444444444', 1, CURRENT_TIMESTAMP)",
            params![
                dir.to_string_lossy(),
                dir.join("01.flac").to_string_lossy(),
                dir.join("02.flac").to_string_lossy(),
                dir.join("03.flac").to_string_lossy(),
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO enrichment_album_state(release_id, status) VALUES('rel_b2', 'pending')",
            [],
        )
        .unwrap();
    }

    let gate = Arc::new(EnrichmentIdleGate::new(Arc::new(GateRegistry::new())));
    let provider: Arc<dyn MetadataProvider> = Arc::new(StepB2MockProvider {
        transient_left: AtomicUsize::new(0),
    });
    let providers = vec![provider];
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();

    // Step B: album evaluation applies t_b2_1 and leaves album in needs_review (TrackCountMismatch),
    // while queueing t_b2_2 and t_b2_3 as pending in enrichment_track_state.
    {
        let mut conn = db.conn.lock();
        let changed = rt.block_on(process_text_enrichment_album(
            &mut conn,
            "rel_b2",
            &providers,
            &gate,
            None,
        ));
        assert!(changed);

        let st_1: String = conn
            .query_row("SELECT status FROM enrichment_track_state WHERE track_id='t_b2_1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(st_1, "resolved_auto");

        // next_pending_track prioritizes t_b2_3 because it carries an embedded MBID
        let first_pending = next_pending_track(&conn).unwrap();
        assert_eq!(first_pending, ("t_b2_3".to_string(), "rel_b2".to_string()));

        // Resolve t_b2_3 via MBID lookup
        let applied_3 = rt.block_on(process_track_artist_resolution(
            &mut conn,
            "t_b2_3",
            "rel_b2",
            &providers,
            &gate,
            true,
        ));
        assert!(applied_3);
        let ov_3: String = conn
            .query_row(
                "SELECT value_text FROM metadata_overlays WHERE entity_type='track' AND entity_id='t_b2_3' AND field_name='track_artist'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ov_3, "Sujatha & Unni Menon");

        // Now next_pending_track picks t_b2_2 (Chinna Chinna Aasai, no MBID)
        let second_pending = next_pending_track(&conn).unwrap();
        assert_eq!(second_pending, ("t_b2_2".to_string(), "rel_b2".to_string()));

        let applied_2 = rt.block_on(process_track_artist_resolution(
            &mut conn,
            "t_b2_2",
            "rel_b2",
            &providers,
            &gate,
            true,
        ));
        assert!(applied_2);

        let (ov_2, prov_2, credits_2): (String, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT value_text, credit_provenance, structured_credits_json
                 FROM metadata_overlays WHERE entity_type='track' AND entity_id='t_b2_2' AND field_name='track_artist'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(ov_2, "Minmini");
        assert_eq!(prov_2.as_deref(), Some("explicit_recording"));
        assert!(credits_2.as_deref().unwrap_or("").contains("mb-minmini"));

        // Verify tracks.musicbrainz_recording_id was backfilled on t_b2_2
        let mbid_2: Option<String> = conn
            .query_row(
                "SELECT musicbrainz_recording_id FROM tracks WHERE id='t_b2_2'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(mbid_2.as_deref(), Some("aaaaaaaa-2222-3333-4444-555555555555"));
        assert!(next_pending_track(&conn).is_none());
    }

    // Temporary failures stay pending even after the historical retry cap.
    {
        let mut conn = db.conn.lock();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, track_number, disc_number, duration_secs, format, is_online, created_at)
             VALUES('t_b2_tr', 'rel_b2', 'm1', ?1, 'Roja', ?2, '04.flac', 100, 1, 'Transient Track', 'Unknown Artist', 'Roja', 4, 1, 200.0, 'FLAC', 1, CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy(), dir.join("04.flac").to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO enrichment_track_state(track_id, release_id, status) VALUES('t_b2_tr', 'rel_b2', 'pending')",
            [],
        )
        .unwrap();

        let transient_prov: Arc<dyn MetadataProvider> = Arc::new(StepB2MockProvider {
            transient_left: AtomicUsize::new(10),
        });
        let transient_provs = vec![transient_prov];

        for expected_attempt in 1..=3 {
            let applied = rt.block_on(process_track_artist_resolution(
                &mut conn,
                "t_b2_tr",
                "rel_b2",
                &transient_provs,
                &gate,
                true,
            ));
            assert!(!applied);
            let (st, cnt): (String, i64) = conn
                .query_row(
                    "SELECT status, attempt_count FROM enrichment_track_state WHERE track_id='t_b2_tr'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!(st, "pending");
            assert_eq!(cnt, expected_attempt);
        }

        // The historical fourth attempt must remain pending.
        let applied_final = rt.block_on(process_track_artist_resolution(
            &mut conn,
            "t_b2_tr",
            "rel_b2",
            &transient_provs,
            &gate,
            true,
        ));
        assert!(!applied_final);
        let (st, reason): (String, Option<String>) = conn
            .query_row(
                "SELECT status, reason_code FROM enrichment_track_state WHERE track_id='t_b2_tr'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(st, "pending");
        assert_ne!(reason.as_deref(), Some("transient_exhausted"));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

fn write_test_wav_file(
    path: &std::path::Path,
    sample_rate: u32,
    channels: u16,
    duration_secs: u32,
    base_freq_hz: f32,
) {
    use std::io::Write;
    let total_frames = sample_rate * duration_secs;
    let bits_per_sample: u16 = 16;
    let byte_rate = sample_rate * (channels as u32) * (bits_per_sample as u32 / 8);
    let block_align = channels * (bits_per_sample / 8);
    let data_bytes = total_frames * (block_align as u32);
    let riff_size = 36 + data_bytes;

    let mut f = std::fs::File::create(path).unwrap();
    f.write_all(b"RIFF").unwrap();
    f.write_all(&riff_size.to_le_bytes()).unwrap();
    f.write_all(b"WAVE").unwrap();
    f.write_all(b"fmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&channels.to_le_bytes()).unwrap();
    f.write_all(&sample_rate.to_le_bytes()).unwrap();
    f.write_all(&byte_rate.to_le_bytes()).unwrap();
    f.write_all(&block_align.to_le_bytes()).unwrap();
    f.write_all(&bits_per_sample.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data_bytes.to_le_bytes()).unwrap();

    let mut pcm = Vec::with_capacity(data_bytes as usize);
    for n in 0..total_frames {
        let t = (n as f32) / (sample_rate as f32);
        let freq = base_freq_hz + (t * 200.0);
        let sample = ((2.0 * std::f32::consts::PI * freq * t).sin() * 12000.0) as i16;
        for _ in 0..channels {
            pcm.extend_from_slice(&sample.to_le_bytes());
        }
    }
    f.write_all(&pcm).unwrap();
}

#[derive(Clone)]
enum MockAcoustIdBehavior {
    RetryOnceThenScore(f64, String),
    InvalidCredentials,
    NoMatch,
    ScoreWithRecording(f64, String, Option<String>),
    Ambiguous,
}

struct MockAcoustIdClient {
    calls: AtomicUsize,
    behavior: MockAcoustIdBehavior,
}

impl AcoustIdClient for MockAcoustIdClient {
    fn lookup_fingerprint<'a>(
        &'a self,
        _api_key: &'a str,
        _duration_secs: i32,
        _fingerprint: &'a str,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<(f64, Vec<RecordingCandidate>)>, ProviderError>> {
        let call_idx = self.calls.fetch_add(1, Ordering::SeqCst);
        let behavior = self.behavior.clone();
        Box::pin(async move {
            match behavior {
                MockAcoustIdBehavior::RetryOnceThenScore(score, rec_id) => {
                    if call_idx == 0 {
                        Err(ProviderError::RetryLater(Duration::from_secs(15)))
                    } else {
                        Ok(vec![(
                            score,
                            vec![RecordingCandidate {
                                provider: "acoustid".into(),
                                recording_id: rec_id,
                                title: "Unknown Title".into(),
                                artist: String::new(),
                                artist_provenance: CreditProvenance::Missing,
                                structured_credits: Vec::new(),
                                duration_secs: Some(5.0),
                                release_titles: vec!["Roja".into()],
                                score: (score * 100.0).round() as u8,
                            }],
                        )])
                    }
                }
                MockAcoustIdBehavior::InvalidCredentials => Err(ProviderError::InvalidCredentials),
                MockAcoustIdBehavior::NoMatch => Ok(Vec::new()),
                MockAcoustIdBehavior::ScoreWithRecording(score, rec_id, artist_opt) => {
                    let (artist, prov, sc) = match artist_opt {
                        Some(name) => (
                            name.clone(),
                            CreditProvenance::ExplicitRecording,
                            vec![StructuredArtistCredit {
                                name,
                                sort_name: None,
                                mbid: Some("mb-art-1".into()),
                                apple_artist_id: None,
                                role: "Primary".into(),
                                join_phrase: String::new(),
                                order: 0,
                            }],
                        ),
                        None => (String::new(), CreditProvenance::Missing, Vec::new()),
                    };
                    Ok(vec![(
                        score,
                        vec![RecordingCandidate {
                            provider: "acoustid".into(),
                            recording_id: rec_id,
                            title: "Recovered Song".into(),
                            artist,
                            artist_provenance: prov,
                            structured_credits: sc,
                            duration_secs: Some(5.0),
                            release_titles: vec!["Roja".into()],
                            score: (score * 100.0).round() as u8,
                        }],
                    )])
                }
                MockAcoustIdBehavior::Ambiguous => Ok(vec![(
                    0.96,
                    vec![
                        RecordingCandidate {
                            provider: "acoustid".into(),
                            recording_id: "11111111-1111-1111-1111-111111111111".into(),
                            title: "Recovered Song".into(),
                            artist: "Minmini".into(),
                            artist_provenance: CreditProvenance::ExplicitRecording,
                            structured_credits: Vec::new(),
                            duration_secs: Some(5.0),
                            release_titles: vec!["Roja".into()],
                            score: 96,
                        },
                        RecordingCandidate {
                            provider: "acoustid".into(),
                            recording_id: "22222222-2222-2222-2222-222222222222".into(),
                            title: "Recovered Song".into(),
                            artist: "K. S. Chithra".into(),
                            artist_provenance: CreditProvenance::ExplicitRecording,
                            structured_credits: Vec::new(),
                            duration_secs: Some(5.0),
                            release_titles: vec!["Roja".into()],
                            score: 96,
                        },
                    ],
                )]),
            }
        })
    }
}

struct MockHydrationMbProvider {
    mbid_to_artist: (String, String),
}

impl MetadataProvider for MockHydrationMbProvider {
    fn supports_recording_id_lookup(&self) -> bool { true }
    fn name(&self) -> &'static str {
        "musicbrainz"
    }

    fn lookup_album<'a>(
        &'a self,
        _local: &'a LocalAlbum,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn lookup_recording_by_id<'a>(
        &'a self,
        mbid: &'a str,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Option<RecordingCandidate>, ProviderError>> {
        let (target_mbid, artist) = self.mbid_to_artist.clone();
        let requested = mbid.to_string();
        Box::pin(async move {
            if requested == target_mbid {
                Ok(Some(RecordingCandidate {
                    provider: "musicbrainz".into(),
                    recording_id: requested,
                    title: "Hydrated Song".into(),
                    artist: artist.clone(),
                    artist_provenance: CreditProvenance::ExplicitRecording,
                    structured_credits: vec![StructuredArtistCredit {
                        name: artist,
                        sort_name: None,
                        mbid: Some("mb-hydrated-artist".into()),
                        apple_artist_id: None,
                        role: "Primary".into(),
                        join_phrase: String::new(),
                        order: 0,
                    }],
                    duration_secs: Some(5.0),
                    release_titles: vec!["Roja".into()],
                    score: 100,
                }))
            } else {
                Ok(None)
            }
        })
    }
}

#[cfg(feature = "desktop")]
#[test]
fn maintenance_get_track_fingerprint_enforces_playback_idle_guard() {
    let dir = temp_dir("cadence-cmd-fp-guard");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let wav_path = dir.join("song.wav");
    write_test_wav_file(&wav_path, 44100, 2, 3, 440.0);
    {
        let conn = db.conn.lock();
        conn.execute(
            "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp)
             VALUES('m1', 'Local', ?1, 'local', 'ntfs', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, created_at)
             VALUES('rel_g', 'Test Album', ?1, 'Test Album', 'Composer', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, duration_secs, format, acoustid_fingerprint, created_at)
             VALUES('t_uncached', 'rel_g', 'm1', ?1, 'Test Album', ?2, 'song.wav', 100, 1, 'Song', 'Composer', 'Test Album', 3.0, 'WAV', NULL, CURRENT_TIMESTAMP),
                   ('t_cached', 'rel_g', 'm1', ?1, 'Test Album', ?3, 'missing.wav', 100, 1, 'Cached', 'Composer', 'Test Album', 120.0, 'WAV', 'CACHED_FP_123', CURRENT_TIMESTAMP),
                   ('t_dsd_sentinel', 'rel_g', 'm1', ?1, 'Test Album', ?4, 'dsd.dsf', 100, 1, 'DSD', 'Composer', 'Test Album', 120.0, 'DSF', 'UNSUPPORTED_DSD', CURRENT_TIMESTAMP)",
            params![
                dir.to_string_lossy(),
                wav_path.to_string_lossy(),
                dir.join("missing.wav").to_string_lossy(),
                dir.join("dsd.dsf").to_string_lossy(),
            ],
        )
        .unwrap();
    }

    // Active playback/cooldown: uncached track returns deferral error without touching disk
    let err = crate::commands::maintenance::get_track_fingerprint_with_idle(&db, "t_uncached", || false)
        .expect_err("must defer while playback or cooldown is active");
    assert!(err.contains("Playback active or cooling down"));

    // Active playback/cooldown: valid cached SQLite fingerprint is returned with zero disk reads
    let (cached_fp, cached_dur) =
        crate::commands::maintenance::get_track_fingerprint_with_idle(&db, "t_cached", || false)
            .expect("cached fingerprint must be served from SQLite");
    assert_eq!(cached_fp, "CACHED_FP_123");
    assert_eq!(cached_dur, 120);

    // Active playback/cooldown: UNSUPPORTED_DSD sentinel is NOT returned as a valid fingerprint
    let dsd_err =
        crate::commands::maintenance::get_track_fingerprint_with_idle(&db, "t_dsd_sentinel", || false)
            .expect_err("UNSUPPORTED_DSD sentinel must not be treated as a valid fingerprint");
    assert!(dsd_err.contains("Playback active or cooling down"));

    // When idle, uncached WAV file is fingerprinted and stored in SQLite
    let (fp, dur) =
        crate::commands::maintenance::get_track_fingerprint_with_idle(&db, "t_uncached", || true)
            .expect("idle fingerprinting should succeed");
    assert!(!fp.is_empty());
    assert_eq!(dur, 3);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn enrichment_library_fingerprint_status_and_acoustid_key_control_redaction() {
    let dir = temp_dir("cadence-fp-status");
    let rt = HeadlessCoreRuntime::open(
        HeadlessConfig {
            db_path: dir.join("cadence.db"),
            engine_id: "eng-fp".into(),
            library_id: "lib-fp".into(),
            label: "FP".into(),
            output: None,
            headroom_bytes: 0,
        },
        DummyRenderer,
    )
    .unwrap();
    {
        let db = rt.db().unwrap();
        let conn = db.conn.lock();
        conn.execute(
            "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp)
             VALUES('m1', 'Local', ?1, 'local', 'ntfs', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, created_at)
             VALUES('rel_fp', 'Formats', ?1, 'Formats', 'Artist', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, duration_secs, format, acoustid_fingerprint, is_online, created_at)
             VALUES('t_dsd', 'rel_fp', 'm1', ?1, 'Formats', ?2, 'a.dsf', 100, 1, 'A', 'Artist', 'Formats', 100.0, 'DSF', NULL, 1, CURRENT_TIMESTAMP),
                   ('t_dsd_sent', 'rel_fp', 'm1', ?1, 'Formats', ?3, 'b.flac', 100, 1, 'B', 'Artist', 'Formats', 100.0, 'FLAC', 'UNSUPPORTED_DSD', 1, CURRENT_TIMESTAMP),
                   ('t_fail', 'rel_fp', 'm1', ?1, 'Formats', ?4, 'c.flac', 100, 1, 'C', 'Artist', 'Formats', 100.0, 'FLAC', 'ERROR_UNREADABLE', 1, CURRENT_TIMESTAMP),
                   ('t_ok', 'rel_fp', 'm1', ?1, 'Formats', ?5, 'd.flac', 100, 1, 'D', 'Artist', 'Formats', 100.0, 'FLAC', 'AQAA123', 1, CURRENT_TIMESTAMP),
                   ('t_pend', 'rel_fp', 'm1', ?1, 'Formats', ?6, 'e.flac', 100, 1, 'E', 'Artist', 'Formats', 100.0, 'FLAC', NULL, 1, CURRENT_TIMESTAMP)",
            params![
                dir.to_string_lossy(),
                dir.join("a.dsf").to_string_lossy(),
                dir.join("b.flac").to_string_lossy(),
                dir.join("c.flac").to_string_lossy(),
                dir.join("d.flac").to_string_lossy(),
                dir.join("e.flac").to_string_lossy(),
            ],
        )
        .unwrap();
    }
    let lib = crate::core_runtime::library::Library::open(
        rt.db().unwrap().clone(),
        vec![dir.clone()],
    )
    .unwrap();
    let enriched = lib.enriched_tracks().unwrap();
    assert_eq!(enriched["t_dsd"]["fingerprintStatus"], "UNSUPPORTED_DSD");
    assert_eq!(enriched["t_dsd_sent"]["fingerprintStatus"], "UNSUPPORTED_DSD");
    assert_eq!(enriched["t_fail"]["fingerprintStatus"], "FAILED");
    assert_eq!(enriched["t_ok"]["fingerprintStatus"], "INDEXED");
    assert_eq!(enriched["t_pend"]["fingerprintStatus"], "PENDING");

    // enrichment.control set_acoustid_key stores key without echoing raw key
    let db = rt.db().unwrap();
    let gate = rt.enrichment_idle_gate();
    let (resp, _) = super::handle_enrichment_request(
        db,
        &gate,
        "enrichment.control",
        &json!({ "action": "set_acoustid_key", "acoustidApiKey": "  SECRET_ACOUSTID_KEY_42  " }),
        &Default::default(),
    );
    assert_eq!(resp["ok"], true);
    assert_eq!(resp["data"]["acoustidConfigured"], true);
    assert!(!resp.to_string().contains("SECRET_ACOUSTID_KEY_42"));

    let (resp_clear, _) = super::handle_enrichment_request(
        db,
        &gate,
        "enrichment.control",
        &json!({ "action": "set_acoustid_key", "acoustidApiKey": null }),
        &Default::default(),
    );
    assert_eq!(resp_clear["ok"], true);
    assert_eq!(resp_clear["data"]["acoustidConfigured"], false);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn acoustid_phase4_unconfigured_retry_cache_and_strict_holdout() {
    let dir = temp_dir("cadence-acoustid-phase4");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let wav_a = dir.join("track_a.wav");
    let wav_b = dir.join("track_b.wav");
    let wav_c = dir.join("track_c.wav");
    let wav_d = dir.join("track_d.wav");
    let bad_wav = dir.join("corrupt.wav");
    write_test_wav_file(&wav_a, 44100, 2, 5, 300.0);
    write_test_wav_file(&wav_b, 44100, 2, 5, 750.0);
    write_test_wav_file(&wav_c, 44100, 2, 5, 1350.0);
    write_test_wav_file(&wav_d, 44100, 2, 5, 2200.0);
    std::fs::write(&bad_wav, b"NOT_A_VALID_WAV").unwrap();

    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id, name, mount_path, mount_type, file_system, last_seen_timestamp)
             VALUES('m1', 'Local', ?1, 'local', 'ntfs', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id, title, folder_path, folder_name, artist_credit, created_at)
             VALUES('rel_p4', 'Unknown Album', ?1, 'Unknown Album', 'Unknown Artist', CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, duration_secs, format, is_online, created_at)
             VALUES('t_unconf', 'rel_p4', 'm1', ?1, 'Unknown Album', ?2, 'nonexistent.wav', 100, 1, 'Track 01', 'Unknown Artist', 'Unknown Album', 5.0, 'WAV', 1, CURRENT_TIMESTAMP),
                   ('t_dsd', 'rel_p4', 'm1', ?1, 'Unknown Album', ?3, 'track.dsf', 100, 1, 'Track 02', 'Unknown Artist', 'Unknown Album', 5.0, 'DSF', 1, CURRENT_TIMESTAMP),
                   ('t_retry', 'rel_p4', 'm1', ?1, 'Unknown Album', ?4, 'track_a.wav', 100, 1, 'Track 03', 'Unknown Artist', 'Unknown Album', 5.0, 'WAV', 1, CURRENT_TIMESTAMP),
                   ('t_nomatch', 'rel_p4', 'm1', ?1, 'Unknown Album', ?5, 'track_b.wav', 100, 1, 'Track 04', 'Unknown Artist', 'Unknown Album', 5.0, 'WAV', 1, CURRENT_TIMESTAMP),
                   ('t_holdout', 'rel_p4', 'm1', ?1, 'Unknown Album', ?6, 'track_c.wav', 100, 1, 'Track 05', 'Unknown Artist', 'Unknown Album', 5.0, 'WAV', 1, CURRENT_TIMESTAMP),
                   ('t_ambig', 'rel_p4', 'm1', ?1, 'Unknown Album', ?7, 'track_d.wav', 100, 1, 'Track 06', 'Unknown Artist', 'Unknown Album', 5.0, 'WAV', 1, CURRENT_TIMESTAMP),
                   ('t_corrupt', 'rel_p4', 'm1', ?1, 'Unknown Album', ?8, 'corrupt.wav', 100, 1, 'Track 07', 'Unknown Artist', 'Unknown Album', 5.0, 'WAV', 1, CURRENT_TIMESTAMP)",
            params![
                dir.to_string_lossy(),
                dir.join("nonexistent.wav").to_string_lossy(),
                dir.join("track.dsf").to_string_lossy(),
                wav_a.to_string_lossy(),
                wav_b.to_string_lossy(),
                wav_c.to_string_lossy(),
                wav_d.to_string_lossy(),
                bad_wav.to_string_lossy(),
            ],
        )
        .unwrap();
        for tid in ["t_unconf", "t_dsd", "t_retry", "t_nomatch", "t_holdout", "t_ambig", "t_corrupt"] {
            conn.execute(
                "INSERT INTO enrichment_track_state(track_id, release_id, status) VALUES(?1, 'rel_p4', 'pending')",
                params![tid],
            )
            .unwrap();
        }
    }

    let gates=Arc::new(GateRegistry::new());
    let gate = Arc::new(EnrichmentIdleGate::new(gates.clone()));
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mb_mbid = "77777777-8888-9999-aaaa-bbbbbbbbbbbb".to_string();
    let providers: Vec<Arc<dyn MetadataProvider>> = vec![Arc::new(MockHydrationMbProvider {
        mbid_to_artist: (mb_mbid.clone(), "Minmini".into()),
    })];

    // 1. DSD track -> unsupported_format without opening disk
    {
        let mut conn = db.conn.lock();
        let applied = rt.block_on(process_track_artist_resolution_with_acoustid(
            &mut conn, "t_dsd", "rel_p4", &providers, None, &gate, true, None,
        ));
        assert!(!applied);
        let (st, reason): (String, Option<String>) = conn
            .query_row(
                "SELECT status, reason_code FROM enrichment_track_state WHERE track_id='t_dsd'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(st, "unsupported_format");
        assert_eq!(reason.as_deref(), Some("unsupported_dsd_fingerprint"));
    }

    // 2. Unconfigured AcoustID skips file reads entirely -> reason_code = "acoustid_unconfigured"
    {
        let mut conn = db.conn.lock();
        let applied = rt.block_on(process_track_artist_resolution_with_acoustid(
            &mut conn, "t_unconf", "rel_p4", &providers, None, &gate, true, Some(&dir),
        ));
        assert!(!applied);
        let (st, reason): (String, Option<String>) = conn
            .query_row(
                "SELECT status, reason_code FROM enrichment_track_state WHERE track_id='t_unconf'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(st, "no_match");
        assert_eq!(reason.as_deref(), Some("acoustid_unconfigured"));
    }

    // Configure AcoustID key in SQLite for remaining tests
    {
        let conn = db.conn.lock();
        set_acoustid_api_key(&conn, Some("test-acoustid-key")).unwrap();
    }

    gates.set_pass(false,true);
    gate.set_test_idle_elapsed(super::schedule::EXPENSIVE_IDLE_MS+1000);
    // 3. 429 RetryLater deferral -> deferred once, then hydrated via MBID & auto-applied on >= 0.95
    {
        let mut conn = db.conn.lock();
        let mock_client = Arc::new(MockAcoustIdClient {
            calls: AtomicUsize::new(0),
            behavior: MockAcoustIdBehavior::RetryOnceThenScore(0.96, mb_mbid.clone()),
        });
        let client_dyn: Arc<dyn AcoustIdClient> = mock_client.clone();

        let applied_1 = rt.block_on(process_track_artist_resolution_with_acoustid(
            &mut conn, "t_retry", "rel_p4", &providers, Some(&client_dyn), &gate, true, Some(&dir),
        ));
        assert!(!applied_1);
        let (st_1, attempts_1, retry_at_1): (String, i64, i64) = conn
            .query_row(
                "SELECT status, attempt_count, next_retry_at FROM enrichment_track_state WHERE track_id='t_retry'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(st_1, "pending");
        assert_eq!(attempts_1, 1);
        assert!(retry_at_1 > epoch_secs());

        let (status,due):(String,i64)=conn.query_row("SELECT status,next_attempt_at FROM enrichment_jobs WHERE track_id='t_retry' AND strategy='fingerprint_lookup'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(status,"pending");
        assert!(due>=epoch_secs()+14);
        assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn,"t_retry","rel_p4",&providers,Some(&client_dyn),&gate,true,Some(&dir))));
        let jobs:Vec<(String,String,i64)>=conn.prepare("SELECT evidence_signature,status,next_attempt_at FROM enrichment_jobs WHERE track_id='t_retry' AND strategy='fingerprint_lookup'").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(mock_client.calls.load(Ordering::SeqCst),1,"{jobs:?}");
        // Advance the disposable job deadline without waiting for the real provider.
        conn.execute("UPDATE enrichment_jobs SET next_attempt_at=0 WHERE track_id='t_retry' AND strategy='fingerprint_lookup'",[]).unwrap();
        let applied_2 = rt.block_on(process_track_artist_resolution_with_acoustid(
            &mut conn, "t_retry", "rel_p4", &providers, Some(&client_dyn), &gate, true, Some(&dir),
        ));
        assert!(applied_2);
        assert_eq!(mock_client.calls.load(Ordering::SeqCst), 2);
        let (st_2, route_2): (String, String) = conn
            .query_row(
                "SELECT status, resolution_route FROM enrichment_track_state WHERE track_id='t_retry'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(st_2, "resolved_auto");
        assert_eq!(route_2, "acoustid");
        let ov_artist: String = conn
            .query_row(
                "SELECT value_text FROM metadata_overlays WHERE entity_type='track' AND entity_id='t_retry' AND field_name='track_artist'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ov_artist, "Minmini");
        let saved_mbid: Option<String> = conn
            .query_row(
                "SELECT musicbrainz_recording_id FROM tracks WHERE id='t_retry'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(saved_mbid.as_deref(), Some(mb_mbid.as_str()));
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_jobs WHERE track_id='t_retry' AND strategy IN ('fingerprint_lookup','fingerprint_hydrate_1') AND status='consumed'",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    }

    gates.set_pass(false,false);

    // 4. no_match 7-day cache hit: mock called ONCE across 2 runs
    {
        let mut conn = db.conn.lock();
        let mock_client = Arc::new(MockAcoustIdClient {
            calls: AtomicUsize::new(0),
            behavior: MockAcoustIdBehavior::NoMatch,
        });
        let client_dyn: Arc<dyn AcoustIdClient> = mock_client.clone();

        let applied_1 = rt.block_on(process_track_artist_resolution_with_acoustid(
            &mut conn, "t_nomatch", "rel_p4", &providers, Some(&client_dyn), &gate, true, Some(&dir),
        ));
        assert!(!applied_1);
        assert_eq!(mock_client.calls.load(Ordering::SeqCst), 1);

        // Re-set to pending and re-run: must hit acoustid_cache without calling mock again
        conn.execute(
            "UPDATE enrichment_track_state SET status='pending' WHERE track_id='t_nomatch'",
            [],
        )
        .unwrap();
        let applied_2 = rt.block_on(process_track_artist_resolution_with_acoustid(
            &mut conn, "t_nomatch", "rel_p4", &providers, Some(&client_dyn), &gate, true, Some(&dir),
        ));
        assert!(!applied_2);
        assert_eq!(mock_client.calls.load(Ordering::SeqCst), 1);
    }

    // 5. 0.88 under strict holdout -> needs_review ("acoustid_review_required")
    {
        let mut conn = db.conn.lock();
        let mock_client = Arc::new(MockAcoustIdClient {
            calls: AtomicUsize::new(0),
            behavior: MockAcoustIdBehavior::ScoreWithRecording(
                0.88,
                "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".into(),
                Some("Sujatha".into()),
            ),
        });
        let client_dyn: Arc<dyn AcoustIdClient> = mock_client;
        let applied = rt.block_on(process_track_artist_resolution_with_acoustid(
            &mut conn, "t_holdout", "rel_p4", &providers, Some(&client_dyn), &gate, true, Some(&dir),
        ));
        assert!(!applied);
        let (st, reason): (String, Option<String>) = conn
            .query_row(
                "SELECT status, reason_code FROM enrichment_track_state WHERE track_id='t_holdout'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(st, "needs_review");
        assert_eq!(reason.as_deref(), Some("acoustid_review_required"));
    }

    // 6. Conflicting artists -> needs_review ("acoustid_ambiguous")
    {
        let mut conn = db.conn.lock();
        let mock_client = Arc::new(MockAcoustIdClient {
            calls: AtomicUsize::new(0),
            behavior: MockAcoustIdBehavior::Ambiguous,
        });
        let client_dyn: Arc<dyn AcoustIdClient> = mock_client;
        let applied = rt.block_on(process_track_artist_resolution_with_acoustid(
            &mut conn, "t_ambig", "rel_p4", &providers, Some(&client_dyn), &gate, true, Some(&dir),
        ));
        assert!(!applied);
        let (st, reason): (String, Option<String>) = conn
            .query_row(
                "SELECT status, reason_code FROM enrichment_track_state WHERE track_id='t_ambig'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(st, "needs_review");
        assert_eq!(reason.as_deref(), Some("acoustid_ambiguous"));
    }

    // 7. Corrupt non-DSD file stores ERROR_UNREADABLE and marks failed (fingerprint_decode_error)
    {
        let mut conn = db.conn.lock();
        let mock_client = Arc::new(MockAcoustIdClient {
            calls: AtomicUsize::new(0),
            behavior: MockAcoustIdBehavior::NoMatch,
        });
        let client_dyn: Arc<dyn AcoustIdClient> = mock_client.clone();
        let applied = rt.block_on(process_track_artist_resolution_with_acoustid(
            &mut conn, "t_corrupt", "rel_p4", &providers, Some(&client_dyn), &gate, true, Some(&dir),
        ));
        assert!(!applied);
        assert_eq!(mock_client.calls.load(Ordering::SeqCst), 0);
        let (st, reason): (String, Option<String>) = conn
            .query_row(
                "SELECT status, reason_code FROM enrichment_track_state WHERE track_id='t_corrupt'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(st, "failed");
        assert_eq!(reason.as_deref(), Some("fingerprint_decode_error"));
        let fp_sentinel: Option<String> = conn
            .query_row(
                "SELECT acoustid_fingerprint FROM tracks WHERE id='t_corrupt'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(fp_sentinel.as_deref(), Some("ERROR_UNREADABLE"));
    }

    // A rejected key must not poison the negative cache or keep calling the provider.
    {
        let mut conn = db.conn.lock();
        conn.execute("UPDATE tracks SET acoustid_fingerprint='test-invalid-key-fingerprint' WHERE id='t_unconf'",[]).unwrap();
        conn.execute("UPDATE enrichment_track_state SET status='pending',next_retry_at=0 WHERE track_id='t_unconf'",[]).unwrap();
        let mock=Arc::new(MockAcoustIdClient { calls:AtomicUsize::new(0),behavior:MockAcoustIdBehavior::InvalidCredentials });
        let client:Arc<dyn AcoustIdClient>=mock.clone();
        for _ in 0..2 {
            conn.execute("UPDATE enrichment_track_state SET status='pending',next_retry_at=0 WHERE track_id='t_unconf'",[]).unwrap();
            assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn,"t_unconf","rel_p4",&providers,Some(&client),&gate,true,Some(&dir))));
            let state:(String,String)=conn.query_row("SELECT status,reason_code FROM enrichment_track_state WHERE track_id='t_unconf'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
            assert_eq!(state,("needs_review".into(),"acoustid_invalid_credentials".into()));
        }
        assert_eq!(mock.calls.load(Ordering::SeqCst),1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM acoustid_cache WHERE fingerprint='test-invalid-key-fingerprint'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        assert_eq!(super::schema::reconsider_track_misses(&mut conn,epoch_secs(),false).unwrap(),0);
        set_acoustid_api_key(&conn,Some("corrected-test-key")).unwrap();
        assert_eq!(super::schema::reconsider_track_misses(&mut conn,epoch_secs(),true).unwrap(),1);
        let mock=Arc::new(MockAcoustIdClient {calls:AtomicUsize::new(0),behavior:MockAcoustIdBehavior::NoMatch});
        let client:Arc<dyn AcoustIdClient>=mock.clone();
        conn.execute("UPDATE enrichment_track_state SET next_retry_at=0 WHERE track_id='t_unconf'",[]).unwrap();
        assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn,"t_unconf","rel_p4",&providers,Some(&client),&gate,true,Some(&dir))));
        assert_eq!(mock.calls.load(Ordering::SeqCst),1);
        assert_eq!(conn.query_row("SELECT reason_code FROM enrichment_track_state WHERE track_id='t_unconf'",[],|r|r.get::<_,String>(0)).unwrap(),"acoustid_no_match");
    }

    // 8. parse_acoustid_response sanity
    let parsed = parse_acoustid_response(&json!({
        "status": "ok",
        "results": [{
            "score": 0.97,
            "recordings": [{
                "id": "12345678-1234-1234-1234-1234567890ab",
                "title": "Roja",
                "duration": 295.0,
                "artists": [{ "id": "a1", "name": "S. P. Balasubrahmanyam", "joinphrase": "" }],
                "releasegroups": [{ "title": "Roja OST" }]
            }]
        }]
    }));
    assert_eq!(parsed.len(), 1);
    assert!((parsed[0].0 - 0.97).abs() < 1e-6);
    assert_eq!(parsed[0].1[0].artist, "S. P. Balasubrahmanyam");
    assert_eq!(parsed[0].1[0].release_titles, vec!["Roja OST"]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phase5_legacy_migration_deduplicates_canonical_artists_and_upgrades_credits_schema() {
    let dir = temp_dir("cadence-p5-dedup");
    let db_path = dir.join("cadence.db");

    // Create a legacy DB lacking track_artist_credits provenance columns and partial unique indexes,
    // and seed colliding mbid and apple_artist_id rows in canonical_artists.
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "
            CREATE TABLE storage_mounts (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                mount_path TEXT NOT NULL,
                mount_type TEXT NOT NULL,
                file_system TEXT NOT NULL,
                last_seen_timestamp TEXT NOT NULL
            );
            CREATE TABLE releases (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                folder_name TEXT NOT NULL,
                artist_credit TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE tracks (
                id TEXT PRIMARY KEY,
                release_id TEXT NOT NULL,
                mount_id TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                folder_name TEXT NOT NULL,
                file_path TEXT NOT NULL,
                file_name TEXT NOT NULL,
                file_size INTEGER NOT NULL,
                mtime INTEGER NOT NULL,
                title TEXT NOT NULL,
                artist_credit TEXT NOT NULL,
                album_title TEXT NOT NULL,
                duration_secs REAL NOT NULL,
                format TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE canonical_artists (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                sort_name TEXT,
                mbid TEXT,
                apple_artist_id TEXT,
                portrait_url TEXT,
                portrait_status TEXT NOT NULL DEFAULT 'pending',
                portrait_checked_at INTEGER,
                bio_summary TEXT,
                era_active TEXT,
                primary_role TEXT NOT NULL DEFAULT 'Performer',
                created_at TEXT NOT NULL
            );
            CREATE TABLE artist_aliases (
                alias_norm TEXT PRIMARY KEY,
                canonical_artist_id TEXT NOT NULL REFERENCES canonical_artists(id) ON DELETE CASCADE
            );
            CREATE TABLE track_artist_credits (
                track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
                canonical_artist_id TEXT NOT NULL REFERENCES canonical_artists(id) ON DELETE CASCADE,
                role TEXT NOT NULL DEFAULT 'Performer',
                join_phrase TEXT,
                credit_order INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (track_id, canonical_artist_id, role)
            );
            INSERT INTO storage_mounts VALUES ('m1', 'Root', '/music', 'local', 'ntfs', '2026-01-01T00:00:00Z');
            INSERT INTO releases VALUES ('r1', 'Album', '/music/Album', 'Album', 'Artist', '2026-01-01T00:00:00Z');
            INSERT INTO tracks VALUES ('t1', 'r1', 'm1', '/music/Album', 'Album', '/music/Album/01.flac', '01.flac', 100, 1, 'Song', 'Artist', 'Album', 180.0, 'FLAC', '2026-01-01T00:00:00Z');

            -- MBID collision: art-mb-early is pending & earlier, art-mb-enriched is enriched & later -> keeper must be art-mb-enriched!
            INSERT INTO canonical_artists(id, name, mbid, portrait_status, created_at)
                VALUES ('art-mb-early', 'A. R. Rahman (Dup)', 'mbid-dup-1', 'pending', '2025-01-01T00:00:00Z');
            INSERT INTO canonical_artists(id, name, mbid, apple_artist_id, portrait_url, portrait_status, created_at)
                VALUES ('art-mb-enriched', 'A. R. Rahman', 'mbid-dup-1', 'apple-arr', 'https://img/arr.jpg', 'enriched', '2026-01-01T00:00:00Z');
            INSERT INTO artist_aliases VALUES ('arrahman_dup', 'art-mb-early');
            INSERT INTO artist_aliases VALUES ('arrahman', 'art-mb-enriched');
            INSERT INTO track_artist_credits VALUES ('t1', 'art-mb-early', 'Primary', '', 0);

            -- Apple ID collision: both pending -> earliest (art-ap-1) must survive!
            INSERT INTO canonical_artists(id, name, apple_artist_id, portrait_status, created_at)
                VALUES ('art-ap-1', 'Ilaiyaraaja', 'apple-dup-2', 'pending', '2025-02-01T00:00:00Z');
            INSERT INTO canonical_artists(id, name, apple_artist_id, sort_name, portrait_status, created_at)
                VALUES ('art-ap-2', 'Ilayaraaja (Dup)', 'apple-dup-2', 'Ilaiyaraaja, Maestro', 'pending', '2026-02-01T00:00:00Z');
            INSERT INTO artist_aliases VALUES ('ilayaraja_dup', 'art-ap-2');
            INSERT INTO track_artist_credits VALUES ('t1', 'art-ap-2', 'Composer', '', 1);
            ",
        )
        .unwrap();
    }

    let db = AppDb::new(db_path.clone()).unwrap();
    let conn = db.conn.lock();
    ensure_schema(&conn).unwrap();

    // Verify new columns on track_artist_credits
    for col in ["origin", "provider", "locked", "updated_at"] {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('track_artist_credits') WHERE name = ?1)",
                params![col],
                |r| r.get(0),
            )
            .unwrap();
        assert!(exists, "track_artist_credits missing column {col}");
    }

    // Verify enriched MBID keeper survived and earlier pending duplicate was deleted
    let mb_ids: Vec<String> = conn
        .prepare("SELECT id FROM canonical_artists WHERE mbid = 'mbid-dup-1'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(mb_ids, vec!["art-mb-enriched"]);

    // Verify earliest Apple ID keeper survived and sort_name was backfilled
    let ap_rows: Vec<(String, Option<String>)> = conn
        .prepare("SELECT id, sort_name FROM canonical_artists WHERE apple_artist_id = 'apple-dup-2'")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(ap_rows.len(), 1);
    assert_eq!(ap_rows[0].0, "art-ap-1");
    assert_eq!(ap_rows[0].1.as_deref(), Some("Ilaiyaraaja, Maestro"));

    // Verify artist_aliases and track_artist_credits repointed to keepers
    let dup_alias_target: String = conn
        .query_row(
            "SELECT canonical_artist_id FROM artist_aliases WHERE alias_norm = 'arrahman_dup'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dup_alias_target, "art-mb-enriched");

    let t1_credits: Vec<(String, String)> = conn
        .prepare("SELECT canonical_artist_id, role FROM track_artist_credits WHERE track_id = 't1' ORDER BY role")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(
        t1_credits,
        vec![
            ("art-ap-1".to_string(), "Composer".to_string()),
            ("art-mb-enriched".to_string(), "Primary".to_string()),
        ]
    );

    // Verify partial unique indexes reject non-empty duplicates while permitting NULL / empty
    assert!(conn
        .execute(
            "INSERT INTO canonical_artists(id, name, mbid, created_at) VALUES('art-bad-mb', 'Bad MB', 'mbid-dup-1', '2026-01-01')",
            [],
        )
        .is_err());
    assert!(conn
        .execute(
            "INSERT INTO canonical_artists(id, name, apple_artist_id, created_at) VALUES('art-bad-ap', 'Bad AP', 'apple-dup-2', '2026-01-01')",
            [],
        )
        .is_err());
    conn.execute(
        "INSERT INTO canonical_artists(id, name, mbid, apple_artist_id, created_at) VALUES('art-null-1', 'Null One', NULL, '', '2026-01-01')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO canonical_artists(id, name, mbid, apple_artist_id, created_at) VALUES('art-null-2', 'Null Two', NULL, '', '2026-01-01')",
        [],
    )
    .unwrap();

    drop(conn);
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phase5_reconciler_cleans_stale_credits_preserves_structured_compound_and_composer_across_lifecycle() {
    let dir = temp_dir("cadence-p5-reconcile");
    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path.clone()).unwrap();

    {
        let mut conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp)
             VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,composer_name,created_at)
             VALUES('rel_p5','Bridge Album',?1,'Bridge Album','Various Artists','Ennio Morricone',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,album_artist,composer,track_number,disc_number,duration_secs,format,is_online,created_at)
             VALUES('t_p5','rel_p5','m1',?1,'Bridge Album',?2,'01.flac',100,1,'Bridge Over Troubled Water','Wrong Artist','Bridge Album','Various Artists','Ennio Morricone',1,1,295.0,'FLAC',1,CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy(), dir.join("01.flac").to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at)
             VALUES('t_locked','rel_p5','m1',?1,'Bridge Album',?2,'02.flac',100,1,'Cecilia','Tag Artist','Bridge Album',2,1,175.0,'FLAC',1,CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy(), dir.join("02.flac").to_string_lossy()],
        )
        .unwrap();

        // 1. Initial reconciliation from file tags: Wrong Artist + Composer Ennio Morricone (Various Artists skipped)
        let linked = reconcile_release_effective_credits(&conn, "rel_p5").unwrap();
        assert!(!linked.is_empty());

        let fetch_credits = |conn: &rusqlite::Connection, tid: &str| -> Vec<(String, String, String, Option<String>, i64, Option<String>)> {
            conn.prepare(
                "SELECT ca.name, tac.role, tac.origin, tac.provider, tac.locked, ca.mbid
                 FROM track_artist_credits tac
                 JOIN canonical_artists ca ON ca.id = tac.canonical_artist_id
                 WHERE tac.track_id = ?1
                 ORDER BY tac.credit_order ASC",
            )
            .unwrap()
            .query_map(params![tid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
        };

        let c_init = fetch_credits(&conn, "t_p5");
        assert_eq!(
            c_init,
            vec![
                ("Wrong Artist".into(), "Primary".into(), "file_tag".into(), None, 0, None),
                ("Ennio Morricone".into(), "Composer".into(), "file_tag".into(), None, 0, None),
            ]
        );

        // 2. Auto overlay with structured_credits_json ("Simon & Garfunkel" + MBID) -> removes Wrong Artist, keeps Composer, does NOT split '&'
        let structured = vec![StructuredArtistCredit {
            name: "Simon & Garfunkel".into(),
            sort_name: Some("Simon & Garfunkel".into()),
            mbid: Some("mbid-sg-001".into()),
            apple_artist_id: Some("apple-sg-001".into()),
            role: "Primary".into(),
            join_phrase: String::new(),
            order: 0,
        }];
        let sig = super::schema::compute_release_raw_signature(&conn, "rel_p5")
            .unwrap()
            .unwrap();
        conn.execute(
            "INSERT INTO metadata_overlays
                (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature, credit_provenance, structured_credits_json)
             VALUES ('track', 't_p5', 'track_artist', 'Simon & Garfunkel', 'auto', 'musicbrainz', 0.99, 0.01, 0, ?1, 'explicit_recording', ?2)",
            params![sig, serde_json::to_string(&structured).unwrap()],
        )
        .unwrap();
        let newly_linked = reconcile_track_effective_credits(&conn, "t_p5").unwrap();
        assert_eq!(newly_linked.len(), 1);

        let c_auto = fetch_credits(&conn, "t_p5");
        assert_eq!(
            c_auto,
            vec![
                (
                    "Simon & Garfunkel".into(),
                    "Primary".into(),
                    "auto_overlay".into(),
                    Some("musicbrainz".into()),
                    0,
                    Some("mbid-sg-001".into()),
                ),
                ("Ennio Morricone".into(), "Composer".into(), "file_tag".into(), None, 0, None),
            ]
        );

        // Enqueued into artwork_queue with priority 30
        let aq_prio: i64 = conn
            .query_row(
                "SELECT priority FROM artwork_queue WHERE entity_kind='artist' AND entity_id=?1",
                params![newly_linked[0]],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(aq_prio, 30);

        // 3. Manual edit via apply_user_overlay -> removes Simon & Garfunkel, sets user_overlay + locked=1, keeps Composer
        let edits = vec![
            UserTrackOverlayEdit {
                track_id: "t_p5".into(),
                title: None,
                artist: Some("Paul Simon".into()),
                year: None,
            },
            UserTrackOverlayEdit {
                track_id: "t_locked".into(),
                title: None,
                artist: Some("User Locked Artist".into()),
                year: None,
            },
        ];
        apply_user_overlay(&mut conn, "rel_p5", &Map::new(), &edits, "manual_edit", None).unwrap();
        let c_manual = fetch_credits(&conn, "t_p5");
        assert_eq!(
            c_manual,
            vec![
                (
                    "Paul Simon".into(),
                    "Primary".into(),
                    "user_overlay".into(),
                    Some("user_manual".into()),
                    1,
                    None,
                ),
                ("Ennio Morricone".into(), "Composer".into(), "file_tag".into(), None, 0, None),
            ]
        );

        // 4. Revert to file tags -> removes Paul Simon, restores Wrong Artist, keeps Composer
        revert_album_to_file_tags(&mut conn, "rel_p5").unwrap();
        let c_revert = fetch_credits(&conn, "t_p5");
        assert_eq!(
            c_revert,
            vec![
                ("Wrong Artist".into(), "Primary".into(), "file_tag".into(), None, 0, None),
                ("Ennio Morricone".into(), "Composer".into(), "file_tag".into(), None, 0, None),
            ]
        );

        // 5. Rescan tag change invalidates stale auto overlay while preserving user-locked overlay on t_locked
        unlock_album_for_enrichment(&mut conn, "rel_p5").unwrap();
        apply_user_overlay(
            &mut conn,
            "rel_p5",
            &Map::new(),
            &[UserTrackOverlayEdit {
                track_id: "t_locked".into(),
                title: None,
                artist: Some("Pinned User Artist".into()),
                year: None,
            }],
            "manual_edit",
            None,
        )
        .unwrap();
        // Put an auto overlay with stale signature on t_p5 and mark album auto_applied with old signature
        conn.execute(
            "INSERT INTO metadata_overlays
                (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature)
             VALUES ('track', 't_p5', 'track_artist', 'Stale Auto Artist', 'auto', 'musicbrainz', 0.9, 0.1, 0, 'old-sig')",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE enrichment_album_state SET status='auto_applied', raw_signature='old-sig' WHERE release_id='rel_p5'",
            [],
        )
        .unwrap();
        reconcile_release_effective_credits(&conn, "rel_p5").unwrap();
        assert_eq!(fetch_credits(&conn, "t_p5")[0].0, "Stale Auto Artist");

        // Simulate disk rescan changing raw artist_credit on t_p5
        conn.execute(
            "UPDATE tracks SET artist_credit='New Disk Artist' WHERE id='t_p5'",
            [],
        )
        .unwrap();
        seed_pending_albums_and_artwork(&conn).unwrap();

        let c_rescan = fetch_credits(&conn, "t_p5");
        assert_eq!(
            c_rescan,
            vec![
                ("New Disk Artist".into(), "Primary".into(), "file_tag".into(), None, 0, None),
                ("Ennio Morricone".into(), "Composer".into(), "file_tag".into(), None, 0, None),
            ]
        );
        // User overlay on sibling t_locked survived rescan!
        let c_sibling = fetch_credits(&conn, "t_locked");
        assert_eq!(c_sibling[0].0, "Pinned User Artist");
        assert_eq!(c_sibling[0].2, "user_overlay");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phase5_mid_transaction_rollback_restores_overlay_mbid_and_artist_credits_atomically() {
    let dir = temp_dir("cadence-p5-rollback");
    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path.clone()).unwrap();

    {
        let mut conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp)
             VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at)
             VALUES('rel_rb','Album',?1,'Album','Initial Artist',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at)
             VALUES('t_rb','rel_rb','m1',?1,'Album',?2,'01.flac',100,1,'Song','Initial Artist','Album',180.0,'FLAC',1,CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy(), dir.join("01.flac").to_string_lossy()],
        )
        .unwrap();
        reconcile_track_effective_credits(&conn, "t_rb").unwrap();

        // Simulate mid-transaction update + reconcile followed by error/rollback
        {
            let tx = conn.transaction().unwrap();
            tx.execute(
                "INSERT INTO metadata_overlays
                    (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, source_signature)
                 VALUES ('track', 't_rb', 'track_artist', 'Rolled Back Artist', 'auto', 'musicbrainz', 0.99, 0.01, 0, 'sig')",
                [],
            )
            .unwrap();
            tx.execute(
                "UPDATE tracks SET musicbrainz_recording_id = '11111111-2222-3333-4444-555555555555' WHERE id = 't_rb'",
                [],
            )
            .unwrap();
            reconcile_track_effective_credits(&tx, "t_rb").unwrap();

            // Verify inside tx the new credit is visible before rollback
            let in_tx_name: String = tx
                .query_row(
                    "SELECT ca.name FROM track_artist_credits tac JOIN canonical_artists ca ON ca.id=tac.canonical_artist_id WHERE tac.track_id='t_rb' AND tac.role='Primary'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(in_tx_name, "Rolled Back Artist");
            // Drop tx without committing -> simulated mid-transaction error rollback
        }

        // Everything must be rolled back atomically
        let overlay_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM metadata_overlays WHERE entity_id = 't_rb'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(overlay_count, 0);

        let mbid: Option<String> = conn
            .query_row(
                "SELECT musicbrainz_recording_id FROM tracks WHERE id = 't_rb'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(mbid.is_none());

        let persisted_names: Vec<String> = conn
            .prepare(
                "SELECT ca.name FROM track_artist_credits tac JOIN canonical_artists ca ON ca.id=tac.canonical_artist_id WHERE tac.track_id='t_rb'",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(persisted_names, vec!["Initial Artist"]);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phase5_core_projection_emits_bounded_credits_and_provenance_without_forbidden_keys() {
    let dir = temp_dir("cadence-p5-core-proj");
    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path.clone()).unwrap();

    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp)
             VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at)
             VALUES('rel_proj','Ensemble',?1,'Ensemble','Ensemble',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at)
             VALUES('t_proj','rel_proj','m1',?1,'Ensemble',?2,'01.flac',100,1,'Track One','Ensemble','Ensemble',200.0,'FLAC',1,CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy(), dir.join("01.flac").to_string_lossy()],
        )
        .unwrap();

        // Build 15 structured credits so we verify <= 12 bounding and MBID / role fidelity
        let mut structured = Vec::new();
        for idx in 0..15u32 {
            structured.push(StructuredArtistCredit {
                name: format!("Artist {idx:02}"),
                sort_name: None,
                mbid: (idx == 0).then(|| "mbid-art-00".to_string()),
                apple_artist_id: None,
                role: if idx == 0 {
                    "Primary".into()
                } else {
                    "Featured".into()
                },
                join_phrase: ", ".into(),
                order: idx,
            });
        }
        conn.execute(
            "INSERT INTO metadata_overlays
                (entity_type, entity_id, field_name, value_text, origin, provider, confidence, distance, locked, credit_provenance, structured_credits_json)
             VALUES ('track', 't_proj', 'track_artist', 'Artist 00', 'auto', 'musicbrainz', 0.99, 0.01, 0, 'explicit_recording', ?1)",
            params![serde_json::to_string(&structured).unwrap()],
        )
        .unwrap();
        reconcile_track_effective_credits(&conn, "t_proj").unwrap();
    }

    let mut rt = HeadlessCoreRuntime::open(
        HeadlessConfig {
            db_path: db_path.clone(),
            engine_id: "eng_p5".into(),
            library_id: "lib_p5".into(),
            label: "P5 Test".into(),
            output: None,
            headroom_bytes: 0,
        },
        DummyRenderer,
    )
    .unwrap();

    let resp = rt.request(
        json!({
            "protocolVersion": 1,
            "engineId": "eng_p5",
            "libraryId": "lib_p5",
            "operation": "catalog.page",
            "cursor": null,
            "limit": 50
        })
        .to_string()
        .as_bytes(),
    );
    assert_eq!(resp["ok"], true, "{resp}");
    let track = &resp["data"]["tracks"][0];
    assert!(track.get("filePath").is_none());
    assert_eq!(track["artistProvenance"].as_str(), Some("explicit_recording"));
    let credits = track["credits"].as_array().expect("credits array present");
    assert_eq!(credits.len(), 12, "credits must be bounded to <= 12");
    assert_eq!(credits[0]["name"].as_str(), Some("Artist 00"));
    assert_eq!(credits[0]["role"].as_str(), Some("Primary"));
    assert_eq!(credits[0]["mbid"].as_str(), Some("mbid-art-00"));
    assert!(credits[0]["artistId"].as_str().is_some_and(|s| s.starts_with("art-")));
    for c in credits {
        let obj = c.as_object().unwrap();
        assert!(!obj.contains_key("filePath"));
        assert!(!obj.contains_key("folderPath"));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_no_forbidden_wire_keys(value: &serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                assert!(
                    !matches!(k.as_str(), "filePath" | "sql" | "password" | "token"),
                    "forbidden wire key detected: {k}"
                );
                assert_no_forbidden_wire_keys(v);
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                assert_no_forbidden_wire_keys(item);
            }
        }
        _ => {}
    }
}

#[test]
fn phase6_checkpointed_incremental_requeue_resumes_cursor_across_restarts() {
    let dir = temp_dir("cadence-p6-resume");
    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path.clone()).unwrap();

    {
        let mut conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp)
             VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at)
             VALUES('rel_p6','Resume Album',?1,'Resume Album','Album Composer',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();

        let track_specs = [
            ("t_01", "Unknown Artist"),
            ("t_02", "Real Singer"),
            ("t_03", ""),
            ("t_04", "Various Artists"),
            ("t_05", "Track 05"),
        ];
        for (idx, (tid, artist)) in track_specs.iter().enumerate() {
            let fpath = dir.join(format!("{tid}.flac"));
            conn.execute(
                "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,duration_secs,format,is_online,created_at)
                 VALUES(?1,'rel_p6','m1',?2,'Resume Album',?3,?4,100,1,?5,?6,'Resume Album',?7,200.0,'FLAC',1,CURRENT_TIMESTAMP)",
                params![
                    tid,
                    dir.to_string_lossy(),
                    fpath.to_string_lossy(),
                    format!("{tid}.flac"),
                    format!("Song {idx}"),
                    artist,
                    (idx + 1) as i64
                ],
            )
            .unwrap();
        }

        // Batch 1: processes t_01, t_02 (batch_limit = 2) -> more remain
        assert!(run_incremental_track_artist_requeue_step(&mut conn, 2).unwrap());
        let (cursor1, proc1, req1, base1, comp1): (String, i64, i64, Option<i64>, Option<String>) =
            conn.query_row(
                "SELECT cursor_track_id, processed_tracks, requeued_tracks, baseline_missing_tracks, completed_at
                 FROM enrichment_migration_checkpoints WHERE migration_key = ?1",
                params![TRACK_ARTIST_MIGRATION_KEY],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(cursor1, "t_02");
        assert_eq!(proc1, 2);
        assert_eq!(req1, 1);
        assert_eq!(base1, Some(4));
        assert!(comp1.is_none());
    }

    // Simulate restart by reopening DB handle
    drop(db);
    let db_reopened = AppDb::new(db_path).unwrap();
    {
        let mut conn = db_reopened.conn.lock();
        // Batch 2: processes t_03, t_04 -> more remain
        assert!(run_incremental_track_artist_requeue_step(&mut conn, 2).unwrap());
        let (cursor2, proc2, req2, base2, comp2): (String, i64, i64, Option<i64>, Option<String>) =
            conn.query_row(
                "SELECT cursor_track_id, processed_tracks, requeued_tracks, baseline_missing_tracks, completed_at
                 FROM enrichment_migration_checkpoints WHERE migration_key = ?1",
                params![TRACK_ARTIST_MIGRATION_KEY],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(cursor2, "t_04");
        assert_eq!(proc2, 4);
        assert_eq!(req2, 3);
        assert_eq!(base2, Some(4));
        assert!(comp2.is_none());

        // Batch 3: processes t_05 (< batch_limit) -> completed
        assert!(!run_incremental_track_artist_requeue_step(&mut conn, 2).unwrap());
        let (cursor3, proc3, req3, base3, comp3): (String, i64, i64, Option<i64>, Option<String>) =
            conn.query_row(
                "SELECT cursor_track_id, processed_tracks, requeued_tracks, baseline_missing_tracks, completed_at
                 FROM enrichment_migration_checkpoints WHERE migration_key = ?1",
                params![TRACK_ARTIST_MIGRATION_KEY],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(cursor3, "t_05");
        assert_eq!(proc3, 5);
        assert_eq!(req3, 4);
        assert_eq!(base3, Some(4));
        assert!(comp3.is_some());

        // Subsequent calls are no-op and return false
        assert!(!run_incremental_track_artist_requeue_step(&mut conn, 2).unwrap());
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phase6_cleans_legacy_inferred_overlays_preserves_user_locks_and_rerun_missing_requeues_tracks_without_touching_audio() {
    let dir = temp_dir("cadence-p6-clean-rerun");
    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path).unwrap();

    // Create real synthetic audio files on disk to verify zero bytes/mtime modifications
    let audio_files = [
        ("t_legacy.flac", b"FLAC-LEGACY".as_slice()),
        ("t_user_lock.flac", b"FLAC-USER".as_slice()),
        ("t_needs_review.flac", b"FLAC-REVIEW".as_slice()),
        ("t_no_match.flac", b"FLAC-NOMATCH".as_slice()),
        ("t_failed.flac", b"FLAC-FAILED".as_slice()),
    ];
    let mut initial_mtimes = Vec::new();
    for (name, bytes) in &audio_files {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        initial_mtimes.push((p.clone(), std::fs::metadata(&p).unwrap().modified().unwrap(), bytes.to_vec()));
    }

    {
        let mut conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp)
             VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();

        for (rid, title, alb_status) in [
            ("rel_auto", "Auto Applied OST", "auto_applied"),
            ("rel_rev", "Needs Review OST", "needs_review"),
            ("rel_nm", "No Match OST", "no_match"),
        ] {
            conn.execute(
                "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,composer_name,is_compilation,created_at)
                 VALUES(?1,?2,?3,'OST','Composer X','Composer X',1,CURRENT_TIMESTAMP)",
                params![rid, title, dir.to_string_lossy()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO enrichment_album_state(release_id,status,raw_signature) VALUES(?1,?2,'sig')",
                params![rid, alb_status],
            )
            .unwrap();
        }

        for (tid, rid, fname, artist) in [
            ("t_legacy", "rel_auto", "t_legacy.flac", "Unknown Artist"),
            ("t_user_lock", "rel_auto", "t_user_lock.flac", "Unknown Artist"),
            ("t_needs_review", "rel_rev", "t_needs_review.flac", ""),
            ("t_no_match", "rel_nm", "t_no_match.flac", "Unknown"),
            ("t_failed", "rel_nm", "t_failed.flac", "Various Artists"),
        ] {
            conn.execute(
                "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at)
                 VALUES(?1,?2,'m1',?3,'OST',?4,?5,11,1,?1,?6,'OST',210.0,'FLAC',1,CURRENT_TIMESTAMP)",
                params![
                    tid,
                    rid,
                    dir.to_string_lossy(),
                    dir.join(fname).to_string_lossy(),
                    fname,
                    artist
                ],
            )
            .unwrap();
        }

        // Legacy unverified auto overlay copying release artist/composer (credit_provenance IS NULL)
        conn.execute(
            "INSERT INTO metadata_overlays
                (entity_type,entity_id,field_name,value_text,origin,provider,confidence,distance,locked,credit_provenance)
             VALUES('track','t_legacy','track_artist','Composer X','auto','musicbrainz',0.85,0.12,0,NULL)",
            [],
        )
        .unwrap();

        // User-locked overlay (must NEVER be deleted or overwritten)
        conn.execute(
            "INSERT INTO metadata_overlays
                (entity_type,entity_id,field_name,value_text,origin,provider,confidence,distance,locked,credit_provenance)
             VALUES('track','t_user_lock','track_artist','Composer X','user','user_manual',1.0,0.0,1,NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO enrichment_track_state(track_id,release_id,status,resolution_route)
             VALUES('t_user_lock','rel_auto','user_locked','album_pair')",
            [],
        )
        .unwrap();

        // Run incremental migration (limit 100 finishes all 5 tracks)
        assert!(!run_incremental_track_artist_requeue_step(&mut conn, 100).unwrap());

        // Legacy overlay deleted; user overlay preserved
        let legacy_ov_exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM metadata_overlays WHERE entity_type='track' AND entity_id='t_legacy' AND field_name='track_artist')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!legacy_ov_exists);

        let user_ov_val: String = conn
            .query_row(
                "SELECT value_text FROM metadata_overlays WHERE entity_type='track' AND entity_id='t_user_lock' AND field_name='track_artist'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(user_ov_val, "Composer X");

        let user_ets_status: String = conn
            .query_row(
                "SELECT status FROM enrichment_track_state WHERE track_id='t_user_lock'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(user_ets_status, "user_locked");

        // All 4 unresolved tracks were requeued regardless of parent album status ('auto_applied', 'needs_review', 'no_match')
        for tid in ["t_legacy", "t_needs_review", "t_no_match", "t_failed"] {
            let st: String = conn
                .query_row(
                    "SELECT status FROM enrichment_track_state WHERE track_id=?1",
                    params![tid],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(st, "pending", "expected {tid} to be pending");
        }

        let cleaned_count: i64 = conn
            .query_row(
                "SELECT cleaned_inferred_overlays FROM enrichment_migration_checkpoints WHERE migration_key=?1",
                params![TRACK_ARTIST_MIGRATION_KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cleaned_count, 1);

        // Now simulate unresolved outcomes + an untracked missing-artist track and verify rerun_missing requeues them
        conn.execute(
            "UPDATE enrichment_track_state SET status='no_match', attempt_count=2, next_retry_at=9999999999, last_error='err' WHERE track_id='t_no_match'",
            [],
        ).unwrap();
        conn.execute(
            "UPDATE enrichment_track_state SET status='failed', attempt_count=3, next_retry_at=9999999999, last_error='net' WHERE track_id='t_failed'",
            [],
        ).unwrap();
        conn.execute(
            "UPDATE enrichment_track_state SET status='needs_review', reason_code='ambiguous_recording_match' WHERE track_id='t_needs_review'",
            [],
        ).unwrap();
        conn.execute(
            "DELETE FROM enrichment_track_state WHERE track_id='t_legacy'",
            [],
        )
        .unwrap();

        let requeued = enqueue_rerun(&mut conn, None, None, true).unwrap();
        assert!(requeued >= 4);

        for tid in ["t_legacy", "t_needs_review", "t_no_match", "t_failed"] {
            let (st, retry_at, last_err): (String, i64, Option<String>) = conn
                .query_row(
                    "SELECT status, next_retry_at, last_error FROM enrichment_track_state WHERE track_id=?1",
                    params![tid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(st, "pending");
            assert_eq!(retry_at, 0);
            assert!(last_err.is_none());
        }
        let user_ets_after: String = conn
            .query_row(
                "SELECT status FROM enrichment_track_state WHERE track_id='t_user_lock'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(user_ets_after, "user_locked");
    }

    // Verify zero audio-file mtime or byte changes
    for (p, old_mtime, old_bytes) in initial_mtimes {
        let meta = std::fs::metadata(&p).unwrap();
        assert_eq!(meta.modified().unwrap(), old_mtime);
        assert_eq!(std::fs::read(&p).unwrap(), old_bytes);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phase6_audit_returns_track_artist_metrics_and_bounded_samples_without_forbidden_keys() {
    let dir = temp_dir("cadence-p6-audit");
    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path).unwrap();

    {
        let mut conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp)
             VALUES('m1','Root',?1,'local','ntfs',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at)
             VALUES('rel_aud','Audit Album',?1,'Audit Album','Album Artist',CURRENT_TIMESTAMP)",
            params![dir.to_string_lossy()],
        )
        .unwrap();

        // Create 30 tracks across resolved_auto, needs_review, and unsupported_format to test <= 25 bounding
        for idx in 0..30usize {
            let tid = format!("t_aud_{idx:02}");
            let fpath = dir.join(format!("{tid}.flac"));
            let raw_artist = if idx < 20 { "Known Artist" } else { "Unknown Artist" };
            conn.execute(
                "INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,duration_secs,format,is_online,created_at)
                 VALUES(?1,'rel_aud','m1',?2,'Audit Album',?3,?4,100,1,?5,?6,'Audit Album',?7,200.0,'FLAC',1,CURRENT_TIMESTAMP)",
                params![
                    tid,
                    dir.to_string_lossy(),
                    fpath.to_string_lossy(),
                    format!("{tid}.flac"),
                    format!("Track {idx}"),
                    raw_artist,
                    (idx + 1) as i64
                ],
            )
            .unwrap();
        }

        // Complete migration checkpoint first, then record track resolution outcomes for audit tallies
        assert!(!run_incremental_track_artist_requeue_step(&mut conn, 100).unwrap());

        for idx in 0..30usize {
            let tid = format!("t_aud_{idx:02}");
            let (status, route, reason, provider, conf) = if idx < 15 {
                ("resolved_auto", "acoustid", None, Some("acoustid"), Some(0.97))
            } else if idx < 22 {
                ("resolved_auto", "album_pair", None, Some("musicbrainz"), Some(0.92))
            } else if idx < 27 {
                (
                    "needs_review",
                    "track_search",
                    Some("strict_track_holdout"),
                    Some("musicbrainz"),
                    Some(0.84),
                )
            } else {
                ("unsupported_format", "acoustid", Some("dsd_unsupported"), None, None)
            };

            conn.execute(
                "INSERT INTO enrichment_track_state(track_id,release_id,status,resolution_route,reason_code,provider,confidence)
                 VALUES(?1,'rel_aud',?2,?3,?4,?5,?6)
                 ON CONFLICT(track_id) DO UPDATE SET
                    status = excluded.status,
                    resolution_route = excluded.resolution_route,
                    reason_code = excluded.reason_code,
                    provider = excluded.provider,
                    confidence = excluded.confidence",
                params![tid, status, route, reason, provider, conf],
            )
            .unwrap();

            if status == "resolved_auto" {
                conn.execute(
                    "INSERT INTO metadata_overlays
                        (entity_type,entity_id,field_name,value_text,origin,provider,confidence,distance,locked,credit_provenance)
                     VALUES('track',?1,'track_artist','Resolved Artist','auto',?2,?3,0.05,0,'explicit_recording')",
                    params![tid, provider, conf],
                )
                .unwrap();
            }
        }

        let audit_val = build_enrichment_support_audit(&conn).unwrap();
        assert_no_forbidden_wire_keys(&audit_val);

        let parsed: EnrichmentSupportAudit = serde_json::from_value(audit_val).unwrap();
        let taa = parsed.track_artist_audit;
        assert!(taa.migration_completed);
        assert_eq!(taa.processed_tracks, 30);
        assert!(taa.strict_holdout_enabled);
        assert_eq!(taa.resolved_by_route.get("acoustid"), Some(&15));
        assert_eq!(taa.resolved_by_route.get("album_pair"), Some(&7));
        assert_eq!(taa.needs_review_by_reason.get("strict_track_holdout"), Some(&5));
        assert_eq!(taa.unsupported_format_tracks, 3);
        assert_eq!(taa.known_track_artists, 22);
        assert_eq!(taa.current_missing_tracks, 8);
        assert!(taa.sample_resolutions.len() <= 25);
        assert_eq!(taa.sample_resolutions.len(), 25);
        assert!(taa
            .sample_resolutions
            .iter()
            .any(|s| s.provenance.as_deref() == Some("explicit_recording")));
    }

    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn sparse_decision_preserves_siblings_replays_and_rejects_stale_sources() {
    let dir = temp_dir("cadence-sparse-decisions");
    let path = dir.join("cadence.db");
    let db = AppDb::new(path.clone()).unwrap();
    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute_batch("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Fixture Root','/fixture','local','native',CURRENT_TIMESTAMP);
            INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,release_year,composer_name,genre_tags,created_at) VALUES('r','Synthetic 7G','/fixture','Album','Ensemble',2004,'Composer','Soundtrack',CURRENT_TIMESTAMP);
            INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at) VALUES
            ('t01','r','m','/fixture','Album','/fixture/01.wav','01.wav',100,1,'Opening','Singer A','Synthetic 7G',1,1,180,'WAV',1,CURRENT_TIMESTAMP),
            ('t02','r','m','/fixture','Album','/fixture/02.wav','02.wav',100,1,'Track 2','Singer B','Synthetic 7G',2,1,180,'WAV',1,CURRENT_TIMESTAMP);
            INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,locked) VALUES('track','t02','track_artist','Automatic singer','auto','apple_music',0),('track','t01','track_title','Protected title','user',NULL,1),('release','r','genre','Film score','auto','apple_music',0);").unwrap();
    }
    let gates = Arc::new(GateRegistry::new());
    let gate = Arc::new(EnrichmentIdleGate::new(gates));
    let track_ids = std::collections::HashMap::from([("public-02".to_string(), "t02".to_string())]);
    let request = |db: &AppDb, op: &str, input: &serde_json::Value| {
        super::handle_enrichment_request(db, &gate, op, input, &track_ids).0
    };
    let detail = |db: &AppDb| {
        let response = request(db, "enrichment.album.detail", &json!({"releaseId":"r"}));
        assert_eq!(response["ok"], true, "{response}");
        response["data"].clone()
    };
    let save = |before: &serde_json::Value, key: &str, changes: serde_json::Value| {
        json!({"releaseId":"r","expectedRevision":before["decisionRevision"],"sourceSignature":before["sourceSignature"],"idempotencyKey":key,"changes":changes})
    };
    let before = detail(&db);
    assert!(before["decisionRevision"].is_string(), "{before}");
    assert!(before["sourceSignature"].is_string(), "{before}");
    let collapse = save(&before, "split", json!([
        {"trackId":"t01","field":"track_title","operation":"set","value":"Alli Arjuna"},
        {"trackId":"public-02","field":"track_title","operation":"set","value":"Alli Arjuna"}
    ]));
    let denied = request(&db, "enrichment.decisions.save", &collapse);
    assert!(denied.to_string().contains("Multiple distinct tracks"), "{denied}");
    assert_eq!(detail(&db)["decisionRevision"], before["decisionRevision"]);
    let correction = save(&before, "title-02", json!([{"trackId":"public-02","field":"track_title","operation":"set","value":"Verified title","selectionSource":"apple"}]));
    let start = Instant::now();
    let response = request(&db, "enrichment.decisions.save", &correction);
    assert_eq!(response["ok"], true, "{response}");
    assert!(response["data"]["overlays"].as_array().unwrap().iter().any(|o| o["provider"] == "user_apple_music"));
    eprintln!("Synthetic scoped decision save: {:?}", start.elapsed());
    let after = detail(&db);
    assert_ne!(before["decisionRevision"], after["decisionRevision"]);
    assert_eq!(before["tracks"], after["tracks"], "raw tags changed");
    assert_eq!(before["rawGenre"], after["rawGenre"]);
    assert_eq!(before["rawComposer"], after["rawComposer"]);
    assert_eq!(before["artworkStatus"], after["artworkStatus"]);
    let unrelated = |data: &serde_json::Value| data["overlays"].as_array().unwrap().iter()
        .filter(|overlay| !(overlay["entityId"] == "t02" && overlay["fieldName"] == "track_title"))
        .cloned().collect::<Vec<_>>();
    assert_eq!(unrelated(&before), unrelated(&after), "unrelated automatic and locked overlays changed");
    assert!(after["overlays"].as_array().unwrap().iter().any(|row| row["fieldName"] == "track_title" && row["valueText"] == "Verified title"));
    // The first response can be lost. Retry from another database connection with the exact key.
    let other = AppDb::new(path).unwrap();
    let replay = request(&other, "enrichment.decisions.save", &correction);
    assert_eq!(replay["ok"], true, "{replay}");
    assert_eq!(detail(&other)["decisionRevision"], after["decisionRevision"]);
    let concurrent = save(&before, "concurrent", json!([{"trackId":"public-02","field":"track_artist","operation":"set","value":"Conflicting singer"}]));
    assert_eq!(request(&other, "enrichment.decisions.save", &concurrent)["ok"], false);
    assert_eq!(detail(&db)["overlays"], after["overlays"]);
    // A source change with no explicit user action still invalidates a pending decision.
    other.conn.lock().execute("UPDATE tracks SET mtime=2 WHERE id='t02'", []).unwrap();
    let drifted = save(&after, "drift", json!([{"trackId":"public-02","field":"track_title","operation":"set","value":"Stale title"}]));
    assert_eq!(request(&db, "enrichment.decisions.save", &drifted)["ok"], false);
    assert_eq!(detail(&db)["overlays"], after["overlays"]);
    drop(other);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn decision_safety_scopes_restore_preview_undo_and_idle_guard() {
    let dir = temp_dir("cadence-decision-scopes");
    let path = dir.join("cadence.db");
    let db = AppDb::new(path).unwrap();
    {
        let conn = db.conn.lock();
        ensure_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Root','/fixture','local','native',CURRENT_TIMESTAMP);
             INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,release_year,composer_name,genre_tags,created_at) VALUES('r','7G','/fixture','7G','Yuvan',2004,'Yuvan','Soundtrack',CURRENT_TIMESTAMP);
             INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at) VALUES
             ('t01','r','m','/fixture','7G','/fixture/01.wav','01.wav',100,1,'Opening','Shreya','7G',1,1,180,'WAV',1,CURRENT_TIMESTAMP),
             ('t02','r','m','/fixture','7G','/fixture/02.wav','02.wav',100,1,'Track 2','Harish','7G',2,1,180,'WAV',1,CURRENT_TIMESTAMP);
             INSERT INTO enrichment_album_state(release_id,status,provider,external_release_id,raw_signature) VALUES('r','needs_review','apple_music','1702623692','sig1');
             INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,locked) VALUES
             ('release','r','genre','Tamil Soundtrack','auto','apple_music',0),
             ('track','t02','track_artist','Automatic Singer','auto','apple_music',0);"
        ).unwrap();
    }
    let gates = Arc::new(GateRegistry::new());
    let gate = Arc::new(EnrichmentIdleGate::new(gates));
    let track_ids = std::collections::HashMap::from([
        ("pub-01".to_string(), "t01".to_string()),
        ("pub-02".to_string(), "t02".to_string()),
    ]);
    let req = |op: &str, input: serde_json::Value| {
        super::handle_enrichment_request(&db, &gate, op, &input, &track_ids).0
    };
    let detail = || {
        let r = req("enrichment.album.detail", json!({"releaseId":"r"}));
        assert_eq!(r["ok"], true, "{r}");
        r["data"].clone()
    };

    // 1. Reject candidate field without locking or altering overlays.
    let d0 = detail();
    let rej = req("enrichment.decisions.save", json!({
        "releaseId":"r",
        "expectedRevision": d0["decisionRevision"],
        "sourceSignature": d0["sourceSignature"],
        "idempotencyKey": "rej-02",
        "changes": [{"trackId":"pub-02","field":"track_title","operation":"reject","value":"Wrong Extended Title"}]
    }));
    assert_eq!(rej["ok"], true, "{rej}");
    let d1 = rej["data"].clone();
    assert_eq!(d1["overlays"], d0["overlays"], "reject must not alter overlays");
    assert_eq!(d1["rejectedFields"].as_array().unwrap().len(), 1);
    assert_eq!(d1["rejectedFields"][0]["trackId"], "t02");
    assert_eq!(d1["rejectedFields"][0]["fieldName"], "track_title");

    // 2. Protect single field, then unlock keeping value intact.
    let prot = req("enrichment.decisions.save", json!({
        "releaseId":"r",
        "expectedRevision": d1["decisionRevision"],
        "sourceSignature": d1["sourceSignature"],
        "idempotencyKey": "prot-genre",
        "changes": [{"field":"genre","operation":"protect"}]
    }));
    assert_eq!(prot["ok"], true, "{prot}");
    let d2 = prot["data"].clone();
    let genre_locked = d2["overlays"].as_array().unwrap().iter()
        .find(|o| o["entityType"] == "release" && o["fieldName"] == "genre").unwrap();
    assert_eq!(genre_locked["locked"], true);

    let unl = req("enrichment.decisions.save", json!({
        "releaseId":"r",
        "expectedRevision": d2["decisionRevision"],
        "sourceSignature": d2["sourceSignature"],
        "idempotencyKey": "unl-genre",
        "changes": [{"field":"genre","operation":"unlock"}]
    }));
    assert_eq!(unl["ok"], true, "{unl}");
    let d3 = unl["data"].clone();
    let genre_unlocked = d3["overlays"].as_array().unwrap().iter()
        .find(|o| o["entityType"] == "release" && o["fieldName"] == "genre").unwrap();
    assert_eq!(genre_unlocked["locked"], false);
    assert_eq!(genre_unlocked["valueText"], "Tamil Soundtrack");

    // 3. Explicit manual set on Track 02 title clears its own rejection; add a rejection on track_artist so restore+undo verifies restoration.
    let set_t2 = req("enrichment.decisions.save", json!({
        "releaseId":"r",
        "expectedRevision": d3["decisionRevision"],
        "sourceSignature": d3["sourceSignature"],
        "idempotencyKey": "set-t2",
        "changes": [{"trackId":"pub-02","field":"track_title","operation":"set","value":"Kanaa Kaanum Kaalangal"}]
    }));
    assert_eq!(set_t2["ok"], true, "{set_t2}");
    let d4a = set_t2["data"].clone();
    assert_eq!(d4a["rejectedFields"].as_array().unwrap().len(), 0, "explicit set clears rejection on same field");

    let rej_art = req("enrichment.decisions.save", json!({
        "releaseId":"r",
        "expectedRevision": d4a["decisionRevision"],
        "sourceSignature": d4a["sourceSignature"],
        "idempotencyKey": "rej-art-t1",
        "changes": [{"trackId":"pub-01","field":"track_artist","operation":"reject","value":"Wrong Credit"}]
    }));
    assert_eq!(rej_art["ok"], true, "{rej_art}");
    let d4 = rej_art["data"].clone();
    assert_eq!(d4["rejectedFields"].as_array().unwrap().len(), 1);

    let prev = req("enrichment.restore.preview", json!({"releaseId":"r","scope":"album"}));
    assert_eq!(prev["ok"], true, "{prev}");
    assert_eq!(prev["data"]["affectedCount"], 3);
    assert_eq!(prev["data"]["manualOverlayCount"], 1);
    assert_eq!(prev["data"]["autoOverlayCount"], 2);
    assert_eq!(prev["data"]["lockedCount"], 1);

    let restored = req("enrichment.decisions.save", json!({
        "releaseId":"r",
        "expectedRevision": d4["decisionRevision"],
        "sourceSignature": d4["sourceSignature"],
        "idempotencyKey": "restore-all",
        "changes": [{"field":"album_all","operation":"restore"}]
    }));
    assert_eq!(restored["ok"], true, "{restored}");
    let d5 = restored["data"].clone();
    assert_eq!(d5["overlays"].as_array().unwrap().len(), 0);
    assert_eq!(d5["rejectedFields"].as_array().unwrap().len(), 0);

    // 4. Undo with stale revision fails; undo with current revision restores overlays + rejection!
    let stale_undo = req("enrichment.decisions.undo", json!({
        "releaseId":"r",
        "expectedRevision": d3["decisionRevision"]
    }));
    assert_eq!(stale_undo["ok"], false);

    let undo_ok = req("enrichment.decisions.undo", json!({
        "releaseId":"r",
        "expectedRevision": d5["decisionRevision"],
        "decisionId": d5["lastDecisionId"]
    }));
    assert_eq!(undo_ok["ok"], true, "{undo_ok}");
    let d6 = undo_ok["data"].clone();
    assert_eq!(d6["overlays"].as_array().unwrap().len(), 3);
    assert_eq!(d6["rejectedFields"].as_array().unwrap().len(), 1);

    // 5. During playback, user decision saves persist in SQLite while undo and restore preview remain idle-gated.
    gate.set_transport_active(true);
    let busy_save = req("enrichment.decisions.save", json!({
        "releaseId":"r",
        "expectedRevision": d6["decisionRevision"],
        "sourceSignature": d6["sourceSignature"],
        "idempotencyKey": "busy-save",
        "changes": [{"trackId":"pub-02","field":"track_title","operation":"set","value":"Queued During Play"}]
    }));
    assert_eq!(busy_save["ok"], true, "{busy_save}");
    let d7 = busy_save["data"].clone();
    assert_eq!(req("enrichment.restore.preview", json!({"releaseId":"r","scope":"album"}))["error"]["code"], "transport_busy");
    assert_eq!(req("enrichment.decisions.undo", json!({"releaseId":"r","expectedRevision": d7["decisionRevision"]}))["error"]["code"], "transport_busy");
    gate.set_transport_active(false);

    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn continuous_baseline_export_counts_and_corruption_cohort() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!("../../../tests/fixtures/enrichment-baseline-dec21.json")).unwrap();
    assert_eq!(fixture["releases"], 899);
    assert_eq!(fixture["tracks"], 5943);
    assert_eq!(fixture["historicalTransientMisses"], 726);
    assert_eq!(fixture["rateBreakerMisses"], 726);
    assert_eq!(fixture["transientMissesInCorruptionCluster"], 116);
    assert_eq!(fixture["trackStates"]["no_match"], 853);
    assert_eq!(fixture["genuineAcoustidMisses"], 127);
    let cohort: serde_json::Value = serde_json::from_str(include_str!("../../../tests/fixtures/enrichment-cohort-dec21.json")).unwrap();
    let rows = cohort["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1993);
    let transient: Vec<_> = rows.iter().filter(|r| r[2]=="no_match" && r[3]=="transient_exhausted").collect();
    assert_eq!(transient.len(),726);
    assert_eq!(transient.iter().filter(|r|r[4]==true).count(),726);
    assert_eq!(transient.iter().filter(|r|r[8]==true).count(),116);
    assert_eq!(transient.iter().map(|r|r[1].as_u64().unwrap()).collect::<std::collections::HashSet<_>>().len(),172);

}

#[test]
fn continuous_provider_cooldown_survives_restart_and_admits_one_probe() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    let mut conn = conn;
    let start = Instant::now();
    let reg = GateRegistry::new();
    let (_, gen) = reg.try_acquire_at("musicbrainz", start).unwrap();
    reg.mark_dispatched("musicbrainz");
    reg.record_at("musicbrainz", gen, GateOutcome::RetryLater(Duration::from_secs(21600)), start);
    for _ in 0..1000 { assert!(reg.try_acquire_at("musicbrainz", start).is_err()); }
    reg.checkpoint(&mut conn, 1000, start).unwrap();
    let restarted = GateRegistry::new();
    restarted.restore(&conn, 1000+10800, start).unwrap();
    assert!(restarted.try_acquire_at("musicbrainz", start+Duration::from_secs(10799)).is_err());
    let probe = start+Duration::from_secs(10800);
    let (_, gen) = restarted.try_acquire_at("musicbrainz", probe).unwrap();
    assert!(restarted.try_acquire_at("musicbrainz", probe).is_err());
    restarted.record_at("musicbrainz", gen, GateOutcome::Cancelled, probe);
    assert!(restarted.try_acquire_at("musicbrainz", probe+Duration::from_secs(2)).is_ok());
    let counts: (u64,u64,u64) = conn.query_row("SELECT dispatched,deferrals,completed FROM enrichment_provider_state WHERE provider='musicbrainz'", [], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(counts, (1,1000,0));
}

#[test]
fn continuous_historical_recovery_is_selective_and_idempotent() {
    let dir = temp_dir("continuous-recovery");
    let db = AppDb::new(dir.join("test.db")).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Root',?1,'local','native',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Album',?1,'Album','Artist',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    for (id,artist,reason,online) in [("a","Unknown Artist","transient_exhausted",1),("b","Known Singer","transient_exhausted",1),("c","Unknown Artist","acoustid_no_match",1),("d","Unknown Artist","transient_exhausted",1),("e","Unknown Artist","transient_exhausted",0)] {
        conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at) VALUES(?1,'r','m',?2,'Album',?3,?1,100,1,'Song',?4,'Album',1,1,180,'FLAC',?5,CURRENT_TIMESTAMP)",params![id,dir.to_string_lossy(),dir.join(id).to_string_lossy(),artist,online]).unwrap();
        conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status,reason_code,last_error) VALUES(?1,'r','no_match',?2,'rate/breaker deferred 1s')",params![id,reason]).unwrap();
    }
    conn.execute("INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,locked) VALUES('track','d','track_artist','Unknown Artist','user',1)",[]).unwrap();
    let counts = super::schema::recover_historical_transients(&mut conn,100,1000,true).unwrap();
    assert_eq!(counts.get("eligible"),Some(&1));
    assert_eq!(counts.get("already_known"),Some(&1));
    assert_eq!(counts.get("protected"),Some(&1));
    assert_eq!(counts.get("offline"),Some(&1));
    assert_eq!(super::schema::recover_historical_transients(&mut conn,100,1000,false).unwrap(),counts);
    assert!(super::schema::recover_historical_transients(&mut conn,100,1000,false).unwrap().is_empty());
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM enrichment_track_state WHERE status='pending' AND track_id='a' AND next_retry_at>=1000",[],|r|r.get(0)).unwrap();
    assert_eq!(count,1);
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM enrichment_track_state WHERE status='no_match'",[],|r|r.get(0)).unwrap();
    assert_eq!(count,4);
    // Previously excluded offline work is rechecked, without replaying recovered rows.
    conn.execute("UPDATE tracks SET is_online=1 WHERE id='e'",[]).unwrap();
    assert!(super::schema::recover_historical_transients(&mut conn,100,1001,false).unwrap().is_empty());
    let reconsider = super::schema::recover_historical_transients(&mut conn,100,87400,false).unwrap();
    assert_eq!(reconsider.get("eligible"),Some(&1));
    assert_eq!(conn.query_row("SELECT status FROM enrichment_track_state WHERE track_id='e'",[],|r|r.get::<_,String>(0)).unwrap(),"pending");

    // A factual miss remains terminal until 30 days; an unconfigured lookup waits for configuration.
    let now=10_000_000i64;
    conn.execute("UPDATE enrichment_track_state SET updated_at=datetime(?1,'unixepoch') WHERE track_id='c'",[now-2592000+1]).unwrap();
    conn.execute("UPDATE tracks SET artist_credit='Unknown Artist' WHERE id='b'",[]).unwrap();
    conn.execute("UPDATE enrichment_track_state SET reason_code='acoustid_unconfigured' WHERE track_id='b'",[]).unwrap();
    assert_eq!(super::schema::reconsider_track_misses(&mut conn,now,false).unwrap(),0);
    assert_eq!(super::schema::reconsider_track_misses(&mut conn,now+1,false).unwrap(),1);
    assert_eq!(super::schema::reconsider_track_misses(&mut conn,now+1,true).unwrap(),1);
    let count:i64=conn.query_row("SELECT COUNT(*) FROM enrichment_track_state WHERE track_id IN ('b','c') AND status='pending' AND reason_code='periodic_reconsideration'",[],|r|r.get(0)).unwrap();
    assert_eq!(count,2);
    assert_eq!(super::schema::reconsider_track_misses(&mut conn,now+2,true).unwrap(),0);
}

#[test]
fn continuous_override_uses_shared_provider_buckets() {
    use super::artwork_worker::override_provider;
    assert_eq!(override_provider("https://is1-ssl.mzstatic.com/image.jpg"),"itunes_cdn");
    assert_eq!(override_provider("https://coverartarchive.org/release/abc"),"coverartarchive");
    assert_eq!(override_provider("https://upload.wikimedia.org/example"),"wikimedia");
    assert_eq!(override_provider("https://e-cdns-images.dzcdn.net/image"),"deezer");
    assert_eq!(override_provider("https://example.com/mzstatic.com"),"artwork_override");
    assert_eq!(override_provider("https://mzstatic.com.example.com/image"),"artwork_override");
}

#[test]
fn continuous_deep_album_job_lease_atomic_ack_and_restart() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO enrichment_album_state(release_id,status,raw_signature) VALUES('r','needs_review','evidence')",[]).unwrap();
    let tx=conn.transaction().unwrap();
    super::schedule::enqueue_deep_album(&tx,"r","evidence",1000).unwrap();
    super::schedule::enqueue_deep_album(&tx,"r","evidence",1001).unwrap();
    tx.commit().unwrap();
    assert!(super::schedule::claim_deep_album(&mut conn,999).unwrap().is_none());
    let job=super::schedule::claim_deep_album(&mut conn,1000).unwrap().unwrap();
    assert!(super::schedule::claim_deep_album(&mut conn,1901).unwrap().is_none());
    let recovered=super::schedule::claim_deep_album(&mut conn,3700).unwrap().unwrap();
    assert_eq!(job.id,recovered.id);
    let tx=conn.transaction().unwrap();
    assert!(!super::schedule::acknowledge_deep_album(&tx,&job,"evidence",3701).unwrap());
    assert!(!super::schedule::acknowledge_deep_album(&tx,&recovered,"changed",3701).unwrap());
    assert!(super::schedule::acknowledge_deep_album(&tx,&recovered,"evidence",3701).unwrap());
    tx.rollback().unwrap();
    let tx=conn.transaction().unwrap();
    assert!(super::schedule::acknowledge_deep_album(&tx,&recovered,"evidence",3702).unwrap());
    tx.commit().unwrap();
    assert!(super::schedule::claim_deep_album(&mut conn,10000).unwrap().is_none());
}

#[test]
fn continuous_deep_budget_shared_across_providers() {
    let reg=GateRegistry::new();
    reg.set_pass(false,true);
    let t=Instant::now();
    assert_eq!(reg.try_acquire_at("musicbrainz",t).unwrap().0,Duration::ZERO);
    assert_eq!(reg.try_acquire_at("apple_music",t).unwrap().0,Duration::from_secs(10));
    assert_eq!(reg.try_acquire_at("acoustid",t).unwrap().0,Duration::from_secs(20));
}

#[test]
fn continuous_pacing_uses_actual_dispatch_after_journal_delay() {
    let reg=GateRegistry::new();
    let t=Instant::now();
    assert_eq!(reg.try_acquire_at("musicbrainz",t).unwrap().0,Duration::ZERO);
    let dispatched=t+Duration::from_secs(3);
    reg.mark_dispatched_at("musicbrainz",dispatched);
    reg.record_at("musicbrainz",0,GateOutcome::Success,dispatched);
    assert_eq!(reg.try_acquire_at("musicbrainz",dispatched).unwrap().0,Duration::from_millis(1100));
    assert_eq!(reg.try_acquire_at("apple_music",dispatched).unwrap().0,Duration::ZERO);

    let deep=GateRegistry::new();
    deep.set_pass(false,true);
    assert_eq!(deep.try_acquire_at("musicbrainz",t).unwrap().0,Duration::ZERO);
    deep.mark_dispatched_at("musicbrainz",dispatched);
    deep.record_at("musicbrainz",0,GateOutcome::Success,dispatched);
    assert_eq!(deep.try_acquire_at("apple_music",dispatched).unwrap().0,Duration::from_secs(10));
}

#[test]
fn continuous_credit_reconciliation_acquires_writer_before_reading() {
    let dir=temp_dir("continuous-credit-wal");
    let path=dir.join("test.db");
    let db=AppDb::new(path.clone()).unwrap();
    let conn=db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.pragma_update(None,"journal_mode","WAL").unwrap();
    conn.busy_timeout(Duration::ZERO).unwrap();
    let other=rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE contention_probe(x INTEGER); INSERT INTO contention_probe VALUES(1); SAVEPOINT old_deferred_path;").unwrap();
    let _:i64=conn.query_row("SELECT x FROM contention_probe",[],|r|r.get(0)).unwrap();
    other.execute("UPDATE contention_probe SET x=2",[]).unwrap();
    let error=conn.execute("UPDATE contention_probe SET x=3",[]).unwrap_err();
    assert!(matches!(error,rusqlite::Error::SqliteFailure(code,_) if code.extended_code==517));
    conn.execute_batch("ROLLBACK TO old_deferred_path; RELEASE old_deferred_path;").unwrap();

    other.execute_batch("BEGIN IMMEDIATE;").unwrap();
    let error=reconcile_track_effective_credits(&conn,"missing-track").unwrap_err();
    assert!(matches!(error,rusqlite::Error::SqliteFailure(code,_) if code.extended_code==5));
    assert!(conn.is_autocommit());
    other.execute_batch("COMMIT;").unwrap();
    assert!(reconcile_track_effective_credits(&conn,"missing-track").unwrap().is_empty());
    assert!(conn.is_autocommit());
}

#[test]
fn continuous_immediate_stop_does_not_bypass_enrichment_cooldown() {
    let gate=EnrichmentIdleGate::new(Arc::new(GateRegistry::new()));
    gate.set_cooldown_ms(50);
    gate.set_transport_active(true);
    gate.set_transport_active(false);
    gate.clear_cooldown();
    assert!(!gate.is_idle_now());
    std::thread::sleep(Duration::from_millis(65));
    assert!(gate.is_idle_now());
}

#[test]
fn continuous_dispatch_fence_survives_unclean_restart_and_preserves_other_providers() {
    let dir = temp_dir("continuous-fenced-restart");
    let path = dir.join("test.db");
    {
        let db = AppDb::new(path.clone()).unwrap();
        ensure_schema(&db.conn.lock()).unwrap();
        let reg = Arc::new(GateRegistry::new());
        let idle = Arc::new(EnrichmentIdleGate::new(reg.clone()));
        reg.attach_journal(rusqlite::Connection::open(&path).unwrap(), &idle).unwrap();
        let (_, _) = reg.try_acquire_at("musicbrainz", Instant::now()).unwrap();
        assert!(reg.begin_dispatch("musicbrainz"));
        // Simulate process loss after dispatch but before observing a response.
    }
    let reg = Arc::new(GateRegistry::new());
    let idle = Arc::new(EnrichmentIdleGate::new(reg.clone()));
    reg.attach_journal(rusqlite::Connection::open(&path).unwrap(), &idle).unwrap();
    assert!((118..=120).contains(&reg.try_acquire_at("musicbrainz", Instant::now()).unwrap_err().as_secs()));
    let (_, gen) = reg.try_acquire_at("apple_music", Instant::now()).unwrap();
    assert!(reg.begin_dispatch("apple_music"));
    reg.record_at("apple_music", gen, GateOutcome::RetryLater(Duration::from_secs(21600)), Instant::now());
    let conn = rusqlite::Connection::open(&path).unwrap();
    let (deadline, dispatched): (i64,u64) = conn.query_row("SELECT deadline,dispatched FROM enrichment_provider_state WHERE provider='apple_music'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert!(deadline >= epoch_secs()+21598);
    assert_eq!(dispatched,1);
    let fences: i64=conn.query_row("SELECT COUNT(*) FROM enrichment_provider_dispatch_fence",[],|r|r.get(0)).unwrap();
    assert_eq!(fences,0);
    // Playback revocation must prevent another dispatch and defer state persistence.
    let (_, gen) = reg.try_acquire_at("deezer",Instant::now()).unwrap();
    assert!(reg.begin_dispatch("deezer"));
    idle.set_transport_active(true);
    reg.record_at("deezer",gen,GateOutcome::RetryLater(Duration::from_secs(1000)),Instant::now());
    assert!(!reg.begin_dispatch("wikimedia"));
    let fences: i64=conn.query_row("SELECT COUNT(*) FROM enrichment_provider_dispatch_fence WHERE provider='deezer'",[],|r|r.get(0)).unwrap();
    assert_eq!(fences,1);
    idle.set_cooldown_ms(0);
    idle.set_transport_active(false);
    reg.flush_journal().unwrap();
    let fences: i64=conn.query_row("SELECT COUNT(*) FROM enrichment_provider_dispatch_fence",[],|r|r.get(0)).unwrap();
    assert_eq!(fences,0);
}

#[test]
fn qwen_dispatch_fence_uses_short_local_recovery_window() {
    let dir = temp_dir("qwen-local-fenced-restart");
    let path = dir.join("test.db");
    {
        let db = AppDb::new(path.clone()).unwrap();
        ensure_schema(&db.conn.lock()).unwrap();
        let reg = Arc::new(GateRegistry::new());
        let idle = Arc::new(EnrichmentIdleGate::new(reg.clone()));
        reg.attach_journal(rusqlite::Connection::open(&path).unwrap(), &idle).unwrap();
        let (_, _) = reg.try_acquire_at("qwen", Instant::now()).unwrap();
        assert!(reg.begin_dispatch("qwen"));
        let (_, _) = reg.try_acquire_at("musicbrainz", Instant::now()).unwrap();
        assert!(reg.begin_dispatch("musicbrainz"));
        // Simulate process loss after dispatch before observing either response.
    }
    let reg = Arc::new(GateRegistry::new());
    let idle = Arc::new(EnrichmentIdleGate::new(reg.clone()));
    reg.attach_journal(rusqlite::Connection::open(&path).unwrap(), &idle).unwrap();
    let qwen_wait = reg.try_acquire_at("qwen", Instant::now()).unwrap_err();
    assert!(qwen_wait >= Duration::from_secs(28) && qwen_wait <= Duration::from_secs(30));
    assert!((118..=120).contains(&reg.try_acquire_at("musicbrainz", Instant::now()).unwrap_err().as_secs()));

    // Also clamp a legacy 24h qwen fence already persisted in SQLite.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE enrichment_provider_dispatch_fence SET unknown_until=?1 WHERE provider='qwen'",
        [epoch_secs().saturating_add(24 * 3600)],
    ).unwrap();
    drop(conn);
    let restored = Arc::new(GateRegistry::new());
    let restored_idle = Arc::new(EnrichmentIdleGate::new(restored.clone()));
    restored.attach_journal(rusqlite::Connection::open(&path).unwrap(), &restored_idle).unwrap();
    let clamped_wait = restored.try_acquire_at("qwen", Instant::now()).unwrap_err();
    assert!(clamped_wait >= Duration::from_secs(28) && clamped_wait <= Duration::from_secs(30));

    // Also clamp a legacy 24h qwen cooldown already moved into enrichment_provider_state.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("DELETE FROM enrichment_provider_dispatch_fence WHERE provider='qwen'", []).unwrap();
    conn.execute(
        "INSERT INTO enrichment_provider_state(provider,deadline,failures,recoveries,dispatched,deferrals,completed) VALUES('qwen',?1,5,0,1,0,0) ON CONFLICT(provider) DO UPDATE SET deadline=excluded.deadline,failures=excluded.failures",
        [epoch_secs().saturating_add(24 * 3600)],
    ).unwrap();
    drop(conn);
    let state_restored = Arc::new(GateRegistry::new());
    let state_idle = Arc::new(EnrichmentIdleGate::new(state_restored.clone()));
    state_restored.attach_journal(rusqlite::Connection::open(&path).unwrap(), &state_idle).unwrap();
    let state_wait = state_restored.try_acquire_at("qwen", Instant::now()).unwrap_err();
    assert!(state_wait >= Duration::from_secs(28) && state_wait <= Duration::from_secs(30));
    let persisted_deadline: i64 = rusqlite::Connection::open(&path).unwrap()
        .query_row("SELECT deadline FROM enrichment_provider_state WHERE provider='qwen'", [], |r| r.get(0)).unwrap();
    assert!(persisted_deadline <= epoch_secs().saturating_add(35));
}

#[test]
fn continuous_provider_jobs_cache_success_and_isolate_retry() {
    use super::schedule::{claim_provider_album, claim_provider_search, finish_provider_album, ProviderAlbumAdmission::*};
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    let Ready(healthy) = claim_provider_album(&mut conn,"r","apple_music","quick","s",1000).unwrap() else { panic!("healthy lease") };
    let Ready(blocked) = claim_provider_album(&mut conn,"r","musicbrainz","quick","s",1000).unwrap() else { panic!("blocked lease") };
    assert!(finish_provider_album(&mut conn,healthy,1001,&Ok(Vec::<CandidateAlbum>::new())).unwrap());
    assert!(finish_provider_album(&mut conn,blocked,1001,&Err::<Vec<CandidateAlbum>,_>(ProviderError::RetryLater(Duration::from_secs(21600)))).unwrap());
    assert!(matches!(claim_provider_album(&mut conn,"r","apple_music","quick","s",1002).unwrap(),Cached(items) if items.is_empty()));
    assert!(matches!(claim_provider_album(&mut conn,"r","musicbrainz","quick","s",1002).unwrap(),Deferred(d) if d>=21599));
    let Ready(retry) = claim_provider_album(&mut conn,"r","musicbrainz","quick","s",22602).unwrap() else { panic!("retry lease") };
    assert_eq!(retry.id,blocked.id);
    assert!(!finish_provider_album(&mut conn,blocked,22603,&Ok(Vec::<CandidateAlbum>::new())).unwrap());
    let Ready(a) = claim_provider_search::<RecordingCandidate>(&mut conn,"r","t1","track_artist","recording_search","musicbrainz","deep","s",1000).unwrap() else { panic!("track lease") };
    let Ready(b) = claim_provider_search::<RecordingCandidate>(&mut conn,"r","t2","track_artist","recording_search","musicbrainz","deep","s",1000).unwrap() else { panic!("sibling lease") };
    assert_ne!(a.id,b.id);
    assert!(finish_provider_album(&mut conn,a,1001,&Ok(Vec::<RecordingCandidate>::new())).unwrap());
    assert!(matches!(claim_provider_search::<RecordingCandidate>(&mut conn,"r","t1","track_artist","recording_search","musicbrainz","deep","s",1002).unwrap(),Cached(_)));
    assert!(matches!(claim_provider_search::<RecordingCandidate>(&mut conn,"r","t2","track_artist","recording_search","musicbrainz","deep","s",1002).unwrap(),Deferred(_)));
}

#[test]
fn continuous_parent_retry_wakes_for_earliest_provider_without_bypassing_longer_cooldown() {
    use super::schedule::{claim_provider_album, finish_provider_album, next_album_provider_retry, ProviderAlbumAdmission::*};
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    for (provider,delay) in [("musicbrainz",21600),("apple_music",300)] {
        let Ready(lease)=claim_provider_album(&mut conn,"r",provider,"quick","s",1000).unwrap() else {panic!()};
        assert!(finish_provider_album(&mut conn,lease,1001,&Err::<Vec<CandidateAlbum>,_>(ProviderError::RetryLater(Duration::from_secs(delay)))).unwrap());
    }
    assert_eq!(next_album_provider_retry(&conn,"r","quick","s",None).unwrap(),Some(1301));
    assert!(matches!(claim_provider_album(&mut conn,"r","musicbrainz","quick","s",1301).unwrap(),Deferred(21300)));
    let Ready(lease)=claim_provider_album(&mut conn,"r","apple_music","quick","s",1301).unwrap() else {panic!()};
    assert!(finish_provider_album(&mut conn,lease,1302,&Ok(Vec::<CandidateAlbum>::new())).unwrap());
    assert_eq!(next_album_provider_retry(&conn,"r","quick","s",None).unwrap(),Some(22601));
}

#[test]
fn continuous_import_preemption_reserves_backlog_and_never_overrides_playback() {
    assert_eq!((0..1000).filter(|n| super::schedule::reserved_backlog_slot(*n)).count(),250);
    let gate=EnrichmentIdleGate::new(Arc::new(GateRegistry::new()));
    gate.start_deep_pass(true);
    gate.catalogue_changed();
    assert!(!gate.is_idle_now());
    gate.start_deep_pass(false);
    gate.catalogue_changed();
    assert!(gate.is_idle_now());
    gate.set_transport_active(true);
    assert!(!gate.is_idle_now());
}

#[test]
fn continuous_quick_queue_reserves_actual_oldest_due_album() {
    let dir=temp_dir("continuous-queue-fairness");
    let db=AppDb::new(dir.join("test.db")).unwrap();
    let conn=db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Root',?1,'local','native',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    for (id,attempts,updated,due,online) in [("old",3,"2020-01-01 00:00:00",0,1),("new",0,"2021-01-01 00:00:00",0,1),("future",0,"2019-01-01 00:00:00",i64::MAX,1),("offline",0,"2018-01-01 00:00:00",0,0)] {
        conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES(?1,?1,?2,?1,'Artist',CURRENT_TIMESTAMP)",params![id,dir.join(id).to_string_lossy()]).unwrap();
        conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at) VALUES(?1,?1,'m',?2,?1,?3,?1,100,1,'Song','Unknown',?1,1,1,180,'FLAC',?4,CURRENT_TIMESTAMP)",params![id,dir.join(id).to_string_lossy(),dir.join(id).join("song.flac").to_string_lossy(),online]).unwrap();
        conn.execute("INSERT INTO enrichment_album_state(release_id,status,attempt_count,updated_at,next_retry_at) VALUES(?1,'pending',?2,?3,?4)",params![id,attempts,updated,due]).unwrap();
    }
    for slot in 0..12 {
        let reserved=super::schedule::reserved_backlog_slot(slot);
        assert_eq!(super::worker::next_pending_album(&conn,reserved).as_deref(),Some(if reserved {"old"}else{"new"}));
    }
    for (id,reason,due) in [("old","ordinary",0),("new","historical_transient_recovery",0),("future","ordinary",i64::MAX),("offline","ordinary",0)] {
        conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status,reason_code,next_retry_at,updated_at) VALUES(?1,?1,'pending',?2,?3,CASE WHEN ?1='old' THEN '2020-01-01 00:00:00' ELSE '2021-01-01 00:00:00' END)",params![id,reason,due]).unwrap();
    }
    // Album and Batch work must have first refusal before track fingerprinting.
    assert!(super::worker::next_pending_track(&conn).is_none());
    conn.execute("UPDATE enrichment_album_state SET status='needs_review'",[]).unwrap();
    conn.execute("INSERT INTO enrichment_batches(release_id,signature,account,raw,revision,payload,state,created) VALUES('old','s','a','raw',0,'{}','running',0)",[]).unwrap();
    assert_eq!(super::worker::next_pending_track(&conn).unwrap().0,"new");
    conn.execute("UPDATE enrichment_batches SET state='consumed'",[]).unwrap();
    assert_eq!(super::worker::next_pending_track(&conn).unwrap().0,"old");
    let audit=super::schedule::scheduler_audit(&conn,epoch_secs()).unwrap();
    assert_eq!(audit["trackQueue"],serde_json::json!({"pending":4,"dueOnline":2,"dueBeforeDeepIdle":2,"dueRequiringDeepIdle":0,"futureOnline":1,"offlineOrMissing":1}));
    // Age-based reconsideration must not reopen an offline or protected release.
    let now=3_000_000;
    for id in ["old","new","offline","future"] {
        conn.execute("UPDATE enrichment_album_state SET status='no_match',raw_signature='s',last_error=NULL WHERE release_id=?1",[id]).unwrap();
        conn.execute("INSERT INTO enrichment_jobs(release_id,field,pass,strategy,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES(?1,'album_metadata','deep','album_lookup',20,'completed',0,'s',1,?2)",params![id, if id=="future" {now-2591999} else {now-2592000}]).unwrap();
    }
    conn.execute("INSERT INTO enrichment_field_rejections(release_id,entity_type,entity_id,field_name) VALUES('new','release','new','album')",[]).unwrap();
    drop(conn);
    let mut conn=db.conn.lock();
    assert_eq!(super::schedule::reconsider_album_misses(&mut conn,now).unwrap(),2);
    let pending: String=conn.query_row("SELECT group_concat(release_id) FROM enrichment_jobs WHERE status='pending'",[],|r|r.get(0)).unwrap();
    assert_eq!(pending,"old");
    assert_eq!(super::schedule::reconsider_album_misses(&mut conn,now+1).unwrap(),1);
    assert_eq!(super::schedule::reconsider_album_misses(&mut conn,now+2).unwrap(),0);
    drop(conn);drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn continuous_cancelled_lease_released_only_when_idle() {
    use super::schedule::{claim_provider_album,finish_provider_album,ProviderAlbumAdmission::*};
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    let now=epoch_secs();
    let Ready(lease)=claim_provider_album(&mut conn,"r","musicbrainz","deep","s",now).unwrap() else {panic!()};
    let gate=EnrichmentIdleGate::new(Arc::new(GateRegistry::new()));
    gate.set_transport_active(true);
    gate.abandon_provider(lease);
    gate.drain_abandoned_jobs(&conn).unwrap();
    assert!(matches!(claim_provider_album(&mut conn,"r","musicbrainz","deep","s",now).unwrap(),Deferred(_)));
    gate.set_cooldown_ms(0);
    gate.set_transport_active(false);
    gate.drain_abandoned_jobs(&conn).unwrap();
    let (due,deferrals):(i64,i64)=conn.query_row("SELECT next_attempt_at,deferrals FROM enrichment_jobs WHERE job_id=?1",[lease.id],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(deferrals,0);
    let Ready(new_lease)=claim_provider_album(&mut conn,"r","musicbrainz","deep","s",due).unwrap() else {panic!()};
    assert_ne!(lease.expiry,new_lease.expiry);
    assert!(!finish_provider_album(&mut conn,lease,due,&Ok(Vec::<CandidateAlbum>::new())).unwrap());
    assert!(finish_provider_album(&mut conn,new_lease,due,&Ok(Vec::<CandidateAlbum>::new())).unwrap());
}

#[test]
fn continuous_acoustid_credential_rejection_is_persistent_and_not_a_miss() {
    use super::schema::{acoustid_credential_rejected,reject_acoustid_credential};
    let dir=temp_dir("continuous-credential");
    let path=dir.join("test.db");
    let db=AppDb::new(path.clone()).unwrap();
    ensure_schema(&db.conn.lock()).unwrap();
    assert!(!acoustid_credential_rejected(&db.conn.lock(),"fake-old").unwrap());
    reject_acoustid_credential(&db.conn.lock(),"fake-old").unwrap();
    drop(db);
    let conn=rusqlite::Connection::open(&path).unwrap();
    assert!(acoustid_credential_rejected(&conn,"fake-old").unwrap());
    assert!(!acoustid_credential_rejected(&conn,"fake-new").unwrap());
    let digest:String=conn.query_row("SELECT credential_digest FROM enrichment_credential_rejection",[],|r|r.get(0)).unwrap();
    assert_eq!(digest.len(),64);
    assert!(!digest.contains("fake-old"));
    assert_eq!(super::providers::parse_acoustid_error_json(reqwest::StatusCode::UNAUTHORIZED,""),ProviderError::InvalidCredentials);
    assert_eq!(super::providers::parse_acoustid_error_json(reqwest::StatusCode::OK,r#"{"status":"error","error":{"code":2,"message":"invalid client key"}}"#),ProviderError::InvalidCredentials);
    drop(conn);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn continuous_seven_virtual_days_of_provider_retry() {
    use super::schedule::{claim_provider_album, finish_provider_album, ProviderAlbumAdmission::*};
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    conn.execute_batch("CREATE TABLE tracks(id TEXT PRIMARY KEY,is_online INTEGER);").unwrap();
    let start=1_000_000i64;
    let end=start+7*86400;
    let Ready(healthy)=claim_provider_album(&mut conn,"r","apple_music","deep","s",start).unwrap() else {panic!()};
    assert!(finish_provider_album(&mut conn,healthy,start,&Ok(Vec::<CandidateAlbum>::new())).unwrap());
    let mut attempts=0;
    let mut last_due=start;
    // Advancing virtual epoch exercises the persistent job scheduler without sleeping
    // or calling external providers. A real seven-day worker run remains separate.
    for now in (start..=end).step_by(60) {
        match claim_provider_album(&mut conn,"r","musicbrainz","deep","s",now).unwrap() {
            Ready(lease) => {
                assert!(now>=last_due);
                attempts+=1;
                assert!(finish_provider_album(&mut conn,lease,now,&Err::<Vec<CandidateAlbum>,_>(ProviderError::RetryLater(Duration::from_secs(21600)))).unwrap());
                last_due=conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE job_id=?1",[lease.id],|r|r.get(0)).unwrap();
                assert!(last_due>=now+21600);
            }
            Deferred(seconds) => assert!(now+seconds>=last_due),
            Cached(_) => panic!("temporary error became factual miss"),
            super::schedule::ProviderAlbumAdmission::Blocked => panic!("rate limit exhausted retry budget"),
        }
        assert!(matches!(claim_provider_album(&mut conn,"r","apple_music","deep","s",now).unwrap(),Cached(_)));
    }
    assert!((7..=29).contains(&attempts));
    let (status, deferrals):(String,i64)=conn.query_row("SELECT status,deferrals FROM enrichment_jobs WHERE provider='musicbrainz'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(status,"pending");
    assert_eq!(deferrals,attempts);
    let audit=super::schedule::scheduler_audit(&conn,end).unwrap();
    let jobs=audit["jobGroups"].as_array().unwrap();
    assert_eq!(jobs.len(),2);
    assert!(jobs.iter().any(|j|j["provider"]=="musicbrainz" && j["deferrals"]==attempts && j["nextEligibleAt"].as_i64().unwrap()>end));
}

#[test]
fn continuous_artwork_lease_recovery_and_reenqueue_fences() {
    use super::schedule::{claim_artwork,release_artwork};
    let conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    conn.execute_batch("CREATE TABLE tracks(id TEXT PRIMARY KEY,is_online INTEGER);").unwrap();
    conn.execute("INSERT INTO artwork_queue(entity_kind,entity_id,priority,enqueued_at) VALUES('album','r',20,100)",[]).unwrap();
    let first=claim_artwork(&conn,"album","r",100).unwrap().unwrap();
    assert!(claim_artwork(&conn,"album","r",1899).unwrap().is_none());
    let recovered=claim_artwork(&conn,"album","r",1900).unwrap().unwrap();
    assert!(!release_artwork(&conn,&first).unwrap());
    // A new user request invalidates the old lease even within the same second.
    conn.execute("UPDATE artwork_queue SET override_url='https://example.invalid/new',priority=0,enqueued_at=1900 WHERE entity_kind='album' AND entity_id='r'",[]).unwrap();
    let new=claim_artwork(&conn,"album","r",1900).unwrap().unwrap();
    assert!(!release_artwork(&conn,&recovered).unwrap());
    let audit=super::schedule::scheduler_audit(&conn,1900).unwrap();
    assert_eq!(audit["artworkQueue"][0]["leased"],1);
    assert!(!audit.to_string().contains("example.invalid"));
    assert!(release_artwork(&conn,&new).unwrap());
    assert!(claim_artwork(&conn,"album","r",1900).unwrap().is_some());
}

#[test]
fn continuous_circuit_denials_do_not_push_track_parent_beyond_provider_deadline() {
    use super::schedule::{claim_provider_search,finish_provider_album,next_track_provider_retry,ProviderAlbumAdmission::*};
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    for now in (1000..1010).step_by(1) {
        let Ready(lease)=claim_provider_search::<RecordingCandidate>(&mut conn,"r","t","track_artist","recording_search","musicbrainz","deep","sig",now).unwrap() else {panic!()};
        assert!(finish_provider_album(&mut conn,lease,now,&Err::<Vec<RecordingCandidate>,_>(ProviderError::CircuitOpen(Duration::from_secs(1)))).unwrap());
        assert_eq!(next_track_provider_retry(&conn,"t","sig").unwrap(),Some(now+1));
    }
    assert_eq!(next_track_provider_retry(&conn,"t","stale").unwrap(),None);
}

#[test]
fn continuous_upgrade_retires_apple_noop_and_repairs_stalled_track() {
    use super::schedule::{claim_provider_search,repair_track_retry_batch,ProviderAlbumAdmission::*};
    let dir=temp_dir("continuous-upgrade-repair");
    let db=AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn=db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Roja',?1,'Roja','Unknown Artist',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at) VALUES('t','r','m',?1,'Roja',?2,'track.wav',100,1,'Song','Unknown Artist','Roja',5.0,'WAV',1,CURRENT_TIMESTAMP)",params![dir.to_string_lossy(),dir.join("track.wav").to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status,next_retry_at) VALUES('t','r','pending',999999)",[]).unwrap();
    conn.execute("INSERT INTO enrichment_jobs(release_id,track_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES('r','t','track_artist','deep','recording_search','apple_music',10,'completed',0,'sig',1,1000)",[]).unwrap();
    conn.execute("INSERT INTO enrichment_job_evidence(job_id,candidates_json) VALUES(last_insert_rowid(),'[]')",[]).unwrap();
    assert!(repair_track_retry_batch(&mut conn,2000).unwrap());
    assert_eq!(conn.query_row("SELECT next_retry_at FROM enrichment_track_state WHERE track_id='t'",[],|r|r.get::<_,i64>(0)).unwrap(),2000);
    assert!(matches!(claim_provider_search::<RecordingCandidate>(&mut conn,"r","t","track_artist","recording_search","apple_music","deep","sig",2000).unwrap(),Ready(_)));
    assert_eq!(conn.query_row("SELECT status FROM enrichment_jobs WHERE strategy_version=1",[],|r|r.get::<_,String>(0)).unwrap(),"superseded");
    conn.execute("UPDATE enrichment_track_state SET next_retry_at=999999",[]).unwrap();
    assert!(repair_track_retry_batch(&mut conn,3000).unwrap());
    assert_eq!(conn.query_row("SELECT next_retry_at FROM enrichment_track_state",[],|r|r.get::<_,i64>(0)).unwrap(),999999);
    drop(conn);
    drop(db);
    let _=std::fs::remove_dir_all(&dir);
}

#[test]
fn gemini_follows_local_research_without_extended_idle() {
    let gates = Arc::new(GateRegistry::new());
    let gate = EnrichmentIdleGate::new(gates.clone());
    gate.set_test_idle_elapsed(super::worker::COOLDOWN_MS + 1);
    gates.set_pass(true, false);
    assert!(!gate.gemini_ready(false));
    gate.start_deep_pass(false);
    assert!(!gate.gemini_ready(true));
    assert!(gate.gemini_ready(false));
    gate.set_transport_active(true);
    assert!(!gate.gemini_ready(false));
    gate.set_transport_active(false);
    assert!(!gate.gemini_ready(false)); // post-playback cooldown
}

#[test]
fn continuous_deep_album_can_claim_while_quick_parent_is_deferred() {
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO enrichment_album_state(release_id,status,raw_signature,next_retry_at) VALUES('r','pending','sig',999999)",[]).unwrap();
    let tx=conn.transaction().unwrap();
    super::schedule::enqueue_deep_album(&tx,"r","sig",1000).unwrap();
    tx.commit().unwrap();
    assert!(super::schedule::claim_deep_album(&mut conn,999).unwrap().is_none());
    assert!(super::schedule::claim_deep_album(&mut conn,1000).unwrap().is_some());
}

#[test]
fn continuous_repeated_rate_limit_probes_back_off() {
    let reg=GateRegistry::new();
    let start=Instant::now();
    let (_,gen)=reg.try_acquire_at("musicbrainz",start).unwrap();
    reg.record_at("musicbrainz",gen,GateOutcome::RetryLater(Duration::from_secs(60)),start);
    let probe=start+Duration::from_secs(60);
    let (_,gen)=reg.try_acquire_at("musicbrainz",probe).unwrap();
    reg.record_at("musicbrainz",gen,GateOutcome::RetryLater(Duration::from_secs(60)),probe);
    assert!(reg.try_acquire_at("musicbrainz",probe+Duration::from_secs(299)).is_err());
    let probe=probe+Duration::from_secs(300);
    let (_,gen)=reg.try_acquire_at("musicbrainz",probe).unwrap();
    reg.record_at("musicbrainz",gen,GateOutcome::RetryLater(Duration::from_secs(60)),probe);
    assert!(reg.try_acquire_at("musicbrainz",probe+Duration::from_secs(899)).is_err());
    assert!(reg.try_acquire_at("musicbrainz",probe+Duration::from_secs(900)).is_ok());
}

#[test]
fn continuous_fingerprint_resolves_track_despite_deferred_text_provider() {
    let dir=temp_dir("continuous-independent-fingerprint");
    let db=AppDb::new(dir.join("cadence.db")).unwrap();
    let wav=dir.join("track.wav");
    write_test_wav_file(&wav,44100,2,5,300.0);
    let mut conn=db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Roja',?1,'Roja','Unknown Artist',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at) VALUES('t','r','m',?1,'Roja',?2,'track.wav',100,1,'Transient Track','Unknown Artist','Roja',5.0,'WAV',1,CURRENT_TIMESTAMP)",params![dir.to_string_lossy(),wav.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status) VALUES('t','r','pending')",[]).unwrap();
    set_acoustid_api_key(&conn,Some("test-key")).unwrap();
    let gates=Arc::new(GateRegistry::new());
    let gate=EnrichmentIdleGate::new(gates.clone());
    gates.set_pass(false,true);
    gate.set_test_idle_elapsed(super::schedule::EXPENSIVE_IDLE_MS+1000);
    let providers:Vec<Arc<dyn MetadataProvider>>=vec![Arc::new(StepB2MockProvider{transient_left:AtomicUsize::new(1)})];
    let client=Arc::new(MockAcoustIdClient{calls:AtomicUsize::new(0),behavior:MockAcoustIdBehavior::ScoreWithRecording(0.98,"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".into(),Some("Minmini".into()))});
    let dyn_client:Arc<dyn AcoustIdClient>=client.clone();
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert!(rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn,"t","r",&providers,Some(&dyn_client),&gate,true,Some(&dir))));
    assert_eq!(client.calls.load(Ordering::SeqCst),1);
    assert_eq!(conn.query_row("SELECT status FROM enrichment_track_state WHERE track_id='t'",[],|r|r.get::<_,String>(0)).unwrap(),"resolved_auto");
    assert_eq!(conn.query_row("SELECT status FROM enrichment_jobs WHERE track_id='t' AND strategy='recording_search' AND provider='musicbrainz'",[],|r|r.get::<_,String>(0)).unwrap(),"superseded");
    drop(conn);
    drop(db);
    let _=std::fs::remove_dir_all(&dir);
}

struct AlwaysDeferredAlbum;
impl MetadataProvider for AlwaysDeferredAlbum {
    fn name(&self)->&'static str {"musicbrainz"}
    fn lookup_album<'a>(&'a self,_local:&'a LocalAlbum,_cancel:&'a Notify)->BoxFuture<'a,Result<Vec<CandidateAlbum>,ProviderError>> {
        Box::pin(async {Err(ProviderError::CircuitOpen(Duration::from_secs(21600)))})
    }
}
#[test]
fn continuous_unresolved_quick_album_hands_off_to_deep_during_outage() {
    let dir=temp_dir("continuous-independent-deep");
    let db=AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn=db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Roja',?1,'Roja','Unknown Artist',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at) VALUES('t','r','m',?1,'Roja',?2,'track.wav',100,1,'Song','Unknown Artist','Roja',5.0,'WAV',1,CURRENT_TIMESTAMP)",params![dir.to_string_lossy(),dir.join("track.wav").to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO enrichment_album_state(release_id,status) VALUES('r','pending')",[]).unwrap();
    let gates=Arc::new(GateRegistry::new());
    let gate=EnrichmentIdleGate::new(gates.clone());
    let providers:Vec<Arc<dyn MetadataProvider>>=vec![Arc::new(AlwaysDeferredAlbum)];
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    gates.set_pass(true,false);
    assert!(!rt.block_on(process_text_enrichment_album(&mut conn,"r",&providers,&gate,None)));
    assert_eq!(conn.query_row("SELECT status FROM enrichment_album_state WHERE release_id='r'",[],|r|r.get::<_,String>(0)).unwrap(),"pending");
    conn.execute("UPDATE enrichment_jobs SET next_attempt_at=0 WHERE strategy='album_lookup'",[]).unwrap();
    let job=super::schedule::claim_deep_album(&mut conn,epoch_secs()).unwrap().unwrap();
    gates.set_pass(false,true);
    gate.set_test_idle_elapsed(super::schedule::EXPENSIVE_IDLE_MS+1000);
    rt.block_on(super::worker::process_text_enrichment_album_inner(&mut conn,"r",&providers,&gate,None,Some(&job)));
    assert_eq!(conn.query_row("SELECT status FROM enrichment_album_state WHERE release_id='r'",[],|r|r.get::<_,String>(0)).unwrap(),"needs_review");
    assert_eq!(conn.query_row("SELECT status FROM enrichment_jobs WHERE strategy='album_lookup'",[],|r|r.get::<_,String>(0)).unwrap(),"pending");
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_jobs WHERE pass='quick' AND status='pending'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_jobs WHERE pass='deep' AND provider='musicbrainz' AND status='pending'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    drop(conn);
    drop(db);
    let _=std::fs::remove_dir_all(&dir);
}

#[test]
fn continuous_upgrade_promotes_existing_blocked_album_without_resetting_provider() {
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO enrichment_album_state(release_id,status,raw_signature,next_retry_at) VALUES('r','pending','sig',999999)",[]).unwrap();
    conn.execute("INSERT INTO enrichment_jobs(release_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES('r','album_metadata','quick','provider_album_lookup','musicbrainz',10,'pending',999999,'sig:0:standard',1,1000)",[]).unwrap();
    assert!(super::schedule::repair_album_handoff_batch(&mut conn,2000).unwrap());
    assert!(super::schedule::claim_deep_album(&mut conn,2000).unwrap().is_some());
    assert_eq!(conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE provider='musicbrainz'",[],|r|r.get::<_,i64>(0)).unwrap(),999999);
    assert!(super::schedule::repair_album_handoff_batch(&mut conn,2001).unwrap());
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_jobs WHERE strategy='album_lookup'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
}

#[test]
fn apple_exact_recording_identity_is_independently_auto_applied() {
    let album=LocalAlbum {
        title:"Roja".into(), artist:"A. R. Rahman".into(),
        tracks:vec![sample_local_track("t",1,"Chinna Chinna Aasai","Unknown Artist",295.0)],
        ..Default::default()
    };
    let track=&album.tracks[0];
    let hit=RecordingCandidate {
        provider:"apple_music".into(), recording_id:"123456789".into(),
        title:"Chinna Chinna Aasai".into(), artist:"Minmini".into(),
        artist_provenance:CreditProvenance::ExplicitTrack, structured_credits:Vec::new(),
        duration_secs:Some(294.0), release_titles:vec!["Roja (Original Motion Picture Soundtrack)".into()],
        score:90,
    };
    let decision=evaluate_recording_candidates_for_track(&album,track,None,&[hit.clone()],true);
    // The general album gate requires a matching album too; use the exact
    // storefront title on the local album when checking this policy.
    let mut exact_album=album.clone();
    exact_album.title="Roja (Original Motion Picture Soundtrack)".into();
    let decide=|candidate:RecordingCandidate|evaluate_recording_candidates_for_track(&exact_album,&exact_album.tracks[0],None,&[candidate],true);
    assert_eq!(decide(hit.clone()).outcome,TrackResolutionOutcome::ResolvedAuto);
    assert_eq!(decide(hit.clone()).confidence,0.94);
    assert_eq!(decide(hit.clone()).provider.as_deref(),Some("apple_music"));
    // Depending on the existing soundtrack-title matcher, the shorthand
    // album may also pass. The new rule never bypasses that general gate.
    assert_ne!(decision.outcome,TrackResolutionOutcome::NeedsReview);
    let mut weak=hit.clone(); weak.duration_secs=Some(298.0);
    assert_eq!(decide(weak).outcome,TrackResolutionOutcome::NeedsReview);
    let mut weak=hit.clone(); weak.artist_provenance=CreditProvenance::ReleaseInferred;
    assert_ne!(decide(weak).outcome,TrackResolutionOutcome::ResolvedAuto);
    let mut weak=hit.clone(); weak.artist="A. R. Rahman".into();
    assert_ne!(decide(weak).outcome,TrackResolutionOutcome::ResolvedAuto);
    let mut weak=hit.clone(); weak.release_titles=vec!["Different Album".into()];
    assert_ne!(decide(weak).outcome,TrackResolutionOutcome::ResolvedAuto);
    let mut weak=hit.clone(); weak.title="Chinna Chinna Aasae".into();
    assert_ne!(decide(weak).outcome,TrackResolutionOutcome::ResolvedAuto);
    let mut conflict=hit.clone(); conflict.artist="Sujatha".into(); conflict.recording_id="123456790".into();
    assert_eq!(evaluate_recording_candidates_for_track(&exact_album,&exact_album.tracks[0],None,&[hit.clone(),conflict],true).outcome,TrackResolutionOutcome::NeedsReview);
    let mut duplicate=exact_album.clone(); duplicate.tracks.push(sample_local_track("other",2,"Chinna Chinna Aasai","Unknown Artist",295.0));
    assert_eq!(evaluate_recording_candidates_for_track(&duplicate,&duplicate.tracks[0],None,&[hit],true).outcome,TrackResolutionOutcome::NeedsReview);
}

struct StrongAppleTrackProvider;
impl MetadataProvider for StrongAppleTrackProvider {
    fn name(&self)->&'static str {"apple_music"}
    fn supports_recording_search(&self)->bool {true}
    fn lookup_album<'a>(&'a self,_:&'a LocalAlbum,_:&'a Notify)->BoxFuture<'a,Result<Vec<CandidateAlbum>,ProviderError>> {
        Box::pin(async {Ok(Vec::new())})
    }
    fn search_recordings_by_evidence<'a>(&'a self,title:&'a str,album:Option<&'a str>,_:Option<&'a str>,duration:f64,_:&'a Notify)->BoxFuture<'a,Result<Vec<RecordingCandidate>,ProviderError>> {
        Box::pin(async move {Ok(vec![RecordingCandidate {
            provider:"apple_music".into(),recording_id:"123456789".into(),title:title.into(),artist:"Minmini".into(),
            artist_provenance:CreditProvenance::ExplicitTrack,structured_credits:Vec::new(),
            duration_secs:Some(duration),release_titles:vec![album.unwrap_or("").into()],score:90,
        }])})
    }
}

#[test]
fn continuous_strong_apple_track_resolves_without_musicbrainz() {
    let dir=temp_dir("continuous-independent-apple");
    let db=AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn=db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Roja',?1,'Roja','A. R. Rahman',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at) VALUES('t','r','m',?1,'Roja',?2,'track.wav',100,1,'Transient Track','Unknown Artist','Roja',295.0,'WAV',1,CURRENT_TIMESTAMP)",params![dir.to_string_lossy(),dir.join("track.wav").to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status) VALUES('t','r','pending')",[]).unwrap();
    let gates=Arc::new(GateRegistry::new());
    let gate=EnrichmentIdleGate::new(gates.clone());
    gates.set_pass(false,true);
    gate.set_test_idle_elapsed(super::schedule::DEEP_IDLE_MS+1000);
    let fallback_calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let providers:Vec<Arc<dyn MetadataProvider>>=vec![Arc::new(StepB2MockProvider{transient_left:AtomicUsize::new(1)}),Arc::new(StrongAppleTrackProvider),
        Arc::new(OrderedFallbackFixture { name: "wikimedia", calls: fallback_calls.clone() }),
        Arc::new(OrderedFallbackFixture { name: "qwen", calls: fallback_calls.clone() })];
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert!(rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn,"t","r",&providers,None,&gate,true,Some(&dir))));
    assert_eq!(conn.query_row("SELECT status FROM enrichment_track_state WHERE track_id='t'",[],|r|r.get::<_,String>(0)).unwrap(),"resolved_auto");
    assert_eq!(conn.query_row("SELECT value_text FROM metadata_overlays WHERE entity_id='t' AND field_name='track_artist'",[],|r|r.get::<_,String>(0)).unwrap(),"Minmini");
    assert_eq!(conn.query_row("SELECT provider FROM metadata_overlays WHERE entity_id='t' AND field_name='track_artist'",[],|r|r.get::<_,String>(0)).unwrap(),"apple_music");
    assert!(fallback_calls.lock().unwrap().is_empty());
    assert_eq!(conn.query_row("SELECT status FROM enrichment_jobs WHERE track_id='t' AND strategy='recording_search' AND provider='musicbrainz'",[],|r|r.get::<_,String>(0)).unwrap(),"superseded");
    drop(conn); drop(db); let _=std::fs::remove_dir_all(&dir);
}

struct StrongAppleAlbumProvider(AtomicUsize);
impl MetadataProvider for StrongAppleAlbumProvider {
    fn name(&self)->&'static str {"apple_music"}
    fn lookup_album<'a>(&'a self,_:&'a LocalAlbum,_:&'a Notify)->BoxFuture<'a,Result<Vec<CandidateAlbum>,ProviderError>> {
        self.0.fetch_add(1,Ordering::SeqCst);
        Box::pin(async {Ok(vec![CandidateAlbum {
            provider:"apple_music".into(),external_release_id:"123".into(),album:"Roja".into(),
            artist:"A. R. Rahman".into(),is_va:false,year:Some(1992),original_year:Some(1992),
            mediums:1,composer:None,genre:Some("Soundtrack".into()),artwork_url:None,
            tracks:vec![sample_cand_track(1,"Chinna Chinna Aasai","Minmini",300.0),sample_cand_track(2,"Pudhu Vellai Mazhai","Sujatha",300.0),sample_cand_track(3,"Kaadhal Rojave","S. P. Balasubrahmanyam",300.0)],
        }])})
    }
}
struct DeferredThenAvailableMb(AtomicUsize);
impl MetadataProvider for DeferredThenAvailableMb {
    fn name(&self)->&'static str {"musicbrainz"}
    fn lookup_album<'a>(&'a self,_:&'a LocalAlbum,_:&'a Notify)->BoxFuture<'a,Result<Vec<CandidateAlbum>,ProviderError>> {
        Box::pin(async move {if self.0.fetch_add(1,Ordering::SeqCst)==0 {Err(ProviderError::RetryLater(Duration::from_secs(21600)))} else {Ok(Vec::new())}})
    }
}

#[test]
fn continuous_apple_album_auto_applied_retires_sibling_retry() {
    let dir=temp_dir("continuous-apple-album-auto");
    let db=AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn=db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Roja',?1,'Roja','Unknown Artist',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    for (id,title,num) in [("t1","Chinna Chinna Aasai",1),("t2","Pudhu Vellai Mazhai",2),("t3","Kaadhal Rojave",3)] {
        conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at) VALUES(?1,'r','m',?2,'Roja',?3,?1,100,1,?4,'Unknown Artist','Roja',?5,1,300.0,'WAV',1,CURRENT_TIMESTAMP)",params![id,dir.to_string_lossy(),dir.join(id).to_string_lossy(),title,num]).unwrap();
    }
    seed_pending_albums_and_artwork(&conn).unwrap();
    let gates=Arc::new(GateRegistry::new());
    let gate=EnrichmentIdleGate::new(gates.clone());
    gates.set_pass(true,false);
    let apple=Arc::new(StrongAppleAlbumProvider(AtomicUsize::new(0)));
    let mb=Arc::new(DeferredThenAvailableMb(AtomicUsize::new(0)));
    let providers:Vec<Arc<dyn MetadataProvider>>=vec![apple.clone(),mb.clone()];
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert!(rt.block_on(process_text_enrichment_album(&mut conn,"r",&providers,&gate,None)));
    let (status,due):(String,i64)=conn.query_row("SELECT status,next_retry_at FROM enrichment_album_state WHERE release_id='r'",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(status,"auto_applied");
    assert_eq!(due,0);
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_jobs WHERE provider='musicbrainz' AND status='pending'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(apple.0.load(Ordering::SeqCst),1);
    assert_eq!(mb.0.load(Ordering::SeqCst),1);
    assert_eq!(conn.query_row("SELECT status FROM enrichment_album_state WHERE release_id='r'",[],|r|r.get::<_,String>(0)).unwrap(),"auto_applied");
    assert_eq!(super::worker::next_pending_album(&conn,false),None);
    drop(conn); drop(db); let _=std::fs::remove_dir_all(&dir);
}

struct ReviewAppleTrackProvider;

struct WikimediaFixtureProvider(AtomicUsize);

struct OrderedFallbackFixture {
    name: &'static str,
    calls: Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl MetadataProvider for OrderedFallbackFixture {
    fn name(&self) -> &'static str { self.name }
    fn supports_recording_search(&self) -> bool { matches!(self.name, "apple_music" | "musicbrainz") }
    fn supports_soundtrack_credits(&self) -> bool { self.name == "wikimedia" }
    fn supports_model_credit_review(&self) -> bool { self.name == "qwen" }
    fn lookup_album<'a>(&'a self, _: &'a LocalAlbum, _: &'a Notify) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> { Box::pin(async { Ok(Vec::new()) }) }
    fn search_recordings_by_evidence<'a>(&'a self, _: &'a str, _: Option<&'a str>, _: Option<&'a str>, _: f64, _: &'a Notify) -> BoxFuture<'a, Result<Vec<RecordingCandidate>, ProviderError>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(self.name);
            Err(ProviderError::CircuitOpen(Duration::from_secs(21600)))
        })
    }
    fn lookup_soundtrack_credits<'a>(&'a self, _: &'a LocalAlbum, _: &'a Notify) -> BoxFuture<'a, Result<Vec<super::wikimedia::SoundtrackCredit>, ProviderError>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(self.name);
            Ok(vec![super::wikimedia::SoundtrackCredit { film_page: None, lyricist:None, discovery:None, film_evidence:false, seconds:None, track_id: String::new(), title: "Kadhal Rojave".into(),
                artist: "S. P. Balasubrahmanyam & Sujatha".into(), source_url: "https://en.wikipedia.org/w/index.php?oldid=123".into(),
                release_year: None, composer: None }])
        })
    }
    fn review_track_credits<'a>(&'a self, _: &'a LocalAlbum, track: &'a LocalTrack, evidence: &'a [super::wikimedia::SoundtrackCredit], _: &'a Notify) -> BoxFuture<'a, Result<Vec<super::wikimedia::SoundtrackCredit>, ProviderError>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(self.name);
            let mut credit = evidence[0].clone();
            credit.track_id = track.track_id.clone();
            Ok(vec![credit])
        })
    }
}

impl MetadataProvider for WikimediaFixtureProvider {
    fn name(&self) -> &'static str { "wikimedia" }
    fn supports_album_lookup(&self) -> bool { false }
    fn supports_soundtrack_credits(&self) -> bool { true }
    fn lookup_album<'a>(&'a self, _: &'a LocalAlbum, _: &'a Notify) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn lookup_soundtrack_credits<'a>(&'a self, _: &'a LocalAlbum, _: &'a Notify) -> BoxFuture<'a, Result<Vec<super::wikimedia::SoundtrackCredit>, ProviderError>> {
        Box::pin(async move {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(ProviderError::RetryLater(Duration::from_secs(60)));
            }
            Ok(vec![super::wikimedia::SoundtrackCredit { film_page: None, lyricist:None, discovery:None, film_evidence:false, seconds:None,
                track_id: "t".into(), title: "Chinna Chinna Aasai".into(), artist: "Minmini".into(),
                source_url: "https://en.wikipedia.org/w/index.php?oldid=123".into(),
                release_year: Some(1992), composer: Some("A. R. Rahman".into()),
            }])
        })
    }
}

#[test]
fn wikimedia_scheduler_immediate_idle_review_and_source_projection() {
    let dir = temp_dir("wikimedia-scheduler");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)", params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Roja',?1,'Roja','Unknown Artist',CURRENT_TIMESTAMP)", params![dir.to_string_lossy()]).unwrap();
    for (id, title) in [("t", "Chinna Chinna Aasai"), ("u", "Kadhal Rojave")] {
        let file = format!("{id}.dsf");
        conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at) VALUES(?1,'r','m',?2,'Roja',?3,?4,100,1,?5,'Unknown Artist','Roja',295.0,'DSF',1,CURRENT_TIMESTAMP)", params![id,dir.to_string_lossy(),dir.join(&file).to_string_lossy(),file,title]).unwrap();
    }
    conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status) VALUES('t','r','pending')", []).unwrap();
    // An existing MusicBrainz retry must not postpone admission of Wikimedia.
    let now = epoch_secs();
    conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status) VALUES('u','r','no_match')", []).unwrap();
    conn.execute("UPDATE enrichment_track_state SET next_retry_at=?1 WHERE track_id='t'", [now+21600]).unwrap();
    conn.execute("INSERT INTO enrichment_jobs(release_id,track_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES('r','t','track_artist','deep','recording_search','musicbrainz',10,'pending',?1,'previous',1,?2)", params![now+21600,now]).unwrap();
    assert!(super::schedule::wake_wikimedia_track_batch(&mut conn, now, || true).unwrap());
    assert_eq!(conn.query_row("SELECT next_retry_at FROM enrichment_track_state WHERE track_id='t'", [], |r| r.get::<_, i64>(0)).unwrap(), now);
    assert_eq!(conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE provider='musicbrainz'", [], |r| r.get::<_, i64>(0)).unwrap(), now+21600);
    assert_eq!(conn.query_row("SELECT status FROM enrichment_track_state WHERE track_id='u'", [], |r| r.get::<_, String>(0)).unwrap(), "pending");
    let gates = Arc::new(GateRegistry::new());
    let gate = EnrichmentIdleGate::new(gates.clone());
    let provider = Arc::new(WikimediaFixtureProvider(AtomicUsize::new(0)));
    let providers: Vec<Arc<dyn MetadataProvider>> = vec![provider.clone()];
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    gates.set_pass(false, true);
    gate.set_transport_active(true);
    assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn, "t", "r", &providers, None, &gate, true, None)));
    assert_eq!(provider.0.load(Ordering::SeqCst), 0);
    gate.set_transport_active(false);
    gate.set_cooldown_ms(0);
    gate.set_test_idle_elapsed(super::worker::COOLDOWN_MS + 1000);
    assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn, "t", "r", &providers, None, &gate, true, None)));
    assert_eq!(provider.0.load(Ordering::SeqCst), 1);
    assert_eq!(conn.query_row("SELECT status FROM enrichment_jobs WHERE strategy='soundtrack_credits'", [], |r| r.get::<_, String>(0)).unwrap(), "pending");
    assert!(conn.query_row("SELECT next_retry_at FROM enrichment_track_state WHERE track_id='t'", [], |r| r.get::<_, i64>(0)).unwrap() > epoch_secs());
    conn.execute("UPDATE enrichment_jobs SET next_attempt_at=1 WHERE strategy='soundtrack_credits'", []).unwrap();
    conn.execute("UPDATE enrichment_track_state SET next_retry_at=1 WHERE track_id='t'", []).unwrap();
    assert!(rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn, "t", "r", &providers, None, &gate, true, None)));
    assert_eq!(provider.0.load(Ordering::SeqCst), 2);
    let (status, proposal): (String, String) = conn.query_row("SELECT status,proposal_json FROM enrichment_track_state WHERE track_id='t'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(status, "resolved_auto");
    assert!(proposal.contains("Minmini"));
    assert!(proposal.contains("oldid=123"));
    let detail = get_enrichment_album_detail(&conn, "r").unwrap().unwrap();
    assert_eq!(detail.tracks.iter().find(|t| t.track_id == "t").unwrap().wikimedia_credit.as_ref().unwrap().artist, "Minmini");
    let (overlay_artist, overlay_provider): (String, String) = conn.query_row("SELECT value_text, provider FROM metadata_overlays WHERE entity_id='t' AND field_name='track_artist'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(overlay_artist, "Minmini");
    assert_eq!(overlay_provider, "wikimedia");
    assert_eq!(conn.query_row("SELECT value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id='r' AND field_name='year'", [], |r| r.get::<_, String>(0)).unwrap(), "1992");
    assert_eq!(conn.query_row("SELECT value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id='r' AND field_name='composer'", [], |r| r.get::<_, String>(0)).unwrap(), "A. R. Rahman");
    assert_eq!(conn.query_row("SELECT value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id='r' AND field_name='album_artist'", [], |r| r.get::<_, String>(0)).unwrap(), "A. R. Rahman");
    assert_eq!(conn.query_row("SELECT status FROM enrichment_jobs WHERE strategy='soundtrack_credits'", [], |r| r.get::<_, String>(0)).unwrap(), "consumed");
    // Ordinary provider outages and a native Wikimedia abstention escalate to
    // Qwen during the same idle visit, before the fingerprint window, and
    // auto-apply a high-confidence match for a missing track artist.
    conn.execute("UPDATE enrichment_track_state SET next_retry_at=0 WHERE track_id='u'", []).unwrap();
    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let cascade: Vec<Arc<dyn MetadataProvider>> = ["apple_music", "musicbrainz", "wikimedia", "qwen"].into_iter()
        .map(|name| Arc::new(OrderedFallbackFixture { name, calls: calls.clone() }) as Arc<dyn MetadataProvider>).collect();
    gate.set_test_idle_elapsed(super::worker::COOLDOWN_MS + 1000);
    assert!(rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn, "u", "r", &cascade, None, &gate, true, None)));
    assert_eq!(*calls.lock().unwrap(), vec!["apple_music", "musicbrainz", "wikimedia", "qwen"]);
    let detail = get_enrichment_album_detail(&conn, "r").unwrap().unwrap();
    assert_eq!(detail.tracks.iter().find(|t| t.track_id == "u").unwrap().qwen_credit.as_ref().unwrap().artist, "S. P. Balasubrahmanyam & Sujatha");
    let (qwen_artist, qwen_provider): (String, String) = conn.query_row("SELECT value_text, provider FROM metadata_overlays WHERE entity_id='u' AND field_name='track_artist'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(qwen_artist, "S. P. Balasubrahmanyam & Sujatha");
    assert_eq!(qwen_provider, "qwen");
    drop(conn); drop(db); let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wikimedia_and_qwen_stay_review_only_when_artist_known_or_title_loose() {
    struct LooseQwenFixture(&'static str);
    impl MetadataProvider for LooseQwenFixture {
        fn name(&self) -> &'static str { self.0 }
        fn supports_album_lookup(&self) -> bool { false }
        fn supports_soundtrack_credits(&self) -> bool { self.0 == "wikimedia" }
        fn supports_model_credit_review(&self) -> bool { self.0 == "qwen" }
        fn lookup_album<'a>(&'a self, _: &'a LocalAlbum, _: &'a Notify) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> { Box::pin(async { Ok(Vec::new()) }) }
        fn lookup_soundtrack_credits<'a>(&'a self, _: &'a LocalAlbum, _: &'a Notify) -> BoxFuture<'a, Result<Vec<super::wikimedia::SoundtrackCredit>, ProviderError>> {
            Box::pin(async move {
                Ok(vec![
                    super::wikimedia::SoundtrackCredit { film_page: None, lyricist:None, discovery:None, film_evidence:false, seconds:None,
                        track_id: "known".into(), title: "Chinna Chinna Aasai".into(), artist: "Minmini".into(),
                        source_url: "https://en.wikipedia.org/w/index.php?oldid=123".into(),
                        release_year: None, composer: None,
                    },
                    super::wikimedia::SoundtrackCredit { film_page: None, lyricist:None, discovery:None, film_evidence:false, seconds:None,
                        track_id: String::new(), title: "Kadhal Rojave Reprise".into(), artist: "S. P. Balasubrahmanyam".into(),
                        source_url: "https://en.wikipedia.org/w/index.php?oldid=123".into(),
                        release_year: None, composer: None,
                    },
                ])
            })
        }
        fn review_track_credits<'a>(&'a self, _: &'a LocalAlbum, track: &'a LocalTrack, evidence: &'a [super::wikimedia::SoundtrackCredit], _: &'a Notify) -> BoxFuture<'a, Result<Vec<super::wikimedia::SoundtrackCredit>, ProviderError>> {
            Box::pin(async move {
                let mut credit = evidence.iter().find(|c| c.track_id.is_empty()).unwrap().clone();
                credit.track_id = track.track_id.clone();
                Ok(vec![credit])
            })
        }
    }

    let dist = super::matcher::flexible_text_dist("Kadhal Rojave", "Kadhal Rojave Reprise");
    assert!(dist > 0.25 && dist <= 0.38, "expected loose title dist in (0.25, 0.38], got {dist}");

    let dir = temp_dir("wikimedia-qwen-review-guards");
    let db = AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)", params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Roja',?1,'Roja','Unknown Artist',CURRENT_TIMESTAMP)", params![dir.to_string_lossy()]).unwrap();
    for (id, title, artist) in [
        ("known", "Chinna Chinna Aasai", "Existing Singer"),
        ("loose", "Kadhal Rojave", "Unknown Artist"),
    ] {
        let file = format!("{id}.dsf");
        conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at) VALUES(?1,'r','m',?2,'Roja',?3,?4,100,1,?5,?6,'Roja',295.0,'DSF',1,CURRENT_TIMESTAMP)", params![id,dir.to_string_lossy(),dir.join(&file).to_string_lossy(),file,title,artist]).unwrap();
        conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status) VALUES(?1,'r','pending')", [id]).unwrap();
    }
    let gates = Arc::new(GateRegistry::new());
    let gate = EnrichmentIdleGate::new(gates.clone());
    gates.set_pass(false, true);
    gate.set_cooldown_ms(0);
    gate.set_test_idle_elapsed(super::worker::COOLDOWN_MS + 1000);
    let providers: Vec<Arc<dyn MetadataProvider>> = vec![
        Arc::new(LooseQwenFixture("wikimedia")),
        Arc::new(LooseQwenFixture("qwen")),
    ];
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    // Existing non-placeholder artist exits early without writing any overlay.
    assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn, "known", "r", &providers, None, &gate, true, None)));
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM metadata_overlays WHERE entity_id='known'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    // Loose Qwen title match remains review-only with no overlay written.
    assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn, "loose", "r", &providers, None, &gate, true, None)));
    assert_eq!(conn.query_row("SELECT status FROM enrichment_track_state WHERE track_id='loose'", [], |r| r.get::<_, String>(0)).unwrap(), "needs_review");
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM metadata_overlays WHERE entity_id='loose'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    drop(conn); drop(db); let _ = std::fs::remove_dir_all(&dir);
}

/// Explicit live evaluation on a disposable metadata-only copy of the frozen
/// holdout. Uses the native provider and track worker with an accelerated idle
/// clock; no audio file or running engine database is opened. All provider
/// pacing and persisted retry limits remain in force.
#[test]
#[ignore = "requires the private holdout corpus, network access, and an explicit output path"]
fn wikimedia_live_holdout_replay() {
    let input = std::env::var("CADENCE_WIKIMEDIA_HOLDOUT").expect("holdout path");
    let output = PathBuf::from(std::env::var("CADENCE_WIKIMEDIA_HOLDOUT_OUT").expect("output path"));
    let corpus: serde_json::Value = serde_json::from_slice(&std::fs::read(input).unwrap()).unwrap();
    let cases = corpus["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 44);
    let dir = temp_dir("wikimedia-live-holdout");
    let db_path = dir.join("cadence.db");
    let db = AppDb::new(db_path.clone()).unwrap();
    let mut conn = db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)", params![dir.to_string_lossy()]).unwrap();
    let string = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    let mut families = std::collections::BTreeMap::<String, Vec<&serde_json::Value>>::new();
    for case in cases { families.entry(string(&case["family"])).or_default().push(case); }
    for (family, group) in &families {
        let album = &group[0]["local"];
        conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES(?1,?2,?3,?1,?4,CURRENT_TIMESTAMP)", params![family,string(&album["album"]),dir.join(family).to_string_lossy(),string(&album["release_artist"])]).unwrap();
        for (idx, track) in album["album_tracks"].as_array().unwrap().iter().enumerate() {
            let target = group.iter().find(|c| c["local"]["title"] == track["title"] && c["local"]["duration"] == track["duration"]);
            let id = target.map(|c| string(&c["id"])).unwrap_or_else(|| format!("{family}-other-{idx}"));
            let artist = if target.is_some() { "Unknown Artist".into() } else { string(&track["artist"]) };
            let file = format!("{id}.dsf");
            conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at) VALUES(?1,?2,'m',?3,?2,?4,?5,100,1,?6,?7,?8,?9,'DSF',1,CURRENT_TIMESTAMP)", params![id,family,dir.join(family).to_string_lossy(),dir.join(&file).to_string_lossy(),file,string(&track["title"]),artist,string(&album["album"]),track["duration"].as_f64().unwrap()]).unwrap();
            if target.is_some() {
                conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status) VALUES(?1,?2,'pending')", params![id,family]).unwrap();
            }
        }
    }
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_track_state", [], |r| r.get::<_, i64>(0)).unwrap(), 44);
    let gates = Arc::new(GateRegistry::new());
    let gate = Arc::new(EnrichmentIdleGate::new(gates.clone()));
    gates.attach_journal(rusqlite::Connection::open(&db_path).unwrap(), &gate).unwrap();
    gates.set_pass(false, true);
    let providers: Vec<Arc<dyn MetadataProvider>> = vec![Arc::new(super::wikimedia::WikimediaProvider::new(gates.clone()))];
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut rows = Vec::new();
    for (family, group) in families {
        for case in group {
            let id = string(&case["id"]);
            gate.set_test_idle_elapsed(super::worker::COOLDOWN_MS + 1000);
            let started = Instant::now();
            assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn, &id, &family, &providers, None, &gate, true, None)));
            let (state, proposal, error): (String, Option<String>, Option<String>) = conn.query_row("SELECT status,proposal_json,last_error FROM enrichment_track_state WHERE track_id=?1", [&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
            let proposal: serde_json::Value = proposal.and_then(|p| serde_json::from_str(&p).ok()).unwrap_or(serde_json::Value::Null);
            rows.push(json!({"id":id,"family":family,"title":case["local"]["title"],"state":state,"credit":proposal["wikimediaCredit"],"error":error,"seconds":started.elapsed().as_secs_f64()}));
            eprintln!("{}: {} ({:.1}s)", id, state, started.elapsed().as_secs_f64());
            // Checkpoint the evaluation after each track so a provider outage or
            // interruption cannot erase the completed observations.
            std::fs::write(&output, serde_json::to_vec_pretty(&json!({"rows":rows})).unwrap()).unwrap();
        }
    }
    assert_eq!(rows.len(), 44);
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM metadata_overlays WHERE provider <> 'wikimedia' OR entity_id NOT IN (SELECT id FROM tracks WHERE artist_credit = 'Unknown Artist')", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    drop(conn); drop(db); drop(rt); drop(gate); drop(gates); let _ = std::fs::remove_dir_all(&dir);
}

impl MetadataProvider for ReviewAppleTrackProvider {
    fn name(&self)->&'static str {"apple_music"}
    fn supports_recording_search(&self)->bool {true}
    fn lookup_album<'a>(&'a self,_:&'a LocalAlbum,_:&'a Notify)->BoxFuture<'a,Result<Vec<CandidateAlbum>,ProviderError>> {Box::pin(async {Ok(Vec::new())})}
    fn search_recordings_by_evidence<'a>(&'a self,title:&'a str,album:Option<&'a str>,_:Option<&'a str>,duration:f64,_:&'a Notify)->BoxFuture<'a,Result<Vec<RecordingCandidate>,ProviderError>> {
        Box::pin(async move {Ok(vec![RecordingCandidate{provider:"apple_music".into(),recording_id:"123456789".into(),title:title.into(),artist:"Minmini".into(),artist_provenance:CreditProvenance::ExplicitTrack,structured_credits:Vec::new(),duration_secs:Some(duration+3.0),release_titles:vec![album.unwrap_or("").into()],score:90}])})
    }
}
struct RetryThenCorroborateTrack(AtomicUsize);
impl MetadataProvider for RetryThenCorroborateTrack {
    fn name(&self)->&'static str {"musicbrainz"}
    fn supports_recording_search(&self)->bool {true}
    fn lookup_album<'a>(&'a self,_:&'a LocalAlbum,_:&'a Notify)->BoxFuture<'a,Result<Vec<CandidateAlbum>,ProviderError>> {Box::pin(async {Ok(Vec::new())})}
    fn search_recordings_by_evidence<'a>(&'a self,title:&'a str,album:Option<&'a str>,_:Option<&'a str>,duration:f64,_:&'a Notify)->BoxFuture<'a,Result<Vec<RecordingCandidate>,ProviderError>> {
        Box::pin(async move {if self.0.fetch_add(1,Ordering::SeqCst)==0 {Err(ProviderError::RetryLater(Duration::from_secs(21600)))} else {Ok(vec![RecordingCandidate{provider:"musicbrainz".into(),recording_id:"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".into(),title:title.into(),artist:"Minmini".into(),artist_provenance:CreditProvenance::ExplicitRecording,structured_credits:Vec::new(),duration_secs:Some(duration),release_titles:vec![album.unwrap_or("").into()],score:100}])}})
    }
}

#[test]
fn continuous_review_track_visible_before_and_after_expensive_idle_and_promoted_on_retry() {
    let dir=temp_dir("continuous-visible-review-track");
    let db=AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn=db.conn.lock();
    ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Roja',?1,'Roja','A. R. Rahman',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,duration_secs,format,is_online,created_at) VALUES('t','r','m',?1,'Roja',?2,'track.wav',100,1,'Chinna Chinna Aasai','Unknown Artist','Roja',295.0,'WAV',1,CURRENT_TIMESTAMP)",params![dir.to_string_lossy(),dir.join("track.wav").to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status) VALUES('t','r','pending')",[]).unwrap();
    let gates=Arc::new(GateRegistry::new()); let gate=EnrichmentIdleGate::new(gates.clone());
    gates.set_pass(false,true); gate.set_test_idle_elapsed(super::schedule::DEEP_IDLE_MS+1000);
    let mb=Arc::new(RetryThenCorroborateTrack(AtomicUsize::new(0)));
    let providers:Vec<Arc<dyn MetadataProvider>>=vec![Arc::new(ReviewAppleTrackProvider),mb.clone()];
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn,"t","r",&providers,None,&gate,true,Some(&dir))));
    let read=|c:&rusqlite::Connection|c.query_row("SELECT status,proposal_json,next_retry_at FROM enrichment_track_state WHERE track_id='t'",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).unwrap();
    let (status,proposal,due)=read(&conn);
    assert_eq!(status,"needs_review"); assert!(proposal.contains("Minmini")); assert!(due>epoch_secs());
    assert_eq!(super::worker::next_pending_track(&conn),None);
    gate.set_test_idle_elapsed(super::schedule::EXPENSIVE_IDLE_MS+1000);
    assert!(!rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn,"t","r",&providers,None,&gate,true,Some(&dir))));
    assert_eq!(read(&conn).0,"needs_review"); assert_eq!(read(&conn).1,proposal);
    assert_eq!(mb.0.load(Ordering::SeqCst),1);
    // Force due only inside the disposable fixture; provider job and parent both remain live.
    conn.execute("UPDATE enrichment_jobs SET next_attempt_at=1 WHERE provider='musicbrainz' AND status='pending'",[]).unwrap();
    conn.execute("UPDATE enrichment_track_state SET next_retry_at=1 WHERE track_id='t'",[]).unwrap();
    assert_eq!(super::worker::next_pending_track(&conn),Some(("t".into(),"r".into())));
    assert!(rt.block_on(process_track_artist_resolution_with_acoustid(&mut conn,"t","r",&providers,None,&gate,true,Some(&dir))));
    assert_eq!(conn.query_row("SELECT status FROM enrichment_track_state WHERE track_id='t'",[],|r|r.get::<_,String>(0)).unwrap(),"resolved_auto");
    assert_eq!(mb.0.load(Ordering::SeqCst),2);
    drop(conn); drop(db); let _=std::fs::remove_dir_all(&dir);
}

#[test]
fn continuous_review_album_visible_during_quick_and_deep_handoff_preserves_retry() {
    let dir=temp_dir("continuous-visible-review-album");
    let db=AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn=db.conn.lock(); ensure_schema(&conn).unwrap();
    conn.execute("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Local',?1,'local','native',CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    conn.execute("INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,release_year,created_at) VALUES('r','Roja',?1,'Roja','A. R. Rahman',1992,CURRENT_TIMESTAMP)",params![dir.to_string_lossy()]).unwrap();
    for (id,title,artist,num) in [("t1","Chinna Chinna Aasai","Minmini",1),("t2","Pudhu Vellai Mazhai","Sujatha",2)] {
        conn.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,is_online,created_at) VALUES(?1,'r','m',?2,'Roja',?3,?1,100,1,?4,?5,'Roja',?6,1,300.0,'WAV',1,CURRENT_TIMESTAMP)",params![id,dir.to_string_lossy(),dir.join(id).to_string_lossy(),title,artist,num]).unwrap();
    }
    seed_pending_albums_and_artwork(&conn).unwrap();
    let gates=Arc::new(GateRegistry::new()); let gate=EnrichmentIdleGate::new(gates.clone());
    gates.set_pass(true,false);
    let apple=Arc::new(StrongAppleAlbumProvider(AtomicUsize::new(0)));
    let mb=Arc::new(DeferredThenAvailableMb(AtomicUsize::new(0)));
    let wiki=Arc::new(WikimediaFixtureProvider(AtomicUsize::new(0)));
    let providers:Vec<Arc<dyn MetadataProvider>>=vec![apple.clone(),mb.clone(),wiki.clone()];
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(process_text_enrichment_album(&mut conn,"r",&providers,&gate,None));
    let (status,proposal,vetoes):(String,String,String)=conn.query_row("SELECT status,proposal_json,vetoes_json FROM enrichment_album_state WHERE release_id='r'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(status,"needs_review"); assert!(proposal.contains("apple_music")); assert!(!vetoes.is_empty());
    assert_eq!(wiki.0.load(Ordering::SeqCst),1,"Active should try Wikipedia");
    let mb_due:i64=conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE provider='musicbrainz' AND pass='quick'",[],|r|r.get(0)).unwrap();
    assert!(mb_due>epoch_secs());
    conn.execute("UPDATE enrichment_jobs SET next_attempt_at=1 WHERE strategy='album_lookup'",[]).unwrap();
    let job=super::schedule::claim_deep_album(&mut conn,epoch_secs()).unwrap().unwrap();
    gates.set_pass(false,true); gate.set_test_idle_elapsed(super::schedule::DEEP_IDLE_MS+1000);
    rt.block_on(super::worker::process_text_enrichment_album_inner(&mut conn,"r",&providers,&gate,None,Some(&job)));
    assert_eq!(conn.query_row("SELECT status FROM enrichment_album_state WHERE release_id='r'",[],|r|r.get::<_,String>(0)).unwrap(),"needs_review");
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_jobs WHERE pass='quick' AND status IN ('pending','completed','leased')",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_job_evidence e JOIN enrichment_jobs j ON j.job_id=e.job_id WHERE j.pass='quick'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE provider='musicbrainz' AND pass='deep'",[],|r|r.get::<_,i64>(0)).unwrap(),mb_due);
    assert_eq!(mb.0.load(Ordering::SeqCst),1);
    assert_eq!(wiki.0.load(Ordering::SeqCst),1);
    let parent_due:i64=conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE strategy='album_lookup'",[],|r|r.get(0)).unwrap();
    assert!(parent_due<mb_due);
    assert_eq!(conn.query_row("SELECT status FROM enrichment_jobs WHERE strategy='album_lookup'",[],|r|r.get::<_,String>(0)).unwrap(),"pending");
    // Wikipedia recovers while MusicBrainz remains closed to new requests.
    conn.execute("UPDATE enrichment_jobs SET next_attempt_at=1 WHERE strategy IN ('album_lookup','film_soundtrack')",[]).unwrap();
    let next=super::schedule::claim_deep_album(&mut conn,epoch_secs()).unwrap().unwrap();
    rt.block_on(super::worker::process_text_enrichment_album_inner(&mut conn,"r",&providers,&gate,None,Some(&next)));
    assert_eq!(mb.0.load(Ordering::SeqCst),1);
    assert_eq!(wiki.0.load(Ordering::SeqCst),2);
    assert_eq!(apple.0.load(Ordering::SeqCst),1,"Deep must reuse Active candidates across retries");
    assert_eq!(conn.query_row("SELECT status FROM enrichment_jobs WHERE strategy='album_lookup'",[],|r|r.get::<_,String>(0)).unwrap(),"completed");
    assert_eq!(conn.query_row("SELECT count(*) FROM enrichment_cycles WHERE release_id='r'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    drop(conn); drop(db); let _=std::fs::remove_dir_all(&dir);
}
#[test]
fn continuous_orphan_reaper_preserves_reconsidered_and_pending_jobs() {
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    let now=epoch_secs();
    for (id,status,retry,signature) in [
        ("terminal","needs_review",0,"sig"),
        ("active","pending",now+800,"sig"),
        ("reopened","no_match",0,"sig"),
        ("locked","user_locked",0,"sig"),
        ("changed","pending",now+800,"new"),
    ] {
        conn.execute("INSERT INTO enrichment_album_state(release_id,status,next_retry_at,raw_signature) VALUES(?1,?2,?3,?4)",params![id,status,retry,signature]).unwrap();
        conn.execute("INSERT INTO enrichment_jobs(release_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES(?1,'album_metadata','quick','provider_album_lookup','musicbrainz',1,'completed',?2,'sig:v1',1,?3)",params![id,now+800,now]).unwrap();
        let jid=conn.last_insert_rowid();
        conn.execute("INSERT INTO enrichment_job_evidence(job_id,candidates_json) VALUES(?1,'[]')",[jid]).unwrap();
    }
    conn.execute("INSERT INTO enrichment_jobs(release_id,field,pass,strategy,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES('reopened','album_metadata','deep','album_lookup',1,'pending',?1,'sig',1,?2)",params![now+800,now]).unwrap();
    assert_eq!(super::schedule::reap_orphan_provider_jobs(&mut conn,now).unwrap(),3);
    let jobs:Vec<String>=conn.prepare("SELECT release_id FROM enrichment_jobs WHERE provider='musicbrainz' AND status='completed' ORDER BY release_id").unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(jobs,vec!["active","reopened"]);
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_job_evidence",[],|r|r.get::<_,i64>(0)).unwrap(),2);
}
#[test]
fn continuous_provider_recovery_wakes_one_legacy_job_and_parent_after_gate_deadline() {
    use super::schedule::{wake_provider_recovery,claim_deep_album,claim_provider_album,claim_provider_search,finish_provider_album,ProviderAlbumAdmission::*};
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    conn.execute_batch("CREATE TABLE tracks(id TEXT PRIMARY KEY,release_id TEXT,is_online INTEGER);").unwrap();
    let now=10000i64;
    let later=now+21600;
    conn.execute("INSERT INTO enrichment_provider_state VALUES('musicbrainz',?1,5,0,150,348,29)",[now]).unwrap();
    for (id,status,online,signature) in [("album","needs_review",1,"sig"),("track","needs_review",1,"sig"),("terminal","needs_review",1,"sig"),("locked","user_locked",1,"sig"),("offline","pending",0,"sig"),("stale","pending",1,"new"),("transient","pending",1,"sig")] {
        conn.execute("INSERT INTO tracks VALUES(?1,?1,?2)",params![id,online]).unwrap();
        let due=if id=="terminal"{0}else{later};
        conn.execute("INSERT INTO enrichment_album_state(release_id,status,raw_signature,next_retry_at) VALUES(?1,?2,?3,?4)",params![id,status,signature,due]).unwrap();
    }
    conn.execute("INSERT INTO enrichment_track_state(track_id,release_id,status,next_retry_at) VALUES('track','track','needs_review',?1)",[later]).unwrap();
    conn.execute("INSERT INTO enrichment_jobs(release_id,field,pass,strategy,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES('album','album_metadata','deep','album_lookup',20,'pending',?1,'sig',1,?2)",params![later,now-10]).unwrap();
    let Ready(album)=claim_provider_album(&mut conn,"album","musicbrainz","deep","sig:0:standard",now-10).unwrap() else {panic!()};
    let Ready(track)=claim_provider_search::<RecordingCandidate>(&mut conn,"track","track","track_artist","recording_search","musicbrainz","deep","sig:0:standard:",now-10).unwrap() else {panic!()};
    // Simulate jobs persisted by the older release with excessively long deadlines.
    for (id,due) in [(album.id,later),(track.id,later+1)] {
        conn.execute("UPDATE enrichment_jobs SET status='pending',lease_expiry=0,next_attempt_at=?2,last_error='rate_limited',deferrals=20 WHERE job_id=?1",params![id,due]).unwrap();
    }
    for id in ["terminal","locked","offline","stale","transient"] {
        let Ready(j)=claim_provider_album(&mut conn,id,"musicbrainz","quick","sig:0:standard",now-10).unwrap() else {panic!()};
        conn.execute("UPDATE enrichment_jobs SET status='pending',lease_expiry=0,next_attempt_at=?2,last_error=?3 WHERE job_id=?1",params![j.id,later-1,if id=="transient"{"transient"}else{"circuit_open"}]).unwrap();
    }
    assert!(!wake_provider_recovery(&mut conn,"musicbrainz",now-1,true,||true).unwrap());
    assert!(!wake_provider_recovery(&mut conn,"musicbrainz",now,true,||false).unwrap());
    conn.execute("INSERT INTO enrichment_provider_dispatch_fence VALUES('musicbrainz',?1,150)",[now+60]).unwrap();
    assert!(!wake_provider_recovery(&mut conn,"musicbrainz",now,true,||true).unwrap());
    conn.execute("DELETE FROM enrichment_provider_dispatch_fence",[]).unwrap();
    assert!(wake_provider_recovery(&mut conn,"musicbrainz",now,true,||true).unwrap());
    // Only one job and its parent are accelerated; repeated wake before claim is a no-op.
    assert!(!wake_provider_recovery(&mut conn,"musicbrainz",now,true,||true).unwrap());
    assert_eq!(conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE job_id=?1",[track.id],|r|r.get::<_,i64>(0)).unwrap(),later+1);
    let parent=claim_deep_album(&mut conn,now).unwrap().unwrap();
    assert_eq!(parent.release_id,"album");
    let Ready(probe)=claim_provider_album(&mut conn,"album","musicbrainz","deep","sig:0:standard",now).unwrap() else {panic!()};
    // A failed probe extends the provider deadline; the remaining track cannot wake early.
    conn.execute("UPDATE enrichment_provider_state SET deadline=?1 WHERE provider='musicbrainz'",[now+300]).unwrap();
    assert!(finish_provider_album(&mut conn,probe,now,&Err::<Vec<CandidateAlbum>,_>(ProviderError::RetryLater(Duration::from_secs(60)))).unwrap());
    assert_eq!(conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE job_id=?1",[probe.id],|r|r.get::<_,i64>(0)).unwrap(),now+300);
    assert!(!wake_provider_recovery(&mut conn,"musicbrainz",now+299,true,||true).unwrap());
    // Simulate recovery by the existing gate; only deferred eligible work resumes.
    conn.execute("UPDATE enrichment_jobs SET status='completed' WHERE job_id=?1",[probe.id]).unwrap();
    conn.execute("UPDATE enrichment_provider_state SET deadline=?1,failures=0 WHERE provider='musicbrainz'",[now+300]).unwrap();
    assert!(wake_provider_recovery(&mut conn,"musicbrainz",now+300,false,||true).unwrap());
    assert_eq!(conn.query_row("SELECT next_retry_at FROM enrichment_track_state WHERE track_id='track'",[],|r|r.get::<_,i64>(0)).unwrap(),now+300);
    assert!(!wake_provider_recovery(&mut conn,"musicbrainz",now+300,true,||true).unwrap());
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_jobs WHERE provider='musicbrainz' AND next_attempt_at=?1",[later-1],|r|r.get::<_,i64>(0)).unwrap(),5);
}

#[test]
fn continuous_rate_limit_uses_provider_deadline_not_legacy_deferral_count() {
    use super::schedule::{claim_provider_album,finish_provider_album,ProviderAlbumAdmission::*};
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    let now=1000;
    let Ready(lease)=claim_provider_album(&mut conn,"r","musicbrainz","quick","sig",now).unwrap() else {panic!()};
    conn.execute("UPDATE enrichment_jobs SET deferrals=20 WHERE job_id=?1",[lease.id]).unwrap();
    conn.execute("INSERT INTO enrichment_provider_state VALUES('musicbrainz',?1,5,0,1,0,0)",[now+120]).unwrap();
    assert!(finish_provider_album(&mut conn,lease,now,&Err::<Vec<CandidateAlbum>,_>(ProviderError::RetryLater(Duration::from_secs(90)))).unwrap());
    assert_eq!(conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE job_id=?1",[lease.id],|r|r.get::<_,i64>(0)).unwrap(),now+120);
    let Ready(retry)=claim_provider_album(&mut conn,"r","musicbrainz","quick","sig",now+120).unwrap() else {panic!()};
    assert!(finish_provider_album(&mut conn,retry,now+120,&Err::<Vec<CandidateAlbum>,_>(ProviderError::Transient("genuine failure".into()))).unwrap());
    assert_eq!(conn.query_row("SELECT next_attempt_at FROM enrichment_jobs WHERE job_id=?1",[lease.id],|r|r.get::<_,i64>(0)).unwrap(),now+120+1800);
}

#[test]
fn athma_offset_tracks_soundtrack_suffix_phonetic_and_from_strip_auto_apply() {
    use super::matcher::{
        clean_folder_album_title, phonetic_fold_alnum, phonetic_text_dist,
        strip_self_referential_from_suffix,
    };

    assert_eq!(
        phonetic_fold_alnum("Ilayaraja"),
        phonetic_fold_alnum("Ilaiyaraaja")
    );
    assert_eq!(
        phonetic_fold_alnum("Ilayaraja"),
        phonetic_fold_alnum("Illayaraja")
    );
    assert_eq!(
        clean_folder_album_title("Athma (Original Motion Picture Soundtrack) - EP").0,
        "Athma"
    );
    assert_eq!(
        phonetic_text_dist("Athma", "Athma (Original Motion Picture Soundtrack) - EP"),
        0.0
    );
    assert_eq!(
        strip_self_referential_from_suffix(
            r#"Kannale Kadhal Kavithai (From "Athma")"#,
            "Athma (Original Motion Picture Soundtrack) - EP"
        ),
        "Kannale Kadhal Kavithai"
    );

    let local = LocalAlbum {
        release_id: "rel_athma".into(),
        title: "Athma".into(),
        artist: "Ilayaraja".into(),
        year: None,
        is_compilation: false,
        discs_total: 1,
        locked_release_fields: HashSet::new(),
        album_locked: false,
        tracks: vec![
            sample_local_track("t1", 14, "Kannale Kadhal Kavithai", "Ilayaraja", 283.0),
            sample_local_track("t2", 15, "Vilakku Vaipom", "Ilayaraja", 305.0),
            sample_local_track("t3", 16, "Vidiyum Pozhudhu", "Ilayaraja", 199.0),
            sample_local_track("t4", 17, "Vaarayo Unnake Saran", "Ilayaraja", 267.0),
            sample_local_track("t5", 18, "Ninaikkindra Paadhaiyil", "Ilayaraja", 253.0),
            sample_local_track("t6", 19, "Inarul Tharum", "Ilayaraja", 294.0),
        ],
        ..Default::default()
    };
    let clean_cand = CandidateAlbum {
        provider: "apple_music".into(),
        external_release_id: "1706010146".into(),
        album: "Athma (Original Motion Picture Soundtrack) - EP".into(),
        artist: "Ilaiyaraaja".into(),
        is_va: false,
        year: Some(1993),
        original_year: Some(1993),
        mediums: 1,
        composer: None,
        genre: Some("Soundtrack".into()),
        artwork_url: None,
        tracks: vec![
            sample_cand_track(1, "Inarul Tharum", "Ilaiyaraaja & T. N. Seshagopalan", 293.7),
            sample_cand_track(2, r#"Kannale Kadhal Kavithai (From "Athma")"#, "Ilaiyaraaja, K. J. Yesudas & S. Janaki", 282.9),
            sample_cand_track(3, "Ninaikkindra Paadhaiyil", "Ilaiyaraaja & S. Janaki", 252.9),
            sample_cand_track(4, "Vaarayo Unnake Saran", "Ilaiyaraaja & Mano", 267.0),
            sample_cand_track(5, "Vidiyum Pozhudhu", "Ilaiyaraaja & Mano", 199.2),
            sample_cand_track(6, "Vilakku Vaipom", "Ilaiyaraaja & S. Janaki", 305.3),
        ],
    };
    let mut lyricist_ru = clean_cand.clone();
    lyricist_ru.external_release_id = "1732436726".into();
    lyricist_ru.artist = "Ilaiyaraaja & Vaalee".into();
    for trk in &mut lyricist_ru.tracks {
        trk.artist = format!("Vaalee & {}", trk.artist);
    }

    let eval = evaluate_album_candidates(&local, &[lyricist_ru.clone(), clean_cand.clone()]);
    assert_eq!(eval.outcome, MatchOutcome::AutoApply, "vetoes={:?} eff={}", eval.vetoes, eval.effective_distance);
    let prop = eval.proposal.unwrap();
    assert_eq!(prop.external_release_id, "1706010146");
    assert!(prop.auto_apply_release_fields.contains(&"year".to_string()));
    assert!(prop.auto_apply_release_fields.contains(&"genre".to_string()));
    let t1_prop = prop.tracks.iter().find(|t| t.local_track_id == "t1").unwrap();
    assert_eq!(t1_prop.candidate_title, "Kannale Kadhal Kavithai");
    assert_eq!(t1_prop.proposed_title, None);

    // On folder_evidence route, proposed_title should be emitted with self-referential (From "Athma") stripped.
    let mut fe_local = local.clone();
    fe_local.folder_evidence_mode = true;
    let fe_eval = evaluate_album_candidates(&fe_local, &[lyricist_ru, clean_cand]);
    let fe_prop = fe_eval.proposal.unwrap();
    let fe_t1 = fe_prop.tracks.iter().find(|t| t.local_track_id == "t1").unwrap();
    assert_eq!(fe_t1.proposed_title.as_deref(), Some("Kannale Kadhal Kavithai"));
}

#[test]
fn subset_corroboration_backfills_missing_fields_while_keeping_track_count_veto() {
    let local = LocalAlbum {
        release_id: "rel_roja_sub".into(),
        title: "Roja".into(),
        artist: "A. R. Rahman".into(),
        year: None,
        is_compilation: false,
        discs_total: 1,
        locked_release_fields: HashSet::new(),
        album_locked: false,
        tracks: vec![
            sample_local_track("t1", 1, "Chinna Chinna Aasai", "Unknown Artist", 295.0),
            sample_local_track("t2", 2, "Kadhal Rojave", "Unknown Artist", 302.0),
            sample_local_track("t3", 3, "Pudhu Vellai Mazhai", "Unknown Artist", 315.0),
            sample_local_track("t4", 4, "Rukkumani Rukkumani", "Unknown Artist", 360.0),
            sample_local_track("t5", 5, "Thamizha Thamizha", "Unknown Artist", 190.0),
        ],
        ..Default::default()
    };
    let cand = CandidateAlbum {
        provider: "apple_music".into(),
        external_release_id: "am_roja".into(),
        album: "Roja (Original Motion Picture Soundtrack)".into(),
        artist: "A.R. Rahman".into(),
        is_va: false,
        year: Some(1992),
        original_year: Some(1992),
        mediums: 1,
        composer: None,
        genre: Some("Soundtrack".into()),
        artwork_url: None,
        tracks: vec![
            sample_cand_track(1, "Chinna Chinna Aasai", "Minmini", 295.5),
            sample_cand_track(2, "Kadhal Rojave", "S. P. Balasubrahmanyam", 302.2),
            sample_cand_track(3, "Pudhu Vellai Mazhai", "Sujatha", 315.1),
            sample_cand_track(4, "Rukkumani Rukkumani", "S. P. Balasubrahmanyam", 360.3),
            sample_cand_track(5, "Thamizha Thamizha", "Hariharan", 190.4),
            sample_cand_track(6, "Chinna Chinna Aasai (Reprise)", "Minmini", 210.0),
        ],
    };

    let eval = evaluate_album_candidates(&local, &[cand]);
    assert_eq!(eval.outcome, MatchOutcome::NeedsReview);
    assert!(eval.vetoes.iter().any(|v| v.code == VetoCode::TrackCountMismatch));
    let prop = eval.proposal.unwrap();
    assert!(prop.auto_apply_release_fields.contains(&"year".to_string()));
    assert!(prop.auto_apply_release_fields.contains(&"genre".to_string()));
    assert!(prop.tracks.iter().all(|t| t.auto_apply_fields.contains(&"track_artist".to_string())));
}

#[test]
fn defective_copied_artist_buckets_placeholders_and_inline_credits() {
    use super::matcher::{
        is_defective_copied_artist, is_placeholder_value, is_structural_bucket_name,
    };

    assert!(is_placeholder_value("Track No14"));
    assert!(is_placeholder_value("Track No14 (16_44_1_DSD256 PGGB)"));
    assert!(is_structural_bucket_name("Oriental"));
    assert!(is_structural_bucket_name("Alai Osai"));
    assert!(is_structural_bucket_name("Alai Osai [PGGB]"));
    assert!(is_defective_copied_artist("GILLI", "Gilli", None));
    assert!(is_defective_copied_artist("Mazhai", "Mazhai CD RIP", None));
    assert!(!is_defective_copied_artist("Minmini", "Roja", None));

    let lt = sample_local_track("t1", 1, "Kokkorakko - Yugabharathi - Uditnarayan+Sujatha", "GILLI", 260.0);
    let ct = sample_cand_track(1, "Kokkorakko", "Udit Narayan & Sujatha", 260.0);
    assert!(super::matcher::track_distance(&lt, &ct, false).distance() <= 0.05);
}

#[test]
fn raw_album_request_evidence_retained_365_days_and_pruned_by_age_or_signature() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    let now = 1_800_000_000i64;
    let within_365 = now - (364 * 86_400);
    let expired = now - (366 * 86_400);

    for (rid, status) in [("auto_ok", "auto_applied"), ("review_ok", "needs_review"), ("miss_ok", "no_match"), ("locked_ok", "user_locked")] {
        conn.execute(
            "INSERT INTO enrichment_album_state(release_id, status, raw_signature, next_retry_at) VALUES(?1, ?2, 'sig1', 0)",
            params![rid, status],
        ).unwrap();
        conn.execute(
            "INSERT INTO enrichment_album_request_evidence(release_id, provider, evidence_signature, request_key, not_found, response_json, updated_at)
             VALUES(?1, 'apple_music', 'sig1:0:standard', 'k1', 0, '{}', ?2)",
            params![rid, within_365],
        ).unwrap();
    }
    // Expired (>365 days) and stale-signature rows must be pruned
    conn.execute(
        "INSERT INTO enrichment_album_request_evidence(release_id, provider, evidence_signature, request_key, not_found, response_json, updated_at)
         VALUES('auto_ok', 'musicbrainz', 'sig1:0:standard', 'old', 0, '{}', ?1)",
        params![expired],
    ).unwrap();
    conn.execute(
        "INSERT INTO enrichment_album_request_evidence(release_id, provider, evidence_signature, request_key, not_found, response_json, updated_at)
         VALUES('review_ok', 'musicbrainz', 'stale:0:standard', 'stale', 0, '{}', ?1)",
        params![now],
    ).unwrap();

    let pruned = super::schedule::reap_orphan_provider_jobs(&mut conn, now).unwrap();
    assert_eq!(pruned, 2);
    let remaining: i64 = conn
        .query_row("SELECT COUNT(*) FROM enrichment_album_request_evidence", [], |r| r.get(0))
        .unwrap();
    assert_eq!(remaining, 4);
}

#[test]
fn independent_research_upgrade_wakes_only_unresolved_parents_once() {
    use super::schedule::repair_album_handoff_batch;
    let mut conn=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&conn).unwrap();
    for status in ["needs_review","auto_applied","user_locked"] {
        conn.execute("INSERT INTO enrichment_album_state(release_id,status,raw_signature,next_retry_at) VALUES(?1,?1,'sig',9000)",[status]).unwrap();
        for (strategy,provider,sig) in [("album_lookup","","sig"),("provider_album_lookup","musicbrainz","sig:0:standard"),("grounded_lookup","gemini","sig:0:standard:key")] {
            conn.execute("INSERT INTO enrichment_jobs(release_id,field,pass,strategy,provider,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES(?1,'album_metadata','deep',?2,?3,20,'pending',9000,?4,1,1)",params![status,strategy,provider,sig]).unwrap();
        }
    }
    conn.execute("UPDATE enrichment_jobs SET next_attempt_at=5000 WHERE strategy='grounded_lookup' AND release_id='needs_review'",[]).unwrap();
    let retry=|key|super::schedule::next_album_provider_retry(&conn,"needs_review","deep","sig:0:standard",key).unwrap();
    assert_eq!(retry(None),Some(9000));
    assert_eq!(retry(Some("sig:0:standard:key")),Some(5000));
    conn.execute("UPDATE enrichment_jobs SET next_attempt_at=9000",[]).unwrap();
    assert!(repair_album_handoff_batch(&mut conn,1000).unwrap());
    let count=|sql:&str|conn.query_row(sql,[],|r|r.get::<_,i64>(0)).unwrap();
    assert_eq!(count("SELECT count(*) FROM enrichment_jobs WHERE next_attempt_at=1000 AND strategy='album_lookup' AND release_id='needs_review'"),1);
    assert_eq!(count("SELECT count(*) FROM enrichment_jobs WHERE provider<>'' AND next_attempt_at<>9000"),0);
    assert_eq!(count("SELECT count(*) FROM enrichment_jobs WHERE release_id='auto_applied' AND status='pending'"),0);
    assert_eq!(count("SELECT count(*) FROM enrichment_jobs WHERE release_id='user_locked' AND status='pending' AND next_attempt_at=9000"),3);
    conn.execute("UPDATE enrichment_jobs SET next_attempt_at=9000",[]).unwrap();
    assert!(repair_album_handoff_batch(&mut conn,2000).unwrap());
    assert_eq!(conn.query_row("SELECT min(next_attempt_at) FROM enrichment_jobs",[],|r|r.get::<_,i64>(0)).unwrap(),9000);
}

#[test]
fn final_album_check_matches_effective_values_and_requires_every_track() {
    let dir=temp_dir("final-check");
    let db=AppDb::new(dir.join("cadence.db")).unwrap();
    let mut conn=db.conn.lock();
    ensure_schema(&conn).unwrap();
    let tx=conn.transaction().unwrap();
    tx.execute_batch("INSERT INTO storage_mounts(id,name,mount_path,mount_type,file_system,last_seen_timestamp) VALUES('m','Root','root','local','ntfs',CURRENT_TIMESTAMP);
    INSERT INTO releases(id,title,folder_path,folder_name,artist_credit,created_at) VALUES('r','Kind Of Blue','root','Blue','Miles Davis',CURRENT_TIMESTAMP);").unwrap();
    let mut p=super::matcher::AlbumProposal{provider:"apple_music".into(),album:Some("Kind of Blue".into()),album_artist:Some("Miles Davis".into()),review_release_fields:vec!["album".into()],..Default::default()};
    for title in ["Blue in Green","So What","All Blues","Flamenco Sketches"]{
        tx.execute("INSERT INTO tracks(id,release_id,mount_id,folder_path,folder_name,file_path,file_name,file_size,mtime,title,artist_credit,album_title,track_number,disc_number,duration_secs,format,created_at)
         VALUES(?1,'r','m','root','Blue',?1,?1,100,1,?1,'Miles Davis','Kind Of Blue',1,1,120.0,'WAV',CURRENT_TIMESTAMP)",[title]).unwrap();
        if title!="Flamenco Sketches" {p.tracks.push(super::matcher::TrackProposal{local_track_id:title.into(),candidate_title:title.into(),candidate_artist:"Miles Davis".into(),..Default::default()});}
    }
    tx.execute("INSERT INTO enrichment_album_state(release_id,status,provider,proposal_json,raw_signature,vetoes_json) VALUES('r','needs_review','apple_music',?1,'sig','[{\"code\":\"TRACK_COUNT_MISMATCH\"}]')",[serde_json::to_string(&p).unwrap()]).unwrap();
    assert!(!super::reconciliation::finish(&tx,"r","sig").unwrap());
    tx.execute("UPDATE tracks SET is_online=0 WHERE id='Flamenco Sketches'",[]).unwrap();
    assert!(!super::reconciliation::finish(&tx,"r","stale").unwrap());
    tx.execute("INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,locked) VALUES('release','r','album','Different','auto',0)",[]).unwrap();
    assert!(!super::reconciliation::finish(&tx,"r","sig").unwrap());
    tx.execute("UPDATE metadata_overlays SET value_text='Kind of Blue'",[]).unwrap();
    assert!(super::reconciliation::finish(&tx,"r","sig").unwrap());
    assert!(!super::reconciliation::finish(&tx,"r","sig").unwrap());
}

#[test]
fn audited_restart_recovery_preserves_rate_limits_and_survives_second_boot() {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&db).unwrap();
    db.execute_batch("INSERT INTO enrichment_provider_state VALUES
        ('wikimedia',1798524747,5,0,8294,716,8265),
        ('acoustid',1798471497,5,0,1035,76,1034),
        ('gemini',1798538608,5,0,286,1030,273),
        ('apple_music',1798506340,5,0,9491,682,9487),
        ('musicbrainz',1798486196,14,0,28,8546,13),
        ('deezer',1798538608,5,0,286,1030,273);").unwrap();
    let epoch = 1798454000;
    let start = Instant::now();
    let gates = GateRegistry::new();
    gates.restore(&db,epoch,start).unwrap();
    gates.checkpoint(&mut db,epoch,start).unwrap();
    let again = GateRegistry::new();
    again.restore(&db,epoch+20,start).unwrap();
    for (provider,secs) in [("gemini",120),("wikimedia",60),("apple_music",60),("acoustid",120)] {
        let gate = again.snapshot().into_iter().find(|g|g.provider==provider).unwrap();
        assert_eq!(gate.cooldown_reason.as_deref(),Some("interrupted_request"));
        assert_eq!(gate.consecutive_failures,0);
        assert_eq!(again.try_acquire_at(provider,start).unwrap_err(),Duration::from_secs(secs-20));
        let due = start + Duration::from_secs(secs-20);
        let (_,generation)=again.try_acquire_at(provider,due).unwrap();
        assert!(generation>0);
        assert!(again.try_acquire_at(provider,due).is_err());
    }
    for (provider,deadline) in [("musicbrainz",1798486196),("deezer",1798538608)] {
        assert_eq!(again.try_acquire_at(provider,start).unwrap_err().as_secs() as i64,deadline-epoch-20);
    }
}

#[test]
fn repeated_transient_failures_cap_but_explicit_retry_survives_a_fence() {
    let mut db=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&db).unwrap();
    let gates=GateRegistry::new();
    let mut now=Instant::now();
    for _ in 0..15 {
        let (_,generation)=gates.try_acquire_at("gemini",now).unwrap();
        gates.record_at("gemini",generation,GateOutcome::TransientError,now);
        now+=Duration::from_secs(1800);
    }
    let (_,generation)=gates.try_acquire_at("gemini",now).unwrap();
    gates.record_at("gemini",generation,GateOutcome::Restricted(Duration::from_secs(7200),"daily_quota"),now);
    gates.checkpoint(&mut db,1000,now).unwrap();
    db.execute("INSERT INTO enrichment_provider_dispatch_fence VALUES('gemini',87400,16)",[]).unwrap();
    let restored=GateRegistry::new();
    restored.restore(&db,1000,now).unwrap();
    assert_eq!(restored.try_acquire_at("gemini",now).unwrap_err(),Duration::from_secs(7200));
    assert_eq!(restored.snapshot().into_iter().find(|g|g.provider=="gemini").unwrap().cooldown_reason.as_deref(),Some("daily_quota"));
}

#[test]
fn musicbrainz_is_reserved_for_recording_hydration() {
    let mb=super::providers::MusicBrainzProvider::new(Arc::new(GateRegistry::new()));
    assert!(mb.fingerprint_only());
    assert!(mb.supports_recording_id_lookup());
}

#[test]
fn album_cache_survives_consumption_and_respects_revision() {
    use super::schedule::{claim_provider_search,finish_provider_album,ProviderAlbumAdmission::*};
    let mut db=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&db).unwrap();
    for (provider,strategy) in [("apple_music","provider_album_lookup"),("wikimedia","film_soundtrack"),("qwen","album_alignment")] {
        let claim=|db:&mut rusqlite::Connection,pass,sig|claim_provider_search::<usize>(db,"r","","album_metadata",strategy,provider,pass,sig,100).unwrap();
        let Ready(lease)=claim(&mut db,"quick","raw:0:standard") else {panic!()};
        let answer=if provider=="apple_music" {vec![]} else {vec![1usize]};
        assert!(finish_provider_album(&mut db,lease,101,&Ok(answer.clone())).unwrap());
        let tx=db.transaction().unwrap();
        super::schedule::consume_provider_album_evidence(&tx,"r","quick","raw:0:standard",102).unwrap();
        tx.commit().unwrap();
        let Cached(saved)=claim(&mut db,"deep","raw:0:standard") else {panic!("unexpected duplicate call")};
        assert_eq!(saved,answer);
        assert!(matches!(claim(&mut db,"deep","raw:1:standard"),Ready(_)));
    }
}

#[test]
fn film_upgrade_preserves_hits_and_retries_misses_once() {
    let db=rusqlite::Connection::open_in_memory().unwrap();
    ensure_schema(&db).unwrap();
    for (version,body,expected) in [(3,"[]",None),(3,"[1]",Some("[1]")),(4,"[]",Some("[]"))] {
        db.execute("INSERT OR REPLACE INTO enrichment_stage_cache VALUES('r','wikimedia','film_soundtrack','sig',?1,?2,10)",rusqlite::params![version,body]).unwrap();
        assert_eq!(super::schedule::stage_cache(&db,"r","wikimedia","film_soundtrack","sig",11).as_deref(),expected);
    }
}
