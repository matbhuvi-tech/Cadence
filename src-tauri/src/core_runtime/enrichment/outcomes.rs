use rusqlite::{params, Connection, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) fn schema(c: &Connection) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS enrichment_field_routes(
 at INTEGER, channel TEXT, step TEXT, field TEXT, n INTEGER NOT NULL,
 PRIMARY KEY(at,channel,step,field)) WITHOUT ROWID;
 CREATE TABLE IF NOT EXISTS enrichment_field_start(id INTEGER PRIMARY KEY, started INTEGER);
 INSERT OR IGNORE INTO enrichment_field_start VALUES(2,unixepoch());",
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

// Entity identifiers exist only for this transaction. Empty item denotes the release.
type Field = (String, String);
type Counts = BTreeMap<(String, String), i64>;
#[derive(Default)]
pub(super) struct Transfers {
    paths: BTreeMap<Field, Vec<String>>,
    pub cached: HashSet<String>,
    pub aligned: HashSet<String>,
    pub consensus: BTreeMap<Field, &'static str>,
    pub research: BTreeMap<(String, String), String>,
    pub research_search: Option<&'static str>,
    pub pending_tracks: HashSet<String>,
    pub track_result: Option<&'static str>,
}
pub(super) fn proposed(p: &AlbumProposal) -> BTreeMap<Field, bool> {
    let mut result = BTreeMap::new();
    let mut add = |item: &str, review: &[String], auto: &[String]| {
        for f in review.iter().chain(auto) {
            result.insert((item.to_owned(), f.clone()), auto.contains(f));
        }
    };
    add("", &p.review_release_fields, &p.auto_apply_release_fields);
    for t in &p.tracks {
        add(&t.local_track_id, &t.review_fields, &t.auto_apply_fields);
    }
    result
}
impl Transfers {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
    pub fn finish_track(&self, c: &Connection, id: &str, result: &str) -> Result<()> {
        let mut counts = Counts::new();
        let fallback = ["tracks".to_string()];
        let path = self
            .paths
            .get(&(id.into(), "track_artist".into()))
            .map(Vec::as_slice)
            .unwrap_or(&fallback);
        tally(&mut counts, path, "track_artist", result);
        if c.is_autocommit() {
            let tx = c.unchecked_transaction()?;
            persist(&tx, "deep", super::schema::epoch_secs(), counts)?;
            return tx.commit();
        }
        persist(c, "deep", super::schema::epoch_secs(), counts)
    }
    pub fn visit(&mut self, item: &str, field: &str, step: &str) {
        let step = if step != "qwen" && self.cached.contains(step) {
            "reuse"
        } else {
            step
        };
        let path = self.paths.entry((item.into(), field.into())).or_default();
        if path.last().is_none_or(|x| x != step) {
            path.push(step.into());
        }
    }
    pub fn advance(&mut self, next: &str, p: Option<&AlbumProposal>) {
        let Some(p) = p else { return };
        for (key, auto) in proposed(p) {
            let (item, f) = &key;
            if !self.paths.contains_key(&key) {
                self.visit(item, f, &p.provider);
            }
            if !auto {
                self.visit(item, f, next);
            }
        }
    }
}
fn tally(counts: &mut Counts, path: &[String], field: &str, outcome: &str) {
    for (i, step) in path.iter().enumerate() {
        let mut bump = |name: String| *counts.entry((step.clone(), name)).or_default() += 1;
        bump(format!("received:{field}"));
        if let Some(next) = path.get(i + 1) {
            bump("moved".into());
            bump(format!("via:{next}:{field}"));
        } else if outcome == "applied" {
            bump(format!("applied:{field}"));
        } else {
            bump(format!("{outcome}:{field}"));
            if matches!(outcome, "handoff" | "review") {
                *counts.entry((outcome.into(), field.into())).or_default() += 1;
            }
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
    mut moves: Transfers,
) -> Result<()> {
    let now = super::schema::epoch_secs();
    // Fold older minutes into a lifetime bucket without retaining item identifiers.
    let expired: Option<i64> = c.query_row(
        "SELECT min(at) FROM enrichment_field_routes WHERE at>0 AND at<?1",
        [now - 86400],
        |r| r.get(0),
    )?;
    if let Some(at) = expired {
        c.execute("INSERT INTO enrichment_field_routes SELECT 0,channel,step,field,n FROM enrichment_field_routes WHERE at=?1 ON CONFLICT DO UPDATE SET n=n+excluded.n",[at])?;
        c.execute("DELETE FROM enrichment_field_routes WHERE at=?1", [at])?;
    }
    let mut counts = Counts::new();
    let mut saved = BTreeMap::new();
    let after = read(c, id, track)?;
    for (key, (value, provider)) in &after {
        if value.is_empty() || before.get(key).is_some_and(|old| &old.0 == value) {
            continue;
        }
        let step =
            if key.2 == "track_artist" && provider == "wikimedia" && moves.aligned.contains(&key.1)
            {
                if moves.cached.contains("qwen") {
                    "reuse"
                } else {
                    "alignment"
                }
            } else if provider == "qwen"
                && moves
                    .research
                    .get(&(
                        if key.0 == "release" {
                            String::new()
                        } else {
                            key.1.clone()
                        },
                        key.2.clone(),
                    ))
                    .is_some_and(|s| s == "cached")
            {
                "reuse"
            } else if provider != "qwen" && moves.cached.contains(provider) {
                "reuse"
            } else {
                match provider.as_str() {
                    "gemini_corrob" => "gemini",
                    "wikipedia" => "wikimedia",
                    p => p,
                }
            };

        let item = if key.0 == "release" {
            String::new()
        } else {
            key.1.clone()
        };
        saved.insert((item, key.2.clone()), step.to_owned());
    }
    for item in std::mem::take(&mut moves.pending_tracks) {
        moves.visit(&item, "track_artist", "tracks");
    }
    let final_fields = proposal.map(proposed).unwrap_or_default();
    if let Some(p) = proposal {
        for key in final_fields.keys() {
            if !moves.paths.contains_key(key) {
                moves.visit(&key.0, &key.1, &p.provider);
            }
        }
    }
    let mut disposition = "skipped";
    if track.is_none() && !moves.paths.is_empty() {
        let (status, retry): (String, i64) = c.query_row(
            "SELECT status,next_retry_at FROM enrichment_album_state WHERE release_id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        disposition = match status.as_str() {
            _ if retry > 0 => "pending",
            "needs_review" if channel == "quick" => "handoff",
            "needs_review" => "review",
            "failed" => "blocked",
            "auto_applied" => "accepted",
            _ => "unmatched",
        };
    }
    for (k, source) in &saved {
        let path = moves.paths.entry(k.clone()).or_default();
        // An earlier source may supply the value confirmed by a later step.
        *counts.entry((source.clone(), k.1.clone())).or_default() += 1;
        if !path.contains(source) {
            path.push(source.clone());
        }
    }
    if let Some(state) = moves.research_search {
        counts.insert(("qwen".into(), format!("search:{state}")), 1);
    }
    for (key, status) in &moves.research {
        let mut note = |metric: &str| {
            *counts
                .entry(("qwen".into(), format!("audit:{metric}:{}", key.1)))
                .or_default() += 1
        };
        note("received");
        if matches!(status.as_str(), "abstained" | "resolved" | "rejected") {
            note("investigated");
        }
        note(status);
        if moves
            .paths
            .get(key)
            .is_some_and(|path| path.iter().any(|step| step == "gemini"))
        {
            note("escalated");
        }
    }
    for (key, path) in moves.paths {
        let (item, f) = &key;
        let outcome = if saved.contains_key(&key) {
            "applied"
        } else if track.is_none() && path.last().is_some_and(|s| s == "tracks") {
            "pending"
        } else if let Some(result) = moves.track_result {
            result
        } else if !final_fields.contains_key(&key) && matches!(disposition, "pending" | "blocked") {
            disposition
        } else if !final_fields.contains_key(&key) {
            "superseded"
        } else if final_fields[&key] {
            let p = proposal.unwrap();
            let candidate = if item.is_empty() {
                match f.as_str() {
                    "album" => p.album.clone(),
                    "album_artist" => p.album_artist.clone(),
                    "year" => p.year.map(|y| y.to_string()),
                    "genre" => p.genre.clone(),
                    "composer" => p.composer.clone(),
                    _ => None,
                }
            } else {
                p.tracks
                    .iter()
                    .find(|t| &t.local_track_id == item)
                    .and_then(|t| match f.as_str() {
                        "track_title" => t.proposed_title.clone(),
                        "track_artist" => t.proposed_artist.clone(),
                        "lyricist" => t.lyricist.clone(),
                        _ => None,
                    })
            };
            let entity = if item.is_empty() {
                ("release".into(), id.to_owned(), f.clone())
            } else {
                ("track".into(), item.clone(), f.clone())
            };
            if candidate
                .is_some_and(|v| !v.is_empty() && after.get(&entity).is_some_and(|a| a.0 == v))
            {
                "same"
            } else {
                "skipped"
            }
        } else {
            disposition
        };
        tally(&mut counts, &path, f, outcome);
    }
    persist(c, channel, now, counts)
}
fn persist(c: &Connection, channel: &str, now: i64, counts: Counts) -> Result<()> {
    for ((step, field), n) in counts {
        c.execute("INSERT INTO enrichment_field_routes VALUES(?,?,?,?,?) ON CONFLICT DO UPDATE SET n=n+excluded.n",params![now-now%60,channel,step,field,n])?;
    }
    Ok(())
}
pub(super) fn summary(c: &Connection, now: i64) -> Result<Value> {
    let start: i64 = c.query_row(
        "SELECT started FROM enrichment_field_start WHERE id=2",
        [],
        |r| r.get(0),
    )?;
    let mut out = json!({"since":start,"routes":true});
    let mut q=c.prepare("SELECT channel,step,field,sum(n),sum(n*(at>=?1)),sum(n*(at>=?2)),sum(n*(at>=?3)) FROM enrichment_field_routes GROUP BY 1,2,3")?;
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
    if !soundtrack::eligible(a) || !super::field_research::permitted(e) {
        return false;
    }
    let Some(p) = e.proposal.as_mut() else {
        return false;
    };
    let wiki_anchors = rows
        .iter()
        .filter(|r| r.film_evidence && r.source_url == p.external_release_id)
        .filter(|r| {
            a.tracks.iter().any(|t| {
                !is_placeholder_value(&t.title) && flexible_text_dist(&t.title, &r.title) <= 0.15
            })
        })
        .map(|r| normalize_alnum_string(&r.title))
        .collect::<HashSet<_>>()
        .len();
    let confirmed = (p.provider == "wikimedia"
        && (wiki_anchors >= 2
            || (e.vetoes.iter().all(|v| v.code == VetoCode::TrackCountMismatch)
                && rows
                    .iter()
                    .any(|r| r.film_evidence && r.source_url == p.external_release_id))))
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
            "INSERT INTO enrichment_field_routes VALUES(1,'deep','gemini','year',3)",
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
    #[test]
    fn every_received_field_has_one_exit() -> Result<()> {
        let db = Connection::open_in_memory()?;
        schema(&db)?;
        let mut counts = Counts::new();
        for i in 0..108 {
            let mut path = vec!["apple_music".into(), "wikimedia".into()];
            let outcome = match i {
                0..=2 => "applied",
                3..=4 => {
                    path.push("qwen".into());
                    "review"
                }
                5 => "same",
                6 => "superseded",
                _ => "pending",
            };
            tally(&mut counts, &path, "track_artist", outcome);
        }
        persist(&db, "deep", 120, counts)?;
        let data = summary(&db, 130)?;
        let rows = &data["1h"]["deep"];
        assert_eq!(rows["apple_music"]["via:wikimedia:track_artist"], 108);
        let w = &rows["wikimedia"];
        assert_eq!(w["received:track_artist"], 108);
        assert_eq!(w["applied:track_artist"], 3);
        assert_eq!(w["via:qwen:track_artist"], 2);
        assert_eq!(w["pending:track_artist"], 101);
        assert_eq!(rows["review"]["track_artist"], 2);
        Ok(())
    }

    #[test]
    fn cached_retry_tracks_distinct_fields_once_per_attempt() -> Result<()> {
        let db = Connection::open_in_memory()?;
        schema(&db)?;
        let mut m = Transfers::default();
        m.cached.insert("wikimedia".into());
        m.visit("t", "track_artist", "wikimedia");
        m.visit("t", "track_artist", "wikimedia");
        m.visit("t", "track_artist", "qwen");
        m.finish_track(&db, "t", "pending")?;
        m.finish_track(&db, "t", "review")?;
        let data = summary(&db, super::super::schema::epoch_secs())?;
        let rows = &data["all"]["deep"];
        assert_eq!(rows["reuse"]["received:track_artist"], 2);
        assert_eq!(rows["qwen"]["pending:track_artist"], 1);
        assert_eq!(rows["qwen"]["review:track_artist"], 1);
        Ok(())
    }
    #[test]
    fn decision_and_value_source_stay_separate() -> Result<()> {
        let db = Connection::open_in_memory()?;
        schema(&db)?;
        db.execute_batch(
            "CREATE TABLE tracks(id,release_id);
        CREATE TABLE metadata_overlays(entity_type,entity_id,field_name,value_text,provider,origin);
        CREATE TABLE enrichment_album_state(release_id,status,next_retry_at);
        INSERT INTO enrichment_album_state VALUES('r','needs_review',0);
        INSERT INTO metadata_overlays VALUES('release','r','year','1997','apple_music','auto'),
        ('release','r','album','Film','apple_music','auto');",
        )?;
        let mut p = AlbumProposal {
            provider: "apple_music".into(),
            album: Some("Film".into()),
            review_release_fields: vec!["year".into(), "composer".into()],
            auto_apply_release_fields: vec!["album".into()],
            ..Default::default()
        };
        let mut m = Transfers::default();
        m.advance("wikimedia", Some(&p));
        p.review_release_fields.remove(0);
        p.auto_apply_release_fields.push("year".into());
        let mut before = read(&db, "r", None)?;
        before.retain(|k, _| k.2 == "album");
        record(&db, "r", None, "deep", before, Some(&p), m)?;
        let data = summary(&db, super::super::schema::epoch_secs())?;
        let rows = &data["all"]["deep"];
        assert_eq!(rows["apple_music"]["same:album"], 1);
        assert_eq!(rows["apple_music"]["year"], 1);
        assert_eq!(rows["apple_music"]["moved"], 2);
        assert_eq!(rows["wikimedia"]["applied:year"], 1);
        assert_eq!(rows["wikimedia"]["review:composer"], 1);
        assert!(rows["wikimedia"]["moved"].is_null());
        Ok(())
    }
}
