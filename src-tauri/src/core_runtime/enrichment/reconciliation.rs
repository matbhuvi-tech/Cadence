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
    same(a, b) || live && b.strip_suffix(" (Live)").is_some_and(|s| same(a, s))
}
fn compatible(t: &TrackProposal, title: &str, artist: &str, wiki: bool, verified: bool) -> bool {
    if t.review_reason.is_some()
        && !(verified
            && t.review_reason.as_deref() == Some("soundtrack_composer_as_track_artist_suspect"))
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
    if p.tracks.len() < 3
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
    if film
        && (!wiki
            || p.year.is_none() && a.year.is_none()
            || p.composer.is_none() && !a.has_composer)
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
            if !compatible(tp, &title, &artist, wiki, verified) {
                return Ok(false);
            }
            tp.review_fields.clear();
            tp.review_reason = None;
            matched += 1;
        } else if !verified || !wiki {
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
