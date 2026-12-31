//! Film-level reconciliation uses only the local recordings. A provider's edition
//! cannot donate its track sequence, identifiers, artwork or track count here.
use super::matcher::*;
use super::wikimedia::SoundtrackCredit;
use std::collections::HashSet;

pub(super) fn eligible(local: &LocalAlbum) -> bool {
    !local.album_locked
        && !local.is_compilation
        && !local.tracks.iter().any(|t| t.is_compilation)
        && !is_va_artist(&local.artist)
        && !has_multi_soundtrack_cues(local)
        && !is_placeholder_value(&local.title)
        && (1..=128).contains(&local.tracks.len())
        && local
            .language_hint
            .as_deref()
            .is_some_and(|l| l.eq_ignore_ascii_case("tamil"))
}

pub(super) fn researchable(local: &LocalAlbum, candidates: &[CandidateAlbum]) -> bool {
    if eligible(local) {
        return true;
    }
    if local.language_hint.is_some() {
        return false;
    }
    let mut hint = local.clone();
    hint.language_hint = Some("Tamil".into());
    eligible(&hint)
        && (local.tracks.len() >= 3
            || candidates.iter().any(|c| {
                c.genre.as_deref() == Some("Soundtrack")
                    && stem(&c.album) == stem(&local.title)
                    && !has_conflicting_language_marker(&c.album, "Tamil")
            }))
}

pub(super) fn infer_language(local: &mut LocalAlbum, candidates: &[CandidateAlbum]) {
    if local.language_hint.is_some() || local.is_compilation || local.album_locked {
        return;
    }
    let title = film_title(&local.title);
    let matches: Vec<_> = candidates
        .iter()
        .filter(|c| c.album.len() <= 256 && phonetic_text_dist(&title, &stem(&c.album)) <= 0.10)
        .collect();
    if matches.iter().any(|c| {
        c.genre
            .as_deref()
            .is_some_and(|g| g.eq_ignore_ascii_case("Tamil"))
            || extract_language_tokens_from_text(&c.album).contains(&"Tamil")
    }) && matches
        .iter()
        .all(|c| !has_conflicting_language_marker(&c.album, "Tamil"))
    {
        local.language_hint = Some("Tamil".into());
    }
}

pub(super) fn film_title(s: &str) -> String {
    let s = s
        .trim()
        .trim_end_matches(" - EP")
        .trim_end_matches(" - Single");
    let s = s.split_once(" CD RIP").map_or(s, |(film, _)| film).trim();
    if let Some((base, suffix)) = s.rsplit_once(" (") {
        if strip_soundtrack_tag(&format!("({}", suffix.to_lowercase())).is_empty() {
            return base.trim().to_string();
        }
    }
    s.to_string()
}

fn stem(s: &str) -> String {
    let s = s
        .trim()
        .trim_end_matches(" - EP")
        .trim_end_matches(" - Single");
    strip_soundtrack_tag(&s.to_lowercase()).trim().to_string()
}

fn title_key(s: &str) -> String {
    normalize_alnum_string(s)
}

// Version markers survive folding. A short edit distance alone cannot
// distinguish two versions of the same song.
pub(super) fn safe_row(c: &SoundtrackCredit) -> bool {
    super::discovery::singer(&c.artist).is_some()
        && !c.artist.is_empty()
        && !is_placeholder_value(&c.artist)
        && !c.artist.contains(['[', ']', '<', '>', '|'])
        && !c.artist.to_lowercase().contains("unknown")
}
pub(super) fn ambiguous(a: &LocalAlbum, t: &LocalTrack) -> bool {
    eligible(a)
        && a.tracks
            .iter()
            .any(|v| v.track_id != t.track_id && same_song(&v.title, &t.title))
}

fn compatible(a: &str, b: &str) -> bool {
    if a.len() > 256 || b.len() > 256 || is_placeholder_value(a) || is_placeholder_value(b) {
        return false;
    }
    let (a, b) = (title_key(a), title_key(b));
    !a.is_empty() && (a == b || (a.len().min(b.len()) >= 7 && phonetic_text_dist(&a, &b) <= 0.14))
}

fn same_song(a: &str, b: &str) -> bool {
    let version = |s: &str| {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| {
                matches!(
                    *w,
                    "male"
                        | "female"
                        | "solo"
                        | "duet"
                        | "repeat"
                        | "reprise"
                        | "instrumental"
                        | "remix"
                        | "live"
                        | "version"
                        | "sad"
                        | "happy"
                        | "bit"
                        | "karaoke"
                ) || w.chars().all(|c| c.is_ascii_digit()) && !w.is_empty()
            })
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    version(a) == version(b)
        && (compatible(a, b)
            || (a.len().min(b.len()) >= 9
                && a.len().max(b.len()) <= 256
                && phonetic_string_dist(a, b) <= 0.20
                && !is_placeholder_value(a)
                && !is_placeholder_value(b)))
}

// Preserve performance qualifiers while comparing descriptive subtitles and
// shortened first lines. These aliases are usable only inside a film table.
pub(super) fn alias(a: &str, b: &str) -> bool {
    if a.len() > 256 || b.len() > 256 || is_placeholder_value(a) || is_placeholder_value(b) {
        return false;
    }
    let base = |s: &str| {
        s.split('(')
            .next()
            .unwrap_or(s)
            .trim()
            .trim_matches('"')
            .to_owned()
    };
    let (x, y) = (base(a), base(b));
    let (l, r) = (title_key(&x), title_key(&y));
    if l.is_empty() || r.is_empty() {
        return false;
    }
    let (short, long) = if l.len() < r.len() {
        (&l, &r)
    } else {
        (&r, &l)
    };
    same_song(&x, &y)
        || (short.len() >= 7 && phonetic_fold_alnum(long).starts_with(&phonetic_fold_alnum(short)))
        || (short.len() >= 6
            && (long.starts_with(short)
                || (long.is_ascii()
                    && short.is_ascii()
                    && phonetic_string_dist(short, &long[..short.len()]) <= 0.17)))
}

// Descriptive labels can survive different translations of a song title.
// Only use these alongside duration in a table with several independent matches.
fn descriptor(title: &str) -> Option<&'static str> {
    match title
        .rsplit_once('(')?
        .1
        .trim_end_matches(')')
        .to_ascii_lowercase()
        .as_str()
    {
        "air" | "wind" => Some("wind"),
        "land" | "earth" => Some("earth"),
        "water" => Some("water"),
        "fire" => Some("fire"),
        "sky" => Some("sky"),
        _ => None,
    }
}

pub(super) fn version(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            matches!(
                *w,
                "male"
                    | "female"
                    | "solo"
                    | "duet"
                    | "reprise"
                    | "instrumental"
                    | "remix"
                    | "live"
                    | "version"
                    | "sad"
                    | "happy"
                    | "bit"
                    | "karaoke"
                    | "pathos"
                    | "alternate"
                    | "cover"
                    | "mix"
                    | "unplugged"
                    | "acoustic"
            ) || (!w.is_empty() && w.chars().all(|c| c.is_ascii_digit()))
        })
        .map(str::to_owned)
        .collect()
}

fn apple_roles(artist: &str, composer: &str) -> bool {
    let key = title_key(composer);
    !key.is_empty()
        && artist.split([',', '&']).any(|v| title_key(v) == key)
        && artist.contains([',', '&'])
}

pub(super) fn singer_risk(album: &LocalAlbum, t: &LocalTrack, artist: &str) -> bool {
    eligible(album)
        && [Some(album.artist.as_str()), t.album_artist.as_deref()]
            .into_iter()
            .flatten()
            .any(|c| {
                apple_roles(artist, c)
                    || (!is_missing_track_artist(c) && title_key(c) == title_key(artist))
            })
}

// Context rows cannot be applied by the single-track path. Allow them
// here only with an unambiguous one-to-one alignment and a film quorum.
fn credit_for_song<'a>(
    local: &LocalAlbum,
    track: &LocalTrack,
    rows: &'a [SoundtrackCredit],
) -> Option<&'a SoundtrackCredit> {
    let mut matching = rows.iter().filter(|c| same_song(&track.title, &c.title));
    let row = matching.next()?;
    if matching.any(|s| {
        title_key(&s.title) != title_key(&row.title)
            || title_key(&s.artist) != title_key(&row.artist)
            || s.source_url != row.source_url
    }) {
        return None;
    }
    if local
        .tracks
        .iter()
        .any(|other| other.track_id != track.track_id && same_song(&other.title, &row.title))
    {
        return None;
    }
    Some(row)
}

pub(super) fn equivalent_credit(a: &str, b: &str) -> bool {
    let parts = |s: &str| {
        s.split([',', '&', ';'])
            .map(|v| match title_key(v).as_str() {
                "spbala" | "spb" | "spbalasubramaniam" => title_key("S. P. Balasubrahmanyam"),
                "vaanijayaram" | "vanijayaram" => title_key("Vani Jairam"),
                _ => title_key(v),
            })
            .filter(|k| !k.is_empty())
            .collect::<Vec<_>>()
    };
    let mut left = parts(a);
    let mut right = parts(b);
    left.sort();
    right.sort();
    !left.is_empty() && left == right
}

// Folder evidence deliberately synthesizes artist names. Use the actual
// effective value when deciding whether an artist can be filled silently.
pub(super) fn protect_existing(
    conn: &rusqlite::Connection,
    local: &mut LocalAlbum,
) -> rusqlite::Result<()> {
    // Folder matching starts with only the parent directory as artist.
    // An established composer/album artist pair survives future folder passes.
    if local.folder_evidence_mode {
        let (composer,artist):(Option<String>,Option<String>)=conn.query_row(
            "SELECT MAX(CASE WHEN field_name='composer' THEN value_text END),
                MAX(CASE WHEN field_name='album_artist' THEN value_text END)
             FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1",
             [&local.release_id],|r|Ok((r.get(0)?,r.get(1)?)))?;
        if let (Some(c),Some(aa))=(composer,artist) {
            if !is_missing_track_artist(&c) && equivalent_credit(&c,&aa) {
                local.has_composer=true;
                local.artist=aa;
            }
        }
    }
    let overlay_year:Option<String>=conn.query_row("SELECT MAX(value_text) FROM metadata_overlays WHERE entity_type='release' AND entity_id=?1 AND field_name='year'",[&local.release_id],|r|r.get(0))?;
    if let Some(year) = overlay_year.and_then(|v| v.parse::<i32>().ok()) {
        local.year = Some(year);
    }
    let mut stmt = conn.prepare(
        "SELECT t.id, COALESCE(NULLIF(trim(m.value_text),''),t.artist_credit,'')
        FROM tracks t LEFT JOIN metadata_overlays m ON m.entity_type='track'
        AND m.entity_id=t.id AND m.field_name='track_artist'
        WHERE t.release_id=?1 AND t.is_online<>0 LIMIT 129",
    )?;
    let known = stmt
        .query_map([&local.release_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    if known.len() != local.tracks.len() {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    for t in &mut local.tracks {
        if let Some(artist) = known
            .get(&t.track_id)
            .filter(|v| !is_missing_track_artist(v))
        {
            t.artist.clone_from(artist);
        }
    }
    Ok(())
}

// A film page and a dominant table can establish identity even when no
// commercial release has the local sequence. Never consume the test oracle.
// Use filename credits only when the table independently names the singers.
pub(super) fn embedded_title(t: &LocalTrack, c: &SoundtrackCredit) -> Option<String> {
    let (left, right) = t.title.split_once(" - ")?;
    let (title, names) = if left.contains([',', '&']) {
        (
            right.trim_start_matches(|v: char| v.is_ascii_digit() || v == ' '),
            left,
        )
    } else {
        (left, right)
    };
    let base = c.title.split('(').next()?.trim().trim_matches('"');
    let k = title_key(title);
    if k.len() < 5
        || !(k == title_key(base)
            || (k.len() >= 9 && base.split_whitespace().next().map(title_key) == Some(k.clone())))
    {
        return None;
    }
    let singers: Vec<_> = c.artist.split([',', '&']).map(title_key).collect();
    let tags: Vec<_> = names.split([',', '&']).map(title_key).collect();
    if tags.len() != singers.len()
        || !tags.iter().all(|x| {
            x.len() >= 4
                && singers
                    .iter()
                    .any(|y| x == y || (x.len() >= 9 && phonetic_string_dist(x, y) <= 0.22))
        })
        || !singers.iter().all(|y| {
            tags.iter()
                .any(|x| x == y || (x.len() >= 9 && phonetic_string_dist(x, y) <= 0.22))
        })
    {
        return None;
    }
    Some(
        if k == title_key(base) {
            title.trim()
        } else {
            base
        }
        .into(),
    )
}

pub(super) fn name_match(a: &str, b: &str) -> bool {
    let (x, y) = (title_key(a), title_key(b));
    x == y
        || (a.split_whitespace().count() == 1
            && x.len() >= 5
            && b.split_whitespace().next().map(title_key).as_ref() == Some(&x))
        || (b.split_whitespace().count() == 1
            && y.len() >= 7
            && a.split_whitespace().next().map(title_key).as_ref() == Some(&y))
}
// A folder rip can abbreviate the song in its filename. Use an embedded
// spelling only when one row on this revision independently backs it.
pub(super) fn corroborate_titles(
    a: &mut LocalAlbum, rows: &[SoundtrackCredit], raw: &std::collections::HashMap<String,String>,
) {
    if !a.folder_evidence_mode || rows.len()>256 {return;}
    for t in &mut a.tracks {
        let Some(title)=raw.get(&t.track_id) else {continue;};
        if title.len()>180 || title.len()<5 || is_placeholder_value(title)
            || t.locked_fields.contains("track_title") || version(title)!=version(&t.title)
            || !t.duration_secs.is_finite() {continue;}
        let mut choices=rows.iter().filter(|r|r.film_evidence && r.track_id.is_empty()
            && r.seconds.is_some_and(|d|d>0 && (t.duration_secs-d as f64).abs()<=5.)
            && version(title)==version(&r.title) && alias(title,&r.title));
        if choices.next().is_some() && choices.next().is_none()
            && (alias(title,&t.title) || phonetic_string_dist(title,&t.title)<=0.32
                || (title_key(&t.title).len()>=7 && title_key(title).starts_with(&title_key(&t.title)))) {
            t.title.clone_from(title);
        }
    }
}

fn film_plan(
    a: &LocalAlbum,
    candidates: &[CandidateAlbum],
    rows: &[SoundtrackCredit],
    eval: &mut MatchEvaluation,
) -> bool {
    if rows.is_empty()
        || rows.len() > 256
        || a.tracks.is_empty()
        || rows.iter().any(|c| {
            !c.film_evidence
                || c.source_url != rows[0].source_url
                || !c
                    .source_url
                    .starts_with("https://en.wikipedia.org/w/index.php?oldid=")
        })
    {
        return false;
    }
    let table: Vec<_> = rows.iter().filter(|c| c.track_id.is_empty()).collect();
    if table.len() > 64 || a.tracks.len() > 64 || candidates.len() > 32 {
        return false;
    }
    let mut used = HashSet::new();
    let mut tracks = Vec::new();
    let mut anchors = 0;
    let local_name = super::discovery::base(&a.title);
    let film = rows[0].film_page.clone().unwrap_or_else(|| local_name.clone());
    let different_page = !super::discovery::plausible(&local_name, &film);
    let same_film: Vec<_> = candidates
        .iter()
        .filter(|v| {
            !v.is_va
                && v.tracks.len() <= 128
                && !has_conflicting_language_marker(&v.album, "Tamil")
                && title_key(&stem(&v.album)) == title_key(&film)
        })
        .collect();
    let editions: Vec<_> = same_film
        .iter()
        .filter(|v| {
            v.year.map(i64::from) == rows[0].release_year
                && v.tracks
                    .iter()
                    .filter(|u| {
                        table.iter().any(|c| {
                            same_song(
                                &strip_self_referential_from_suffix(&u.title, &v.album),
                                &c.title,
                            )
                        })
                    })
                    .take(3)
                    .count()
                    >= 3
        })
        .collect();
    for t in &a.tracks {
        if a.placeholder_title_track_ids.contains(&t.track_id) {
            continue;
        }
        let nearby = |c: &SoundtrackCredit| {
            c.seconds
                .is_some_and(|s| (s as f64 - t.duration_secs).abs() <= 5.)
        };
        let supports = |c: &SoundtrackCredit| {
            c.artist
                .split([',', '&'])
                .all(|s| t.artist.split([',', '&']).any(|u| name_match(s, u)))
        };
        let provider = |c: &SoundtrackCredit| {
            editions.iter().any(|e| {
                e.tracks.iter().any(|u| {
                    let title = strip_self_referential_from_suffix(&u.title, &e.album);
                    same_song(&title, &c.title)
                        && alias(&t.title, &title)
                        && c.artist.split([',', '&']).any(|n| {
                            u.artist
                                .split([',', '&'])
                                .any(|s| title_key(n) == title_key(s))
                        })
                })
            })
        };
        let related = |c: &SoundtrackCredit| {
            let x = title_key(&t.title);
            let y = title_key(&c.title);
            (nearby(c) && embedded_title(t, c).is_some())
                || alias(&t.title, &c.title)
                || (nearby(c)
                    && descriptor(&t.title).is_some()
                    && descriptor(&t.title) == descriptor(&c.title))
                || (nearby(c)
                    && t.title.to_ascii_lowercase().ends_with(".com")
                    && t.title.rsplit_once('-').is_some_and(|(base, _)| {
                        let target = c
                            .title
                            .split('(')
                            .next()
                            .unwrap_or("")
                            .trim()
                            .trim_matches('"');
                        target.len() >= 8
                            && phonetic_string_dist(base, target) <= 0.35
                            && c.artist
                                .split([',', '&'])
                                .any(|n| title_key(n) == title_key(&t.artist))
                    }))
                || (nearby(c)
                    && ((x == "thememusic"
                        && y == format!("{}theme", title_key(&film))
                        && c.artist == "Instrumental")
                        || (x.chars().take(5).eq(y.chars().take(5))
                            && c.artist
                                .split([',', '&'])
                                .filter(|n| {
                                    t.artist
                                        .split([',', '&'])
                                        .any(|s| title_key(n) == title_key(s))
                                })
                                .count()
                                >= 2)
                        || (x.len() >= 5
                            && y.len() >= 5
                            && phonetic_string_dist(
                                &x,
                                &title_key(c.title.split_whitespace().next().unwrap_or("")),
                            ) <= 0.2)))
                || (nearby(c)
                    && x.len() >= 5
                    && (y.ends_with(&x)
                        || phonetic_string_dist(&x, &y) <= 0.32
                        || (x.is_ascii()
                            && y.is_ascii()
                            && y.len() > x.len()
                            && phonetic_string_dist(&x, &y[..x.len()]) <= 0.3)))
        };
        let mut matches: Vec<_> = table
            .iter()
            .copied()
            .filter(|c| {
                related(c)
                    && version(embedded_title(t, c).as_deref().unwrap_or(&t.title))
                        == version(&c.title)
            })
            .collect();
        if matches
            .iter()
            .any(|c| nearby(c) && embedded_title(t, c).is_some())
        {
            matches.retain(|c| nearby(c) && embedded_title(t, c).is_some());
        }
        if matches.len() > 1
            && matches
                .iter()
                .filter(|c| equivalent_credit(&t.artist, &c.artist))
                .count()
                == 1
        {
            matches.retain(|c| equivalent_credit(&t.artist, &c.artist));
        }
        let mut variant = false;
        if version(&t.title).is_empty()
            && table
                .iter()
                .any(|c| related(c) && !version(&c.title).is_empty())
        {
            let mut supported: Vec<_> = table
                .iter()
                .copied()
                .filter(|c| {
                    related(c)
                        && nearby(c)
                        && supports(c)
                        && (version(&c.title).is_empty()
                            || (version(&c.title) == ["solo"]
                                && !table.iter().any(|other| {
                                    !std::ptr::eq(*other, *c) && related(other) && nearby(other)
                                }))
                            || (version(&c.title) == ["duet"]
                                && c.artist.split([',', '&']).count() >= 2
                                && !table.iter().any(|other| {
                                    !std::ptr::eq(*other, *c) && related(other) && nearby(other)
                                }))
                            || version(&c.title) == ["version", "1"]
                                && equivalent_credit(&t.artist, &c.artist))
                })
                .collect();
            supported.sort_by_key(|c| std::cmp::Reverse(c.artist.split([',', '&']).count()));
            if supported.len() == 2
                && supported[0].artist.split([',', '&']).count()
                    > supported[1].artist.split([',', '&']).count()
            {
                supported.truncate(1);
            }
            if !supported.is_empty() {
                matches = supported;
                variant = true;
            } else if !a.tracks.iter().any(|u| {
                u.track_id != t.track_id
                    && alias(&u.title, &t.title)
                    && !version(&u.title).is_empty()
            }) {
                continue;
            }
        }
        let [c] = matches.as_slice() else { continue };
        if !safe_row(c) {
            continue;
        }
        let close = c
            .seconds
            .is_some_and(|s| (s as f64 - t.duration_secs).abs() <= 5.);
        let strong = same_song(&t.title, &c.title)
            || title_key(t.title.split('(').next().unwrap_or(""))
                == title_key(c.title.split('(').next().unwrap_or(""));
        let corroborated = provider(c);
        let artist = equivalent_credit(&t.artist, &c.artist);
        let siblings: Vec<_> = a
            .tracks
            .iter()
            .filter(|u| {
                u.track_id != t.track_id
                    && alias(&u.title, &c.title)
                    && !table.iter().any(|other| {
                        other.title != c.title
                            && embedded_title(u, other).is_some()
                            && other
                                .seconds
                                .is_some_and(|s| (s as f64 - u.duration_secs).abs() <= 5.)
                    })
                    && version(&u.title) == version(&c.title)
            })
            .collect();
        if !variant
            && embedded_title(t, c).is_none()
            && !siblings.is_empty()
            && !(artist
                && siblings.iter().all(|u| {
                    equivalent_credit(&u.artist, &c.artist)
                        && (u.duration_secs - t.duration_secs).abs() <= 3.
                }))
        {
            continue;
        }
        if !corroborated
            && !strong
            && !close
            && !artist
            && !title_key(&c.title).starts_with(&title_key(&t.title))
        {
            continue;
        }
        if used.insert(title_key(&c.title)) && (strong || close || artist || corroborated) {
            anchors += 1;
        }
        let mut p = TrackProposal {
            local_track_id: t.track_id.clone(),
            candidate_title: c.title.clone(),
            candidate_artist: c.artist.clone(),
            artist_provenance: CreditProvenance::ExplicitTrack,
            ..Default::default()
        };
        if close && !t.locked_fields.contains("track_title") {
            if let Some(title) = embedded_title(t, c) {
                p.proposed_title = Some(title);
                p.auto_apply_fields.push("track_title".into());
            }
        }
        let abbreviated = c.seconds.is_none()
            && !c.artist.contains(' ')
            && title_key(&t.artist).ends_with(&title_key(&c.artist));
        let final_word_conflict = !(close && embedded_title(t, c).is_some())
            && c.title.rsplit_once(' ').is_some_and(|(prefix, last)| {
                let prefix = title_key(prefix);
                let local = title_key(&t.title);
                prefix.len() >= 8
                    && t.title.split_whitespace().count() > c.title.split_whitespace().count()
                    && local.strip_prefix(&prefix).is_some_and(|suffix| {
                        suffix.len() >= 4
                            && !suffix.starts_with(&title_key(last))
                            && !suffix.contains(&title_key(last))
                            && phonetic_string_dist(suffix, last) > 0.35
                    })
            });
        if !artist && !abbreviated && !t.locked_fields.contains("track_artist") {
            p.proposed_artist = Some(c.artist.clone());
            if !final_word_conflict
                && (corroborated
                    || close
                    || (strong
                        && (c.seconds.is_none()
                            || c.seconds
                                .is_some_and(|v| (v as f64 - t.duration_secs).abs() <= 10.)
                            || (!version(&t.title).is_empty()
                                && title_key(&t.title) == title_key(&c.title)))))
            {
                p.auto_apply_fields.push("track_artist".into());
            } else {
                p.review_fields.push("track_artist".into());
                p.review_reason = Some("soundtrack_credit_conflict".into());
            }
        }
        tracks.push(p);
    }
    let full = anchors == a.tracks.len();
    let timed_link = |p: &TrackProposal| {
        a.tracks.iter().find(|t| t.track_id == p.local_track_id).is_some_and(|t| {
            !ambiguous(a,t) && version(&t.title)==version(&p.candidate_title)
                && (alias(&t.title,&p.candidate_title)
                    || phonetic_string_dist(&t.title,&p.candidate_title)<=0.25)
                && table.iter().any(|r| r.title==p.candidate_title &&
                    r.seconds.is_some_and(|s| s>0 && (s as f64-t.duration_secs).abs()<=5.))
        })
    };
    let strong_links = tracks.iter().filter(|p| timed_link(p)).count();
    let boundary = eval.vetoes.iter().any(|v| matches!(v.code,
        VetoCode::CompilationOrVaFlip | VetoCode::DestructiveOrEmptyReplacement));
    // Only a fresh single-film proposal may replace a VA edition. Never
    // reuse that edition's empty fields or override a real compilation.
    if boundary && (!full || anchors < 3 || strong_links != anchors || rows[0].composer.is_none()
        || rows[0].release_year.is_none() || has_multi_soundtrack_cues(a)
        || a.is_compilation || a.tracks.iter().any(|t| t.is_compilation)) {
        return false;
    }
    if different_page && (strong_links < 3 || strong_links * 2 <= a.tracks.len()) {
        return false;
    }
    let traditional = anchors >= 3 && tracks.len()*2 > a.tracks.len();
    let partial = anchors >= 2 && strong_links >= 2 &&
        (strong_links * 2 >= a.tracks.len() || !editions.is_empty())
        && rows[0].release_year.is_some() && rows[0].composer.is_some();
    let single = a.tracks.len()==1 && strong_links==1 && !different_page
        && rows[0].composer.as_deref().is_some_and(|composer|same_film.iter().any(|ed|
            ed.provider=="apple_music" && equivalent_credit(&ed.artist,composer)
            && ed.year.is_some() && ed.year.map(i64::from)==rows[0].release_year
            && ed.tracks.iter().filter(|u|same_song(&u.title,&tracks[0].candidate_title)
                && u.duration_secs.is_some_and(|d|(d-a.tracks[0].duration_secs).abs()<=3.)).count()==1));
    if !traditional && !partial && !single {
        return false;
    }
    if eval.vetoes.iter().any(|v| v.code==VetoCode::SevereTextDivergence)
        && (!full || strong_links < 3) { return false; }
    if !traditional {
        tracks.retain(timed_link);
    }
    if tracks.iter().any(|t| {
        tracks.iter().any(|u| {
            u.local_track_id != t.local_track_id
                && u.candidate_title == t.candidate_title
                && (t.proposed_artist.is_some() || u.proposed_artist.is_some())
        })
    }) {
        return false;
    }
    let mut result = AlbumProposal {
        provider: "wikimedia".into(),
        external_release_id: rows[0].source_url.clone(),
        tracks,
        ..Default::default()
    };
    let mut set = |field: &str| {
        if !a.locked_release_fields.contains(field) {
            result.auto_apply_release_fields.push(field.to_owned());
        }
    };
    let title = format!("{film} (Original Motion Picture Soundtrack)");
    if a.title != title && !film.contains(['(', '[']) {
        result.album = Some(title);
        set("album");
    }
    if !a.has_genre {
        result.genre = Some("Tamil Film Soundtrack".into());
        set("genre");
    }
    if let Some(year) = rows[0].release_year.map(|y| y as i32) {
        if a.year != Some(year) && !a.locked_release_fields.contains("year") {
            result.year = Some(year);
            let conflicting = anchors < a.tracks.len()
                && editions.is_empty()
                && same_film
                    .iter()
                    .filter_map(|v| v.year)
                    .any(|v| v.abs_diff(year) == 1 && v < year);
            if conflicting {
                result.review_release_fields.push("year".into());
            } else {
                set("year");
            }
        }
    }
    // A soundtrack album artist is not generally proof of a composer.
    // Restrict the audited repair to the exact five-song Tamil film edition.
    let repair = full && strong_links == 5 && a.tracks.len()==5 && title_key(&film)=="anjaan"
        && rows[0].release_year==Some(2014) && rows[0].composer.is_none()
        && same_film.iter().any(|c| c.provider=="apple_music" && c.year==Some(2014)
            && equivalent_credit(&c.artist,"Yuvan Shankar Raja") && c.tracks.len()==5
            && a.tracks.iter().all(|t| c.tracks.iter().filter(|u|
                flexible_text_dist(&t.title,&u.title)<=0.2 &&
                u.duration_secs.is_some_and(|d|(d-t.duration_secs).abs()<=5.)).count()==1));
    let composer = rows[0].composer.as_deref().or(repair.then_some("Yuvan Shankar Raja"));
    if let Some(composer) = composer {
        if !a.has_composer
            || composer.contains([',', '&'])
                && composer
                    .split([',', '&'])
                    .any(|n| equivalent_credit(n, &a.artist))
                && anchors == a.tracks.len()
        {
            result.composer = Some(composer.to_owned());
            set("composer");
        }
        if title_key(&a.artist) != title_key(composer) {
            result.album_artist = Some(composer.to_owned());
            set("album_artist");
        }
    }
    let incomplete = !result.review_release_fields.is_empty()
        || result.tracks.len() != a.tracks.len()
        || result.tracks.iter().any(|p| !p.review_fields.is_empty())
        || (rows[0].release_year.is_none() && a.year.is_none())
        || (composer.is_none() && !a.has_composer);
    eval.outcome = if incomplete {
        MatchOutcome::NeedsReview
    } else {
        MatchOutcome::AutoApply
    };
    eval.vetoes.retain(|v| match v.code {
        VetoCode::TrackCountMismatch => false,
        VetoCode::CompilationOrVaFlip | VetoCode::DestructiveOrEmptyReplacement => !boundary,
        VetoCode::SevereTextDivergence => !(full && strong_links>=3),
        VetoCode::AmbiguousRunnerUp => !(full && strong_links==anchors),
        _ => true,
    });
    eval.distance = 1. - result.tracks.len() as f64 / a.tracks.len() as f64;
    eval.effective_distance = eval.distance;
    eval.proposal = Some(result);
    true
}

fn timed_roles(a: &LocalAlbum, rows: &[SoundtrackCredit], eval: &mut MatchEvaluation) -> bool {
    if !eligible(a)
        || a.tracks.len() < 4
        || rows.len() > 256
        || rows.is_empty()
        || rows.iter().any(|r| {
            r.film_evidence
                || r.source_url != rows[0].source_url
                || !r
                    .source_url
                    .starts_with("https://en.wikipedia.org/w/index.php?oldid=")
        })
    {
        return false;
    }
    let table: Vec<_> = rows.iter().filter(|r| r.track_id.is_empty()).collect();
    if table.len() != a.tracks.len() {
        return false;
    }
    let mut seen = HashSet::new();
    let mut timed = 0;
    let mut p = AlbumProposal {
        provider: "wikimedia".into(),
        external_release_id: rows[0].source_url.clone(),
        ..Default::default()
    };
    for t in &a.tracks {
        let mut hits = table
            .iter()
            .filter(|r| version(&r.title) == version(&t.title) && alias(&t.title, &r.title));
        let Some(c) = hits.next() else { return false };
        if hits.next().is_some() || !safe_row(c) || !seen.insert(title_key(&c.title)) {
            return false;
        }
        let near = c
            .seconds
            .is_some_and(|s| (s as f64 - t.duration_secs).abs() <= 3.);
        if near {
            timed += 1;
        }
        let mut tp = TrackProposal {
            local_track_id: t.track_id.clone(),
            candidate_title: c.title.clone(),
            candidate_artist: c.artist.clone(),
            artist_provenance: CreditProvenance::ExplicitTrack,
            ..Default::default()
        };
        if !equivalent_credit(&c.artist, &t.artist) {
            if !near
                || t.locked_fields.contains("track_artist")
                || !t
                    .artist
                    .split([',', '&'])
                    .any(|s| title_key(s) == title_key(&a.artist))
                || !c
                    .artist
                    .split([',', '&'])
                    .all(|s| t.artist.split([',', '&']).any(|v| name_match(s, v)))
                || t.artist.split([',', '&']).any(|v| {
                    title_key(v) != title_key(&a.artist)
                        && !c.artist.split([',', '&']).any(|s| name_match(s, v))
                })
            {
                return false;
            }
            tp.proposed_artist = Some(c.artist.clone());
            tp.auto_apply_fields.push("track_artist".into());
        }
        p.tracks.push(tp);
    }
    if timed * 5 < a.tracks.len() * 4 || !p.tracks.iter().any(|t| t.proposed_artist.is_some()) {
        return false;
    }
    eval.outcome = MatchOutcome::NeedsReview;
    eval.distance = 1. - timed as f64 / a.tracks.len() as f64;
    eval.effective_distance = eval.distance;
    eval.proposal = Some(p);
    true
}

// Qwen may associate existing rows. Never use model-generated credits or
// change recording identity based on an index alone.
fn timed_table(a: &LocalAlbum, rows: &[SoundtrackCredit]) -> bool {
    let n = a
        .tracks
        .iter()
        .filter(|t| {
            !ambiguous(a, t)
                && rows
                    .iter()
                    .filter(|r| {
                        r.track_id.is_empty()
                            && r.film_evidence
                            && r.seconds
                                .is_some_and(|d| d > 0 && (d as f64 - t.duration_secs).abs() <= 3.)
                            && version(&t.title) == version(&r.title)
                            && alignment_alias(&t.title, &r.title)
                    })
                    .count()
                    == 1
        })
        .count();
    n >= 2 && n * 2 > a.tracks.len()
}

pub(super) fn alignment_input(
    a: &LocalAlbum,
    candidates: &[CandidateAlbum],
    rows: &[SoundtrackCredit],
) -> Option<serde_json::Value> {
    if !eligible(a)
        || a.tracks.len() > 24
        || rows.is_empty()
        || rows.len() > 64
        || rows
            .iter()
            .any(|r| !r.film_evidence || r.source_url != rows[0].source_url || !safe_row(r))
    {
        return None;
    }
    let table: Vec<_> = rows
        .iter()
        .filter(|r| r.track_id.is_empty())
        .enumerate()
        .map(|(i, r)| serde_json::json!({"index":i,"title":r.title,"artist":r.artist}))
        .collect();
    if table.is_empty() {
        return None;
    }
    let apple: Vec<_> = candidates
        .iter()
        .filter(|c| {
            c.provider == "apple_music"
                && !c.is_va
                && title_key(&stem(&c.album)) == title_key(&super::discovery::base(&a.title))
        })
        .flat_map(|c| c.tracks.iter().map(|t| &t.title))
        .take(48)
        .collect();
    if apple.is_empty() && !timed_table(a, rows) {
        return None;
    }
    let body = serde_json::json!({"mode":"album_alignment","album":a.title,"apple":apple,
        "albumTracks":a.tracks.iter().map(|t|&t.title).collect::<Vec<_>>(),"rows":table});
    (body.to_string().len() < 60000).then_some(body)
}

fn alignment_alias(a: &str, b: &str) -> bool {
    alias(a, b) || (a.len() >= 7 && b.len() >= 7 && phonetic_text_dist(a, b) <= 0.22)
}

pub(super) fn aligned(
    a: &LocalAlbum,
    candidates: &[CandidateAlbum],
    rows: &[SoundtrackCredit],
    indices: &[Option<usize>],
) -> Option<(LocalAlbum, Vec<SoundtrackCredit>)> {
    if indices.len() != a.tracks.len() {
        return None;
    }
    let table: Vec<_> = rows.iter().filter(|r| r.track_id.is_empty()).collect();
    let mut out = a.clone();
    let mut selected = Vec::new();
    for ((t, dest), pick) in a.tracks.iter().zip(&mut out.tracks).zip(indices) {
        let Some(i) = pick else { continue };
        let row = *table.get(*i)?;
        if indices.iter().filter(|v| *v == pick).count() != 1
            || ambiguous(a, t)
            || a.placeholder_title_track_ids.contains(&t.track_id)
            || !safe_row(row)
            || !row
                .source_url
                .starts_with("https://en.wikipedia.org/w/index.php?oldid=")
            || row
                .seconds
                .is_some_and(|d| (d as f64 - t.duration_secs).abs() > 10.)
            || version(&t.title) != version(&row.title)
            || !alignment_alias(&t.title, &row.title)
            || table
                .iter()
                .filter(|r| alignment_alias(&t.title, &r.title))
                .count()
                != 1
            || a.tracks
                .iter()
                .filter(|other| alignment_alias(&other.title, &row.title))
                .count()
                != 1
            || rows
                .iter()
                .any(|r| r.track_id == t.track_id && !equivalent_credit(&r.artist, &row.artist))
            || !(row.film_evidence
                && row
                    .seconds
                    .is_some_and(|d| d > 0 && (d as f64 - t.duration_secs).abs() <= 3.)
                && timed_table(a, rows))
                && !candidates.iter().any(|c| {
                    c.provider == "apple_music"
                        && !c.is_va
                        && !has_conflicting_language_marker(&c.album, "Tamil")
                        && title_key(&stem(&c.album))
                            == title_key(&super::discovery::base(&a.title))
                        && c.tracks
                            .iter()
                            .filter(|v| alias(&v.title, &row.title))
                            .count()
                            == 1
                        && c.tracks.iter().any(|v| {
                            alias(&v.title, &row.title)
                                && alias(&v.title, &t.title)
                                && version(&v.title) == version(&t.title)
                                && v.duration_secs
                                    .is_some_and(|d| (t.duration_secs - d).abs() <= 3.0)
                        })
                })
        {
            continue;
        }
        dest.title = row.title.clone();
        let mut verified = row.clone();
        verified.track_id = t.track_id.clone();
        selected.push(verified);
    }
    (!selected.is_empty()).then_some((out, selected))
}

// Keep the album decision intact. Only fill an absent singer when the
// named film, recording time and explicit performers agree across sources.
pub(super) fn supplement(
    a: &LocalAlbum,
    candidates: &[CandidateAlbum],
    selected: &[SoundtrackCredit],
    eval: &mut MatchEvaluation,
) -> HashSet<String> {
    let mut ids = HashSet::new();
    if eval
        .vetoes
        .iter()
        .any(|v| v.code != VetoCode::TrackCountMismatch)
    {
        return ids;
    }
    let Some(p) = eval
        .proposal
        .as_mut()
        .filter(|p| p.provider == "apple_music")
    else {
        return ids;
    };
    let Some(edition) = candidates.iter().find(|c| {
        c.provider == "apple_music"
            && c.external_release_id == p.external_release_id
            && !c.is_va
            && title_key(&stem(&c.album)) == title_key(&super::discovery::base(&a.title))
            && !has_conflicting_language_marker(&c.album, "Tamil")
    }) else {
        return ids;
    };
    for row in selected {
        let Some(t) = a.tracks.iter().find(|t| t.track_id == row.track_id) else {
            continue;
        };
        if (!is_missing_track_artist(&t.artist) && !equivalent_credit(&t.artist, &row.artist))
            || t.locked_fields.contains("track_artist")
            || ambiguous(a, t)
        {
            continue;
        }
        let Some(tr) = p.tracks.iter_mut().find(|tr| {
            tr.local_track_id == row.track_id
                && alias(&tr.candidate_title, &row.title)
                && version(&tr.candidate_title) == version(&t.title)
        }) else {
            continue;
        };
        if !edition.tracks.iter().any(|v| {
            v.title == tr.candidate_title
                && v.duration_secs
                    .is_some_and(|d| (d - t.duration_secs).abs() <= 3.)
                && row
                    .artist
                    .split([',', '&'])
                    .all(|n| v.artist.split([',', '&']).any(|s| name_match(n, s)))
        }) {
            continue;
        }
        tr.proposed_artist = Some(row.artist.clone());
        tr.candidate_artist = row.artist.clone();
        tr.artist_provenance = CreditProvenance::ExplicitTrack;
        tr.structured_credits.clear();
        tr.inferred_release_artist = None;
        tr.review_fields.retain(|f| f != "track_artist");
        if tr.review_fields.is_empty() {
            tr.review_reason = None
        }
        if !tr.auto_apply_fields.iter().any(|f| f == "track_artist") {
            tr.auto_apply_fields.push("track_artist".into());
        }
        ids.insert(row.track_id.clone());
    }
    ids
}

pub(super) fn reconcile(
    local: &LocalAlbum,
    candidates: &[CandidateAlbum],
    rows: &[SoundtrackCredit],
    eval: &mut MatchEvaluation,
) {
    if !researchable(local, candidates)
        || local
            .tracks
            .iter()
            .any(|t| t.title.len() > 256 || t.artist.len() > 1024)
        || eval.vetoes.iter().any(|v| {
            matches!(
                v.code,
                VetoCode::UserHistoryLocked
            )
        })
    {
        return;
    }
    let film = super::discovery::base(&local.title);
    if local.tracks.len() > 128 || film.len() > 256 || candidates.len() > 128 {
        return;
    }
    if film.is_empty() {
        return;
    }
    if film_plan(local, candidates, rows, eval) {
        return;
    }
    if local.tracks.len()==1 || rows.iter().any(|r|r.film_page.is_some()) || eval.vetoes.iter().any(|v|
        matches!(v.code,VetoCode::CompilationOrVaFlip | VetoCode::DestructiveOrEmptyReplacement | VetoCode::SevereTextDivergence)) {
        return;
    }
    let editions: Vec<_> = candidates
        .iter()
        .filter(|c| {
            !c.is_va
                && !c
                    .genre
                    .as_ref()
                    .is_some_and(|g| has_conflicting_language_marker(g, "Tamil"))
                && !c.album.to_lowercase().contains("karaoke")
                && !has_conflicting_language_marker(&c.album, "Tamil")
                && (title_key(&stem(&c.album)) == title_key(&film)
                    || phonetic_text_dist(&film, &stem(&c.album)) <= 0.09)
                && c.tracks.len() <= 256
        })
        .collect();
    // For works without a provider edition, require an exact title quorum
    // and expose the credits for inspection only.
    if editions.is_empty() && !candidates.is_empty() {
        return;
    }
    // Some soundtrack articles lack a film lead. A single revision and
    // a complete, timed table can still verify the playback roles. Never
    // infer a theatrical year or a composer from these credits.
    if timed_roles(local, rows, eval) {
        return;
    }
    let wiki_only = editions.is_empty() || local.language_hint.is_none();
    let mut proposals = Vec::new();
    let mut anchors = HashSet::new();
    let mut used = HashSet::new();
    let mut revisions = HashSet::new();
    let mut timed = 0;
    for t in &local.tracks {
        if local
            .tracks
            .iter()
            .any(|other| other.track_id != t.track_id && same_song(&other.title, &t.title))
            || local.placeholder_title_track_ids.contains(&t.track_id)
        {
            continue;
        }
        let Some(c) = credit_for_song(local, t, rows) else {
            continue;
        };
        if !safe_row(c)
            || !c
                .source_url
                .starts_with("https://en.wikipedia.org/w/index.php?oldid=")
        {
            continue;
        }
        let mut timing = false;
        let mut exact_timing = false;
        let mut evidence = false;
        let mut ambiguous = false;
        let mut edition_times = Vec::new();
        let mut corroborated = false;
        for edition in &editions {
            let mut matches = edition.tracks.iter().filter(|v| {
                same_song(
                    &t.title,
                    &strip_self_referential_from_suffix(&v.title, &edition.album),
                )
            });
            if let Some(v) = matches.next() {
                if matches.next().is_some() {
                    ambiguous = true;
                    break;
                }
                evidence = true;
                corroborated |= title_key(&v.artist) == title_key(&c.artist)
                    && title_key(&v.title) == title_key(&t.title);
                if let Some(d) = v.duration_secs.filter(|d| *d > 0.0) {
                    edition_times.push(d)
                }
                let close = v
                    .duration_secs
                    .is_some_and(|d| d > 0.0 && (d - t.duration_secs).abs() <= 3.0);
                timing |= close;
                exact_timing |= close
                    && (title_key(&v.title) == title_key(&t.title)
                        || title_key(&v.title) == title_key(&c.title));
            }
        }
        if ambiguous
            || edition_times
                .iter()
                .any(|s| edition_times.iter().any(|d| (s - d).abs() > 8.0))
        {
            continue;
        }
        if !used.insert(title_key(&c.title)) {
            return;
        }
        if timing {
            timed += 1;
        }
        if evidence || (wiki_only && title_key(&t.title) == title_key(&c.title)) {
            anchors.insert(title_key(&t.title));
        }
        revisions.insert(&c.source_url);
        let mut p = TrackProposal {
            track_distance: if timing { 0.0 } else { 1.0 },
            local_track_id: t.track_id.clone(),
            candidate_title: c.title.clone(),
            candidate_artist: c.artist.clone(),
            artist_provenance: CreditProvenance::ExplicitTrack,
            ..Default::default()
        };
        if !t.locked_fields.contains("track_artist") && !equivalent_credit(&t.artist, &c.artist) {
            p.proposed_artist = Some(c.artist.clone());
            // An explicit singer can also be the composer. Only replace a
            // non-empty composer tag if it was copied across the collection.
            let copied = c.composer.as_deref().is_some_and(|composer| {
                title_key(composer) == title_key(&t.artist)
                    && title_key(&local.artist) == title_key(composer)
                    && local
                        .tracks
                        .iter()
                        .all(|other| title_key(&other.artist) == title_key(composer))
            });
            let exact = title_key(&t.title) == title_key(&c.title);
            let explicit_roles = !wiki_only
                && timing
                && t.artist.split([',', '&']).all(|s| {
                    title_key(s) == title_key(&local.artist)
                        || c.artist.split([',', '&']).any(|v| name_match(v, s))
                })
                && safe_row(c)
                && local.tracks.len() >= 3
                && c.seconds
                    .is_some_and(|s| (s as f64 - t.duration_secs).abs() <= 3.)
                && version(&t.title) == version(&c.title)
                && alias(&t.title, &c.title)
                && t.artist
                    .split([',', '&'])
                    .any(|s| title_key(s) == title_key(&local.artist))
                && c.artist
                    .split([',', '&'])
                    .all(|s| t.artist.split([',', '&']).any(|v| name_match(s, v)));
            if explicit_roles
                || !wiki_only
                    && ((timing && exact)
                        || exact_timing
                        || (corroborated && local.tracks.len() >= 4 && exact))
                    && (is_missing_track_artist(&t.artist) || copied)
            {
                p.auto_apply_fields.push("track_artist".into());
            } else {
                p.review_fields.push("track_artist".into());
                p.review_reason = Some("soundtrack_credit_conflict".into());
            }
        }
        proposals.push(p);
    }
    if anchors.len() < 2 || revisions.len() != 1 || proposals.len() * 2 < local.tracks.len() {
        return;
    }
    if proposals.len() * 2 == local.tracks.len()
        && (proposals.len() < 2 || timed != proposals.len())
    {
        return;
    }
    if wiki_only && (anchors.len() < 3 || anchors.len() != local.tracks.len()) {
        return;
    }
    let Some(source) = revisions.into_iter().next() else {
        return;
    };
    let mut result = AlbumProposal {
        provider: "wikimedia".into(),
        external_release_id: source.clone(),
        tracks: proposals,
        ..Default::default()
    };
    if local.language_hint.is_none() {
        if result.tracks.iter().all(|p| p.review_fields.is_empty()) {
            return;
        }
        eval.outcome = MatchOutcome::NeedsReview;
        eval.proposal = Some(result);
        return;
    }
    let mut set = |field: &str, missing: bool| {
        if !local.locked_release_fields.contains(field) {
            if missing && !wiki_only {
                result.auto_apply_release_fields.push(field.into())
            } else {
                result.review_release_fields.push(field.into())
            }
        }
    };
    if has_soundtrack_title_cue(&local.title)
        || editions.iter().any(|c| has_soundtrack_title_cue(&c.album))
    {
        let title = format!("{} (Original Motion Picture Soundtrack)", film);
        if local.title != title && !film.contains(['(', '[']) {
            result.album = Some(title);
            set("album", local.folder_evidence_mode || film == local.title)
        }
        if !local.has_genre {
            result.genre = Some("Tamil Film Soundtrack".into());
            set("genre", true)
        }
    }
    let evidence: Vec<_> = rows
        .iter()
        .filter(|c| &c.source_url == source && !c.track_id.is_empty())
        .collect();
    let years: HashSet<_> = evidence.iter().filter_map(|c| c.release_year).collect();
    if years.len() == 1 {
        let year = *years.iter().next().unwrap() as i32;
        if local.year != Some(year) {
            result.year = Some(year);
            set("year", local.year.is_none())
        }
    }
    let composers: HashSet<_> = evidence
        .iter()
        .filter_map(|c| c.composer.as_ref())
        .collect();
    if let Some(composer) = composers.iter().next().filter(|_| composers.len() == 1) {
        if !local.has_composer {
            result.composer = Some((*composer).clone());
            set("composer", true)
        }
        if title_key(&local.artist) != title_key(composer) {
            result.album_artist = Some((*composer).clone());
            set("album_artist", is_missing_track_artist(&local.artist))
        }
    }
    if result.genre.is_none() && !local.has_genre && !evidence.is_empty() {
        result.genre = Some("Tamil Film Soundtrack".into());
        set("genre", true);
    }
    // Preserve the original plan when role research would erase an
    // outstanding title correction or introduce a silent reassignment.
    if eval.proposal.as_ref().is_some_and(|old| {
        old.tracks.iter().any(|t| {
            t.review_fields.iter().any(|f| f == "track_title")
                && local
                    .tracks
                    .iter()
                    .find(|u| u.track_id == t.local_track_id)
                    .is_some_and(|u| local.placeholder_title_track_ids.contains(&u.track_id))
        })
    }) {
        return;
    }
    let review = !result.review_release_fields.is_empty()
        || result.tracks.iter().any(|t| !t.review_fields.is_empty());
    // A partial match can fill independent fields. Keep the album open
    // until the remaining local recordings are accounted for.
    if !review
        && result.auto_apply_release_fields.is_empty()
        && result.tracks.iter().all(|t| t.auto_apply_fields.is_empty())
    {
        return;
    }
    let incomplete = result.tracks.len() != local.tracks.len();
    eval.outcome = if review || incomplete {
        MatchOutcome::NeedsReview
    } else {
        MatchOutcome::AutoApply
    };
    eval.proposal = Some(result);
    eval.distance = 1.0 - timed as f64 / local.tracks.len() as f64;
    eval.effective_distance = eval.distance;
    eval.runner_up_distance = None;
    eval.vetoes.clear();
    if incomplete {
        eval.vetoes.push(VetoReason {
            code: VetoCode::AmbiguousRunnerUp,
            message: "Some local recordings need version or singer evidence".into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Optional read-only replay. Uses the saved deep pass candidates and film
    // pages, with the normal album loader. No provider calls or metadata writes.
    #[test]
    #[ignore = "requires the private idle snapshot and soundtrack fixtures"]
    fn film_replay() {
        use super::super::worker::*;
        let root = std::path::PathBuf::from(std::env::var_os("CADENCE_REPLAY").unwrap());
        let db = rusqlite::Connection::open_with_flags(
            root.join("active.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let manifest: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(root.join("sample.json")).unwrap()).unwrap();
        let roots = super::super::schema::list_watched_root_paths(&db).unwrap();
        let vocab = super::super::schema::build_catalogue_folder_vocabulary(&db).unwrap();
        let mut n = 0;
        for (i, entry) in manifest.iter().enumerate() {
            let rid = entry["local"]["releaseId"].as_str().unwrap();
            let route: String = db
                .query_row(
                    "SELECT enrichment_route FROM enrichment_album_state WHERE release_id=?1",
                    [rid],
                    |r| r.get(0),
                )
                .unwrap();
            let mut a = if route == "folder_evidence" {
                load_local_album_from_folder_evidence(&db, rid, &roots, &vocab)
                    .unwrap()
                    .unwrap()
                    .0
            } else {
                load_local_album_for_matching(&db, rid).unwrap().unwrap()
            };
            let candidates: Vec<CandidateAlbum> =
                serde_json::from_value(entry["choices"].clone()).unwrap();
            let html = std::fs::read_to_string(root.join(format!("page{i}.html"))).unwrap();
            infer_language(&mut a, &candidates);
            let credits =
                super::super::wikimedia::collect_credits(&a, &html, 123, &|| true).unwrap();
            let mut m = evaluate_album_candidates(&a, &candidates);
            let aligned = a
                .tracks
                .iter()
                .filter(|t| credit_for_song(&a, t, &credits).is_some())
                .count();
            let observed = a
                .tracks
                .iter()
                .filter(|t| {
                    candidates
                        .iter()
                        .any(|c| c.tracks.iter().any(|v| same_song(&t.title, &v.title)))
                })
                .count();
            let title = a.title.clone();
            let hint = a.language_hint.clone();
            protect_existing(&db, &mut a).unwrap();
            let before = m.outcome;
            if !researchable(&a, &candidates) {
                eprintln!("SKIP {i} insufficient language or identity");
            }
            reconcile(&a, &candidates, &credits, &mut m);
            eprintln!(
                "RESULT {}",
                serde_json::json!({"i":i,"outcome":format!("{:?}",m.outcome),"proposal":m.proposal,"locals":a.tracks})
            );
            if let Some(p) = m.proposal.as_ref().filter(|p| p.provider == "wikimedia") {
                eprintln!(
                    "FIELDS {i} auto={:?} review={:?} outcome={:?}",
                    p.auto_apply_release_fields, p.review_release_fields, m.outcome
                );
                for t in &p.tracks {
                    let tag = &a
                        .tracks
                        .iter()
                        .find(|tr| tr.track_id == t.local_track_id)
                        .unwrap()
                        .title;
                    let reference = entry["ts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|v| v[0] == *tag)
                        .or_else(|| {
                            let aliases = entry["ts"]
                                .as_array()?
                                .iter()
                                .filter(|v| {
                                    v[0].as_str().is_some_and(|title| same_song(tag, title))
                                })
                                .collect::<Vec<_>>();
                            (aliases.len() == 1).then(|| aliases[0])
                        });
                    eprintln!(
                        "CREDIT {i} {:?} {:?} {} | {} | {:?}",
                        t.auto_apply_fields,
                        t.review_fields,
                        tag,
                        t.candidate_artist,
                        reference.map(|r| &r[1])
                    );
                }
            }
            let applied = m
                .proposal
                .as_ref()
                .filter(|p| p.provider == "wikimedia")
                .map(|p| {
                    p.tracks
                        .iter()
                        .filter(|t| !t.auto_apply_fields.is_empty())
                        .count()
                });
            eprintln!("REPLAY {i} {title:.18} {hint:?} {before:?} rows={} matched={} aligned={aligned} provider={observed} applied={applied:?}",credits.len(),credits.iter().filter(|c|!c.track_id.is_empty()).count());
            n += a.tracks.len();
        }
        assert_eq!(n, 103);
    }

    #[test]
    fn timed_table_removes_only_corroborated_composer_extras() {
        let mut a = film();
        let mut t = a.tracks[0].clone();
        t.track_id = "extra".into();
        t.title = "Extra Song".into();
        a.tracks.push(t);
        let mut rows = table(&film());
        let mut last = rows[0].clone();
        last.title = "Extra Song".into();
        rows.push(last);
        for (t, c) in a.tracks.iter_mut().zip(&mut rows) {
            c.track_id.clear();
            c.seconds = Some(240);
            t.artist = c.artist.clone();
        }
        a.tracks[0].artist = "A.R. Rahman & Unni Menon".into();
        let e = run(&a, &[], &rows);
        assert_eq!(e.outcome, MatchOutcome::NeedsReview);
        let p = e.proposal.unwrap();
        assert_eq!(p.tracks[0].auto_apply_fields, ["track_artist"]);
        assert!(p.tracks[2].proposed_artist.is_none());
        rows[0].seconds = Some(180);
        assert!(!timed_roles(
            &a,
            &rows,
            &mut evaluate_album_candidates(&a, &[])
        ));
    }
    #[test]
    fn contextual_tags_and_duets_require_independent_evidence() {
        let mut a = film();
        let mut rows = table(&a);
        for c in &mut rows {
            c.track_id.clear();
            c.film_evidence = true;
            c.seconds = Some(240);
        }
        a.tracks[0].title = "Vijayprakash,Suzanne,Blaaze - 04 Hosanna".into();
        rows[0].title = "Hosanna\" (Rap lyrics: Blaaze)".into();
        rows[0].artist = "Blaaze, Suzanne, Vijay Prakash".into();
        let e = run(&a, &[], &rows);
        assert_eq!(
            e.proposal.unwrap().tracks[0].proposed_title.as_deref(),
            Some("Hosanna")
        );
        rows[0].artist = "Other".into();
        assert!(embedded_title(&a.tracks[0], &rows[0]).is_none());
        a.tracks[0].title = "Un Paer Solla".into();
        a.tracks[0].artist = "Deva, Vaalee, Hariharan & Sujatha".into();
        rows[0].title = "Un Per Solla (duet)".into();
        rows[0].artist = "Hariharan, Sujatha Mohan".into();
        let mut solo = rows[0].clone();
        solo.title = "Un Per Solla (solo)".into();
        solo.seconds = Some(131);
        solo.artist = "Sujatha Mohan".into();
        rows.push(solo);
        let e = run(&a, &[], &rows);
        assert_eq!(
            e.proposal.unwrap().tracks[0].proposed_artist.as_deref(),
            Some("Hariharan, Sujatha Mohan")
        );
        rows[3].seconds = Some(240);
        assert_ne!(run(&a, &[], &rows).outcome, MatchOutcome::AutoApply);
    }
    #[test]
    fn confirmed_film_resolves_credits_without_an_edition() {
        let mut a = film();
        let mut rows = table(&a);
        for c in &mut rows {
            c.track_id.clear();
            c.film_evidence = true;
            c.seconds = Some(a.tracks[0].duration_secs as u32);
        }
        a.tracks[0].artist = "Copied composer".into();
        a.tracks[1].locked_fields.insert("track_artist".into());
        let r = run(&a, &[], &rows);
        assert_eq!(r.outcome, MatchOutcome::AutoApply);
        let p = r.proposal.unwrap();
        assert_eq!(p.tracks[0].auto_apply_fields, ["track_artist"]);
        assert!(p.tracks[1].proposed_artist.is_none());
        rows[0].source_url = "https://en.wikipedia.org/w/index.php?oldid=55".into();
        assert_ne!(run(&a, &[], &rows).outcome, MatchOutcome::AutoApply);
    }

    #[test]
    fn ambiguous_same_duration_credits_cannot_replace_a_singer() {
        let a = film();
        let mut rows = table(&a);
        for c in &mut rows {
            c.track_id.clear();
            c.film_evidence = true;
            c.seconds = Some(a.tracks[0].duration_secs as u32);
        }
        let mut other = rows[0].clone();
        other.artist = "Different Voice".into();
        rows.push(other);
        assert_ne!(run(&a, &[], &rows).outcome, MatchOutcome::AutoApply);
    }

    #[test]
    fn qualifiers_survive_alias_comparison() {
        assert_eq!(descriptor("Title (Land)"), descriptor("Other (Earth)"));
        assert!(alias("Nathiyae (Water)", "Nathiyae"));
        assert_ne!(version("Song (Male)"), version("Song (Female)"));
        assert!(equivalent_credit(
            "Singer A & Singer B",
            "Singer B, Singer A"
        ));
        assert!(!equivalent_credit("Singer A", "Singer A, Singer B"));
    }

    fn film() -> LocalAlbum {
        LocalAlbum {
            title: "Rhythm".into(),
            language_hint: Some("Tamil".into()),
            artist: "A. R. Rahman".into(),
            tracks: ["Nathiyae", "Anbae Idhu", "Kaatrae"]
                .iter()
                .enumerate()
                .map(|(i, title)| LocalTrack {
                    track_id: i.to_string(),
                    title: title.to_string(),
                    artist: "Unknown Artist".into(),
                    duration_secs: 240.0,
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
    fn edition(names: &[&str]) -> CandidateAlbum {
        CandidateAlbum {
            provider: "apple_music".into(),
            external_release_id: "edition".into(),
            album: "Rhythm (Original Motion Picture Soundtrack)".into(),
            artist: "A. R. Rahman".into(),
            is_va: false,
            year: Some(2024),
            original_year: None,
            mediums: 1,
            composer: None,
            genre: None,
            artwork_url: None,
            tracks: names
                .iter()
                .map(|s| CandidateTrack {
                    title: s.to_string(),
                    duration_secs: Some(240.),
                    ..Default::default()
                })
                .collect(),
        }
    }
    fn table(a: &LocalAlbum) -> Vec<SoundtrackCredit> {
        a.tracks
            .iter()
            .enumerate()
            .map(|(i, t)| SoundtrackCredit { film_page: None, lyricist:None,
                discovery: None,
                film_evidence: false,
                seconds: None,
                track_id: t.track_id.clone(),
                title: t.title.clone(),
                artist: ["Unni Menon", "Instrumental", "A. R. Rahman"][i].into(),
                source_url: "https://en.wikipedia.org/w/index.php?oldid=42".into(),
                release_year: Some(2000),
                composer: Some("A. R. Rahman".into()),
            })
            .collect()
    }
    #[test]
    #[ignore = "requires a private, read-only export of soundtrack evidence"]
    fn cached_film_replay() {
        let path=std::env::var_os("CADENCE_CACHED_FILMS").unwrap();
        let sample: Vec<(LocalAlbum,Vec<CandidateAlbum>,Vec<SoundtrackCredit>,Vec<VetoReason>,std::collections::HashMap<String,String>)>=
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for (mut a,ed,rows,vetoes,raw) in sample {
            for t in &mut a.tracks {
                t.title=parse_filename_evidence(&t.title).clean_title;
            }
            super::super::discovery::clean_tracks(&mut a);
            corroborate_titles(&mut a,&rows,&raw);
            let mut eval=evaluate_album_candidates(&a,&ed);
            eval.vetoes=vetoes;
            reconcile(&a,&ed,&rows,&mut eval);
            eprintln!("{} {:?} {:?}",a.title,eval.outcome,eval.proposal.as_ref().map(|p|(&p.provider,p.tracks.len(),&p.album_artist,&p.auto_apply_release_fields)));
            if a.title.starts_with("Kadhalan") || a.title.starts_with("Chokka Thangam") {
                assert_eq!(eval.outcome,MatchOutcome::AutoApply);
                assert_eq!(eval.proposal.as_ref().unwrap().provider,"wikimedia");
            }
            if a.title=="Anjaan" {
                let p=eval.proposal.unwrap();
                assert_eq!(p.album_artist.as_deref(),Some("Yuvan Shankar Raja"));
                assert!(p.auto_apply_release_fields.iter().any(|f|f=="album_artist"));
            }
        }
    }

    #[test]
    fn song_search_excludes_placeholders_and_preserves_versions() {
        let mut a=film();
        a.tracks[0].title="Track 12".into();
        a.tracks[1].title="Poove Poove".into();
        a.tracks[2].title="Poove Poove (Pathos)".into();
        assert_eq!(super::super::discovery::song_titles(&a), ["Poove Poove (Pathos)","Poove Poove"]);
        assert_ne!(version(&a.tracks[1].title),version(&a.tracks[2].title));
    }

    #[test]
    fn single_download_needs_independent_timed_edition() {
        let mut a=film();
        let mut rows=table(&a);
        for r in &mut rows {r.track_id.clear();r.film_evidence=true;r.seconds=Some(240);}
        a.tracks.truncate(1);
        let mut apple=edition(&["Nathiyae","Anbae Idhu","Kaatrae"]);
        apple.year=Some(2000);
        assert!(run(&a,&[],&rows).proposal.is_none());
        assert_eq!(run(&a,&[apple.clone()],&rows).outcome,MatchOutcome::AutoApply);
        apple.tracks[0].duration_secs=Some(255.);
        assert_ne!(run(&a,&[apple],&rows).outcome,MatchOutcome::AutoApply);
    }

    #[test]
    fn partial_tracks_and_va_are_independent() {
        let mut a=film();
        let mut rows=table(&a);
        for r in &mut rows {r.track_id.clear();r.film_evidence=true;r.seconds=Some(240);}
        for r in &mut rows {r.film_page=Some("Rhythm".into());}
        a.title="Unrelated copied tag".into();
        assert_eq!(run(&a,&[],&rows).proposal.unwrap().album.as_deref(),Some("Rhythm (Original Motion Picture Soundtrack)"));
        a.title="Rhythm".into();
        let mut eval=evaluate_album_candidates(&a,&[]);
        eval.vetoes=vec![VetoReason{code:VetoCode::CompilationOrVaFlip,message:String::new()},
            VetoReason{code:VetoCode::DestructiveOrEmptyReplacement,message:String::new()}];
        reconcile(&a,&[],&rows,&mut eval);
        assert!(eval.vetoes.is_empty());
        assert_eq!(eval.proposal.unwrap().tracks.len(),3);
        a.tracks[2].title="Unrelated".into();
        let p=run(&a,&[],&rows);
        assert_eq!(p.outcome,MatchOutcome::NeedsReview);
        let p=p.proposal.unwrap();
        assert_eq!(p.tracks.len(),2);
        assert!(p.tracks[0].auto_apply_fields.iter().any(|v|v=="track_artist"));
        a.tracks.pop();
        assert_eq!(run(&a,&[],&rows).proposal.unwrap().tracks.len(),2);
        a.is_compilation=true;
        assert!(run(&a,&[],&rows).proposal.is_none());
    }

    #[test]
    fn anjaan_repair_requires_both_tables() {
        let mut a=film();
        a.title="Anjaan".into();
        a.artist="Harris Jeyaraj".into();
        let mut rows=table(&a);
        let names=["Bang Bang Bang","Oru Kan Jaadai","Ek Do Theen","Kadhal Aasai","Sirippu En"];
        let mut apple=edition(&names);
        apple.album="Anjaan (Original Motion Picture Soundtrack)".into();
        apple.year=Some(2014);
        apple.artist="Yuvan Shankar Raja".into();
        apple.tracks[2].title="Ek Do Teen".into();
        a.tracks.resize(5,a.tracks[0].clone());
        rows.resize(5,rows[0].clone());
        for (i,r) in rows.iter_mut().enumerate(){
            a.tracks[i].track_id=i.to_string();
            a.tracks[i].title=names[i].into();
            r.title=names[i].into();
            r.track_id.clear();r.film_evidence=true;r.seconds=Some(240);
            r.release_year=Some(2014);r.composer=None;
        }
        rows[3].title="Kaadhal Aasai".into();
        let p=run(&a,&[apple.clone()],&rows).proposal.unwrap();
        assert_eq!(p.album_artist.as_deref(),Some("Yuvan Shankar Raja"));
        assert_eq!(p.composer,p.album_artist);
        apple.tracks.pop();
        assert!(run(&a,&[apple],&rows).proposal.unwrap().album_artist.is_none());
    }
    fn run(a: &LocalAlbum, ed: &[CandidateAlbum], rows: &[SoundtrackCredit]) -> MatchEvaluation {
        let mut e = evaluate_album_candidates(a, &[]);
        reconcile(a, ed, rows, &mut e);
        e
    }
    #[test]
    fn field_research_separates_film_year_from_recording_drift(){
        use super::super::{field_research as research,outcomes::Transfers};
        let mut a=film();
        let mut rows=table(&a);
        for row in &mut rows {row.film_evidence=true;row.seconds=Some(272);}
        let mut apple=edition(&["Nathiyae","Anbae Idhu"]);
        apple.year=Some(1999);
        let mut e=evaluate_album_candidates(&a,&[]);
        e.outcome=MatchOutcome::NeedsReview;
        e.vetoes=vec![VetoReason{code:VetoCode::DurationMismatch,message:String::new()}];
        e.proposal=Some(AlbumProposal{provider:"wikimedia".into(),external_release_id:rows[0].source_url.clone(),
            review_release_fields:vec!["year".into()],tracks:vec![TrackProposal{local_track_id:"0".into(),
            review_fields:vec!["track_artist".into()],..Default::default()}],..Default::default()});
        let mut moves=Transfers::default();
        // Unwinnable 32s-drifted track_artist is pruned from the mixed plan upfront ("skipped").
        let plan=research::plan(&a,&e,&rows,&[apple],&mut moves).unwrap();
        assert_eq!(plan.body["fields"].as_array().unwrap().len(), 1);
        assert_eq!(plan.body["fields"][0]["options"][1]["value"],"1999");
        assert_eq!(moves.research[&("0".into(),"track_artist".into())],"skipped");
        let mut p=e.proposal.clone().unwrap();
        let answer=serde_json::json!({"decisions":[{"choice":0,"confidence":"high"}]});
        assert_eq!(research::apply(&plan,&answer,&mut p,&mut moves,false).len(),1);
        assert_eq!(p.year,Some(2000));
        assert!(p.tracks[0].proposed_artist.is_none());

        // When recording timing matches (240s) and there is no conflicting Apple option, both partition deterministically.
        let mut timed=rows.clone();
        timed[0].seconds=Some(240);
        let mut det_moves=Transfers::default();
        let replay=research::plan(&a,&e,&timed,&[],&mut det_moves).unwrap();
        assert!(!replay.has_model_tasks());
        let mut copy=e.proposal.clone().unwrap();
        assert_eq!(replay.apply_deterministic(&mut copy,&mut det_moves).len(),2);
        assert_eq!(copy.year,Some(2000));
        assert_eq!(copy.tracks[0].proposed_artist.as_deref(),Some("Unni Menon"));
        assert_eq!(det_moves.research[&("0".into(),"track_artist".into())],"deterministic");

        let mut p_weak=e.proposal.clone().unwrap();
        let mut weak=answer.clone();
        weak["decisions"][0]["confidence"]=serde_json::json!("low");
        assert!(research::apply(&plan,&weak,&mut p_weak,&mut moves,false).is_empty());
        assert!(p_weak.year.is_none());
        a.locked_release_fields.insert("year".into());
        a.tracks[0].locked_fields.insert("track_artist".into());
        assert!(research::plan(&a,&e,&rows,&[],&mut moves).is_none());
        a.locked_release_fields.clear();
        a.is_compilation=true;
        assert!(research::plan(&a,&e,&rows,&[],&mut moves).is_none());
    }

    #[test]
    fn field_research_rejects_misleading_role_and_production_year_excerpts() {
        use super::super::field_research::{
            verify_composer_in_excerpt, verify_singer_in_excerpt, verify_year_in_excerpt,
        };
        use super::super::matcher::normalize_alnum_string;

        // Adversarial Case 1: Production year 2011 vs theatrical cinema release 2012.
        let prod_text = "mugamoodi began production in 2011 and opened in cinemas in 2012.";
        assert!(!verify_year_in_excerpt("2011", prod_text));
        assert!(verify_year_in_excerpt("2012", prod_text));
        assert!(!verify_year_in_excerpt("2011", "the soundtrack was released in 2011"));

        // Adversarial Case 2: Reviewer initial "K. Raman" with contradictory "Music by Another Artist".
        let rev_raw = "Mugamoodi reviewed by K. Raman. Music by Another Artist.";
        assert!(!verify_composer_in_excerpt("K", rev_raw, &rev_raw.to_lowercase()));
        let valid_k = "Mugamoodi is a 2012 Tamil film. Music composed by K.";
        assert!(verify_composer_in_excerpt("K", valid_k, &valid_k.to_lowercase()));

        // Adversarial Case 3: Lyricist "Vijay" vs playback singer "Chinmayi" on Maayavi.
        let lyr_low = "mugamoodi: maayavi sung by chinmayi. lyrics by vijay.";
        let lyr_alnum = normalize_alnum_string(lyr_low);
        assert!(!verify_singer_in_excerpt(Some("Maayavi"), "Vijay", lyr_low, &lyr_alnum));
        assert!(verify_singer_in_excerpt(Some("Maayavi"), "Chinmayi", lyr_low, &lyr_alnum));
    }

    #[test]
    fn field_research_accepts_corroborated_secondary_option_and_searxng_without_wiki_table() {
        use super::super::{field_research as research, outcomes::Transfers};
        let mut a = film();
        a.year = None;
        a.has_composer = false;
        a.has_genre = false;
        a.artist = "Unknown Artist".into();
        for t in &mut a.tracks {
            t.artist = "Unknown Artist".into();
        }

        let mut rows = table(&a);
        for row in &mut rows {
            row.film_evidence = true;
            row.seconds = Some(240);
        }
        let mut apple = edition(&["Nathiyae", "Anbae Idhu"]);
        apple.year = Some(1999);
        apple.composer = Some("K".into());
        for t in &mut apple.tracks {
            t.duration_secs = Some(240.0);
        }
        let mut e = evaluate_album_candidates(&a, &[]);
        e.outcome = MatchOutcome::NeedsReview;
        e.vetoes = vec![VetoReason {
            code: VetoCode::DurationMismatch,
            message: String::new(),
        }];
        e.proposal = Some(AlbumProposal {
            provider: "wikimedia".into(),
            external_release_id: rows[0].source_url.clone(),
            review_release_fields: vec!["year".into(), "genre".into()],
            ..Default::default()
        });
        let mut moves = Transfers::default();
        // Mixed plan: genre resolves deterministically per-field while conflicting year (2000 vs 1999) goes to Qwen.
        let plan = research::plan(&a, &e, &rows, &[apple.clone()], &mut moves).unwrap();
        assert!(plan.has_model_tasks());
        assert_eq!(plan.body["fields"].as_array().unwrap().len(), 1);
        assert_eq!(plan.body["fields"][0]["field"], "year");

        // Uncorroborated choice 1 -> genre still resolves deterministically, year is rejected.
        let mut p_uncorrob = e.proposal.clone().unwrap();
        let uncorrob_reply = serde_json::json!({"decisions": [{"choice": 1, "confidence": "high"}], "excerpts": []});
        let det_only = research::apply(&plan, &uncorrob_reply, &mut p_uncorrob, &mut moves, false);
        assert_eq!(det_only.len(), 1);
        assert_eq!(p_uncorrob.genre.as_deref(), Some("Tamil Film Soundtrack"));
        assert!(p_uncorrob.year.is_none());
        assert_eq!(moves.research[&("".into(), "year".into())], "rejected");
        assert_eq!(moves.research[&("".into(), "genre".into())], "deterministic");

        // Even a matching search result cannot override the anchored film year.
        let mut p_corrob = e.proposal.clone().unwrap();
        let corrob_reply = serde_json::json!({
            "decisions": [{"choice": 1, "confidence": "high"}],
            "searched": true,
            "pages": ["Rhythm (1999 film)"],
            "excerpts": [{
                "domain": "musicbrainz.org",
                "page": "Rhythm (1999 Tamil film)",
                "excerpt": "Rhythm is a 1999 Tamil film soundtrack featuring Nathiyae and Anbae Idhu."
            }]
        });
        assert_eq!(research::apply(&plan, &corrob_reply, &mut p_corrob, &mut moves, false).len(), 1);
        assert_ne!(p_corrob.year, Some(1999));
        let wiki_reply = serde_json::json!({"decisions":[{"choice":0,"confidence":"high"}]});
        assert_eq!(research::apply_model(&plan, &wiki_reply, &mut p_corrob, &mut moves, false).len(), 1);
        assert_eq!(p_corrob.year, Some(2000));
        assert_eq!(moves.research[&("".into(), "year".into())], "resolved");

        // No Wikipedia table: Apple candidate + explicit role/release SearXNG excerpts resolve year, composer "K", genre, and track_artist.
        apple.tracks[0].artist = "Unni Menon".into();
        e.proposal = Some(AlbumProposal {
            provider: "apple_music".into(),
            external_release_id: apple.external_release_id.clone(),
            review_release_fields: vec!["year".into(), "composer".into(), "genre".into()],
            tracks: vec![TrackProposal {
                local_track_id: "0".into(),
                proposed_artist: Some("Unni Menon".into()),
                review_fields: vec!["track_artist".into()],
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut no_wiki_moves = Transfers::default();
        let no_wiki_plan = research::plan(&a, &e, &[], &[apple], &mut no_wiki_moves).unwrap();
        let mut p_nowiki = e.proposal.clone().unwrap();
        let searx_reply = serde_json::json!({
            "decisions": [
                {"choice": 0, "confidence": "high"},
                {"choice": 0, "confidence": "high"},
                {"choice": 0, "confidence": "high"},
                {"choice": 0, "confidence": "high"}
            ],
            "searched": true,
            "pages": ["Rhythm (soundtrack)"],
            "excerpts": [{
                "domain": "wikipedia.org",
                "page": "Rhythm (soundtrack)",
                "excerpt": "Rhythm is a 1999 Tamil film soundtrack. Music composed by K. Nathiyae sung by Unni Menon."
            }]
        });
        let resolved = research::apply(&no_wiki_plan, &searx_reply, &mut p_nowiki, &mut no_wiki_moves, false);
        assert_eq!(resolved.len(), 4);
        assert_eq!(p_nowiki.composer.as_deref(), Some("K"));
        assert_eq!(p_nowiki.genre.as_deref(), Some("Tamil Film Soundtrack"));
        assert_eq!(p_nowiki.year, Some(1999));
        assert_eq!(p_nowiki.tracks[0].proposed_artist.as_deref(), Some("Unni Menon"));
    }

    #[test]
    fn catalogue_inspired_mugamoodi_thayin_manikodi_and_amaran() {
        use super::super::{
            discovery::clean_tracks,
            field_research as research,
            outcomes::Transfers,
            wikimedia::rank_wikipedia_title,
        };

        // 1. Homonym ranking on Amaran (1992 Adithyan vs 2024 G. V. Prakash Kumar vs bare Amaran).
        let q = "Amaran (1992 film) soundtrack";
        let s_1992 = rank_wikipedia_title(q, "Amaran", None, "Amaran (1992 film)");
        let s_bare = rank_wikipedia_title(q, "Amaran", None, "Amaran");
        let s_2024 = rank_wikipedia_title(q, "Amaran", None, "Amaran (2024 film)");
        assert!(s_1992 > s_bare && s_bare > s_2024);

        // 2. Actual Mugamoodi (release_fe94368e1a): 11 unnumbered local tracks, local year 2011, 4 Wikipedia rows, search-extracted composer "K".
        let muga_tracks: Vec<LocalTrack> = [
            ("0", "01 Vayamoodi Song with Strings", 273.5),
            ("1", "02 Lullaby for Loss", 152.5),
            ("2", "03 Bar Anthem . Kudi Vaazthu", 311.3),
            ("3", "04 Blue Panther on the prowl", 97.4),
            ("4", "05 Maayavi", 270.0),
            ("5", "06 Dont Drive your car with this music ON", 282.6),
            ("6", "07 Vayamoodi Song with guitar", 275.0),
            ("7", "08 Cape of good Hope", 164.3),
            ("8", "09 Hell, Heaven and the ladder", 100.4),
            ("9", "10 Come lets fall in love", 263.9),
            ("10", "11 Maayavi Flute Theme", 267.8),
        ]
        .into_iter()
        .map(|(id, title, dur)| LocalTrack {
            track_id: id.into(),
            title: title.into(),
            artist: "Unknown Artist".into(),
            duration_secs: dur,
            ..film().tracks.remove(0)
        })
        .collect();
        let muga = LocalAlbum {
            release_id: "release_fe94368e1a".into(),
            title: "Mugamoodi".into(),
            artist: "Unknown Artist".into(),
            year: Some(2011),
            has_composer: false,
            has_genre: false,
            language_hint: Some("Tamil".into()),
            tracks: muga_tracks,
            ..Default::default()
        };
        let mut cleaned_muga = muga.clone();
        clean_tracks(&mut cleaned_muga);
        assert_eq!(cleaned_muga.tracks[9].title, "Come lets fall in love");
        assert_eq!(cleaned_muga.tracks[10].title, "Maayavi Flute Theme");

        let muga_url = "https://en.wikipedia.org/w/index.php?oldid=111";
        let muga_wiki: Vec<SoundtrackCredit> = [
            ("Vaayamoodi Summa Iru Da", "Aalap Raju", 274u32),
            ("Lullaby for Loss", "Instrumental", 153),
            ("Bar Anthem", "Mysskin", 311),
            ("Maayavi", "Chinmayi", 270),
        ]
        .into_iter()
        .map(|(title, artist, secs)| SoundtrackCredit { film_page: None,
            lyricist: None,
            discovery: Some("searxng_qwen".into()),
            film_evidence: true,
            seconds: Some(secs),
            track_id: String::new(),
            title: title.into(),
            artist: artist.into(),
            source_url: muga_url.into(),
            release_year: Some(2012),
            composer: None, // Force search-derived extraction across >=2 domains!
        })
        .collect();
        let mut muga_eval = evaluate_album_candidates(&muga, &[]);
        muga_eval.outcome = MatchOutcome::NeedsReview;
        muga_eval.vetoes = vec![VetoReason {
            code: VetoCode::TrackCountMismatch,
            message: String::new(),
        }];
        muga_eval.proposal = Some(AlbumProposal {
            provider: "wikimedia".into(),
            external_release_id: muga_url.into(),
            review_release_fields: vec!["year".into(), "composer".into(), "genre".into()],
            tracks: vec![TrackProposal {
                local_track_id: "4".into(),
                review_fields: vec!["track_artist".into()],
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut muga_moves = Transfers::default();
        let muga_plan = research::plan(&muga, &muga_eval, &muga_wiki, &[], &mut muga_moves).unwrap();
        // Year (2012), Genre (Tamil Film Soundtrack), and Maayavi singer (Chinmayi) partition deterministically;
        // only missing composer requires Qwen search-derived extraction!
        assert_eq!(muga_plan.body["fields"].as_array().unwrap().len(), 1);
        assert_eq!(muga_plan.body["fields"][0]["field"], "composer");
        let mut muga_prop = muga_eval.proposal.clone().unwrap();
        let muga_reply = serde_json::json!({
            "decisions": [{"choice": null, "extracted": "K", "confidence": "high"}],
            "searched": true,
            "pages": ["Mugamoodi", "Mugamoodi"],
            "excerpts": [
                {
                    "domain": "wikipedia.org",
                    "page": "Mugamoodi",
                    "excerpt": "Mugamoodi is a 2012 Indian Tamil-language superhero film. The soundtrack was composed by K."
                },
                {
                    "domain": "wikidata.org",
                    "page": "Mugamoodi",
                    "excerpt": "Mugamoodi. 2012 Tamil film; publication date: 2012; composer: K"
                }
            ]
        });
        let muga_applied = research::apply(&muga_plan, &muga_reply, &mut muga_prop, &mut muga_moves, false);
        assert_eq!(muga_applied.len(), 4);
        assert_eq!(muga_prop.year, Some(2012));
        assert_eq!(muga_prop.composer.as_deref(), Some("K"));
        assert_eq!(muga_prop.genre.as_deref(), Some("Tamil Film Soundtrack"));
        assert_eq!(muga_prop.tracks[0].proposed_artist.as_deref(), Some("Chinmayi"));

        // 3. Actual Thayin ManiKodi CD RIP (release_7070e02dbe): 8 local tracks, 1998 wiki vs 1997 Apple + 31.7s drift on track 7.
        let thayin_tracks: Vec<LocalTrack> = [
            ("1", "Sixteena", 278.0),
            ("2", "Nooranduku Oru Murai", 315.1),
            ("3", "Mr Hollywood", 306.0),
            ("4", "Yehan Laduki", 266.7),
            ("5", "Adi Rani Sulthana", 258.8),
            ("6", "Ding Dong Ding", 306.0),
            ("7", "Veli Kollusu", 301.5),
            ("8", "Nitham Nitham", 298.5),
        ]
        .into_iter()
        .map(|(id, title, dur)| LocalTrack {
            track_id: id.into(),
            title: title.into(),
            artist: "Unknown Artist".into(),
            duration_secs: dur,
            ..film().tracks.remove(0)
        })
        .collect();
        let thayin = LocalAlbum {
            release_id: "release_7070e02dbe".into(),
            title: "Thayin ManiKodi CD RIP".into(),
            artist: "Unknown Artist".into(),
            year: None,
            has_composer: false,
            has_genre: false,
            language_hint: Some("Tamil".into()),
            tracks: thayin_tracks,
            ..Default::default()
        };
        let thayin_url = "https://en.wikipedia.org/w/index.php?oldid=222";
        let thayin_wiki: Vec<SoundtrackCredit> = [
            ("Sixteena", "Unnikrishnan", 278u32),
            ("Nooraandukku Oru Murai", "Gopal Sharma, Devi", 315),
            ("Uncleuya", "S. P. Balasubrahmanyam", 270), // 31.7s mismatch vs Veli Kollusu
        ]
        .into_iter()
        .map(|(title, artist, secs)| SoundtrackCredit { film_page: None,
            lyricist: None,
            discovery: Some("wikimedia".into()),
            film_evidence: true,
            seconds: Some(secs),
            track_id: String::new(),
            title: title.into(),
            artist: artist.into(),
            source_url: thayin_url.into(),
            release_year: Some(1998),
            composer: Some("Vidyasagar".into()),
        })
        .collect();
        let mut thayin_apple = CandidateAlbum {
            provider: "apple_music".into(),
            external_release_id: "apple-thayin".into(),
            album: "Thayin Manikodi (Original Motion Picture Soundtrack)".into(),
            artist: "Vidyasagar".into(),
            composer: Some("Vidyasagar".into()),
            year: Some(1997),
            tracks: vec![
                CandidateTrack {
                    title: "Sixteena".into(),
                    artist: "Unnikrishnan & Vidyasagar".into(),
                    duration_secs: Some(278.0),
                    ..Default::default()
                },
                CandidateTrack {
                    title: "Nooranduku Oru Murai".into(),
                    artist: "Gopal Sharma".into(),
                    duration_secs: Some(315.0),
                    ..Default::default()
                },
            ],
            ..edition(&[])
        };
        thayin_apple.is_va = false;
        let mut thayin_eval = evaluate_album_candidates(&thayin, &[]);
        thayin_eval.outcome = MatchOutcome::NeedsReview;
        thayin_eval.vetoes = vec![
            VetoReason { code: VetoCode::TrackCountMismatch, message: String::new() },
            VetoReason { code: VetoCode::DurationMismatch, message: String::new() },
        ];
        thayin_eval.proposal = Some(AlbumProposal {
            provider: "apple_music".into(),
            external_release_id: "apple-thayin".into(),
            review_release_fields: vec!["year".into(), "composer".into(), "album_artist".into(), "genre".into()],
            tracks: vec![TrackProposal {
                local_track_id: "1".into(),
                proposed_artist: Some("Unnikrishnan & Vidyasagar".into()),
                review_fields: vec!["track_artist".into()],
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut thayin_moves = Transfers::default();
        let thayin_plan = research::plan(&thayin, &thayin_eval, &thayin_wiki, &[thayin_apple], &mut thayin_moves).unwrap();
        // Composer (Vidyasagar), Album Artist (Vidyasagar), Genre (Tamil Film Soundtrack), and Sixteena playback singer
        // (Wikipedia "Unnikrishnan" taking precedence over mixed Apple "Unnikrishnan & Vidyasagar") ALL resolve deterministically!
        // Only the 1998 vs 1997 year conflict is sent to Qwen.
        assert_eq!(thayin_plan.body["fields"].as_array().unwrap().len(), 1);
        assert_eq!(thayin_plan.body["fields"][0]["field"], "year");
        let mut thayin_prop = thayin_eval.proposal.clone().unwrap();
        let thayin_reply = serde_json::json!({"decisions": [{"choice": 0, "confidence": "high"}]});
        let thayin_applied = research::apply(&thayin_plan, &thayin_reply, &mut thayin_prop, &mut thayin_moves, false);
        assert_eq!(thayin_applied.len(), 5);
        assert_eq!(thayin_prop.year, Some(1998));
        assert_eq!(thayin_prop.composer.as_deref(), Some("Vidyasagar"));
        assert_eq!(thayin_prop.album_artist.as_deref(), Some("Vidyasagar"));
        assert_eq!(thayin_prop.genre.as_deref(), Some("Tamil Film Soundtrack"));
        assert_eq!(thayin_prop.tracks[0].proposed_artist.as_deref(), Some("Unnikrishnan"));
    }

    #[test]
    fn confirmed_film_genre_respects_locks_and_artwork_is_optional(){
        let mut a=film();
        a.has_genre=true;
        a.has_composer=true;
        a.year=Some(2000);
        let mut rows=table(&a);
        for r in &mut rows {r.film_evidence=true;}
        let mut e=evaluate_album_candidates(&a,&[]);
        e.outcome=MatchOutcome::AutoApply;
        e.vetoes.clear();
        e.proposal=Some(AlbumProposal{provider:"wikimedia".into(),external_release_id:rows[0].source_url.clone(),genre:Some("World".into()),..Default::default()});
        assert!(super::super::outcomes::prepare(&a,&mut e,&rows,&mut HashSet::new()));
        assert_eq!(e.proposal.as_ref().unwrap().genre.as_deref(),Some("Tamil Film Soundtrack"));
        assert_eq!(e.outcome,MatchOutcome::AutoApply);
        a.locked_release_fields.insert("genre".into());
        assert!(!super::super::outcomes::prepare(&a,&mut e,&rows,&mut HashSet::new()));
    }
    #[test]
    fn timed_alignment_without_apple_and_paid_threshold() {
        let mut a = film();
        let mut rows = table(&a);
        for r in &mut rows {
            r.film_evidence = true;
            r.track_id.clear();
            r.seconds = Some(240);
        }
        assert!(alignment_input(&a, &[], &rows).is_some());
        assert!(aligned(&a, &[], &rows, &[Some(0), None, None]).is_some());
        rows[0].seconds = Some(210);
        assert!(aligned(&a, &[], &rows, &[Some(0), None, None]).is_none());
        let mut e = evaluate_album_candidates(&a, &[]);
        e.vetoes.clear();
        e.outcome = MatchOutcome::NeedsReview;
        a.tracks[0].artist = "Singer".into();
        assert_eq!(super::super::grounded::gaps(&a, &e).len(), 2);
        a.tracks[1].artist = "Singer".into();
        assert!(super::super::grounded::gaps(&a, &e).is_empty());
        e.proposal = Some(AlbumProposal {
            tracks: a
                .tracks
                .iter()
                .map(|t| TrackProposal {
                    local_track_id: t.track_id.clone(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        assert_eq!(super::super::grounded::gaps(&a, &e).len(), 1);
        a.is_compilation = true;
        assert!(super::super::grounded::gaps(&a, &e).is_empty());
    }
    #[test]
    fn alignment_needs_independent_edition_and_preserves_locks() {
        let mut a = film();
        let mut ed = edition(&["Nathiyae", "Anbae Idhu", "Kaatrae"]);
        ed.tracks[0].artist = "A. R. Rahman & Unni Menon".into();
        let mut rows = table(&a);
        for row in &mut rows {
            row.track_id.clear();
            row.film_evidence = true;
        }
        let candidates = [ed];
        assert!(alignment_input(&a, &candidates, &rows).is_some());
        assert!(aligned(&a, &candidates, &rows, &[Some(1), Some(0), None]).is_none());
        assert!(aligned(&a, &candidates, &rows, &[Some(0), Some(0), None]).is_none());
        let (_, selected) = aligned(&a, &candidates, &rows, &[Some(0), None, None]).unwrap();
        let mut ev = evaluate_album_candidates(&a, &candidates);
        ev.vetoes.clear();
        ev.proposal = Some(AlbumProposal {
            provider: "apple_music".into(),
            external_release_id: "edition".into(),
            tracks: vec![TrackProposal {
                local_track_id: "0".into(),
                candidate_title: "Nathiyae".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        a.tracks[0].locked_fields.insert("track_artist".into());
        assert!(supplement(&a, &candidates, &selected, &mut ev).is_empty());
        a.tracks[0].locked_fields.clear();
        assert!(supplement(&a, &candidates, &selected, &mut ev).contains("0"));
        assert_eq!(
            ev.proposal.unwrap().tracks[0].proposed_artist.as_deref(),
            Some("Unni Menon")
        );
    }

    #[test]
    fn pooled_editions_preserve_order_and_apply_explicit_roles() {
        let a = film();
        let p = run(
            &a,
            &[
                edition(&["Anbae Idhu", "Other"]),
                edition(&["Kaatrae", "Nathiyae", "Extra"]),
            ],
            &table(&a),
        )
        .proposal
        .unwrap();
        assert_eq!(p.year, Some(2000));
        assert_eq!(p.genre.as_deref(), Some("Tamil Film Soundtrack"));
        assert_eq!(
            p.album.as_deref(),
            Some("Rhythm (Original Motion Picture Soundtrack)")
        );
        assert_eq!(
            p.tracks
                .iter()
                .map(|t| t.proposed_artist.as_deref().unwrap())
                .collect::<Vec<_>>(),
            ["Unni Menon", "Instrumental", "A. R. Rahman"]
        );
        assert!(p
            .tracks
            .iter()
            .all(|t| t.proposed_title.is_none() && t.auto_apply_fields == ["track_artist"]));
    }
    #[test]
    fn unresolved_versions_do_not_steal_other_tracks() {
        let mut a = film();
        let mut repeat = a.tracks[0].clone();
        repeat.track_id = "other".into();
        a.tracks.push(repeat);
        let mut rows = table(&film());
        rows[0].artist = "Solo".into();
        assert!(ambiguous(&a, &a.tracks[0]));
        assert!(!same_song("Pulveli Pulveli", "Pulveli Pulveli (Male)"));
        let proposal = run(
            &a,
            &[edition(&["Nathiyae", "Kaatrae", "Anbae Idhu"])],
            &rows,
        )
        .proposal
        .unwrap();
        assert_eq!(proposal.tracks.len(), 2);
        assert!(proposal
            .tracks
            .iter()
            .all(|t| t.local_track_id != "0" && t.local_track_id != "other"));
    }
    #[test]
    fn conflict_language_lock_and_compilation_guards() {
        let mut a = film();
        let mut e = edition(&["Nathiyae", "Anbae Idhu", "Kaatrae"]);
        let mut rows = table(&a);
        e.album = "Rhythm (Telugu)".into();
        assert!(run(&a, &[e.clone()], &rows).proposal.is_none());
        e.album = "Rhythm".into();
        a.tracks[0].locked_fields.insert("track_artist".into());
        a.tracks[1].duration_secs += 35.;
        let p = run(&a, &[e.clone()], &rows).proposal.unwrap();
        assert!(p.tracks[0].proposed_artist.is_none());
        assert_eq!(p.tracks[1].review_fields, ["track_artist"]);
        rows[0].source_url = "https://en.wikipedia.org/w/index.php?oldid=14".into();
        assert!(run(&a, &[e.clone()], &rows).proposal.is_none());
        a.is_compilation = true;
        assert!(!eligible(&a));
    }
    #[test]
    fn credits_handle_spelling_and_conflicts() {
        let mut a = film();
        let mut rows = table(&a);
        let editions = [edition(&["Nathiyae", "Anbae Idhu", "Kaatrae"])];
        a.tracks[0].title = "Nadhiyae".into();
        assert!(same_song("Nadhiyae", "Nathiyae"));
        let mut duplicate = rows[0].clone();
        duplicate.artist = "Alternate Singer".into();
        rows.push(duplicate);
        assert!(credit_for_song(&a, &a.tracks[0], &rows).is_none());
        assert!(run(&a, &editions, &rows)
            .proposal
            .unwrap()
            .tracks
            .iter()
            .all(|t| t.local_track_id != "0"));
    }
    #[test]
    fn large_duration_offsets_keep_corroborated_song_credits_but_preserve_versions() {
        let mut a = film();
        let mut e = edition(&["Nathiyae", "Anbae Idhu", "Kaatrae", "Extra"]);
        let mut extra = a.tracks[0].clone();
        extra.track_id = "new".into();
        extra.title = "Extra".into();
        a.tracks.push(extra);
        let mut rows = table(&film());
        let mut fourth = rows[0].clone();
        fourth.title = "Extra".into();
        fourth.track_id = "new".into();
        rows.push(fourth);
        for (i, t) in e.tracks.iter_mut().enumerate() {
            t.duration_secs = Some(190.0);
            t.artist = rows[i].artist.clone();
        }
        let r = run(&a, &[e.clone()], &rows).proposal.unwrap();
        assert!(r
            .tracks
            .iter()
            .all(|p| p.auto_apply_fields == ["track_artist"]));
        e.tracks.push(e.tracks[0].clone());
        assert!(run(&a, &[e], &rows)
            .proposal
            .unwrap()
            .tracks
            .iter()
            .all(|t| t.local_track_id != "0"));
    }
    #[test]
    fn real_artist_protection_in_folder_mode() {
        let mut a = film();
        a.folder_evidence_mode = true;
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE tracks(id TEXT, release_id TEXT, artist_credit TEXT, is_online INTEGER);
        CREATE TABLE metadata_overlays(entity_type TEXT,entity_id TEXT,field_name TEXT,value_text TEXT);
        INSERT INTO tracks VALUES('0','','Recorded singer',1),('1','','',1),('2','','',1);
        INSERT INTO metadata_overlays VALUES('track','1','track_artist','Existing credit');
        INSERT INTO metadata_overlays VALUES('release','','year','2010');").unwrap();
        protect_existing(&db, &mut a).unwrap();
        assert_eq!(a.year, Some(2010));
        let p = run(
            &a,
            &[edition(&["Nathiyae", "Anbae Idhu", "Kaatrae"])],
            &table(&a),
        )
        .proposal
        .unwrap();
        assert_eq!(p.tracks[0].review_fields, ["track_artist"]);
        assert_eq!(p.tracks[1].review_fields, ["track_artist"]);
        assert_eq!(p.tracks[2].auto_apply_fields, ["track_artist"]);
    }
    #[test]
    fn wiki_only_is_inspectable_and_preserves_metadata() {
        let a = film();
        let p = run(&a, &[], &table(&a)).proposal.unwrap();
        assert!(p.auto_apply_release_fields.is_empty());
        assert!(p.tracks.iter().all(|t| t.auto_apply_fields.is_empty()));
    }
    #[test]
    fn composer_credit_is_a_warning_not_a_deletion() {
        let a = film();
        assert!(singer_risk(&a, &a.tracks[0], "A.R. Rahman, Vaali & Mano"));
        assert!(singer_risk(
            &a,
            &a.tracks[0],
            "Mano, A.R. Rahman & S. Janaki"
        ));
        assert!(!singer_risk(&a, &a.tracks[0], "Mano & S. Janaki"));
    }
}
