//! Last check against original file evidence, independent of provider and overlays.
use super::{
    matcher::*, schema::is_entity_or_field_user_locked as locked, soundtrack::equivalent_credit,
};
use rusqlite::{params, Connection, OptionalExtension, Result, Transaction};

const LISTEN: &str = "duplicate_title_on_release";
struct File {
    id: String,
    base: String,
    name: String,
    artist: String,
    genre: String,
    album_artist: String,
    year: Option<i32>,
    composer: String,
}
fn base(title: &str) -> String {
    let lower = title.to_lowercase();
    let words = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .skip_while(|w| w.chars().all(|c| c.is_ascii_digit()));
    let mut v: Vec<_> = words.collect();
    while v.len() > 1
        && (matches!(
            *v.last().unwrap(),
            "take"
                | "repeat"
                | "new"
                | "unplugged"
                | "acoustic"
                | "alternate"
                | "version"
                | "male"
                | "female"
                | "duet"
                | "solo"
                | "sad"
                | "happy"
                | "reprise"
                | "instrumental"
                | "remix"
                | "mix"
                | "bit"
                | "karaoke"
        ) || v.last().unwrap().chars().all(|c| c.is_ascii_digit()))
    {
        v.pop();
    }
    v.join("")
}
fn files(c: &Connection, id: &str) -> Result<Vec<File>> {
    let mut q=c.prepare("SELECT id,coalesce(title,''),coalesce(file_name,''),coalesce(artist_credit,''),coalesce(genre,''),coalesce(album_artist,''),release_year,coalesce(composer,'') FROM tracks WHERE release_id=?1 AND is_online<>0")?;
    let rows = q.query_map([id], |r| {
        let name: String = r.get(2)?;
        let title: String = r.get(1)?;
        let stem = name.rsplit_once('.').map_or(name.as_str(), |x| x.0);
        let base = base(if title.trim().is_empty() || is_placeholder_value(&title) {
            stem
        } else {
            &title
        });
        Ok(File {
            id: r.get(0)?,
            base,
            name,
            artist: r.get(3)?,
            genre: r.get(4)?,
            album_artist: r.get(5)?,
            year: r.get(6)?,
            composer: r.get(7)?,
        })
    })?;
    rows.collect()
}
fn markers(s: &str) -> Vec<String> {
    let mut v = super::soundtrack::version(s);
    v.retain(|w| w != "version" && !w.chars().all(|c| c.is_ascii_digit()));
    if s.split(|c: char| !c.is_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case("new"))
    {
        v.push("new".into());
    }
    v
}
fn needs_listen(rows: &[File], id: &str, title: &str, singer: &str) -> bool {
    let Some(f) = rows.iter().find(|f| f.id == id) else {
        return true;
    };
    if f.base.is_empty() {
        return false;
    }
    let others: Vec<_> = rows
        .iter()
        .filter(|x| x.id != id && x.base == f.base)
        .collect();
    if others.is_empty() {
        return false;
    }
    // A filename that uniquely identifies the vocalist is direct local evidence.
    let name = normalize_alnum_string(&f.name);
    let artist = normalize_alnum_string(singer);
    if artist.len() >= 4
        && name.contains(&artist)
        && others
            .iter()
            .all(|x| !normalize_alnum_string(&x.name).contains(&artist))
    {
        return false;
    }
    let m = markers(&f.name);
    // A distinct, standalone first name before the separator can be a
    // shortened solo credit. Require the version label to agree as well.
    if let Some((prefix, _)) = f.name.split_once(" - ") {
        let short = normalize_alnum_string(prefix);
        if short.len() >= 6
            && m == markers(title)
            && !singer.contains([',', '&', ';'])
            && singer
                .split_whitespace()
                .next()
                .is_some_and(|v| normalize_alnum_string(v) == short)
            && others
                .iter()
                .all(|x| !normalize_alnum_string(&x.name).contains(&short))
        {
            return false;
        }
    }
    if m != markers(title) || others.iter().any(|x| markers(&x.name) == m) {
        return true;
    }
    // "Reprise" alone cannot settle a disagreement about who sings it.
    let key = normalize_alnum_string(&f.artist);
    if !is_missing_track_artist(&f.artist)
        && !equivalent_credit(&f.artist, singer)
        && !singer
            .split([',', '&'])
            .map(normalize_alnum_string)
            .all(|s| !s.is_empty() && key.contains(&s))
    {
        return true;
    }
    false
}
pub(super) fn track_hold(
    c: &Connection,
    rid: &str,
    id: &str,
    title: &str,
    singer: &str,
) -> Result<bool> {
    Ok(needs_listen(&files(c, rid)?, id, title, singer))
}
fn hold(list: &mut Vec<String>, review: &mut Vec<String>, field: &str) {
    list.retain(|s| s != field);
    if !review.iter().any(|s| s == field) {
        review.push(field.into());
    }
}
pub(super) fn guard(c: &Connection, id: &str, p: &mut AlbumProposal) -> Result<bool> {
    let rows = files(c, id)?;
    if rows.is_empty() {
        return Ok(false);
    }
    let mut blocked = false;
    let mut q=c.prepare("SELECT field_name,value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1")?;
    let fields = q
        .query_map([id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<std::collections::HashMap<_, _>>>()?;
    let field = |s: &str| fields.get(s).map(String::as_str).unwrap_or("");
    let wiki = p.provider == "wikimedia";
    let film = wiki
        || p.album.as_deref().is_some_and(has_soundtrack_title_cue)
        || has_soundtrack_title_cue(field("album"))
        || [
            field("genre"),
            p.genre.as_deref().unwrap_or(""),
            &rows[0].genre,
        ]
        .iter()
        .any(|v| v.to_lowercase().contains("tamil"));
    let aa = p.album_artist.as_deref().unwrap_or(field("album_artist"));
    for t in &mut p.tracks {
        let artist = t.proposed_artist.as_deref().unwrap_or(&t.candidate_artist);
        let listen = needs_listen(&rows, &t.local_track_id, &t.candidate_title, artist);
        let reason = if listen {
            LISTEN
        } else if film
            && p.provider == "apple_music"
            && [
                aa,
                field("album_artist"),
                field("composer"),
                p.composer.as_deref().unwrap_or(""),
            ]
            .iter()
            .any(|v| equivalent_credit(v, artist))
        {
            "soundtrack_composer_as_track_artist_suspect"
        } else if super::discovery::singer(artist).is_some_and(|v| v != artist.trim()) {
            "credit_annotation"
        } else {
            continue;
        };
        if locked(c, "track", &t.local_track_id, "track_artist")? {
            continue;
        }
        hold(
            &mut t.auto_apply_fields,
            &mut t.review_fields,
            "track_artist",
        );
        if listen && t.auto_apply_fields.iter().any(|s| s == "track_title") {
            hold(
                &mut t.auto_apply_fields,
                &mut t.review_fields,
                "track_title",
            );
        }
        t.review_reason = Some(reason.into());
        blocked = true;
    }
    if film {
        let first = &rows[0];
        let effective = |k: &str, raw: &str, proposed: Option<&str>| {
            let mut v = if field(k).is_empty() { raw } else { field(k) };
            if p.auto_apply_release_fields.iter().any(|f| f == k) {
                v = proposed.unwrap_or(v);
            }
            v.to_owned()
        };
        let artist = effective(
            "album_artist",
            &first.album_artist,
            p.album_artist.as_deref(),
        );
        let composer = effective("composer", &first.composer, p.composer.as_deref());
        let year = effective(
            "year",
            &first.year.map(|v| v.to_string()).unwrap_or_default(),
            p.year.map(|v| v.to_string()).as_deref(),
        );
        let genre = effective("genre", &first.genre, p.genre.as_deref());
        let missing = |v: &str| v.trim().is_empty() || is_placeholder_value(v);
        for (k, bad) in [
            (
                "album_artist",
                missing(&artist)
                    || wiki
                        && artist.contains([',', '&'])
                        && !equivalent_credit(&artist, &composer),
            ),
            ("composer", missing(&composer)),
            ("year", year.parse::<i32>().unwrap_or(0) < 1),
            ("genre", missing(&genre)),
        ] {
            if bad && !locked(c, "release", id, k)? {
                hold(
                    &mut p.auto_apply_release_fields,
                    &mut p.review_release_fields,
                    k,
                );
                blocked = true;
            }
        }
    }
    Ok(blocked)
}

pub(super) fn recheck(tx: &Transaction, id: &str, sig: &str) -> Result<()> {
    let Some(json)=tx.query_row("SELECT proposal_json FROM enrichment_album_state WHERE status='auto_applied' AND release_id=?1 AND raw_signature=?2 AND proposal_json IS NOT NULL",params![id,sig],|r|r.get::<_,String>(0)).optional()? else{return Ok(())};
    let Ok(mut p) = serde_json::from_str::<AlbumProposal>(&json) else {
        return Ok(());
    };
    if !guard(tx, id, &mut p)?
        || super::schema::compute_release_raw_signature(tx, id)?.as_deref() != Some(sig)
    {
        return Ok(());
    }
    let mut doc: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    doc["tracks"] = serde_json::json!(p.tracks);
    doc["reviewReleaseFields"] = serde_json::json!(p.review_release_fields);
    doc["autoApplyReleaseFields"] = serde_json::json!(p.auto_apply_release_fields);
    doc["reconciled"] = false.into();
    tx.execute("UPDATE enrichment_album_state SET status='needs_review',proposal_json=?2,updated_at=CURRENT_TIMESTAMP WHERE release_id=?1 AND status='auto_applied'",params![id,doc.to_string()])?;
    super::schema::mark_curate_queue_projection_stale(tx, id)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn file(name: &str, artist: &str) -> File {
        File {
            id: name.into(),
            base: base(name),
            name: format!("{name}.wav"),
            artist: artist.into(),
            genre: String::new(),
            album_artist: String::new(),
            year: None,
            composer: String::new(),
        }
    }
    #[test]
    fn repeated_song_requires_distinguishing_evidence() {
        let mut rows = [
            file("01 Yellow Machi", "Udit Narayan & Tippu"),
            file("02 Yellow Machi (Reprise)", "Kamal Hassan, Udit Narayan"),
        ];
        assert!(needs_listen(
            &rows,
            &rows[0].id,
            "Elo Machi",
            "Kamal Haasan, Udit Narayan"
        ));
        assert!(needs_listen(
            &rows,
            &rows[1].id,
            "Elo Machi (Reprise)",
            "Udit Narayan, Tippu"
        ));
        assert!(!needs_listen(
            &rows[..1],
            &rows[0].id,
            "Elo Machi",
            "Kamal Haasan"
        ));
        rows[0].name = "Yellow Machi - Kamal Haasan.wav".into();
        assert!(!needs_listen(
            &rows,
            &rows[0].id,
            "Elo Machi",
            "Kamal Haasan"
        ));
        rows[0].name = "01 track.wav".into();
        rows[1].name = "02 track.wav".into();
        assert!(needs_listen(
            &rows,
            &rows[0].id,
            "Yellow Machi",
            "Udit Narayan & Tippu"
        ));
    }
    #[test]
    fn distinct_versions_with_supporting_filenames() {
        let mut rows = [
            file("02 Para Para", "G.V. Prakash Kumar"),
            file("07 Para Para (Sad)", "Chinmayi"),
            file("05 Para Para (New)", "Shreya Ghoshal"),
        ];
        for f in &rows {
            assert!(!needs_listen(&rows, &f.id, &f.id, &f.artist));
        }
        rows[1].name = "Chinmayi - 07 Para Para (Sad).wav".into();
        rows[1].artist = "Copied artist".into();
        assert!(!needs_listen(
            &rows,
            &rows[1].id,
            "Para Para (Sad)",
            "Chinmayi Sripada"
        ));
        assert!(needs_listen(
            &rows,
            &rows[1].id,
            "Para Para (New)",
            "Chinmayi Sripada"
        ));
    }
}

#[test]
fn recheck_reopens_composer_only_apple_credit_once() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    db.execute_batch("CREATE TABLE releases(id TEXT PRIMARY KEY,title,artist_credit,release_year);
 CREATE TABLE tracks(id TEXT PRIMARY KEY,title,file_name,artist_credit,genre,album_artist,release_year,composer,release_id,is_online,track_number,disc_number,duration_secs);
 INSERT INTO releases VALUES('r','Film','Composer',1980);
 INSERT INTO tracks VALUES('t','Song','Song.wav','Unknown','Tamil','Composer',1980,'Composer','r',1,1,1,220.0);")?;
    let sig = super::schema::compute_release_raw_signature(&db, "r")?.unwrap();
    let p=AlbumProposal{provider:"apple_music".into(),album_artist:Some("Composer".into()),tracks:vec![serde_json::from_value(serde_json::json!({"localTrackId":"t","candidateTitle":"Song","candidateArtist":"Composer","trackDistance":0.01,"reviewFields":[],"autoApplyFields":["track_artist"]})).unwrap()],..Default::default()};
    let mut doc = serde_json::json!(p);
    doc["reconciled"] = true.into();
    db.execute("INSERT INTO enrichment_album_state(release_id,status,raw_signature,proposal_json) VALUES('r','auto_applied',?1,?2)",params![sig,doc.to_string()])?;
    let tx = db.transaction()?;
    recheck(&tx, "r", &sig)?;
    recheck(&tx, "r", &sig)?;
    let ok:bool=tx.query_row("SELECT status='needs_review' AND json_extract(proposal_json,'$.reconciled')=0 AND json_extract(proposal_json,'$.tracks[0].reviewFields[0]')='track_artist' FROM enrichment_album_state WHERE release_id='r'",[],|r|r.get(0))?;
    assert!(ok);
    Ok(())
}
