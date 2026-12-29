//! Grounded review through the authenticated Recommendation Engine.
use super::gate::GateRegistry;
use super::matcher::{flexible_text_dist, CandidateAlbum, CreditProvenance, LocalAlbum, LocalTrack};
use super::providers::{gated_model_json, BoxFuture, MetadataProvider, ProviderError, RecordingCandidate};
use super::wikimedia::SoundtrackCredit;
use serde_json::json;
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::sync::Notify;

pub struct QwenProvider {
    client: reqwest::Client,
    url: String,
    token: String,
    gates: Arc<GateRegistry>,
}

fn balanced_hint_chars(s: &str) -> bool {
    let mut depth = 0i32;
    for c in s.chars() {
        if !(c.is_alphanumeric() || " -'.()".contains(c)) {
            return false;
        }
        if c == '(' {
            depth += 1;
            if depth > 1 {
                return false;
            }
        } else if c == ')' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

pub fn usable_evidence(track: &LocalTrack, row: &SoundtrackCredit) -> bool {
    row.title.len() <= 256 && track.title.len() <= 256 && row.artist.len() <= 512
        && (flexible_text_dist(&track.title, &row.title) <= 0.38
            || (row.film_evidence && row.seconds.is_some_and(|s|(track.duration_secs-s as f64).abs()<=5.)
                && super::soundtrack::embedded_title(track,row).is_some()))
}

impl QwenProvider {
    pub fn from_env(gates: Arc<GateRegistry>) -> Option<Self> {
        let config = crate::core_runtime::rec_sync::RecSyncConfig::from_env(String::new(), String::new())?;
        let url = reqwest::Url::parse(&config.windows_url).ok()?;
        if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some()
            || url.query().is_some() || url.fragment().is_some() { return None; }
        let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(75))
            .connect_timeout(Duration::from_secs(5)).redirect(reqwest::redirect::Policy::none());
        if let Some(cert_path) = config.cert_pem_path {
            builder = builder.add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(cert_path).ok()?).ok()?);
        }
        Some(Self { client: builder.build().ok()?, url: format!("{}/v1/enrichment/credit-review", config.windows_url),
            token: config.ingest_token, gates })
    }

    async fn review(&self, album: &LocalAlbum, track: &LocalTrack, evidence: &[SoundtrackCredit], cancel: &Notify)
        -> Result<Vec<SoundtrackCredit>, ProviderError> {
        let mut seen = HashSet::new();
        let rows: Vec<_> = evidence.iter().filter(|row| {
            usable_evidence(track, row)
                && seen.insert((&row.title, &row.artist, &row.source_url))
        }).take(32).collect();
        // Without an explicit source, the model has no grounded credit to review.
        if rows.is_empty() { return Ok(Vec::new()); }
        let payload = json!({"album":album.title.chars().take(256).collect::<String>(), "track":track.title,
            "durationSecs":track.duration_secs,
            "albumTracks":album.tracks.iter().take(16).map(|t| t.title.chars().take(128).collect::<String>()).collect::<Vec<_>>(),
            "rows":rows.iter().enumerate().map(|(index,row)|json!({"index":index,"title":row.title,"artist":row.artist,"sourceUrl":row.source_url})).collect::<Vec<_>>()});
        let response = gated_model_json(&self.client, &self.gates, &self.url, &self.token, &payload, cancel).await?;
        if response.get("index").is_some_and(|v| v.is_null()) { return Ok(Vec::new()); }
        let index = response["index"].as_u64().and_then(|i|usize::try_from(i).ok())
            .filter(|i| *i < rows.len()).ok_or_else(|| ProviderError::Transient("Qwen returned an invalid evidence index".into()))?;
        let mut selected = (*rows[index]).clone();
        selected.track_id = track.track_id.clone();
        Ok(vec![selected])
    }
}

impl MetadataProvider for QwenProvider {
    fn name(&self) -> &'static str { "qwen" }
    fn supports_album_lookup(&self) -> bool { false }
    fn research_fields<'a>(&'a self, body: serde_json::Value, cancel: &'a Notify) -> BoxFuture<'a,Result<Vec<serde_json::Value>,ProviderError>> {
        Box::pin(async move {
            let reply=gated_model_json(&self.client,&self.gates,&self.url,&self.token,&body,cancel).await?;
            // An older server or disabled model is not a cacheable evidence miss.
            if reply["available"]!=true {return Err(ProviderError::RetryLater(Duration::from_secs(300)));}
            if reply["searched"]==true {
                self.gates.discovery_step("searxng",if reply["searchUnavailable"]==true {"error"}else if reply["pages"].as_array().is_some_and(|x|!x.is_empty()) {"passed"}else{"empty"});
            }
            Ok(vec![reply])
        })
    }
    fn align_album<'a>(&'a self, body: serde_json::Value, cancel: &'a Notify) -> BoxFuture<'a,Result<Vec<Option<usize>>,ProviderError>> {
        Box::pin(async move {
            let reply=gated_model_json(&self.client,&self.gates,&self.url,&self.token,&body,cancel).await?;
            Ok(serde_json::from_value(reply["indices"].clone()).unwrap_or_default())
        })
    }
    fn film_spellings<'a>(&'a self, album: &'a LocalAlbum, cancel: &'a Notify) -> BoxFuture<'a,Result<Vec<(String,bool)>,ProviderError>> {
        Box::pin(async move {
            // Legacy reviewers only return an index, which cannot become a spelling.
            let title=super::discovery::base(&album.title);
            let payload=json!({"mode":"film_spellings","releaseId":album.release_id,"album":title,"year":album.year,"composer":album.artist,
                "albumTracks":album.tracks.iter().take(5).map(|t|t.title.chars().take(80).collect::<String>()).collect::<Vec<_>>(),
                "rows":[{"index":0,"title":title,"artist":""}]});
            self.gates.discovery_step("discovery","busy");
            let result=gated_model_json(&self.client,&self.gates,&self.url,&self.token,&payload,cancel).await;
            self.gates.discovery_step("discovery",if result.is_err() {"error"} else {"passed"});
            let reply=result?;
            if reply["searched"]==true || reply["searchMatches"].as_array().is_some_and(|a|!a.is_empty()) {
                self.gates.discovery_step("searxng",if reply["pageCount"].as_u64()==Some(0) {"empty"} else {"passed"});
            }
            if reply["modeled"]==true {
                self.gates.discovery_step("qwen",if reply["spellings"].as_array().is_some_and(|a|!a.is_empty()) {"passed"} else {"empty"});
            }
            Ok(reply["spellings"].as_array().into_iter().flatten().take(2).filter_map(|v|v.as_str())
                .filter(|s|s.len()<=96 && balanced_hint_chars(s)
                    && super::discovery::plausible(&title,s)).map(|s|(s.to_owned(),reply["searchMatches"].as_array().is_some_and(|a|a.iter().any(|v|v==s)))).collect())
        })
    }
    fn supports_model_credit_review(&self) -> bool { true }
    fn lookup_album<'a>(&'a self, _: &'a LocalAlbum, _: &'a Notify) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn review_track_credits<'a>(&'a self, album: &'a LocalAlbum, track: &'a LocalTrack,
        evidence: &'a [SoundtrackCredit], cancel: &'a Notify) -> BoxFuture<'a, Result<Vec<SoundtrackCredit>, ProviderError>> {
        Box::pin(self.review(album, track, evidence, cancel))
    }
}

/// Only identified, explicitly credited recordings can ground the model.
pub fn recording_evidence(album: &LocalAlbum, track: &LocalTrack, candidate: &RecordingCandidate) -> Option<SoundtrackCredit> {
    if matches!(candidate.artist_provenance, CreditProvenance::Missing | CreditProvenance::ReleaseInferred)
        || super::matcher::is_missing_track_artist(&candidate.artist)
        || flexible_text_dist(&candidate.title, &track.title) > 0.30
        || !candidate.release_titles.iter().any(|r| flexible_text_dist(r,&album.title) <= 0.25)
        || candidate.duration_secs.is_some_and(|d| track.duration_secs > 0.0 && (d-track.duration_secs).abs()>15.0) {
        return None;
    }
    let source_url = match candidate.provider.as_str() {
        "apple_music" if !candidate.recording_id.is_empty() && candidate.recording_id.bytes().all(|b| b.is_ascii_digit()) =>
            format!("https://music.apple.com/song/{}", candidate.recording_id),
        "musicbrainz" if uuid::Uuid::parse_str(&candidate.recording_id).is_ok() =>
            format!("https://musicbrainz.org/recording/{}", candidate.recording_id),
        _ => return None,
    };
    Some(SoundtrackCredit { lyricist:None, discovery:None, film_evidence:false, seconds:None, track_id: track.track_id.clone(), title: candidate.title.clone(), artist: candidate.artist.clone(), source_url, release_year: None, composer: None })
}
