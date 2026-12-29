use super::matcher::{
    evaluate_album_candidates, is_placeholder_value, CandidateAlbum, CandidateTrack, LocalAlbum,
    MatchEvaluation, MatchOutcome,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{io::Read, path::Path,  time::{Duration,Instant}};
use super::{gate::GateOutcome, providers::ProviderError, worker::EnrichmentIdleGate};

#[path="batch.rs"]
pub(super) mod batch;
const MAX_TRACKS: usize = 128;
const MAX_TEXT: usize = 180;

#[derive(Deserialize)]
struct Release {
    composer: Option<String>,
    album: String,
    artist: String,
    year: Option<i32>,
    #[serde(default)]
    compilation: bool,
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
struct Track {
    lyricist: Option<String>,
    title: String,
    duration: Option<f64>,
    #[serde(default)]
    singers: Option<String>,
}

pub(super) struct Config { key:String, pub(super) model:String }
impl Config {
    pub(super) fn signature(&self)->String { use sha2::{Digest,Sha256}; format!("{}:{:x}",self.model,Sha256::digest(self.key.trim().as_bytes())) }
}

// Research effective gaps only. A version conflict needs listening, not a vote.
pub(super) fn gaps(a:&LocalAlbum,e:&super::matcher::MatchEvaluation)->Vec<String>{
    use super::matcher::*;
    if !super::soundtrack::eligible(a) || e.outcome==MatchOutcome::AutoApply ||
        e.vetoes.iter().any(|v|v.code!=VetoCode::TrackCountMismatch){return vec![]}
    let p=e.proposal.as_ref();
    let mut ids=vec![];
    for t in &a.tracks {
        let tr=p.and_then(|p|p.tracks.iter().find(|u|u.local_track_id==t.track_id));
        let held=super::soundtrack::ambiguous(a,t) || !t.locked_fields.is_empty()
            || a.placeholder_title_track_ids.contains(&t.track_id) || !informative(&t.title)
            || tr.is_some_and(|u|u.review_reason.as_deref()==Some("duplicate_title_on_release"));
        if held || tr.is_some_and(|u|u.auto_apply_fields.iter().any(|f|f=="track_artist") && u.proposed_artist.is_some()){continue}
        let weak=is_missing_track_artist(&t.artist) || super::soundtrack::equivalent_credit(&a.artist,&t.artist)
            || t.album_artist.as_deref().is_some_and(|n|super::soundtrack::equivalent_credit(n,&t.artist));
        if weak {ids.push(t.track_id.clone())}
    }
    if ids.len()>=2 || ids.len()==1 && p.is_some() {ids} else {vec![]}
}

// The model is never the sole source of an automatic playback credit.
pub(super) fn corroborated(album:&LocalAlbum,provider:&str,row:&super::matcher::TrackProposal,web:&super::matcher::TrackProposal)->bool {
    use super::matcher::*;
    let Some(credit)=web.proposed_artist.as_deref() else{return false};
    let Some(local)=album.tracks.iter().find(|u|u.track_id==row.local_track_id) else{return false};
    matches!(provider,"apple_music"|"musicbrainz"|"wikimedia")
        && matches!(row.artist_provenance,CreditProvenance::ExplicitTrack|CreditProvenance::ExplicitRecording)
        && row.local_track_id==web.local_track_id
        && normalize_alnum_string(&row.candidate_title)==normalize_alnum_string(&web.candidate_title)
        && normalize_alnum_string(&local.title)==normalize_alnum_string(&web.candidate_title)
        && super::soundtrack::equivalent_credit(&row.candidate_artist,credit)
        && !is_missing_track_artist(credit) && !is_va_artist(credit)
        && super::discovery::singer(credit)==Some(credit)
        && credit.split([',','&',';']).all(|name| !super::listening::role_alias(&album.artist,name)
            && !local.album_artist.as_deref().is_some_and(|a|super::listening::role_alias(a,name)))
        && local.locked_fields.is_empty() && !super::soundtrack::ambiguous(album,local)
        && (is_missing_track_artist(&local.artist) || super::listening::role_alias(&super::discovery::base(&album.title),&local.artist))
}

pub(super) fn should_lookup(local: &LocalAlbum, outcome: MatchOutcome) -> bool {
    (local.folder_evidence_mode || super::soundtrack::eligible(local))
        && !local.album_locked
        && !local.is_compilation
        && outcome != MatchOutcome::AutoApply
        && local
            .tracks
            .iter()
            .take(MAX_TRACKS)
            .filter(|track| informative(&track.title))
            .count()
            >= 2
}

fn informative(value: &str) -> bool {
    let compact: String = value
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect();
    compact.chars().count() >= 4
        && !matches!(
            compact.as_str(),
            "track" | "trackno" | "tracknumber" | "audio" | "untitled" | "unknown"
        )
        && !is_placeholder_value(value)
}

fn bounded(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

pub(super) fn config(data_dir: &Path) -> Option<Config> {
    let key_path = std::env::var_os("CADENCE_GEMINI_API_KEY_FILE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| data_dir.join("gemini-api-key"));
    let mut key = String::new();
    if std::fs::File::open(key_path)
        .and_then(|file| file.take(1025).read_to_string(&mut key))
        .is_err()
        || key.trim().is_empty()
        || key.len() > 1024
    {
        return None;
    }
    let model = std::env::var("CADENCE_GEMINI_MODEL")
        .ok()
        .filter(|model| {
            model.starts_with("gemini-")
                && model.len() <= 80
                && model
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        })
        .unwrap_or_else(|| "gemini-3.8-flash".to_string());
    Some(Config {key,model})
}

pub(super) struct Audit {
    at:i64, model:String, result:&'static str, response:Value
}
impl Audit {
    pub(super) fn save(self,db:&rusqlite::Connection,id:&str)->rusqlite::Result<()> {
        let usage=&self.response["usageMetadata"];
        let searches=self.response.pointer("/candidates/0/groundingMetadata/webSearchQueries")
            .and_then(Value::as_array).map(|a|a.len() as i64);
        let cost=if self.model=="gemini-3.5-flash-lite" {
            usage["promptTokenCount"].as_f64().map(|input|{
                let count=|k:&str|usage[k].as_f64().unwrap_or_default();
                let cached=count("cachedContentTokenCount").min(input);
                ((input-cached+count("toolUsePromptTokenCount"))*0.30+cached*0.03+
                    (count("candidatesTokenCount")+count("thoughtsTokenCount"))*2.50)/1e6
            })
        } else if self.model=="gemini-3.8-flash" {
            let rate=if self.at<1798761600 {0.375}else{0.75};
            usage["promptTokenCount"].as_f64().map(|input|{
                let count=|k:&str|usage[k].as_f64().unwrap_or_default();
                (input+count("toolUsePromptTokenCount")-0.9*count("cachedContentTokenCount").min(input)+5.0*(count("candidatesTokenCount")+count("thoughtsTokenCount")))*rate/1e6
            })
        } else {None};
        let mut raw=self.response.to_string();
        if raw.len()>131072 {raw=json!({"truncated":true,"sources":crate::gemini::grounding_sources(&self.response),"prefix":raw.chars().take(24000).collect::<String>()}).to_string();}
        // Bound retained provider text while keeping lightweight usage history.
        db.execute("UPDATE enrichment_gemini_audit SET response_json=NULL WHERE id IN
            (SELECT id FROM enrichment_gemini_audit WHERE response_json IS NOT NULL ORDER BY id DESC LIMIT 32 OFFSET 499)",[])?;
        db.execute("INSERT INTO enrichment_gemini_audit(release_id,dispatched_at,model,result,usage_json,searches,estimated_token_usd,response_json) VALUES(?,?,?,?,?,?,?,?)",
            rusqlite::params![id,self.at,self.model,self.result,usage.to_string(),searches,cost,raw])?;
        Ok(())
    }
}

#[cfg(test)]
fn evaluate_gemini_response(local:&LocalAlbum,response:&Value)->Option<(MatchEvaluation,Vec<String>)>{
    let mut reason="invalid_response";
    evaluate(local,response,&mut reason)
}

#[cfg(test)]
fn evaluate(
    local: &LocalAlbum,
    response: &Value,
    reason:&mut &'static str,
) -> Option<(MatchEvaluation, Vec<String>)> {
    let sources: Vec<_> = crate::gemini::grounding_sources(response)
        .into_iter()
        .filter(|source| source.len() <= 2048)
        .take(8)
        .collect();
    evaluate_with_sources(local,response,reason,sources)
}
fn evaluate_with_sources(local:&LocalAlbum,response:&Value,reason:&mut &'static str,sources:Vec<String>)->Option<(MatchEvaluation,Vec<String>)>{
    let parts = response
        .pointer("/candidates/0/content/parts")?
        .as_array()?;
    let text = parts
        .iter()
        .filter(|part| part.get("thought").and_then(Value::as_bool) != Some(true))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect::<String>();
    let text = text.trim();
    let text = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|text| text.strip_suffix("```"))
        .unwrap_or(text)
        .trim();
    if text.len() > 24_000 {
        return None;
    }
    *reason="invalid_json_or_schema";
    let release: Release = serde_json::from_str(text).ok()?;
    *reason="invalid_release_or_compilation";
    if !informative(&release.album)
        || !informative(&release.artist)
        || release.album.chars().count() > MAX_TEXT
        || release.artist.chars().count() > MAX_TEXT
        || release.compilation
        || release.tracks.len() > MAX_TRACKS
    {
        return None;
    }
    if super::soundtrack::eligible(local) && super::matcher::normalize_alnum_string(&super::discovery::base(&local.title)) != super::matcher::normalize_alnum_string(&super::discovery::base(&release.album))
        && super::matcher::flexible_text_dist(&super::discovery::base(&local.title),&super::discovery::base(&release.album))>0.14 {return None}
    let trusted_times:Vec<_>=response.get("verifiedTimings").and_then(Value::as_array)
        .map(|v|v.iter().map(Value::as_f64).collect()).unwrap_or_default();
    let composer=release.composer.as_deref().and_then(super::discovery::song_composer);
    let mut lyricists=std::collections::HashMap::new();
    let mut singer_rows = std::collections::HashMap::new();
    let mut times=Vec::new();
    let candidate_tracks: Vec<_> = release
        .tracks
        .into_iter()
        .enumerate()
        .filter(|(_,track)| {
            informative(&track.title)
                && track.title.chars().count() <= MAX_TEXT
                && track.duration.is_none_or(|d|(15.0..=3600.0).contains(&d))
        })
        .enumerate()
        .map(|(index, (original,track))| {
            if let Some(v)=track.lyricist.as_deref().filter(|v|v.len()<200 && informative(v)).and_then(super::discovery::singer){
                lyricists.insert(index,v.to_owned());
            }
            times.push(trusted_times.get(original).copied().flatten());
            if let Some(credit) = track.singers.filter(|v| informative(v) && v.len()<=256
                && !v.contains(['<','>','[',']','|','\n']) && !v.contains("://")) {
                singer_rows.insert(index,credit);
            }
            CandidateTrack {
            track_id: None,
            title: track.title,
            artist: String::new(),
            index: index as u32 + 1,
            medium_index: index as u32 + 1,
            medium: 1,
            duration_secs: track.duration,
            ..Default::default()
        }})
        .collect();
    let mut corroborated = local.clone();
    corroborated.tracks.truncate(MAX_TRACKS);
    *reason="insufficient_track_corroboration";
    let (assigned, _, _) = super::matcher::assign_tracks_with_mode(
        &corroborated.tracks,
        &candidate_tracks,
        false,
        true,
    );
    let mut pairs:Vec<_>=assigned.into_iter().map(|(i,j,_)|(i,j)).collect();
    // Untimed credits provide no release or recording duration evidence. Pair
    // these directly by unique local title, independent of edition and sequence.
    let untimed = candidate_tracks.iter().all(|t| t.duration_secs.is_none());
    if untimed {
        pairs.clear();
        for (i,t) in corroborated.tracks.iter().enumerate() {
            let key=super::matcher::normalize_alnum_string(&t.title);
            if let Some(j)=candidate_tracks.iter().position(|c|super::matcher::normalize_alnum_string(&c.title)==key) {
                pairs.push((i,j));
            }
        }
    }
    let mut local_tracks = Vec::new();
    let mut tracks = Vec::new();
    let mut suggestions = Vec::new();
    let mut verified_titles=0;
    for (local_index, candidate_index) in pairs {
        let source = &corroborated.tracks[local_index];
        let candidate = &candidate_tracks[candidate_index];
        if informative(&source.title)
            && super::matcher::flexible_text_dist(&source.title, &candidate.title) <= 0.18
            && source.duration_secs > 0.0
            && times[candidate_index].is_none_or(|d|(source.duration_secs-d).abs()<=10.0)
            && candidate.duration_secs.is_none_or(|d|(source.duration_secs-d).abs()<=10.0)
        {
            if !sources.is_empty() && super::soundtrack::eligible(local)
                && !local.tracks.iter().any(|t|t.track_id!=source.track_id && super::matcher::normalize_alnum_string(&t.title)==super::matcher::normalize_alnum_string(&source.title))
                && !source.locked_fields.contains("track_artist")
                && !super::soundtrack::ambiguous(local,source)
                && !local.placeholder_title_track_ids.contains(&source.track_id)
                && super::matcher::normalize_alnum_string(&source.title)==super::matcher::normalize_alnum_string(&candidate.title)
                && candidate_tracks.iter().filter(|other|super::matcher::flexible_text_dist(&source.title,&other.title)<=0.18).count()==1
            {
                verified_titles+=1;
                let lyricist=lyricists.remove(&candidate_index).filter(|_|!source.locked_fields.contains("lyricist"));
                if let Some(credit)=singer_rows.get(&candidate_index).filter(|v|super::matcher::normalize_alnum_string(v)!=super::matcher::normalize_alnum_string(&source.artist)){
                    suggestions.push(super::matcher::TrackProposal{
                        lyricist,local_track_id:source.track_id.clone(),candidate_title:candidate.title.clone(),
                        candidate_artist:credit.clone(),proposed_artist:Some(credit.clone()),
                        review_fields:vec!["track_artist".into()],review_reason:Some("grounded_playback_credit".into()),
                        ..Default::default()
                    });
                } else if lyricist.is_some(){
                    suggestions.push(super::matcher::TrackProposal{lyricist,local_track_id:source.track_id.clone(),candidate_title:candidate.title.clone(),..Default::default()});
                }
            }
            if candidate.duration_secs.is_none(){continue}
            let mut source = source.clone();
            source.artist.clear();
            local_tracks.push(source);
            tracks.push(candidate.clone());
        }
    }
    if local_tracks.len() < 2 || local_tracks.len() * 2 <= corroborated.tracks.len() {
        let local_name=super::discovery::base(&local.title);
        let found_name=super::discovery::base(&release.album);
        let release_only=verified_titles>=2 && (composer.is_some()||release.year.is_some());
        if (release_only || !suggestions.is_empty()) && (super::matcher::normalize_alnum_string(&local_name)==super::matcher::normalize_alnum_string(&found_name)
            || (untimed && suggestions.len()>=2 && super::matcher::flexible_text_dist(&local_name,&found_name)<=0.14)) {
            return Some((MatchEvaluation{outcome:MatchOutcome::NeedsReview,distance:1.,effective_distance:1.,
                runner_up_distance:None,vetoes:vec![],proposal:Some(super::matcher::AlbumProposal{
                provider:"gemini".into(),external_release_id:sources[0].clone(),tracks:suggestions,composer,year:release.year.filter(|y|(1877..=2100).contains(y)),album:Some(release.album),album_artist:Some(release.artist),..Default::default()})},sources));
        }
        return None;
    }
    *reason="matcher_rejected";
    corroborated.tracks = local_tracks;
    let candidate = CandidateAlbum {
        provider: "gemini".into(),
        external_release_id: sources.first().cloned().unwrap_or_default(),
        album: release.album,
        artist: release.artist,
        is_va: false,
        year: release.year.filter(|year| (1877..=2100).contains(year)),
        original_year: None,
        mediums: local.discs_total.max(1),
        composer,
        genre: None,
        artwork_url: None,
        tracks,
    };
    let mut evaluation = evaluate_album_candidates(&corroborated, &[candidate]);
    let proposal = evaluation.proposal.as_mut()?;
    proposal.tracks=suggestions;
    if sources.is_empty() || super::soundtrack::eligible(local) {
        proposal
            .review_release_fields
            .append(&mut proposal.auto_apply_release_fields);
    }
    if proposal.auto_apply_release_fields.is_empty() {
        evaluation.outcome = MatchOutcome::NeedsReview;
    }
    Some((evaluation, sources))
}

#[cfg(test)]
mod tests {
    use super::super::matcher::LocalTrack;
    use super::*;

    fn roja() -> LocalAlbum {
        LocalAlbum {
            title: "Roja".into(),
            folder_evidence_mode: true,
            tracks: [
                ("Chinna Chinna Aasai", 296.0),
                ("Kadhal Rojave", 302.0),
                ("Pudhu Vellai Mazhai", 315.0),
                ("Rukkumani Rukkumani", 360.0),
                ("Track No14", 187.0),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (title, duration_secs))| LocalTrack {
                track_id: index.to_string(),
                title: title.into(),
                artist: String::new(),
                album_artist: None,
                track_number: Some(index as u32 + 1),
                disc_number: Some(1),
                duration_secs,
                release_year: None,
                mb_recording_id: None,
                original_album: None,
                is_compilation: false,
                locked_fields: Default::default(),
            })
            .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn grounded_protected_state_never_dispatches() {
        let gates=std::sync::Arc::new(super::super::gate::GateRegistry::new());
        let gate=EnrichmentIdleGate::new(gates.clone());
        gate.set_transport_active(true);
        let config=Config{key:"synthetic-not-a-real-key".into(),model:"gemini-test".into()};
        let db=rusqlite::Connection::open_in_memory().unwrap();
        assert!(matches!(batch::lookup(&db,&roja(),&config,&gate,&[],&[],&(String::new(),0),""),Err(ProviderError::Cancelled)));
    }

    #[test]
    fn grounded_roja_identifies_album_without_relabeling_the_unknown_track() {
        let local = roja();
        let answer = json!({
            "album": "Roja", "artist": "A. R. Rahman", "year": 1992,
            "tracks": local.tracks.iter().take(4)
                .map(|track| json!({"title": track.title, "duration": track.duration_secs}))
                .collect::<Vec<_>>(),
        });
        let mut response =
            json!({"candidates":[{"content":{"parts":[{"text":answer.to_string()}]}}]});
        let (review, sources) = evaluate_gemini_response(&local, &response).unwrap();
        let ungrounded = review.proposal.unwrap();
        assert_eq!(review.outcome, MatchOutcome::NeedsReview);
        assert!(sources.is_empty());
        assert!(ungrounded.external_release_id.is_empty());
        assert!(ungrounded.auto_apply_release_fields.is_empty());
        assert!(ungrounded
            .review_release_fields
            .iter()
            .any(|field| field == "album_artist"));
        assert!(ungrounded.tracks.is_empty());
        response["candidates"][0]["groundingMetadata"] = json!({"groundingChunks":[
            {"web":{"uri":"https://music.apple.com/us/album/roja/1842069592"}}
        ]});
        let (evaluation, sources) = evaluate_gemini_response(&local, &response).unwrap();
        let proposal = evaluation.proposal.unwrap();
        assert_eq!(evaluation.outcome, MatchOutcome::AutoApply);
        assert_eq!(proposal.album_artist.as_deref(), Some("A. R. Rahman"));
        assert!(proposal.tracks.is_empty());
        assert_eq!(sources.len(), 1);
    }

    #[test]
    fn web_credit_needs_explicit_independent_row() {
        use super::super::matcher::*;
        let mut a=roja();
        a.tracks[0].artist.clear();
        let t=&a.tracks[0];
        let mut row=TrackProposal{local_track_id:t.track_id.clone(),candidate_title:t.title.clone(),candidate_artist:"S. Janaki".into(),artist_provenance:CreditProvenance::ExplicitTrack,..Default::default()};
        let web=TrackProposal{proposed_artist:Some("S. Janaki".into()),..row.clone()};
        assert!(corroborated(&a,"apple_music",&row,&web));
        assert!(!corroborated(&a,"gemini",&row,&web));
        row.artist_provenance=CreditProvenance::ReleaseInferred;
        assert!(!corroborated(&a,"apple_music",&row,&web));
    }

    #[test]
    fn release_only_result_reuses_verified_titles_without_changing_correct_singers(){
        let mut a=roja();a.language_hint=Some("Tamil".into());
        let answer=json!({"album":"Roja","artist":"A. R. Rahman","composer":"A. R. Rahman","year":1992,
            "tracks":a.tracks.iter().take(4).map(|t|json!({"title":t.title})).collect::<Vec<_>>()});
        let r=json!({"candidates":[{"content":{"parts":[{"text":answer.to_string()}]},"groundingMetadata":{"groundingChunks":[{"web":{"uri":"https://en.wikipedia.org/wiki/Roja"}}]}}]});
        let p=evaluate_gemini_response(&a,&r).unwrap().0.proposal.unwrap();
        assert_eq!(p.year,Some(1992));
        assert_eq!(p.composer.as_deref(),Some("A. R. Rahman"));
        assert!(p.tracks.is_empty());
    }
    #[test]
    fn untimed_singers_need_matching_film_and_sources() {
        let mut a=roja();
        a.language_hint=Some("Tamil".into());
        let mut answer=json!({"album":"Roja","artist":"A. R. Rahman","year":1992,
            "tracks":a.tracks.iter().take(4).map(|t|json!({"title":t.title,"duration":null,"singers":"Singer"})).collect::<Vec<_>>()});
        let response=|x:&Value|json!({"candidates":[{"content":{"parts":[{"text":x.to_string()}]},"groundingMetadata":{"groundingChunks":[{"web":{"uri":"https://en.wikipedia.org/wiki/Roja"}}]}}]});
        let (eval,_)=evaluate_gemini_response(&a,&response(&answer)).unwrap();
        assert_eq!(eval.proposal.unwrap().tracks.len(),4);
        answer["album"]=json!("Wrong Movie");
        assert!(evaluate_gemini_response(&a,&response(&answer)).is_none());
    }

    #[test]
    fn grounded_playback_roles_require_sources_and_review() {
        let mut local = roja();
        local.language_hint=Some("Tamil".into());
        let answer=json!({"album":"Roja","artist":"A. R. Rahman","year":1992,
            "tracks":local.tracks.iter().take(4).map(|t|json!({"title":t.title,"duration":t.duration_secs,"singers":"Singer"})).collect::<Vec<_>>()});
        let mut response=json!({"candidates":[{"content":{"parts":[{"text":answer.to_string()}]}}]});
        assert!(evaluate_gemini_response(&local,&response).unwrap().0.proposal.unwrap().tracks.is_empty());
        response["candidates"][0]["groundingMetadata"]=json!({"groundingChunks":[{"web":{"uri":"https://music.apple.com/us/album/roja/1842069592"}}]});
        local.tracks[0].locked_fields.insert("track_artist".into());
        let (eval,_)=evaluate_gemini_response(&local,&response).unwrap();
        assert_eq!(eval.outcome,MatchOutcome::NeedsReview);
        let proposal=eval.proposal.unwrap();
        assert_eq!(proposal.tracks.len(),3);
        assert!(proposal.tracks.iter().all(|t|t.auto_apply_fields.is_empty() && t.review_fields==["track_artist"] && t.local_track_id!=local.tracks[0].track_id));
    }

    #[test]
    fn audit_records_usage_and_rejection_without_inventing_costs() {
        let db=rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE enrichment_gemini_audit(id INTEGER PRIMARY KEY,release_id,dispatched_at,model,result,usage_json,searches,estimated_token_usd,response_json)").unwrap();
        for model in ["gemini-3.5-flash-lite","unpriced"] {
            Audit{at:10,model:model.into(),result:"invalid_json_or_schema",
                response:json!({"usageMetadata":{"promptTokenCount":100,"candidatesTokenCount":5,"thoughtsTokenCount":3},
                "candidates":[{"groundingMetadata":{"webSearchQueries":["one","two"]}}]})}.save(&db,"r").unwrap();
        }
        let (count,quoted,usd):(i64,i64,f64)=db.query_row("SELECT count(*),count(estimated_token_usd),sum(estimated_token_usd) FROM enrichment_gemini_audit WHERE searches=2 AND result='invalid_json_or_schema'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!((count,quoted),(2,1));
        assert!((usd-0.00005).abs()<1e-10);
    }

    #[test]
    fn partial_credit_without_time_is_review_only() {
        let mut local=roja();
        local.language_hint=Some("Tamil".into());
        let answer=json!({"album":"Roja","artist":"A. R. Rahman","tracks":[{"title":local.tracks[0].title,"singers":"Minmini"}]});
        let response=json!({"candidates":[{"content":{"parts":[{"text":answer.to_string()}]},
            "groundingMetadata":{"groundingChunks":[{"web":{"uri":"https://music.apple.com/us/album/roja/1842069592"}}]}}]});
        let (eval,_)=evaluate_gemini_response(&local,&response).unwrap();
        assert_eq!(eval.outcome,MatchOutcome::NeedsReview);
        let p=eval.proposal.unwrap();
        assert!(p.auto_apply_release_fields.is_empty());
        assert_eq!(p.tracks[0].review_fields,["track_artist"]);
    }

    #[test]
    fn grounded_lookup_skips_provider_success_and_locked_releases() {
        let mut local = roja();
        assert!(!should_lookup(&local, MatchOutcome::AutoApply));
        assert!(should_lookup(&local, MatchOutcome::NoMatch));
        local.album_locked = true;
        assert!(!should_lookup(&local, MatchOutcome::NoMatch));
    }
}
