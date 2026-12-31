//! Final, read-before-close check. Never writes a tag or treats a track status as proof.
use super::matcher::*;
use rusqlite::{params, OptionalExtension, Result, Transaction};
fn same(a: &str, b: &str) -> bool {
    let fold = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    !is_placeholder_value(a) && !a.trim().is_empty() && fold(a) == fold(b)
}
fn album_same(a: &str, b: &str, live: bool) -> bool {
    same(a, b) || b.strip_suffix(" (Original Motion Picture Soundtrack)").is_some_and(|s| same(a,s)) || live && b.strip_suffix(" (Live)").is_some_and(|s| same(a, s))
}
fn existing_roles(artist: &str, candidate: &str, composer: &str) -> bool {
    if is_missing_track_artist(artist)
        || is_missing_track_artist(composer)
        || composer.contains([',', '&'])
    {
        return false;
    }
    let same = super::soundtrack::equivalent_credit;
    let mut parts = candidate
        .split([',', '&', ';'])
        .map(str::trim)
        .collect::<Vec<_>>();
    if parts.iter().filter(|n| same(n, composer)).count() != 1
        || artist.split([',', '&', ';']).any(|n| same(n, composer))
    {
        return false;
    }
    parts.retain(|n| !same(n, composer));
    same(artist, &parts.join(","))
}
fn compatible(t: &TrackProposal, title: &str, artist: &str, wiki: bool, verified: bool) -> bool {
    if t.review_reason.is_some()
        && !(verified
            && matches!(
                t.review_reason.as_deref(),
                Some(
                    "soundtrack_composer_as_track_artist_suspect"
                        | "unverified_performer_roles"
                        | "soundtrack_credit_conflict"
                )
            ))
    {
        return false;
    }
    if !verified
        && (is_missing_track_artist(&t.candidate_artist)
            || !super::soundtrack::equivalent_credit(artist, &t.candidate_artist))
    {
        return false;
    }
    if !wiki && (t.track_distance > 0.14 || !t.track_distance.is_finite()) {
        return false;
    }
    if !wiki && super::soundtrack::version(title) != super::soundtrack::version(&t.candidate_title)
    {
        return false;
    }
    if !wiki
        && !same(title, &t.candidate_title)
        && flexible_text_dist(title, &t.candidate_title) > 0.22
    {
        return false;
    }
    t.review_fields
        .iter()
        .chain(&t.auto_apply_fields)
        .all(|f| match f.as_str() {
            "track_artist" => {
                verified
                    || super::soundtrack::equivalent_credit(
                        artist,
                        t.proposed_artist.as_deref().unwrap_or(&t.candidate_artist),
                    )
                    || same(
                        artist,
                        t.proposed_artist.as_deref().unwrap_or(&t.candidate_artist),
                    )
            }
            "track_title" => same(
                title,
                t.proposed_title.as_deref().unwrap_or(&t.candidate_title),
            ),
            _ => false,
        })
}
pub(super) fn finish(tx: &Transaction, id: &str, sig: &str) -> Result<bool> {
    if sig.is_empty() {
        return Ok(false);
    }
    let Some((json,veto))=tx.query_row("SELECT proposal_json,vetoes_json FROM enrichment_album_state WHERE release_id=?1 AND raw_signature=?2 AND status='needs_review' AND proposal_json IS NOT NULL AND (vetoes_json='[]' OR (json_array_length(vetoes_json)=1 AND json_extract(vetoes_json,'$[0].code')='TRACK_COUNT_MISMATCH'))",params![id,sig],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()? else{return Ok(false)};
    let Ok(mut p) = serde_json::from_str::<AlbumProposal>(&json) else {
        return Ok(false);
    };
    if p.tracks.len() < 3 && !(p.provider=="wikimedia" && p.tracks.len()==2 && p.external_release_id.starts_with("https://en.wikipedia.org/w/index.php?oldid="))
        || p.tracks.len() > 128
        || !matches!(
            p.provider.as_str(),
            "apple_music" | "musicbrainz" | "wikimedia"
        )
    {
        return Ok(false);
    }
    let Some(a) = super::worker::load_local_album_for_matching(tx, id)? else {
        return Ok(false);
    };
    if super::listening::guard(tx, id, &mut p)?
        || a.album_locked
        || !a.locked_release_fields.is_empty()
        || a.is_compilation
        || is_va_artist(&a.artist)
        || has_multi_soundtrack_cues(&a)
        || a.tracks.len() > 128
        || a.tracks.len() < p.tracks.len()
    {
        return Ok(false);
    }
    let mut fields = std::collections::HashMap::new();
    let mut stmt=tx.prepare("SELECT field_name,value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1")?;
    for row in stmt.query_map([id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (k, v) = row?;
        fields.insert(k, v);
    }
    let get = |k: &str| fields.get(k).map(String::as_str);
    let album = get("album").unwrap_or(&a.title);
    let wiki = p.provider == "wikimedia";
    let live = a
        .tracks
        .iter()
        .all(|t| t.title.to_lowercase().contains("(live"));
    let film = wiki
        || super::soundtrack::eligible(&a)
        || has_soundtrack_title_cue(album)
        || p.album.as_deref().is_some_and(has_soundtrack_title_cue);
    let composer = get("composer").unwrap_or("");
    let aa = get("album_artist").unwrap_or(&a.artist);
    let confirmed =
        super::soundtrack::equivalent_credit(aa, composer) && !is_missing_track_artist(aa);
    if film
        && ((!wiki && !(confirmed && p.provider == "apple_music" && veto == "[]"))
            || p.year.is_none() && a.year.is_none() && get("year").is_none()
            || p.composer.is_none() && !a.has_composer && composer.is_empty())
    {
        return Ok(false);
    }
    if !wiki
        && (!p
            .album
            .as_deref()
            .is_some_and(|v| album_same(album, v, live))
            || !p
                .album_artist
                .as_deref()
                .is_some_and(|v| same(get("album_artist").unwrap_or(&a.artist), v)))
    {
        return Ok(false);
    }
    for k in p
        .review_release_fields
        .iter()
        .chain(&p.auto_apply_release_fields)
    {
        let ok = match k.as_str() {
            "album" => p
                .album
                .as_deref()
                .is_some_and(|v| album_same(album, v, live)),
            "album_artist" if wiki && confirmed && p.album_artist.is_none() => true,
            "album_artist" => p
                .album_artist
                .as_deref()
                .is_some_and(|v| same(get(k).unwrap_or(&a.artist), v)),
            "year" => p.year.is_some() && p.year == get(k).and_then(|s| s.parse().ok()).or(a.year),
            "composer" => p
                .composer
                .as_deref()
                .is_some_and(|v| same(get(k).unwrap_or(""), v)),
            "genre" => p
                .genre
                .as_deref()
                .is_some_and(|v| same(get(k).unwrap_or(""), v)),
            _ => false,
        };
        if !ok {
            return Ok(false);
        }
    }
    let mut q=tx.prepare("SELECT COALESCE(n.value_text,t.title,''),COALESCE(m.value_text,t.artist_credit,''),COALESCE(s.status='resolved_auto' AND s.provider='wikimedia' AND m.provider='wikimedia' AND m.source_signature=?2 AND s.resolution_route='wikimedia_credit_auto',0)
 FROM tracks t LEFT JOIN metadata_overlays m ON m.entity_id=t.id AND m.entity_type='track' AND m.field_name='track_artist'
 LEFT JOIN metadata_overlays n ON n.entity_id=t.id AND n.entity_type='track' AND n.field_name='track_title'
 LEFT JOIN enrichment_track_state s ON s.track_id=t.id AND s.release_id=t.release_id WHERE t.id=?1 AND t.is_online<>0")?;
    let mut matched = 0;
    for t in &a.tracks {
        let (title, artist, verified) = q.query_row(params![t.track_id, sig], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
            ))
        })?;
        if !t.locked_fields.is_empty()
            || t.is_compilation
            || is_placeholder_value(&title)
            || is_missing_track_artist(&artist)
        {
            return Ok(false);
        }
        if let Some(tp) = p.tracks.iter_mut().find(|u| u.local_track_id == t.track_id) {
            let preserved = !wiki && film && confirmed && existing_roles(&artist,&tp.candidate_artist,composer);
            if !compatible(tp, &title, &artist, wiki, verified || preserved) {
                return Ok(false);
            }
            if preserved {tp.proposed_artist=None;tp.auto_apply_fields.retain(|f| f!="track_artist");}
            tp.review_fields.clear();
            tp.review_reason = None;
            matched += 1;
        } else if !wiki || !verified && !(p.tracks.len()*2>a.tracks.len()
            && !super::soundtrack::ambiguous(&a,t) && !a.placeholder_title_track_ids.contains(&t.track_id)
            && !super::soundtrack::equivalent_credit(&artist,aa)
            && tx.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1 AND title=?2 AND artist_credit=?3 AND length(trim(?3))>=3 AND NOT EXISTS (SELECT 1 FROM enrichment_track_state WHERE track_id=?1 AND reason_code IN ('duplicate_title_on_release','unverified_performer_roles')))",params![t.track_id,title,artist],|r|r.get::<_,bool>(0))?
            && !is_va_artist(&artist) && !composer.is_empty() && !artist.split([',','&']).any(|n|super::soundtrack::equivalent_credit(n,composer))
            && !super::soundtrack::equivalent_credit(&artist,composer)) {
            return Ok(false);
        }
    }
    if matched != p.tracks.len() {
        return Ok(false);
    }
    let mut doc: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    doc["reviewReleaseFields"] = serde_json::json!([]);
    doc["tracks"] = serde_json::json!(p.tracks);
    doc["reconciled"] = serde_json::json!(true);
    super::schema::mark_curate_queue_projection_stale(tx, id)?;
    Ok(tx.execute("UPDATE enrichment_album_state SET status='auto_applied',vetoes_json='[]',proposal_json=?2,next_retry_at=0,last_error=NULL,updated_at=CURRENT_TIMESTAMP WHERE release_id=?1 AND status='needs_review' AND vetoes_json=?3",params![id,doc.to_string(),veto])?==1)
}

#[test]
fn preserve_existing_duet_only_with_exact_roles() {
    assert!(existing_roles(
        "Singer One & Singer Two",
        "Composer, Singer Two, Singer One",
        "Composer"
    ));
    assert!(!existing_roles(
        "Singer One",
        "Composer, Singer Two, Singer One",
        "Composer"
    ));
    assert!(!existing_roles(
        "Composer",
        "Composer, Singer Two",
        "Composer"
    ));
}

#[test]
fn transition_audit_retains_prior_state_and_reason() -> Result<()> {
    let c = rusqlite::Connection::open_in_memory()?;
    super::schema::ensure_schema(&c)?;
    c.execute_batch(r#"INSERT INTO enrichment_album_state(release_id,status) VALUES('one','auto_applied');
 UPDATE enrichment_album_state SET status='needs_review',proposal_json='{"tracks":[{"reviewReason":"duplicate_title_on_release"}]}';
 UPDATE enrichment_album_state SET status='needs_review';"#)?;
    assert_eq!(c.query_row("SELECT count(*) FROM enrichment_album_transitions WHERE previous_status='auto_applied' AND reason='duplicate_title_on_release'",[],|r|r.get::<_,i64>(0))?,1);
    Ok(())
}
