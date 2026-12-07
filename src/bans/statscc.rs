//! Client for the official stats.cc Rainbow Six Siege API.
//!
//! * `POST /v2/profiles/batch` takes up to ten profile IDs and counts as one request, so
//!   checking 100 accounts is ten calls, run a few at a time.
//! * Unknown profiles are simply absent from the reply; we report them as `NotTracked`.
//! * The API key goes in the `X-Api-Key` header. At the time of writing the API still answers
//!   without one (rate-limited per address) but announces that keys will become mandatory, so
//!   the key is optional here and a 401 is reported clearly instead of silently misread.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use serde::Deserialize;

use super::{BanReport, BanStatus};

pub const DEFAULT_BASE_URL: &str = "https://api.stats.cc/siege";
/// The API's cap on profile IDs per batch request.
pub const BATCH_SIZE: usize = 10;
/// Concurrent batch requests. Kept low: the API rate-limits per key/address.
pub const DEFAULT_WORKERS: usize = 3;
const MAX_ATTEMPTS: u32 = 3;
const MAX_RETRY_WAIT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------------------------
// Wire types. Every field is optional so an API addition or omission never breaks decoding.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
pub struct Ban {
    #[serde(default)]
    reason: Option<serde_json::Value>,
    #[serde(default)]
    created_at: Option<String>,
    /// Absent while the ban is active.
    #[serde(default)]
    expired_at: Option<String>,
}

impl Ban {
    fn is_active(&self) -> bool {
        self.expired_at.is_none()
    }

    fn reason_text(&self) -> String {
        match &self.reason {
            Some(serde_json::Value::String(s)) => s.clone(),
            _ => String::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub username: Option<String>,
    /// True when Ubisoft has an unexpired cheating ban on the profile; absent otherwise.
    #[serde(default)]
    is_cheating_banned: Option<bool>,
    #[serde(default)]
    bans: Option<Vec<Ban>>,
    /// Bans from third-party providers.
    #[serde(default)]
    external_bans: Option<Vec<Ban>>,
}

pub fn classify(profile: &Profile) -> BanStatus {
    let bans = profile.bans.as_deref().unwrap_or_default();
    if let Some(ban) = bans.iter().find(|b| b.is_active()) {
        return BanStatus::Banned { reason: ban.reason_text(), since: ban.created_at.clone() };
    }
    if profile.is_cheating_banned == Some(true) {
        return BanStatus::Banned { reason: "cheating".into(), since: None };
    }
    let external = profile.external_bans.as_deref().unwrap_or_default();
    if let Some(ban) = external.iter().find(|b| b.is_active()) {
        return BanStatus::Flagged { reason: ban.reason_text() };
    }
    BanStatus::NotBanned
}

pub fn parse_profiles(body: &str) -> Result<Vec<Profile>, ApiError> {
    serde_json::from_str(body).map_err(|e| ApiError::BadResponse(e.to_string()))
}

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// 401: the API key is missing, unknown, revoked or expired.
    KeyRejected,
    /// 403: the key is valid but may not do this (scope, IP allow-list, revoked application).
    AccessDenied(String),
    /// 429 `quota_exceeded`: the daily/monthly quota is spent.
    QuotaExceeded { retry_after_secs: Option<u64> },
    /// 429/5xx that outlasted our retries.
    Unavailable(String),
    /// DNS, TLS, timeout, ...
    Network(String),
    /// Any other non-2xx status.
    Http { status: u16, message: String },
    /// A 2xx body that was not the documented JSON.
    BadResponse(String),
}

impl ApiError {
    /// Errors that will repeat for every remaining request, so the whole run should stop.
    pub fn is_fatal(&self) -> bool {
        matches!(self, Self::KeyRejected | Self::AccessDenied(_) | Self::QuotaExceeded { .. })
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyRejected => {
                f.write_str("stats.cc rejected the API key (missing, revoked or expired). Set a new key in Settings.")
            }
            Self::AccessDenied(msg) => write!(f, "stats.cc denied access: {msg}"),
            Self::QuotaExceeded { retry_after_secs: Some(s) } => {
                write!(f, "stats.cc quota used up; resets in about {}h", s / 3600 + 1)
            }
            Self::QuotaExceeded { retry_after_secs: None } => f.write_str("stats.cc quota used up"),
            Self::Unavailable(msg) => write!(f, "stats.cc is unavailable or rate limiting: {msg}"),
            Self::Network(msg) => write!(f, "network error: {msg}"),
            Self::Http { status, message } => write!(f, "stats.cc returned {status}: {message}"),
            Self::BadResponse(msg) => write!(f, "unexpected response from stats.cc: {msg}"),
        }
    }
}

impl std::error::Error for ApiError {}

// ---------------------------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------------------------

pub struct Client {
    agent: ureq::Agent,
    base_url: String,
    api_key: Option<String>,
}

enum Attempt {
    Ok(String),
    Status { code: u16, retry_after: Option<u64>, body: String },
    Transport(String),
}

impl Client {
    pub fn new(api_key: Option<String>) -> Self {
        Self::with_base_url(DEFAULT_BASE_URL, api_key)
    }

    pub fn with_base_url(base_url: &str, api_key: Option<String>) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("R6Fixer/", env!("CARGO_PKG_VERSION")))
            .build();
        Self {
            agent,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()),
        }
    }

    fn attempt(&self, ids: &[String]) -> Attempt {
        let mut request =
            self.agent.post(&format!("{}/v2/profiles/batch", self.base_url)).set("Accept", "application/json");
        if let Some(key) = &self.api_key {
            request = request.set("X-Api-Key", key);
        }
        match request.send_json(serde_json::json!({ "profile_ids": ids })) {
            Ok(response) => match response.into_string() {
                Ok(body) => Attempt::Ok(body),
                Err(e) => Attempt::Transport(e.to_string()),
            },
            Err(ureq::Error::Status(code, response)) => {
                let retry_after = response.header("retry-after").and_then(|v| v.trim().parse().ok());
                Attempt::Status { code, retry_after, body: response.into_string().unwrap_or_default() }
            }
            Err(ureq::Error::Transport(t)) => Attempt::Transport(t.to_string()),
        }
    }

    /// Look up up to [`BATCH_SIZE`] profiles. Unknown IDs are missing from the result.
    pub fn lookup(&self, ids: &[String]) -> Result<Vec<Profile>, ApiError> {
        debug_assert!(ids.len() <= BATCH_SIZE);
        let mut attempt = 0;
        loop {
            attempt += 1;
            let (wait, give_up_as) = match self.attempt(ids) {
                Attempt::Ok(body) => return parse_profiles(&body),
                Attempt::Transport(msg) => (backoff(attempt), ApiError::Network(msg)),
                Attempt::Status { code, retry_after, body } => {
                    let (kind, message) = error_body(&body);
                    match code {
                        404 => return Ok(Vec::new()),
                        401 => return Err(ApiError::KeyRejected),
                        403 => return Err(ApiError::AccessDenied(message)),
                        429 if kind == "quota_exceeded" => {
                            return Err(ApiError::QuotaExceeded { retry_after_secs: retry_after });
                        }
                        429 | 500..=599 => {
                            let wait = retry_after.map(Duration::from_secs).unwrap_or_else(|| backoff(attempt));
                            (wait, ApiError::Unavailable(format!("HTTP {code} {message}").trim().to_string()))
                        }
                        _ => return Err(ApiError::Http { status: code, message }),
                    }
                }
            };
            if attempt >= MAX_ATTEMPTS || wait > MAX_RETRY_WAIT {
                return Err(give_up_as);
            }
            thread::sleep(wait);
        }
    }
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(500 * 2u64.pow(attempt - 1))
}

/// `{"kind": "...", "message": "..."}`, the API's error body.
fn error_body(body: &str) -> (String, String) {
    let value: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let field = |name: &str| value.get(name).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    (field("kind"), field("message"))
}

// ---------------------------------------------------------------------------------------------
// Checking many accounts
// ---------------------------------------------------------------------------------------------

fn reports_for_chunk(chunk: &[String], profiles: Vec<Profile>) -> HashMap<String, BanReport> {
    let by_id: HashMap<String, Profile> = profiles.into_iter().map(|p| (p.id.to_lowercase(), p)).collect();
    chunk
        .iter()
        .map(|id| {
            let report = match by_id.get(&id.to_lowercase()) {
                Some(profile) => BanReport { status: classify(profile), username: profile.username.clone() },
                None => BanReport::status_only(BanStatus::NotTracked),
            };
            (id.clone(), report)
        })
        .collect()
}

fn failed_reports(chunk: &[String], reason: &str) -> HashMap<String, BanReport> {
    chunk.iter().map(|id| (id.clone(), BanReport::status_only(BanStatus::Failed(reason.to_string())))).collect()
}

/// Check every ID, [`BATCH_SIZE`] per request, with up to `workers` requests in flight.
///
/// `on_batch` is called from worker threads as each request finishes, so a UI can fill in rows
/// progressively. After a fatal error (bad key, quota) no further requests are sent and the
/// remaining IDs are reported as failed with that error.
pub fn check_all(
    client: &Client,
    ids: &[String],
    workers: usize,
    on_batch: &(dyn Fn(&HashMap<String, BanReport>) + Sync),
) -> HashMap<String, BanReport> {
    let chunks: Vec<&[String]> = ids.chunks(BATCH_SIZE).collect();
    let next = AtomicUsize::new(0);
    let fatal: Mutex<Option<String>> = Mutex::new(None);
    let all: Mutex<HashMap<String, BanReport>> = Mutex::new(HashMap::new());

    thread::scope(|scope| {
        for _ in 0..workers.clamp(1, chunks.len().max(1)) {
            scope.spawn(|| {
                while let Some(chunk) = chunks.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let stopped = fatal.lock().unwrap().clone();
                    let reports = match stopped {
                        Some(reason) => failed_reports(chunk, &reason),
                        None => match client.lookup(chunk) {
                            Ok(profiles) => reports_for_chunk(chunk, profiles),
                            Err(error) => {
                                if error.is_fatal() {
                                    *fatal.lock().unwrap() = Some(error.to_string());
                                }
                                failed_reports(chunk, &error.to_string())
                            }
                        },
                    };
                    on_batch(&reports);
                    all.lock().unwrap().extend(reports);
                }
            });
        }
    });

    all.into_inner().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{reply, serve};

    const BANNED: &str = include_str!("../../tests/fixtures/banned_profile.json");
    const CLEAN: &str = include_str!("../../tests/fixtures/clean_profile.json");
    const ID_BANNED: &str = "49c2bf13-d7de-4833-8394-336cf6ef8e9d";
    const ID_CLEAN: &str = "d9eb42a0-9054-4b22-adff-978e70bfc9d4";
    const ID_UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

    fn profile(json: &str) -> Profile {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn banned_fixture_is_banned_with_reason_and_date() {
        let status = classify(&profile(BANNED));
        assert_eq!(
            status,
            BanStatus::Banned { reason: "cheating".into(), since: Some("2026-10-18T18:01:51.440Z".into()) }
        );
        assert_eq!(status.label(), "Banned (cheating)");
    }

    #[test]
    fn clean_fixture_is_not_banned() {
        assert_eq!(classify(&profile(CLEAN)), BanStatus::NotBanned);
    }

    #[test]
    fn expired_bans_do_not_count() {
        let p = profile(r#"{"id":"x","bans":[{"reason":"cheating","created_at":"a","expired_at":"b"}]}"#);
        assert_eq!(classify(&p), BanStatus::NotBanned);
    }

    #[test]
    fn cheating_flag_alone_is_enough() {
        let p = profile(r#"{"id":"x","is_cheating_banned":true}"#);
        assert!(classify(&p).is_banned());
    }

    #[test]
    fn external_only_ban_is_flagged_not_banned() {
        let p = profile(r#"{"id":"x","bans":[],"external_bans":[{"reason":"cheating"}]}"#);
        let status = classify(&p);
        assert_eq!(status, BanStatus::Flagged { reason: "cheating".into() });
        assert!(!status.is_banned());
    }

    #[test]
    fn tolerates_nulls_and_missing_fields() {
        let p = profile(r#"{"id":"x","bans":null,"external_bans":null,"username":null}"#);
        assert_eq!(classify(&p), BanStatus::NotBanned);
    }

    #[test]
    fn chunk_reports_fill_in_untracked_ids_and_usernames() {
        let ids: Vec<String> = [ID_BANNED, ID_CLEAN, ID_UNKNOWN].map(String::from).into();
        let profiles = vec![profile(BANNED), profile(CLEAN)];
        let reports = reports_for_chunk(&ids, profiles);
        assert!(reports[ID_BANNED].status.is_banned());
        assert_eq!(reports[ID_BANNED].username.as_deref(), Some("Ayako.RadianX"));
        assert_eq!(reports[ID_CLEAN].status, BanStatus::NotBanned);
        assert_eq!(reports[ID_UNKNOWN].status, BanStatus::NotTracked);
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn lookup_sends_key_and_ids_and_parses_the_batch() {
        let body = format!("[{BANNED},{CLEAN}]");
        let (url, seen) = serve(vec![reply(200, &body)]);
        let client = Client::with_base_url(&url, Some("  scc_test  ".into()));
        let profiles = client.lookup(&ids(&[ID_BANNED, ID_CLEAN, ID_UNKNOWN])).unwrap();
        assert_eq!(profiles.len(), 2);

        let request = seen.lock().unwrap()[0].to_lowercase();
        assert!(request.starts_with("post /v2/profiles/batch "), "{request}");
        assert!(request.contains("x-api-key: scc_test\r\n"));
        assert!(request.contains(ID_UNKNOWN));
    }

    #[test]
    fn no_key_means_no_header() {
        let (url, seen) = serve(vec![reply(200, "[]")]);
        Client::with_base_url(&url, Some("   ".into())).lookup(&ids(&[ID_CLEAN])).unwrap();
        assert!(!seen.lock().unwrap()[0].to_lowercase().contains("x-api-key"));
    }

    #[test]
    fn rate_limit_is_retried_after_retry_after() {
        let limited = reply(429, r#"{"kind":"rate_limited","message":"Too many requests"}"#).header("Retry-After", "0");
        let (url, seen) = serve(vec![limited, reply(200, &format!("[{CLEAN}]"))]);
        let profiles = Client::with_base_url(&url, None).lookup(&ids(&[ID_CLEAN])).unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn unauthorized_is_reported_without_retrying() {
        let (url, seen) = serve(vec![reply(401, r#"{"kind":"unauthorized","message":"Unauthorized"}"#)]);
        let error = Client::with_base_url(&url, Some("bad".into())).lookup(&ids(&[ID_CLEAN])).unwrap_err();
        assert_eq!(error, ApiError::KeyRejected);
        assert!(error.is_fatal());
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn quota_exhaustion_is_fatal_and_not_retried() {
        let spent = reply(429, r#"{"kind":"quota_exceeded","message":"spent"}"#).header("Retry-After", "7200");
        let (url, seen) = serve(vec![spent]);
        let error = Client::with_base_url(&url, None).lookup(&ids(&[ID_CLEAN])).unwrap_err();
        assert_eq!(error, ApiError::QuotaExceeded { retry_after_secs: Some(7200) });
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn all_unknown_ids_may_come_back_as_404() {
        let (url, _) = serve(vec![reply(404, r#"{"kind":"unknown_profile","message":"Profile not found"}"#)]);
        assert!(Client::with_base_url(&url, None).lookup(&ids(&[ID_UNKNOWN])).unwrap().is_empty());
    }

    #[test]
    fn check_all_splits_into_batches_and_stops_after_a_fatal_error() {
        // 25 ids -> 3 batches. The first batch is rejected; later ones must not hit the network.
        let all_ids: Vec<String> = (0..25).map(|i| format!("00000000-0000-4000-8000-{i:012}")).collect();
        let (url, seen) = serve(vec![reply(401, "{}")]);
        let client = Client::with_base_url(&url, None);
        let batches = AtomicUsize::new(0);
        let reports = check_all(&client, &all_ids, 1, &|_| {
            batches.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(batches.load(Ordering::SeqCst), 3);
        assert_eq!(reports.len(), 25);
        assert!(reports.values().all(|r| matches!(&r.status, BanStatus::Failed(m) if m.contains("API key"))));
        assert_eq!(seen.lock().unwrap().len(), 1, "only the first batch was sent");
    }

    #[test]
    fn check_all_collects_results_across_batches() {
        let all_ids: Vec<String> = (0..12).map(|i| format!("00000000-0000-4000-8000-{i:012}")).collect();
        let (url, seen) = serve(vec![reply(200, "[]"), reply(200, &format!("[{CLEAN}]"))]);
        let mut with_clean = all_ids.clone();
        with_clean[11] = ID_CLEAN.to_string();
        let reports = check_all(&Client::with_base_url(&url, None), &with_clean, 1, &|_| {});
        assert_eq!(reports.len(), 12);
        assert_eq!(reports[ID_CLEAN].status, BanStatus::NotBanned);
        assert_eq!(reports[&all_ids[0]].status, BanStatus::NotTracked);
        assert_eq!(seen.lock().unwrap().len(), 2);
    }
}
