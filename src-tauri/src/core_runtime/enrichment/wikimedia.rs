//! Wikimedia soundtrack tables provide review evidence for missing performer credits.
use super::gate::GateRegistry;
use super::matcher::{
    flexible_text_dist, is_missing_track_artist, is_placeholder_value, normalize_alnum_string,
    CandidateAlbum, LocalAlbum,
};
use super::providers::{gated_get_json, BoxFuture, MetadataProvider, ProviderError};
use html5ever::tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::HashSet,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const API: &str = "https://en.wikipedia.org/w/api.php";
const USER_AGENT: &str =
    "CadenceMetadata/1.0 (https://github.com/matbhuvi-tech/Cadence; soundtrack credit enrichment)";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundtrackCredit {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub film_page: Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub lyricist: Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub discovery: Option<String>,
    #[serde(default)]
    pub film_evidence: bool,
    #[serde(default)]
    pub seconds: Option<u32>,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub source_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_year: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
}

#[derive(Default)]
struct Tables {
    paragraph: Option<String>,
    prose: Vec<String>,
    depth: usize,
    suppressed: usize,
    invalid: bool,
    irregular_row: bool,
    spans: Vec<usize>,
    cell: Option<String>,
    row: Option<Vec<String>>,
    rows: Vec<Vec<String>>,
    tables: Vec<Vec<Vec<String>>>,
}

#[derive(Default)]
struct TableSink(RefCell<Tables>);

impl TokenSink for TableSink {
    type Handle = ();

    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut table = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => {
                let start = tag.kind == TagKind::StartTag;
                let name = tag.name.as_ref();
                if name == "p" && table.depth == 0 && table.prose.len() < 48 {
                    if start {
                        table.paragraph = Some(String::new());
                    } else if let Some(p) = table.paragraph.take() {
                        table.prose.push(p);
                    }
                }
                if name == "table" {
                    if start {
                        table.depth += 1;
                        if table.depth == 1 {
                            table.rows.clear();
                            table.spans.clear();
                            table.invalid = false;
                        } else {
                            table.invalid = true;
                        }
                    } else if table.depth > 0 {
                        table.depth -= 1;
                        if table.depth == 0 {
                            let rows = std::mem::take(&mut table.rows);
                            if !table.invalid && table.tables.len() < 64 {
                                table.tables.push(rows);
                            }
                            table.cell = None;
                            table.row = None;
                            table.suppressed = 0;
                        }
                    }
                } else if table.depth == 1 {
                    match (name, start) {
                        ("tr", true) => {
                            table.row = Some(Vec::new());
                            table.irregular_row = false;
                        }
                        ("tr", false) => {
                            if let Some(mut row) = table.row.take() {
                                // A trailing rowspan has no following <td> to trigger padding.
                                while let Some(span) =
                                    table.spans.get_mut(row.len()).filter(|s| **s > 0)
                                {
                                    *span -= 1;
                                    row.push(String::new());
                                }
                                if !table.irregular_row && table.rows.len() < 128 {
                                    table.rows.push(row);
                                }
                            }
                        }
                        ("td" | "th", true) => {
                            let state = &mut *table;
                            if let Some(row) = state.row.as_mut() {
                                while let Some(span) =
                                    state.spans.get_mut(row.len()).filter(|s| **s > 0)
                                {
                                    *span -= 1;
                                    row.push(String::new());
                                }
                            }
                            for attr in &tag.attrs {
                                if attr.value.as_ref() != "1" {
                                    if attr.name.local.as_ref() == "rowspan" {
                                        // Preserve column positions without inheriting a singer
                                        // or title from a different recording.
                                        let span = attr.value.parse::<usize>().unwrap_or(0);
                                        if !(2..=128).contains(&span) {
                                            table.invalid = true;
                                        } else if let Some(row) = table.row.as_ref() {
                                            let col = row.len();
                                            if col >= 64 {
                                                table.invalid = true;
                                            } else {
                                                if table.spans.len() <= col {
                                                    table.spans.resize(col + 1, 0);
                                                }
                                                table.spans[col] = span - 1;
                                            }
                                        }
                                    }
                                    if attr.name.local.as_ref() == "colspan" {
                                        table.irregular_row = true;
                                    }
                                }
                            }
                            table.cell = Some(String::new());
                        }
                        ("td" | "th", false) => {
                            if let Some(cell) = table.cell.take() {
                                if let Some(row) = &mut table.row {
                                    row.push(cell.split_whitespace().collect::<Vec<_>>().join(" "));
                                }
                            }
                        }
                        ("sup", true) => table.suppressed += 1,
                        ("sup", false) => table.suppressed = table.suppressed.saturating_sub(1),
                        ("br", true) => {
                            if let Some(cell) = &mut table.cell {
                                cell.push_str(", ");
                            }
                        }
                        _ => {}
                    }
                }
            }
            Token::CharacterTokens(text) if table.depth == 0 => {
                if let Some(p) = table
                    .paragraph
                    .as_mut()
                    .filter(|p| p.len() + text.len() < 4096)
                {
                    p.push_str(&text);
                }
            }
            Token::CharacterTokens(text) if table.depth == 1 && table.suppressed == 0 => {
                if let Some(cell) = &mut table.cell {
                    if cell.len() + text.len() <= 1024 {
                        cell.push_str(&text);
                    } else {
                        table.invalid = true;
                    }
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn parse_tables(html: &str, current: &impl Fn() -> bool) -> Result<Tables, ProviderError> {
    let input = BufferQueue::default();
    let tokenizer = Tokenizer::new(TableSink::default(), Default::default());
    let mut start = 0;
    while start < html.len() {
        if !current() {
            return Err(ProviderError::Cancelled);
        }
        let mut end = (start + 16 * 1024).min(html.len());
        while !html.is_char_boundary(end) {
            end -= 1;
        }
        input.push_back(html[start..end].into());
        let _ = tokenizer.feed(&input);
        start = end;
    }
    tokenizer.end();
    Ok(tokenizer.sink.0.into_inner())
}

fn title_matches(a: &str, b: &str) -> bool {
    if a.len() > 256 || b.len() > 256 {
        return false;
    }
    let left = normalize_alnum_string(a);
    let right = normalize_alnum_string(b);
    !left.is_empty()
        && !right.is_empty()
        && (left == right || (left.len().min(right.len()) >= 6 && flexible_text_dist(a, b) <= 0.12))
}

fn extract_infobox_metadata(tables: &[Vec<Vec<String>>]) -> (Option<i64>, Option<String>) {
    let mut release_year: Option<i64> = None;
    let mut composer: Option<String> = None;
    for table in tables.iter().take(4) {
        for row in table {
            if row.len() != 2 {
                continue;
            }
            let label = normalize_alnum_string(&row[0]);
            match label.as_str() {
                "released" | "releasedate" | "releasedates" if release_year.is_none() => {
                    release_year = row[1]
                        .split(|c: char| !c.is_ascii_digit())
                        .filter(|tok| tok.len() == 4)
                        .filter_map(|tok| tok.parse::<i64>().ok())
                        .find(|yr| (1920..=2035).contains(yr));
                }
                "musicby" | "music" | "composer" | "composers" if composer.is_none() => {
                    let val = row[1].trim();
                    if !val.is_empty()
                        && val.len() <= 128
                        && !is_missing_track_artist(val)
                        && !is_placeholder_value(val)
                    {
                        composer = super::discovery::song_composer(val);
                    }
                }
                _ => {}
            }
            if release_year.is_some() && composer.is_some() {
                return (release_year, composer);
            }
        }
    }
    (release_year, composer)
}

pub(super) fn collect_credits(
    local: &LocalAlbum,
    html: &str,
    revision: u64,
    current: &impl Fn() -> bool,
) -> Result<Vec<SoundtrackCredit>, ProviderError> {
    let mut credits = Vec::new();
    let Tables {
        mut tables, prose, ..
    } = parse_tables(html, current)?;
    let lead = prose
        .iter()
        .find(|p| p.len() > 70)
        .map_or("", String::as_str);
    let lower = lead.to_lowercase();
    let tamil = lower.contains("tamil")
        && lower.contains("film")
        && !super::matcher::has_conflicting_language_marker(&lower, "Tamil");
    // Enumerated vocal credits are ordered only when the author explicitly says so.
    for p in &prose {
        if let Some((_, rest)) = p.split_once("songs:") {
            if let Some((titles, people)) =
                rest.split_once("vocals for the songs were performed by ")
            {
                if let Some((names, _)) = people.split_once(", respectively") {
                    let titles: Vec<_> = titles
                        .split(';')
                        .next()
                        .unwrap_or("")
                        .split('"')
                        .skip(1)
                        .step_by(2)
                        .collect();
                    let names = names.replace(" and ", ", ");
                    let singers: Vec<_> = names
                        .split(',')
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                        .collect();
                    if titles.len() >= 3 && titles.len() == singers.len() {
                        let mut rows = vec![vec!["Song".to_owned(), "Singer".to_owned()]];
                        for (title, artist) in titles.into_iter().zip(singers) {
                            let full = local.tracks.iter().find(|t| {
                                super::soundtrack::alias(&t.title, title)
                                    && !t.artist.contains([',', '&'])
                                    && normalize_alnum_string(&t.artist)
                                        .ends_with(&normalize_alnum_string(artist))
                            });
                            rows.push(vec![
                                title.into(),
                                full.map_or(artist, |t| &t.artist).into(),
                            ]);
                        }
                        tables.push(rows);
                    }
                }
            }
        }
    }
    let (mut release_year, mut composer) = extract_infobox_metadata(&tables);
    if tamil {
        if lower.contains("soundtrack") && lower.contains("film of the same name") {
            // Album release dates may precede the movie. Use an explicit movie year.
            release_year = lower.split("film of the same name").next().and_then(|p| {
                p.split_whitespace()
                    .rev()
                    .take(9)
                    .find_map(|v| v.parse::<i64>().ok().filter(|n| (1920..=2035).contains(n)))
            });
        }
        // Film introductions often give the theatrical year even when
        // the soundtrack infobox dates an earlier album release.
        if let Some((_, tail)) = lower.split_once(" is a ") {
            let mut words = tail.split_whitespace();
            if let Some(year) = words
                .next()
                .and_then(|w| w.parse::<i64>().ok())
                .filter(|y| (1920..=2035).contains(y))
            {
                let context = words.take(10).collect::<Vec<_>>();
                if context.contains(&"film")
                    && !context.contains(&"soundtrack")
                    && !context.contains(&"album")
                {
                    release_year = Some(year)
                }
            }
        }
        if composer.is_none() {
            if let Some((_, tail)) = lead
                .split_once("composed by ")
                .or_else(|| lead.split_once("music by "))
            {
                let name = [
                    " for ", " in ", " with ", ",", " and ", ".[", " whose ", ". The ",
                ]
                .iter()
                .filter_map(|sep| tail.split_once(sep).map(|p| p.0))
                .min_by_key(|v| v.len())
                .unwrap_or("")
                .trim();
                if (3..=64).contains(&name.len())
                    && name.split_whitespace().count() <= 5
                    && name
                        .chars()
                        .all(|c| c.is_alphabetic() || matches!(c, ' ' | '.' | '-'))
                    && name
                        .split_whitespace()
                        .all(|w| w.starts_with(char::is_uppercase))
                {
                    composer = super::discovery::song_composer(name);
                }
            }
        }
    }
    let mut best = 0;
    let mut tie = false;
    for table in tables {
        let Some((header_idx, title_col, singer_col)) =
            table.iter().take(4).enumerate().find_map(|(idx, row)| {
                let title = row
                    .iter()
                    .position(|s| {
                        matches!(
                            normalize_alnum_string(s).as_str(),
                            "songname" | "trackname" | "songtitles" | "title" | "tracktitle" | "song" | "songs" | "songtitle"
                        )
                    })
                    .or_else(|| {
                        row.iter()
                            .position(|s| normalize_alnum_string(s) == "track")
                    })?;
                let singer = row.iter().position(|s| {
                    matches!(
                        normalize_alnum_string(s).as_str(),
                        "singer"
                            | "singers"
                            | "singerss"
                            | "vocals"
                            | "vocalist"
                            | "vocalists"
                            | "performer"
                            | "performers"
                            | "artist"
                            | "artists"
                            | "playbacksinger" | "playbacksingers" | "singername" | "singersvocals"
                    )
                })?;
                Some((idx, title, singer))
            })
        else {
            continue;
        };
        let columns = table[header_idx].len();
        let mut table_composer=composer.clone();
        if let Some(col)=table[header_idx].iter().position(|h|matches!(normalize_alnum_string(h).as_str(),"music"|"composer"|"composers"|"musicby")){
            let mut names=Vec::new();
            let mut complete=true;
            for row in table.iter().skip(header_idx+1).filter(|r|r.len()==columns && !r[singer_col].trim().is_empty()){
                let Some(n)=super::discovery::song_composer(&row[col]) else {complete=false;break};
                if !names.iter().any(|v:&String|v.eq_ignore_ascii_case(&n)){names.push(n)}
            }
            if complete && (2..=4).contains(&names.len()){table_composer=Some(names.join(", "));}
        }
        let mut matched_titles = HashSet::new();
        let mut matched = Vec::new();
        let mut contextual_titles = HashSet::new();
        let mut contextual_rows = Vec::new();
        for row in table
            .iter()
            .skip(header_idx + 1)
            .filter(|r| r.len() == columns)
        {
            if !current() {
                return Err(ProviderError::Cancelled);
            }
            let lyricist=table[header_idx].iter().position(|h|matches!(normalize_alnum_string(h).as_str(),"lyrics"|"lyricsby"|"lyricist"|"lyricists"))
                .and_then(|i|super::discovery::singer(&row[i])).map(str::to_owned);
            let seconds = table[header_idx]
                .iter()
                .position(|s| matches!(normalize_alnum_string(s).as_str(), "length" | "duration" | "time" | "lengthmmss"))
                .and_then(|j| {
                    let (m, s) = row[j].split_once(':')?;
                    let (m, s) = (m.parse::<u32>().ok()?, s.parse::<u32>().ok()?);
                    (m < 100 && s < 60).then(|| m * 60 + s)
                });
            let title = row[title_col].trim_matches('"').trim();
            let Some(artist) = super::discovery::singer(&row[singer_col]) else {
                continue;
            };
            if title.is_empty() || is_missing_track_artist(artist) || artist.len() > 512 {
                continue;
            }
            if title.len() <= 256 {
                for local_track in &local.tracks {
                    if local_track.title.len() <= 256
                        && (super::soundtrack::alias(&local_track.title, title)
                            || title_matches(&local_track.title, title)
                            || (seconds.is_some_and(|d| (d as f64-local_track.duration_secs).abs()<=3.) && local_track.title.len()>=7 && title.to_lowercase().starts_with(&local_track.title.to_lowercase()))
                            || (title.len().min(local_track.title.len()) >= 6
                                && flexible_text_dist(&local_track.title, title) <= 0.28))
                    {
                        contextual_titles.insert(normalize_alnum_string(&local_track.title));
                    }
                }
                contextual_rows.push(SoundtrackCredit { film_page: None,
                    discovery:None,
                    film_evidence: tamil,
                    seconds,
                    track_id: String::new(),
                    title: title.into(),
                    artist: artist.to_string(),
                    source_url: format!("https://en.wikipedia.org/w/index.php?oldid={revision}"),
                    release_year,
                    composer: table_composer.clone(), lyricist:lyricist.clone(),
                });
            }
            let matches: Vec<_> = local
                .tracks
                .iter()
                .filter(|t| title_matches(&t.title, title))
                .collect();
            if matches.len() != 1 {
                continue;
            }
            let track = matches[0];
            matched_titles.insert(normalize_alnum_string(&track.title));
            matched.push(SoundtrackCredit { film_page: None,
                discovery:None,
                film_evidence: tamil,
                seconds,
                track_id: track.track_id.clone(),
                title: title.into(),
                artist: artist.to_string(),
                source_url: format!("https://en.wikipedia.org/w/index.php?oldid={revision}"),
                release_year,
                composer: table_composer.clone(), lyricist:lyricist.clone(),
            });
        }
        // Require two distinct tracks from the local release. A same-name film
        // or alternate-language soundtrack must establish its own overlap.
        let score = contextual_titles.len();
        let required=local.tracks.len().clamp(1,2);
        if score < required || score < best {
            continue;
        }
        if score > best {
            credits.clear();
            best = score;
            tie = false;
        } else {
            tie = true;
        }
        if matched_titles.len() >= 2 {
            credits.extend(matched);
        }
        // Keep explicit rows from a plausibly identified soundtrack for the
        // separate model review; blank track IDs cannot become native proposals.
        if contextual_titles.len() >= required {
            credits.extend(contextual_rows);
        }
        if credits.len() > 256 {
            return Ok(Vec::new());
        }
    }
    if tie {
        for c in &mut credits {
            c.film_evidence = false;
        }
    }
    Ok(credits)
}

fn extract_four_digit_year(qualifier: &str) -> Option<&str> {
    qualifier
        .split(|c: char| !c.is_ascii_digit())
        .find(|tok| {
            tok.len() == 4
                && tok
                    .parse::<u32>()
                    .is_ok_and(|y| (1900..=2100).contains(&y))
        })
}

pub(crate) fn rank_wikipedia_title(
    query: &str,
    album: &str,
    local_year: Option<i32>,
    t: &str,
) -> i32 {
    let base = t.split('(').next().unwrap_or(t).trim();
    let qualified_query_target = query
        .find('(')
        .and_then(|open| query[open..].find(')').map(|close| query[..=open + close].trim()));
    let query_year = qualified_query_target.and_then(extract_four_digit_year);
    let cand_year = t.find('(').and_then(|open| extract_four_digit_year(&t[open..]));

    let qualified_bonus = if let Some(q_target) = qualified_query_target {
        if t.eq_ignore_ascii_case(q_target) {
            24
        } else if query_year.is_some() && cand_year.is_some() && query_year != cand_year {
            -16
        } else {
            0
        }
    } else if query.eq_ignore_ascii_case(t) {
        12
    } else {
        0
    };

    let year_bonus = if let Some(y) = local_year {
        if cand_year == Some(y.to_string().as_str()) {
            10
        } else if cand_year.is_some() {
            -8
        } else {
            0
        }
    } else {
        0
    };

    qualified_bonus
        + year_bonus
        + (t.contains("Tamil") as i32) * 4
        + (t.contains("(soundtrack)") as i32) * 2
        + (title_matches(album, base) as i32)
}

pub fn unique_credit<'a>(
    credits: &'a [SoundtrackCredit],
    track_id: &str,
) -> Option<&'a SoundtrackCredit> {
    if track_id.is_empty() {
        return None;
    }
    let mut matching = credits.iter().filter(|c| c.track_id == track_id);
    let first = matching.next()?;
    matching
        .all(|c| normalize_alnum_string(&c.artist) == normalize_alnum_string(&first.artist))
        .then_some(first)
}

type CacheEntry = (String, Instant, Vec<SoundtrackCredit>);

pub struct WikimediaProvider {
    client: reqwest::Client,
    gates: Arc<GateRegistry>,
    cache: Mutex<Option<CacheEntry>>,
}

impl WikimediaProvider {
    pub fn new(gates: Arc<GateRegistry>) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("Wikimedia client");
        Self {
            client,
            gates,
            cache: Mutex::new(None),
        }
    }

    async fn get(
        &self,
        mut params: Vec<(&str, String)>,
        cancel: &Notify,
    ) -> Result<Value, ProviderError> {
        params.extend([
            ("format", "json".into()),
            ("formatversion", "2".into()),
            ("maxlag", "5".into()),
        ]);
        gated_get_json(&self.client, &self.gates, "wikimedia", API, &params, cancel).await
    }

    async fn lookup(
        &self,
        local: &LocalAlbum,
        candidates: &[CandidateAlbum],
        model: Option<&dyn MetadataProvider>,
        film_lookup: bool,
        targeted_title: Option<&str>,
        cancel: &Notify,
    ) -> Result<Vec<SoundtrackCredit>, ProviderError> {
        if local.is_compilation
            || local.tracks.is_empty()
            || local.tracks.len() > 128
            || is_placeholder_value(&local.title)
        {
            return Ok(Vec::new());
        }
        let key = serde_json::to_string(&(
            &local.release_id,
            film_lookup,
            candidates
                .iter()
                .take(32)
                .map(|c| &c.album)
                .collect::<Vec<_>>(),
            &local.title,
            &local.language_hint,
            targeted_title,
            local.year,
            local
                .tracks
                .iter()
                .map(|t| (&t.track_id, &t.title))
                .collect::<Vec<_>>(),
        ))
        .unwrap_or_default();
        if let Some((_, _, credits)) = self
            .cache
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(cached, at, _)| cached == &key && at.elapsed() < Duration::from_secs(3600))
        {
            return Ok(credits.clone());
        }
        let album = super::discovery::base(&local.title);
        if album.is_empty() || album.len() > 256 {
            return Ok(Vec::new());
        }
        let language = local.language_hint.as_deref().unwrap_or("");
        // Track and release artist tags are precisely the fields under repair.
        // Search by album and language, then establish identity with track overlap.
        let mut queries = if film_lookup {
            super::discovery::queries(local, candidates)
        } else if let Some(title) = targeted_title.filter(|t| t.len() <= 256) {
            vec![format!("{album} {language} {title} singer soundtrack")]
        } else {
            vec![format!("{album} {language} film soundtrack")]
        };
        // Reserve a search and two page reads for song evidence, even when
        // a stale album tag yields many homonyms. Stay within the five-call caps.
        let songs = super::discovery::song_titles(local);
        let song_query = (film_lookup && songs.len() >= 2).then(|| {
            format!("{} {} Tamil", songs[0], songs[1])
        });
        if let Some(q) = &song_query { queries.insert(1, q.clone()); }
        if film_lookup && songs.len() == 3 {
            queries.insert(2, format!("{} {} Tamil", songs[1], songs[2]));
        }
        let song_queries: HashSet<_> = queries.iter().skip(1).take(if film_lookup {songs.len().saturating_sub(1)} else {0}).cloned().collect();
        let mut seen = HashSet::new();
        let mut assisted=std::collections::HashMap::new();
        let mut searched = HashSet::new();
        let mut credits = Vec::new();
        let mut model = model;
        let mut fallback = Vec::new();
        while !queries.is_empty() && searched.len() < 5 && seen.len() < 5 {
            if !self.gates.provider_work_current() {
                return Err(ProviderError::Cancelled);
            }
            let query = queries.remove(0);
            if !searched.insert(query.clone()) {
                continue;
            }
            let by_song = song_queries.contains(&query);
            let via=assisted.get(&query).copied().unwrap_or("wikimedia");
            let search = self
                .get(
                    vec![
                        ("action", "query".into()),
                        ("list", "search".into()),
                        ("srsearch", query.clone()),
                        ("srlimit", if film_lookup { "10" } else { "5" }.into()),
                        ("srprop", "".into()),
                    ],
                    cancel,
                )
                .await?;
            let results = search["query"]["search"].as_array().ok_or_else(|| {
                ProviderError::Transient("Wikimedia search response missing results".into())
            })?;
            let mut ranked = Vec::new();
            for result in results.iter().take(10) {
                let (Some(t), Some(page)) = (result["title"].as_str(), result["pageid"].as_u64())
                else {
                    continue;
                };
                if seen.contains(&page)
                    || t.len() > 256
                    || (!language.is_empty()
                        && super::matcher::has_conflicting_language_marker(t, language))
                {
                    continue;
                }
                let base = t.split('(').next().unwrap_or(t).trim();
                if !by_song && !title_matches(&album, base)
                    && !(film_lookup && super::discovery::plausible(&album, t))
                {
                    continue;
                }
                let score = rank_wikipedia_title(&query, &album, local.year, t);
                ranked.push((score, page, base.to_owned()));
            }
            ranked.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
            let budget = if !song_queries.is_empty() && searched.len() <= 3 {
                if by_song { 1 } else { 2 }
            } else if film_lookup { 3 } else { 2 };
            for (_, page, page_name) in ranked.into_iter().take(budget) {
                if seen.len() >= 5 || !seen.insert(page) {
                    continue;
                }
                let parsed = self
                    .get(
                        vec![
                            ("action", "parse".into()),
                            ("pageid", page.to_string()),
                            ("prop", "text|revid".into()),
                            ("disableeditsection", "1".into()),
                        ],
                        cancel,
                    )
                    .await?;
                let revision = parsed["parse"]["revid"]
                    .as_u64()
                    .filter(|r| *r > 0)
                    .ok_or_else(|| {
                        ProviderError::Transient("Wikimedia response missing revision".into())
                    })?;
                let html = parsed["parse"]["text"].as_str().ok_or_else(|| {
                    ProviderError::Transient("Wikimedia response missing HTML".into())
                })?;
                let mut rows = collect_credits(local, html, revision, &|| {
                    self.gates.provider_work_current()
                })?;
                if film_lookup {
                    for row in &mut rows {
                        row.discovery=Some(via.into());
                        if by_song {row.film_page=Some(page_name.clone());}
                    }
                    // Never combine language variants or revisions. Require source-backed
                    // film evidence and let reconciliation enforce the stronger majority rule.
                    if rows.is_empty() { eprintln!("[film] revision={revision} no unique soundtrack table with two matching tracks"); } else if rows.iter().any(|r| !r.film_evidence) { eprintln!("[film] revision={revision} missing Tamil film evidence"); }
                    if !rows.is_empty() && rows.iter().all(|r| r.film_evidence) {
                        credits = rows;
                        break;
                    }
                    // Keep the original exact-title edition path for articles
                    // without a Tamil lead. A speculative alias cannot use it.
                    if fallback.is_empty()
                        && !rows.is_empty()
                        && results.iter().any(|p| {
                            p["pageid"].as_u64() == Some(page)
                                && p["title"].as_str().is_some_and(|t| {
                                    title_matches(&album, t.split('(').next().unwrap_or(t).trim())
                                })
                        })
                    {
                        fallback = rows;
                    }
                } else {
                    credits.extend(rows);
                }
            }
            if !credits.is_empty() || !film_lookup {
                break;
            }
            if searched.len() >= 2.max(1 + song_queries.len()) && searched.len() < 5 && seen.len() < 5 && fallback.is_empty() {
                if !self.gates.provider_work_current() {
                    return Err(ProviderError::Cancelled);
                }
                if let Some(qwen) = model.take() {
                    match qwen.film_spellings(local, cancel).await {
                        Ok(names) => {
                            for (name,found) in names.into_iter().rev().take(2) {
                                if !album.eq_ignore_ascii_case(&name) {
                                    let q = if name.contains('(') {
                                        format!("{name} soundtrack")
                                    } else {
                                        format!("{name} Tamil film soundtrack")
                                    };
                                    if !queries.contains(&q) && !searched.contains(&q) {
                                        assisted.insert(q.clone(), if found {"searxng_qwen"} else {"qwen"});
                                        queries.insert(0,q);
                                    }
                                }
                            }
                        }
                        Err(ProviderError::Cancelled) => return Err(ProviderError::Cancelled),
                        Err(_) => {} // deterministic searches are independent of model availability
                    }
                }
            }
        }
        if credits.is_empty() {
            credits = fallback;
        }
        if targeted_title.is_none() {
            *self.cache.lock().unwrap() = Some((key, Instant::now(), credits.clone()));
        }
        Ok(credits)
    }
}

impl MetadataProvider for WikimediaProvider {
    fn name(&self) -> &'static str {
        "wikimedia"
    }
    fn supports_album_lookup(&self) -> bool {
        false
    }
    fn supports_soundtrack_credits(&self) -> bool {
        true
    }
    fn lookup_album<'a>(
        &'a self,
        _: &'a LocalAlbum,
        _: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<CandidateAlbum>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn lookup_soundtrack_credits<'a>(
        &'a self,
        local: &'a LocalAlbum,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<SoundtrackCredit>, ProviderError>> {
        Box::pin(self.lookup(local, &[], None, false, None, cancel))
    }
    fn lookup_film<'a>(
        &'a self,
        local: &'a LocalAlbum,
        candidates: &'a [CandidateAlbum],
        model: Option<&'a dyn MetadataProvider>,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<SoundtrackCredit>, ProviderError>> {
        Box::pin(self.lookup(local, candidates, model, true, None, cancel))
    }
    fn lookup_targeted_soundtrack_credits<'a>(
        &'a self,
        local: &'a LocalAlbum,
        track: &'a super::matcher::LocalTrack,
        cancel: &'a Notify,
    ) -> BoxFuture<'a, Result<Vec<SoundtrackCredit>, ProviderError>> {
        Box::pin(self.lookup(local, &[], None, false, Some(&track.title), cancel))
    }
}

#[cfg(test)]
mod tests {
    use super::super::matcher::LocalTrack;
    use super::*;

    fn album() -> LocalAlbum {
        LocalAlbum {
            title: "Roja".into(),
            tracks: [("1", "Chinna Chinna Aasai"), ("2", "Kadhal Rojave")]
                .into_iter()
                .map(|(id, title)| LocalTrack {
                    track_id: id.into(),
                    title: title.into(),
                    artist: "Unknown Artist".into(),
                    album_artist: None,
                    track_number: None,
                    disc_number: None,
                    duration_secs: 200.0,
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

    const TABLE: &str = r#"<table><tr><th>No.</th><th>Title</th><th>Lyrics</th><th>Singer(s)</th></tr>
      <tr><td>1</td><td>Chinna Chinna Aasai</td><td>Vairamuthu</td><td><a>Minmini</a><sup>[1]</sup></td></tr>
      <tr><td>2</td><td>Kadhal Rojave</td><td>Vairamuthu</td><td>S. P. Balasubrahmanyam &amp; Sujatha</td></tr>
      <tr><td colspan="4">Total length</td></tr></table>"#;

    #[test]
    fn trailing_spans_and_track_number_headers_preserve_singers() {
        let html = r#"<table><tr><th>Track</th><th>Songs</th><th>Singer(s)</th><th>Lyrics</th></tr>
        <tr><td>1</td><td>Chinna Chinna Aasai</td><td>Minmini</td><td rowspan="2">Vaali</td></tr>
        <tr><td>2</td><td>Kadhal Rojave</td><td>SPB</td></tr></table>"#;
        let rows = collect_credits(&album(), html, 1, &|| true).unwrap();
        assert_eq!(unique_credit(&rows, "2").unwrap().artist, "SPB");
        assert!(collect_credits(
            &album(),
            &html.replace("SPB", "Instrumental: Anirudh"),
            2,
            &|| true
        )
        .unwrap()
        .is_empty());
    }

    #[test]
    fn matching_copy_cleans_filenames_and_preserves_versions() {
        let mut a = album();
        a.title = "Ghajini".into();
        a.tracks[0].title = "[CiA] Ghajini - 01 - Oru Maalai (Female)".into();
        a.tracks[1].title = "1992 - Remix".into();
        super::super::discovery::clean_tracks(&mut a);
        assert_eq!(a.tracks[0].title, "Oru Maalai (Female)");
        assert_eq!(a.tracks[1].title, "1992 - Remix");
    }

    #[test]
    fn rowspan_lyricist_preserves_position_and_blank_singers_stay_blank() {
        let html = TABLE
            .replace(
                "<td>Vairamuthu</td><td><a>Minmini</a>",
                r#"<td rowspan="2">Vairamuthu</td><td>Instrumental"#,
            )
            .replace("<td>Vairamuthu</td><td>S. P.", "<td>S. P.");
        let rows = collect_credits(&album(), &html, 99, &|| true).unwrap();
        assert_eq!(unique_credit(&rows, "1").unwrap().artist, "Instrumental");
        assert!(unique_credit(&rows, "2")
            .unwrap()
            .artist
            .starts_with("S. P."));
        let blank = html
            .replace("rowspan=\"2\"", "")
            .replace("<td>Instrumental", "<td rowspan=\"2\">Instrumental")
            .replace(
                "<td>S. P. Balasubrahmanyam &amp; Sujatha</td>",
                "<td>Vairamuthu</td>",
            );
        assert!(collect_credits(&album(), &blank, 99, &|| true)
            .unwrap()
            .is_empty());
    }
    #[test]
    fn playback_headers_and_multiple_music_credits(){
        let html=TABLE.replace("Singer(s)","Playback singers").replace("Lyrics","Music").replacen("Vairamuthu","First Composer",1).replace("Vairamuthu","Second Composer");
        let rows=collect_credits(&album(),&html,99,&||true).unwrap();
        assert_eq!(rows[0].composer.as_deref(),Some("First Composer, Second Composer"));
        assert_eq!(rows[0].artist,"Minmini");
    }
    #[test]
    fn wikimedia_explicit_credits_keep_revision_and_ignore_lyricists() {
        let credits = collect_credits(&album(), TABLE, 123, &|| true).unwrap();
        let first = unique_credit(&credits, "1").unwrap();
        assert_eq!(first.artist, "Minmini");
        assert_eq!(first.lyricist.as_deref(),Some("Vairamuthu"));
        assert_eq!(
            first.source_url,
            "https://en.wikipedia.org/w/index.php?oldid=123"
        );
        assert_eq!(
            unique_credit(&credits, "2").unwrap().artist,
            "S. P. Balasubrahmanyam & Sujatha"
        );
    }

    #[test]
    fn wikimedia_rejects_unrelated_versions_and_conflicting_credits() {
        let wrong_version = TABLE.replace("Kadhal Rojave", "Other Song");
        assert!(collect_credits(&album(), &wrong_version, 123, &|| true)
            .unwrap()
            .is_empty());
        let no_singers = TABLE.replace("Singer(s)", "Composer");
        assert!(collect_credits(&album(), &no_singers, 123, &|| true)
            .unwrap()
            .is_empty());
        let conflicting = format!("{TABLE}{}", TABLE.replace("Minmini", "Other Singer"));
        let credits = collect_credits(&album(), &conflicting, 123, &|| true).unwrap();
        assert!(unique_credit(&credits, "1").is_none());
        assert!(unique_credit(&credits, "2").is_some());
    }

    #[test]
    fn wikimedia_html_parsing_stops_when_idle_work_is_cancelled() {
        let html = format!("{}{TABLE}", " ".repeat(16 * 1024));
        let checks = std::cell::Cell::new(0);
        let result = collect_credits(&album(), &html, 123, &|| {
            checks.set(checks.get() + 1);
            checks.get() == 1
        });
        assert!(matches!(result, Err(ProviderError::Cancelled)));
    }

    #[test]
    fn theatrical_year_wins_over_audio_release() {
        let html = format!(
            r#"<p>Example is a 2011 Indian Tamil-language drama film directed by a filmmaker and produced in India.</p><table><tr><th>Released</th><td>2010</td></tr></table>{TABLE}"#
        );
        let rows = collect_credits(&album(), &html, 42, &|| true).unwrap();
        assert_eq!(unique_credit(&rows, "1").unwrap().release_year, Some(2011));
    }
    #[test]
    fn wikimedia_extracts_infobox_release_year_and_composer() {
        let html = format!(
            r#"<table class="infobox">
              <tr><th>Released</th><td>15 August 1992<sup>[1]</sup></td></tr>
              <tr><th>Music by</th><td><a>A. R. Rahman</a></td></tr>
            </table>{TABLE}"#
        );
        let credits = collect_credits(&album(), &html, 456, &|| true).unwrap();
        let first = unique_credit(&credits, "1").unwrap();
        assert_eq!(first.release_year, Some(1992));
        assert_eq!(first.composer.as_deref(), Some("A. R. Rahman"));
    }
}
