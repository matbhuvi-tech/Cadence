use super::matcher::{
    clean_folder_album_title, flexible_text_dist, normalize_alnum_string, CandidateAlbum,
    LocalAlbum,
};
use super::soundtrack::film_title;
use std::collections::HashSet;

// Normalize only the matching copy. Never strip a trailing version or a year.
pub(super) fn clean_tracks(a: &mut LocalAlbum) {
    let album = clean_folder_album_title(&film_title(&a.title)).0;
    let zero_padded_siblings = a
        .tracks
        .iter()
        .filter(|t| {
            let s = t.title.trim();
            s.len() >= 4
                && s.as_bytes()[0] == b'0'
                && s.as_bytes()[1].is_ascii_digit()
                && s[2..].starts_with([' ', '-', '.', '_'])
        })
        .count()
        >= 2;
    let track_total = a.tracks.len() as u32;
    for t in &mut a.tracks {
        let mut s = t.title.trim();
        if let Some((tag, rest)) = s.strip_prefix('[').and_then(|v| v.split_once(']')) {
            if tag.eq_ignore_ascii_case("cia") {
                s = rest.trim();
            }
        }
        if !album.is_empty()
            && s.get(..album.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(&album))
        {
            if let Some(rest) = s[album.len()..].trim_start().strip_prefix('-') {
                s = rest.trim_start();
            }
        }
        let digits = s.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=2).contains(&digits) || !s[digits..].starts_with([' ', '-', '.', '_']) {
            continue;
        }
        let Some(n) = s[..digits].parse::<u32>().ok().filter(|n| *n > 0) else {
            continue;
        };
        let sequential_two_digit =
            digits == 2 && zero_padded_siblings && n >= 10 && n <= track_total;
        if !sequential_two_digit && (digits == 1 || !s.starts_with('0')) && t.track_number != Some(n) {
            continue;
        }
        let title = s[digits..].trim_start_matches([' ', '-', '.', '_']);
        if title.len() >= 3
            && title.chars().any(char::is_alphabetic)
            && !title.starts_with(['(', '['])
        {
            t.title = title.to_owned();
        }
    }
}

// Infoboxes frequently combine song and background score roles in one cell.
pub(super) fn song_composer(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let lower = raw.to_ascii_lowercase();
    let mut name = raw;
    if let Some(pos) = lower.find("(songs)") {
        if lower[..pos].contains("score") {
            return None;
        }
        name = &raw[..pos];
    } else if lower.starts_with("songs:") || lower.starts_with("song composer:") {
        let start = lower.find(':')? + 1;
        let end = ["background score:", "score:", "background music:"]
            .iter()
            .filter_map(|v| lower.find(v))
            .min()
            .unwrap_or(raw.len());
        name = raw.get(start..end)?;
    }
    let name = name.trim_matches([',', ' ', ';']);
    let key = name.to_ascii_lowercase();
    if name.is_empty()
        || name.contains([':', '[', ']', '(', ')', '|', ';', '<', '>'])
        || key.contains("score")
        || key.contains("background")
        || key.contains("songs")
        || key.contains("instrumental")
        || key.contains("unknown")
        || name.split_whitespace().count() > 9
    {
        return None;
    }
    // Unseparated multi-person credits cannot safely become a single artist.
    if name
        .split_whitespace()
        .filter(|w| w.len() > 3 && w.chars().next().is_some_and(char::is_uppercase))
        .count()
        >= 3
        && !name.contains(['&', ',', '–'])
    {
        return None;
    }
    Some(name.into())
}

pub(super) fn singer(raw: &str) -> Option<&str> {
    let s = raw.trim();
    let s = match s.to_ascii_lowercase().find(" (credited as ") {
        Some(i) if i > 0 && s.ends_with(')') && !s[i..].contains([',','&',';']) => s[..i].trim(),
        _ => s,
    };
    if s.trim_end_matches(':').eq_ignore_ascii_case("instrumental") {
        return Some("Instrumental");
    }
    let low = s.to_ascii_lowercase();
    if s.contains([':', '<', '>', '[', ']', '|'])
        || low.contains("instrumental")
        || low.contains("background score")
        || low.contains("humming only")
        || low.contains("lyricist")
    {
        return None;
    }
    Some(s)
}

pub(super) fn base(s: &str) -> String {
    let name = clean_folder_album_title(&film_title(s)).0;
    let mut v = name.trim();
    for suffix in [" - Tamil", " (Tamil)", " OST", " V 2.0"] {
        if let Some(prefix) = v.strip_suffix(suffix) {
            v = prefix.trim();
        }
    }
    v.to_owned()
}

pub(super) fn plausible(album: &str, title: &str) -> bool {
    let t = title.split('(').next().unwrap_or(title).trim();
    if t.is_empty() || t.len() > 160 || album.len() > 256 {
        return false;
    }
    let key = normalize_alnum_string(t);
    key == normalize_alnum_string(album)
        || (key.len().min(normalize_alnum_string(album).len()) >= 5
            && flexible_text_dist(album, t) <= 0.29)
}

fn joined_compound_variant(s: &str) -> Option<String> {
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    let last = words[words.len() - 1];
    let prev = words[words.len() - 2];
    if prev.len() < 3
        || last.len() < 3
        || !prev.chars().all(char::is_alphabetic)
        || !last.chars().all(char::is_alphabetic)
    {
        return None;
    }
    let mut out = words[..words.len() - 2].join(" ");
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(prev);
    out.push_str(last);
    Some(out)
}

fn roman_variant(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    for (from, to) in [
        ("aadal", "aadhal"),
        ("chaka", "chaga"),
        ("thth", "th"),
        ("dh", "th"),
        ("th", "dh"),
        ("aa", "a"),
    ] {
        if let Some(i) = lower.find(from) {
            return Some(format!("{}{}{}", &s[..i], to, &s[i + from.len()..]));
        }
    }
    None
}

pub(super) fn song_titles(a: &LocalAlbum) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut songs = Vec::new();
    for t in a.tracks.iter().take(128) {
        let name = t.title.trim();
        if name.len() > 80 || name.contains(['/', '\\', ':', '@']) || a.placeholder_title_track_ids.contains(&t.track_id) { continue }
        let key = normalize_alnum_string(name).to_lowercase();
        if key.len() < 5 || !key.chars().any(char::is_alphabetic)
            || ["unknown","track","audio","theme","karaoke","instrumental","titlemusic","intro"].iter()
                .any(|v| key.trim_end_matches(|c:char| c.is_ascii_digit()) == *v)
            || key == normalize_alnum_string(&t.artist).to_lowercase() || !seen.insert(key) { continue }
        songs.push(name.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    songs.sort_by_key(|v| std::cmp::Reverse(v.len().min(32)));
    songs.truncate(3);
    songs
}

pub(super) fn queries(a: &LocalAlbum, candidates: &[CandidateAlbum]) -> Vec<String> {
    let album = base(&a.title);
    let mut out = vec![format!(
        "{album} {} film soundtrack",
        a.language_hint.as_deref().unwrap_or("")
    )];
    let mut names = HashSet::from([album.to_lowercase()]);
    for c in candidates
        .iter()
        .filter(|c| c.provider == "apple_music" && !c.is_va && c.album.len() <= 256)
    {
        let alt = base(&c.album);
        if plausible(&album, &alt) && names.insert(alt.to_lowercase()) {
            out.push(format!("{alt} Tamil film"));
            break;
        }
    }
    out.push(format!("{album} Tamil film"));
    if let Some(joined) = joined_compound_variant(&album) {
        if names.insert(joined.to_lowercase()) {
            out.push(format!("{joined} Tamil film soundtrack"));
        }
    }
    // Initial results can omit the article altogether. Try a bounded
    // intervocalic consonant variant even on installations without Qwen.
    if let Some(alt) = roman_variant(&album) {
        if names.insert(alt.to_lowercase()) {
            out.push(format!("{alt} Tamil film soundtrack"));
        }
    }
    let composer = candidates
        .iter()
        .find(|c| c.provider == "apple_music" && !c.is_va && plausible(&album, &base(&c.album)))
        .and_then(|c| c.composer.as_deref())
        .and_then(song_composer)
        .filter(|s| s.len() <= 80);
    if a.year.is_some() || composer.is_some() {
        let year = a.year.map(|y| y.to_string()).unwrap_or_default();
        out.push(format!(
            "{album} {} {year} Tamil",
            composer.unwrap_or_default()
        ));
    }
    if let Some(t) = a
        .tracks
        .iter()
        .filter(|t| {
            t.title.len() <= 80
                && t.title.len() >= 7
                && !a.placeholder_title_track_ids.contains(&t.track_id)
        })
        .max_by_key(|t| t.title.len())
    {
        out.push(format!("{} Tamil soundtrack", t.title));
    }
    out
}

// Distinguish isolated disagreements from a copied title/cover pair
// spanning unrelated folders or a pervasive contaminated library tag.
pub(super) fn identity_conflict(
    conn: &rusqlite::Connection,
    local: &LocalAlbum,
) -> rusqlite::Result<bool> {
    let (tag, shared): (String, bool) = conn.query_row(
        "SELECT COALESCE(r.title,''), (SELECT COUNT(DISTINCT x.folder_path)>=10 OR
            COALESCE(MAX(x.folder_path<>r.folder_path AND x.folder_name<>r.folder_name
                AND x.scan_cover_hash=r.scan_cover_hash AND r.scan_cover_hash<>''),0)
            FROM releases x WHERE x.title=r.title)
         FROM releases r WHERE r.id=?1",
        [&local.release_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(!shared
        && !super::matcher::is_placeholder_value(&tag)
        && !plausible(&base(&local.title), &base(&tag)))
}

pub(super) fn hold_identity(eval: &mut super::matcher::MatchEvaluation) {
    use super::matcher::{MatchOutcome, VetoCode, VetoReason};
    eval.outcome = MatchOutcome::NeedsReview;
    eval.vetoes.push(VetoReason {
        code: VetoCode::SevereTextDivergence,
        message:
            "Film title conflicts with the library tag. Verify the film before applying credits."
                .into(),
    });
    if let Some(p) = eval.proposal.as_mut() {
        p.review_release_fields
            .append(&mut p.auto_apply_release_fields);
        p.artwork_url = None;
        for t in &mut p.tracks {
            t.review_fields.append(&mut t.auto_apply_fields);
        }
    }
}

// Repair only explicitly labelled song/score combinations from the previous
// Wikipedia writer. Do not guess names in ambiguous or user-owned fields.
pub(super) fn repair_roles(
    tx: &rusqlite::Transaction,
    rid: &str,
    sig: &str,
) -> rusqlite::Result<()> {
    use super::schema::*;
    use rusqlite::{params, OptionalExtension};
    let mut changed = false;
    for (field, path) in [
        ("album_artist", "$.albumArtist"),
        ("composer", "$.composer"),
    ] {
        let old:Option<String>=tx.query_row("SELECT value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name=?2 AND locked=0 AND origin='auto' AND provider='wikimedia' AND source_signature=?3 AND lower(value_text) LIKE '%songs%' AND lower(value_text) LIKE '%score%'",params![rid,field,sig],|r|r.get(0)).optional()?;
        let Some(old) = old else { continue };
        let Some(name) = song_composer(&old) else {
            continue;
        };
        if name == old || is_entity_or_field_user_locked(tx, "release", rid, field)? {
            continue;
        }
        tx.execute("UPDATE metadata_overlays SET value_text=?3,updated_at=CURRENT_TIMESTAMP WHERE entity_type='release' AND entity_id=?1 AND field_name=?2 AND value_text=?4 AND locked=0 AND origin='auto'",params![rid,field,name,old])?;
        tx.execute("UPDATE enrichment_album_state SET proposal_json=json_set(proposal_json,?2,?3) WHERE release_id=?1 AND provider='wikimedia' AND json_valid(proposal_json) AND json_extract(proposal_json,?2)=?4",params![rid,path,name,old])?;
        changed = true;
    }
    if changed {
        reconcile_release_effective_credits(tx, rid)?;
        mark_curate_queue_projection_stale(tx, rid)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rip_titles_are_clean_before_querying() {
        for (raw,name) in [("Mouna Raagam CD RIP [PGGB]","Mouna Raagam"),
            ("Kadhalan [Lahari]","Kadhalan"),("Boys (2)","Boys"),
            ("Chokka Thangam[Star Music]","Chokka Thangam"),
            ("DC (Original Motion Picture Soundtrack) [PGGB]","DC"),
            ("Aasai [Pyramid]","Aasai")] {
            assert_eq!(base(raw),name);
        }
    }

    #[test]
    fn roles_and_identity_are_not_interchangeable() {
        assert_eq!(
            song_composer("Songs:, Bharadwaj, Background score:, Sabesh–Murali").as_deref(),
            Some("Bharadwaj")
        );
        assert_eq!(
            song_composer("A. R. Rahman (Songs), Pravin Mani (Background Score)").as_deref(),
            Some("A. R. Rahman")
        );
        assert!(song_composer("Ilaiyaraaja Gangai Amaran").is_none());
        assert!(song_composer("Score: Somebody").is_none());
        assert_eq!(singer("Neha Bhasin (credited as \"Viva Girls\")"), Some("Neha Bhasin"));
        assert_eq!(singer("Instrumental"), Some("Instrumental"));
        assert!(singer("Vijay, Instrumental:, Anirudh Ravichander").is_none());
        assert_eq!(roman_variant("Ratchakan").as_deref(), Some("Ratchagan"));
        assert_eq!(
            roman_variant("Kaadal Mannan").as_deref(),
            Some("Kaadhal Mannan")
        );
        assert!(plausible("Ratchakan", "Ratchagan"));
        assert!(plausible("Kaadal Mannan", "Kaadhal Mannan"));
        assert!(!plausible("Mayavi", "Chellamae"));
        assert_eq!(base("Parthen Rasithen V 2.0"), "Parthen Rasithen");
    }

    #[test]
    fn compound_word_titles_join_last_two_words_in_queries() {
        assert_eq!(
            joined_compound_variant("Enga Ooru kaval Karan").as_deref(),
            Some("Enga Ooru kavalKaran")
        );
        assert!(joined_compound_variant("Roja").is_none());
        assert!(joined_compound_variant("A 1988").is_none());
        let a = LocalAlbum {
            title: "Enga Ooru kaval Karan".into(),
            language_hint: Some("Tamil".into()),
            year: Some(1988),
            ..Default::default()
        };
        let qs = queries(&a, &[]);
        assert!(
            qs.iter()
                .any(|q| q == "Enga Ooru kavalKaran Tamil film soundtrack"),
            "expected compound query in {qs:?}"
        );
    }

    #[test]
    fn isolated_folder_conflict_holds_artist_and_title() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE releases(id,title,folder_name,folder_path,scan_cover_hash);
            INSERT INTO releases VALUES('a','Chellamae','Mayavi','/Mayavi','cover');",
        )
        .unwrap();
        let a = LocalAlbum {
            title: "Mayavi".into(),
            release_id: "a".into(),
            ..Default::default()
        };
        assert!(identity_conflict(&db, &a).unwrap());
        db.execute_batch("INSERT INTO releases VALUES('b','Other','Other','/Other','cover');")
            .unwrap();
        assert!(identity_conflict(&db, &a).unwrap());
    }

    #[test]
    fn upgrade_preserves_locks_and_only_wakes_unresolved_jobs() {
        use super::super::{schedule::repair_album_handoff_idle, schema::ensure_schema};
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        ensure_schema(&db).unwrap();
        for status in ["auto_applied", "needs_review", "user_locked"] {
            db.execute("INSERT INTO enrichment_album_state(release_id,status,raw_signature,next_retry_at) VALUES(?1,?1,'sig',0)",[status]).unwrap();
            for (strategy, sig) in [
                ("album_lookup", "sig"),
                ("film_soundtrack", "sig:0:standard"),
            ] {
                db.execute("INSERT INTO enrichment_jobs(release_id,field,pass,strategy,priority,status,next_attempt_at,evidence_signature,strategy_version,updated_at) VALUES(?1,'album_metadata','deep',?2,20,'completed',9000,?3,1,10)",rusqlite::params![status,strategy,sig]).unwrap();
            }
        }
        for (field, lock) in [("composer", 0), ("album_artist", 1)] {
            db.execute("INSERT INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,locked,source_signature) VALUES('release','auto_applied',?1,'Songs:, Bharadwaj, Score:, Raja','auto','wikimedia',?2,'sig')",rusqlite::params![field,lock]).unwrap();
        }
        let calls = std::cell::Cell::new(0);
        assert!(!repair_album_handoff_idle(&mut db, 100, || {
            calls.set(calls.get() + 1);
            calls.get() < 3
        })
        .unwrap());
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM metadata_overlays WHERE value_text='Bharadwaj'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        assert!(repair_album_handoff_idle(&mut db, 101, || true).unwrap());
        assert_eq!(
            db.query_row(
                "SELECT group_concat(release_id) FROM enrichment_jobs WHERE status='pending'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "needs_review"
        );
        assert_eq!(db.query_row("SELECT group_concat(field_name) FROM metadata_overlays WHERE value_text='Bharadwaj'",[],|r|r.get::<_,String>(0)).unwrap(),"composer");
    }
}
