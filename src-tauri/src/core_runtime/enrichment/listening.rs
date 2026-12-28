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
            "ir" | "take"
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
pub(super) fn role_alias(a:&str,b:&str)->bool {
    let key=|s:&str|match normalize_alnum_string(s).as_str(){
        "illayaraja"|"ilaiyaraaja"|"ilayaraja"|"ilaiyaraja"=>"ilaiyaraaja".to_owned(),
        "suchithra"|"suchitra"=>"suchitra".to_owned(),
        "sirpi"|"sirpy"=>"sirpy".to_owned(),
        other=>other.to_owned()
    };
    !a.trim().is_empty() && (equivalent_credit(a,b)||key(a)==key(b))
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
        .filter(|x| {
            x.id != id
                && (x.base == f.base
                    || (f.base.len() >= 12
                        && x.base.len() >= 12
                        && flexible_text_dist(&x.base, &f.base) <= 0.10))
        })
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
pub(super) fn mixed(artist: &str) -> bool {
    artist
        .split([',', '&', ';'])
        .filter(|v| !v.trim().is_empty())
        .count()
        > 1
}
fn edition(local: &str, candidate: &str) -> bool {
    let words = |s: &str| {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let a = words(local);
    let b = words(candidate);
    ["jhankar", "remix", "karaoke", "instrumental", "dubbed"]
        .iter()
        .any(|w| a.iter().any(|x| x == w) != b.iter().any(|x| x == w))
        || extract_language_tokens_from_text(local)
            .iter()
            .any(|l| has_conflicting_language_marker(candidate, l))
}
pub(super) fn guard(c: &Connection, id: &str, p: &mut AlbumProposal) -> Result<bool> {
    guard_verified(c, id, p, &Default::default())
}
pub(super) fn guard_verified(
    c: &Connection,
    id: &str,
    p: &mut AlbumProposal,
    verified: &std::collections::HashSet<String>,
) -> Result<bool> {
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
    if p.provider == "apple_music" {
        let folder: String = if super::schema::column_exists(c, "tracks", "folder_name") {
            c.query_row("SELECT coalesce(folder_name,'') FROM tracks WHERE release_id=?1 AND is_online<>0 LIMIT 1",[id],|r|r.get(0))?
        } else {
            String::new()
        };
        if p.album.as_deref().is_some_and(|v| edition(&folder, v)) {
            p.review_release_fields
                .append(&mut p.auto_apply_release_fields);
            for t in &mut p.tracks {
                t.review_fields.append(&mut t.auto_apply_fields);
                t.review_reason = Some("edition_conflict".into());
            }
            return Ok(true);
        }
        if film {
            for (k, bad) in [
                (
                    "year",
                    p.year.is_some_and(|y| {
                        rows.iter().filter_map(|f| f.year).any(|v| v > 0 && v != y)
                            || field("year")
                                .parse::<i32>()
                                .is_ok_and(|old| old > 0 && old != y)
                    }),
                ),
                ("album_artist", p.album_artist.as_deref().is_some_and(mixed)),
            ] {
                if bad && p.auto_apply_release_fields.iter().any(|v| v == k) {
                    hold(
                        &mut p.auto_apply_release_fields,
                        &mut p.review_release_fields,
                        k,
                    );
                    blocked = true;
                }
            }
        }
    }
    let aa = p.album_artist.as_deref().unwrap_or(field("album_artist"));
    for t in &mut p.tracks {
        let artist = t.proposed_artist.as_deref().unwrap_or(&t.candidate_artist);
        let listen = needs_listen(&rows, &t.local_track_id, &t.candidate_title, artist);
        if listen && t.auto_apply_fields.iter().any(|s| s == "track_title") {
            hold(
                &mut t.auto_apply_fields,
                &mut t.review_fields,
                "track_title",
            );
            blocked = true;
        }
        let reason = if listen {
            LISTEN
        } else if p.provider == "apple_music"
            && mixed(artist)
            && !verified.contains(&t.local_track_id)
            && t.auto_apply_fields.iter().any(|v| v == "track_artist")
            && !rows
                .iter()
                .any(|r| r.id == t.local_track_id && equivalent_credit(&r.artist, artist))
            && film
        {
            "unverified_performer_roles"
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

        t.review_reason = Some(reason.into());
        blocked = true;
    }
    if film {
        // A partial film table cannot vouch for the omitted recordings.
        let mut unseen=c.prepare("SELECT t.id,coalesce(t.title,''),coalesce(m.value_text,t.artist_credit,''),coalesce(m.provider,'') FROM tracks t LEFT JOIN metadata_overlays m ON m.entity_type='track' AND m.entity_id=t.id AND m.field_name='track_artist' WHERE t.release_id=?1 AND t.is_online<>0")?;
        let mut items=unseen.query([id])?;
        while let Some(item)=items.next()? {
            let tid:String=item.get(0)?;
            if p.tracks.iter().any(|t|t.local_track_id==tid) {continue}
            let title:String=item.get(1)?;
            let credit:String=item.get(2)?;
            let album=super::discovery::base(p.album.as_deref().unwrap_or(field("album")));
            let provider:String=item.get(3)?;
            let Some(file)=rows.iter().find(|f|f.id==tid) else {continue};
            let duplicate=rows.iter().any(|f|f.id!=tid && f.base==file.base && !role_alias(&credit,&f.artist)) && needs_listen(&rows,&tid,&title,&credit);
            let suspect=is_missing_track_artist(&credit) || [album.as_str(),aa,field("composer"),&file.composer,&file.album_artist].iter().any(|v|role_alias(v,&credit));
            let album_as_artist=role_alias(&album,&credit);
            let duplicate=duplicate || (album_as_artist && rows.iter().any(|f|f.id!=tid && f.base==file.base));
            if (!duplicate && !suspect) || matches!(provider.as_str(),"film_credit_audit"|"wikimedia") || locked(c,"track",&tid,"track_artist")? {continue}
            p.tracks.push(TrackProposal{local_track_id:tid,candidate_title:title,candidate_artist:credit,
                review_fields:vec!["track_artist".into()],review_reason:Some(if duplicate {LISTEN} else {"unverified_performer_roles"}.into()),..Default::default()});
            blocked=true;
        }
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

/// Revoke unsafe Apple overlays only when the scanned files still match.
/// A later validated lookup can supply a replacement. Never guess a soloist.
pub(super) fn repair(tx: &Transaction, id: &str, sig: &str) -> Result<()> {
    use super::schema::*;
    if !column_exists(tx, "tracks", "folder_name") {
        return Ok(());
    }
    let mut q=tx.prepare("SELECT entity_type,entity_id,field_name,value_text FROM metadata_overlays
        WHERE ((entity_type='release' AND entity_id=?1) OR (entity_type='track' AND entity_id IN (SELECT id FROM tracks WHERE release_id=?1 AND is_online<>0)))
        AND origin='auto' AND locked=0 AND provider='apple_music' AND source_signature=?2")?;
    let data = q
        .query_map(params![id, sig], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>>>()?;
    if data.is_empty()
        || locked(tx, "release", id, "*")?
        || compute_release_raw_signature(tx, id)?.as_deref() != Some(sig)
    {
        return Ok(());
    }
    let rows = files(tx, id)?;
    let Some(first) = rows.first() else {
        return Ok(());
    };
    let (folder,album):(String,String)=tx.query_row("SELECT coalesce(folder_name,''),coalesce(json_extract(a.proposal_json,'$.album'),'') FROM tracks t JOIN enrichment_album_state a USING(release_id) WHERE release_id=?1 AND is_online<>0 LIMIT 1",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let film = has_soundtrack_title_cue(&album)
        || first.genre.to_lowercase().contains("tamil")
        || data
            .iter()
            .any(|(_, _, k, v)| k == "album" && has_soundtrack_title_cue(v));
    let wrong_edition = data
        .iter()
        .any(|(_, _, k, v)| k == "album" && edition(&folder, v));
    let mut evidence = Vec::new();
    if film && !wrong_edition {
        let mut stmt=tx.prepare("SELECT candidates_json FROM enrichment_jobs JOIN enrichment_job_evidence USING(job_id) WHERE release_id=?1 AND strategy='film_soundtrack' AND substr(evidence_signature,1,length(?2)+1)=?2||':' AND status='completed'")?;
        for json in stmt.query_map(params![id, sig], |r| r.get::<_, String>(0))? {
            if let Ok(table) =
                serde_json::from_str::<Vec<super::wikimedia::SoundtrackCredit>>(&json?)
            {
                evidence.extend(table.into_iter().filter(|r| {
                    r.film_evidence
                        && r.source_url
                            .starts_with("https://en.wikipedia.org/w/index.php?oldid=")
                        && super::soundtrack::safe_row(r)
                }));
            }
        }
    }
    let mut changed = false;
    let mut removed = Vec::new();
    for (kind, key, k, v) in &data {
        if locked(tx, kind, key, k)? {
            continue;
        }
        let unsafe_value = match k.as_str() {
            "album" => wrong_edition,
            "album_artist" => film && mixed(v) && !equivalent_credit(&first.album_artist, v),
            "year" => film && first.year.is_some_and(|y| y > 0 && y.to_string() != *v),
            "track_title" => needs_listen(&rows, key, v, ""),
            "track_artist" => rows.iter().any(|f| {
                f.id == *key
                    && ((film
                        && mixed(v)
                        && !equivalent_credit(&f.artist, v)
                        && (v.contains(',')
                            || data.iter().any(|(_, _, field, aa)| {
                                field == "album_artist"
                                    && aa.split([',', '&']).any(|a| {
                                        v.split([',', '&'])
                                            .any(|b| equivalent_credit(a.trim(), b.trim()))
                                    })
                            })))
                        || needs_listen(&rows, key, &f.name, v))
            }),
            _ => false,
        };
        if !unsafe_value {
            continue;
        }
        // Replace only unambiguous roles corroborated by the same recording.
        let mut replacement = None;
        if k == "track_artist" && !evidence.is_empty() {
            let (raw, secs): (String, f64) = tx.query_row(
                "SELECT coalesce(title,''),coalesce(duration_secs,0) FROM tracks WHERE id=?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let title = data
                .iter()
                .find(|(_, i, f, _)| i == key && f == "track_title")
                .map_or(&raw, |x| &x.3);
            let clean = title.trim_start_matches(|ch: char| {
                ch.is_ascii_digit() || ch.is_whitespace() || ch == '.'
            });
            let matching: Vec<_> = evidence
                .iter()
                .filter(|r| {
                    super::soundtrack::alias(&r.title, clean) && markers(&r.title) == markers(clean)
                })
                .collect();
            if let Some(r) = matching.first() {
                if matching.iter().all(|m| {
                    m.artist == r.artist
                        && m.source_url == r.source_url
                        && (m.track_id.is_empty() || m.track_id == *key)
                }) && r.seconds.is_some_and(|n| (n as f64 - secs).abs() <= 5.)
                    && !needs_listen(&rows, key, clean, &r.artist)
                    && r.artist.split([',', '&']).any(|n| {
                        v.split([',', '&'])
                            .any(|a| super::soundtrack::name_match(n.trim(), a.trim()))
                    })
                {
                    replacement = Some(r.artist.clone())
                }
            }
        } else if k == "album_artist" && evidence.iter().any(|r| !r.track_id.is_empty()) {
            if let Some(name) = evidence.first().and_then(|r| r.composer.clone()) {
                if !mixed(&name)
                    && !is_placeholder_value(&name)
                    && evidence.iter().all(|r| r.composer.as_ref() == Some(&name))
                    && v.split([',', '&'])
                        .any(|a| equivalent_credit(a.trim(), &name))
                {
                    replacement = Some(name);
                }
            }
        }
        if let Some(name) = replacement {
            tx.execute("UPDATE metadata_overlays SET value_text=?5, provider='wikimedia',structured_credits_json=NULL,credit_provenance=NULL,updated_at=CURRENT_TIMESTAMP WHERE entity_type=?1 AND entity_id=?2 AND field_name=?3 AND origin='auto' AND locked=0 AND provider='apple_music' AND source_signature=?4",params![kind,key,k,sig,name])?;
        } else {
            removed.push((key, k));
            tx.execute("DELETE FROM metadata_overlays WHERE entity_type=?1 AND entity_id=?2 AND field_name=?3 AND origin='auto' AND locked=0 AND provider='apple_music' AND source_signature=?4",params![kind,key,k,sig])?;
            if kind == "track" {
                tx.execute("UPDATE enrichment_track_state SET status='needs_review',reason_code=?2,updated_at=CURRENT_TIMESTAMP WHERE track_id=?1 AND status!='user_locked'",params![key,if k=="track_title"{LISTEN}else{"unverified_performer_roles"}])?;
            }
        }
        changed = true;
    }
    if changed {
        tx.execute("UPDATE enrichment_album_state SET status='needs_review',next_retry_at=0,last_error=NULL,updated_at=CURRENT_TIMESTAMP WHERE release_id=?1 AND raw_signature=?2",params![id,sig])?;
        let old: Option<String> = tx.query_row(
            "SELECT proposal_json FROM enrichment_album_state WHERE release_id=?1",
            [id],
            |r| r.get(0),
        )?;
        if let Some(mut doc) = old.and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        {
            if let Ok(mut p) = serde_json::from_value::<AlbumProposal>(doc.clone()) {
                guard(tx, id, &mut p)?;
                for (key, k) in removed {
                    if key == id {
                        hold(
                            &mut p.auto_apply_release_fields,
                            &mut p.review_release_fields,
                            k,
                        );
                    } else if let Some(t) = p.tracks.iter_mut().find(|t| t.local_track_id == *key) {
                        hold(&mut t.auto_apply_fields, &mut t.review_fields, k);
                        if t.review_reason.is_none() {
                            t.review_reason = Some("unverified_performer_roles".into());
                        }
                    }
                }
                doc["tracks"] = serde_json::json!(p.tracks);
                doc["reviewReleaseFields"] = serde_json::json!(p.review_release_fields);
                doc["autoApplyReleaseFields"] = serde_json::json!(p.auto_apply_release_fields);
                doc["reconciled"] = false.into();
                tx.execute(
                    "UPDATE enrichment_album_state SET proposal_json=?2 WHERE release_id=?1",
                    params![id, doc.to_string()],
                )?;
            }
        }
        reconcile_release_effective_credits(tx, id)?;
        mark_curate_queue_projection_stale(tx, id)?;
    }
    Ok(())
}

// Corrections verified against the film credits. Match both the original
// folder and two recordings, never just the name of a remake or compilation.
pub(super) fn audited_fields(tx: &Transaction, id: &str, sig: &str) -> Result<bool> {
    let mut changed = false;
    if sig.is_empty() || !tx.query_row("SELECT EXISTS(SELECT 1 FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND origin='auto' AND locked=0 AND source_signature=?2 AND value_text IN ('2025','1978','Soundtrack','Tamil','Ilaiyaraaja','Vankam Chennai (Original Motion Picture Soundtrack)'))",params![id,sig],|r|r.get::<_,bool>(0))?{return Ok(false)}
    let folder:String=tx.query_row("SELECT coalesce(folder_name,'') FROM tracks WHERE release_id=?1 AND is_online<>0 LIMIT 1",[id],|r|r.get(0)).optional()?.unwrap_or_default();
    let (anchors, changes): ([&str; 2], &[(&str, &str, &str)]) = match folder.as_str() {
        "Nilave Mugam Kaatu" => (
            ["thendralai", "vaigai nathi"],
            &[
                ("year", "2025", "1999"),
                ("genre", "Soundtrack", "Tamil Film Soundtrack"),
            ],
        ),
        "Shankar Lal [Inreco]" => (
            ["elankiliyae", "ada vaada"],
            &[
                ("album_artist", "Ilaiyaraaja", "Ilaiyaraaja, Gangai Amaran"),
                ("year", "1978", "1981"),
                ("genre", "Tamil", "Tamil Film Soundtrack"),
            ],
        ),
        "Kandukondein Kandukondein" => (
            ["yenna solla", "kannamooch"],
            &[("genre", "Tamil", "Tamil Film Soundtrack")],
        ),
        "Vankam Chennai CD Rip" => (
            ["osaka osaka", "oh penne"],
            &[(
                "album",
                "Vankam Chennai (Original Motion Picture Soundtrack)",
                "Vanakkam Chennai (Original Motion Picture Soundtrack)",
            )],
        ),
        _ => return Ok(false),
    };
    if locked(tx, "release", id, "*")?
        || super::schema::compute_release_raw_signature(tx, id)?.as_deref() != Some(sig)
    {
        return Ok(false);
    }
    for anchor in anchors {
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE release_id=?1 AND folder_name=?2 AND is_online<>0 AND coalesce(is_compilation,0)=0 AND instr(lower(coalesce(title,'')||' '||coalesce(file_name,'')),?3)>0)",params![id,folder,anchor],|r|r.get::<_,bool>(0))?{return Ok(false)}
    }
    for &(field, old, new) in changes {
        if !locked(tx,"release",id,field)? && tx.execute("UPDATE metadata_overlays SET value_text=?4,provider='film_credit_audit',updated_at=CURRENT_TIMESTAMP,structured_credits_json=NULL,credit_provenance=NULL WHERE entity_type='release' AND entity_id=?1 AND field_name=?2 AND value_text=?3 AND origin='auto' AND locked=0 AND source_signature=?5",params![id,field,old,new,sig])?>0 {
            changed=true;
        }
    }
    if changed {
        super::schema::mark_curate_queue_projection_stale(tx, id)?;
    }
    Ok(changed)
}

// Verified against the film tracklists. Never replace an overlay or infer a version.
pub(super) fn repair_singers(tx:&Transaction,id:&str,sig:&str)->Result<()> {
    if !super::schema::column_exists(tx,"tracks","folder_name"){return Ok(())}
    let folder:String=tx.query_row("SELECT coalesce(folder_name,'') FROM tracks WHERE release_id=?1 AND is_online<>0 LIMIT 1",[id],|r|r.get(0)).optional()?.unwrap_or_default();
    let (anchor,old,fixes):(&str,&str,&[(&str,f64,&str)])=match folder.as_str(){
        "Dharma Dorai CD RIP"=>("Sandyakku Vandha Kili","Illayaraja",&[("Aanenna Pennanna Neeyenna Naanenna",345.627,"S. P. Balasubrahmanyam")]),
        "Pudhu Pudhu Arthangal CD RIP"=>("Guruvaayurappa","Illayaraja",&[("Kalyaana Maalai",278.973,"S. P. Balasubrahmanyam")]),
        "Chinna Veedu"=>("Vaa Vaa Saami","Illayaraja",&[("Vella Manam Ulla Macchaan",264.933,"Malaysia Vasudevan, Sunandha")]),
        "Bandha Paramasivam (2)"=>("Lelakkadi","Sirpi",&[("Mappulla",312.973,"Mano, Krishnaraj"),("Aleka",285.853,"Mano, Krishnaraj")]),
        _=>return Ok(())
    };
    if sig.is_empty() || super::schema::compute_release_raw_signature(tx,id)?.as_deref()!=Some(sig)
        || locked(tx,"release",id,"album")? || !tx.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE release_id=?1 AND folder_name=?2 AND title=?3 AND is_online<>0) AND NOT EXISTS(SELECT 1 FROM tracks WHERE release_id=?1 AND is_compilation=1)",params![id,folder,anchor],|r|r.get::<_,bool>(0))? {return Ok(())}
    for &(title,duration,singer) in fixes {
        let Some(track)=tx.query_row("SELECT id FROM tracks WHERE release_id=?1 AND folder_name=?2 AND title=?3 AND artist_credit=?4 AND abs(duration_secs-?5)<0.1 AND is_online<>0 AND (SELECT count(*) FROM tracks WHERE release_id=?1 AND title=?3)=1",params![id,folder,title,old,duration],|r|r.get::<_,String>(0)).optional()? else {continue};
        if locked(tx,"track",&track,"track_artist")? {continue}
        if tx.execute("INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,confidence,distance,locked,source_signature,updated_at) VALUES('track',?1,'track_artist',?2,'auto','film_credit_audit',0.99,0,0,?3,CURRENT_TIMESTAMP) ON CONFLICT(entity_type,entity_id,field_name) DO NOTHING",params![track,singer,sig])?>0 {
            super::schema::reconcile_release_effective_credits(tx,id)?;
            super::schema::mark_curate_queue_projection_stale(tx,id)?;
        }
    }
    Ok(())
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

#[test]
fn film_edition_and_partial_guards() {
    assert!(edition("Rangeela (Tamil) CD RIP", "Rangeela (Jhankar)"));
    assert!(edition("Rangeela (Tamil)", "Rangeela (Hindi)"));
    assert!(!edition(
        "Film CD RIP",
        "Film (Original Motion Picture Soundtrack)"
    ));
    assert!(mixed("K, Madhan Karky & Chinmayi"));
    assert!(!mixed("Chinmayi"));
    assert!(
        flexible_text_dist(
            &base("Enai Thalata Varuvala"),
            &base("Ennai Thalata Varuvala IR")
        ) <= 0.10
    );
}

#[test]
fn repair_only_current_unlocked_apple_fields() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    db.execute_batch("CREATE TABLE releases(id TEXT PRIMARY KEY,title,artist_credit,release_year);
 CREATE TABLE tracks(id TEXT PRIMARY KEY,title,file_name,artist_credit,genre,album_artist,release_year,composer,release_id,is_online,track_number,disc_number,duration_secs,folder_name);
 INSERT INTO releases VALUES('r','Film','Composer',2014);
 INSERT INTO tracks VALUES('t','Song','Song.wav','Unknown','Tamil','Composer',2014,'Composer','r',1,1,1,220.0,'Film');")?;
    let sig = super::schema::compute_release_raw_signature(&db, "r")?.unwrap();
    let mut p = AlbumProposal {
        provider: "apple_music".into(),
        album: Some("Film (Original Motion Picture Soundtrack)".into()),
        year: Some(2013),
        auto_apply_release_fields: vec!["year".into()],
        tracks: vec![TrackProposal {
            local_track_id: "t".into(),
            candidate_title: "Song".into(),
            candidate_artist: "Composer, Writer & Singer".into(),
            auto_apply_fields: vec!["track_artist".into()],
            ..Default::default()
        }],
        ..Default::default()
    };
    db.execute("INSERT INTO enrichment_album_state(release_id,status,raw_signature,proposal_json) VALUES('r','needs_review',?1,?2)",params![sig,serde_json::to_string(&p).unwrap()])?;
    assert!(guard(&db, "r", &mut p)?);
    assert!(p.auto_apply_release_fields.is_empty() && p.tracks[0].auto_apply_fields.is_empty());
    let tx = db.transaction()?;
    tx.execute("INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,locked,source_signature) VALUES
    ('release','r','year','2013','auto','apple_music',0,?1),
    ('track','t','track_artist','Composer, Writer & Singer','auto','apple_music',1,?1),
    ('release','r','album_artist','Composer & Writer','auto','apple_music',0,'older')",[&sig])?;
    repair(&tx, "r", &sig)?;
    repair(&tx, "r", &sig)?;
    assert_eq!(
        tx.query_row("SELECT count(*) FROM metadata_overlays", [], |r| r
            .get::<_, i64>(0))?,
        2
    );
    assert_eq!(
        tx.query_row(
            "SELECT count(*) FROM metadata_overlays WHERE field_name='year'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        0
    );
    Ok(())
}

#[test]
fn repair_film_year_is_idempotent_and_keeps_locks() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    db.execute_batch("CREATE TABLE releases(id TEXT PRIMARY KEY,title,artist_credit,release_year);
 CREATE TABLE tracks(id TEXT PRIMARY KEY,title,file_name,artist_credit,genre,album_artist,release_year,composer,release_id,is_online,track_number,disc_number,duration_secs,folder_name,is_compilation);
 INSERT INTO releases VALUES('r','Nilave Mugam Kaatu','Composer',NULL);
 INSERT INTO tracks VALUES('t','Track 8','Thendralai.wav','Unknown','Tamil','Composer',NULL,'Composer','r',1,1,1,220.0,'Nilave Mugam Kaatu',0),
 ('u','Track 9','Vaigai Nathi.wav','Unknown','Tamil','Composer',NULL,'Composer','r',1,2,1,240.0,'Nilave Mugam Kaatu',0);")?;
    let sig = super::schema::compute_release_raw_signature(&db, "r")?.unwrap();
    let tx = db.transaction()?;
    tx.execute("INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,locked,source_signature) VALUES ('release','r','year','2025','auto','apple_music',0,?1),('release','r','genre','Soundtrack','auto','apple_music',1,?1)",[&sig])?;
    for _ in 0..2 {
        audited_fields(&tx, "r", &sig)?;
    }
    assert_eq!(
        tx.query_row(
            "SELECT count(*) FROM metadata_overlays WHERE value_text IN ('1999','Soundtrack')",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        2
    );
    Ok(())
}

#[test]
fn duplicate_album_credit_requires_listening()->Result<()> {
    let db=Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    db.execute_batch("CREATE TABLE tracks(id TEXT PRIMARY KEY,title,file_name,artist_credit,genre,album_artist,release_year,composer,release_id,is_online);
        INSERT INTO tracks VALUES('1','Naakka Mukka','01 Naakka Mukka.wav','Kadhalil Vizhundhen','Tamil','Vijay Antony',2008,'Vijay Antony','r',1),
        ('2','Naakka Mukka 2','06 Naakka Mukka 2.wav','Kadhalil Vizhundhen','Tamil','Vijay Antony',2008,'Vijay Antony','r',1);")?;
    let mut p=AlbumProposal{provider:"wikimedia".into(),album:Some("Kadhalil Vizhundhen (Original Motion Picture Soundtrack)".into()),..Default::default()};
    assert!(guard(&db,"r",&mut p)?);
    assert_eq!(p.tracks.len(),2);
    assert!(p.tracks.iter().all(|t|t.review_reason.as_deref()==Some(LISTEN)));
    assert!(role_alias("Illayaraja","Ilaiyaraaja"));
    assert!(role_alias("Sirpi","Sirpy"));
    Ok(())
}

#[test]
fn audited_singers_require_signature_and_preserve_existing_credits() -> Result<()> {
    let mut db=Connection::open_in_memory()?;
    super::schema::ensure_schema(&db)?;
    db.execute_batch("CREATE TABLE releases(id TEXT PRIMARY KEY,title,artist_credit,release_year);
        CREATE TABLE tracks(id TEXT PRIMARY KEY,title,file_name,artist_credit,genre,album_artist,release_year,composer,release_id,is_online,track_number,disc_number,duration_secs,folder_name,is_compilation);
        INSERT INTO releases VALUES('r','Bandha Paramasivam','Sirpi',2003);
        INSERT INTO tracks VALUES('t','Aleka','Aleka.wav','Sirpi','Tamil','Sirpi',2003,'Sirpi','r',1,1,1,285.853,'Bandha Paramasivam (2)',0),
        ('u','Lelakkadi','Lelakkadi.wav','Sirpi','Tamil','Sirpi',2003,'Sirpi','r',1,2,1,240.0,'Bandha Paramasivam (2)',0),
        ('v','Mappulla','Mappulla.wav','Sirpi','Tamil','Sirpi',2003,'Sirpi','r',1,3,1,312.973,'Bandha Paramasivam (2)',0);
        INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,locked,source_signature) VALUES('track','v','track_artist','Manual','user','user',1,'old');")?;
    let sig=super::schema::compute_release_raw_signature(&db,"r")?.unwrap();
    let tx=db.transaction()?;
    repair_singers(&tx,"r","stale")?;
    assert_eq!(tx.query_row("SELECT count(*) FROM metadata_overlays",[],|r|r.get::<_,i64>(0))?,1);
    for _ in 0..2 {repair_singers(&tx,"r",&sig)?;}
    assert_eq!(tx.query_row("SELECT count(*) FROM metadata_overlays WHERE value_text IN ('Manual','Mano, Krishnaraj')",[],|r|r.get::<_,i64>(0))?,2);
    Ok(())
}
