//! Replay saved responses locally. Never use Gemini text as its own corroboration.
use super::super::super::{matcher, schema, soundtrack, worker};
use super::*;
use rusqlite::Result;
use std::collections::HashSet;

type Change = (String, &'static str, String);

fn key(s: &str) -> String {
    let trimmed = s.trim_start_matches(|c: char| c.is_ascii_digit());
    let title = if trimmed.len() < s.len()
        && s.len() - trimmed.len() <= 2
        && trimmed.starts_with([' ', '.', '-'])
        && !trimmed.trim().is_empty()
    {
        trimmed.trim_start_matches([' ', '.', '-'])
    } else {
        s
    };
    matcher::normalize_alnum_string(title)
}
fn similar(a: &str, b: &str) -> bool {
    let (a, b) = (key(a), key(b));
    !a.is_empty()
        && (a == b
            || (a.chars().count().min(b.chars().count()) >= 7
                && matcher::phonetic_string_dist(&a, &b) <= 0.12))
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default().trim()
}
fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn candidates(a: &LocalAlbum, reply: &Value, wiki: &[Value], apple: &[Value]) -> Vec<Change> {
    let mut changes = vec![];
    let title = text(&reply["album"]);
    let songs = rows(&reply["tracks"]);
    if !soundtrack::eligible(a)
        || reply["compilation"] != false
        || songs.len() > MAX_TRACKS
        || !similar(
            &matcher::clean_folder_album_stem(
                a.title
                    .trim_end_matches(" (Original Motion Picture Soundtrack)"),
            ),
            &matcher::clean_folder_album_stem(
                title.trim_end_matches(" (Original Motion Picture Soundtrack)"),
            ),
        )
    {
        return changes;
    }
    // Each anchor must identify a different local recording. Allow spelling
    // variation for film identification only, never to choose between singers.
    let anchors = |source: &[Value]| {
        let mut ids = HashSet::new();
        let mut used = HashSet::new();
        for s in songs {
            let name = text(&s["title"]);
            if !informative(name) {
                continue;
            }
            let mut ts = a.tracks.iter().filter(|t| {
                similar(&t.title, name) && !a.placeholder_title_track_ids.contains(&t.track_id)
            });
            if let Some(t) = ts.next() {
                if ts.next().is_none() {
                    if let Some(anchor) = source.iter().find(|w| similar(name, text(&w["title"]))) {
                        if used.insert(key(text(&anchor["title"]))) {
                            ids.insert(&t.track_id);
                        }
                    }
                }
            }
            if ids.len() >= 2 {
                return true;
            }
        }
        false
    };
    let wiki: Vec<_> = wiki
        .iter()
        .filter(|w| {
            w["filmEvidence"] == true
                && text(&w["sourceUrl"]).starts_with("https://en.wikipedia.org/")
        })
        .cloned()
        .collect();
    let film = anchors(&wiki) && wiki.iter().all(|w| w["sourceUrl"] == wiki[0]["sourceUrl"]);
    let apple: Vec<_> = apple
        .iter()
        .filter(|v| {
            v["isVa"] != true && similar(title, text(&v["album"])) && anchors(rows(&v["tracks"]))
        })
        .collect();
    if film {
        let years: HashSet<_> = wiki
            .iter()
            .filter_map(|w| w["releaseYear"].as_i64())
            .collect();
        if let Some(y) = reply["year"].as_i64().filter(|y| (1888..=2100).contains(y)) {
            if years.len() == 1
                && years.contains(&y)
                && a.year
                    .is_none_or(|old| (old as i64 - y).abs() <= 1 && old as i64 != y)
            {
                changes.push((a.release_id.clone(), "year", y.to_string()));
            }
        }
        let composers: HashSet<_> = wiki
            .iter()
            .map(|w| text(&w["composer"]))
            .filter(|v| !v.is_empty())
            .collect();
        if composers.len() == 1 {
            let c = *composers.iter().next().unwrap();
            if !is_placeholder_value(c) && c.len() <= MAX_TEXT {
                for (field, k, missing) in [
                    ("composer", "composer", !a.has_composer),
                    ("album_artist", "artist", is_placeholder_value(&a.artist)),
                ] {
                    if missing
                        && matcher::normalize_alnum_string(c)
                            == matcher::normalize_alnum_string(text(&reply[k]))
                    {
                        changes.push((a.release_id.clone(), field, c.to_string()));
                    }
                }
            }
        }
    }
    if title.ends_with(" (Original Motion Picture Soundtrack)")
        && title.len() <= MAX_TEXT
        && matcher::normalize_alnum_string(&a.title)
            == matcher::normalize_alnum_string(
                title.trim_end_matches(" (Original Motion Picture Soundtrack)"),
            )
        && apple.iter().any(|v| text(&v["album"]) == title)
    {
        changes.push((a.release_id.clone(), "album", title.to_string()));
    }
    for t in &a.tracks {
        if t.duration_secs <= 0.
            || soundtrack::ambiguous(a, t)
            || a.placeholder_title_track_ids.contains(&t.track_id)
        {
            continue;
        }
        let matches = |w: &Value| key(text(&w["title"])) == key(&t.title);
        let mut options = songs.iter().filter(|w| matches(w));
        let Some(s) = options.next() else { continue };
        let near = |sec: f64| (sec - t.duration_secs).abs() <= 5.;
        if a.tracks
            .iter()
            .any(|other| other.track_id != t.track_id && key(&other.title) == key(&t.title))
        {
            continue;
        }
        if options.next().is_some() || s["duration"].as_f64().is_some_and(|v| !near(v)) {
            continue;
        }
        let timed: Vec<_> = apple
            .iter()
            .flat_map(|v| rows(&v["tracks"]))
            .filter(|u| matches(u) && u["durationSecs"].as_f64().is_some_and(near))
            .collect();
        let name = text(&s["title"]);
        let prefix = t
            .title
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>();
        if prefix
            .parse::<u32>()
            .ok()
            .is_some_and(|v| v > 0 && t.track_number.is_none_or(|num| num == v))
            && matcher::normalize_alnum_string(&t.title) != key(&t.title)
            && key(name) == matcher::normalize_alnum_string(name)
            && timed.iter().any(|u| text(&u["title"]) == name)
        {
            changes.push((t.track_id.clone(), "track_title", name.to_string()));
        }
        let ws: Vec<_> = wiki.iter().filter(|w| matches(w)).collect();
        if !film
            || ws.is_empty()
            || ws
                .iter()
                .any(|w| w["seconds"].as_f64().is_some_and(|v| !near(v)))
            || (timed.is_empty() && !ws.iter().any(|w| w["seconds"].as_f64().is_some_and(near)))
        {
            continue;
        }
        for (field, k, col) in [
            ("track_artist", "singers", "artist"),
            ("lyricist", "lyricist", "lyricist"),
        ] {
            if field == "track_artist" && !matcher::is_missing_track_artist(&t.artist) {
                continue;
            }
            let value = text(&s[k]);
            if informative(value)
                && value.len() <= MAX_TEXT
                && ws.iter().all(|w| text(&w[col]) == value)
            {
                changes.push((t.track_id.clone(), field, value.to_string()));
            }
        }
    }
    changes
}

pub(super) fn next(db: &Connection, gate: &EnrichmentIdleGate) -> Result<bool> {
    let Some((id,r,raw,rev,payload,response,state,submitted,account))=db.query_row(
        "SELECT id,release_id,raw,revision,payload,response,state,submitted,account FROM enrichment_batches b
         WHERE state IN ('ready','consumed') AND response IS NOT NULL
         AND NOT EXISTS(SELECT 1 FROM enrichment_batch_evaluation e WHERE e.batch_id=b.id)
         ORDER BY state='ready' DESC,id LIMIT 1",[],|x|Ok((x.get::<_,i64>(0)?,x.get::<_,String>(1)?,x.get::<_,String>(2)?,x.get::<_,i64>(3)?,x.get::<_,String>(4)?,x.get::<_,String>(5)?,x.get::<_,String>(6)?,x.get::<_,Option<i64>>(7)?,x.get::<_,String>(8)?))).optional()? else{return Ok(false)};
    let payload: Value = serde_json::from_str(&payload).unwrap_or_default();
    let response: Value = serde_json::from_str(&response).unwrap_or_default();
    let body = rows(&response["candidates"][0]["content"]["parts"])
        .iter()
        .filter(|p| p["thought"] != true)
        .filter_map(|p| p["text"].as_str())
        .collect::<String>();
    let body = body.trim();
    let body = body
        .strip_prefix("```json")
        .or_else(|| body.strip_prefix("```"))
        .and_then(|v| v.strip_suffix("```"))
        .unwrap_or(body);
    let reply: Value = serde_json::from_str(body).unwrap_or_default();
    let evidence: Value =
        serde_json::from_str(text(&payload["contents"][0]["parts"][1]["text"])).unwrap_or_default();
    let tx = db.unchecked_transaction()?;
    let eligible:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_album_state WHERE release_id=?1 AND raw_signature=?2 AND status IN ('needs_review','pending','no_match') AND NOT EXISTS(SELECT 1 FROM enrichment_field_rejections WHERE release_id=?1))",params![r,raw],|x|x.get(0))?;
    let mut changes = vec![];
    let mut reason = "unverified_fields";
    if eligible
        && gate.is_idle_now()
        && enrichment_evidence_revision(&tx, &r).optional()? == Some((raw.clone(), rev))
    {
        if let Some(mut a) = worker::load_local_album_for_matching(&tx, &r)? {
            // Treat existing effective labels as the album identity, including
            // repairs to copied embedded tags. Never override existing overlays.
            if let Some(title)=tx.query_row("SELECT value_text FROM metadata_overlays WHERE entity_type='release' AND entity_id=? AND field_name='album' AND value_text IS NOT NULL",[&r],|x|x.get::<_,String>(0)).optional()?{
                a.title=title;
            }
            // Network mount paths omit the library language. The original
            // request retains the engine's language hint for this revision.
            if a.language_hint.is_none()
                && text(&evidence["languageHint"]).eq_ignore_ascii_case("tamil")
            {
                a.language_hint = Some("Tamil".into());
            }
            let cache = |provider: &str, strategy: &str| -> Result<Value> {
                let data:Option<String>=tx.query_row("SELECT payload FROM enrichment_stage_cache WHERE release_id=? AND provider=? AND strategy=? AND instr(signature,?)=1",params![r,provider,strategy,raw],|x|x.get(0)).optional()?;
                Ok(data
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default())
            };
            let wiki = cache("wikimedia", "film_soundtrack")?;
            let apple = cache("apple_music", "provider_album_lookup")?;
            let mut credits = rows(&evidence["rows"]).to_vec();
            credits.extend_from_slice(rows(&wiki));
            // Keep release-level vetoes from the original adjudication.
            // In particular a prior compilation rejection needs explicit review.
            let rejected:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM enrichment_gemini_audit WHERE release_id=? AND dispatched_at=? AND result='invalid_release_or_compilation')",params![r,submitted],|row|row.get(0))?;
            if !rejected {
                changes = candidates(&a, &reply, &credits, rows(&apple));
            }
            if state == "ready" {
                reason = if payload.get("tools").is_some() {
                    "missing_search_sources"
                } else {
                    "invalid_source_reference"
                };
                if checked(&response, &payload)
                    .and_then(|(v, s)| evaluate_with_sources(&a, &v, &mut reason, s))
                    .is_some()
                {
                    reason = "candidate";
                }
            }
        }
    }
    let mut written = 0;
    for (entity, field, value) in changes {
        if !gate.is_idle_now() {
            return Ok(true);
        }
        if reason == "invalid_release_or_compilation" {
            continue;
        }
        let kind = if entity == r { "release" } else { "track" };
        if schema::is_entity_or_field_user_locked(&tx, kind, &entity, field)? {
            continue;
        }
        // A later automated or user correction always wins over delayed evidence.
        if tx.execute("INSERT OR IGNORE INTO metadata_overlays(entity_type,entity_id,field_name,value_text,origin,provider,source_signature)
          SELECT ?1,?2,?3,?4,'auto','gemini',?5 WHERE NOT EXISTS(SELECT 1 FROM enrichment_recovery_history WHERE batch_id=?6 AND entity_id=?2 AND field=?3)",params![kind,entity,field,value,raw,id])?==0{continue}
        tx.execute(
            "INSERT INTO enrichment_recovery_history VALUES(?,?,?,'null',?,?)",
            params![id, entity, field, value, epoch_secs()],
        )?;
        for name in [
            field.to_string(),
            format!("received:{field}"),
            format!("applied:{field}"),
        ] {
            tx.execute("INSERT INTO enrichment_field_routes VALUES(?1/60*60,'deep','gemini',?2,1) ON CONFLICT DO UPDATE SET n=n+1",params![epoch_secs(),name])?;
        }
        written += 1;
    }
    if written > 0 {
        schema::mark_curate_queue_projection_stale(&tx, &r)?;
    }
    if state == "ready" {
        Audit {
            at: submitted.unwrap_or_default(),
            model: account.split(':').next().unwrap_or_default().to_owned(),
            result: if written > 0 {
                "fields_applied"
            } else {
                reason
            },
            response,
        }
        .save(&tx, &r)?;
        tx.execute(
            "UPDATE enrichment_batches SET state='consumed' WHERE id=?",
            [id],
        )?;
        tx.execute("UPDATE enrichment_jobs SET next_attempt_at=min(next_attempt_at,?1) WHERE release_id=?2 AND strategy='album_lookup' AND status='pending'",params![epoch_secs(),r])?;
    }
    tx.execute(
        "INSERT INTO enrichment_batch_evaluation VALUES(?,?,?)",
        params![id, epoch_secs(), written],
    )?;
    if gate.is_idle_now() {
        tx.commit()?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn album() -> LocalAlbum {
        LocalAlbum {
            release_id: "r".into(),
            title: "Kaadhal Mannan".into(),
            language_hint: Some("Tamil".into()),
            tracks: [
                "Vaanum Mannum",
                "Thendral Varum",
                "Different Song",
                "Other Song",
                "Final Track",
            ]
            .iter()
            .enumerate()
            .map(|(i, title)| matcher::LocalTrack {
                track_id: i.to_string(),
                title: title.to_string(),
                duration_secs: 200.,
                artist: "Unknown Artist".into(),
                album_artist: None,
                track_number: None,
                disc_number: None,
                release_year: None,
                mb_recording_id: None,
                original_album: None,
                is_compilation: false,
                locked_fields: HashSet::new(),
            })
            .collect(),
            ..Default::default()
        }
    }
    #[test]
    fn sparse_tracks_confirm_year_but_drift_and_conflicts_hold_credits() {
        let a = album();
        let reply = json!({"album":"Kadhal Mannan (Original Motion Picture Soundtrack)","compilation":false,"year":1998,"tracks":[{"title":"Vaanum Mannum","singers":"Vocalist"},{"title":"Thendral Varum","singers":"Singer"}]});
        let mut wiki = vec![];
        for (i, t) in rows(&reply["tracks"]).iter().enumerate() {
            wiki.push(json!({"sourceUrl":"https://en.wikipedia.org/wiki/Film","filmEvidence":true,"title":t["title"],"artist":t["singers"],"seconds":200+i*20,"releaseYear":1998}));
        }
        let c = candidates(&a, &reply, &wiki, &[]);
        assert!(c.iter().any(|v| v.1 == "year"), "{c:?}");
        assert_eq!(c.iter().filter(|v| v.1 == "track_artist").count(), 1);
        wiki[0]["releaseYear"] = json!(2001);
        wiki[0]["artist"] = json!("Other");
        assert!(candidates(&a, &reply, &wiki, &[]).is_empty());
        assert!(candidates(&a, &reply, &[], &[]).is_empty());
    }
    #[test]
    fn evaluation_is_idempotent_even_for_orphaned_replies() {
        let db = Connection::open_in_memory().unwrap();
        schema::ensure_schema(&db).unwrap();
        let gate = EnrichmentIdleGate::new(std::sync::Arc::new(
            super::super::super::super::gate::GateRegistry::new(),
        ));
        db.execute("INSERT INTO enrichment_batches(release_id,signature,account,raw,revision,payload,created,state,response) VALUES('r','s','model','raw',0,'{}',1,'ready','{}')",[]).unwrap();
        assert!(next(&db, &gate).unwrap());
        assert!(!next(&db, &gate).unwrap());
        assert_eq!(
            db.query_row("select count(*) from enrichment_gemini_audit", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    #[ignore = "requires a disposable, sanitized SQLite test fixture"]
    fn offline_recovery() {
        let db = Connection::open(std::env::var("CADENCE_RECOVERY_FIXTURE").unwrap()).unwrap();
        let gate = EnrichmentIdleGate::new(std::sync::Arc::new(
            super::super::super::super::gate::GateRegistry::new(),
        ));
        assert_eq!(
            db.query_row("pragma application_id", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            115
        );
        let mut count = 0;
        while next(&db, &gate).unwrap() {
            count += 1;
            assert!(count <= 5000);
        }
        assert!(count > 0);
        println!("{count} responses replayed");
    }
}
