use super::providers::RecordingCandidate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const STRICT_OVERWRITE_THRESHOLD: f64 = 0.05;
pub const RELAXED_MISSING_THRESHOLD: f64 = 0.14;
pub const REVIEW_THRESHOLD: f64 = 0.28;
pub const STRICT_RUNNER_UP_GAP: f64 = 0.15;
pub const RELAXED_RUNNER_UP_GAP: f64 = 0.12;
pub const TRACK_LENGTH_GRACE_SECS: f64 = 10.0;
pub const TRACK_LENGTH_MAX_SECS: f64 = 30.0;
pub const TRACK_LENGTH_HARD_VETO_SECS: f64 = 15.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalTrack {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub duration_secs: f64,
    pub release_year: Option<i32>,
    pub mb_recording_id: Option<String>,
    pub original_album: Option<String>,
    pub is_compilation: bool,
    pub locked_fields: HashSet<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalAlbum {
    pub release_id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<i32>,
    pub is_compilation: bool,
    pub discs_total: u32,
    pub locked_release_fields: HashSet<String>,
    pub album_locked: bool,
    pub tracks: Vec<LocalTrack>,
    #[serde(default)]
    pub language_hint: Option<String>,
    #[serde(default)]
    pub raw_artist_alias: Option<String>,
    #[serde(default)]
    pub folder_evidence_mode: bool,
    #[serde(default)]
    pub placeholder_title_track_ids: HashSet<String>,
    #[serde(default)]
    pub has_genre: bool,
    #[serde(default)]
    pub has_composer: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CreditProvenance {
    ExplicitRecording,
    ExplicitTrack,
    ExplicitSameAsRelease,
    ReleaseInferred,
    #[default]
    Missing,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StructuredArtistCredit {
    pub name: String,
    #[serde(default)]
    pub sort_name: Option<String>,
    #[serde(default)]
    pub mbid: Option<String>,
    #[serde(default)]
    pub apple_artist_id: Option<String>,
    pub role: String, // "Primary" | "Featured" | "Composer"
    #[serde(default)]
    pub join_phrase: String,
    #[serde(default)]
    pub order: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateTrack {
    pub track_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub index: u32,
    pub medium_index: u32,
    pub medium: u32,
    pub duration_secs: Option<f64>,
    #[serde(default)]
    pub artist_provenance: CreditProvenance,
    #[serde(default)]
    pub inferred_release_artist: Option<String>,
    #[serde(default)]
    pub structured_credits: Vec<StructuredArtistCredit>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateAlbum {
    pub provider: String, // "musicbrainz" | "apple_music"
    pub external_release_id: String,
    pub album: String,
    pub artist: String,
    pub is_va: bool,
    pub year: Option<i32>,
    pub original_year: Option<i32>,
    pub mediums: u32,
    pub composer: Option<String>,
    pub genre: Option<String>,
    pub artwork_url: Option<String>,
    pub tracks: Vec<CandidateTrack>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VetoCode {
    TrackCountMismatch,
    DurationMismatch,
    AmbiguousRunnerUp,
    CompilationOrVaFlip,
    DestructiveOrEmptyReplacement,
    SevereTextDivergence,
    UserHistoryLocked,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VetoReason {
    pub code: VetoCode,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchOutcome {
    AutoApply,
    NeedsReview,
    NoMatch,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackProposal {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub lyricist: Option<String>,
    pub local_track_id: String,
    pub candidate_title: String,
    pub candidate_artist: String,
    pub proposed_title: Option<String>,
    pub proposed_artist: Option<String>,
    pub track_distance: f64,
    pub auto_apply_fields: Vec<String>,
    pub review_fields: Vec<String>,
    #[serde(default)]
    pub matched_recording_id: Option<String>,
    #[serde(default)]
    pub artist_provenance: CreditProvenance,
    #[serde(default)]
    pub inferred_release_artist: Option<String>,
    #[serde(default)]
    pub structured_credits: Vec<StructuredArtistCredit>,
    #[serde(default)]
    pub review_reason: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumProposal {
    pub provider: String,
    pub external_release_id: String,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub year: Option<i32>,
    pub composer: Option<String>,
    pub genre: Option<String>,
    pub artwork_url: Option<String>,
    pub auto_apply_release_fields: Vec<String>,
    pub review_release_fields: Vec<String>,
    pub tracks: Vec<TrackProposal>,
    pub penalties: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchEvaluation {
    pub outcome: MatchOutcome,
    pub distance: f64,
    pub effective_distance: f64,
    pub runner_up_distance: Option<f64>,
    pub vetoes: Vec<VetoReason>,
    pub proposal: Option<AlbumProposal>,
}

pub fn is_va_artist(value: &str) -> bool {
    let norm = value.trim().to_ascii_lowercase();
    matches!(norm.as_str(), "various artists" | "various" | "va" | "v.a.")
}

pub fn is_missing_track_artist(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return true;
    }
    let mut lower = trimmed.to_ascii_lowercase();
    for marker in ["(16_", "(24_", "(32_", "[pggb", "(pggb"] {
        if let Some(pos) = lower.find(marker) {
            lower = lower[..pos].trim().to_string();
        }
    }
    if lower.is_empty() {
        return true;
    }
    if matches!(
        lower.as_str(),
        "unknown"
            | "unknown artist"
            | "unknown album"
            | "unknown title"
            | "unknown performer"
            | "untitled"
            | "[untitled]"
            | "untitled album"
            | "none"
            | "n/a"
            | "na"
            | "null"
            | "undefined"
            | "blank"
            | "artist"
            | "album"
            | "various"
            | "various artists"
            | "va"
            | "v.a."
            | "v/a"
            | "untagged"
            | "0000"
    ) {
        return true;
    }
    if lower.chars().all(|c| c == '?') {
        return true;
    }
    if lower.chars().all(|c| c.is_ascii_digit() || c == '-' || c == ' ') {
        return true;
    }
    for prefix in [
        "track no.",
        "track no ",
        "track no",
        "track ",
        "track",
        "audiotrack ",
        "track_",
        "cd ",
        "disc ",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let digits = rest.trim();
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

pub fn is_placeholder_value(value: &str) -> bool {
    is_missing_track_artist(value)
}

pub fn is_defective_copied_artist(
    artist: &str,
    album_title: &str,
    folder_hint: Option<&str>,
) -> bool {
    if is_missing_track_artist(artist) || is_structural_bucket_name(artist) {
        return true;
    }
    let clean_artist = normalize_alnum_string(&clean_folder_album_title(artist).0);
    if clean_artist.is_empty() {
        return true;
    }
    let clean_album = normalize_alnum_string(&clean_folder_album_title(album_title).0);
    if !clean_album.is_empty() && clean_artist == clean_album {
        return true;
    }
    if let Some(folder) = folder_hint {
        let clean_folder = normalize_alnum_string(&clean_folder_album_title(folder).0);
        if !clean_folder.is_empty() && clean_artist == clean_folder {
            return true;
        }
    }
    false
}

fn fold_latin_char(ch: char) -> char {
    match ch {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        'š' | 'ś' | 'ŝ' | 'ş' => 's',
        'ř' | 'ŕ' | 'ŗ' => 'r',
        'ł' | 'ĺ' | 'ļ' | 'ľ' => 'l',
        'ď' | 'đ' => 'd',
        'ť' | 'ţ' | 'ŧ' => 't',
        _ => ch,
    }
}

fn normalize_alnum(input: &str) -> Vec<char> {
    input
        .to_lowercase()
        .chars()
        .map(fold_latin_char)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn levenshtein_chars(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

fn string_dist_basic(s1: &str, s2: &str) -> f64 {
    let a = normalize_alnum(s1);
    let b = normalize_alnum(s2);
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let max_len = a.len().max(b.len());
    levenshtein_chars(&a, &b) as f64 / max_len as f64
}

fn strip_paired_delimited(input: &str, open: char, close: char) -> String {
    let mut out = String::with_capacity(input.len());
    let mut depth = 0usize;
    for ch in input.chars() {
        if ch == open {
            depth += 1;
        } else if ch == close && depth > 0 {
            depth -= 1;
        } else if depth == 0 {
            out.push(ch);
        }
    }
    out
}

fn strip_ep_single_tag(input: &str) -> String {
    let mut s = input.to_string();
    for tag in ["[ep]", "(ep)", "[single]", "(single)"] {
        s = s.replace(tag, "");
    }
    let trimmed = s.trim_end();
    for suffix in [" - ep", " - single", " ep", " single"] {
        if let Some(prefix) = trimmed.strip_suffix(suffix) {
            return prefix.trim_end().to_string();
        }
    }
    s
}

pub(super) fn strip_soundtrack_tag(input: &str) -> String {
    let mut s = input.to_string();
    for tag in [
        "(original motion picture soundtrack)",
        "[original motion picture soundtrack]",
        "(original motion picture score)",
        "(original film soundtrack)",
        "(original soundtrack)",
        "(motion picture soundtrack)",
        "(soundtrack)",
        "[soundtrack]",
        "(ost)",
        "[ost]",
        "(original soundtrack recording)",
        "(music from the motion picture)",
        "(songs from the motion picture)",
    ] {
        if s.contains(tag) {
            s = s.replace(tag, "");
        }
    }
    let trimmed = s.trim_end();
    if let Some(prefix) = trimmed.strip_suffix(" - original motion picture soundtrack") {
        return prefix.trim_end().to_string();
    }
    trimmed.to_string()
}

fn find_trailing_from_work(input: &str) -> Option<(usize, String)> {
    let trimmed = input.trim_end();
    let (open, close) = if trimmed.ends_with(')') {
        ('(', ')')
    } else if trimmed.ends_with(']') {
        ('[', ']')
    } else {
        return None;
    };
    let open_idx = trimmed.rfind(open)?;
    let inner = trimmed[open_idx + open.len_utf8()..trimmed.len() - close.len_utf8()].trim();
    let lower_inner = inner.to_ascii_lowercase();
    let rest = lower_inner.strip_prefix("from ")?;
    let work_len = rest.len();
    let work = inner[inner.len() - work_len..]
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’'))
        .trim();
    if work.is_empty() {
        return None;
    }
    Some((open_idx, work.to_string()))
}

fn strip_from_work_tag(input: &str) -> String {
    if let Some((open_idx, _)) = find_trailing_from_work(input) {
        return input[..open_idx].trim_end().to_string();
    }
    input.to_string()
}

pub fn strip_self_referential_from_suffix(track_title: &str, album_title: &str) -> String {
    let Some((open_idx, work)) = find_trailing_from_work(track_title) else {
        return track_title.to_string();
    };
    let album_stem = clean_folder_album_title(album_title).0;
    if !album_stem.is_empty() && phonetic_string_dist(&work, &album_stem) <= 0.18 {
        let stripped = track_title[..open_idx].trim_end();
        if !stripped.is_empty() {
            return stripped.to_string();
        }
    }
    track_title.to_string()
}

fn strip_feat_suffix(input: &str) -> String {
    let lower = input;
    for marker in [" featuring ", " feat. ", " feat ", " ft. ", " ft "] {
        if let Some(idx) = lower.find(marker) {
            return input[..idx].to_string();
        }
    }
    for marker in ["(feat.", "(feat ", "(ft.", "(ft ", "(featuring ", "[feat.", "[feat ", "[ft."] {
        if let Some(idx) = lower.find(marker) {
            return input[..idx].to_string();
        }
    }
    input.to_string()
}

fn strip_part_suffix(input: &str) -> String {
    for marker in [", pt. ", ", pt ", ", part ", " pt. ", " part "] {
        if let Some(idx) = input.find(marker) {
            return input[..idx].to_string();
        }
    }
    input.to_string()
}

fn strip_rip_noise(input: &str) -> String {
    let mut s = input.to_string();
    for tag in [
        "[cd rip]",
        "(cd rip)",
        "[cd-rip]",
        "(cd-rip)",
        "[cdrip]",
        "(cdrip)",
        "[eac]",
        "(eac)",
        "[flac]",
        "(flac)",
        "[lossless]",
        "(lossless)",
        "[web]",
        "(web)",
        "[web-dl]",
        "(web-dl)",
        "[sacd]",
        "(sacd)",
        "[dsd]",
        "(dsd)",
        "[24bit]",
        "(24bit)",
        "[24-bit]",
        "(24-bit)",
        "[320kbps]",
        "(320kbps)",
        "[v0]",
        "(v0)",
    ] {
        if s.contains(tag) {
            s = s.replace(tag, "");
        }
    }
    let trimmed = s.trim_end();
    for suffix in [" - cd rip", " - cd-rip", " cd rip", " cd-rip"] {
        if let Some(prefix) = trimmed.strip_suffix(suffix) {
            return prefix.trim_end().to_string();
        }
    }
    trimmed.to_string()
}

fn run_string_dist_steps(s1: &str, s2: &str) -> (String, String, f64, f64) {
    let move_end_word = |mut s: String| -> String {
        for word in ["the", "a", "an"] {
            let suffix = format!(", {word}");
            if s.ends_with(&suffix) {
                let prefix_len = s.len() - suffix.len();
                s = format!("{word} {}", &s[..prefix_len]);
                break;
            }
        }
        s
    };

    let mut cur1 = move_end_word(s1.to_lowercase()).replace('&', "and");
    let mut cur2 = move_end_word(s2.to_lowercase()).replace('&', "and");

    let mut base_dist = string_dist_basic(&cur1, &cur2);
    let mut penalty = 0.0;

    let steps: Vec<(fn(&str) -> String, f64)> = vec![
        (|s| s.strip_prefix("the ").unwrap_or(s).to_string(), 0.1),
        (strip_ep_single_tag, 0.0),
        (strip_soundtrack_tag, 0.0),
        (strip_from_work_tag, 0.0),
        (strip_rip_noise, 0.05),
        (strip_feat_suffix, 0.1),
        (|s| strip_paired_delimited(s, '(', ')'), 0.3),
        (|s| strip_paired_delimited(s, '[', ']'), 0.3),
        (strip_part_suffix, 0.2),
    ];

    for (transform, weight) in steps {
        let next1 = transform(&cur1);
        let next2 = transform(&cur2);
        if next1 != cur1 || next2 != cur2 {
            let case_dist = string_dist_basic(&next1, &next2);
            let case_delta = (base_dist - case_dist).max(0.0);
            if case_delta > 0.0 {
                cur1 = next1;
                cur2 = next2;
                base_dist = case_dist;
                penalty += weight * case_delta;
            }
        }
    }

    (cur1, cur2, base_dist, penalty)
}

/// Port of Beets' `string_dist` (`beets/autotag/distance.py`), preserving Unicode letters.
pub fn string_dist(str1: Option<&str>, str2: Option<&str>) -> f64 {
    let (Some(s1), Some(s2)) = (str1, str2) else {
        return match (str1, str2) {
            (None, None) => 0.0,
            _ => 1.0,
        };
    };
    let (_, _, base_dist, penalty) = run_string_dist_steps(s1, s2);
    (base_dist + penalty).min(1.0)
}

/// Phonetic-aware string distance that preserves structural penalties (e.g. parentheticals/rip tags)
/// while collapsing Indic transliteration spelling variants on the stripped stems.
pub fn phonetic_text_dist(s1: &str, s2: &str) -> f64 {
    let (cur1, cur2, base_dist, penalty) = run_string_dist_steps(s1, s2);
    let exact = (base_dist + penalty).min(1.0);
    let phonetic_with_penalty = (phonetic_string_dist(&cur1, &cur2) + penalty).min(1.0);
    exact.min(phonetic_with_penalty)
}

#[derive(Clone, Debug, Default)]
pub struct Distance {
    penalties: BTreeMap<String, Vec<f64>>,
}

impl Distance {
    fn weight(key: &str) -> f64 {
        match key {
            "data_source" => 2.0,
            "artist" => 3.0,
            "album" => 3.0,
            "mediums" => 1.0,
            "year" => 1.0,
            "tracks" => 2.0,
            "missing_tracks" => 0.9,
            "unmatched_tracks" => 0.6,
            "track_title" => 3.0,
            "track_artist" => 2.0,
            "track_index" => 1.0,
            "track_length" => 2.0,
            "track_id" => 5.0,
            "medium" => 1.0,
            _ => 1.0,
        }
    }

    pub fn add(&mut self, key: &str, dist: f64) {
        self.penalties
            .entry(key.to_string())
            .or_default()
            .push(dist.clamp(0.0, 1.0));
    }

    pub fn add_expr(&mut self, key: &str, expr: bool) {
        self.add(key, if expr { 1.0 } else { 0.0 });
    }

    pub fn add_ratio(&mut self, key: &str, number1: f64, number2: f64) {
        if number2 <= 0.0 {
            self.add(key, 0.0);
        } else {
            let clamped = number1.clamp(0.0, number2);
            self.add(key, clamped / number2);
        }
    }

    pub fn add_string(&mut self, key: &str, s1: Option<&str>, s2: Option<&str>) {
        self.add(key, string_dist(s1, s2));
    }

    pub fn raw_distance(&self) -> f64 {
        self.penalties
            .iter()
            .map(|(k, vals)| vals.iter().sum::<f64>() * Self::weight(k))
            .sum()
    }

    pub fn max_distance(&self) -> f64 {
        self.penalties
            .iter()
            .map(|(k, vals)| vals.len() as f64 * Self::weight(k))
            .sum()
    }

    pub fn distance(&self) -> f64 {
        let max_d = self.max_distance();
        if max_d > 0.0 {
            self.raw_distance() / max_d
        } else {
            0.0
        }
    }

    pub fn penalty_breakdown(&self) -> BTreeMap<String, f64> {
        let max_d = self.max_distance();
        let mut out = BTreeMap::new();
        if max_d <= 0.0 {
            return out;
        }
        for (k, vals) in &self.penalties {
            let weighted = (vals.iter().sum::<f64>() * Self::weight(k)) / max_d;
            if weighted > 1e-6 {
                out.insert(k.clone(), (weighted * 10_000.0).round() / 10_000.0);
            }
        }
        out
    }
}

pub fn track_distance(
    local: &LocalTrack,
    cand: &CandidateTrack,
    incl_artist: bool,
) -> Distance {
    track_distance_with_mode(local, cand, incl_artist, false)
}

pub fn track_distance_with_mode(
    local: &LocalTrack,
    cand: &CandidateTrack,
    incl_artist: bool,
    folder_evidence_mode: bool,
) -> Distance {
    let mut d = Distance::default();
    let dur_diff = cand
        .duration_secs
        .filter(|&v| v > 0.0)
        .filter(|_| local.duration_secs > 0.0)
        .map(|cand_len| (local.duration_secs - cand_len).abs());
    if let Some(diff_abs) = dur_diff {
        let diff = diff_abs - TRACK_LENGTH_GRACE_SECS;
        d.add_ratio("track_length", diff, TRACK_LENGTH_MAX_SECS);
    }
    if !is_placeholder_value(&local.title) {
        if folder_evidence_mode {
            d.add(
                "track_title",
                filename_title_dist(&local.title, &cand.title, dur_diff),
            );
        } else {
            let mut td = phonetic_text_dist(&local.title, &cand.title);
            if td > 0.12 {
                if let Some((head, _)) = local.title.split_once(" - ") {
                    let head_trim = head.trim();
                    if head_trim.chars().count() >= 4 {
                        td = td.min(phonetic_text_dist(head_trim, &cand.title));
                    }
                }
            }
            d.add("track_title", td);
        }
    } else {
        // Placeholder track title cannot corroborate by title alone, penalize mildly if empty
        d.add("track_title", 0.0);
    }
    if incl_artist
        && !cand.artist.trim().is_empty()
        && !is_va_artist(&local.artist)
        && !is_placeholder_value(&local.artist)
    {
        if folder_evidence_mode {
            d.add(
                "track_artist",
                flexible_text_dist(&local.artist, &cand.artist)
                    .min(phonetic_text_dist(&local.artist, &cand.artist)),
            );
        } else {
            d.add("track_artist", phonetic_text_dist(&local.artist, &cand.artist));
        }
    }
    if cand.medium > 0 {
        if let Some(local_disc) = local.disc_number.filter(|&v| v > 0) {
            d.add_expr("medium", local_disc != cand.medium);
        }
    }
    if !folder_evidence_mode {
        if let (Some(ref l_id), Some(ref c_id)) = (&local.mb_recording_id, &cand.track_id) {
            if !l_id.trim().is_empty() && !c_id.trim().is_empty() {
                d.add_expr("track_id", l_id != c_id);
            }
        }
    }
    d
}

/// Exact Hungarian (Kuhn-Munkres) minimum-weight assignment for rectangular cost matrices.
fn hungarian_assign(costs: &[Vec<f64>]) -> Vec<Option<usize>> {
    let rows = costs.len();
    if rows == 0 {
        return Vec::new();
    }
    let cols = costs[0].len();
    if cols == 0 {
        return vec![None; rows];
    }
    let n = rows.max(cols);
    let mut a = vec![vec![0.0_f64; n + 1]; n + 1];
    for r in 0..n {
        for c in 0..n {
            a[r + 1][c + 1] = if r < rows && c < cols {
                costs[r][c]
            } else {
                1.0
            };
        }
    }

    let mut u = vec![0.0_f64; n + 1];
    let mut v = vec![0.0_f64; n + 1];
    let mut p = vec![0usize; n + 1];
    let mut way = vec![0usize; n + 1];

    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0usize;
        let mut minv = vec![f64::INFINITY; n + 1];
        let mut used = vec![false; n + 1];
        loop {
            used[j0] = true;
            let i0 = p[j0];
            let mut delta = f64::INFINITY;
            let mut j1 = 0usize;
            for j in 1..=n {
                if !used[j] {
                    let cur = a[i0][j] - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=n {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }

    let mut result = vec![None; rows];
    for j in 1..=n {
        if p[j] >= 1 && p[j] <= rows && j <= cols {
            result[p[j] - 1] = Some(j - 1);
        }
    }
    result
}

pub fn assign_tracks(
    local_tracks: &[LocalTrack],
    cand_tracks: &[CandidateTrack],
    incl_artist: bool,
) -> (Vec<(usize, usize, Distance)>, Vec<usize>, Vec<usize>) {
    assign_tracks_with_mode(local_tracks, cand_tracks, incl_artist, false)
}

pub fn assign_tracks_with_mode(
    local_tracks: &[LocalTrack],
    cand_tracks: &[CandidateTrack],
    incl_artist: bool,
    folder_evidence_mode: bool,
) -> (Vec<(usize, usize, Distance)>, Vec<usize>, Vec<usize>) {
    if local_tracks.is_empty() || cand_tracks.is_empty() {
        return (
            Vec::new(),
            (0..local_tracks.len()).collect(),
            (0..cand_tracks.len()).collect(),
        );
    }
    let costs: Vec<Vec<f64>> = local_tracks
        .iter()
        .map(|lt| {
            cand_tracks
                .iter()
                .map(|ct| track_distance_with_mode(lt, ct, incl_artist, folder_evidence_mode).distance())
                .collect()
        })
        .collect();
    let assigned = hungarian_assign(&costs);
    let mut pairs = Vec::new();
    let mut extra_local = Vec::new();
    let mut used_cand = HashSet::new();
    for (li, opt_ci) in assigned.into_iter().enumerate() {
        if let Some(ci) = opt_ci {
            used_cand.insert(ci);
            let td = track_distance_with_mode(&local_tracks[li], &cand_tracks[ci], incl_artist, folder_evidence_mode);
            pairs.push((li, ci, td));
        } else {
            extra_local.push(li);
        }
    }
    let extra_cand: Vec<usize> = (0..cand_tracks.len())
        .filter(|ci| !used_cand.contains(ci))
        .collect();
    (pairs, extra_local, extra_cand)
}

fn data_source_penalty(provider: &str) -> f64 {
    match provider {
        "musicbrainz" => 0.0,
        "apple_music" => 0.35,
        _ => 0.5,
    }
}

fn compute_album_distance_pair(
    local: &LocalAlbum,
    cand: &CandidateAlbum,
    pairs: &[(usize, usize, Distance)],
    unmatched_local_count: usize,
) -> (Distance, Distance) {
    let mut strict = Distance::default();
    let mut relaxed = Distance::default();

    if !cand.is_va && !is_defective_copied_artist(&local.artist, &local.title, None) {
        let sd = if local.folder_evidence_mode {
            let d1 = flexible_text_dist(&local.artist, &cand.artist)
                .min(phonetic_text_dist(&local.artist, &cand.artist));
            let d2 = local
                .raw_artist_alias
                .as_deref()
                .filter(|a| !is_defective_copied_artist(a, &local.title, None))
                .map(|a| {
                    flexible_text_dist(a, &cand.artist)
                        .min(phonetic_text_dist(a, &cand.artist))
                })
                .unwrap_or(1.0);
            d1.min(d2)
        } else {
            phonetic_text_dist(&local.artist, &cand.artist)
        };
        strict.add("artist", sd);
        relaxed.add("artist", sd);
    }

    if !is_placeholder_value(&local.title) {
        let mut sd = if local.folder_evidence_mode {
            flexible_text_dist(&local.title, &cand.album)
                .min(phonetic_text_dist(&local.title, &cand.album))
        } else {
            phonetic_text_dist(&local.title, &cand.album)
        };
        if let Some(ref lang_hint) = local.language_hint {
            if has_conflicting_language_marker(&cand.album, lang_hint) {
                sd = (sd + 0.45).min(1.0);
            }
        }
        strict.add("album", sd);
        relaxed.add("album", sd);
    }

    if local.discs_total > 0 && cand.mediums > 0 {
        let diff = (local.discs_total as i32 - cand.mediums as i32).unsigned_abs();
        if diff == 0 {
            strict.add("mediums", 0.0);
            relaxed.add("mediums", 0.0);
        } else {
            for _ in 0..diff {
                strict.add("mediums", 1.0);
                relaxed.add("mediums", 1.0);
            }
        }
    }

    if let (Some(ly), Some(cy)) = (local.year.filter(|&y| y >= 1889), cand.year) {
        let hit = ly == cy || Some(ly) == cand.original_year;
        let y_pen = if hit {
            0.0
        } else if let Some(orig) = cand.original_year {
            let max_span = (2026 - orig).abs().max(1) as f64;
            ((ly - cy).abs() as f64 / max_span).clamp(0.0, 1.0)
        } else {
            1.0
        };
        strict.add("year", y_pen);
        relaxed.add("year", y_pen);
    }

    for (_, _, td) in pairs {
        let d = td.distance();
        strict.add("tracks", d);
        relaxed.add("tracks", d);
    }

    let missing_count = cand.tracks.len().saturating_sub(pairs.len());
    for _ in 0..missing_count {
        strict.add("missing_tracks", 1.0);
        relaxed.add("missing_tracks", 1.0);
    }

    for _ in 0..unmatched_local_count {
        strict.add("unmatched_tracks", 1.0);
        relaxed.add("unmatched_tracks", 1.0);
    }

    let ds_pen = data_source_penalty(&cand.provider);
    strict.add("data_source", ds_pen);
    relaxed.add("data_source", ds_pen);

    (strict, relaxed)
}

pub(super) fn has_multi_soundtrack_cues(local: &LocalAlbum) -> bool {
    let orig_albums: HashSet<String> = local
        .tracks
        .iter()
        .filter_map(|t| t.original_album.as_deref())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if orig_albums.len() > 1 {
        return true;
    }
    let title = local.title.trim();
    if title.contains(" / ") && title.split(" / ").filter(|p| !p.trim().is_empty()).count() >= 2 {
        return true;
    }
    false
}

fn has_strong_track_corroboration(
    local: &LocalAlbum,
    cand: &CandidateAlbum,
    pairs: &[(usize, usize, Distance)],
) -> bool {
    if pairs.is_empty() || pairs.len() != local.tracks.len() || pairs.len() != cand.tracks.len() {
        return false;
    }
    let avg_td = pairs.iter().map(|(_, _, td)| td.distance()).sum::<f64>() / pairs.len() as f64;
    let non_placeholder_titles = pairs
        .iter()
        .filter(|(li, _, _)| !is_placeholder_value(&local.tracks[*li].title))
        .count();
    let mut duration_checks = 0usize;
    let mut duration_close = 0usize;
    for (li, ci, _) in pairs {
        if let Some(cd) = cand.tracks[*ci].duration_secs.filter(|&d| d > 0.0) {
            let ld = local.tracks[*li].duration_secs;
            if ld > 0.0 {
                duration_checks += 1;
                if (ld - cd).abs() <= 5.0 {
                    duration_close += 1;
                }
            }
        }
    }
    if pairs.len() >= 2 {
        return avg_td <= 0.12 && (non_placeholder_titles >= 2 || duration_close == pairs.len());
    }
    non_placeholder_titles == 1 && duration_checks == 1 && duration_close == 1 && avg_td <= 0.12
}

fn same_work_lyricist_variant(a: &CandidateAlbum, b: &CandidateAlbum) -> bool {
    let stem_a = clean_folder_album_stem(&a.album);
    let stem_b = clean_folder_album_stem(&b.album);
    if stem_a.is_empty() || stem_a != stem_b || a.tracks.len() != b.tracks.len() || a.tracks.is_empty() {
        return false;
    }
    let art_a = normalize_alnum_string(&a.artist);
    let art_b = normalize_alnum_string(&b.artist);
    if art_a.len() < 4 || art_b.len() < 4 || art_a == art_b {
        return false;
    }
    if !(art_b.starts_with(&art_a) || art_a.starts_with(&art_b)) {
        return false;
    }
    let mut ta: Vec<(String, Option<f64>)> = a
        .tracks
        .iter()
        .map(|t| (normalize_alnum_string(&strip_from_work_tag(&t.title.to_lowercase())), t.duration_secs))
        .collect();
    let mut tb: Vec<(String, Option<f64>)> = b
        .tracks
        .iter()
        .map(|t| (normalize_alnum_string(&strip_from_work_tag(&t.title.to_lowercase())), t.duration_secs))
        .collect();
    ta.sort_by(|x, y| x.0.cmp(&y.0));
    tb.sort_by(|x, y| x.0.cmp(&y.0));
    ta.iter().zip(tb.iter()).all(|((_, da), (_, db))| match (da, db) {
        (Some(xa), Some(xb)) if *xa > 0.0 && *xb > 0.0 => (xa - xb).abs() <= 3.0,
        _ => false,
    })
}

struct ScoredCandidate<'a> {
    cand: &'a CandidateAlbum,
    pairs: Vec<(usize, usize, Distance)>,
    strict_dist: Distance,
    relaxed_dist: Distance,
}

pub fn evaluate_album_candidates(
    local: &LocalAlbum,
    candidates: &[CandidateAlbum],
) -> MatchEvaluation {
    if candidates.is_empty() || local.tracks.is_empty() {
        return MatchEvaluation {
            outcome: MatchOutcome::NoMatch,
            distance: 1.0,
            effective_distance: 1.0,
            runner_up_distance: None,
            vetoes: Vec::new(),
            proposal: None,
        };
    }

    let mut scored: Vec<ScoredCandidate<'_>> = candidates
        .iter()
        .filter(|c| !c.tracks.is_empty())
        .map(|cand| {
            let (pairs, extra_local, _) = assign_tracks_with_mode(
                &local.tracks,
                &cand.tracks,
                cand.is_va,
                local.folder_evidence_mode,
            );
            let (strict_dist, relaxed_dist) =
                compute_album_distance_pair(local, cand, &pairs, extra_local.len());
            ScoredCandidate {
                cand,
                pairs,
                strict_dist,
                relaxed_dist,
            }
        })
        .collect();

    if scored.is_empty() {
        return MatchEvaluation {
            outcome: MatchOutcome::NoMatch,
            distance: 1.0,
            effective_distance: 1.0,
            runner_up_distance: None,
            vetoes: Vec::new(),
            proposal: None,
        };
    }

    scored.sort_by(|a, b| {
        let ra = a.relaxed_dist.distance();
        let rb = b.relaxed_dist.distance();
        if (ra - rb).abs() <= 0.015 && same_work_lyricist_variant(a.cand, b.cand) {
            let a_has_amp = a.cand.artist.contains('&');
            let b_has_amp = b.cand.artist.contains('&');
            if a_has_amp != b_has_amp {
                return a_has_amp.cmp(&b_has_amp);
            }
            let len_ord = a.cand.artist.len().cmp(&b.cand.artist.len());
            if len_ord != std::cmp::Ordering::Equal {
                return len_ord;
            }
        }
        ra.partial_cmp(&rb)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                a.strict_dist
                    .distance()
                    .partial_cmp(&b.strict_dist.distance())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    let best = &scored[0];
    let strict_d = best.strict_dist.distance();
    let relaxed_d = best.relaxed_dist.distance();
    let runner_up = scored.get(1);
    let runner_up_distance = runner_up.map(|r| r.relaxed_dist.distance());

    let local_is_va_or_comp =
        local.is_compilation || is_va_artist(&local.artist) || has_multi_soundtrack_cues(local);

    let mut vetoes = Vec::new();

    // Veto 1: Track count mismatch
    if local.tracks.len() != best.cand.tracks.len() || best.pairs.len() != local.tracks.len() {
        vetoes.push(VetoReason {
            code: VetoCode::TrackCountMismatch,
            message: format!(
                "Track count mismatch (local {} vs candidate {})",
                local.tracks.len(),
                best.cand.tracks.len()
            ),
        });
    }

    // Veto 2: Duration mismatch
    let mut max_dur_diff = 0.0_f64;
    let mut outside_grace = 0usize;
    let mut checked_dur = 0usize;
    for &(li, ci, _) in &best.pairs {
        let ld = local.tracks[li].duration_secs;
        if let Some(cd) = best.cand.tracks[ci].duration_secs.filter(|&d| d > 0.0) {
            if ld > 0.0 {
                checked_dur += 1;
                let diff = (ld - cd).abs();
                max_dur_diff = max_dur_diff.max(diff);
                if diff > TRACK_LENGTH_GRACE_SECS {
                    outside_grace += 1;
                }
            }
        }
    }
    if max_dur_diff > TRACK_LENGTH_HARD_VETO_SECS
        || (checked_dur > 0 && (outside_grace as f64 / checked_dur as f64) > 0.25)
    {
        vetoes.push(VetoReason {
            code: VetoCode::DurationMismatch,
            message: format!(
                "Track duration drift exceeds safety bounds (max diff {:.1}s, {}/{} outside 10s grace)",
                max_dur_diff, outside_grace, checked_dur
            ),
        });
    }

    // Veto 3: Ambiguous runner-up
    let has_missing_release_fields = local.folder_evidence_mode
        || is_placeholder_value(&local.title)
        || is_placeholder_value(&local.artist);
    let gap_thresh = if has_missing_release_fields {
        RELAXED_RUNNER_UP_GAP
    } else {
        STRICT_RUNNER_UP_GAP
    };
    if let Some(ru) = runner_up {
        let gap = ru.relaxed_dist.distance() - relaxed_d;
        let same_album_edition = clean_folder_album_stem(&best.cand.album)
            == clean_folder_album_stem(&ru.cand.album)
            || (local.folder_evidence_mode
                && flexible_text_dist(&best.cand.album, &ru.cand.album) <= 0.22);
        let conflicting_identity = !same_album_edition
            && (string_dist(Some(&best.cand.album), Some(&ru.cand.album)) > 0.08
                || string_dist(Some(&best.cand.artist), Some(&ru.cand.artist)) > 0.08);
        if gap < gap_thresh && conflicting_identity {
            vetoes.push(VetoReason {
                code: VetoCode::AmbiguousRunnerUp,
                message: format!(
                    "Runner-up candidate '{}-{}' is too close (gap {:.3} < {:.2})",
                    ru.cand.artist, ru.cand.album, gap, gap_thresh
                ),
            });
        }
    }

    // Veto 4: Compilation / VA / Multi-soundtrack flip
    if (local_is_va_or_comp != best.cand.is_va) || has_multi_soundtrack_cues(local) {
        vetoes.push(VetoReason {
            code: VetoCode::CompilationOrVaFlip,
            message: "Refusing automatic change across Compilation / Various Artists / multi-soundtrack boundary".into(),
        });
    }

    // Veto 5: Destructive empty/placeholder replacement
    let mut destructive = false;
    if !is_placeholder_value(&local.title) && is_placeholder_value(&best.cand.album) {
        destructive = true;
    }
    if !is_placeholder_value(&local.artist) && is_placeholder_value(&best.cand.artist) {
        destructive = true;
    }
    for &(li, ci, _) in &best.pairs {
        let ct = &best.cand.tracks[ci];
        let is_uncredited_skip = ct.artist.trim().is_empty()
            && matches!(
                ct.artist_provenance,
                CreditProvenance::ReleaseInferred | CreditProvenance::Missing
            );
        if !is_uncredited_skip
            && !is_placeholder_value(&local.tracks[li].artist)
            && is_placeholder_value(&ct.artist)
        {
            destructive = true;
            break;
        }
    }
    if destructive {
        vetoes.push(VetoReason {
            code: VetoCode::DestructiveOrEmptyReplacement,
            message: "Candidate would replace a populated tag with an empty or placeholder value".into(),
        });
    }

    // Veto 6: Severe text divergence on populated album / album artist without strong track proof
    let avg_track_dist = if best.pairs.is_empty() {
        1.0
    } else {
        best.pairs.iter().map(|(_, _, td)| td.distance()).sum::<f64>() / best.pairs.len() as f64
    };
    let album_div = if !is_placeholder_value(&local.title) {
        if local.folder_evidence_mode {
            flexible_text_dist(&local.title, &best.cand.album)
                .min(phonetic_text_dist(&local.title, &best.cand.album))
        } else {
            phonetic_text_dist(&local.title, &best.cand.album)
        }
    } else {
        0.0
    };
    let artist_div = if !is_defective_copied_artist(&local.artist, &local.title, None) && !best.cand.is_va {
        if local.folder_evidence_mode {
            let d1 = flexible_text_dist(&local.artist, &best.cand.artist)
                .min(phonetic_text_dist(&local.artist, &best.cand.artist));
            let d2 = local
                .raw_artist_alias
                .as_deref()
                .filter(|a| !is_defective_copied_artist(a, &local.title, None))
                .map(|a| {
                    flexible_text_dist(a, &best.cand.artist)
                        .min(phonetic_text_dist(a, &best.cand.artist))
                })
                .unwrap_or(1.0);
            d1.min(d2)
        } else {
            phonetic_text_dist(&local.artist, &best.cand.artist)
        }
    } else {
        0.0
    };
    let strongly_corroborated = local.tracks.len() >= 3 && avg_track_dist <= 0.08 && max_dur_diff <= 5.0;
    let folder_corroborated = local.folder_evidence_mode
        && best.pairs.len() == local.tracks.len()
        && avg_track_dist <= 0.14
        && max_dur_diff <= TRACK_LENGTH_GRACE_SECS;
    if (album_div > 0.50 || artist_div > 0.50) && !strongly_corroborated && !folder_corroborated {
        vetoes.push(VetoReason {
            code: VetoCode::SevereTextDivergence,
            message: format!(
                "Candidate diverges sharply from existing tags (album {:.2}, artist {:.2})",
                album_div, artist_div
            ),
        });
    }

    // Veto 7: User action history lock
    if local.album_locked {
        vetoes.push(VetoReason {
            code: VetoCode::UserHistoryLocked,
            message: "Album has explicit user edit/revert history locking automated updates".into(),
        });
    }

    let corroborates_missing = has_strong_track_corroboration(local, best.cand, &best.pairs);
    let has_blocking_release_veto = vetoes.iter().any(|v| {
        matches!(
            v.code,
            VetoCode::CompilationOrVaFlip
                | VetoCode::DestructiveOrEmptyReplacement
                | VetoCode::UserHistoryLocked
                | VetoCode::SevereTextDivergence
        )
    });
    let folder_release_corroborated = local.folder_evidence_mode
        && !has_blocking_release_veto
        && !best.pairs.is_empty()
        && !is_placeholder_value(&local.title)
        && flexible_text_dist(&local.title, &best.cand.album)
            .min(phonetic_text_dist(&local.title, &best.cand.album))
            <= 0.25
        && avg_track_dist <= 0.22
        && relaxed_d <= 0.32;

    let all_pairs_dur_tight = !best.pairs.is_empty()
        && best.pairs.iter().all(|&(li, ci, _)| {
            let ld = local.tracks[li].duration_secs;
            best.cand.tracks[ci]
                .duration_secs
                .is_some_and(|cd| ld > 0.0 && cd > 0.0 && (ld - cd).abs() <= 4.0)
        });
    let has_subset_veto_only = !vetoes.iter().any(|v| {
        matches!(
            v.code,
            VetoCode::DurationMismatch
                | VetoCode::AmbiguousRunnerUp
                | VetoCode::CompilationOrVaFlip
                | VetoCode::DestructiveOrEmptyReplacement
                | VetoCode::UserHistoryLocked
                | VetoCode::SevereTextDivergence
        )
    });
    let subset_corroborated = !local.album_locked
        && !has_blocking_release_veto
        && has_subset_veto_only
        && vetoes.iter().any(|v| v.code == VetoCode::TrackCountMismatch)
        && best.pairs.len() >= 3
        && !is_placeholder_value(&local.title)
        && album_div <= 0.10
        && avg_track_dist <= 0.08
        && all_pairs_dur_tight
        && (best.pairs.len() == local.tracks.len()
            || (local.tracks.len().saturating_sub(best.pairs.len()) <= 2
                && best.pairs.len() * 5 >= local.tracks.len() * 4));
    let va_soundtrack_backfill = !local.album_locked
        && best.cand.is_va
        && !local_is_va_or_comp
        && has_soundtrack_title_cue(&best.cand.album)
        && best.pairs.len() == local.tracks.len()
        && best.pairs.len() >= 3
        && !is_placeholder_value(&local.title)
        && album_div <= 0.10
        && avg_track_dist <= 0.08
        && max_dur_diff <= 4.0
        && all_pairs_dur_tight
        && !vetoes.iter().any(|v| {
            matches!(
                v.code,
                VetoCode::DurationMismatch
                    | VetoCode::AmbiguousRunnerUp
                    | VetoCode::DestructiveOrEmptyReplacement
                    | VetoCode::UserHistoryLocked
                    | VetoCode::SevereTextDivergence
            )
        });
    let missing_release_backfill_ok =
        (vetoes.is_empty() && relaxed_d <= RELAXED_MISSING_THRESHOLD && corroborates_missing)
            || folder_release_corroborated
            || subset_corroborated
            || va_soundtrack_backfill;

    // Evaluate per-field decisions with asymmetric thresholds
    let mut auto_apply_release_fields = Vec::new();
    let mut review_release_fields = Vec::new();

    let eval_release_field = |field_key: &str,
                              local_val: &str,
                              cand_val: &str,
                              auto_fields: &mut Vec<String>,
                              rev_fields: &mut Vec<String>| {
        if cand_val.trim().is_empty() || is_placeholder_value(cand_val) {
            return;
        }
        if !local.folder_evidence_mode && local_val.trim() == cand_val.trim() {
            return;
        }
        if local.locked_release_fields.contains(field_key) || local.album_locked {
            return;
        }
        if va_soundtrack_backfill && field_key == "album_artist" {
            rev_fields.push(field_key.to_string());
            return;
        }
        let is_missing = if field_key == "album_artist" {
            is_defective_copied_artist(local_val, &local.title, None) || local.folder_evidence_mode
        } else {
            is_placeholder_value(local_val) || local.folder_evidence_mode
        };
        let eligible = if is_missing {
            if subset_corroborated && field_key == "album" && !is_placeholder_value(local_val) {
                false
            } else if va_soundtrack_backfill && field_key == "album" && !is_placeholder_value(local_val) && !local.folder_evidence_mode {
                false
            } else {
                missing_release_backfill_ok
            }
        } else {
            vetoes.is_empty() && strict_d <= STRICT_OVERWRITE_THRESHOLD
        };
        if eligible {
            auto_fields.push(field_key.to_string());
        } else {
            rev_fields.push(field_key.to_string());
        }
    };

    eval_release_field(
        "album",
        &local.title,
        &best.cand.album,
        &mut auto_apply_release_fields,
        &mut review_release_fields,
    );
    eval_release_field(
        "album_artist",
        &local.artist,
        &best.cand.artist,
        &mut auto_apply_release_fields,
        &mut review_release_fields,
    );

    if let Some(cy) = best.cand.year.or(best.cand.original_year) {
        if (local.year.unwrap_or(0) < 1889 || local.folder_evidence_mode)
            && !local.locked_release_fields.contains("year")
            && !local.album_locked
        {
            if missing_release_backfill_ok {
                auto_apply_release_fields.push("year".to_string());
            } else {
                review_release_fields.push("year".to_string());
            }
        }
        let _ = cy;
    }
    if best.cand.composer.as_deref().is_some_and(|s| !s.trim().is_empty())
        && !local.locked_release_fields.contains("composer")
        && !local.album_locked
    {
        if missing_release_backfill_ok && !local.has_composer {
            auto_apply_release_fields.push("composer".to_string());
        } else if local.folder_evidence_mode {
            review_release_fields.push("composer".to_string());
        }
    }
    if best.cand.genre.as_deref().is_some_and(|s| !s.trim().is_empty())
        && !local.locked_release_fields.contains("genre")
        && !local.album_locked
    {
        if missing_release_backfill_ok && !local.has_genre {
            auto_apply_release_fields.push("genre".to_string());
        } else if local.folder_evidence_mode {
            review_release_fields.push("genre".to_string());
        }
    }

    let norm_release_artist = crate::db::DbOperations::normalize_artist_alias(&best.cand.artist);
    let cand_has_distinct_track_vocalists = best.cand.tracks.iter().any(|ct| {
        matches!(
            ct.artist_provenance,
            CreditProvenance::ExplicitTrack | CreditProvenance::ExplicitRecording
        ) && !is_missing_track_artist(&ct.artist)
            && crate::db::DbOperations::normalize_artist_alias(&ct.artist) != norm_release_artist
    });
    let has_soundtrack_or_va_cues = local.is_compilation
        || best.cand.is_va
        || has_multi_soundtrack_cues(local)
        || cand_has_distinct_track_vocalists
        || is_va_artist(&local.artist);

    let mut track_proposals = Vec::with_capacity(best.pairs.len());
    let mut any_track_auto = false;
    let mut any_track_review = false;

    for &(li, ci, ref td) in &best.pairs {
        let lt = &local.tracks[li];
        let ct = &best.cand.tracks[ci];
        let mut auto_fields = Vec::new();
        let mut rev_fields = Vec::new();
        let mut proposed_artist: Option<String> = None;
        let mut review_reason: Option<String> = None;

        let local_artist_defective =
            is_defective_copied_artist(&lt.artist, &local.title, None);
        if matches!(
            ct.artist_provenance,
            CreditProvenance::ReleaseInferred | CreditProvenance::Missing
        ) || is_missing_track_artist(&ct.artist)
        {
            if local_artist_defective
                && ct.artist_provenance == CreditProvenance::ReleaseInferred
            {
                review_reason = Some("provider_credit_release_inferred".to_string());
            }
        } else if (ct.artist_provenance == CreditProvenance::ExplicitSameAsRelease
            && has_soundtrack_or_va_cues) || (best.cand.provider == "apple_music" && super::soundtrack::singer_risk(local, lt, &ct.artist))
        {
            if (local.folder_evidence_mode || lt.artist.trim() != ct.artist.trim())
                && !lt.locked_fields.contains("track_artist")
                && !local.album_locked
            {
                rev_fields.push("track_artist".to_string());
                proposed_artist = Some(ct.artist.clone());
                review_reason = Some("soundtrack_composer_as_track_artist_suspect".to_string());
                any_track_review = true;
            }
        } else if (local.folder_evidence_mode || lt.artist.trim() != ct.artist.trim())
            && !lt.locked_fields.contains("track_artist")
            && !local.album_locked
        {
            proposed_artist = Some(ct.artist.clone());
            let is_missing = local_artist_defective || local.folder_evidence_mode;
            let folder_track_ok = local.folder_evidence_mode
                && folder_release_corroborated
                && avg_track_dist <= 0.14;
            let eligible = if is_missing {
                (relaxed_d <= RELAXED_MISSING_THRESHOLD && corroborates_missing)
                    || folder_track_ok
            } else {
                strict_d <= STRICT_OVERWRITE_THRESHOLD
            };
            if vetoes.is_empty() && eligible {
                auto_fields.push("track_artist".to_string());
                any_track_auto = true;
            } else if (subset_corroborated || va_soundtrack_backfill) && local_artist_defective {
                auto_fields.push("track_artist".to_string());
                any_track_auto = true;
            } else if !has_blocking_release_veto && local_artist_defective {
                let dur_diff_opt = ct
                    .duration_secs
                    .filter(|&d| d > 0.0 && lt.duration_secs > 0.0)
                    .map(|cd| (lt.duration_secs - cd).abs());
                let title_dist = if local.folder_evidence_mode {
                    filename_title_dist(&lt.title, &ct.title, dur_diff_opt)
                } else {
                    phonetic_text_dist(&lt.title, &ct.title)
                };
                let title_thresh = if local.folder_evidence_mode { 0.10 } else { 0.08 };
                let title_ok = !is_placeholder_value(&lt.title) && title_dist <= title_thresh;

                let mbid_exact = lt
                    .mb_recording_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_some_and(|id| {
                        ct.track_id
                            .as_deref()
                            .is_some_and(|cid| cid.eq_ignore_ascii_case(id))
                    });
                let album_ok =
                    (!is_placeholder_value(&local.title) && album_div <= 0.18) || mbid_exact;

                let both_dur = lt.duration_secs > 0.0 && ct.duration_secs.unwrap_or(0.0) > 0.0;
                let dur_diff = if both_dur {
                    (lt.duration_secs - ct.duration_secs.unwrap()).abs()
                } else {
                    f64::INFINITY
                };
                let duration_ok = both_dur && dur_diff <= 4.0;

                let has_duplicate_sibling = !is_placeholder_value(&lt.title)
                    && (local.tracks.iter().enumerate().any(|(idx, other)| {
                        idx != li && flexible_text_dist(&lt.title, &other.title) <= 0.15
                    }) || best.cand.tracks.iter().enumerate().any(|(idx, other)| {
                        idx != ci && flexible_text_dist(&lt.title, &other.title) <= 0.15
                    }));

                let runner_up_disagrees = runner_up
                    .filter(|ru| (ru.relaxed_dist.distance() - relaxed_d) < 0.15)
                    .filter(|ru| !same_work_lyricist_variant(best.cand, ru.cand))
                    .and_then(|ru| {
                        ru.pairs
                            .iter()
                            .find(|&&(r_li, _, _)| r_li == li)
                            .map(|&(_, r_ci, _)| &ru.cand.tracks[r_ci])
                    })
                    .is_some_and(|ru_ct| {
                        is_missing_track_artist(&ru_ct.artist)
                            || crate::db::DbOperations::normalize_artist_alias(&ct.artist)
                                != crate::db::DbOperations::normalize_artist_alias(&ru_ct.artist)
                    });

                if title_ok
                    && album_ok
                    && duration_ok
                    && !has_duplicate_sibling
                    && !runner_up_disagrees
                {
                    auto_fields.push("track_artist".to_string());
                    any_track_auto = true;
                } else {
                    if both_dur && dur_diff > 4.0 {
                        review_reason = Some("duration_drift".to_string());
                    } else if has_duplicate_sibling {
                        review_reason = Some("duplicate_title_on_release".to_string());
                    } else if runner_up_disagrees {
                        review_reason = Some("ambiguous_runner_up_track_artist".to_string());
                    }
                    rev_fields.push("track_artist".to_string());
                    any_track_review = true;
                }
            } else {
                rev_fields.push("track_artist".to_string());
                any_track_review = true;
            }
        }

        let cleaned_cand_title = strip_self_referential_from_suffix(&ct.title, &best.cand.album);
        let local_title_missing = is_placeholder_value(&lt.title)
            || local.placeholder_title_track_ids.contains(&lt.track_id);
        // Track title is auto-filled when currently empty/placeholder or in folder_evidence_mode (where local title came from filename, not trusted tags)
        if !cleaned_cand_title.trim().is_empty()
            && !is_placeholder_value(&cleaned_cand_title)
            && (local_title_missing || local.folder_evidence_mode)
            && (local.folder_evidence_mode || local_title_missing || lt.title.trim() != cleaned_cand_title.trim())
            && !lt.locked_fields.contains("track_title")
            && !local.album_locked
        {
            let folder_title_ok = local.folder_evidence_mode
                && folder_release_corroborated
                && avg_track_dist <= 0.14;
            if (vetoes.is_empty()
                && ((relaxed_d <= RELAXED_MISSING_THRESHOLD && corroborates_missing)
                    || folder_title_ok))
                || (subset_corroborated && local_title_missing)
            {
                auto_fields.push("track_title".to_string());
                any_track_auto = true;
            } else {
                rev_fields.push("track_title".to_string());
                any_track_review = true;
            }
        }

        track_proposals.push(TrackProposal {
            lyricist:None,
            local_track_id: lt.track_id.clone(),
            candidate_title: cleaned_cand_title.clone(),
            candidate_artist: ct.artist.clone(),
            proposed_title: (local.folder_evidence_mode
                || local_title_missing
                || lt.title.trim() != cleaned_cand_title.trim())
                .then_some(cleaned_cand_title),
            proposed_artist,
            track_distance: (td.distance() * 10_000.0).round() / 10_000.0,
            auto_apply_fields: auto_fields,
            review_fields: rev_fields,
            matched_recording_id: ct.track_id.clone(),
            artist_provenance: ct.artist_provenance,
            inferred_release_artist: ct.inferred_release_artist.clone(),
            structured_credits: ct.structured_credits.clone(),
            review_reason,
        });
    }

    let effective_review_threshold = if local.folder_evidence_mode
        && !is_placeholder_value(&local.title)
        && flexible_text_dist(&local.title, &best.cand.album) <= 0.25
        && !best.pairs.is_empty()
    {
        0.36
    } else {
        REVIEW_THRESHOLD
    };
    let in_review_band = relaxed_d <= effective_review_threshold
        || strict_d <= effective_review_threshold
        || !vetoes.is_empty();
    let has_auto_changes = !auto_apply_release_fields.is_empty() || any_track_auto;
    let has_review_changes = !review_release_fields.is_empty() || any_track_review;

    let outcome = if relaxed_d > effective_review_threshold
        && strict_d > effective_review_threshold
        && vetoes.iter().all(|v| v.code != VetoCode::UserHistoryLocked)
        && !has_auto_changes
    {
        MatchOutcome::NoMatch
    } else if has_review_changes || (!vetoes.is_empty() && (in_review_band || has_auto_changes)) {
        // Note: if `has_auto_changes` is also true (e.g., empty fields fixed while overwrite fields wait for review),
        // the worker applies `auto_apply_*` fields AND marks album `needs_review` so the user can approve overwrite fields.
        MatchOutcome::NeedsReview
    } else if vetoes.is_empty() && (has_auto_changes || strict_d <= STRICT_OVERWRITE_THRESHOLD || (relaxed_d <= RELAXED_MISSING_THRESHOLD && corroborates_missing)) {
        MatchOutcome::AutoApply
    } else {
        MatchOutcome::NoMatch
    };

    let proposal = if matches!(outcome, MatchOutcome::AutoApply | MatchOutcome::NeedsReview) {
        Some(AlbumProposal {
            provider: best.cand.provider.clone(),
            external_release_id: best.cand.external_release_id.clone(),
            album: Some(best.cand.album.clone()),
            album_artist: Some(best.cand.artist.clone()),
            year: best.cand.year.or(best.cand.original_year),
            composer: best.cand.composer.clone(),
            genre: best.cand.genre.clone(),
            artwork_url: best.cand.artwork_url.clone(),
            auto_apply_release_fields,
            review_release_fields,
            tracks: track_proposals,
            penalties: best.strict_dist.penalty_breakdown(),
        })
    } else {
        None
    };

    MatchEvaluation {
        outcome,
        distance: (strict_d * 10_000.0).round() / 10_000.0,
        effective_distance: (relaxed_d * 10_000.0).round() / 10_000.0,
        runner_up_distance: runner_up_distance.map(|d| (d * 10_000.0).round() / 10_000.0),
        vetoes,
        proposal,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackResolutionOutcome {
    ResolvedAuto,
    NeedsReview,
    NoMatch,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackResolutionDecision {
    pub outcome: TrackResolutionOutcome,
    pub resolution_route: String,
    pub reason_code: Option<String>,
    pub provider: Option<String>,
    pub matched_recording_id: Option<String>,
    pub proposed_artist: Option<String>,
    pub artist_provenance: CreditProvenance,
    pub structured_credits: Vec<StructuredArtistCredit>,
    pub confidence: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wikimedia_credit: Option<super::wikimedia::SoundtrackCredit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qwen_credit: Option<super::wikimedia::SoundtrackCredit>,
}

pub(super) fn has_soundtrack_title_cue(title: &str) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    lower.contains("soundtrack")
        || lower.contains("original motion picture")
        || lower.split(|c: char| !c.is_alphanumeric()).any(|w| w == "ost")
}

fn has_distinct_local_track_artists(local_album: &LocalAlbum) -> bool {
    if is_placeholder_value(&local_album.artist) || is_va_artist(&local_album.artist) {
        return false;
    }
    let norm_rel = crate::db::DbOperations::normalize_artist_alias(&local_album.artist);
    local_album.tracks.iter().any(|t| {
        !is_missing_track_artist(&t.artist)
            && crate::db::DbOperations::normalize_artist_alias(&t.artist) != norm_rel
    })
}

pub fn evaluate_recording_candidates_for_track(
    local_album: &LocalAlbum,
    local_track: &LocalTrack,
    by_id: Option<&RecordingCandidate>,
    search_cands: &[RecordingCandidate],
    strict_holdout: bool,
) -> TrackResolutionDecision {
    if let Some(rec) = by_id {
        if !is_missing_track_artist(&rec.artist)
            && !matches!(
                rec.artist_provenance,
                CreditProvenance::ReleaseInferred | CreditProvenance::Missing
            )
        {
            if local_track.duration_secs > 0.0
                && rec
                    .duration_secs
                    .is_some_and(|cd| cd > 0.0 && (local_track.duration_secs - cd).abs() > 5.0)
            {
                return TrackResolutionDecision {
                    outcome: TrackResolutionOutcome::NeedsReview,
                    resolution_route: "mb_recording_id".to_string(),
                    reason_code: Some("mbid_duration_divergence".to_string()),
                    provider: Some(rec.provider.clone()),
                    matched_recording_id: Some(rec.recording_id.clone()),
                    proposed_artist: Some(rec.artist.clone()),
                    artist_provenance: rec.artist_provenance,
                    structured_credits: rec.structured_credits.clone(),
                    confidence: 0.50,
                    wikimedia_credit: None,
                    qwen_credit: None,
                };
            }
            if !is_placeholder_value(&local_track.title)
                && flexible_text_dist(&local_track.title, &rec.title) > 0.30
            {
                return TrackResolutionDecision {
                    outcome: TrackResolutionOutcome::NeedsReview,
                    resolution_route: "mb_recording_id".to_string(),
                    reason_code: Some("mbid_title_divergence".to_string()),
                    provider: Some(rec.provider.clone()),
                    matched_recording_id: Some(rec.recording_id.clone()),
                    proposed_artist: Some(rec.artist.clone()),
                    artist_provenance: rec.artist_provenance,
                    structured_credits: rec.structured_credits.clone(),
                    confidence: 0.45,
                    wikimedia_credit: None,
                    qwen_credit: None,
                };
            }
            return TrackResolutionDecision {
                outcome: TrackResolutionOutcome::ResolvedAuto,
                resolution_route: "mb_recording_id".to_string(),
                reason_code: None,
                provider: Some(rec.provider.clone()),
                matched_recording_id: Some(rec.recording_id.clone()),
                proposed_artist: Some(rec.artist.clone()),
                artist_provenance: rec.artist_provenance,
                structured_credits: rec.structured_credits.clone(),
                confidence: 0.96,
                wikimedia_credit: None,
                qwen_credit: None,
            };
        }
    }

    if is_placeholder_value(&local_track.title) || local_track.duration_secs <= 0.0 {
        return TrackResolutionDecision {
            outcome: TrackResolutionOutcome::NoMatch,
            resolution_route: "track_search".to_string(),
            reason_code: Some("insufficient_local_evidence".to_string()),
            provider: None,
            matched_recording_id: None,
            proposed_artist: None,
            artist_provenance: CreditProvenance::Missing,
            structured_credits: Vec::new(),
            confidence: 0.0,
            wikimedia_credit: None,
            qwen_credit: None,
        };
    }

    let has_soundtrack_or_va_cues = local_album.is_compilation
        || is_va_artist(&local_album.artist)
        || has_multi_soundtrack_cues(local_album)
        || has_soundtrack_title_cue(&local_album.title)
        || has_distinct_local_track_artists(local_album);
    let norm_album_artist = (!is_placeholder_value(&local_album.artist)
        && !is_va_artist(&local_album.artist))
    .then(|| crate::db::DbOperations::normalize_artist_alias(&local_album.artist));
    let album_non_placeholder = !is_placeholder_value(&local_album.title);

    let mut groups: BTreeMap<String, Vec<&RecordingCandidate>> = BTreeMap::new();
    for cand in search_cands {
        if (cand.provider == "apple_music" && super::soundtrack::singer_risk(local_album,local_track,&cand.artist))
            || is_missing_track_artist(&cand.artist)
            || matches!(
                cand.artist_provenance,
                CreditProvenance::ReleaseInferred | CreditProvenance::Missing
            )
        {
            continue;
        }
        let norm_cand_artist = crate::db::DbOperations::normalize_artist_alias(&cand.artist);
        if has_soundtrack_or_va_cues
            && (cand.artist_provenance == CreditProvenance::ExplicitSameAsRelease
                || norm_album_artist
                    .as_deref()
                    .is_some_and(|na| na == norm_cand_artist))
        {
            continue;
        }
        if flexible_text_dist(&local_track.title, &cand.title) > 0.08 {
            continue;
        }
        let Some(cd) = cand.duration_secs.filter(|&d| d > 0.0) else {
            continue;
        };
        if (local_track.duration_secs - cd).abs() > 4.0 {
            continue;
        }
        if album_non_placeholder
            && !cand
                .release_titles
                .iter()
                .any(|rt| flexible_text_dist(&local_album.title, rt) <= 0.18)
        {
            continue;
        }
        groups.entry(norm_cand_artist).or_default().push(cand);
    }

    if groups.is_empty() {
        return TrackResolutionDecision {
            outcome: TrackResolutionOutcome::NoMatch,
            resolution_route: "track_search".to_string(),
            reason_code: Some("no_corroborating_recording".to_string()),
            provider: None,
            matched_recording_id: None,
            proposed_artist: None,
            artist_provenance: CreditProvenance::Missing,
            structured_credits: Vec::new(),
            confidence: 0.0,
            wikimedia_credit: None,
            qwen_credit: None,
        };
    }

    if groups.len() > 1 {
        let rep = groups
            .values()
            .max_by(|a, b| {
                a.len().cmp(&b.len()).then_with(|| {
                    a.iter()
                        .map(|c| c.score)
                        .max()
                        .cmp(&b.iter().map(|c| c.score).max())
                })
            })
            .and_then(|v| v.iter().max_by_key(|c| c.score).copied())
            .unwrap();
        return TrackResolutionDecision {
            outcome: TrackResolutionOutcome::NeedsReview,
            resolution_route: "track_search".to_string(),
            reason_code: Some("ambiguous_recording_credits".to_string()),
            provider: Some(rep.provider.clone()),
            matched_recording_id: Some(rep.recording_id.clone()),
            proposed_artist: Some(rep.artist.clone()),
            artist_provenance: rep.artist_provenance,
            structured_credits: rep.structured_credits.clone(),
            confidence: 0.65,
            wikimedia_credit: None,
            qwen_credit: None,
        };
    }

    let group = groups.into_values().next().unwrap();
    let rep = group.iter().max_by_key(|c| c.score).copied().unwrap();
    // Multiple Apple storefront/edition results are not independent
    // corroboration. Preserve the existing MusicBrainz evidence rule.
    let apple_count = group.iter().filter(|c| c.provider == "apple_music").count();
    let corroborating_count = group.len() - apple_count + usize::from(apple_count > 0);
    // A single authoritative Apple song can be independently sufficient when
    // the recording identity is tight. The iTunes result's synthetic score is
    // not a confidence measure; use actual title, album, duration and credit.
    // Keep edition copies from counting as independent corroboration.
    let exact_text = |value: &str| value.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let album_identity = |value: &str| {
        let normalized = exact_text(value);
        for suffix in [" (original motion picture soundtrack)", " (soundtrack)", " (ost)",
                       " - original motion picture soundtrack", " - soundtrack", " - ost"] {
            if let Some(base) = normalized.strip_suffix(suffix) {
                return base.trim().to_owned();
            }
        }
        normalized
    };
    let local_title = exact_text(&local_track.title);
    let local_release = album_identity(&local_album.title);
    let unique_local_title = local_album.tracks.iter().filter(|t| exact_text(&t.title)==local_title).count() == 1;
    let strong_apple = if album_non_placeholder && !local_release.is_empty() && unique_local_title
        && !local_album.is_compilation && !local_track.is_compilation
        && is_defective_copied_artist(&local_track.artist, &local_album.title, None) {
        group.iter().copied().find(|cand| {
            cand.provider == "apple_music"
                && cand.recording_id.parse::<u64>().is_ok_and(|id| id > 0)
                && cand.artist_provenance == CreditProvenance::ExplicitTrack
                && !is_va_artist(&cand.artist)
                && exact_text(&cand.title) == local_title
                && cand.duration_secs.is_some_and(|d| (d-local_track.duration_secs).abs() <= 2.5)
                && cand.release_titles.iter().any(|title| album_identity(title)==local_release)
                && !norm_album_artist.as_ref().is_some_and(|artist| *artist == crate::db::DbOperations::normalize_artist_alias(&cand.artist))
                && !local_track.album_artist.as_deref().filter(|artist| !is_placeholder_value(artist) && !is_va_artist(artist))
                    .is_some_and(|artist| crate::db::DbOperations::normalize_artist_alias(artist) == crate::db::DbOperations::normalize_artist_alias(&cand.artist))
        })
    } else { None };
    let confidence = if corroborating_count >= 2 || strong_apple.is_some() { 0.94 } else { 0.89 };
    // Record the actual evidence source for the single-provider decision.
    let rep = if corroborating_count < 2 { strong_apple.unwrap_or(rep) } else { rep };
    let (outcome, reason_code) = if !strict_holdout || confidence >= 0.92 {
        (TrackResolutionOutcome::ResolvedAuto, None)
    } else {
        (
            TrackResolutionOutcome::NeedsReview,
            Some("strict_holdout_single_recording".to_string()),
        )
    };
    TrackResolutionDecision {
        outcome,
        resolution_route: "track_search".to_string(),
        reason_code,
        provider: Some(rep.provider.clone()),
        matched_recording_id: Some(rep.recording_id.clone()),
        proposed_artist: Some(rep.artist.clone()),
        artist_provenance: rep.artist_provenance,
        structured_credits: rep.structured_credits.clone(),
        confidence,
        wikimedia_credit: None,
        qwen_credit: None,
    }
}

// ============================================================================
// Universal Folder-Path & Filename Evidence Engine (Phase 1)
// ============================================================================

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParsedFolderEvidence {
    pub album_title: String,
    pub raw_album_folder: String,
    pub album_artist: Option<String>,
    pub raw_artist_folder: Option<String>,
    pub language: Option<String>,
    pub genre_hint: Option<String>,
    pub year_hint: Option<i32>,
    pub edition_hint: Option<String>,
    pub disc_number: Option<u32>,
    pub is_compilation_hint: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParsedFilenameEvidence {
    pub clean_title: String,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub artist_hint: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CatalogueFolderVocabulary {
    /// lowercase canonical language -> display name
    pub known_languages: BTreeMap<String, String>,
    /// lowercase canonical genre -> display name
    pub known_genres: BTreeMap<String, String>,
    /// normalized artist alias (alphanumeric lowercase) -> (canonical display name, weight/frequency)
    pub known_artists: BTreeMap<String, (String, usize)>,
}

impl CatalogueFolderVocabulary {
    pub fn add_language(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || is_placeholder_value(trimmed) {
            return;
        }
        let lower = trimmed.to_ascii_lowercase();
        self.known_languages
            .entry(lower)
            .or_insert_with(|| title_case_token(trimmed));
    }

    pub fn add_genre(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || is_placeholder_value(trimmed)
            || trimmed.eq_ignore_ascii_case("library import")
        {
            return;
        }
        let lower = trimmed.to_ascii_lowercase();
        if self.known_languages.contains_key(&lower) {
            return;
        }
        self.known_genres
            .entry(lower)
            .or_insert_with(|| trimmed.to_string());
    }

    pub fn add_artist(&mut self, raw: &str, weight: usize) {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || is_placeholder_value(trimmed)
            || is_va_artist(trimmed)
            || is_structural_bucket_name(trimmed)
            || looks_like_numbered_track_tag(trimmed)
        {
            return;
        }
        let norm = normalize_alnum_string(trimmed);
        if norm.is_empty() {
            return;
        }
        if self.known_languages.contains_key(&trimmed.to_ascii_lowercase()) {
            return;
        }
        match self.known_artists.get_mut(&norm) {
            Some((existing, cur_w)) => {
                if weight > *cur_w {
                    *existing = trimmed.to_string();
                }
                *cur_w = cur_w.saturating_add(weight);
            }
            None => {
                self.known_artists
                    .insert(norm, (trimmed.to_string(), weight.max(1)));
            }
        }
    }

    pub fn add_artist_alias(&mut self, alias: &str, canonical: &str, weight: usize) {
        let alias_trim = alias.trim();
        let canon_trim = canonical.trim();
        if alias_trim.is_empty()
            || canon_trim.is_empty()
            || is_placeholder_value(alias_trim)
            || is_placeholder_value(canon_trim)
            || is_va_artist(alias_trim)
            || is_structural_bucket_name(alias_trim)
        {
            return;
        }
        let norm = normalize_alnum_string(alias_trim);
        if norm.is_empty() || self.known_languages.contains_key(&alias_trim.to_ascii_lowercase()) {
            return;
        }
        self.known_artists
            .entry(norm)
            .and_modify(|(existing, cur_w)| {
                if weight >= *cur_w {
                    *existing = canon_trim.to_string();
                    *cur_w = (*cur_w).saturating_add(weight);
                }
            })
            .or_insert_with(|| (canon_trim.to_string(), weight.max(1)));
        self.add_artist(canon_trim, weight);
    }

    pub fn match_language(&self, segment: &str) -> Option<String> {
        let lower = segment.trim().to_ascii_lowercase();
        if let Some(display) = self.known_languages.get(&lower) {
            return Some(display.clone());
        }
        standard_language_token(&lower).map(str::to_string)
    }

    pub fn match_genre(&self, segment: &str) -> Option<String> {
        let lower = segment.trim().to_ascii_lowercase();
        self.known_genres.get(&lower).cloned()
    }

    pub fn match_artist(&self, segment: &str) -> Option<String> {
        let trimmed = segment.trim();
        if trimmed.is_empty()
            || is_placeholder_value(trimmed)
            || is_va_artist(trimmed)
            || is_structural_bucket_name(trimmed)
            || self.match_language(trimmed).is_some()
        {
            return None;
        }
        let norm = normalize_alnum_string(trimmed);
        if norm.is_empty() {
            return None;
        }
        if let Some((canonical, exact_weight)) = self.known_artists.get(&norm) {
            // If another canonical spelling with significantly higher authority weight exists nearby
            // (e.g., canonical "Ilaiyaraaja" vs polluted tag "Ilayaraja"), prefer the canonical spelling.
            let exact_w = *exact_weight;
            let mut better: Option<(f64, usize, &str)> = None;
            let seg_chars: Vec<char> = norm.chars().collect();
            for (cand_norm, (cand_disp, cand_w)) in &self.known_artists {
                if *cand_w < exact_w.saturating_mul(2) || cand_norm == &norm || cand_norm.len() < 4 {
                    continue;
                }
                let cand_chars: Vec<char> = cand_norm.chars().collect();
                let max_l = seg_chars.len().max(cand_chars.len());
                let lev_d = levenshtein_chars(&seg_chars, &cand_chars) as f64 / max_l as f64;
                let phon_d = phonetic_string_dist(trimmed, cand_disp);
                if lev_d <= 0.22 || phon_d <= 0.18 {
                    let take = match better {
                        None => true,
                        Some((bd, bw, _)) => *cand_w > bw || (*cand_w == bw && lev_d < bd),
                    };
                    if take {
                        better = Some((lev_d, *cand_w, cand_disp.as_str()));
                    }
                }
            }
            if let Some((_, _, better_disp)) = better {
                return Some(better_disp.to_string());
            }
            return Some(canonical.clone());
        }
        // Fuzzy alias match (handles "Aniruth" vs "Anirudh", "Harris Jeyaraj" vs "Harris Jayaraj", "Ilayaraja" vs "Ilaiyaraaja")
        if norm.len() >= 4 {
            let mut best: Option<(f64, usize, &str)> = None;
            let seg_chars: Vec<char> = norm.chars().collect();
            for (cand_norm, (cand_disp, weight)) in &self.known_artists {
                if cand_norm.len() < 4 {
                    continue;
                }
                let cand_chars: Vec<char> = cand_norm.chars().collect();
                let max_l = seg_chars.len().max(cand_chars.len());
                let dist = levenshtein_chars(&seg_chars, &cand_chars) as f64 / max_l as f64;
                if dist <= 0.22 {
                    let take = match best {
                        None => true,
                        Some((bd, bw, _)) => dist < bd - 1e-6 || ((dist - bd).abs() <= 1e-6 && *weight > bw),
                    };
                    if take {
                        best = Some((dist, *weight, cand_disp.as_str()));
                    }
                } else if !trimmed.contains(' ') && trimmed.len() >= 5 {
                    // Single-token folder name matching first name of a multi-word catalogue artist (e.g. "Aniruth" -> "Anirudh Ravichander")
                    if let Some(first_word) = cand_disp.split_whitespace().next() {
                        let fw_norm = normalize_alnum_string(first_word);
                        if fw_norm.len() >= 5 {
                            let fw_chars: Vec<char> = fw_norm.chars().collect();
                            let fw_max = seg_chars.len().max(fw_chars.len());
                            let fw_dist = levenshtein_chars(&seg_chars, &fw_chars) as f64 / fw_max as f64;
                            if fw_dist <= 0.20 {
                                let eff = fw_dist + 0.05;
                                let take = match best {
                                    None => true,
                                    Some((bd, bw, _)) => eff < bd - 1e-6 || ((eff - bd).abs() <= 1e-6 && *weight > bw),
                                };
                                if take {
                                    best = Some((eff, *weight, cand_disp.as_str()));
                                }
                            }
                        }
                    }
                }
            }
            if let Some((_, _, disp)) = best {
                return Some(disp.to_string());
            }
        }
        None
    }
}

pub fn standard_language_token(lower: &str) -> Option<&'static str> {
    match lower.trim() {
        "tamil" => Some("Tamil"),
        "hindi" => Some("Hindi"),
        "english" => Some("English"),
        "telugu" => Some("Telugu"),
        "malayalam" => Some("Malayalam"),
        "kannada" => Some("Kannada"),
        "punjabi" => Some("Punjabi"),
        "bengali" => Some("Bengali"),
        "marathi" => Some("Marathi"),
        "gujarati" => Some("Gujarati"),
        "urdu" => Some("Urdu"),
        "sanskrit" => Some("Sanskrit"),
        "spanish" => Some("Spanish"),
        "french" => Some("French"),
        "german" => Some("German"),
        "italian" => Some("Italian"),
        "japanese" => Some("Japanese"),
        "korean" => Some("Korean"),
        "chinese" | "mandarin" | "cantonese" => Some("Chinese"),
        "arabic" => Some("Arabic"),
        "persian" => Some("Persian"),
        "portuguese" => Some("Portuguese"),
        "russian" => Some("Russian"),
        _ => None,
    }
}

pub fn extract_language_tokens_from_text(raw: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for tok in raw.split(|c: char| !c.is_alphanumeric()) {
        if tok.is_empty() {
            continue;
        }
        if let Some(lang) = standard_language_token(&tok.to_ascii_lowercase()) {
            if !found.contains(&lang) {
                found.push(lang);
            }
        }
    }
    found
}

pub fn is_structural_bucket_name(segment: &str) -> bool {
    let trimmed = segment.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    // Single-letter or numeric alphabetical sharding folders ("A", "B", "0-9", "#")
    if lower.len() == 1 || lower == "0-9" || lower == "0 - 9" || lower == "#" {
        return true;
    }
    matches!(
        lower.as_str(),
        "music"
            | "music collection"
            | "audio"
            | "master"
            | "master-test"
            | "mastertest"
            | "library"
            | "albums"
            | "album"
            | "tidal"
            | "qobuz"
            | "flac"
            | "dsd"
            | "wav"
            | "mp3"
            | "m4a"
            | "sacd"
            | "hi-res"
            | "hires"
            | "lossless"
            | "remastered"
            | "torrents"
            | "to burn"
            | "new folder"
            | "others"
            | "other"
            | "ost"
            | "soundtrack"
            | "soundtracks"
            | "compilations"
            | "compilation"
            | "various"
            | "various artists"
            | "compilations - various artists"
            | "cadence-mounts"
            | "tmp"
            | "mnt"
            | "media"
            | "oriental"
            | "alai osai"
            | "alai osai [pggb]"
    )
}

fn looks_like_numbered_track_tag(s: &str) -> bool {
    let mut chars = s.trim().chars();
    let Some(c0) = chars.next() else { return false };
    let Some(c1) = chars.next() else { return false };
    c0.is_ascii_digit() && c1.is_ascii_digit() && chars.next() == Some(' ')
}

fn title_case_token(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    format!("{}{}", first.to_uppercase(), chars.as_str())
}

pub fn normalize_alnum_string(input: &str) -> String {
    normalize_alnum(input).into_iter().collect()
}

pub fn phonetic_fold_alnum(input: &str) -> Vec<char> {
    let raw: String = normalize_alnum(input).into_iter().collect();
    if raw.is_empty() {
        return Vec::new();
    }
    // Fold common Indian/transliteration phonetic variants, aspirated/voiced stops, and geminated consonants
    let mut s = raw
        .replace("aiy", "ay")
        .replace("aa", "a")
        .replace("ee", "i")
        .replace("oo", "u")
        .replace("ae", "e")
        .replace("ey", "e")
        .replace("ay", "e")
        .replace("iy", "i")
        .replace("dh", "d")
        .replace("th", "t")
        .replace("bh", "b")
        .replace("gh", "g")
        .replace("kh", "k")
        .replace("ph", "f")
        .replace("sh", "s")
        .replace("zh", "l");
    if s.starts_with("ye") && s.len() >= 4 {
        s = format!("e{}", &s[2..]);
    }
    let mut collapsed = Vec::with_capacity(s.len());
    for ch in s.chars() {
        let folded = match ch {
            'd' => 't',
            'g' => 'k',
            'b' => 'p',
            'w' => 'v',
            other => other,
        };
        if collapsed.last().copied() != Some(folded) {
            collapsed.push(folded);
        }
    }
    collapsed
}

pub fn phonetic_string_dist(s1: &str, s2: &str) -> f64 {
    let a = phonetic_fold_alnum(s1);
    let b = phonetic_fold_alnum(s2);
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let max_len = a.len().max(b.len());
    levenshtein_chars(&a, &b) as f64 / max_len as f64
}

pub fn flexible_text_dist(s1: &str, s2: &str) -> f64 {
    let exact = string_dist(Some(s1), Some(s2));
    // Also check stripped subtitle variants (e.g. "16 Vayadhinilae" vs "16 Vayathinile (Original Motion Picture Soundtrack)")
    let c1 = clean_folder_album_title(s1).0;
    let c2 = clean_folder_album_title(s2).0;
    let phon = (phonetic_string_dist(&c1, &c2) + 0.03).min(1.0);
    exact.min(phon)
}

pub fn filename_title_dist(
    local_filename_title: &str,
    candidate_title: &str,
    duration_diff_secs: Option<f64>,
) -> f64 {
    let mut base = flexible_text_dist(local_filename_title, candidate_title);
    if base > 0.12 {
        if let Some((head, _)) = local_filename_title.split_once(" - ") {
            let head_trim = head.trim();
            if head_trim.chars().count() >= 4 {
                base = base.min(flexible_text_dist(head_trim, candidate_title));
            }
        }
    }
    if base <= 0.12 {
        return base;
    }
    let l_norm = normalize_alnum_string(local_filename_title);
    let c_norm = normalize_alnum_string(candidate_title);
    let duration_ok = duration_diff_secs
        .map(|d| d <= TRACK_LENGTH_GRACE_SECS)
        .unwrap_or(true);
    if duration_ok && l_norm.len() >= 5 && c_norm.len() > l_norm.len() {
        // Check truncated filename prefix (e.g., "ENDRENDRUM" -> "Endrendrum Punnagai")
        if c_norm.starts_with(&l_norm) {
            return 0.06;
        }
        let l_phon: String = phonetic_fold_alnum(local_filename_title).into_iter().collect();
        let c_phon: String = phonetic_fold_alnum(candidate_title).into_iter().collect();
        if l_phon.len() >= 4 && c_phon.starts_with(&l_phon) {
            return 0.08;
        }
        if let Some(first_word) = candidate_title.split_whitespace().next() {
            if phonetic_string_dist(local_filename_title, first_word) <= 0.20 {
                return 0.09;
            }
        }
    }
    base
}

pub(super) fn has_conflicting_language_marker(candidate_title: &str, expected_language: &str) -> bool {
    let expected_lower = expected_language.trim().to_ascii_lowercase();
    let langs = extract_language_tokens_from_text(candidate_title);
    if langs.is_empty() {
        return false;
    }
    let has_expected = langs.iter().any(|l| l.eq_ignore_ascii_case(&expected_lower));
    !has_expected
}

pub fn split_normalized_path_segments(raw_path: &str) -> Vec<String> {
    let normalized = raw_path.trim().replace('\\', "/");
    let stripped = normalized
        .strip_prefix("//?/UNC/")
        .or_else(|| normalized.strip_prefix("//?/"))
        .unwrap_or(&normalized);
    stripped
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn is_disc_or_ost_sub_folder(name: &str) -> Option<Option<u32>> {
    let trimmed = name.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower == "ost" || lower == "bonus" || lower == "bonus disc" || lower == "extras" {
        return Some(None);
    }
    // Check "CD1", "CD 2", "Disc 1 - History Begins", "Rahmania CD3", etc.
    for prefix in ["cd", "disc", "disk", "vol", "volume"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let digits: String = rest
                .trim_start_matches([' ', '-', '_', '.'])
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(num) = digits.parse::<u32>() {
                if num > 0 && num <= 99 {
                    return Some(Some(num));
                }
            }
        }
    }
    // Check trailing "CD 1" / "CD02" inside a folder name like "The Passion ... CD 1" or "Signature Collection 2 - CD1"
    for marker in [" cd ", " cd", " disc ", " disk "] {
        if let Some(pos) = lower.rfind(marker) {
            let after = lower[pos + marker.len()..].trim();
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() && digits.len() == after.len() {
                if let Ok(num) = digits.parse::<u32>() {
                    if num > 0 && num <= 99 {
                        return Some(Some(num));
                    }
                }
            }
        }
    }
    None
}

pub fn canonical_album_folder(folder_path: &str) -> String {
    let segs = split_normalized_path_segments(folder_path);
    if segs.len() >= 2 {
        if let Some(last) = segs.last() {
            if is_disc_or_ost_sub_folder(last).is_some() {
                return segs[..segs.len() - 1].join("/");
            }
        }
    }
    segs.join("/")
}

/// Cleans technical/rip/label noise from an album folder name while preserving semantic musical qualifiers
/// like `(Acoustic)`, `(Deluxe)`, `(Remix)`, `(Live)`, `(Instrumental)`, `(Unplugged)`.
/// Returns `(cleaned_title, year_hint, edition_hint)`.
pub fn clean_folder_album_title(raw: &str) -> (String, Option<i32>, Option<String>) {
    let mut s = raw.trim().to_string();
    let mut year_hint: Option<i32> = None;
    let mut editions: Vec<String> = Vec::new();

    // 1. Extract leading year prefix like "1982 - Thriller"
    if s.len() >= 7 {
        let bytes = s.as_bytes();
        if bytes[0..4].iter().all(|b| b.is_ascii_digit()) {
            if let Ok(y) = s[0..4].parse::<i32>() {
                if (1940..=2035).contains(&y) {
                    let rest = s[4..].trim_start();
                    if let Some(after_dash) = rest.strip_prefix('-').or_else(|| rest.strip_prefix('.')) {
                        year_hint = Some(y);
                        s = after_dash.trim().to_string();
                    }
                }
            }
        }
    }

    // 2. Inspect bracketed `[...]` and parenthesized `(...)` blocks
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '[' || ch == '(' {
            let close = if ch == '[' { ']' } else { ')' };
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == close) {
                let inner: String = chars[i + 1..i + 1 + rel_end].iter().collect();
                let inner_trim = inner.trim();
                let inner_lower = inner_trim.to_ascii_lowercase();
                let is_semantic = !inner_trim.is_empty()
                    && [
                        "acoustic",
                        "deluxe",
                        "remix",
                        "remixes",
                        "live",
                        "instrumental",
                        "karaoke",
                        "unplugged",
                        "expanded",
                        "orchestral",
                        "collector",
                        "anniversary",
                        "remaster",
                        "remastered",
                    ]
                    .iter()
                    .any(|kw| inner_lower.contains(kw))
                    && !inner_lower.contains("cd rip")
                    && !inner_lower.contains("pggb");
                if is_semantic && ch == '(' {
                    out.push('(');
                    out.push_str(inner_trim);
                    out.push(')');
                } else {
                    if let Ok(y) = inner_trim.parse::<i32>() {
                        if (1940..=2035).contains(&y) && year_hint.is_none() {
                            year_hint = Some(y);
                        } else if (1..=20).contains(&y) {
                            editions.push(inner_trim.to_string());
                        }
                    } else if !inner_trim.is_empty()
                        && !inner_lower.contains("original motion picture")
                        && !inner_lower.contains("from ")
                    {
                        editions.push(inner_trim.to_string());
                    }
                }
                i += rel_end + 2;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }

    // 3. Strip trailing/inline rip & version noise outside brackets
    let mut tokens: Vec<&str> = out.split_whitespace().collect();
    loop {
        let Some(last) = tokens.last().copied() else { break };
        let l = last.to_ascii_lowercase();
        let prev = tokens
            .len()
            .checked_sub(2)
            .and_then(|idx| tokens.get(idx))
            .map(|p| p.to_ascii_lowercase());
        if l == "cdrip" || l == "cd-rip" || l == "v2.0" || l == "pggb" || l == "flac" || l == "dsd" {
            tokens.pop();
            continue;
        }
        if matches!(l.as_str(), "ep" | "single")
            && matches!(prev.as_deref(), Some("-" | "–"))
            && tokens.len() >= 3
        {
            tokens.pop();
            tokens.pop();
            continue;
        }
        if l == "rip" && matches!(prev.as_deref(), Some("cd" | "cd-" | "sacd" | "eac" | "web" | "flac" | "wav")) {
            tokens.pop();
            tokens.pop();
            continue;
        }
        if let Ok(num) = l.parse::<u32>() {
            if (1950..=2035).contains(&num) && tokens.len() >= 2 && year_hint.is_none() {
                // e.g. "Kaaki Sattai 2014 CD RIP" (after popping CD RIP)
                year_hint = Some(num as i32);
                tokens.pop();
                continue;
            }
            if (1..=20).contains(&num)
                && tokens.len() >= 3
                && matches!(prev.as_deref(), Some("-" | "–" | "vol" | "copy" | "part"))
            {
                // Strip copy/volume suffixes like "Sethu - 2" or "Album Vol 2"
                editions.push(num.to_string());
                tokens.pop();
                tokens.pop();
                continue;
            }
        }
        if l == "-" || l == "–" {
            tokens.pop();
            continue;
        }
        break;
    }

    let cleaned = tokens
        .join(" ")
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | ':'))
        .to_string();
    let final_title = if cleaned.is_empty() {
        raw.trim().to_string()
    } else {
        cleaned
    };
    let edition_hint = (!editions.is_empty()).then(|| editions.join(" · "));
    (final_title, year_hint, edition_hint)
}

pub fn clean_folder_album_stem(raw: &str) -> String {
    let (clean, _, _) = clean_folder_album_title(raw);
    normalize_alnum_string(&clean)
}

pub fn strip_semantic_edition_suffix_for_clustering(raw: &str) -> String {
    let (clean, _, _) = clean_folder_album_title(raw);
    let no_parens = strip_paired_delimited(&clean, '(', ')');
    let no_brackets = strip_paired_delimited(&no_parens, '[', ']');
    let norm = normalize_alnum_string(&no_brackets);
    if norm.is_empty() {
        normalize_alnum_string(&clean)
    } else {
        norm
    }
}

pub fn parse_folder_path_evidence(
    folder_path: &str,
    watched_roots: &[String],
    vocab: &CatalogueFolderVocabulary,
) -> ParsedFolderEvidence {
    let mut segs = split_normalized_path_segments(folder_path);

    // Strip longest matching watched_root prefix so root directory names never pollute segment classification
    let mut best_prefix_len = 0usize;
    for root in watched_roots {
        let root_segs = split_normalized_path_segments(root);
        if !root_segs.is_empty()
            && segs.len() > root_segs.len()
            && segs[..root_segs.len()]
                .iter()
                .zip(root_segs.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
            && root_segs.len() > best_prefix_len
        {
            best_prefix_len = root_segs.len();
        }
    }
    if best_prefix_len > 0 {
        segs.drain(0..best_prefix_len);
    } else {
        // Also strip container/SMB mount wrapper prefixes like /tmp/cadence-mounts/smb_xxx or drive letters "E:"
        if segs.len() >= 3 && segs[0] == "tmp" && segs[1] == "cadence-mounts" {
            segs.drain(0..3);
        }
        while segs.len() > 1
            && (segs[0].ends_with(':')
                || matches!(
                    segs[0].to_ascii_lowercase().as_str(),
                    "mnt" | "media" | "music" | "music collection" | "master" | "master-test"
                ))
        {
            segs.remove(0);
        }
        // Skip leading server IP + share segments on UNC paths like //192.168.1.6/Mathan/Music Collection/Master/...
        if let Some(master_pos) = segs
            .iter()
            .position(|s| matches!(s.to_ascii_lowercase().as_str(), "master" | "tidal"))
        {
            if master_pos + 1 < segs.len() {
                segs.drain(0..=master_pos);
            }
        }
    }

    if segs.is_empty() {
        return ParsedFolderEvidence::default();
    }

    let mut disc_number: Option<u32> = None;
    let mut is_compilation_hint = false;

    // Step 1: Collapse trailing disc/OST/duplicate wrapper folders from the leaf upward
    while segs.len() >= 2 {
        let last = segs.last().unwrap().clone();
        if let Some(opt_disc) = is_disc_or_ost_sub_folder(&last) {
            if disc_number.is_none() {
                disc_number = opt_disc;
            }
            segs.pop();
            continue;
        }
        let parent = &segs[segs.len() - 2];
        let last_stem = clean_folder_album_stem(&last);
        let parent_stem = clean_folder_album_stem(parent);
        if !last_stem.is_empty() && last_stem == parent_stem {
            // e.g. "Mayavi CD RIP/Mayavi" -> collapse into parent so we keep rip/edition context
            segs.pop();
            continue;
        }
        break;
    }

    // Step 2: Detect reversed ".../<Album>/<Artist>" leaf (e.g. "December Pookal CD RIP/Illayaraja")
    let mut raw_artist_folder: Option<String> = None;
    let mut album_artist: Option<String> = None;
    if segs.len() >= 2 {
        let leaf = segs.last().unwrap().clone();
        let parent = segs[segs.len() - 2].clone();
        if is_va_artist(&leaf) {
            is_compilation_hint = true;
            segs.pop();
        } else if let Some(leaf_artist) = vocab.match_artist(&leaf) {
            // Only treat leaf as artist if parent is NOT already an artist (or structural/language bucket)
            if vocab.match_artist(&parent).is_none()
                && vocab.match_language(&parent).is_none()
                && !is_structural_bucket_name(&parent)
            {
                raw_artist_folder = Some(leaf);
                album_artist = Some(leaf_artist);
                segs.pop();
            }
        }
    }

    // Step 3: Extract Album Title, Year Hint, and Edition Hint from current leaf
    let raw_album_folder = segs.pop().unwrap_or_default();
    let (mut album_title, year_hint, edition_hint) = clean_folder_album_title(&raw_album_folder);

    // Step 4: Walk ancestor segments upward to classify Language, Genre, and Album Artist
    let mut language: Option<String> = None;
    let mut genre_hint: Option<String> = None;
    for ancestor in segs.iter().rev() {
        let anc_trim = ancestor.trim();
        let anc_lower = anc_trim.to_ascii_lowercase();
        if anc_lower.contains("various artists") || anc_lower.contains("compilation") {
            is_compilation_hint = true;
            continue;
        }
        if is_structural_bucket_name(anc_trim) {
            continue;
        }
        if language.is_none() {
            if let Some(lang) = vocab.match_language(anc_trim) {
                language = Some(lang);
                continue;
            }
        }
        if album_artist.is_none() {
            if let Some(matched) = vocab.match_artist(anc_trim) {
                raw_artist_folder = Some(anc_trim.to_string());
                album_artist = Some(matched);
                continue;
            }
        }
        if genre_hint.is_none() {
            if let Some(g) = vocab.match_genre(anc_trim) {
                genre_hint = Some(g);
                continue;
            }
        }
    }

    // Step 5: Handle single-folder "<Artist> - <Album>" layout when no ancestor artist was found
    if album_artist.is_none() {
        if let Some((left, right)) = album_title.split_once(" - ") {
            if let Some(matched) = vocab.match_artist(left.trim()) {
                if !right.trim().is_empty() {
                    raw_artist_folder = Some(left.trim().to_string());
                    album_artist = Some(matched);
                    album_title = right.trim().to_string();
                }
            }
        }
    }

    // Universal fallback: if there is an unclassified non-structural ancestor immediately above album
    // and below language/genre, treat it as the raw artist folder when album_artist is still None
    if album_artist.is_none() && !segs.is_empty() {
        let immediate_parent = segs.last().unwrap().trim();
        let parent_lower = immediate_parent.to_ascii_lowercase();
        if !is_structural_bucket_name(immediate_parent)
            && vocab.match_language(immediate_parent).is_none()
            && vocab.match_genre(immediate_parent).is_none()
            && !parent_lower.contains("various")
            && !parent_lower.contains("compilation")
            && !vocab.known_genres.contains_key(&parent_lower)
        {
            raw_artist_folder = Some(immediate_parent.to_string());
            album_artist = Some(immediate_parent.to_string());
        }
    }

    ParsedFolderEvidence {
        album_title,
        raw_album_folder,
        album_artist,
        raw_artist_folder,
        language,
        genre_hint,
        year_hint,
        edition_hint,
        disc_number,
        is_compilation_hint,
    }
}

pub fn parse_filename_evidence(file_name: &str) -> ParsedFilenameEvidence {
    // Strip extension
    let stem = match file_name.trim().rsplit_once('.') {
        Some((s, ext)) if ext.len() <= 6 => s.trim(),
        _ => file_name.trim(),
    };

    // Strip PGGB / sample-rate technical conversion tags like "(16_44_1_DSD256 PGGB)"
    let mut clean = stem.to_string();
    for marker in ["(16_", "(24_", "(32_", "[PGGB", "(PGGB"] {
        if let Some(pos) = clean.find(marker) {
            clean = clean[..pos].trim().to_string();
        }
    }

    // Collapse duplicated "X - X" filenames like "01 PAKKAM VANTHU - 01 PAKKAM VANTHU"
    if let Some((left, right)) = clean.split_once(" - ") {
        if left.trim().eq_ignore_ascii_case(right.trim()) {
            clean = left.trim().to_string();
        }
    }

    let mut disc_number: Option<u32> = None;
    let mut track_number: Option<u32> = None;

    let strip_leading_track_num = |input: &str| -> (Option<u32>, Option<u32>, String) {
        let mut s = input.trim().trim_start_matches(['-', '_', '.']).trim();
        // Check "D-TT " (e.g. "1-03 Song")
        if s.len() >= 4 {
            let b = s.as_bytes();
            if b[0].is_ascii_digit() && (b[1] == b'-' || b[1] == b'.') {
                let rest = &s[2..];
                let trk_digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if !trk_digits.is_empty() && trk_digits.len() <= 2 {
                    let after = rest[trk_digits.len()..].trim_start();
                    if after.starts_with(['.', '-', '_', ' ']) || !after.is_empty() {
                        let d = (b[0] - b'0') as u32;
                        let t = trk_digits.parse::<u32>().ok();
                        let cleaned = after.trim_start_matches(['.', '-', '_', ' ']).trim().to_string();
                        if !cleaned.is_empty() {
                            return (Some(d), t, cleaned);
                        }
                    }
                }
            }
        }
        let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && digits.len() <= 3 {
            let after = &s[digits.len()..];
            let sep_ok = after.is_empty()
                || after.starts_with([' ', '.', '-', '_']);
            if sep_ok {
                if let Ok(num) = digits.parse::<u32>() {
                    if num > 0 && num <= 200 {
                        let rest = after
                            .trim_start_matches([' ', '.', '-', '_'])
                            .trim()
                            .to_string();
                        if !rest.is_empty() {
                            return (None, Some(num), rest);
                        }
                    }
                }
            }
        }
        let _ = &mut s;
        (None, None, input.trim().to_string())
    };

    let (d0, t0, after_num) = strip_leading_track_num(&clean);
    if d0.is_some() {
        disc_number = d0;
    }
    if t0.is_some() {
        track_number = t0;
    }

    let mut artist_hint: Option<String> = None;
    let mut final_title = after_num.clone();

    // Check "<Artist> - <TrackNum>? <Title>" or "<TrackNum> <Artist> - <Title>"
    if let Some((left, right)) = after_num.split_once(" - ") {
        let l_trim = left.trim();
        let r_trim = right.trim();
        if !l_trim.is_empty() && !r_trim.is_empty() {
            let (_, r_trk, r_title) = strip_leading_track_num(r_trim);
            if r_trk.is_some() && track_number.is_none() {
                track_number = r_trk;
            }
            // Also check "<TrackNum> <Artist> - <Title>" where l_trim didn't consume track number inside "01  Karthik, Andrea - Oheesa"
            artist_hint = Some(l_trim.to_string());
            final_title = if !r_title.is_empty() { r_title } else { r_trim.to_string() };
        }
    }

    ParsedFilenameEvidence {
        clean_title: final_title.trim().to_string(),
        track_number,
        disc_number,
        artist_hint,
    }
}

