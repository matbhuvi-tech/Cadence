use rusqlite::{params, Connection, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) fn schema(c: &Connection) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS enrichment_field_counts(
 at INTEGER, channel TEXT, step TEXT, field TEXT, n INTEGER NOT NULL,
 PRIMARY KEY(at,channel,step,field)) WITHOUT ROWID;
 CREATE TABLE IF NOT EXISTS enrichment_field_start(id INTEGER PRIMARY KEY, started INTEGER);
 INSERT OR IGNORE INTO enrichment_field_start VALUES(1,unixepoch());",
    )
}
type Values = BTreeMap<(String, String, String), (String, String)>;
// Restrict the comparison to the album being committed or the single recording.
pub(super) fn read(c: &Connection, id: &str, track: Option<&str>) -> Result<Values> {
    let mut q=c.prepare_cached("SELECT entity_type,entity_id,field_name,coalesce(value_text,''),coalesce(provider,'other')
 FROM metadata_overlays WHERE origin='auto' AND entity_type='release' AND entity_id=?1
 UNION ALL SELECT entity_type,entity_id,field_name,coalesce(value_text,''),coalesce(provider,'other')
 FROM metadata_overlays WHERE origin='auto' AND entity_type='track' AND entity_id IN
 (SELECT id FROM tracks WHERE release_id=?1 AND ?2 IS NULL UNION ALL SELECT ?2 WHERE ?2 IS NOT NULL)")?;
    let rows = q.query_map(params![id, track], |r| {
        Ok(((r.get(0)?, r.get(1)?, r.get(2)?), (r.get(3)?, r.get(4)?)))
    })?;
    rows.collect()
}
#[derive(Default)]
pub(super) struct Transfers {
    moves: BTreeMap<String, i64>,
    pub cached: HashSet<String>,
    pub aligned: HashSet<String>,
    pub track_review: bool,
}
impl Transfers {
    pub fn clear_handoffs(&mut self) {
        self.moves.clear();
    }
    pub fn advance(&mut self, step: &str, p: Option<&AlbumProposal>) {
        let Some(p) = p else { return };
        let n = p
            .review_release_fields
            .iter()
            .filter(|f| !p.auto_apply_release_fields.contains(f))
            .count()
            + p.tracks
                .iter()
                .map(|t| {
                    t.review_fields
                        .iter()
                        .filter(|f| !t.auto_apply_fields.contains(f))
                        .count()
                })
                .sum::<usize>();
        if n > 0 {
            self.moves.insert(
                if self.cached.contains(step) {
                    "reuse".into()
                } else {
                    step.to_owned()
                },
                n as i64,
            );
        }
    }
}
pub(super) fn record(
    c: &Connection,
    id: &str,
    track: Option<&str>,
    channel: &str,
    before: Values,
    proposal: Option<&AlbumProposal>,
    moves: Transfers,
) -> Result<()> {
    let now = super::schema::epoch_secs();
    // Fold older minutes into a lifetime bucket without retaining item identifiers.
    let expired: Option<i64> = c.query_row(
        "SELECT min(at) FROM enrichment_field_counts WHERE at>0 AND at<?1",
        [now - 86400],
        |r| r.get(0),
    )?;
    if let Some(at) = expired {
        c.execute("INSERT INTO enrichment_field_counts SELECT 0,channel,step,field,n FROM enrichment_field_counts WHERE at=?1 ON CONFLICT DO UPDATE SET n=n+excluded.n",[at])?;
        c.execute("DELETE FROM enrichment_field_counts WHERE at=?1", [at])?;
    }
    let mut counts = BTreeMap::new();
    for (key, (value, provider)) in read(c, id, track)? {
        if value.is_empty() || before.get(&key).is_some_and(|old| old.0 == value) {
            continue;
        }
        let step =
            if key.2 == "track_artist" && provider == "wikimedia" && moves.aligned.contains(&key.1)
            {
                if moves.cached.contains("qwen") {
                    "reuse"
                } else {
                    "qwen"
                }
            } else if moves.cached.contains(&provider) {
                "reuse"
            } else {
                match provider.as_str() {
                    "gemini_corrob" => "gemini",
                    "wikipedia" => "wikimedia",
                    p => p,
                }
            };
        *counts.entry((step.to_string(), key.2)).or_insert(0i64) += 1;
    }
    // A provider call alone is never evidence that a field moved on.
    if let Some(p) = proposal {
        let dest:String=c.query_row("SELECT CASE WHEN status='needs_review' AND next_retry_at=0 THEN CASE WHEN ?2='quick' THEN 'handoff' ELSE 'review' END ELSE '' END FROM enrichment_album_state WHERE release_id=?1",params![id,channel],|r|r.get(0))?;
        if !dest.is_empty() {
            let mut fields = std::collections::BTreeSet::new();
            for f in &p.review_release_fields {
                if !p.auto_apply_release_fields.contains(f) {
                    fields.insert((id, f));
                }
            }
            for t in &p.tracks {
                for f in &t.review_fields {
                    if !t.auto_apply_fields.contains(f) {
                        fields.insert((t.local_track_id.as_str(), f));
                    }
                }
            }
            for (_, f) in fields {
                *counts.entry((dest.clone(), f.clone())).or_default() += 1;
            }
        }
    }
    if moves.track_review {
        counts.insert(("review".into(), "track_artist".into()), 1);
    }
    for (step, n) in moves.moves {
        counts.insert((step, "moved".to_string()), n);
    }
    for ((step, field), n) in counts {
        c.execute("INSERT INTO enrichment_field_counts VALUES(?,?,?,?,?) ON CONFLICT DO UPDATE SET n=n+excluded.n",params![now-now%60,channel,step,field,n])?;
    }
    Ok(())
}
pub(super) fn summary(c: &Connection, now: i64) -> Result<Value> {
    let start: i64 = c.query_row(
        "SELECT started FROM enrichment_field_start WHERE id=1",
        [],
        |r| r.get(0),
    )?;
    let mut out = json!({"since":start});
    let mut q=c.prepare("SELECT channel,step,field,sum(n),sum(n*(at>=?1)),sum(n*(at>=?2)),sum(n*(at>=?3)) FROM enrichment_field_counts GROUP BY 1,2,3")?;
    let mut rows = q.query(params![now - 3600, now - 28800, now - 86400])?;
    while let Some(r) = rows.next()? {
        let (ch, s, f): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        for (i, w) in ["all", "1h", "8h", "24h"].iter().enumerate() {
            out[*w][&ch][&s][&f] = json!(r.get::<_, i64>(3 + i)?);
        }
    }
    Ok(out)
}

use super::{matcher::*, soundtrack, wikimedia::SoundtrackCredit};
use std::collections::HashSet;
pub(super) fn prepare(
    a: &LocalAlbum,
    e: &mut MatchEvaluation,
    rows: &[SoundtrackCredit],
    wiki: &mut HashSet<String>,
) -> bool {
    if !soundtrack::eligible(a)
        || e.vetoes
            .iter()
            .any(|v| v.code != VetoCode::TrackCountMismatch)
    {
        return false;
    }
    let Some(p) = e.proposal.as_mut() else {
        return false;
    };
    let confirmed = (p.provider == "wikimedia"
        && rows
            .iter()
            .any(|r| r.film_evidence && r.source_url == p.external_release_id))
        || (p.provider == "apple_music"
            && (has_soundtrack_title_cue(p.album.as_deref().unwrap_or(""))
                || has_soundtrack_title_cue(&a.title))
            && e.outcome == MatchOutcome::AutoApply);
    if !confirmed {
        return false;
    }
    for t in &mut p.tracks {
        let Some(local) = a.tracks.iter().find(|l| l.track_id == t.local_track_id) else {
            continue;
        };
        if soundtrack::ambiguous(a, local) || t.review_reason.is_some() {
            continue;
        }
        let mut matched = rows.iter().filter(|r| {
            r.film_evidence
                && r.source_url == p.external_release_id
                && normalize_alnum_string(&r.title) == normalize_alnum_string(&local.title)
                && r.seconds
                    .is_none_or(|s| (local.duration_secs - s as f64).abs() <= 10.)
        });
        if let Some(r) = matched.next() {
            if r.lyricist
                .as_deref()
                .is_some_and(|s| s.len() <= 200 && super::discovery::singer(s) == Some(s))
                && matched.all(|m| m.lyricist == r.lyricist && m.artist == r.artist)
            {
                t.lyricist = r.lyricist.clone();
                wiki.insert(t.local_track_id.clone());
            }
        }
    }
    let genre = !a.locked_release_fields.contains("genre");
    if genre {
        p.genre = Some("Tamil Film Soundtrack".into());
        p.review_release_fields.retain(|k| k != "genre");
        if !p.auto_apply_release_fields.iter().any(|k| k == "genre") {
            p.auto_apply_release_fields.push("genre".into());
        }
    }
    for (key, missing) in [("year", a.year.is_none()), ("composer", !a.has_composer)] {
        if missing
            && !a.locked_release_fields.contains(key)
            && !p
                .auto_apply_release_fields
                .iter()
                .chain(&p.review_release_fields)
                .any(|k| k == key)
        {
            p.review_release_fields.push(key.into());
            e.outcome = MatchOutcome::NeedsReview;
        }
    }
    genre
}
pub(super) fn supplement(
    a: &LocalAlbum,
    p: &mut AlbumProposal,
    extra: &AlbumProposal,
    fields: &mut HashSet<&'static str>,
) -> bool {
    let mut changed = false;
    for t in &mut p.tracks {
        if t.lyricist.is_none() && t.review_reason.is_none() {
            t.lyricist = extra
                .tracks
                .iter()
                .find(|q| q.local_track_id == t.local_track_id)
                .and_then(|q| q.lyricist.clone());
            changed |= t.lyricist.is_some();
        }
    }
    // Retain the original provider for already established fields.
    for key in ["composer", "year"] {
        if a.locked_release_fields.contains(key)
            || !p.review_release_fields.iter().any(|k| k == key)
        {
            continue;
        }
        match key {
            "composer"
                if !a.has_composer
                    && extra.composer.as_deref().is_some_and(|v| {
                        soundtrack::equivalent_credit(
                            v,
                            p.album_artist.as_deref().unwrap_or(&a.artist),
                        )
                    }) =>
            {
                p.composer = extra.composer.clone()
            }
            "year"
                if a.year.is_none()
                    && extra.year.is_some()
                    && p.year.is_none_or(|y| Some(y) == extra.year) =>
            {
                p.year = extra.year
            }
            _ => continue,
        }
        p.review_release_fields.retain(|k| k != key);
        p.auto_apply_release_fields.push(key.into());
        fields.insert(key);
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changes_are_transactional_and_idempotent() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        schema(&db)?;
        db.execute_batch(
            "CREATE TABLE tracks(id,release_id);
 CREATE TABLE metadata_overlays(entity_type,entity_id,field_name,value_text,provider,origin);
 INSERT INTO tracks VALUES('t','r');
 INSERT INTO metadata_overlays VALUES('release','r','year','1999','local','user');",
        )?;
        let tx = db.transaction()?;
        let before = read(&tx, "r", None)?;
        tx.execute_batch("INSERT INTO metadata_overlays VALUES('track','t','track_artist','Singer','gemini_corrob','auto');")?;
        record(&tx, "r", None, "deep", before, None, Default::default())?;
        record(
            &tx,
            "r",
            Some("t"),
            "deep",
            read(&tx, "r", Some("t"))?,
            None,
            Default::default(),
        )?;
        let now = super::super::schema::epoch_secs();
        assert_eq!(
            summary(&tx, now)?["1h"]["deep"]["gemini"]["track_artist"],
            1
        );
        assert_eq!(
            summary(&tx, now + 4000)?["1h"]["deep"]["gemini"]["track_artist"],
            0
        );
        assert_eq!(
            summary(&tx, now + 4000)?["8h"]["deep"]["gemini"]["track_artist"],
            1
        );
        tx.execute(
            "INSERT INTO enrichment_field_counts VALUES(1,'deep','gemini','year',3)",
            [],
        )?;
        record(
            &tx,
            "r",
            Some("t"),
            "deep",
            read(&tx, "r", Some("t"))?,
            None,
            Default::default(),
        )?;
        assert_eq!(summary(&tx, now)?["all"]["deep"]["gemini"]["year"], 3);
        assert_eq!(summary(&tx, now)?["24h"]["deep"]["gemini"]["year"], 0);
        tx.rollback()?;
        assert!(summary(&db, now)?["all"].is_null());
        Ok(())
    }
}
