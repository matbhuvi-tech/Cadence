use super::gate::{GateOutcome, GateRegistry};
use super::image_store::MAX_IMAGE_BYTES;
use super::matcher::{
    clean_folder_album_title, flexible_text_dist, is_defective_copied_artist,
    is_missing_track_artist, is_placeholder_value, is_va_artist, string_dist, CandidateAlbum,
    CandidateTrack, CreditProvenance, LocalAlbum, StructuredArtistCredit,
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

#[cfg(test)]
mod track_credit_regression {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_recording_credit_does_not_become_album_artist() {
        let release = json!({
            "id": "release", "title": "Film",
            "artist-credit": [{"name": "Composer", "artist": {"name": "Composer"}}],
            "media": [{"tracks": [{"title": "Song", "recording": {"id": "recording", "title": "Song"}}]}]
        });
        let parsed = parse_mb_release(&release).unwrap();
        assert_eq!(parsed.artist, "Composer");
        assert_eq!(parsed.tracks[0].artist, "");
        assert_eq!(
            parsed.tracks[0].artist_provenance,
            CreditProvenance::ReleaseInferred
        );
        assert_eq!(
            parsed.tracks[0].inferred_release_artist.as_deref(),
            Some("Composer")
        );
        assert!(parsed.tracks[0].structured_credits.is_empty());
    }

    #[test]
    fn mb_structured_credits_assign_primary_featured_and_va_correctly() {
        let ac = json!([
            {"name": "A. R. Rahman", "joinphrase": " feat. ", "artist": {"id": "mb-arr", "name": "A. R. Rahman", "sort-name": "Rahman, A. R."}},
            {"name": "Chinmayi", "joinphrase": " & ", "artist": {"id": "mb-chin", "name": "Chinmayi", "sort-name": "Chinmayi"}},
            {"name": "Karthik", "joinphrase": "", "artist": {"id": "mb-kar", "name": "Karthik", "sort-name": "Karthik"}}
        ]);
        let (joined, sc, is_va) = parse_mb_structured_credits(Some(&ac));
        assert!(!is_va);
        assert_eq!(joined, "A. R. Rahman feat. Chinmayi & Karthik");
        assert_eq!(sc.len(), 3);
        assert_eq!(sc[0].role, "Primary");
        assert_eq!(sc[0].mbid.as_deref(), Some("mb-arr"));
        assert_eq!(sc[0].sort_name.as_deref(), Some("Rahman, A. R."));
        assert_eq!(sc[1].role, "Featured");
        assert_eq!(sc[2].role, "Featured");

        let va_ac = json!([
            {"name": "Various Artists", "artist": {"id": VARIOUS_ARTISTS_MBID, "name": "Various Artists"}}
        ]);
        let (va_name, va_sc, va_flag) = parse_mb_structured_credits(Some(&va_ac));
        assert!(va_flag);
        assert_eq!(va_name, "Various Artists");
        assert!(va_sc.is_empty());
    }

    #[test]
    fn apple_collection_parser_preserves_missing_artist_as_release_inferred() {
        let payload = json!({
            "results": [
                {
                    "wrapperType": "collection",
                    "collectionId": 999,
                    "collectionName": "Roja",
                    "artistName": "A. R. Rahman",
                    "releaseDate": "1992-08-15T07:00:00Z"
                },
                {
                    "wrapperType": "track",
                    "trackId": 1001,
                    "trackNumber": 1,
                    "trackName": "Chinna Chinna Aasai",
                    "artistName": "Minmini",
                    "artistId": 55501,
                    "trackTimeMillis": 295000
                },
                {
                    "wrapperType": "track",
                    "trackId": 1002,
                    "trackNumber": 2,
                    "trackName": "Theme",
                    "trackTimeMillis": 180000
                },
                {
                    "wrapperType": "track",
                    "trackId": 1003,
                    "trackNumber": 3,
                    "trackName": "Kadhal Rojave",
                    "artistName": "A. R. Rahman",
                    "artistId": 55500,
                    "trackTimeMillis": 300000
                }
            ]
        });
        let cand = parse_apple_collection_response(999, &payload).unwrap();
        assert_eq!(cand.tracks.len(), 3);
        assert_eq!(cand.tracks[0].artist, "Minmini");
        assert_eq!(cand.tracks[0].artist_provenance, CreditProvenance::ExplicitTrack);
        assert_eq!(
            cand.tracks[0].structured_credits[0].apple_artist_id.as_deref(),
            Some("55501")
        );
        assert_eq!(cand.tracks[1].artist, "");
        assert_eq!(cand.tracks[1].artist_provenance, CreditProvenance::ReleaseInferred);
        assert_eq!(
            cand.tracks[1].inferred_release_artist.as_deref(),
            Some("A. R. Rahman")
        );
        assert!(cand.tracks[1].structured_credits.is_empty());
        assert_eq!(cand.tracks[2].artist, "A. R. Rahman");
        assert_eq!(
            cand.tracks[2].artist_provenance,
            CreditProvenance::ExplicitSameAsRelease
        );
    }
}

const USER_AGENT: &str = "CadenceMusicAgent/1.0.0 (https://github.com/cadence-audio)";
const VARIOUS_ARTISTS_MBID: &str = "89ad4ac3-39f7-470e-963a-56509c546377";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderError {
    NotFound,
    RetryLater(Duration),
    CircuitOpen(Duration),
    Transient(String),
    InvalidCredentials,
    Cancelled,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingCandidate {
    pub provider: String,
    pub recording_id: String,
    pub title: String,
    pub artist: String,
    pub artist_provenance: CreditProvenance,
    pub structured_credits: Vec<StructuredArtistCredit>,
    pub duration_secs: Option<f64>,
    pub release_titles: Vec<String>,
    pub score: u8,
}

pub trait MetadataProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn supports_album_lookup(&self) -> bool { true }
    fn fingerprint_only(&self) -> bool { false }
    fn supports_soundtrack_credits(&self) -> bool { false }
    fn supports_model_credit_review(&self) -> bool { false }
    fn review_track_credits<'a>(&'a self, _album: &'a LocalAlbum, _track: &'a super::matcher::LocalTrack,
        _evidence: &'a [super::wikimedia::SoundtrackCredit], _cancel: &'a Notify)
        -> BoxFuture<'a, Result<Vec<super::wikimedia::SoundtrackCredit>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn lookup_soundtrack_credits<'a>(&'a self, _local: &'a LocalAlbum, _cancel: &'a Notify)
        -> BoxFuture<'a, Result<Vec<super::wikimedia::SoundtrackCredit>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn research_fields<'a>(&'a self, _body: Value, _cancel: &'a Notify) -> BoxFuture<'a,Result<Vec<Value>,ProviderError>> {
        Box::pin(async {Ok(Vec::new())})
    }
    fn align_album<'a>(&'a self, _body: Value, _cancel: &'a Notify) -> BoxFuture<'a,Result<Vec<Option<usize>>,ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn film_spellings<'a>(&'a self, _local: &'a LocalAlbum, _cancel: &'a Notify) -> BoxFuture<'a,Result<Vec<(String,bool)>,ProviderError>> {
        Box::pin(async {Ok(Vec::new())})
    }
    fn lookup_film<'a>(&'a self, local: &'a LocalAlbum, _candidates: &'a [CandidateAlbum], _model: Option<&'a dyn MetadataProvider>, cancel: &'a Notify)
        -> BoxFuture<'a, Result<Vec<super::wikimedia::SoundtrackCredit>, ProviderError>> {
        self.lookup_soundtrack_credits(local, cancel)
    }
    fn lookup_targeted_soundtrack_credits<'a>(&'a self, _local: &'a LocalAlbum, _track: &'a super::matcher::LocalTrack, _cancel: &'a Notify)
        -> BoxFuture<'a, Result<Vec<super::wikimedia::SoundtrackCredit>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn lookup_album<'a>(
        &'a self,
        local: &'a LocalAlbum,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>>;

    fn supports_recording_id_lookup(&self) -> bool { false }
    fn supports_recording_search(&self) -> bool { false }

    fn lookup_recording_by_id<'a>(
        &'a self,
        _mbid: &'a str,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Option<RecordingCandidate>, ProviderError>> {
        Box::pin(async { Ok(None) })
    }

    fn search_recordings_by_evidence<'a>(
        &'a self,
        _track_title: &'a str,
        _album_hint: Option<&'a str>,
        _artist_or_composer_hint: Option<&'a str>,
        _duration_secs: f64,
        _cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<RecordingCandidate>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub trait ExternalArtworkProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn fetch_album_cover<'a>(
        &'a self,
        local: &'a LocalAlbum,
        mb_release_id: Option<&'a str>,
        artwork_url_hint: Option<&'a str>,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>>;

    fn fetch_artist_portrait<'a>(
        &'a self,
        artist_name: &'a str,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>>;
}

pub trait AcoustIdClient: Send + Sync {
    fn lookup_fingerprint<'a>(
        &'a self,
        api_key: &'a str,
        duration_secs: i32,
        fingerprint: &'a str,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<(f64, Vec<RecordingCandidate>)>, ProviderError>>;
}

fn build_http_client() -> Client {
    Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(8))
        .read_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .expect("reqwest client")
}

fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            let s = s.trim();
            s.parse::<u64>().ok().map(Duration::from_secs).or_else(|| {
                httpdate::parse_http_date(s).ok().map(|date| date.duration_since(std::time::SystemTime::now()).unwrap_or_default())
            })
        })
        .map(|delay| delay.max(Duration::from_secs(5)))
}

const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

pub(crate) fn build_acoustid_form_body(
    api_key: &str,
    duration_secs: i32,
    fingerprint: &str,
) -> String {
    let trimmed_key = api_key.trim();
    let fp_unpadded = fingerprint.trim().trim_end_matches('=');
    let duration_str = duration_secs.max(1).to_string();
    reqwest::Url::parse_with_params(
        "https://api.acoustid.org/v2/lookup",
        &[
            ("client", trimmed_key),
            ("duration", duration_str.as_str()),
            ("fingerprint", fp_unpadded),
            ("meta", "recordings releasegroups releases"),
        ],
    )
    .ok()
    .and_then(|url| url.query().map(str::to_string))
    .unwrap_or_default()
}

pub(crate) fn parse_acoustid_error_json(
    status: reqwest::StatusCode,
    body: &str,
) -> ProviderError {
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return ProviderError::InvalidCredentials;
    }
    if let Ok(json) = serde_json::from_str::<Value>(body) {
        if json.get("status").and_then(Value::as_str) == Some("error") {
            if let Some(err) = json.get("error") {
                let code = err.get("code").and_then(Value::as_i64);
                let msg = err.get("message").and_then(Value::as_str);
                if msg.is_some_and(|m| {
                    let m = m.to_ascii_lowercase();
                    ["invalid api key", "invalid client key", "invalid application key", "invalid client"].iter().any(|prefix| m.contains(prefix))
                }) { return ProviderError::InvalidCredentials; }
                if code == Some(5) {
                    return ProviderError::RetryLater(Duration::from_secs(60));
                }
                if let (Some(code), Some(msg)) = (code, msg) {
                    return ProviderError::Transient(format!(
                        "HTTP {} AcoustID error {code}: {msg}",
                        status.as_u16()
                    ));
                }
            }
        }
    }
    ProviderError::Transient(format!("HTTP {status}"))
}

async fn gated_send_request(
    gates: &GateRegistry,
    provider: &str,
    req: reqwest::RequestBuilder,
    cancel: &Notify,
) -> Result<(u64, reqwest::Response), ProviderError> {
    let cancelled = cancel.notified();
    tokio::pin!(cancelled);
    cancelled.as_mut().enable();
    let (pace_wait, gen) = gates
        .try_acquire_at(provider, Instant::now())
        .map_err(ProviderError::CircuitOpen)?;
    if !pace_wait.is_zero() {
        tokio::select! {
            biased;
            _ = &mut cancelled => {
                gates.record_at(provider, gen, GateOutcome::Cancelled, Instant::now());
                return Err(ProviderError::Cancelled);
            }
            _ = tokio::time::sleep(pace_wait) => {}
        }
    }

    let resp = tokio::select! {
        biased;
        _ = &mut cancelled => {
            gates.record_at(provider, gen, GateOutcome::Cancelled, Instant::now());
            return Err(ProviderError::Cancelled);
        }
        res = async {
            if !gates.begin_dispatch(provider) { return Err(ProviderError::CircuitOpen(Duration::from_secs(60))); }
            req.send().await.map_err(|e| ProviderError::Transient(e.to_string()))
        } => {
            match res {
                Ok(r) => r,
                Err(e) => {
                    let outcome = if matches!(e, ProviderError::CircuitOpen(_)) { GateOutcome::Cancelled } else { GateOutcome::TransientError };
                    gates.record_at(provider, gen, outcome, Instant::now());
                    return Err(e);
                }
            }
        }
    };
    Ok((gen, resp))
}

fn handle_common_http_status(
    gates: &GateRegistry,
    provider: &str,
    gen: u64,
    resp: &reqwest::Response,
) -> Option<ProviderError> {
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
        gates.record_at(provider, gen, GateOutcome::NotFound, Instant::now());
        return Some(ProviderError::NotFound);
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || status == reqwest::StatusCode::SERVICE_UNAVAILABLE
    {
        let delay = parse_retry_after(resp.headers()).unwrap_or(Duration::from_secs(60));
        let reason = if status == reqwest::StatusCode::SERVICE_UNAVAILABLE {"service_unavailable"} else {"rate_limited"};
        gates.record_at(provider, gen, GateOutcome::Restricted(delay,reason), Instant::now());
        return Some(ProviderError::RetryLater(delay));
    }
    None
}

async fn read_gated_json_body(
    gates: &GateRegistry,
    provider: &str,
    gen: u64,
    resp: reqwest::Response,
    cancel: &Notify,
) -> Result<Value, ProviderError> {
    let wiki_retry_after = (provider == "wikimedia").then(|| parse_retry_after(resp.headers())).flatten();
    let read_json = async {
        if !matches!(provider, "wikimedia" | "qwen") {
            return resp.json::<Value>().await.map_err(|e| e.to_string());
        }
        let max_bytes = if provider == "qwen" { 64 * 1024 } else { 2_000_000 };
        let mut resp = resp;
        let mut body = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
            if body.len().saturating_add(chunk.len()) > max_bytes {
                return Err("Provider response exceeded size limit".into());
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice::<Value>(&body).map_err(|e| e.to_string())
    };
    let json = tokio::select! {
        biased;
        _ = cancel.notified() => {
            gates.record_at(provider, gen, GateOutcome::Cancelled, Instant::now());
            return Err(ProviderError::Cancelled);
        }
        parsed = read_json => {
            match parsed {
                Ok(v) => v,
                Err(e) => {
                    gates.record_at(provider, gen, GateOutcome::TransientError, Instant::now());
                    return Err(ProviderError::Transient(e.to_string()));
                }
            }
        }
    };
    if provider == "wikimedia" {
        if let Some(error) = json.get("error") {
            let code = error.get("code").and_then(Value::as_str).unwrap_or("unknown");
            let delay = wiki_retry_after.unwrap_or_default().max(Duration::from_secs(60));
            if matches!(code, "maxlag" | "ratelimited") {
                gates.record_at(provider, gen, GateOutcome::RetryLater(delay), Instant::now());
                return Err(ProviderError::RetryLater(delay));
            }
            gates.record_at(provider, gen, GateOutcome::TransientError, Instant::now());
            return Err(ProviderError::Transient(format!("Wikimedia API error: {code}")));
        }
    }
    if provider == "acoustid" && json.get("status").and_then(Value::as_str) == Some("error") {
        let err = parse_acoustid_error_json(reqwest::StatusCode::OK, &json.to_string());
        let outcome = match &err {
            ProviderError::RetryLater(delay) => GateOutcome::RetryLater(*delay),
            ProviderError::InvalidCredentials => GateOutcome::Cancelled,
            _ => GateOutcome::TransientError,
        };
        gates.record_at(provider, gen, outcome, Instant::now());
        return Err(err);
    }
    gates.record_at(provider, gen, GateOutcome::Success, Instant::now());
    Ok(json)
}

pub(super) async fn gated_get_json(
    client: &Client,
    gates: &GateRegistry,
    provider: &str,
    url: &str,
    query: &[(&str, String)],
    cancel: &Notify,
) -> Result<Value, ProviderError> {
    use sha2::{Digest,Sha256};
    let key=format!("{:x}",Sha256::digest(serde_json::to_vec(&(url,query)).unwrap_or_default()));
    if let Some(cached)=gates.cached_album_request(provider,&key)? {
        return cached.ok_or(ProviderError::NotFound);
    }
    let (gen, resp) =
        gated_send_request(gates, provider, client.get(url).query(query), cancel).await?;
    if let Some(err) = handle_common_http_status(gates, provider, gen, &resp) {
        if err==ProviderError::NotFound {gates.checkpoint_album_request(provider,&key,None)?;}
        return Err(err);
    }
    let status = resp.status();
    if !status.is_success() {
        gates.record_at(provider, gen, GateOutcome::TransientError, Instant::now());
        return Err(ProviderError::Transient(format!("HTTP {status}")));
    }
    let value=read_gated_json_body(gates, provider, gen, resp, cancel).await?;
    gates.checkpoint_album_request(provider,&key,Some(&value))?;
    Ok(value)
}

pub(super) async fn gated_model_json(client: &Client, gates: &GateRegistry, url: &str,
    token: &str, body: &Value, cancel: &Notify) -> Result<Value, ProviderError> {
    let provider = "qwen";
    let (gen, resp) = gated_send_request(gates, provider, client.post(url).bearer_auth(token).json(body), cancel).await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        let delay = Duration::from_secs(300);
        gates.record_at(provider, gen, GateOutcome::RetryLater(delay), Instant::now());
        return Err(ProviderError::RetryLater(delay));
    }
    if let Some(err) = handle_common_http_status(gates, provider, gen, &resp) { return Err(err); }
    if !resp.status().is_success() {
        gates.record_at(provider, gen, GateOutcome::TransientError, Instant::now());
        return Err(ProviderError::Transient(format!("Qwen HTTP {}", resp.status())));
    }
    read_gated_json_body(gates, provider, gen, resp, cancel).await
}

async fn gated_post_form_json(
    client: &Client,
    gates: &GateRegistry,
    provider: &str,
    url: &str,
    form_body: String,
    cancel: &Notify,
) -> Result<Value, ProviderError> {
    let req = client
        .post(url)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form_body);
    let (gen, resp) = gated_send_request(gates, provider, req, cancel).await?;
    if let Some(err) = handle_common_http_status(gates, provider, gen, &resp) {
        return Err(err);
    }
    let status = resp.status();
    if !status.is_success() {
        let body_text = if resp
            .content_length()
            .is_some_and(|len| len as usize > MAX_ERROR_BODY_BYTES)
        {
            String::new()
        } else {
            tokio::select! {
                biased;
                _ = cancel.notified() => {
                    gates.record_at(provider, gen, GateOutcome::Cancelled, Instant::now());
                    return Err(ProviderError::Cancelled);
                }
                raw = resp.bytes() => {
                    match raw {
                        Ok(bytes) => {
                            let bounded = &bytes[..bytes.len().min(MAX_ERROR_BODY_BYTES)];
                            String::from_utf8_lossy(bounded).into_owned()
                        }
                        Err(_) => String::new(),
                    }
                }
            }
        };
        let err = parse_acoustid_error_json(status, &body_text);
        if let ProviderError::RetryLater(delay) = &err {
            gates.record_at(provider, gen, GateOutcome::RetryLater(*delay), Instant::now());
        } else if err == ProviderError::InvalidCredentials {
            gates.record_at(provider, gen, GateOutcome::Cancelled, Instant::now());
        } else {
            gates.record_at(provider, gen, GateOutcome::TransientError, Instant::now());
        }
        return Err(err);
    }
    read_gated_json_body(gates, provider, gen, resp, cancel).await
}

pub(super) async fn gated_get_bytes(
    client: &Client,
    gates: &GateRegistry,
    provider: &str,
    url: &str,
    cancel: &Notify,
) -> Result<Vec<u8>, ProviderError> {
    let (gen, mut resp) = gated_send_request(gates, provider, client.get(url), cancel).await?;

    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
        gates.record_at(provider, gen, GateOutcome::NotFound, Instant::now());
        return Err(ProviderError::NotFound);
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || status == reqwest::StatusCode::SERVICE_UNAVAILABLE
    {
        let delay = parse_retry_after(resp.headers()).unwrap_or(Duration::from_secs(60));
        let reason = if status == reqwest::StatusCode::SERVICE_UNAVAILABLE {"service_unavailable"} else {"rate_limited"};
        gates.record_at(provider, gen, GateOutcome::Restricted(delay,reason), Instant::now());
        return Err(ProviderError::RetryLater(delay));
    }
    if !status.is_success() {
        gates.record_at(provider, gen, GateOutcome::TransientError, Instant::now());
        return Err(ProviderError::Transient(format!("HTTP {status}")));
    }
    if let Some(len) = resp.content_length() {
        if len as usize > MAX_IMAGE_BYTES {
            gates.record_at(provider, gen, GateOutcome::NotFound, Instant::now());
            return Err(ProviderError::NotFound);
        }
    }

    let mut bytes = Vec::new();
    let cancelled = cancel.notified();
    tokio::pin!(cancelled);
    cancelled.as_mut().enable();
    loop {
        let chunk = tokio::select! {
            biased;
            _ = &mut cancelled => {
                gates.record_at(provider, gen, GateOutcome::Cancelled, Instant::now());
                return Err(ProviderError::Cancelled);
            }
            result = resp.chunk() => match result {
                Ok(chunk) => chunk,
                Err(e) => {
                    gates.record_at(provider, gen, GateOutcome::TransientError, Instant::now());
                    return Err(ProviderError::Transient(e.to_string()));
                }
            }
        };
        let Some(chunk) = chunk else { break; };
        if bytes.len().saturating_add(chunk.len()) > MAX_IMAGE_BYTES {
            gates.record_at(provider, gen, GateOutcome::NotFound, Instant::now());
            return Err(ProviderError::NotFound);
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        gates.record_at(provider, gen, GateOutcome::NotFound, Instant::now());
        return Err(ProviderError::NotFound);
    }
    gates.record_at(provider, gen, GateOutcome::Success, Instant::now());
    Ok(bytes)
}

fn escape_lucene(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        if matches!(
            ch,
            '+' | '-' | '&' | '|' | '!' | '(' | ')' | '{' | '}' | '[' | ']' | '^' | '"' | '~' | '*' | '?' | ':' | '\\' | '/'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn parse_year(date_str: Option<&str>) -> Option<i32> {
    let raw = date_str?.trim();
    if raw.len() < 4 {
        return None;
    }
    let y: i32 = raw[..4].parse().ok()?;
    (1889..=2100).contains(&y).then_some(y)
}

pub(crate) fn parse_mb_structured_credits(
    credits: Option<&Value>,
) -> (String, Vec<StructuredArtistCredit>, bool) {
    parse_structured_credit_array(credits, true)
}

fn parse_structured_credit_array(
    credits: Option<&Value>,
    nested_artist_obj: bool,
) -> (String, Vec<StructuredArtistCredit>, bool) {
    let Some(arr) = credits.and_then(Value::as_array) else {
        return (String::new(), Vec::new(), false);
    };
    let mut joined = String::new();
    let mut structured = Vec::new();
    let mut is_va = false;
    let mut featured_from_here = false;
    for (idx, el) in arr.iter().enumerate() {
        let artist_obj = if nested_artist_obj {
            el.get("artist")
        } else {
            Some(el)
        };
        let mbid = artist_obj
            .and_then(|a| a.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if mbid.as_deref() == Some(VARIOUS_ARTISTS_MBID) {
            is_va = true;
        }
        let raw_name = el
            .get("name")
            .and_then(Value::as_str)
            .or_else(|| artist_obj.and_then(|a| a.get("name")).and_then(Value::as_str))
            .unwrap_or("");
        let raw_jp = el
            .get("joinphrase")
            .and_then(Value::as_str)
            .unwrap_or("");
        joined.push_str(raw_name);
        joined.push_str(raw_jp);

        let trimmed_name = raw_name.trim();
        if !trimmed_name.is_empty() {
            let sort_name = artist_obj
                .and_then(|a| a.get("sort-name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let role = if featured_from_here {
                "Featured"
            } else {
                "Primary"
            };
            structured.push(StructuredArtistCredit {
                name: trimmed_name.to_string(),
                sort_name,
                mbid,
                apple_artist_id: None,
                role: role.to_string(),
                join_phrase: raw_jp.to_string(),
                order: idx as u32,
            });
        }

        let jp_lower = raw_jp.to_ascii_lowercase();
        if jp_lower.contains("feat") || jp_lower.contains("ft.") || jp_lower.contains("with") {
            featured_from_here = true;
        }
    }
    if is_va {
        return ("Various Artists".to_string(), Vec::new(), true);
    }
    (joined.trim().to_string(), structured, false)
}

fn parse_mb_artist_credits(credits: Option<&Value>) -> (String, bool) {
    let (joined, _, is_va) = parse_mb_structured_credits(credits);
    (joined, is_va)
}

pub(crate) fn parse_mb_release(release: &Value) -> Option<CandidateAlbum> {
    let mbid = release.get("id").and_then(Value::as_str)?.to_string();
    let album = release.get("title").and_then(Value::as_str)?.trim().to_string();
    if album.is_empty() {
        return None;
    }
    let (mut artist, is_va) = parse_mb_artist_credits(release.get("artist-credit"));
    if artist.is_empty() && is_va {
        artist = "Various Artists".to_string();
    }

    let rg = release.get("release-group");
    let original_year = parse_year(rg.and_then(|g| g.get("first-release-date")).and_then(Value::as_str));
    let year = parse_year(release.get("date").and_then(Value::as_str)).or(original_year);

    let genre = release
        .get("genres")
        .and_then(Value::as_array)
        .or_else(|| rg.and_then(|g| g.get("genres")).and_then(Value::as_array))
        .and_then(|arr| arr.first())
        .and_then(|g| g.get("name"))
        .and_then(Value::as_str)
        .map(str::to_string);

    let media = release.get("media").and_then(Value::as_array)?;
    let mediums = media.len().max(1) as u32;
    let mut tracks = Vec::new();
    let mut global_idx = 0u32;
    let release_artist_norm = crate::db::DbOperations::normalize_artist_alias(&artist);

    for (m_idx, medium) in media.iter().enumerate() {
        let disc_num = medium
            .get("position")
            .and_then(Value::as_u64)
            .map(|n| n as u32)
            .unwrap_or((m_idx + 1) as u32);
        let Some(m_tracks) = medium.get("tracks").and_then(Value::as_array) else {
            continue;
        };
        for (t_idx, trk) in m_tracks.iter().enumerate() {
            let rec = trk.get("recording");
            let is_video = rec
                .and_then(|r| r.get("video"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if is_video {
                continue;
            }
            let title = trk
                .get("title")
                .and_then(Value::as_str)
                .or_else(|| rec.and_then(|r| r.get("title")).and_then(Value::as_str))
                .unwrap_or("")
                .trim()
                .to_string();
            if title.is_empty() || title == "[data track]" {
                continue;
            }
            let (mut trk_artist, mut structured_credits, mut trk_is_va, mut source_prov) =
                match trk.get("artist-credit") {
                    Some(ac) => {
                        let (name, sc, va) = parse_mb_structured_credits(Some(ac));
                        (name, sc, va, CreditProvenance::ExplicitTrack)
                    }
                    None => (String::new(), Vec::new(), false, CreditProvenance::Missing),
                };
            if trk_artist.is_empty() && !trk_is_va {
                if let Some(rec_ac) = rec.and_then(|r| r.get("artist-credit")) {
                    let (name, sc, va) = parse_mb_structured_credits(Some(rec_ac));
                    trk_artist = name;
                    structured_credits = sc;
                    trk_is_va = va;
                    source_prov = CreditProvenance::ExplicitRecording;
                }
            }
            let (effective_artist, artist_provenance, inferred_release_artist, structured_credits) =
                if trk_is_va || is_missing_track_artist(&trk_artist) {
                    let inferred = (!artist.is_empty() && !is_va).then(|| artist.clone());
                    let prov = if is_va || artist.is_empty() {
                        CreditProvenance::Missing
                    } else {
                        CreditProvenance::ReleaseInferred
                    };
                    (String::new(), prov, inferred, Vec::new())
                } else {
                    let same_as_release = !is_va
                        && !artist.is_empty()
                        && crate::db::DbOperations::normalize_artist_alias(&trk_artist)
                            == release_artist_norm;
                    let prov = if same_as_release {
                        CreditProvenance::ExplicitSameAsRelease
                    } else {
                        source_prov
                    };
                    (trk_artist, prov, None, structured_credits)
                };
            let length_ms = trk
                .get("length")
                .and_then(Value::as_f64)
                .or_else(|| rec.and_then(|r| r.get("length")).and_then(Value::as_f64));
            global_idx += 1;
            let medium_index = trk
                .get("position")
                .and_then(Value::as_u64)
                .map(|n| n as u32)
                .unwrap_or((t_idx + 1) as u32);
            tracks.push(CandidateTrack {
                track_id: rec.and_then(|r| r.get("id")).and_then(Value::as_str).map(str::to_string),
                title,
                artist: effective_artist,
                index: global_idx,
                medium_index,
                medium: disc_num,
                duration_secs: length_ms.map(|ms| ms / 1000.0),
                artist_provenance,
                inferred_release_artist,
                structured_credits,
            });
        }
    }

    if tracks.is_empty() {
        return None;
    }

    let has_caa_front = release
        .get("cover-art-archive")
        .and_then(|c| c.get("front"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let artwork_url = has_caa_front.then(|| format!("https://coverartarchive.org/release/{mbid}/front-1200"));

    Some(CandidateAlbum {
        provider: "musicbrainz".to_string(),
        external_release_id: mbid,
        album,
        artist,
        is_va,
        year,
        original_year,
        mediums,
        composer: None,
        genre,
        artwork_url,
        tracks,
    })
}

pub(crate) fn parse_mb_recording(rec: &Value) -> Option<RecordingCandidate> {
    if rec.get("video").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let recording_id = rec.get("id").and_then(Value::as_str)?.trim().to_string();
    let title = rec.get("title").and_then(Value::as_str)?.trim().to_string();
    if recording_id.is_empty() || title.is_empty() {
        return None;
    }
    let (joined_artist, structured_credits, is_va) =
        parse_mb_structured_credits(rec.get("artist-credit"));
    let (artist, artist_provenance, structured_credits) =
        if is_va || is_missing_track_artist(&joined_artist) {
            (String::new(), CreditProvenance::Missing, Vec::new())
        } else {
            (
                joined_artist,
                CreditProvenance::ExplicitRecording,
                structured_credits,
            )
        };
    let duration_secs = rec
        .get("length")
        .and_then(Value::as_f64)
        .filter(|&ms| ms > 0.0)
        .map(|ms| ms / 1000.0);
    let mut release_titles = Vec::new();
    if let Some(releases) = rec.get("releases").and_then(Value::as_array) {
        for rel in releases {
            if let Some(rt) = rel
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if !release_titles.iter().any(|existing: &String| existing == rt) {
                    release_titles.push(rt.to_string());
                }
            }
        }
    }
    let score = rec
        .get("score")
        .and_then(Value::as_u64)
        .map(|s| s.min(100) as u8)
        .unwrap_or(100);
    Some(RecordingCandidate {
        provider: "musicbrainz".to_string(),
        recording_id,
        title,
        artist,
        artist_provenance,
        structured_credits,
        duration_secs,
        release_titles,
        score,
    })
}

pub(crate) fn parse_mb_recording_search(json: &Value) -> Vec<RecordingCandidate> {
    json.get("recordings")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(parse_mb_recording).collect())
        .unwrap_or_default()
}

pub struct MusicBrainzProvider {
    client: Client,
    gates: Arc<GateRegistry>,
}

impl MusicBrainzProvider {
    pub fn new(gates: Arc<GateRegistry>) -> Self {
        Self {
            client: build_http_client(),
            gates,
        }
    }

    pub async fn lookup_recording_by_id(
        &self,
        mbid: &str,
        cancel: &Notify,
    ) -> Result<Option<RecordingCandidate>, ProviderError> {
        let trimmed = mbid.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let url = format!("https://musicbrainz.org/ws/2/recording/{trimmed}");
        let query = vec![
            ("fmt", "json".to_string()),
            ("inc", "artist-credits+releases".to_string()),
        ];
        match gated_get_json(&self.client, &self.gates, "musicbrainz", &url, &query, cancel).await {
            Ok(v) => Ok(parse_mb_recording(&v)),
            Err(ProviderError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn search_recordings_by_evidence(
        &self,
        track_title: &str,
        album_hint: Option<&str>,
        artist_or_composer_hint: Option<&str>,
        _duration_secs: f64,
        cancel: &Notify,
    ) -> Result<Vec<RecordingCandidate>, ProviderError> {
        let clean_title = track_title.trim();
        if clean_title.is_empty() || is_placeholder_value(clean_title) {
            return Ok(Vec::new());
        }

        let clean_album = album_hint
            .map(str::trim)
            .filter(|s| !s.is_empty() && !is_placeholder_value(s))
            .map(|alb| {
                let (cleaned, _, _) = super::matcher::clean_folder_album_title(alb);
                if cleaned.is_empty() {
                    alb.to_string()
                } else {
                    cleaned
                }
            });

        let primary_query = if let Some(ref alb) = clean_album {
            format!(
                "recording:\"{}\" AND release:\"{}\"",
                escape_lucene(clean_title),
                escape_lucene(alb)
            )
        } else if let Some(art) = artist_or_composer_hint
            .map(str::trim)
            .filter(|s| !s.is_empty() && !is_placeholder_value(s) && !is_va_artist(s))
        {
            format!(
                "recording:\"{}\" AND artist:\"{}\"",
                escape_lucene(clean_title),
                escape_lucene(art)
            )
        } else {
            format!("recording:\"{}\"", escape_lucene(clean_title))
        };

        let mut results = match gated_get_json(
            &self.client,
            &self.gates,
            "musicbrainz",
            "https://musicbrainz.org/ws/2/recording",
            &[
                ("query", primary_query),
                ("limit", "8".to_string()),
                ("fmt", "json".to_string()),
            ],
            cancel,
        )
        .await
        {
            Ok(v) => parse_mb_recording_search(&v),
            Err(ProviderError::NotFound) => Vec::new(),
            Err(e) => return Err(e),
        };

        if results.is_empty() && clean_album.is_some() {
            let fallback_query = format!("recording:\"{}\"", escape_lucene(clean_title));
            results = match gated_get_json(
                &self.client,
                &self.gates,
                "musicbrainz",
                "https://musicbrainz.org/ws/2/recording",
                &[
                    ("query", fallback_query),
                    ("limit", "8".to_string()),
                    ("fmt", "json".to_string()),
                ],
                cancel,
            )
            .await
            {
                Ok(v) => parse_mb_recording_search(&v),
                Err(ProviderError::NotFound) => Vec::new(),
                Err(e) => return Err(e),
            };
        }

        Ok(results)
    }

    async fn hydrate_release(
        &self,
        mbid: &str,
        cancel: &Notify,
    ) -> Result<Option<CandidateAlbum>, ProviderError> {
        let url = format!("https://musicbrainz.org/ws/2/release/{mbid}");
        let query = vec![
            ("fmt", "json".to_string()),
            (
                "inc",
                "artists+media+recordings+release-groups+artist-credits+aliases+genres+tags".to_string(),
            ),
        ];
        match gated_get_json(&self.client, &self.gates, "musicbrainz", &url, &query, cancel).await {
            Ok(v) => Ok(parse_mb_release(&v)),
            Err(ProviderError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

fn sanitize_smb_separator_chars(input: &str) -> String {
    input
        .chars()
        .map(|c| {
            if ('\u{f020}'..='\u{f029}').contains(&c) {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn clean_query_title_and_artist(local: &LocalAlbum) -> (String, Option<String>) {
    let sanitized_title = sanitize_smb_separator_chars(&local.title);
    let query_title = clean_folder_album_title(&sanitized_title).0;
    let sanitized_artist = sanitize_smb_separator_chars(&local.artist);
    let query_artist = if is_placeholder_value(&sanitized_artist)
        || is_va_artist(&sanitized_artist)
        || is_defective_copied_artist(&sanitized_artist, &query_title, None)
    {
        None
    } else {
        Some(sanitized_artist)
    };
    (query_title, query_artist)
}

fn wants_karaoke_or_instrumental(query_title: &str) -> bool {
    let lower = query_title.to_ascii_lowercase();
    lower.contains("karaoke") || lower.contains("instrumental")
}

fn is_karaoke_or_instrumental_candidate(title: &str, disambiguation: Option<&str>) -> bool {
    let t = title.to_ascii_lowercase();
    if t.contains("karaoke") || t.contains("instrumental") {
        return true;
    }
    disambiguation.is_some_and(|d| {
        let dl = d.to_ascii_lowercase();
        dl.contains("karaoke") || dl.contains("instrumental")
    })
}

impl MetadataProvider for MusicBrainzProvider {
    fn fingerprint_only(&self) -> bool { true }
    fn supports_recording_id_lookup(&self) -> bool { true }
    fn supports_recording_search(&self) -> bool { true }
    fn name(&self) -> &'static str {
        "musicbrainz"
    }

    fn lookup_album<'a>(
        &'a self,
        local: &'a LocalAlbum,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        Box::pin(async move {
            let mut release_ids: Vec<String> = Vec::new();
            let mut seen = HashSet::new();
            let (query_title, query_artist) = clean_query_title_and_artist(local);
            let allow_karaoke = wants_karaoke_or_instrumental(&query_title);

            // 1. Structured Lucene album/artist search (or recording search if album title missing)
            let lucene = if !is_placeholder_value(&query_title) {
                let rel_q = format!("release:\"{}\"", escape_lucene(query_title.trim()));
                if local.is_compilation || is_va_artist(&local.artist) {
                    format!("{rel_q} AND arid:{VARIOUS_ARTISTS_MBID}")
                } else if let Some(ref artist) = query_artist {
                    format!("{rel_q} AND artist:\"{}\"", escape_lucene(artist.trim()))
                } else {
                    format!("{rel_q} AND tracks:{}", local.tracks.len())
                }
            } else if let Some(first) = local.tracks.iter().find(|t| !is_placeholder_value(&t.title)) {
                let rec_q = format!("recording:\"{}\"", escape_lucene(first.title.trim()));
                if !is_placeholder_value(&first.artist) {
                    format!("{rec_q} AND artist:\"{}\"", escape_lucene(first.artist.trim()))
                } else {
                    rec_q
                }
            } else {
                return Ok(Vec::new());
            };

            let search_json = gated_get_json(
                &self.client,
                &self.gates,
                "musicbrainz",
                "https://musicbrainz.org/ws/2/release",
                &[
                    ("query", lucene),
                    ("limit", "6".to_string()),
                    ("fmt", "json".to_string()),
                ],
                cancel,
            )
            .await?;

            if let Some(releases) = search_json.get("releases").and_then(Value::as_array) {
                let mut ranked: Vec<(i64, String)> = releases
                    .iter()
                    .filter_map(|r| {
                        let id = r.get("id").and_then(Value::as_str)?.to_string();
                        let trk_cnt = r
                            .get("track-count")
                            .and_then(Value::as_u64)
                            .unwrap_or(0) as i64;
                        let score = r.get("score").and_then(Value::as_i64).unwrap_or(0);
                        let rtitle = r.get("title").and_then(Value::as_str).unwrap_or("");
                        let disambig = r.get("disambiguation").and_then(Value::as_str);
                        let karaoke_pen = if !allow_karaoke
                            && is_karaoke_or_instrumental_candidate(rtitle, disambig)
                        {
                            250
                        } else {
                            0
                        };
                        let count_diff = (trk_cnt - local.tracks.len() as i64).abs();
                        Some((count_diff * 100 - score + karaoke_pen, id))
                    })
                    .collect();
                ranked.sort_by_key(|(k, _)| *k);
                for (_, id) in ranked.into_iter().take(if self.gates.is_quick_pass() { 2 } else { 3 }) {
                    if seen.insert(id.clone()) {
                        release_ids.push(id);
                    }
                }
            }

            let mut out = Vec::new();
            for mbid in release_ids {
                if let Some(cand) = self.hydrate_release(&mbid, cancel).await? {
                    out.push(cand);
                }
            }

            // Fallback query: if primary exact quoted query missed (e.g., transliteration variants like
            // "Vayadhinilae" vs "Vayathinile" or folder-only title without clean artist), retry relaxed title-only Lucene query.
            let needs_fallback = !self.gates.is_quick_pass() && !is_placeholder_value(&query_title)
                && (out.is_empty()
                    || (local.folder_evidence_mode
                        && out
                            .iter()
                            .all(|c| flexible_text_dist(&query_title, &c.album) > 0.35)));
            if needs_fallback {
                let relaxed_query = format!(
                    "release:({})",
                    query_title
                        .split(|c: char| !c.is_alphanumeric())
                        .filter(|w| !w.is_empty())
                        .map(escape_lucene)
                        .collect::<Vec<_>>()
                        .join(" ")
                );
                if relaxed_query != "release:()" {
                    let fallback_json = match gated_get_json(
                        &self.client,
                        &self.gates,
                        "musicbrainz",
                        "https://musicbrainz.org/ws/2/release",
                        &[
                            ("query", relaxed_query),
                            ("limit", "10".to_string()),
                            ("fmt", "json".to_string()),
                        ],
                        cancel,
                    )
                    .await
                    {
                        Ok(v) => Some(v),
                        Err(ProviderError::NotFound) => None,
                        Err(e) => return Err(e),
                    };
                    if let Some(fallback_json) = fallback_json {
                        let mut fallback_ids = Vec::new();
                        if let Some(releases) = fallback_json.get("releases").and_then(Value::as_array) {
                            let mut ranked: Vec<(i64, String)> = releases
                                .iter()
                                .filter_map(|r| {
                                    let id = r.get("id").and_then(Value::as_str)?.to_string();
                                    let rtitle = r.get("title").and_then(Value::as_str).unwrap_or("");
                                    let disambig = r.get("disambiguation").and_then(Value::as_str);
                                    let trk_cnt = r
                                        .get("track-count")
                                        .and_then(Value::as_u64)
                                        .unwrap_or(0) as i64;
                                    let count_diff = (trk_cnt - local.tracks.len() as i64).abs();
                                    let title_pen =
                                        (flexible_text_dist(&query_title, rtitle) * 100.0) as i64;
                                    let karaoke_pen = if !allow_karaoke
                                        && is_karaoke_or_instrumental_candidate(rtitle, disambig)
                                    {
                                        250
                                    } else {
                                        0
                                    };
                                    Some((count_diff * 50 + title_pen + karaoke_pen, id))
                                })
                                .collect();
                            ranked.sort_by_key(|(k, _)| *k);
                            for (_, id) in ranked.into_iter().take(3) {
                                if seen.insert(id.clone()) {
                                    fallback_ids.push(id);
                                }
                            }
                        }
                        for mbid in fallback_ids {
                            if let Some(cand) = self.hydrate_release(&mbid, cancel).await? {
                                out.push(cand);
                            }
                        }
                    }
                }
            }

            // Track-filename song search fallback for folder_evidence mode when album queries miss
            let needs_song_fallback = !self.gates.is_quick_pass() && local.folder_evidence_mode
                && (out.is_empty()
                    || (!is_placeholder_value(&local.title)
                        && out
                            .iter()
                            .all(|c| flexible_text_dist(&local.title, &c.album) > 0.30)));
            if needs_song_fallback {
                let mut probe_titles: Vec<String> = local
                    .tracks
                    .iter()
                    .map(|t| t.title.trim())
                    .filter(|t| !is_placeholder_value(t) && t.len() >= 4)
                    .map(str::to_string)
                    .collect();
                probe_titles.truncate(2);
                let mut song_ids = Vec::new();
                for ttitle in probe_titles {
                    let rec_q = format!("recording:\"{}\"", escape_lucene(&ttitle));
                    let rec_json = match gated_get_json(
                        &self.client,
                        &self.gates,
                        "musicbrainz",
                        "https://musicbrainz.org/ws/2/release",
                        &[
                            ("query", rec_q),
                            ("limit", "6".to_string()),
                            ("fmt", "json".to_string()),
                        ],
                        cancel,
                    )
                    .await
                    {
                        Ok(v) => Some(v),
                        Err(ProviderError::NotFound) => None,
                        Err(e) => return Err(e),
                    };
                    if let Some(rec_json) = rec_json {
                        if let Some(releases) = rec_json.get("releases").and_then(Value::as_array) {
                            let mut ranked: Vec<(i64, String)> = releases
                                .iter()
                                .filter_map(|r| {
                                    let id = r.get("id").and_then(Value::as_str)?.to_string();
                                    let rtitle = r.get("title").and_then(Value::as_str).unwrap_or("");
                                    let trk_cnt = r.get("track-count").and_then(Value::as_u64).unwrap_or(0) as i64;
                                    let count_diff = (trk_cnt - local.tracks.len() as i64).abs();
                                    let title_pen = (flexible_text_dist(&local.title, rtitle) * 100.0) as i64;
                                    Some((count_diff * 40 + title_pen, id))
                                })
                                .collect();
                            ranked.sort_by_key(|(k, _)| *k);
                            for (_, id) in ranked.into_iter().take(2) {
                                if seen.insert(id.clone()) {
                                    song_ids.push(id);
                                }
                            }
                        }
                    }
                    if song_ids.len() >= 2 {
                        break;
                    }
                }
                for mbid in song_ids.into_iter().take(2) {
                    if let Some(cand) = self.hydrate_release(&mbid, cancel).await? {
                        out.push(cand);
                    }
                }
            }
            Ok(out)
        })
    }

    fn lookup_recording_by_id<'a>(
        &'a self,
        mbid: &'a str,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Option<RecordingCandidate>, ProviderError>> {
        Box::pin(async move { MusicBrainzProvider::lookup_recording_by_id(self, mbid, cancel).await })
    }

    fn search_recordings_by_evidence<'a>(
        &'a self,
        track_title: &'a str,
        album_hint: Option<&'a str>,
        artist_or_composer_hint: Option<&'a str>,
        duration_secs: f64,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<RecordingCandidate>, ProviderError>> {
        Box::pin(async move {
            MusicBrainzProvider::search_recordings_by_evidence(
                self,
                track_title,
                album_hint,
                artist_or_composer_hint,
                duration_secs,
                cancel,
            )
            .await
        })
    }
}

pub struct AppleMusicProvider {
    client: Client,
    gates: Arc<GateRegistry>,
}

pub(crate) fn parse_apple_collection_response(collection_id: i64, json: &Value) -> Option<CandidateAlbum> {
    let results = json.get("results").and_then(Value::as_array)?;
    let col = results.iter().find(|r| {
        r.get("wrapperType").and_then(Value::as_str) == Some("collection")
    })?;

    let album = col
        .get("collectionName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let artist = col
        .get("artistName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if album.is_empty() {
        return None;
    }
    let year = parse_year(col.get("releaseDate").and_then(Value::as_str));
    let genre = col
        .get("primaryGenreName")
        .and_then(Value::as_str)
        .map(str::to_string);
    let artwork_url = col
        .get("artworkUrl100")
        .and_then(Value::as_str)
        .map(|u| u.replace("100x100bb.jpg", "1200x1200bb.jpg"));
    let is_va = is_va_artist(&artist)
        || col.get("collectionType").and_then(Value::as_str) == Some("Compilation")
            && artist.eq_ignore_ascii_case("Various Artists");
    let release_artist_norm = crate::db::DbOperations::normalize_artist_alias(&artist);

    let mut tracks = Vec::new();
    let mut max_disc = 1u32;
    let mut idx = 0u32;
    for item in results {
        if item.get("wrapperType").and_then(Value::as_str) != Some("track") {
            continue;
        }
        let title = item
            .get("trackName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }
        idx += 1;
        let raw_trk_artist = item
            .get("artistName")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let (trk_artist, artist_provenance, inferred_release_artist, structured_credits) =
            if is_missing_track_artist(raw_trk_artist) {
                let inferred = (!artist.is_empty() && !is_va).then(|| artist.clone());
                let prov = if is_va || artist.is_empty() {
                    CreditProvenance::Missing
                } else {
                    CreditProvenance::ReleaseInferred
                };
                (String::new(), prov, inferred, Vec::new())
            } else {
                let apple_artist_id = item
                    .get("artistId")
                    .and_then(Value::as_i64)
                    .map(|id| id.to_string());
                let same_as_release = !is_va
                    && !artist.is_empty()
                    && crate::db::DbOperations::normalize_artist_alias(raw_trk_artist)
                        == release_artist_norm;
                let prov = if same_as_release {
                    CreditProvenance::ExplicitSameAsRelease
                } else {
                    CreditProvenance::ExplicitTrack
                };
                let sc = vec![StructuredArtistCredit {
                    name: raw_trk_artist.to_string(),
                    sort_name: None,
                    mbid: None,
                    apple_artist_id,
                    role: "Primary".to_string(),
                    join_phrase: String::new(),
                    order: 0,
                }];
                (raw_trk_artist.to_string(), prov, None, sc)
            };
        let disc = item
            .get("discNumber")
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32;
        max_disc = max_disc.max(disc);
        let trk_num = item
            .get("trackNumber")
            .and_then(Value::as_u64)
            .unwrap_or(idx as u64) as u32;
        let dur = item
            .get("trackTimeMillis")
            .and_then(Value::as_f64)
            .map(|ms| ms / 1000.0);
        tracks.push(CandidateTrack {
            track_id: item
                .get("trackId")
                .and_then(Value::as_i64)
                .map(|id| id.to_string()),
            title,
            artist: trk_artist,
            index: idx,
            medium_index: trk_num,
            medium: disc,
            duration_secs: dur,
            artist_provenance,
            inferred_release_artist,
            structured_credits,
        });
    }
    if tracks.is_empty() {
        return None;
    }
    Some(CandidateAlbum {
        provider: "apple_music".to_string(),
        external_release_id: collection_id.to_string(),
        album,
        artist: if artist.is_empty() {
            "Various Artists".to_string()
        } else {
            artist
        },
        is_va,
        year,
        original_year: year,
        mediums: max_disc,
        composer: None,
        genre,
        artwork_url,
        tracks,
    })
}

impl AppleMusicProvider {
    pub fn new(gates: Arc<GateRegistry>) -> Self {
        Self {
            client: build_http_client(),
            gates,
        }
    }

    async fn lookup_collection(
        &self,
        collection_id: i64,
        cancel: &Notify,
    ) -> Result<Option<CandidateAlbum>, ProviderError> {
        let json = gated_get_json(
            &self.client,
            &self.gates,
            "apple_music",
            "https://itunes.apple.com/lookup",
            &[
                ("id", collection_id.to_string()),
                ("entity", "song".to_string()),
            ],
            cancel,
        )
        .await;
        match json {
            Ok(json)=>Ok(parse_apple_collection_response(collection_id, &json)),
            Err(ProviderError::NotFound)=>Ok(None),
            Err(error)=>Err(error),
        }
    }
}

/// Parse explicit track credits only, never infer a singer from the album.
fn parse_apple_recordings(json: &Value) -> Vec<RecordingCandidate> {
    let mut seen = HashSet::new();
    json.get("results").and_then(Value::as_array).into_iter().flatten().filter_map(|row| {
        if row.get("wrapperType")?.as_str()? != "track" || row.get("kind")?.as_str()? != "song" { return None; }
        let recording_id = row.get("trackId")?.as_i64()?.to_string();
        let title = row.get("trackName")?.as_str()?.trim().to_string();
        let artist = row.get("artistName")?.as_str()?.trim().to_string();
        let release = row.get("collectionName")?.as_str()?.trim().to_string();
        let duration = row.get("trackTimeMillis")?.as_u64()? as f64 / 1000.0;
        if is_placeholder_value(&title) || is_missing_track_artist(&artist) || is_placeholder_value(&release) || duration <= 0.0 { return None; }
        if !seen.insert(recording_id.clone()) { return None; }
        Some(RecordingCandidate {
            provider: "apple_music".into(), recording_id, title, artist,
            artist_provenance: CreditProvenance::ExplicitTrack,
            structured_credits: Vec::new(), duration_secs: Some(duration),
            release_titles: vec![release], score: 90,
        })
    }).collect()
}

impl MetadataProvider for AppleMusicProvider {
    fn supports_recording_search(&self) -> bool { true }

    fn search_recordings_by_evidence<'a>(
        &'a self, track_title: &'a str, album_hint: Option<&'a str>,
        _artist_or_composer_hint: Option<&'a str>, _duration_secs: f64, cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<RecordingCandidate>, ProviderError>> {
        Box::pin(async move {
            let term = match album_hint {
                Some(album) => format!("{} {}", track_title.trim(), album.trim()),
                None => track_title.trim().to_string(),
            };
            let json = gated_get_json(&self.client, &self.gates, "apple_music", "https://itunes.apple.com/search",
                &[("term",term),("entity","song".into()),("limit","20".into())], cancel).await?;
            Ok(parse_apple_recordings(&json))
        })
    }

    fn name(&self) -> &'static str {
        "apple_music"
    }

    fn lookup_album<'a>(
        &'a self,
        local: &'a LocalAlbum,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        Box::pin(async move {
            let (query_title, query_artist) = clean_query_title_and_artist(local);
            let allow_karaoke = wants_karaoke_or_instrumental(&query_title);
            let term = if !is_placeholder_value(&query_title) {
                if let Some(ref artist) = query_artist {
                    format!("{} {}", query_title.trim(), artist.trim())
                } else {
                    query_title.trim().to_string()
                }
            } else if let Some(first) = local.tracks.iter().find(|t| !is_placeholder_value(&t.title)) {
                if !is_placeholder_value(&first.artist) {
                    format!("{} {}", first.title.trim(), first.artist.trim())
                } else {
                    first.title.trim().to_string()
                }
            } else {
                return Ok(Vec::new());
            };

            let entity = if is_placeholder_value(&query_title) {
                "song"
            } else {
                "album"
            };
            let json = gated_get_json(
                &self.client,
                &self.gates,
                "apple_music",
                "https://itunes.apple.com/search",
                &[
                    ("term", term),
                    ("entity", entity.to_string()),
                    ("limit", "6".to_string()),
                ],
                cancel,
            )
            .await?;

            let mut collection_ids = Vec::new();
            let mut seen = HashSet::new();
            if let Some(results) = json.get("results").and_then(Value::as_array) {
                let mut scored: Vec<(f64, i64)> = results
                    .iter()
                    .filter_map(|r| {
                        let cid = r.get("collectionId").and_then(Value::as_i64)?;
                        let cname = r.get("collectionName").and_then(Value::as_str).unwrap_or("");
                        let trk_cnt = r.get("trackCount").and_then(Value::as_u64).unwrap_or(0) as isize;
                        let count_pen = (trk_cnt - local.tracks.len() as isize).abs() as f64;
                        let name_pen = if is_placeholder_value(&query_title) {
                            0.0
                        } else {
                            flexible_text_dist(&query_title, cname)
                        };
                        let karaoke_pen = if !allow_karaoke
                            && is_karaoke_or_instrumental_candidate(cname, None)
                        {
                            2.5
                        } else {
                            0.0
                        };
                        Some((count_pen * 0.5 + name_pen + karaoke_pen, cid))
                    })
                    .collect();
                scored.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                for (_, cid) in scored.into_iter().take(if self.gates.is_quick_pass() { 2 } else { 3 }) {
                    if seen.insert(cid) {
                        collection_ids.push(cid);
                    }
                }
            }

            let mut out = Vec::new();
            for cid in collection_ids {
                if let Some(cand) = self.lookup_collection(cid, cancel).await? {
                    out.push(cand);
                }
            }

            // Title-only fallback search when title+artist missed or produced weak phonetic matches
            let has_artist_in_primary = query_artist.is_some();
            let needs_fallback = !self.gates.is_quick_pass() && !is_placeholder_value(&query_title)
                && has_artist_in_primary
                && (out.is_empty()
                    || out
                        .iter()
                        .all(|c| flexible_text_dist(&query_title, &c.album) > 0.35));
            if needs_fallback {
                let fallback_json = match gated_get_json(
                    &self.client,
                    &self.gates,
                    "apple_music",
                    "https://itunes.apple.com/search",
                    &[
                        ("term", query_title.trim().to_string()),
                        ("entity", "album".to_string()),
                        ("limit", "10".to_string()),
                    ],
                    cancel,
                )
                .await
                {
                    Ok(v) => Some(v),
                    Err(ProviderError::NotFound) => None,
                    Err(e) => return Err(e),
                };
                if let Some(fallback_json) = fallback_json {
                    let mut fallback_ids = Vec::new();
                    if let Some(results) = fallback_json.get("results").and_then(Value::as_array) {
                        let mut scored: Vec<(f64, i64)> = results
                            .iter()
                            .filter_map(|r| {
                                let cid = r.get("collectionId").and_then(Value::as_i64)?;
                                let cname = r.get("collectionName").and_then(Value::as_str).unwrap_or("");
                                let trk_cnt = r.get("trackCount").and_then(Value::as_u64).unwrap_or(0) as isize;
                                let count_pen = (trk_cnt - local.tracks.len() as isize).abs() as f64;
                                let name_pen = flexible_text_dist(&query_title, cname);
                                let karaoke_pen = if !allow_karaoke
                                    && is_karaoke_or_instrumental_candidate(cname, None)
                                {
                                    2.5
                                } else {
                                    0.0
                                };
                                Some((count_pen * 0.5 + name_pen + karaoke_pen, cid))
                            })
                            .collect();
                        scored.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                        for (_, cid) in scored.into_iter().take(3) {
                            if seen.insert(cid) {
                                fallback_ids.push(cid);
                            }
                        }
                    }
                    for cid in fallback_ids {
                        if let Some(cand) = self.lookup_collection(cid, cancel).await? {
                            out.push(cand);
                        }
                    }
                }
            }

            // Track-filename song search fallback for folder_evidence mode (discovers soundtrack via hit track names)
            let needs_song_fallback = !self.gates.is_quick_pass() && local.folder_evidence_mode
                && (out.is_empty()
                    || (!is_placeholder_value(&local.title)
                        && out
                            .iter()
                            .all(|c| flexible_text_dist(&local.title, &c.album) > 0.30)));
            if needs_song_fallback {
                let mut probe_tracks: Vec<String> = local
                    .tracks
                    .iter()
                    .map(|t| t.title.trim())
                    .filter(|t| !is_placeholder_value(t) && t.len() >= 4)
                    .map(str::to_string)
                    .collect();
                probe_tracks.truncate(2);
                let mut song_cids = Vec::new();
                for ttitle in probe_tracks {
                    let song_term = if let Some(ref artist) = query_artist {
                        format!("{ttitle} {}", artist.trim())
                    } else {
                        ttitle
                    };
                    let sjson = match gated_get_json(
                        &self.client,
                        &self.gates,
                        "apple_music",
                        "https://itunes.apple.com/search",
                        &[
                            ("term", song_term),
                            ("entity", "song".to_string()),
                            ("limit", "8".to_string()),
                        ],
                        cancel,
                    )
                    .await
                    {
                        Ok(v) => Some(v),
                        Err(ProviderError::NotFound) => None,
                        Err(e) => return Err(e),
                    };
                    if let Some(sjson) = sjson {
                        if let Some(results) = sjson.get("results").and_then(Value::as_array) {
                            let mut scored: Vec<(f64, i64)> = results
                                .iter()
                                .filter_map(|r| {
                                    let cid = r.get("collectionId").and_then(Value::as_i64)?;
                                    let cname = r.get("collectionName").and_then(Value::as_str).unwrap_or("");
                                    let trk_cnt = r.get("trackCount").and_then(Value::as_u64).unwrap_or(0) as isize;
                                    let count_pen = (trk_cnt - local.tracks.len() as isize).abs() as f64;
                                    let name_pen = if is_placeholder_value(&local.title) {
                                        0.0
                                    } else {
                                        flexible_text_dist(&local.title, cname)
                                    };
                                    Some((name_pen * 3.0 + count_pen * 0.25, cid))
                                })
                                .collect();
                            scored.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                            for (_, cid) in scored.into_iter().take(2) {
                                if seen.insert(cid) {
                                    song_cids.push(cid);
                                }
                            }
                        }
                    }
                    if song_cids.len() >= 2 {
                        break;
                    }
                }
                for cid in song_cids.into_iter().take(2) {
                    if let Some(cand) = self.lookup_collection(cid, cancel).await? {
                        out.push(cand);
                    }
                }
            }
            Ok(out)
        })
    }
}

pub struct CompositeArtworkProvider {
    client: Client,
    gates: Arc<GateRegistry>,
    apple: AppleMusicProvider,
}

impl CompositeArtworkProvider {
    pub fn new(gates: Arc<GateRegistry>) -> Self {
        Self {
            client: build_http_client(),
            apple: AppleMusicProvider::new(Arc::clone(&gates)),
            gates,
        }
    }
}

impl ExternalArtworkProvider for CompositeArtworkProvider {
    fn name(&self) -> &'static str {
        "external"
    }

    fn fetch_album_cover<'a>(
        &'a self,
        local: &'a LocalAlbum,
        mb_release_id: Option<&'a str>,
        artwork_url_hint: Option<&'a str>,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        Box::pin(async move {
            let mut last_transient: Option<ProviderError> = None;

            if let Some(url) = artwork_url_hint.filter(|u| u.starts_with("https://")) {
                let (provider_label, gate_key) = if url.contains("coverartarchive.org") {
                    ("coverartarchive", "coverartarchive")
                } else if url.contains("mzstatic.com") {
                    ("apple_music", "itunes_cdn")
                } else {
                    ("apple_music", "apple_music")
                };
                match gated_get_bytes(&self.client, &self.gates, gate_key, url, cancel).await {
                    Ok(bytes) => return Ok((bytes, provider_label.to_string())),
                    Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                    Err(ProviderError::NotFound) => {}
                    Err(e) => last_transient = Some(e),
                }
            }

            if let Some(mbid) = mb_release_id {
                let caa_url = format!("https://coverartarchive.org/release/{mbid}/front-1200");
                match gated_get_bytes(&self.client, &self.gates, "coverartarchive", &caa_url, cancel).await {
                    Ok(bytes) => return Ok((bytes, "coverartarchive".to_string())),
                    Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                    Err(ProviderError::NotFound) => {}
                    Err(e) => last_transient = Some(e),
                }
            }

            if !is_placeholder_value(&local.title) {
                match self.apple.lookup_album(local, cancel).await {
                    Ok(mut cands) => {
                        cands.sort_by(|a, b| {
                            let da = flexible_text_dist(&local.title, &a.album);
                            let db = flexible_text_dist(&local.title, &b.album);
                            let ca = (a.tracks.len() as isize - local.tracks.len() as isize).abs();
                            let cb = (b.tracks.len() as isize - local.tracks.len() as isize).abs();
                            (da, ca)
                                .partial_cmp(&(db, cb))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        });
                        for c in cands {
                            let same_album = flexible_text_dist(&local.title, &c.album) <= 0.35;
                            if same_album {
                                if let Some(ref art_url) = c.artwork_url {
                                    let gate_key = if art_url.contains("mzstatic.com") {
                                        "itunes_cdn"
                                    } else {
                                        "apple_music"
                                    };
                                    match gated_get_bytes(&self.client, &self.gates, gate_key, art_url, cancel).await {
                                        Ok(bytes) => return Ok((bytes, "apple_music".to_string())),
                                        Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                                        Err(ProviderError::NotFound) => {}
                                        Err(e) => last_transient = Some(e),
                                    }
                                }
                            }
                        }
                    }
                    Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                    Err(ProviderError::NotFound) => {}
                    Err(e) => last_transient = Some(e),
                }
            }

            Err(last_transient.unwrap_or(ProviderError::NotFound))
        })
    }

    fn fetch_artist_portrait<'a>(
        &'a self,
        artist_name: &'a str,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<(Vec<u8>, String), ProviderError>> {
        Box::pin(async move {
            let trimmed = artist_name.trim();
            if trimmed.is_empty() || is_va_artist(trimmed) {
                return Err(ProviderError::NotFound);
            }
            let mut last_transient: Option<ProviderError> = None;

            // 1. Deezer artist search (exact/normalized match ranked by fan count, rejecting blank silhouettes)
            match gated_get_json(
                &self.client,
                &self.gates,
                "deezer",
                "https://api.deezer.com/search/artist",
                &[("q", trimmed.to_string()), ("limit", "25".to_string())],
                cancel,
            )
            .await
            {
                Ok(json) => {
                    if let Some(items) = json.get("data").and_then(Value::as_array) {
                        let target_norm = crate::db::DbOperations::normalize_artist_alias(trimmed);
                        let mut ranked: Vec<(u8, u64, String)> = items
                            .iter()
                            .filter_map(|item| {
                                let cand_name = item.get("name").and_then(Value::as_str)?.trim();
                                let rank = if cand_name == trimmed {
                                    3
                                } else if cand_name.eq_ignore_ascii_case(trimmed) {
                                    2
                                } else if !target_norm.is_empty()
                                    && crate::db::DbOperations::normalize_artist_alias(cand_name)
                                        == target_norm
                                {
                                    1
                                } else {
                                    0
                                };
                                if rank == 0 {
                                    return None;
                                }
                                let fans = item.get("nb_fan").and_then(Value::as_u64).unwrap_or(0);
                                let pic_url = ["picture_xl", "picture_big", "picture_medium"]
                                    .iter()
                                    .filter_map(|k| item.get(*k).and_then(Value::as_str))
                                    .map(str::trim)
                                    .find(|u| !u.is_empty() && !u.contains("/images/artist//"))?
                                    .to_string();
                                Some((rank, fans, pic_url))
                            })
                            .collect();
                        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
                        for (_, _, pic_url) in ranked.into_iter().take(2) {
                            match gated_get_bytes(&self.client, &self.gates, "deezer", &pic_url, cancel).await {
                                Ok(bytes) => return Ok((bytes, "deezer".to_string())),
                                Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                                Err(ProviderError::NotFound) => continue,
                                Err(e) => last_transient = Some(e),
                            }
                        }
                    }
                }
                Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                Err(ProviderError::NotFound) => {}
                Err(e) => last_transient = Some(e),
            }

            // 2. Wikimedia / Wikipedia REST summary (strong recall for film & classical composers)
            let wiki_titles = [
                trimmed.replace(' ', "_"),
                format!("{}_(composer)", trimmed.replace(' ', "_")),
                format!("{}_(musician)", trimmed.replace(' ', "_")),
            ];
            for wiki_title in wiki_titles {
                let Ok(mut url) = reqwest::Url::parse("https://en.wikipedia.org/api/rest_v1/page/summary/") else {
                    break;
                };
                if let Ok(mut segs) = url.path_segments_mut() {
                    segs.pop_if_empty();
                    segs.push(&wiki_title);
                }
                match gated_get_json(&self.client, &self.gates, "wikimedia", url.as_str(), &[], cancel).await {
                    Ok(json) => {
                        if json.get("type").and_then(Value::as_str) == Some("disambiguation") {
                            continue;
                        }
                        let img_url = json
                            .get("originalimage")
                            .and_then(|v| v.get("source"))
                            .and_then(Value::as_str)
                            .or_else(|| {
                                json.get("thumbnail")
                                    .and_then(|v| v.get("source"))
                                    .and_then(Value::as_str)
                            })
                            .map(str::trim)
                            .filter(|u| {
                                !u.is_empty()
                                    && !u.to_ascii_lowercase().ends_with(".svg")
                                    && !u.to_ascii_lowercase().contains(".svg/")
                            });
                        if let Some(img) = img_url {
                            match gated_get_bytes(&self.client, &self.gates, "wikimedia", img, cancel).await {
                                Ok(bytes) => return Ok((bytes, "wikimedia".to_string())),
                                Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                                Err(ProviderError::NotFound) => {}
                                Err(e) => last_transient = Some(e),
                            }
                        }
                        break;
                    }
                    Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                    Err(ProviderError::NotFound) => continue,
                    Err(e) => {
                        last_transient = Some(e);
                        break;
                    }
                }
            }

            // 3. Apple iTunes album-art fallback
            match gated_get_json(
                &self.client,
                &self.gates,
                "apple_music",
                "https://itunes.apple.com/search",
                &[
                    ("term", trimmed.to_string()),
                    ("entity", "album".to_string()),
                    ("attribute", "artistTerm".to_string()),
                    ("limit", "3".to_string()),
                ],
                cancel,
            )
            .await
            {
                Ok(json) => {
                    if let Some(results) = json.get("results").and_then(Value::as_array) {
                        for item in results {
                            let candidate_artist =
                                item.get("artistName").and_then(Value::as_str).unwrap_or("");
                            if string_dist(Some(trimmed), Some(candidate_artist)) > 0.2 {
                                continue;
                            }
                            if let Some(url) = item.get("artworkUrl100").and_then(Value::as_str) {
                                let hi = url.replace("100x100bb.jpg", "600x600bb.jpg");
                                match gated_get_bytes(
                                    &self.client,
                                    &self.gates,
                                    "apple_music",
                                    &hi,
                                    cancel,
                                )
                                .await
                                {
                                    Ok(bytes) => return Ok((bytes, "apple_music".to_string())),
                                    Err(ProviderError::Cancelled) => {
                                        return Err(ProviderError::Cancelled)
                                    }
                                    Err(ProviderError::NotFound) => continue,
                                    Err(e) => last_transient = Some(e),
                                }
                            }
                        }
                    }
                }
                Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                Err(ProviderError::NotFound) => {}
                Err(e) => last_transient = Some(e),
            }

            Err(last_transient.unwrap_or(ProviderError::NotFound))
        })
    }
}

pub(crate) fn parse_acoustid_response(json: &Value) -> Vec<(f64, Vec<RecordingCandidate>)> {
    let Some(results) = json.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut parsed = Vec::new();
    for res in results {
        let score = res
            .get("score")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let Some(recordings) = res.get("recordings").and_then(Value::as_array) else {
            continue;
        };
        let mut candidates = Vec::new();
        for rec in recordings {
            let Some(recording_id) = rec
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let title = rec
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let duration_secs = rec
                .get("duration")
                .and_then(Value::as_f64)
                .filter(|&d| d > 0.0);
            let (joined_artist, structured_credits, is_va) =
                parse_structured_credit_array(rec.get("artists"), false);
            let (artist, artist_provenance, structured_credits) =
                if is_va || is_missing_track_artist(&joined_artist) {
                    (String::new(), CreditProvenance::Missing, Vec::new())
                } else {
                    (
                        joined_artist,
                        CreditProvenance::ExplicitRecording,
                        structured_credits,
                    )
                };
            let mut release_titles = Vec::new();
            for key in ["releasegroups", "releases"] {
                if let Some(arr) = rec.get(key).and_then(Value::as_array) {
                    for item in arr {
                        if let Some(rt) = item
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            if !release_titles.iter().any(|existing: &String| existing == rt) {
                                release_titles.push(rt.to_string());
                            }
                        }
                    }
                }
            }
            candidates.push(RecordingCandidate {
                provider: "acoustid".to_string(),
                recording_id: recording_id.to_string(),
                title,
                artist,
                artist_provenance,
                structured_credits,
                duration_secs,
                release_titles,
                score: (score * 100.0).round().clamp(0.0, 100.0) as u8,
            });
        }
        if !candidates.is_empty() {
            parsed.push((score, candidates));
        }
    }
    parsed.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    parsed
}

pub struct AcoustIdProvider {
    client: Client,
    gates: Arc<GateRegistry>,
}

impl AcoustIdProvider {
    pub fn new(gates: Arc<GateRegistry>) -> Self {
        Self {
            client: build_http_client(),
            gates,
        }
    }
}

impl AcoustIdClient for AcoustIdProvider {
    fn lookup_fingerprint<'a>(
        &'a self,
        api_key: &'a str,
        duration_secs: i32,
        fingerprint: &'a str,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<(f64, Vec<RecordingCandidate>)>, ProviderError>> {
        Box::pin(async move {
            let trimmed_key = api_key.trim();
            let trimmed_fp = fingerprint.trim().trim_end_matches('=');
            if trimmed_key.is_empty() || trimmed_fp.is_empty() {
                return Ok(Vec::new());
            }
            let form_body = build_acoustid_form_body(trimmed_key, duration_secs, trimmed_fp);
            let json = gated_post_form_json(
                &self.client,
                &self.gates,
                "acoustid",
                "https://api.acoustid.org/v2/lookup",
                form_body,
                cancel,
            )
            .await?;
            Ok(parse_acoustid_response(&json))
        })
    }
}

#[cfg(test)]
mod acoustid_client_tests {
    use super::*;

    #[test]
    fn build_acoustid_form_body_strips_padding_and_encodes_meta_cleanly() {
        let body = build_acoustid_form_body(" test-key ", 215, " AQAA-abc123== ");
        assert!(
            body.contains("client=test-key"),
            "unexpected client param in {body}"
        );
        assert!(
            body.contains("duration=215"),
            "unexpected duration param in {body}"
        );
        assert!(
            body.contains("fingerprint=AQAA-abc123") && !body.contains("%3D") && !body.contains("=="),
            "trailing '=' padding must be stripped from fingerprint in {body}"
        );
        assert!(
            body.contains("meta=recordings+releasegroups+releases") && !body.contains("%2B"),
            "meta spaces must encode cleanly without double-encoding '+' as '%2B': {body}"
        );
    }

    #[test]
    fn parse_acoustid_error_json_handles_rate_limit_and_http_400_details() {
        let rate_limited = parse_acoustid_error_json(
            reqwest::StatusCode::BAD_REQUEST,
            r#"{"status":"error","error":{"code":5,"message":"rate limit exceeded"}}"#,
        );
        assert_eq!(
            rate_limited,
            ProviderError::RetryLater(Duration::from_secs(60))
        );

        let invalid_fp = parse_acoustid_error_json(
            reqwest::StatusCode::BAD_REQUEST,
            r#"{"status":"error","error":{"code":3,"message":"invalid fingerprint"}}"#,
        );
        assert_eq!(
            invalid_fp,
            ProviderError::Transient(
                "HTTP 400 AcoustID error 3: invalid fingerprint".to_string()
            )
        );

        let fallback = parse_acoustid_error_json(reqwest::StatusCode::BAD_GATEWAY, "<html>502</html>");
        assert_eq!(
            fallback,
            ProviderError::Transient("HTTP 502 Bad Gateway".to_string())
        );
    }
}

#[cfg(test)]
#[test]
fn apple_recording_search_parses_explicit_credits_only() {
    let json = serde_json::json!({"results":[
        {"wrapperType":"track","kind":"song","trackId":42,"trackName":"Song","artistName":"Singer","collectionName":"Film","trackTimeMillis":180000},
        {"wrapperType":"track","kind":"song","trackId":42,"trackName":"Song","artistName":"Singer","collectionName":"Film","trackTimeMillis":180000},
        {"wrapperType":"track","kind":"song","trackId":43,"trackName":"Song","collectionName":"Film","trackTimeMillis":180000},
        {"wrapperType":"track","kind":"music-video","trackId":44,"trackName":"Song","artistName":"Singer","collectionName":"Film","trackTimeMillis":180000}
    ]});
    let candidates = parse_apple_recordings(&json);
    assert_eq!(candidates.len(),1);
    assert_eq!(candidates[0].recording_id,"42");
    assert_eq!(candidates[0].artist,"Singer");
    assert_eq!(candidates[0].artist_provenance,CreditProvenance::ExplicitTrack);
    assert_eq!(candidates[0].duration_secs,Some(180.0));
}

#[cfg(test)]
#[test]
fn album_http_requests_resume_after_failed_hydration_and_restart() {
    use crate::core_runtime::enrichment::{schema::{ensure_schema,epoch_secs},schedule::{claim_provider_album,finish_provider_album,ProviderAlbumAdmission},worker::EnrichmentIdleGate};
    use tokio::io::{AsyncReadExt,AsyncWriteExt};
    let dir=std::env::temp_dir().join(format!("cadence-album-http-resume-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let path=dir.join("test.db");
    let mut conn=rusqlite::Connection::open(&path).unwrap();
    ensure_schema(&conn).unwrap();
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base=format!("http://{}",listener.local_addr().unwrap());
        let server=tokio::spawn(async move {
            let mut seen=Vec::new();
            for i in 0..4 {
                let (mut socket,_)=listener.accept().await.unwrap();
                let mut bytes=Vec::new(); let mut chunk=[0u8;1024];
                while !bytes.windows(4).any(|w|w==b"\r\n\r\n") {
                    let n=socket.read(&mut chunk).await.unwrap(); if n==0{break;} bytes.extend_from_slice(&chunk[..n]);
                }
                let text=String::from_utf8_lossy(&bytes);
                seen.push(text.lines().next().unwrap_or("").to_owned());
                let (status,extra,body)=if i==2 {("503 Service Unavailable","Retry-After: 5\r\n","{}")} else if i==0 {("200 OK","","{\"releases\":[\"one\",\"two\"]}")} else {("200 OK","","{\"hydrated\":true}")};
                let response=format!("HTTP/1.1 {status}\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
                socket.write_all(response.as_bytes()).await.unwrap();
            }
            seen
        });
        let client=Client::builder().no_proxy().timeout(Duration::from_secs(10)).build().unwrap();
        let cancel=Notify::new();
        let search=format!("{base}/search"); let one=format!("{base}/hydrate/one"); let two=format!("{base}/hydrate/two");
        {
            let gates=Arc::new(GateRegistry::new()); let idle=Arc::new(EnrichmentIdleGate::new(gates.clone()));
            gates.attach_journal(rusqlite::Connection::open(&path).unwrap(),&idle).unwrap();
            let ProviderAlbumAdmission::Ready(lease)=claim_provider_album(&mut conn,"r","musicbrainz","quick","sig:0:standard",epoch_secs()).unwrap() else{panic!()};
            gates.set_active_provider_job(Some(lease));
            assert_eq!(gated_get_json(&client,&gates,"musicbrainz",&search,&[],&cancel).await.unwrap()["releases"].as_array().unwrap().len(),2);
            assert_eq!(gated_get_json(&client,&gates,"musicbrainz",&one,&[],&cancel).await.unwrap()["hydrated"],true);
            let error=gated_get_json(&client,&gates,"musicbrainz",&two,&[],&cancel).await.unwrap_err();
            assert!(matches!(error,ProviderError::RetryLater(_)));
            assert!(finish_provider_album::<CandidateAlbum>(&mut conn,lease,epoch_secs(),&Err(error)).unwrap());
            assert_eq!(conn.query_row("SELECT COUNT(*) FROM enrichment_album_request_evidence",[],|r|r.get::<_,i64>(0)).unwrap(),2);
            gates.set_active_provider_job(None);
        }
        // Advance virtual persisted deadlines only in the disposable fixture.
        conn.execute("UPDATE enrichment_jobs SET next_attempt_at=0 WHERE status='pending'",[]).unwrap();
        conn.execute("UPDATE enrichment_provider_state SET deadline=0 WHERE provider='musicbrainz'",[]).unwrap();
        let gates=Arc::new(GateRegistry::new()); let idle=Arc::new(EnrichmentIdleGate::new(gates.clone()));
        gates.attach_journal(rusqlite::Connection::open(&path).unwrap(),&idle).unwrap();
        let ProviderAlbumAdmission::Ready(lease)=claim_provider_album(&mut conn,"r","musicbrainz","quick","sig:0:standard",epoch_secs()).unwrap() else{panic!()};
        gates.set_active_provider_job(Some(lease));
        assert_eq!(gated_get_json(&client,&gates,"musicbrainz",&search,&[],&cancel).await.unwrap()["releases"].as_array().unwrap().len(),2);
        assert_eq!(gated_get_json(&client,&gates,"musicbrainz",&one,&[],&cancel).await.unwrap()["hydrated"],true);
        assert_eq!(gated_get_json(&client,&gates,"musicbrainz",&two,&[],&cancel).await.unwrap()["hydrated"],true);
        idle.set_transport_active(true);
        assert_eq!(gated_get_json(&client,&gates,"musicbrainz",&search,&[],&cancel).await.unwrap_err(),ProviderError::Cancelled);
        let seen=tokio::time::timeout(Duration::from_secs(2),server).await.unwrap().unwrap();
        assert_eq!(seen,vec!["GET /search HTTP/1.1","GET /hydrate/one HTTP/1.1","GET /hydrate/two HTTP/1.1","GET /hydrate/two HTTP/1.1"]);
    });
    drop(conn); drop(rt); let _=std::fs::remove_dir_all(dir);
}

#[cfg(test)]
#[test]
fn wikimedia_checkpoint_reuses_album_response_across_track_jobs() {
    use super::{schema::{ensure_schema, epoch_secs}, schedule::{claim_provider_search, finish_provider_album, ProviderAlbumAdmission}, worker::EnrichmentIdleGate};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let dir = std::env::temp_dir().join(format!("cadence-wikimedia-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.db");
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    ensure_schema(&conn).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/search", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            socket.read(&mut request).await.unwrap();
            let body = r#"{"query":{"search":[]}}"#;
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        let client = Client::builder().no_proxy().timeout(Duration::from_secs(2)).build().unwrap();
        let cancel = Notify::new();
        let gates = Arc::new(GateRegistry::new());
        let idle = Arc::new(EnrichmentIdleGate::new(gates.clone()));
        gates.attach_journal(rusqlite::Connection::open(&path).unwrap(), &idle).unwrap();
        let ProviderAlbumAdmission::Ready(first) = claim_provider_search::<Value>(&mut conn, "r", "t1", "track_artist", "soundtrack_credits", "wikimedia", "deep", "raw:0:standard:mbid1", epoch_secs()).unwrap() else { panic!("first lease missing") };
        gates.set_active_provider_job(Some(first));
        let result = gated_get_json(&client, &gates, "wikimedia", &url, &[], &cancel).await.unwrap();
        server.await.unwrap();
        assert!(finish_provider_album(&mut conn, first, epoch_secs(), &Ok(vec![result.clone()])).unwrap());
        let ProviderAlbumAdmission::Ready(second) = claim_provider_search::<Value>(&mut conn, "r", "t2", "track_artist", "soundtrack_credits", "wikimedia", "deep", "raw:0:standard:mbid2", epoch_secs()).unwrap() else { panic!("sibling lease missing") };
        gates.set_active_provider_job(Some(second));
        // The server is already closed. The sibling must recover the durable response.
        assert_eq!(gated_get_json(&client, &gates, "wikimedia", &url, &[], &cancel).await.unwrap(), result);
        idle.set_transport_active(true);
        assert_eq!(gated_get_json(&client, &gates, "wikimedia", &url, &[], &cancel).await.unwrap_err(), ProviderError::Cancelled);
    });
    drop(conn);
    drop(rt);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(test)]
#[test]
fn half_open_recovery_pacing_wait_is_cancelled_without_http_dispatch() {
    let gates=GateRegistry::new();
    let now=Instant::now(); let initial=now-Duration::from_secs(120);
    let (_,gen)=gates.try_acquire_at("musicbrainz",initial).unwrap();
    gates.record_at("musicbrainz",gen,GateOutcome::RetryLater(Duration::from_secs(60)),initial);
    let (_,probe)=gates.try_acquire_at("musicbrainz",now).unwrap();
    gates.record_at("musicbrainz",probe,GateOutcome::Success,now);
    let cancel=Notify::new();
    let client=Client::builder().no_proxy().build().unwrap();
    let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let result=rt.block_on(async {
        let (result,_)=tokio::join!(
            gated_get_json(&client,&gates,"musicbrainz","http://127.0.0.1:1/no-dispatch",&[],&cancel),
            async {tokio::time::sleep(Duration::from_millis(20)).await;cancel.notify_waiters();}
        );
        result
    });
    assert_eq!(result.unwrap_err(),ProviderError::Cancelled);
    let (remaining,_)=gates.try_acquire_at("musicbrainz",Instant::now()).unwrap();
    assert!(remaining>=Duration::from_secs(8));
}
