use std::path::Path as FsPath;
use std::sync::Arc;
use std::collections::HashMap;
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tower::limit::ConcurrencyLimitLayer;
use tower_http::cors::CorsLayer;

use super::pwa_assets::PwaAssets;
use super::state::RemoteState;
use super::ws::ws_handler;
use crate::db::DbOperations;

#[derive(Debug, Deserialize)]
pub struct AuthQuery {
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PlaybackActionPayload {
    pub token: Option<String>,
    pub file_path: Option<String>,
    pub position_secs: Option<f64>,
    pub volume: Option<f32>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct SetDevicePayload {
    pub token: Option<String>,
    #[serde(rename = "deviceName")]
    pub device_name: String,
}

#[derive(Debug, Deserialize)]
pub struct LibraryQuery {
    pub token: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    #[serde(rename = "releaseId")]
    pub release_id: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoteRelease {
    #[serde(flatten)]
    release: crate::db::DbRelease,
    has_dsd: bool,
    has_high_res: bool,
    has_flac: bool,
    formats: Vec<String>,
    track_facets: Vec<serde_json::Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    versions: Vec<crate::db::AlbumVersionSummary>,
}

pub async fn start_remote_server(
    state: Arc<RemoteState>,
    preferred_port: u16,
) -> Result<u16, Box<dyn std::error::Error + Send + Sync>> {
    // 1. Artwork route protected by ConcurrencyLimitLayer (Capped at 3 concurrent requests to avoid network bursts)
    let artwork_router = Router::new()
        .route("/:id", get(get_artwork))
        .layer(ConcurrencyLimitLayer::new(3))
        .with_state(Arc::clone(&state));

    // 2. Main API & PWA Router
    let app = Router::new()
        .fallback(serve_embedded_pwa)
        .route("/api/remote/ping", get(get_ping))
        .route("/api/remote/status", get(get_status))
        .route("/api/remote/playback/:action", post(handle_playback))
        .route("/api/remote/command", post(handle_command))
        .route("/api/remote/devices", get(list_devices).post(set_device))
        .route("/api/remote/queue", get(get_queue))
        .route("/api/remote/library/releases", get(get_releases))
        .route("/api/remote/library/search", get(search_tracks))
        .route("/api/remote/library/tracks", get(get_tracks))
        .route("/api/remote/ws", get(ws_handler))
        .nest("/api/remote/library/artwork", artwork_router)
        .layer(CorsLayer::permissive())
        .layer(middleware::from_fn(add_private_network_header))
        .with_state(Arc::clone(&state));

    // 3. Port binding with graceful fallback (4040 .. 4050)
    let mut bound_port = preferred_port;
    let mut listener = None;

    for port in preferred_port..=(preferred_port + 10) {
        let addr = format!("0.0.0.0:{}", port);
        match tokio::net::TcpListener::bind(&addr).await {
            Ok(l) => {
                bound_port = port;
                listener = Some(l);
                break;
            }
            Err(_) => continue,
        }
    }

    let tcp_listener = listener.ok_or_else(|| {
        format!(
            "Failed to bind Cadence Remote server on ports {}..{}",
            preferred_port,
            preferred_port + 10
        )
    })?;

    let discovery = super::net_discovery::discover_lan_interfaces(bound_port, "");
    let (cert_path, key_path, spki_fingerprint) =
        ensure_tls_certificate(&state.token_file, &discovery)?;

    state.set_bound_port(bound_port);
    state.set_tls_fingerprint(spki_fingerprint.clone());

    if let Some(daemon) =
        super::net_discovery::register_mdns_service(&discovery, bound_port, &spki_fingerprint)
    {
        state.set_mdns_daemon(daemon);
    }

    // Playback status checks stay local to the host. A track boundary produces
    // one event-driven broadcast; this does not increase WebSocket traffic.
    tokio::spawn(super::ws::monitor_queue_completion(Arc::clone(&state)));

    eprintln!(
        "[Cadence Remote] Embedded Audiophile PWA server listening on https://0.0.0.0:{}",
        bound_port
    );

    tokio::spawn(async move {
        if let Err(e) = axum_server::from_tcp_rustls(
            tcp_listener.into_std().expect("Tokio listener conversion failed"),
            axum_server::tls_rustls::RustlsConfig::from_pem_file(cert_path, key_path)
                .await
                .expect("Cadence Remote TLS certificate could not be loaded"),
        )
        .serve(app.into_make_service())
        .await
        {
            eprintln!("[Cadence Remote] Server error: {}", e);
        }
    });

    Ok(bound_port)
}

fn ensure_tls_certificate(
    token_path: &FsPath,
    discovery: &super::net_discovery::RemoteDiscoveryInfo,
) -> Result<(std::path::PathBuf, std::path::PathBuf, String), Box<dyn std::error::Error + Send + Sync>> {
    let cert_path = token_path.with_file_name("remote_tls_cert.pem");
    let key_path = token_path.with_file_name("remote_tls_key.pem");
    let sans_path = token_path.with_file_name("remote_tls_sans.txt");

    let key_pair = if key_path.is_file() {
        let pem = std::fs::read_to_string(&key_path)?;
        match rcgen::KeyPair::from_pem(&pem) {
            Ok(existing) => existing,
            Err(_) => {
                let fresh = rcgen::KeyPair::generate()?;
                std::fs::write(&key_path, fresh.serialize_pem())?;
                fresh
            }
        }
    } else {
        let fresh = rcgen::KeyPair::generate()?;
        std::fs::write(&key_path, fresh.serialize_pem())?;
        fresh
    };

    let digest = Sha256::digest(key_pair.public_key_der());
    let spki_fingerprint: String = digest.iter().map(|b| format!("{:02x}", b)).collect();

    let mut san_entries: Vec<String> = discovery
        .interfaces
        .iter()
        .map(|iface| iface.ip.clone())
        .collect();
    if !discovery.m_dns_host.trim().is_empty() {
        san_entries.push(discovery.m_dns_host.clone());
    }
    san_entries.push("localhost".to_string());
    san_entries.push("127.0.0.1".to_string());
    san_entries.sort();
    san_entries.dedup();
    let expected_sans_marker = san_entries.join(",");

    let existing_sans_match = cert_path.is_file()
        && sans_path
            .is_file()
            .then(|| std::fs::read_to_string(&sans_path).ok())
            .flatten()
            .map(|s| s.trim() == expected_sans_marker)
            .unwrap_or(false);

    if existing_sans_match {
        return Ok((cert_path, key_path, spki_fingerprint));
    }

    let params = rcgen::CertificateParams::new(san_entries)?;
    let certificate = params.self_signed(&key_pair)?;
    std::fs::write(&cert_path, certificate.pem())?;
    let _ = std::fs::write(&sans_path, expected_sans_marker);
    Ok((cert_path, key_path, spki_fingerprint))
}

async fn add_private_network_header(req: Request, next: Next) -> Response {
    let is_pna = req
        .headers()
        .get("access-control-request-private-network")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let mut res = next.run(req).await;
    if is_pna {
        res.headers_mut().insert(
            HeaderName::from_static("access-control-allow-private-network"),
            HeaderValue::from_static("true"),
        );
    }
    res
}

async fn get_ping(State(state): State<Arc<RemoteState>>) -> impl IntoResponse {
    Json(serde_json::json!({
        "service": "cadence-remote",
        "version": 1,
        "port": state.get_bound_port(),
    }))
}

fn resolve_token(headers: &HeaderMap, explicit_token: Option<&str>) -> Option<String> {
    if let Some(t) = explicit_token {
        if !t.trim().is_empty() {
            return Some(t.trim().to_string());
        }
    }
    if let Some(auth_val) = headers.get(header::AUTHORIZATION) {
        if let Ok(auth_str) = auth_val.to_str() {
            if let Some(bearer) = auth_str.strip_prefix("Bearer ") {
                return Some(bearer.trim().to_string());
            }
            return Some(auth_str.trim().to_string());
        }
    }
    if let Some(custom) = headers.get("x-cadence-token") {
        if let Ok(c_str) = custom.to_str() {
            return Some(c_str.trim().to_string());
        }
    }
    None
}

async fn serve_embedded_pwa(uri: Uri) -> impl IntoResponse {
    let raw_path = uri.path().trim_start_matches('/');
    let path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if let Some(file) = PwaAssets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        let cache = if path.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache, must-revalidate"
        };
        (
            [
                (header::CONTENT_TYPE, mime.as_ref()),
                (header::CACHE_CONTROL, cache),
            ],
            file.data,
        )
            .into_response()
    } else if !path.starts_with("api/") && !path.starts_with("assets/") {
        if let Some(index) = PwaAssets::get("index.html") {
            (
                [
                    (header::CONTENT_TYPE, "text/html"),
                    (header::CACHE_CONTROL, "no-cache, must-revalidate"),
                ],
                index.data,
            )
                .into_response()
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}


async fn get_status(
    headers: HeaderMap,
    Query(q): Query<AuthQuery>,
    State(state): State<Arc<RemoteState>>,
) -> Result<Json<crate::audio::PlaybackStatus>, StatusCode> {
    let token = resolve_token(&headers, q.token.as_deref());
    if !state.validate_token(token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(Json(state.engine.get_status()))
}

async fn handle_command(
    headers: HeaderMap,
    Query(q): Query<AuthQuery>,
    State(state): State<Arc<RemoteState>>,
    Json(cmd): Json<super::ws::ClientCommand>,
) -> Result<StatusCode, (StatusCode, String)> {
    let token = resolve_token(&headers, q.token.as_deref());
    if !state.validate_token(token.as_deref()) {
        return Err((StatusCode::UNAUTHORIZED, "Unauthorized".to_string()));
    }

    super::ws::handle_client_command(cmd, &state)
        .await
        .map(|_| StatusCode::OK)
        .map_err(|err| (StatusCode::BAD_REQUEST, err))
}

async fn handle_playback(
    Path(action): Path<String>,
    headers: HeaderMap,
    State(state): State<Arc<RemoteState>>,
    Json(payload): Json<PlaybackActionPayload>,
) -> Result<StatusCode, StatusCode> {
    let token = resolve_token(&headers, payload.token.as_deref());
    if !state.validate_token(token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let cmd = match action.as_str() {
        "play" => match payload.file_path {
            Some(path) => super::ws::ClientCommand::PlayTrack { file_path: path },
            None => super::ws::ClientCommand::Resume,
        },
        "pause" => super::ws::ClientCommand::Pause,
        "resume" => super::ws::ClientCommand::Resume,
        "stop" => super::ws::ClientCommand::Stop,
        "seek" => {
            let Some(pos) = payload.position_secs else {
                return Err(StatusCode::BAD_REQUEST);
            };
            super::ws::ClientCommand::Seek { position_secs: pos }
        }
        "volume" => {
            let Some(vol) = payload.volume else {
                return Err(StatusCode::BAD_REQUEST);
            };
            super::ws::ClientCommand::SetVolume { volume: vol }
        }
        "purity" => {
            let Some(enabled) = payload.enabled else {
                return Err(StatusCode::BAD_REQUEST);
            };
            super::ws::ClientCommand::TogglePurity { enabled }
        }
        _ => return Err(StatusCode::BAD_REQUEST),
    };

    super::ws::handle_client_command(cmd, &state)
        .await
        .map(|_| StatusCode::OK)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn list_devices(
    headers: HeaderMap,
    Query(q): Query<AuthQuery>,
    State(state): State<Arc<RemoteState>>,
) -> Result<Json<Vec<String>>, StatusCode> {
    let token = resolve_token(&headers, q.token.as_deref());
    if !state.validate_token(token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(Json(state.engine.list_output_devices()))
}

async fn set_device(
    headers: HeaderMap,
    State(state): State<Arc<RemoteState>>,
    Json(payload): Json<SetDevicePayload>,
) -> Result<StatusCode, StatusCode> {
    let token = resolve_token(&headers, payload.token.as_deref());
    if !state.validate_token(token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    state
        .engine
        .set_audio_device_with_source(&payload.device_name, "remote_http")
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let status = state.engine.get_status();
    state.broadcast_state_change(&status);
    Ok(StatusCode::OK)
}

async fn get_queue(
    headers: HeaderMap,
    Query(q): Query<AuthQuery>,
    State(state): State<Arc<RemoteState>>,
) -> Result<Json<super::state::RemoteQueue>, StatusCode> {
    let token = resolve_token(&headers, q.token.as_deref());
    if !state.validate_token(token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let queue = state.queue.lock().clone();
    Ok(Json(queue))
}

async fn get_releases(
    headers: HeaderMap,
    Query(q): Query<LibraryQuery>,
    State(state): State<Arc<RemoteState>>,
) -> Result<Json<Vec<RemoteRelease>>, StatusCode> {
    let token = resolve_token(&headers, q.token.as_deref());
    if !state.validate_token(token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let conn = state.db.conn.lock();
    let limit = q.limit.unwrap_or(100).clamp(1, 2000);
    let offset = q.offset.unwrap_or(0).min(i64::MAX as usize);
    let releases = DbOperations::get_releases_page(&conn, Some(true), limit as i64, offset as i64)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if releases.is_empty() { return Ok(Json(Vec::new())); }
    let placeholders = std::iter::repeat("?").take(releases.len()).collect::<Vec<_>>().join(",");
    let mut stmt = conn
        .prepare(&format!(
            "SELECT release_id,
                    MAX(CASE WHEN upper(format) IN ('DSF', 'DFF', 'DSDIFF') THEN 1 ELSE 0 END),
                    MAX(CASE WHEN COALESCE(sample_rate, 0) > 48000 OR COALESCE(bit_depth, 0) > 16 THEN 1 ELSE 0 END),
                    MAX(CASE WHEN upper(format) = 'FLAC' THEN 1 ELSE 0 END),
                    COALESCE(GROUP_CONCAT(DISTINCT upper(format)), ''),
                    json_group_array(json_object('composer', composer, 'performer', artist_credit, 'dr', dr_score, 'format', format, 'sampleRate', sample_rate, 'bitDepth', bit_depth))
             FROM tracks WHERE is_online = 1 AND release_id IN ({}) GROUP BY release_id", placeholders
        ))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let facet_rows = stmt
        .query_map(rusqlite::params_from_iter(releases.iter().map(|release| &release.id)), |row| {
            let raw_formats: String = row.get(4)?;
            let formats: Vec<String> = raw_formats
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i32>(1)? != 0,
                row.get::<_, i32>(2)? != 0,
                row.get::<_, i32>(3)? != 0,
                formats,
                serde_json::from_str::<Vec<serde_json::Value>>(&row.get::<_, String>(5)?).unwrap_or_default(),
            ))
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut facets = HashMap::new();
    for row in facet_rows {
        let (release_id, has_dsd, has_high_res, has_flac, formats, track_facets) =
            row.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        facets.insert(release_id, (has_dsd, has_high_res, has_flac, formats, track_facets));
    }
    let sliced = releases
        .into_iter()
        .map(|release| {
            let (has_dsd, has_high_res, has_flac, formats, track_facets) =
                facets.get(&release.id).cloned().unwrap_or_default();
            let versions = if let Some(ref mid) = release.master_album_id {
                crate::db::DbOperations::get_album_versions(&conn, mid).unwrap_or_default()
            } else {
                Vec::new()
            };
            RemoteRelease {
                release,
                has_dsd,
                has_high_res,
                has_flac,
                formats,
                track_facets,
                versions,
            }
        })
        .collect();
    Ok(Json(sliced))
}

#[derive(Deserialize)]
struct TrackSearch {
    token: Option<String>,
    query: String,
    offset: u32,
}

async fn search_tracks(
    headers: HeaderMap,
    Query(q): Query<TrackSearch>,
    State(state): State<Arc<RemoteState>>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let token = resolve_token(&headers, q.token.as_deref());
    if !state.validate_token(token.as_deref()) { return Err(StatusCode::UNAUTHORIZED); }
    if q.query.len() > 1024 { return Err(StatusCode::BAD_REQUEST); }
    let _idle = state.engine.try_curate_draft_read().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let conn = state.db.conn.try_lock().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let mut stmt = conn.prepare(
        "SELECT id, release_id, file_path, file_name, title, artist_credit, album_title,
                track_number, duration_secs, format, sample_rate, bit_depth, disc_number,
                release_year, composer, count(*) OVER ()
         FROM tracks WHERE is_online = 1 AND (?1 = '' OR
            instr(replace(replace(lower(coalesce(title,'') || '|' || coalesce(artist_credit,'') ||
            '|' || coalesce(album_title,'') || '|' || coalesce(composer,'') || '|' || coalesce(format,'') ||
            '|' || coalesce(release_year,'')),'.',''),' ',''), ?1) > 0)
         ORDER BY album_title, release_id, disc_number, track_number, id LIMIT 100 OFFSET ?2"
    ).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let needle = q.query.to_lowercase().replace([' ', '.'], "");
    let mut total = 0i64;
    let rows = stmt.query_map(rusqlite::params![needle, q.offset], |row| {
        total = row.get(15)?;
        let text = |i: usize| row.get::<_, String>(i).unwrap_or_default();
        let number = |i: usize| row.get::<_, i64>(i).ok();
        Ok(serde_json::json!({
            "id": text(0), "releaseId":text(1), "filePath":text(2), "fileName":text(3),
            "title":text(4), "artistCredit":text(5), "albumTitle":text(6), "trackNumber":number(7),
            "durationSecs":row.get::<_, f64>(8).unwrap_or_default(), "format":text(9),
            "sampleRate":number(10), "bitDepth":number(11), "discNumber":number(12),
            "releaseYear":number(13), "composer":text(14), "isOnline":true, "hasEmbeddedArt":false
        }))
    }).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let tracks = rows.collect::<Result<Vec<_>, _>>().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"total":total,"tracks":tracks})))
}

async fn get_tracks(
    headers: HeaderMap,
    Query(q): Query<LibraryQuery>,
    State(state): State<Arc<RemoteState>>,
) -> Result<Json<Vec<crate::db::DbTrack>>, StatusCode> {
    let token = resolve_token(&headers, q.token.as_deref());
    if !state.validate_token(token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let conn = state.db.conn.lock();
    let tracks = if let Some(ref rel_id) = q.release_id {
        let mut stmt = conn
            .prepare("SELECT id, release_id, mount_id, folder_path, folder_name, file_path, file_name, file_size, mtime, title, artist_credit, album_title, release_year, track_number, genre, composer, duration_secs, format, sample_rate, bit_depth, channels, dr_score, has_embedded_art, sidecar_status, sidecar_edits_json, is_online, work_title, movement_number, movement_title, is_compilation, album_artist, original_album, original_year, acoustid_fingerprint, musicbrainz_recording_id, created_at, disc_number FROM tracks WHERE release_id = ?1 ORDER BY track_number ASC")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let rows = stmt
            .query_map(rusqlite::params![rel_id], |row| {
                Ok(crate::db::DbTrack {
                    id: row.get(0)?,
                    release_id: row.get(1)?,
                    mount_id: row.get(2)?,
                    folder_path: row.get(3)?,
                    folder_name: row.get(4)?,
                    file_path: row.get(5)?,
                    file_name: row.get(6)?,
                    file_size: row.get(7)?,
                    mtime: row.get(8)?,
                    title: row.get(9)?,
                    artist_credit: row.get(10)?,
                    album_title: row.get(11)?,
                    release_year: row.get(12)?,
                    track_number: row.get(13)?,
                    disc_number: row.get("disc_number")?,
                    genre: row.get(14)?,
                    composer: row.get(15)?,
                    duration_secs: row.get(16)?,
                    format: row.get(17)?,
                    sample_rate: row.get(18)?,
                    bit_depth: row.get(19)?,
                    channels: row.get(20)?,
                    dr_score: row.get(21)?,
                    has_embedded_art: row.get::<_, i32>(22)? == 1,
                    sidecar_status: row.get(23)?,
                    sidecar_edits_json: row.get(24)?,
                    is_online: row.get::<_, i32>(25)? == 1,
                    work_title: row.get(26)?,
                    movement_number: row.get(27)?,
                    movement_title: row.get(28)?,
                    is_compilation: row.get::<_, i32>(29).unwrap_or(0) == 1,
                    album_artist: row.get(30)?,
                    original_album: row.get(31)?,
                    original_year: row.get(32)?,
                    acoustid_fingerprint: row.get(33)?,
                    musicbrainz_recording_id: row.get(34)?,
                    created_at: row.get(35)?,
                })
            })
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        rows.filter_map(|r| r.ok()).collect()
    } else {
        DbOperations::get_tracks(&conn, q.limit.map(|l| l as i64), q.offset.map(|o| o as i64), Some(true))
            .unwrap_or_default()
    };

    Ok(Json(tracks))
}

async fn get_artwork(
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(q): Query<AuthQuery>,
    State(state): State<Arc<RemoteState>>,
) -> Result<Response, StatusCode> {
    let token = resolve_token(&headers, q.token.as_deref());
    if !state.validate_token(token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    // 1. Direct hit in thumbnail NVMe cache (zero disk reads on music drive)
    if let Some((bytes, mime)) = state.artwork_cache.get_cached_only(&id) {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, mime.parse().unwrap());
        headers.insert(
            header::CACHE_CONTROL,
            "public, max-age=604800, immutable".parse().unwrap(),
        );
        return Ok((headers, bytes).into_response());
    }

    // Use the same serialized idle permit as curate reads. Never hold it over await.
    let (target_key, release_cover_url, mut thumb) = {
        let Some(_idle) = state.engine.try_curate_draft_read() else {
            return Ok(StatusCode::NO_CONTENT.into_response());
        };
        // 2. Release-level Deduplication: Check if this id belongs to a parent release whose art is already cached
        let (release_id, source_path): (Option<String>, Option<String>) = {
            let conn = state.db.conn.lock();
            let stmt = conn
                .prepare("SELECT release_id, file_path FROM tracks WHERE id = ?1 OR file_path = ?1 LIMIT 1")
                .ok();
            stmt.and_then(|mut s| {
                s.query_row(rusqlite::params![&id], |row| Ok((row.get(0)?, row.get(1)?))).ok()
            }).unwrap_or((None, None))
        };

        if let Some(ref rel_id) = release_id {
            if let Some((bytes, mime)) = state.artwork_cache.get_cached_only(rel_id) {
                let mut headers = HeaderMap::new();
                headers.insert(header::CONTENT_TYPE, mime.parse().unwrap());
                headers.insert(
                    header::CACHE_CONTROL,
                    "public, max-age=604800, immutable".parse().unwrap(),
                );
                return Ok((headers, bytes).into_response());
            }
        }

        // 4. Fallback: Generate thumbnail if audio engine is idle
        let target_key = release_id.as_deref().unwrap_or(&id);
        let resolved_source = source_path.or_else(|| {
            let conn = state.db.conn.lock();
            let stmt = conn
                .prepare("SELECT file_path FROM tracks WHERE id = ?1 OR release_id = ?1 LIMIT 1")
                .ok();
            stmt.and_then(|mut s| {
                s.query_row(rusqlite::params![&id], |row| row.get(0)).ok()
            })
        });
        let release_cover_url: Option<String> = {
            let conn = state.db.conn.lock();
            let stmt = conn
                .prepare("SELECT front_cover_url FROM releases WHERE id = ?1 LIMIT 1")
                .ok();
            stmt.and_then(|mut s| {
                s.query_row(rusqlite::params![target_key], |row| row.get(0)).ok()
            })
        };

        let thumb = state
            .artwork_cache
            .get_or_create_thumbnail(target_key, resolved_source.as_deref(), release_cover_url.as_deref());

        (target_key.to_owned(), release_cover_url, thumb)
    };

    if thumb.is_none() && state.engine.try_curate_draft_read().is_some() {
        if let Some(ref url) = release_cover_url {
            if url.starts_with("http://") || url.starts_with("https://") {
                if let Ok(client) = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(5))
                    .build()
                {
                    if let Ok(resp) = client.get(url).send().await {
                        if resp.status().is_success() {
                            if let Ok(raw_bytes) = resp.bytes().await {
                                let Some(_idle) = state.engine.try_curate_draft_read() else {
                                    return Ok(StatusCode::NO_CONTENT.into_response());
                                };
                                thumb = state
                                    .artwork_cache
                                    .cache_thumbnail_from_bytes(&target_key, &raw_bytes);
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some((bytes, mime)) = thumb {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, mime.parse().unwrap());
        headers.insert(
            header::CACHE_CONTROL,
            "public, max-age=604800, immutable".parse().unwrap(),
        );
        Ok((headers, bytes).into_response())
    } else {
        // Return 204 No Content so client falls back to default placeholder with 0 network penalty
        Ok(StatusCode::NO_CONTENT.into_response())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::net_discovery::{LanInterfaceInfo, RemoteDiscoveryInfo};

    #[test]
    fn test_tls_certificate_spki_stable_across_ip_changes() {
        let dir = std::env::temp_dir().join(format!(
            "cadence_tls_test_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let token_path = dir.join("remote_token.txt");

        let d1 = RemoteDiscoveryInfo {
            interfaces: vec![LanInterfaceInfo {
                name: "Wi-Fi".to_string(),
                ip: "192.168.1.10".to_string(),
                is_recommended: true,
            }],
            primary_ip: Some("192.168.1.10".to_string()),
            has_verified_lan: true,
            computer_name: "STUDIO-PC".to_string(),
            m_dns_host: "studio-pc.local".to_string(),
            port: 4040,
            pairing_token: "1234".to_string(),
        };

        let (_, _, fp1) = ensure_tls_certificate(&token_path, &d1).unwrap();
        assert_eq!(fp1.len(), 64);

        let d2 = RemoteDiscoveryInfo {
            interfaces: vec![LanInterfaceInfo {
                name: "Wi-Fi".to_string(),
                ip: "192.168.1.88".to_string(),
                is_recommended: true,
            }],
            primary_ip: Some("192.168.1.88".to_string()),
            ..d1
        };

        let (cert_path2, _, fp2) = ensure_tls_certificate(&token_path, &d2).unwrap();
        assert_eq!(fp1, fp2);
        let sans = std::fs::read_to_string(token_path.with_file_name("remote_tls_sans.txt")).unwrap();
        assert!(sans.contains("192.168.1.88"));
        assert!(cert_path2.is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
