//! Qwen may select or extract options only when role-specific and release-specific evidence corroborates them.
use super::{matcher::*, outcomes, soundtrack, wikimedia::SoundtrackCredit};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};

pub(super) type Key = (String, String);

const ALLOWED_EXCERPT_DOMAINS: &[&str] = &[
    "wikipedia.org",
    "wikidata.org",
    "musicbrainz.org",
    "apple.com",
    "spotify.com",
    "jiosaavn.com",
    "gaana.com",
    "raaga.com",
    "imdb.com",
    "themoviedb.org",
    "thehindu.com",
];

#[derive(Clone)]
struct CandidateOpt {
    source: &'static str,
    domain: &'static str,
    value: String,
    pre_corroborated: bool,
    allow_excerpt_corrob: bool,
}

struct Task {
    key: Key,
    song: Option<String>,
    opts: Vec<CandidateOpt>,
    allow_extract: bool,
    local_year: Option<i32>,
}

pub(super) struct Plan {
    pub body: Value,
    album_title: String,
    local_songs: Vec<String>,
    deterministic: Vec<(Key, String, &'static str)>,
    tasks: Vec<Task>,
}

impl Plan {
    pub fn has_model_tasks(&self) -> bool {
        !self.tasks.is_empty()
    }

    pub fn deferred(&self, moves: &mut outcomes::Transfers) {
        for task in &self.tasks {
            moves.research.insert(task.key.clone(), "deferred".into());
        }
    }

    /// Apply per-field deterministic consensus immediately, even when sibling fields still require Qwen.
    pub fn apply_deterministic(
        &self,
        p: &mut AlbumProposal,
        moves: &mut outcomes::Transfers,
    ) -> HashSet<Key> {
        let mut applied = HashSet::new();
        for (key, value, step_provider) in &self.deterministic {
            let (id, f) = key;
            if write_proposal_field(p, id, f, Some(value.clone())) {
                moves.visit(id, f, step_provider);
                moves.consensus.insert(key.clone(), *step_provider);
                moves.research.insert(key.clone(), "deterministic".into());
                applied.insert(key.clone());
            }
        }
        applied
    }
}

pub(super) fn permitted(e: &MatchEvaluation) -> bool {
    e.vetoes.iter().all(|v| {
        matches!(
            v.code,
            VetoCode::TrackCountMismatch | VetoCode::DurationMismatch
        )
    })
}

fn valid_year(v: &str) -> Option<i32> {
    v.parse::<i32>().ok().filter(|y| (1900..=2100).contains(y))
}

fn consensus(values: impl Iterator<Item = String>) -> Option<String> {
    let set: BTreeSet<_> = values
        .filter(|v| !v.trim().is_empty() && (!is_placeholder_value(v) || valid_year(v).is_some()))
        .collect();
    (set.len() == 1).then(|| set.into_iter().next().unwrap())
}

#[cfg(test)]
pub(super) fn plan(
    a: &LocalAlbum,
    e: &MatchEvaluation,
    rows: &[SoundtrackCredit],
    albums: &[CandidateAlbum],
    moves: &mut outcomes::Transfers,
) -> Option<Plan> {
    plan_with_context(a, None, e, rows, albums, moves)
}

pub(super) fn plan_with_context(
    a: &LocalAlbum,
    aligned_rows: Option<&[SoundtrackCredit]>,
    e: &MatchEvaluation,
    rows: &[SoundtrackCredit],
    albums: &[CandidateAlbum],
    moves: &mut outcomes::Transfers,
) -> Option<Plan> {
    let p = e.proposal.as_ref()?;
    if !soundtrack::eligible(a) || !permitted(e) || e.outcome == MatchOutcome::AutoApply {
        return None;
    }
    let mut cleaned = a.clone();
    super::discovery::clean_tracks(&mut cleaned);

    let title = super::discovery::base(&a.title);
    let apple = albums.iter().find(|c| {
        c.provider == "apple_music"
            && !c.is_va
            && !has_conflicting_language_marker(&c.album, "Tamil")
            && flexible_text_dist(&super::discovery::base(&c.album), &title) <= 0.15
    });
    let apple_anchors: HashSet<_> = cleaned
        .tracks
        .iter()
        .filter(|t| {
            !is_placeholder_value(&t.title)
                && apple.is_some_and(|c| {
                    c.tracks.iter().any(|ut| {
                        let cleaned_ut = strip_self_referential_from_suffix(&ut.title, &c.album);
                        flexible_text_dist(&t.title, &cleaned_ut) <= 0.15
                            || soundtrack::alias(&t.title, &cleaned_ut)
                    })
                })
        })
        .map(|t| normalize_alnum_string(&t.title))
        .collect();
    let apple_film = apple.is_some() && apple_anchors.len() >= 2;

    let wiki: Vec<_> = rows
        .iter()
        .filter(|r| r.film_evidence && r.source_url.starts_with("https://en.wikipedia.org/"))
        .collect();
    // Reuse cleaned track titles, soundtrack prefix/subtitle aliases, and verified Qwen alignments.
    let anchors: HashSet<_> = cleaned
        .tracks
        .iter()
        .filter(|t| {
            !is_placeholder_value(&t.title)
                && (wiki.iter().any(|r| {
                    flexible_text_dist(&t.title, &r.title) <= 0.15
                        || soundtrack::alias(&t.title, &r.title)
                }) || aligned_rows.is_some_and(|ar| {
                    ar.iter().any(|r| {
                        r.track_id == t.track_id
                            && wiki.first().is_some_and(|w| r.source_url == w.source_url)
                    })
                }))
        })
        .map(|t| normalize_alnum_string(&t.title))
        .collect();
    let film = anchors.len() >= 2
        && wiki.iter().all(|r| r.source_url == wiki[0].source_url)
        && ((p.provider == "wikimedia" && p.external_release_id == wiki[0].source_url)
            || apple.is_some_and(|c| {
                p.provider == "apple_music" && p.external_release_id == c.external_release_id
            }));
    let composer = consensus(wiki.iter().filter_map(|r| r.composer.clone()))
        .and_then(|v| super::discovery::song_composer(&v));
    let year = consensus(
        wiki.iter()
            .filter_map(|r| r.release_year.map(|y| y.to_string())),
    );
    let mut deterministic = vec![];
    let mut tasks = vec![];
    let mut fields = vec![];
    let mut requested = outcomes::proposed(p);
    for id in super::grounded::gaps(a, e) {
        requested
            .entry((id, "track_artist".into()))
            .or_insert(false);
    }
    for (key, automatic) in requested {
        if automatic {
            continue;
        }
        let (id, f) = &key;
        moves.research.insert(key.clone(), "skipped".into());
        if id.is_empty() && a.locked_release_fields.contains(f) {
            continue;
        }
        let track = a.tracks.iter().find(|t| t.track_id == *id);
        let cleaned_track = cleaned.tracks.iter().find(|t| t.track_id == *id);
        let mut opts: Vec<CandidateOpt> = vec![];
        let mut allow_extract = false;
        let mut det_provider: &'static str = "wikimedia";

        let mut push_opt = |source: &'static str,
                            domain: &'static str,
                            value: Option<String>,
                            pre_corroborated: bool,
                            allow_excerpt_corrob: bool| {
            let Some(v) = value.filter(|v| {
                let trimmed = v.trim();
                !trimmed.is_empty()
                    && v.len() <= 256
                    && if f == "year" {
                        valid_year(trimmed).is_some()
                    } else if matches!(f.as_str(), "composer" | "album_artist") {
                        super::discovery::song_composer(trimmed).is_some()
                            && (trimmed.len() <= 2 || !is_placeholder_value(trimmed))
                    } else {
                        !is_placeholder_value(trimmed)
                    }
            }) else {
                return;
            };
            if let Some(existing) = opts.iter_mut().find(|o| {
                o.value == v
                    || (matches!(f.as_str(), "composer" | "album_artist")
                        && soundtrack::equivalent_credit(&o.value, &v))
            }) {
                existing.pre_corroborated |= pre_corroborated;
                existing.allow_excerpt_corrob |= allow_excerpt_corrob;
            } else if opts.len() < 4 {
                opts.push(CandidateOpt {
                    source,
                    domain,
                    value: v,
                    pre_corroborated,
                    allow_excerpt_corrob,
                });
            }
        };

        if id.is_empty() {
            match f.as_str() {
                "year" => {
                    allow_extract = film || apple_film || cleaned.tracks.len() >= 3;
                    let wiki_ok = year
                        .as_deref()
                        .and_then(valid_year)
                        .is_some_and(|y| a.year.is_none_or(|old| old.abs_diff(y) <= 1));
                    push_opt(
                        "Wikipedia film",
                        "wikipedia.org",
                        year.clone(),
                        film && wiki_ok,
                        (film || apple_film) && wiki_ok,
                    );
                    let apple_year = apple.and_then(|c| c.year.map(|y| y.to_string()));
                    let apple_ok = apple_year
                        .as_deref()
                        .and_then(valid_year)
                        .is_some_and(|y| a.year.is_none_or(|old| old.abs_diff(y) <= 1));
                    let agrees_with_wiki = film && apple_ok && year.is_some() && year == apple_year;
                    push_opt(
                        "Apple release",
                        "apple.com",
                        apple_year,
                        agrees_with_wiki,
                        (film || apple_film) && apple_ok,
                    );
                }
                "composer" | "album_artist" => {
                    let field_missing = if f == "composer" {
                        !a.has_composer
                    } else {
                        is_missing_track_artist(&a.artist)
                    };
                    if !field_missing {
                        continue;
                    }
                    allow_extract = film || apple_film || cleaned.tracks.len() >= 3;
                    let wiki_corrob = film
                        && composer.as_ref().is_some_and(|v| {
                            soundtrack::equivalent_credit(v, &a.artist)
                                || apple.is_some_and(|c| {
                                    soundtrack::equivalent_credit(v, &c.artist)
                                        || c.composer
                                            .as_ref()
                                            .is_some_and(|x| soundtrack::equivalent_credit(v, x))
                                })
                        });
                    push_opt(
                        "Wikipedia composer",
                        "wikipedia.org",
                        composer.clone(),
                        wiki_corrob,
                        film,
                    );
                    let apple_comp = apple
                        .and_then(|c| {
                            c.composer.clone().or_else(|| {
                                (!c.artist.contains([',', '&', ';'])).then(|| c.artist.clone())
                            })
                        })
                        .and_then(|v| super::discovery::song_composer(&v));
                    let apple_agrees_wiki = film
                        && composer
                            .as_ref()
                            .zip(apple_comp.as_ref())
                            .is_some_and(|(w, ac)| soundtrack::equivalent_credit(w, ac));
                    push_opt(
                        "Apple",
                        "apple.com",
                        apple_comp,
                        apple_agrees_wiki,
                        film || apple_film,
                    );
                    if f == "composer" && !is_missing_track_artist(&a.artist) {
                        if let Some(local_comp) = super::discovery::song_composer(&a.artist) {
                            push_opt(
                                "Local artist",
                                "local",
                                Some(local_comp),
                                false,
                                film || apple_film,
                            );
                        }
                    }
                }
                "genre" => {
                    det_provider = "tamil_genre";
                    let tamil_eligible = !a.has_genre
                        && a.language_hint
                            .as_deref()
                            .is_some_and(|v| v.eq_ignore_ascii_case("tamil") || v == "ta");
                    if tamil_eligible && (film || apple_film) {
                        push_opt(
                            "Tamil film rule",
                            "rule",
                            Some("Tamil Film Soundtrack".into()),
                            film,
                            apple_film,
                        );
                    }
                }
                "album" => {
                    let cand_album = p
                        .album
                        .clone()
                        .or_else(|| apple.map(|c| c.album.clone()))
                        .filter(|v| {
                            flexible_text_dist(&super::discovery::base(v), &title) <= 0.12
                                && has_soundtrack_title_cue(v)
                        });
                    if film || apple_film {
                        push_opt(
                            "Matched album",
                            if p.provider == "apple_music" {
                                "apple.com"
                            } else {
                                "wikipedia.org"
                            },
                            cand_album,
                            film,
                            apple_film,
                        );
                    }
                }
                _ => continue,
            }
        } else if let (Some(t), Some(ct)) = (track, cleaned_track) {
            if t.locked_fields.contains(f)
                || soundtrack::ambiguous(&cleaned, ct)
                || is_placeholder_value(&ct.title)
            {
                continue;
            }
            let tr = p.tracks.iter().find(|tr| tr.local_track_id == *id);
            if tr.is_none()
                || tr.is_some_and(|tr| {
                    tr.review_reason.as_deref().is_some_and(|r| {
                        !matches!(
                            r,
                            "unverified_performer_roles"
                                | "soundtrack_composer_as_track_artist_suspect"
                        )
                    })
                })
            {
                continue;
            }
            let matching: Vec<_> = wiki
                .iter()
                .filter(|r| {
                    flexible_text_dist(&ct.title, &r.title) <= 0.12
                        || aligned_rows.is_some_and(|ar| {
                            ar.iter().any(|ar_row| {
                                ar_row.track_id == ct.track_id
                                    && ar_row.title == r.title
                                    && ar_row.source_url == r.source_url
                            })
                        })
                })
                .collect();
            if let Some(row) = matching.first() {
                let duration_ok = soundtrack::version(&ct.title) == soundtrack::version(&row.title)
                    && matching.iter().all(|r| {
                        r.artist == row.artist && r.title == row.title && r.seconds == row.seconds
                    })
                    && row
                        .seconds
                        .is_some_and(|d| d > 0 && (t.duration_secs - d as f64).abs() <= 5.0);
                if !duration_ok {
                    // Recording duration drift (>5s) is unwinnable via text research; prune from Qwen tasks.
                    continue;
                }
                match f.as_str() {
                    "track_artist" => {
                        let wiki_safe =
                            film && soundtrack::safe_row(row) && is_missing_track_artist(&t.artist);
                        push_opt(
                            "Wikipedia playback",
                            "wikipedia.org",
                            Some(row.artist.clone()),
                            wiki_safe,
                            !wiki_safe && is_missing_track_artist(&t.artist),
                        );
                        // Preserve Wikipedia playback singer precedence: never offer mixed Apple
                        // performer credits when a verified Wikipedia soundtrack row is already safe.
                        if !wiki_safe {
                            let cand_artist = tr.and_then(|tr| tr.proposed_artist.clone());
                            let cand_safe = is_missing_track_artist(&t.artist)
                                && cand_artist.as_deref().is_some_and(|val| {
                                    !soundtrack::singer_risk(a, t, val)
                                        && super::discovery::singer(val).is_some()
                                });
                            if cand_safe {
                                push_opt("Candidate", "apple.com", cand_artist, false, true);
                            }
                        }
                    }
                    "track_title" => {
                        push_opt(
                            "Wikipedia song",
                            "wikipedia.org",
                            Some(row.title.clone()),
                            film,
                            !film,
                        );
                        if !film {
                            push_opt(
                                "Candidate",
                                "apple.com",
                                tr.and_then(|tr| tr.proposed_title.clone()),
                                false,
                                true,
                            );
                        }
                    }
                    _ => continue,
                }
            } else if apple_film {
                let Some(c) = apple else { continue };
                let apple_matches: Vec<_> = c
                    .tracks
                    .iter()
                    .filter(|ut| {
                        let cleaned_ut = strip_self_referential_from_suffix(&ut.title, &c.album);
                        flexible_text_dist(&ct.title, &cleaned_ut) <= 0.12
                            && soundtrack::version(&ct.title) == soundtrack::version(&cleaned_ut)
                    })
                    .collect();
                if apple_matches.len() != 1 {
                    continue;
                }
                let ut = apple_matches[0];
                let duration_ok = ut
                    .duration_secs
                    .is_some_and(|d| d > 0.0 && (t.duration_secs - d).abs() <= 5.0);
                if !duration_ok {
                    continue;
                }
                match f.as_str() {
                    "track_artist" => {
                        let cand = tr
                            .and_then(|tr| tr.proposed_artist.clone())
                            .or_else(|| Some(ut.artist.clone()));
                        let ok = is_missing_track_artist(&t.artist)
                            && cand.as_deref().is_some_and(|val| {
                                !soundtrack::singer_risk(a, t, val)
                                    && super::discovery::singer(val).is_some()
                            });
                        if ok {
                            push_opt("Apple", "apple.com", cand, false, true);
                        }
                    }
                    "track_title" => {
                        let cleaned_ut = strip_self_referential_from_suffix(&ut.title, &c.album);
                        push_opt("Apple", "apple.com", Some(cleaned_ut), false, true);
                    }
                    _ => continue,
                }
            } else {
                continue;
            }
        } else {
            continue;
        }

        // 1. Per-field deterministic consensus partition (independent of sibling conflicting fields).
        if opts.len() == 1 && opts[0].pre_corroborated {
            deterministic.push((key, opts[0].value.clone(), det_provider));
            continue;
        }

        // 2. Prune unwinnable fields from mixed plans so Qwen only investigates actionable tasks.
        let winnable = allow_extract
            || opts
                .iter()
                .any(|o| o.pre_corroborated || o.allow_excerpt_corrob);
        if !winnable || (opts.is_empty() && !allow_extract) || tasks.len() >= 32 {
            continue;
        }

        let json_options: Vec<Value> = opts
            .iter()
            .map(|o| json!({"source": o.source, "value": o.value}))
            .collect();
        let song_title = cleaned_track.map(|t| t.title.clone());
        let mut field_json = json!({
            "field": f,
            "song": song_title,
            "options": json_options
        });
        if allow_extract {
            field_json["allowExtract"] = json!(true);
        }
        fields.push(field_json);
        tasks.push(Task {
            key,
            song: song_title,
            opts,
            allow_extract,
            local_year: a.year,
        });
    }

    if deterministic.is_empty() && tasks.is_empty() {
        return None;
    }

    let local_songs: Vec<String> = cleaned
        .tracks
        .iter()
        .take(24)
        .filter(|t| !is_placeholder_value(&t.title))
        .map(|t| normalize_alnum_string(&t.title))
        .filter(|s| s.len() >= 5)
        .collect();
    let body = json!({
        "mode": "field_research",
        "album": title,
        "rows": [{"index": 0, "title": title, "artist": ""}],
        "local": {
            "artist": a.artist,
            "year": a.year,
            "songs": cleaned.tracks.iter().take(24).map(|t| &t.title).collect::<Vec<_>>()
        },
        "apple": apple.map(|c| json!({
            "album": c.album,
            "artist": c.artist,
            "year": c.year,
            "songs": c.tracks.iter().take(24).map(|t| &t.title).collect::<Vec<_>>()
        })),
        "wiki": {
            "filmYear": year,
            "composer": composer,
            "source": wiki.first().map(|r| &r.source_url)
        },
        "fields": fields
    });
    (body.to_string().len() < 60000).then_some(Plan {
        body,
        album_title: title,
        local_songs,
        deterministic,
        tasks,
    })
}

pub(crate) fn verify_year_in_excerpt(value: &str, lower_combined: &str) -> bool {
    let target = value.trim();
    if valid_year(target).is_none() {
        return false;
    }
    let mut target_positive = false;
    let mut target_negative = false;
    let mut other_positive = false;

    const NEGATIVE_WORDS: &[&str] = &[
        "soundtrack",
        "album",
        "audio",
        "single",
        "song",
        "production",
        "filming",
        "filmed",
        "shot",
        "shooting",
        "announced",
        "conceived",
        "began",
        "started",
        "commenced",
        "launched",
        "delayed",
        "postponed",
        "born",
    ];
    const POSITIVE_BEFORE: &[&str] = &[
        "released",
        "release",
        "opened",
        "premiered",
        "premiere",
        "theatrical",
        "cinemas",
        "theaters",
        "theatres",
        "publication",
    ];
    const POSITIVE_AFTER: &[&str] = &[
        "indian",
        "tamil",
        "film",
        "feature",
        "superhero",
        "action",
        "romantic",
        "drama",
        "comedy",
        "thriller",
        "movie",
    ];

    // Inspect parenthesized header qualifiers like "(2012 film)" or "(1998 Tamil film)".
    let mut rest = lower_combined;
    while let Some(open) = rest.find('(') {
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find(')') {
            let inside = &after_open[..close];
            let inside_words: Vec<&str> = inside
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .collect();
            if let Some(&first) = inside_words.first() {
                if first.len() == 4
                    && valid_year(first).is_some()
                    && inside_words
                        .iter()
                        .skip(1)
                        .any(|w| matches!(*w, "film" | "tamil" | "indian" | "movie"))
                {
                    if first == target {
                        target_positive = true;
                    } else {
                        other_positive = true;
                    }
                }
            }
            rest = &after_open[close + 1..];
        } else {
            break;
        }
    }

    // Split into sub-clauses so "began production in 2011" and "opened in cinemas in 2012" are evaluated cleanly.
    for sentence in lower_combined.split(['.', ';', '\n']) {
        for sub in sentence
            .split(", ")
            .flat_map(|s| s.split(" and "))
            .flat_map(|s| s.split(" but "))
            .flat_map(|s| s.split(" while "))
        {
            let sub_words: Vec<&str> = sub
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .collect();
            for (idx, &w) in sub_words.iter().enumerate() {
                if w.len() != 4 || valid_year(w).is_none() {
                    continue;
                }
                let before_start = idx.saturating_sub(6);
                let before = &sub_words[before_start..idx];
                let after_end = (idx + 4).min(sub_words.len());
                let after = &sub_words[idx + 1..after_end];

                let has_neg = before.iter().any(|bw| NEGATIVE_WORDS.contains(bw));
                let has_pos_before = before.iter().any(|bw| POSITIVE_BEFORE.contains(bw));
                let has_pos_after = !has_neg
                    && after.first().is_some_and(|aw| POSITIVE_AFTER.contains(aw))
                    && (before.is_empty()
                        || before.iter().any(|bw| {
                            matches!(*bw, "is" | "was" | "a" | "an" | "the" | "upcoming")
                        }));
                let is_pos = (has_pos_before && !has_neg) || has_pos_after;

                if w == target {
                    if has_neg && !has_pos_before {
                        target_negative = true;
                    }
                    if is_pos {
                        target_positive = true;
                    }
                } else if is_pos {
                    other_positive = true;
                }
            }
        }
    }

    target_positive && !target_negative && !other_positive
}

fn span_matches_composer(candidate: &str, raw_span: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.len() <= 2 {
        // Short monikers (e.g., "K"): must match exact case-sensitive token and NOT be an initial ("K. Raman").
        let bytes = raw_span.as_bytes();
        let needle = trimmed.as_bytes();
        let mut pos = 0;
        while pos + needle.len() <= bytes.len() {
            if &bytes[pos..pos + needle.len()] == needle {
                let before_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
                let after_idx = pos + needle.len();
                let after_ok =
                    after_idx == bytes.len() || !bytes[after_idx].is_ascii_alphanumeric();
                if before_ok && after_ok {
                    let tail = &raw_span[after_idx..];
                    let followed_by_surname_after_dot = tail
                        .strip_prefix('.')
                        .map(str::trim_start)
                        .and_then(|s| s.chars().next())
                        .is_some_and(char::is_uppercase);
                    let next_word = tail
                        .trim_start()
                        .split(|c: char| !c.is_alphanumeric())
                        .next()
                        .unwrap_or("");
                    let followed_by_capital_name =
                        next_word.chars().next().is_some_and(char::is_uppercase)
                            && !matches!(
                                next_word.to_ascii_lowercase().as_str(),
                                "and" | "with" | "while" | "who" | "for" | "in" | "on"
                            );
                    if !followed_by_surname_after_dot && !followed_by_capital_name {
                        return true;
                    }
                }
            }
            pos += 1;
        }
        return false;
    }

    let span_alnum = normalize_alnum_string(raw_span);
    let cand_tokens: Vec<String> = trimmed
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_lowercase())
        .filter(|w| w.len() >= 3)
        .collect();
    if cand_tokens.is_empty() {
        return false;
    }
    let long_tokens: Vec<&String> = cand_tokens.iter().filter(|w| w.len() >= 4).collect();
    if long_tokens.is_empty() {
        let span_words: Vec<String> = raw_span
            .split(|c: char| !c.is_alphanumeric())
            .map(|w| w.to_lowercase())
            .collect();
        cand_tokens.iter().all(|t| span_words.contains(t))
    } else {
        long_tokens.iter().all(|t| span_alnum.contains(t.as_str()))
    }
}

fn truncate_role_span<'a>(raw_span: &'a str, stop_markers: &[&str]) -> &'a str {
    let lower = raw_span.to_lowercase();
    let mut cut = raw_span.len().min(96);
    while !raw_span.is_char_boundary(cut) {
        cut -= 1;
    }
    for marker in stop_markers {
        if let Some(idx) = lower.find(marker) {
            if idx < cut && raw_span.is_char_boundary(idx) {
                cut = idx;
            }
        }
    }
    raw_span[..cut].trim()
}

pub(crate) fn verify_composer_in_excerpt(
    value: &str,
    raw_combined: &str,
    _lower_combined: &str,
) -> bool {
    const MUSIC_PREFIXES: &[&str] = &[
        "music was composed by ",
        "music is composed by ",
        "soundtrack was composed by ",
        "songs were composed by ",
        "music composed by ",
        "soundtrack composed by ",
        "score composed by ",
        "songs composed by ",
        "music directed by ",
        "music director: ",
        "music director ",
        "musical score by ",
        "composed by ",
        "music by ",
        "soundtrack by ",
        "composer: ",
    ];
    const MUSIC_SUFFIXES: &[&str] = &[
        " composed the music",
        " composed the soundtrack",
        " composed the score",
        " scored the music",
    ];
    const STOP_MARKERS: &[&str] = &[
        ", lyrics",
        " and lyrics",
        " while lyrics",
        ", written",
        ", directed",
        ", produced",
        ", starring",
        ", sung",
        ", featuring",
        " featuring ",
    ];

    let mut matched = false;
    let mut contradicted = false;

    for raw_clause in raw_combined.split(['.', ';', '\n']) {
        let lower_clause = raw_clause.to_lowercase();
        let mut found_prefix_in_clause = false;
        for prefix in MUSIC_PREFIXES {
            if let Some(idx) = lower_clause.find(prefix) {
                let start = idx + prefix.len();
                if raw_clause.is_char_boundary(start) {
                    let span = truncate_role_span(&raw_clause[start..], STOP_MARKERS);
                    if !span.is_empty() {
                        found_prefix_in_clause = true;
                        if span_matches_composer(value, span) {
                            matched = true;
                        } else {
                            contradicted = true;
                        }
                    }
                }
                break;
            }
        }
        if !found_prefix_in_clause {
            for suffix in MUSIC_SUFFIXES {
                if let Some(idx) = lower_clause.find(suffix) {
                    if raw_clause.is_char_boundary(idx) {
                        let before = raw_clause[..idx].trim();
                        let tail_start = before.rfind(',').map_or(0, |c| c + 1);
                        let span = before[tail_start..].trim();
                        if !span.is_empty() {
                            if span_matches_composer(value, span) {
                                matched = true;
                            } else {
                                contradicted = true;
                            }
                        }
                    }
                    break;
                }
            }
        }
    }

    matched && !contradicted
}

pub(crate) fn verify_singer_in_excerpt(
    song: Option<&str>,
    value: &str,
    lower_combined: &str,
    alnum_combined: &str,
) -> bool {
    let song_key = song.map(normalize_alnum_string).unwrap_or_default();
    if song_key.len() < 5 || !alnum_combined.contains(&song_key) {
        return false;
    }
    let groups: Vec<Vec<String>> = value
        .split([',', '&', ';'])
        .map(|part| {
            part.split(|c: char| !c.is_alphanumeric())
                .map(|w| w.to_lowercase())
                .filter(|w| w.len() >= 4)
                .collect::<Vec<_>>()
        })
        .filter(|g| !g.is_empty())
        .collect();
    if groups.is_empty() {
        return false;
    }

    const VOCAL_PREFIXES: &[&str] = &[
        "playback singers: ",
        "playback singer: ",
        "playback singers ",
        "playback singer ",
        "featuring vocals by ",
        "lead vocals by ",
        "vocals by ",
        "vocals: ",
        "vocalists: ",
        "vocalist: ",
        "singers: ",
        "singer: ",
        "sung by ",
    ];
    const VOCAL_STOP: &[&str] = &[
        "lyrics",
        "lyricist",
        "written by",
        "penned by",
        "composed by",
        "music by",
        "composer",
        "picturised",
        "starring",
        "directed by",
    ];

    let clauses: Vec<&str> = lower_combined.split(['.', ';', '\n']).collect();
    for (i, &clause) in clauses.iter().enumerate() {
        let clause_alnum = normalize_alnum_string(clause);
        if !clause_alnum.contains(&song_key) {
            continue;
        }
        // Inspect the song's clause (and at most the immediately adjacent clause if it carries the vocal cue).
        for candidate_clause in [Some(clause), clauses.get(i + 1).copied()]
            .into_iter()
            .flatten()
        {
            for prefix in VOCAL_PREFIXES {
                if let Some(idx) = candidate_clause.find(prefix) {
                    let start = idx + prefix.len();
                    let span = truncate_role_span(&candidate_clause[start..], VOCAL_STOP);
                    let span_alnum = normalize_alnum_string(span);
                    if !span_alnum.is_empty()
                        && groups
                            .iter()
                            .all(|g| g.iter().any(|tok| span_alnum.contains(tok.as_str())))
                    {
                        return true;
                    }
                }
            }
            if let Some(idx) = candidate_clause.find(" sang ") {
                let before = &candidate_clause[..idx];
                let span_alnum = normalize_alnum_string(before);
                if !span_alnum.is_empty()
                    && groups
                        .iter()
                        .all(|g| g.iter().any(|tok| span_alnum.contains(tok.as_str())))
                {
                    return true;
                }
            }
        }
    }
    false
}

pub(crate) fn excerpt_matches_value(
    field: &str,
    song: Option<&str>,
    value: &str,
    raw_combined: &str,
    lower_combined: &str,
    alnum_combined: &str,
) -> bool {
    match field {
        "year" => verify_year_in_excerpt(value, lower_combined),
        "composer" | "album_artist" => {
            verify_composer_in_excerpt(value, raw_combined, lower_combined)
        }
        "genre" => {
            value == "Tamil Film Soundtrack"
                && lower_combined.contains("tamil")
                && (lower_combined.contains("film") || lower_combined.contains("soundtrack"))
        }
        "album" => {
            has_soundtrack_title_cue(value)
                && (lower_combined.contains("tamil") || lower_combined.contains("soundtrack"))
        }
        "track_artist" => verify_singer_in_excerpt(song, value, lower_combined, alnum_combined),
        "track_title" => {
            let key = normalize_alnum_string(value);
            key.len() >= 5 && alnum_combined.contains(&key)
        }
        _ => false,
    }
}

fn excerpt_corroborated(
    plan: &Plan,
    task: &Task,
    opt_domain: &str,
    opt_value: &str,
    required_domains: usize,
    reply: &Value,
) -> bool {
    if reply["searchUnavailable"] == true {
        return false;
    }
    let Some(excerpts) = reply["excerpts"].as_array() else {
        return false;
    };
    let film_key = normalize_alnum_string(&plan.album_title);
    if film_key.is_empty() {
        return false;
    }
    let mut matched_domains = HashSet::new();
    let mut distinct_text = HashSet::new();

    for item in excerpts.iter().take(8) {
        let Some(domain) = item["domain"].as_str() else {
            continue;
        };
        if !ALLOWED_EXCERPT_DOMAINS.contains(&domain) || domain == opt_domain {
            continue;
        }
        let page = item["page"].as_str().unwrap_or("");
        let excerpt = item["excerpt"].as_str().unwrap_or("");
        let raw_combined = format!("{page}. {excerpt}");
        let lower_combined = raw_combined.to_lowercase();
        let alnum_combined = normalize_alnum_string(&lower_combined);
        let words: Vec<&str> = lower_combined
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();

        let song_hits = plan
            .local_songs
            .iter()
            .filter(|s| s.len() >= 6 && alnum_combined.contains(s.as_str()))
            .count();
        let film_anchored = if film_key.len() >= 5 {
            alnum_combined.contains(&film_key) || song_hits >= 2
        } else {
            words.contains(&film_key.as_str())
                && (song_hits >= 1
                    || (lower_combined.contains("tamil")
                        && (lower_combined.contains("film")
                            || lower_combined.contains("soundtrack"))))
        };
        if !film_anchored {
            continue;
        }
        if task.key.1 == "year"
            && lower_combined
                .split(|c: char| !c.is_ascii_digit())
                .any(|year| {
                    year != opt_value
                        && valid_year(year).is_some()
                        && verify_year_in_excerpt(year, &lower_combined)
                })
        {
            return false;
        }
        if excerpt_matches_value(
            &task.key.1,
            task.song.as_deref(),
            opt_value,
            &raw_combined,
            &lower_combined,
            &alnum_combined,
        ) {
            matched_domains.insert(domain);
            distinct_text.insert(normalize_alnum_string(excerpt));
        }
    }
    matched_domains.len() >= required_domains && distinct_text.len() >= required_domains
}

fn validate_extracted_value(task: &Task, raw_val: &str) -> Option<String> {
    if !task.allow_extract || !task.key.0.is_empty() {
        return None;
    }
    let trimmed = raw_val.trim();
    if trimmed.is_empty() || trimmed.len() > 96 {
        return None;
    }
    match task.key.1.as_str() {
        "year" => {
            let y = valid_year(trimmed)?;
            if task.local_year.is_some_and(|old| old.abs_diff(y) > 1) {
                return None;
            }
            Some(y.to_string())
        }
        "composer" | "album_artist" => {
            let comp = super::discovery::song_composer(trimmed)?;
            if comp.len() > 2 && is_placeholder_value(&comp) {
                return None;
            }
            Some(comp)
        }
        _ => None,
    }
}

fn write_proposal_field(p: &mut AlbumProposal, id: &str, f: &str, v: Option<String>) -> bool {
    if id.is_empty() {
        match f {
            "year" => p.year = v.and_then(|s| s.parse().ok()),
            "album_artist" => p.album_artist = v,
            "composer" => p.composer = v,
            "genre" => p.genre = v,
            "album" => p.album = v,
            _ => return false,
        }
        p.review_release_fields.retain(|k| k != f);
        if !p.auto_apply_release_fields.iter().any(|k| k == f) {
            p.auto_apply_release_fields.push(f.to_string());
        }
        true
    } else if let Some(t) = p.tracks.iter_mut().find(|t| t.local_track_id == id) {
        if f == "track_artist" {
            t.proposed_artist = v;
            t.review_reason = None;
            t.structured_credits.clear();
            t.artist_provenance = CreditProvenance::ExplicitTrack;
        } else if f == "track_title" {
            t.proposed_title = v;
        } else {
            return false;
        }
        t.review_fields.retain(|k| k != f);
        if !t.auto_apply_fields.iter().any(|k| k == f) {
            t.auto_apply_fields.push(f.to_string());
        }
        true
    } else {
        false
    }
}

#[cfg(test)]
pub(super) fn apply(
    plan: &Plan,
    reply: &Value,
    p: &mut AlbumProposal,
    moves: &mut outcomes::Transfers,
    cached: bool,
) -> HashSet<Key> {
    let mut resolved = plan.apply_deterministic(p, moves);
    resolved.extend(apply_model(plan, reply, p, moves, cached));
    resolved
}

pub(super) fn apply_model(
    plan: &Plan,
    reply: &Value,
    p: &mut AlbumProposal,
    moves: &mut outcomes::Transfers,
    cached: bool,
) -> HashSet<Key> {
    let mut accepted = HashSet::new();
    if !cached && reply["searched"] == true {
        moves.research_search = Some(if reply["searchUnavailable"] == true {
            "unavailable"
        } else if reply["pages"].as_array().is_some_and(|a| !a.is_empty()) {
            "hit"
        } else {
            "empty"
        });
    }
    if reply["skipped"] == true {
        for task in &plan.tasks {
            moves.research.insert(task.key.clone(), "skipped".into());
        }
        return accepted;
    }
    let Some(decisions) = reply["decisions"]
        .as_array()
        .filter(|d| d.len() == plan.tasks.len())
    else {
        return accepted;
    };
    for (task, d) in plan.tasks.iter().zip(decisions) {
        let (id, f) = &task.key;
        moves.visit(id, f, if cached { "reuse" } else { "qwen" });
        let selected_opt = d["choice"]
            .as_u64()
            .and_then(|idx| usize::try_from(idx).ok())
            .and_then(|idx| task.opts.get(idx));
        let extracted_candidate = if selected_opt.is_none() && d["choice"].is_null() {
            d["extracted"]
                .as_str()
                .and_then(|raw| validate_extracted_value(task, raw))
        } else {
            None
        };
        let has_attempt =
            selected_opt.is_some() || d.get("extracted").is_some_and(|v| !v.is_null());

        let resolved_value = if d["confidence"] != "high" {
            None
        } else if let Some(opt) = selected_opt {
            let req_domains = if opt.domain == "local" { 2 } else { 1 };
            let ok = opt.pre_corroborated
                || (opt.allow_excerpt_corrob
                    && excerpt_corroborated(
                        plan,
                        task,
                        opt.domain,
                        &opt.value,
                        req_domains,
                        reply,
                    ));
            ok.then(|| opt.value.clone())
        } else if let Some(ext_val) = extracted_candidate {
            // Search-derived values without a provider option require >= 2 independent allowlisted domains.
            excerpt_corroborated(plan, task, "extracted", &ext_val, 2, reply).then_some(ext_val)
        } else {
            None
        };

        // A release date or an extracted guess cannot overrule a verified film year.
        let resolved_value = resolved_value.filter(|v| {
            f != "year"
                || !task
                    .opts
                    .iter()
                    .any(|o| o.pre_corroborated && o.domain == "wikipedia.org" && o.value != *v)
        });
        let status = if !has_attempt {
            "abstained"
        } else if resolved_value.is_none() {
            "rejected"
        } else {
            "resolved"
        };
        moves.research.insert(
            task.key.clone(),
            if cached { "cached" } else { status }.into(),
        );
        if let Some(val) = resolved_value {
            if write_proposal_field(p, id, f, Some(val)) {
                accepted.insert(task.key.clone());
            }
        }
    }
    accepted
}
