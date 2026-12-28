use serde::Serialize;
use serde_json::{json, Value};

pub const DEFAULT_MODEL: &str = "gemini-3.5-flash-lite";
const PACING_MS: u64 = 4_000;

#[derive(Clone, Copy)]
pub enum GroundingMode {
    Required,
    Preferred,
    Disabled,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiBlock {
    reason: &'static str,
    blocked_until: i64,
    observed_limit: Option<String>,
    #[serde(skip)]
    consecutive: u32,
}

#[derive(Default)]
struct GeminiQuota {
    credential: Option<u64>,
    preferred: String,
    in_flight: Option<String>,
    last_successful: Option<String>,
    last_call: Option<std::time::Instant>,
    last_timestamp: i64,
    models: std::collections::BTreeMap<String, GeminiBlock>,
    project: Option<GeminiBlock>,
    grounding: Option<GeminiBlock>,
}

static QUOTA: std::sync::LazyLock<std::sync::Mutex<GeminiQuota>> =
    std::sync::LazyLock::new(Default::default);
static GEMINI_TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn quota() -> std::sync::MutexGuard<'static, GeminiQuota> {
    QUOTA.lock().unwrap_or_else(|error| error.into_inner())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn pacific_reset_ms(now: i64) -> Option<i64> {
    let local = chrono::DateTime::from_timestamp_millis(now)?
        .with_timezone(&chrono_tz::America::Los_Angeles);
    let midnight = local.date_naive().succ_opt()?.and_hms_opt(0, 0, 0)?;
    Some(
        midnight
            .and_local_timezone(chrono_tz::America::Los_Angeles)
            .single()?
            .timestamp_millis(),
    )
}

fn quota_block(
    status: u16,
    now: i64,
    hint: i64,
    violations: &[&Value],
    previous: Option<&GeminiBlock>,
) -> GeminiBlock {
    let daily = violations.iter().any(|v| {
        let name = quota_name(v);
        name.contains("perday") || name.contains("daily")
    });
    let minute_metric = violations.iter().map(|v| quota_name(v)).find_map(|name| {
        if !name.contains("perminute") {
            return None;
        }
        if name.contains("token") {
            Some("tokens_per_minute")
        } else if name.contains("request") {
            Some("requests_per_minute")
        } else {
            None
        }
    });
    let (reason, fallback) = match status {
        404 => ("unavailable", 600_000),
        503 => ("overloaded", 15_000),
        _ if daily => ("daily_quota", 86_400_000),
        _ => (minute_metric.unwrap_or("rate_limit"), 30_000),
    };
    let consecutive = previous
        .filter(|block| block.reason == reason)
        .map_or(1, |block| (block.consecutive + 1).min(5));
    let estimated = if daily {
        pacific_reset_ms(now).unwrap_or(now + fallback)
    } else if consecutive == 1 && hint > 0 {
        now.saturating_add(hint)
    } else {
        now + fallback * (1_i64 << (consecutive - 1)) + now.rem_euclid(1000)
    };
    GeminiBlock {
        reason,
        consecutive,
        blocked_until: estimated.max(now.saturating_add(hint)),
        observed_limit: violations.iter().find_map(|v| {
            let value = &v["quotaValue"];
            value.as_u64().map(|n| n.to_string()).or_else(|| {
                value
                    .as_str()
                    .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                    .map(str::to_owned)
            })
        }),
    }
}

fn quota_name(violation: &Value) -> String {
    format!(
        "{} {}",
        violation["quotaId"].as_str().unwrap_or_default(),
        violation["quotaMetric"].as_str().unwrap_or_default()
    )
    .to_ascii_lowercase()
    .replace(['_', '-'], "")
}

fn retry_hint(headers: &reqwest::header::HeaderMap, data: &Value, now: i64) -> i64 {
    let header_ms = headers
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.parse::<i64>()
                .ok()
                .filter(|n| *n >= 0)
                .map(|n| n.saturating_mul(1000))
                .or_else(|| {
                    let time: chrono::DateTime<chrono::Utc> =
                        httpdate::parse_http_date(v).ok()?.into();
                    Some(time.timestamp_millis().saturating_sub(now))
                })
        })
        .unwrap_or(0);
    let details = data["error"]["details"].as_array().into_iter().flatten();
    let detail_ms = details
        .filter(|v| v["@type"] == "type.googleapis.com/google.rpc.RetryInfo")
        .filter_map(|v| {
            v["retryDelay"]
                .as_str()?
                .strip_suffix('s')?
                .parse::<f64>()
                .ok()
        })
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| (n * 1000.0).ceil() as i64)
        .max()
        .unwrap_or(0);
    header_ms.max(detail_ms)
}

fn is_grounding_quota(violation: &Value) -> bool {
    let name = quota_name(violation);
    name.contains("grounding") || name.contains("googlesearch")
}

fn record_block(
    state: &mut GeminiQuota,
    model: &str,
    status: u16,
    grounded: bool,
    headers: &reqwest::header::HeaderMap,
    data: &Value,
) {
    let now = now_ms();
    let hint = retry_hint(headers, data, now);
    let violations = data["error"]["details"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["@type"] == "type.googleapis.com/google.rpc.QuotaFailure")
        .flat_map(|v| v["violations"].as_array().into_iter().flatten());
    let (grounding, generation): (Vec<_>, Vec<_>) = violations.partition(|v| is_grounding_quota(v));
    let (shared, scoped): (Vec<_>, Vec<_>) = generation.into_iter().partition(|v| {
        let name = quota_name(v);
        v["quotaDimensions"]["model"].is_null()
            && !name.contains("permodel")
            && (name.contains("spend")
                || name
                    .split_whitespace()
                    .any(|part| part.ends_with("perproject")))
    });
    if status == 429
        && (!grounding.is_empty() || (grounded && scoped.is_empty() && shared.is_empty()))
    {
        state.grounding = Some(quota_block(
            status,
            now,
            hint,
            &grounding,
            state.grounding.as_ref(),
        ));
    }
    if status == 429 && !shared.is_empty() {
        state.project = Some(quota_block(
            status,
            now,
            hint,
            &shared,
            state.project.as_ref(),
        ));
    }
    if status != 429
        || !scoped.is_empty()
        || (!grounded && shared.is_empty() && grounding.is_empty())
    {
        let key = if status == 429 && grounded && scoped.is_empty() {
            format!("{model} (Google Search)")
        } else {
            model.to_string()
        };
        let block = quota_block(status, now, hint, &scoped, state.models.get(&key));
        state.models.insert(key, block.clone());
        // Google can identify the underlying quota model even when the request used an alias.
        for canonical in scoped
            .iter()
            .filter_map(|v| v["quotaDimensions"]["model"].as_str())
        {
            state.models.insert(
                canonical.trim_start_matches("models/").to_string(),
                block.clone(),
            );
        }
    }
}

fn project_block_until(state: &GeminiQuota, grounded: bool) -> i64 {
    let project = state
        .project
        .as_ref()
        .map_or(0, |block| block.blocked_until);
    let grounding = state
        .grounding
        .as_ref()
        .map_or(0, |block| block.blocked_until);
    if grounded {
        project.max(grounding)
    } else {
        project
    }
}

fn model_block_until(state: &GeminiQuota, model: &str, grounded: bool) -> i64 {
    let global = state
        .models
        .get(model)
        .map_or(0, |block| block.blocked_until);
    if !grounded {
        return global;
    }
    global.max(
        state
            .models
            .get(&format!("{model} (Google Search)"))
            .map_or(0, |block| block.blocked_until),
    )
}

fn candidates(preferred: &str) -> impl Iterator<Item = &str> {
    [preferred, DEFAULT_MODEL, "gemini-3.1-flash-lite"]
        .into_iter()
        .enumerate()
        .filter(move |(index, model)| {
            ![preferred, DEFAULT_MODEL, "gemini-3.1-flash-lite"][..*index].contains(model)
        })
        .map(|(_, model)| model)
}

fn pacing_remaining(state: &GeminiQuota) -> std::time::Duration {
    state
        .last_call
        .map(|time| std::time::Duration::from_millis(PACING_MS).saturating_sub(time.elapsed()))
        .unwrap_or_default()
}

struct ActiveAttempt<'a, F: Fn()>(&'a F);
impl<F: Fn()> Drop for ActiveAttempt<'_, F> {
    fn drop(&mut self) {
        quota().in_flight = None;
        (self.0)();
    }
}

pub async fn generate<F: Fn()>(
    api_key: &str,
    model: &str,
    contents: Value,
    timeout_ms: u64,
    mode: GroundingMode,
    attempt_budget: usize,
    on_change: F,
) -> Result<(Value, String, u64, usize), String> {
    generate_with_admission(api_key,model,contents,timeout_ms,mode,attempt_budget,on_change,||async {Ok(())}).await
}

/// The existing Gemini engine, with an optional admission check immediately
/// before each actual HTTP request. Interactive callers keep their policy.
pub(crate) async fn generate_with_admission<F:Fn(), G:Fn()->Fut, Fut:std::future::Future<Output=Result<(),String>>>(
    api_key:&str, model:&str, contents:Value, timeout_ms:u64, mode:GroundingMode, attempt_budget:usize, on_change:F, admit:G,
) -> Result<(Value,String,u64,usize),String> {
    tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), async {
        let _turn = GEMINI_TURN.lock().await;

        {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            api_key.hash(&mut hasher);
            let credential = Some(hasher.finish());
            let mut state = quota();
            if state.credential != credential {
                state.models.clear();
                state.project = None;
                state.grounding = None;
                state.last_successful = None;
                state.credential = credential;
            }
            state.preferred = model.trim_start_matches("models/").to_string();
        }
        let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build()
            .map_err(|_| "Unable to initialize Gemini HTTP client".to_string())?;
        let preferred = model.trim_start_matches("models/");
        let mut attempts = 0;
        let mut pacing_delay = 0;
        let mut last_status = 503;
        for &grounded in match mode { GroundingMode::Required => &[true][..], GroundingMode::Preferred => &[true, false][..], GroundingMode::Disabled => &[false][..] } {
            let mut body = json!({ "contents": &contents });
            if grounded {
                body["tools"] = json!([{ "google_search": {} }]);
            } else {
                body["generationConfig"] = json!({ "responseMimeType": "application/json" });
            }
            let mode_budget = if !grounded && attempts > 0 {
                attempt_budget.max(attempts + 1)
            } else {
                attempt_budget
            };
            for model in candidates(preferred) {
                if attempts >= mode_budget { break; }
                let delay = {
                    let state = quota();
                    let now = now_ms();
                    if project_block_until(&state, grounded) > now { break; }
                    if model_block_until(&state, model, grounded) > now { continue; }
                    pacing_remaining(&state)
                };
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                    pacing_delay += delay.as_millis() as u64;
                }
                admit().await?;
                attempts += 1;
                {
                    let mut state = quota();
                    state.in_flight = Some(model.to_string());
                    state.last_call = Some(std::time::Instant::now());
                    state.last_timestamp = now_ms();
                }
                let _active = ActiveAttempt(&on_change);
                on_change();
                let response = client.post(format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"))
                    .header("x-goog-api-key", api_key).json(&body).send().await
                    .map_err(|_| "Gemini request failed (502): network error".to_string())?;
                last_status = response.status().as_u16();
                let headers = response.headers().clone();
                if response.status().is_success() {
                    let data = response.json::<Value>().await.map_err(|_| "Gemini returned invalid JSON".to_string())?;
                    let mut state = quota();
                    state.models.remove(model);
                    if grounded {
                        state.models.remove(&format!("{model} (Google Search)"));
                        state.grounding = None;
                    }
                    state.project = None;
                    state.last_successful = Some(data["modelVersion"].as_str().unwrap_or(model).to_string());
                    return Ok((data, state.last_successful.clone().unwrap_or_else(|| model.to_string()), pacing_delay, attempts - 1));
                }
                if matches!(last_status,400|403) {
                    let data=response.json::<Value>().await.unwrap_or(Value::Null);
                    if data["error"]["details"].as_array().is_some_and(|items|items.iter().any(|v|v["reason"]=="API_KEY_INVALID")) {
                        return Err("Gemini request failed (401): invalid credential".into());
                    }
                    break;
                }
                if !matches!(last_status, 429 | 503 | 404) { break; }
                let data = response.json::<Value>().await.unwrap_or(Value::Null);
                record_block(&mut quota(), model, last_status, grounded, &headers, &data);
            }
        }
        let state = quota();
        let now = now_ms();
        let retry_grounded = matches!(mode, GroundingMode::Required);
        let project_until = project_block_until(&state, retry_grounded);
        let retry_at = candidates(preferred).map(|model| {
            project_until.max(model_block_until(&state, model, retry_grounded))
        }).min().unwrap_or(0);
        if retry_at > now && (project_until > now || state.models.values().any(|block| {
            block.blocked_until > now && !matches!(block.reason, "unavailable" | "overloaded")
        })) { last_status = 429; }
        // One dispatch per enrichment lease. Let the next lease try an eligible
        // alternative, keeping shared project and search quotas authoritative.
        let reason = if attempt_budget==1 && attempts>0 && retry_at<=now && matches!(last_status,429|503|404) {
            " model_fallback"
        } else if state.project.iter().chain(state.grounding.iter()).chain(state.models.values())
            .any(|b| b.reason=="daily_quota" && b.blocked_until==retry_at && retry_at>now) {
            " daily_quota"
        } else {""};
        let retry = chrono::DateTime::from_timestamp_millis(retry_at).filter(|_| retry_at > now)
            .map(|time| format!("; try again after {}", time.to_rfc3339())).unwrap_or_default();
        Err(format!("Gemini request failed ({last_status}){reason}{retry}"))
    }).await.map_err(|_| "Gemini request failed (504): timed out".to_string())?
}

pub fn quota_snapshot() -> Value {
    let state = quota();
    let remaining = pacing_remaining(&state).as_millis() as u64;
    let models: Vec<_> = state.models.iter().map(|(model, block)| json!({
        "model": model, "reason": block.reason, "blockedUntil": block.blocked_until, "observedLimit": block.observed_limit
    })).collect();
    json!({
        "rateLimitRpm": 15, "pacingIntervalMs": PACING_MS, "nextSlotRemainingMs": remaining,
        "isPacingActive": remaining > 0, "lastCallTimestamp": state.last_timestamp,
        "preferredModel": state.preferred, "currentModel": state.in_flight.as_ref().or(state.last_successful.as_ref()),
        "inFlightModel": state.in_flight, "projectBlock": state.project, "groundingBlock": state.grounding, "models": models
    })
}

pub fn set_preferred(model: &str) {
    quota().preferred = model.trim_start_matches("models/").to_string();
}

#[cfg(test)]
mod gemini_tests {
    use super::*;

    #[test]
    fn enrichment_admission_rejects_before_http_dispatch() {
        let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let admissions=std::sync::atomic::AtomicUsize::new(0);
        let result=rt.block_on(generate_with_admission("synthetic-not-a-real-key",DEFAULT_MODEL,json!([]),20_000,GroundingMode::Required,1,|| {},||async {admissions.fetch_add(1,std::sync::atomic::Ordering::SeqCst);Err("test admission denied".into())}));
        assert_eq!(result.unwrap_err(),"test admission denied");
        assert_eq!(admissions.load(std::sync::atomic::Ordering::SeqCst),1);
    }

    #[test]
    fn grounded_overload_leaves_the_next_model_eligible() {
        let preferred = "gemini-3.8-flash";
        let mut state = GeminiQuota::default();
        record_block(
            &mut state,
            preferred,
            503,
            true,
            &reqwest::header::HeaderMap::new(),
            &json!({"error": {"code": 503, "status": "UNAVAILABLE"}}),
        );
        let now = now_ms();
        assert!(model_block_until(&state, preferred, true) > now);
        assert_eq!(project_block_until(&state, true), 0);
        assert_eq!(
            candidates(preferred).find(|model| model_block_until(&state, model, true) <= now),
            Some(DEFAULT_MODEL),
        );
    }

    #[test]
    fn daily_quota_resets_at_pacific_midnight_across_dst() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-01T07:00:00Z")
            .unwrap()
            .timestamp_millis();
        let reset = chrono::DateTime::parse_from_rfc3339("2026-11-02T08:00:00Z")
            .unwrap()
            .timestamp_millis();
        let violation =
            json!({ "quotaId": "GenerateRequestsPerDayPerProjectPerModel", "quotaValue": "20" });
        let block = quota_block(429, now, 2_000, &[&violation], None);
        assert_eq!(block.reason, "daily_quota");
        assert_eq!(block.blocked_until, reset);
        assert_eq!(block.observed_limit.as_deref(), Some("20"));
    }

    #[test]
    fn quota_blocks_alias_and_canonical_model_without_blocking_other_models() {
        let mut state = GeminiQuota::default();
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("retry-after", "120".parse().unwrap());
        let data = json!({ "error": { "details": [
            { "@type": "type.googleapis.com/google.rpc.QuotaFailure", "violations": [
                { "quotaId": "GenerateRequestsPerMinutePerProjectPerModel", "quotaDimensions": { "model": DEFAULT_MODEL } }
            ] },
            { "@type": "type.googleapis.com/google.rpc.RetryInfo", "retryDelay": "90.5s" }
        ] } });
        let before = now_ms();
        record_block(&mut state, "model-alias", 429, false, &headers, &data);
        let until = model_block_until(&state, "model-alias", false);
        assert!(until >= before + 120_000);
        assert_eq!(until, model_block_until(&state, DEFAULT_MODEL, false));
        assert_eq!(model_block_until(&state, "gemini-3.1-flash-lite", false), 0);
        assert_eq!(project_block_until(&state, false), 0);
    }

    #[test]
    fn search_quota_does_not_block_ordinary_inference() {
        let mut state = GeminiQuota::default();
        let data = json!({ "error": { "details": [
            { "@type": "type.googleapis.com/google.rpc.QuotaFailure", "violations": [
                { "quotaId": "GroundingRequestsPerDayPerProject" }
            ] }
        ] } });
        record_block(
            &mut state,
            DEFAULT_MODEL,
            429,
            true,
            &Default::default(),
            &data,
        );
        assert!(project_block_until(&state, true) > now_ms());
        assert_eq!(project_block_until(&state, false), 0);
        assert_eq!(model_block_until(&state, DEFAULT_MODEL, false), 0);
    }

    #[test]
    fn grounded_429_without_quota_failure_details_blocks_grounding_and_allows_ungrounded_fallback()
    {
        let mut state = GeminiQuota::default();
        let data = json!({ "error": {
            "code": 429,
            "message": "You exceeded your current quota, please check your plan and billing details.",
            "status": "RESOURCE_EXHAUSTED",
            "details": [{ "@type": "type.googleapis.com/google.rpc.Help" }]
        } });
        record_block(
            &mut state,
            "gemini-flash-lite-latest",
            429,
            true,
            &Default::default(),
            &data,
        );
        assert!(project_block_until(&state, true) > now_ms());
        assert_eq!(project_block_until(&state, false), 0);
        assert_eq!(
            model_block_until(&state, "gemini-flash-lite-latest", false),
            0
        );
        assert_eq!(model_block_until(&state, DEFAULT_MODEL, false), 0);
    }
}

/// Extract only provider-supplied web citations, never URLs from generated text.
pub fn grounding_sources(data: &Value) -> Vec<String> {
    data["candidates"][0]["groundingMetadata"]["groundingChunks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|chunk| chunk["web"]["uri"].as_str())
        .filter(|uri| {
            reqwest::Url::parse(uri).ok().is_some_and(|u| {
                u.scheme() == "https"
                    && u.host_str().is_some_and(|h| {
                        h.contains('.')
                            && h.parse::<std::net::IpAddr>().is_err()
                            && !h.eq_ignore_ascii_case("localhost")
                    })
                    && u.username().is_empty()
                    && u.password().is_none()
            })
        })
        .map(str::to_owned)
        .collect()
}
#[cfg(test)]
mod grounding_source_tests {
    use super::*;

    #[test]
    fn only_https_provider_web_chunks_are_sources() {
        let data = json!({"candidates": [{"content": {"parts": [{"text": "https://invented.example"}]}, "groundingMetadata": {"groundingChunks": [
            {"web": {"uri": "https://example.org/release"}},
            {"web": {"uri": "http://example.org/insecure"}},
            {"web": {"uri": "https://127.0.0.1/private"}},
            {"web": {"uri": "https://user@example.org/credentials"}},
            {"retrievedContext": {"uri": "https://example.org/not-web"}}
        ]}}]});
        assert_eq!(
            grounding_sources(&data),
            vec!["https://example.org/release"]
        );
        assert!(grounding_sources(
            &json!({"candidates": [{"content": {"parts": [{"text": "https://example.org"}]}}]})
        )
        .is_empty());
    }
}
