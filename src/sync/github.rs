//! GitHub's device sign-in and the gist API: only the `gist` scope, and no
//! client secret, since a desktop app can't keep one.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::Duration;

use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Snekkie's OAuth app. Public by design: device sign-in needs no secret.
pub const CLIENT_ID: &str = "Ov23lig06fm53gNt2cif";
const SCOPE: &str = "gist";
const DESCRIPTION: &str = "Snekkie sync";
pub const FILE: &str = "snekkie-sync.json";
const API: &str = "https://api.github.com";
const MAX_READ_BYTES: u64 = 32 * 1024 * 1024;
/// Renew this long before the token would expire.
const REFRESH_MARGIN_SECS: i64 = 5 * 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    pub access: String,
    /// Empty when GitHub issued a token that doesn't expire.
    #[serde(default)]
    pub refresh: String,
    /// Unix seconds; 0 means it doesn't expire.
    #[serde(default)]
    pub expires_at: i64,
}

impl Tokens {
    pub fn needs_refresh(&self, now: i64) -> bool {
        !self.refresh.is_empty() && self.expires_at != 0 && now + REFRESH_MARGIN_SECS >= self.expires_at
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u64,
    pub expires_in: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Poll {
    Pending,
    /// Wait this many more seconds between polls.
    SlowDown(u64),
    Done(Tokens),
    Failed(String),
}

#[cfg(test)]
thread_local! {
    static TEST_API_PORT: std::cell::Cell<Option<u16>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn with_test_api<T>(port: u16, run: impl FnOnce() -> T) -> T {
    struct Reset(Option<u16>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_API_PORT.set(self.0);
        }
    }
    let _reset = Reset(TEST_API_PORT.replace(Some(port)));
    run()
}

fn api_base() -> Cow<'static, str> {
    #[cfg(test)]
    if let Some(port) = TEST_API_PORT.get() {
        return format!("http://127.0.0.1:{port}").into();
    }
    Cow::Borrowed(API)
}

fn agent() -> ureq::Agent {
    #[cfg(test)]
    if TEST_API_PORT.get().is_some() {
        fn loopback_only(
            request: ureq::http::Request<ureq::SendBody>,
            next: ureq::middleware::MiddlewareNext<'_>,
        ) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
            assert_eq!(request.uri().host(), Some("127.0.0.1"));
            assert_eq!(request.uri().port_u16(), TEST_API_PORT.get());
            next.handle(request)
        }
        return ureq::Agent::config_builder()
            .https_only(false)
            .proxy(None)
            .max_redirects(0)
            .middleware(loopback_only)
            .build()
            .new_agent();
    }
    crate::update::agent(true)
}

fn failed(e: &ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(401) => "GitHub no longer accepts this sign-in. Sign in again.".into(),
        ureq::Error::StatusCode(404) => "GitHub could not find the sync gist. Try again.".into(),
        other => format!("could not reach GitHub ({other})"),
    }
}

fn status_message(status: u16, headers: &ureq::http::HeaderMap) -> Option<&'static str> {
    match status {
        401 => Some("GitHub no longer accepts this sign-in. Sign in again."),
        404 => Some("GitHub could not find the sync gist. Try again."),
        429 => Some("GitHub is limiting requests. Try again in a few minutes."),
        403 if headers.get("x-ratelimit-remaining").and_then(|value| value.to_str().ok()) == Some("0")
            || headers.contains_key("retry-after") =>
        {
            Some("GitHub is limiting requests. Try again in a few minutes.")
        }
        403 => Some("GitHub refused access to gists. Sign in again and allow gist access."),
        200..=299 => None,
        // Statuses are no longer errors on their own, so nothing else may pass as success.
        _ => Some("GitHub could not complete the request. Try again later."),
    }
}

pub(super) fn skew_seconds(date_header: &str, now: i64) -> Option<i64> {
    let server = DateTime::parse_from_rfc2822(date_header).ok()?.timestamp();
    Some(now - server)
}

pub(super) fn clock_error(date_header: &str, now: i64) -> Option<String> {
    let skew = skew_seconds(date_header, now)?;
    if skew.abs() <= 5 * 60 {
        return None;
    }
    let minutes = (skew.abs() as f64 / 60.0).round() as i64;
    let direction = if skew > 0 { "ahead" } else { "behind" };
    Some(format!(
        "This computer's clock is {minutes} minutes {direction} of GitHub's. Correct the clock, then sync again."
    ))
}

fn check_clock(headers: &ureq::http::HeaderMap) -> Result<(), String> {
    let Some(date) = headers.get("date").and_then(|value| value.to_str().ok()) else {
        return Ok(());
    };
    clock_error(date, super::now()).map_or(Ok(()), Err)
}

fn post_form(url: &str, form: &[(&str, &str)]) -> Result<Value, String> {
    let mut response = agent()
        .post(url)
        .header("Accept", "application/json")
        .config()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .send_form(form.iter().copied())
        .map_err(|e| failed(&e))?;
    if let Some(message) = status_message(response.status().as_u16(), response.headers()) {
        return Err(message.into());
    }
    // Sign-in is safe with a wrong clock; only gist requests are checked.
    response.body_mut().read_json().map_err(|e| failed(&e))
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

pub fn parse_device_code(value: &Value) -> Result<DeviceCode, String> {
    let missing = || match text(value, "error") {
        Some(error) if error == "device_flow_disabled" => "device sign-in is turned off for this app".to_string(),
        Some(error) => format!("GitHub refused to start sign-in ({error})"),
        None => "GitHub sent an unexpected answer".to_string(),
    };
    Ok(DeviceCode {
        device_code: text(value, "device_code").ok_or_else(missing)?,
        user_code: text(value, "user_code").ok_or_else(missing)?,
        verification_uri: text(value, "verification_uri").unwrap_or_else(|| "https://github.com/login/device".into()),
        interval: value.get("interval").and_then(Value::as_u64).unwrap_or(5).max(1),
        expires_in: value.get("expires_in").and_then(Value::as_u64).unwrap_or(900),
    })
}

/// Read a token answer, for sign-in and renewal alike.
pub fn parse_token(value: &Value, now: i64) -> Poll {
    if let Some(access) = text(value, "access_token") {
        let scopes = text(value, "scope").unwrap_or_default();
        if !scopes.split([',', ' ']).any(|s| s == SCOPE) {
            return Poll::Failed("GitHub did not allow access to gists".into());
        }
        let expires_in = value.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
        return Poll::Done(Tokens {
            access,
            refresh: text(value, "refresh_token").unwrap_or_default(),
            expires_at: if expires_in > 0 { now + expires_in } else { 0 },
        });
    }
    match text(value, "error").as_deref() {
        Some("authorization_pending") => Poll::Pending,
        Some("slow_down") => Poll::SlowDown(value.get("interval").and_then(Value::as_u64).unwrap_or(10)),
        Some("expired_token") => Poll::Failed("The code expired. Start sign-in again.".into()),
        Some("access_denied") => Poll::Failed("Sign-in was cancelled on GitHub.".into()),
        Some("bad_refresh_token") => Poll::Failed("GitHub no longer accepts this sign-in. Sign in again.".into()),
        Some(other) => Poll::Failed(format!("GitHub refused sign-in ({other})")),
        None => Poll::Failed("GitHub sent an unexpected answer".into()),
    }
}

pub fn start_device_flow() -> Result<DeviceCode, String> {
    parse_device_code(&post_form(
        "https://github.com/login/device/code",
        &[("client_id", CLIENT_ID), ("scope", SCOPE)],
    )?)
}

pub fn poll_device_flow(device_code: &str) -> Poll {
    match post_form(
        "https://github.com/login/oauth/access_token",
        &[
            ("client_id", CLIENT_ID),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ],
    ) {
        Ok(value) => parse_token(&value, super::now()),
        Err(error) => Poll::Failed(error),
    }
}

/// Swap the refresh token for new tokens. GitHub needs no secret for
/// tokens that came from device sign-in.
pub fn refresh(tokens: &Tokens) -> Result<Tokens, String> {
    let value = post_form(
        "https://github.com/login/oauth/access_token",
        &[("client_id", CLIENT_ID), ("grant_type", "refresh_token"), ("refresh_token", &tokens.refresh)],
    )?;
    match parse_token(&value, super::now()) {
        Poll::Done(tokens) => Ok(tokens),
        Poll::Failed(error) => Err(error),
        _ => Err("GitHub sent an unexpected answer".into()),
    }
}

fn api(method: &str, path: &str, token: &str, body: Option<Value>) -> Result<Value, String> {
    let url = format!("{}{path}", api_base());
    let auth = format!("Bearer {token}");
    let agent = agent();
    let result = match (method, body) {
        ("GET", _) => agent
            .get(&url)
            .header("Authorization", &auth)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .config()
            .timeout_global(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .build()
            .call(),
        (method, body) => {
            let request = if method == "PATCH" { agent.patch(&url) } else { agent.post(&url) };
            request
                .header("Authorization", &auth)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .config()
                .timeout_global(Some(Duration::from_secs(60)))
                .http_status_as_error(false)
                .build()
                .send_json(body.unwrap_or(Value::Null))
        }
    };
    let mut response = result.map_err(|e| failed(&e))?;
    if let Some(message) = status_message(response.status().as_u16(), response.headers()) {
        return Err(message.into());
    }
    check_clock(response.headers())?;
    response.body_mut().with_config().limit(MAX_READ_BYTES).read_json().map_err(|e| failed(&e))
}

pub(super) fn check_upload_size(bytes: usize) -> Result<(), String> {
    if bytes as u64 > MAX_READ_BYTES {
        return Err("The encrypted sync file exceeds the 32 MiB read limit.".into());
    }
    Ok(())
}

fn matches(gist: &Value) -> bool {
    gist.get("public").and_then(Value::as_bool) == Some(false)
        && gist.get("description").and_then(Value::as_str) == Some(DESCRIPTION)
        && gist.get("files").and_then(|f| f.get(FILE)).is_some()
}

fn matching_ids(gists: &[Value]) -> impl Iterator<Item = String> {
    gists.iter().filter(|gist| matches(gist)).filter_map(|gist| text(gist, "id"))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Gist {
    pub id: String,
    pub content: String,
    pub revision: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Search {
    pub gist: Option<Gist>,
    pub duplicates: Vec<Gist>,
    pub discovered_at: Option<i64>,
}

#[derive(Debug)]
pub(super) struct Write {
    pub id: String,
    pub history: Vec<String>,
}

impl Write {
    pub fn intervening(&self, base: Option<&str>) -> &[String] {
        let Some(index) = base.and_then(|base| self.history.iter().position(|sha| sha == base)) else {
            return &[];
        };
        // History is newest first; both endpoints belong to this sync.
        self.history.get(1..index).unwrap_or_default()
    }
}

fn revisions(gist: &Value) -> impl Iterator<Item = String> {
    gist.get("history").and_then(Value::as_array).into_iter().flatten().map_while(|entry| text(entry, "version"))
}

pub(super) fn find_gist(token: &str, cached_id: Option<&str>, last_discovered_at: i64) -> Result<Search, String> {
    // shortcut: only discovery scans the newest 1000 gists; a valid cached id uses a direct GET.
    find_gist_with(
        cached_id,
        last_discovered_at,
        crate::sync::now(),
        |id| matching_gist(get_gist(token, id, None)?),
        |page| api("GET", &format!("/gists?per_page=100&page={page}"), token, None),
    )
}

fn find_gist_with(
    cached_id: Option<&str>,
    last_discovered_at: i64,
    now: i64,
    mut get: impl FnMut(&str) -> Result<Option<Gist>, String>,
    mut list: impl FnMut(usize) -> Result<Value, String>,
) -> Result<Search, String> {
    let discover = cached_id.is_none() || now.saturating_sub(last_discovered_at) > 24 * 60 * 60;
    if !discover
        && let Some(id) = cached_id
        && let Some(gist) = get(id)?
    {
        return Ok(Search { gist: Some(gist), duplicates: Vec::new(), discovered_at: None });
    }
    let mut ids = BTreeSet::new();
    for page in 1..=10 {
        let list = list(page)?;
        let gists = list.as_array().ok_or("GitHub sent an unexpected gist list")?;
        ids.extend(matching_ids(gists));
        if gists.len() < 100 {
            break;
        }
    }
    let mut found = Search { discovered_at: Some(now), ..Search::default() };
    for id in ids {
        if let Some(gist) = get(&id)? {
            if found.gist.is_none() {
                found.gist = Some(gist);
            } else {
                found.duplicates.push(gist);
            }
        }
    }
    Ok(found)
}

fn get_gist(token: &str, id: &str, revision: Option<&str>) -> Result<Option<Value>, String> {
    let valid = |segment: &str| !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_alphanumeric());
    if !valid(id) || revision.is_some_and(|sha| !valid(sha)) {
        return Ok(None);
    }
    let mut url = format!("{}/gists/{id}", api_base());
    if let Some(sha) = revision {
        url.push('/');
        url.push_str(sha);
    }
    let mut response = match agent()
        .get(&url)
        .header("Authorization", format!("Bearer {token}"))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .config()
        .timeout_global(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .build()
        .call()
    {
        Ok(response) => response,
        Err(error) => return Err(failed(&error)),
    };
    match response.status().as_u16() {
        404 => return Ok(None),
        status => {
            if let Some(message) = status_message(status, response.headers()) {
                return Err(message.into());
            }
            check_clock(response.headers())?;
        }
    }
    response.body_mut().with_config().limit(MAX_READ_BYTES).read_json().map(Some).map_err(|e| failed(&e))
}

fn matching_gist(gist: Option<Value>) -> Result<Option<Gist>, String> {
    gist.filter(matches).map(read_gist).transpose()
}

fn read_gist(gist: Value) -> Result<Gist, String> {
    Ok(Gist {
        id: text(&gist, "id").ok_or("GitHub did not return the sync gist id")?,
        content: file_content(gist.get("files").and_then(|f| f.get(FILE)).ok_or("the sync gist has no Snekkie file")?)?,
        revision: revisions(&gist).next(),
    })
}

fn file_content(file: &Value) -> Result<String, String> {
    if file.get("truncated").and_then(Value::as_bool) == Some(true) {
        let raw = text(file, "raw_url").ok_or("the sync gist is too large to read")?;
        let mut response = agent().get(&raw).call().map_err(|e| failed(&e))?;
        response.body_mut().with_config().limit(MAX_READ_BYTES).read_to_string().map_err(|e| failed(&e))
    } else {
        Ok(text(file, "content").unwrap_or_default())
    }
}

pub(super) fn read_revision(token: &str, id: &str, sha: &str) -> Result<Option<String>, String> {
    let gist = get_gist(token, id, Some(sha))?;
    gist.as_ref().and_then(|gist| gist.get("files")?.get(FILE)).map(file_content).transpose()
}

pub(super) fn create_gist(token: &str, content: &str) -> Result<Write, String> {
    let body = json!({ "description": DESCRIPTION, "public": false, "files": { FILE: { "content": content } } });
    let gist = api("POST", "/gists", token, Some(body))?;
    let id = text(&gist, "id").ok_or("GitHub did not return the new sync gist id")?;
    Ok(Write { id, history: revisions(&gist).collect() })
}

pub(super) fn update_gist(token: &str, id: &str, content: &str) -> Result<Write, String> {
    let body = json!({ "files": { FILE: { "content": content } } });
    let gist = api("PATCH", &format!("/gists/{id}"), token, Some(body))?;
    Ok(Write { id: id.to_owned(), history: revisions(&gist).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_messages_distinguish_rate_limits_from_refused_access() {
        let rate_limited = "GitHub is limiting requests. Try again in a few minutes.";
        let refused = "GitHub refused access to gists. Sign in again and allow gist access.";
        let sign_in = "GitHub no longer accepts this sign-in. Sign in again.";
        let missing = "GitHub could not find the sync gist. Try again.";

        assert_eq!(status_message(429, &ureq::http::HeaderMap::new()), Some(rate_limited));

        let mut remaining_zero = ureq::http::HeaderMap::new();
        remaining_zero.insert("x-ratelimit-remaining", "0".parse().unwrap());
        assert_eq!(status_message(403, &remaining_zero), Some(rate_limited));

        let mut retry_after = ureq::http::HeaderMap::new();
        retry_after.insert("retry-after", "60".parse().unwrap());
        assert_eq!(status_message(403, &retry_after), Some(rate_limited));

        assert_eq!(status_message(403, &ureq::http::HeaderMap::new()), Some(refused));
        assert_eq!(status_message(401, &ureq::http::HeaderMap::new()), Some(sign_in));
        assert_eq!(status_message(404, &ureq::http::HeaderMap::new()), Some(missing));
        assert_eq!(status_message(200, &ureq::http::HeaderMap::new()), None);
        assert_eq!(status_message(201, &ureq::http::HeaderMap::new()), None);
        for status in [400, 422, 500, 502] {
            assert!(status_message(status, &ureq::http::HeaderMap::new()).is_some(), "{status} is not success");
        }
    }

    #[test]
    fn parses_clock_skew_and_ignores_small_or_invalid_values() {
        let server = DateTime::parse_from_rfc2822("Tue, 14 Nov 2023 22:13:20 GMT").unwrap().timestamp();
        assert_eq!(skew_seconds("Tue, 14 Nov 2023 22:13:20 GMT", server + 600), Some(600));
        assert_eq!(skew_seconds("Tue, 14 Nov 2023 22:13:20 GMT", server - 600), Some(-600));
        assert_eq!(clock_error("Tue, 14 Nov 2023 22:13:20 GMT", server + 299), None);
        assert_eq!(skew_seconds("not a date", server), None);
        assert_eq!(
            clock_error("Tue, 14 Nov 2023 22:13:20 GMT", server + 600).as_deref(),
            Some("This computer's clock is 10 minutes ahead of GitHub's. Correct the clock, then sync again.")
        );
        assert!(clock_error("Tue, 14 Nov 2023 22:13:20 GMT", server - 600).unwrap().contains("behind"));
    }

    fn gist(id: &str) -> Value {
        json!({
            "public": false, "id": id, "description": DESCRIPTION, "files": { FILE: { "content": "encrypted" } },
            "history": [{ "version": "head" }, { "version": "previous" }]
        })
    }

    #[test]
    fn duplicate_secret_gists_are_chosen_by_id_in_any_order() {
        for (first, second) in [("z", "a"), ("a", "z")] {
            let mut first_page = vec![Value::Null; 98];
            first_page.extend([gist(first), gist("m")]);
            let mut pages = [json!(first_page), json!([gist(second), gist("m")])].into_iter();
            let found = find_gist_with(None, 0, 100, |id| matching_gist(Some(gist(id))), |_| Ok(pages.next().unwrap()))
                .unwrap();
            assert_eq!(found.gist.unwrap().id, "a");
            assert_eq!(found.duplicates.iter().map(|gist| gist.id.as_str()).collect::<Vec<_>>(), ["m", "z"]);
        }
    }

    #[test]
    fn valid_cached_gist_is_read_directly_with_its_revision() {
        let found = find_gist_with(
            Some("cached"),
            50,
            100,
            |id| {
                assert_eq!(id, "cached");
                matching_gist(Some(gist(id)))
            },
            |_| panic!("a valid cached gist needs no list"),
        )
        .unwrap();
        assert_eq!(
            found.gist.unwrap(),
            Gist { id: "cached".into(), content: "encrypted".into(), revision: Some("head".into()) }
        );
        assert!(found.duplicates.is_empty());
        assert_eq!(found.discovered_at, None);
    }

    #[test]
    fn stale_cached_gist_is_rediscovered_and_keeps_the_lowest_id() {
        let mut listed = vec![gist("cached"), gist("duplicate")];
        let mut listed_requests = 0;
        let found = find_gist_with(
            Some("cached"),
            1,
            1 + 24 * 60 * 60 + 1,
            |id| matching_gist(Some(gist(id))),
            |page| {
                assert_eq!(page, 1);
                listed_requests += 1;
                Ok(json!(std::mem::take(&mut listed)))
            },
        )
        .unwrap();
        assert_eq!(listed_requests, 1);
        assert_eq!(found.gist.unwrap().id, "cached");
        assert_eq!(found.duplicates.iter().map(|gist| gist.id.as_str()).collect::<Vec<_>>(), ["duplicate"]);
        assert_eq!(found.discovered_at, Some(1 + 24 * 60 * 60 + 1));
    }

    #[test]
    fn missing_or_mismatched_cached_gist_falls_back_to_discovery() {
        let mut public = gist("cached");
        public["public"] = json!(true);
        let mut renamed = gist("cached");
        renamed["description"] = json!("different");
        let mut moved_file = gist("cached");
        moved_file["files"] = json!({"different.json": {}});
        for response in [None, Some(public), Some(renamed), Some(moved_file)] {
            let mut requests = Vec::new();
            let found = find_gist_with(
                Some("cached"),
                0,
                100,
                |id| {
                    requests.push(id.to_owned());
                    matching_gist(if id == "cached" { response.clone() } else { Some(gist(id)) })
                },
                |page| {
                    assert_eq!(page, 1);
                    Ok(json!([gist("replacement")]))
                },
            )
            .unwrap();
            assert_eq!(requests, ["cached", "replacement"]);
            assert_eq!(found.gist.unwrap().id, "replacement");
        }
        let error =
            find_gist_with(Some("cached"), 0, 100, |_| Err("request denied".into()), |_| panic!("not a missing gist"));
        assert_eq!(error.unwrap_err(), "request denied");
    }

    #[test]
    fn incomplete_history_does_not_bridge_unknown_revisions() {
        let history = json!({ "history": [{ "version": "ours" }, {}, { "version": "base" }] });
        let write = Write { id: "gist".into(), history: revisions(&history).collect() };
        assert!(write.intervening(Some("base")).is_empty());
    }

    #[test]
    fn encrypted_upload_limit_matches_the_read_limit() {
        assert!(check_upload_size(32 * 1024 * 1024).is_ok());
        assert!(check_upload_size(32 * 1024 * 1024 + 1).unwrap_err().contains("32 MiB"));
    }

    #[test]
    fn device_and_token_answers_are_read() {
        let code = parse_device_code(&json!({
            "device_code": "dc", "user_code": "WDJB-MJHT", "verification_uri": "https://github.com/login/device",
            "interval": 5, "expires_in": 899
        }))
        .unwrap();
        assert_eq!(code.user_code, "WDJB-MJHT");
        assert!(parse_device_code(&json!({"error": "device_flow_disabled"})).unwrap_err().contains("turned off"));

        assert_eq!(parse_token(&json!({"error": "authorization_pending"}), 0), Poll::Pending);
        assert_eq!(parse_token(&json!({"error": "slow_down", "interval": 10}), 0), Poll::SlowDown(10));
        assert!(matches!(parse_token(&json!({"error": "access_denied"}), 0), Poll::Failed(_)));
        let done = parse_token(
            &json!({"access_token": "ghu_x", "scope": "gist", "expires_in": 28800, "refresh_token": "ghr_y"}),
            100,
        );
        let Poll::Done(tokens) = done else { panic!("{done:?}") };
        assert_eq!(tokens.expires_at, 28900);
        assert!(!tokens.needs_refresh(100));
        assert!(tokens.needs_refresh(28700), "renewed a little early");
        let lasting = Tokens { access: "gho".into(), refresh: String::new(), expires_at: 0 };
        assert!(!lasting.needs_refresh(i64::MAX / 2));
        assert!(
            matches!(parse_token(&json!({"access_token": "x", "scope": "repo"}), 0), Poll::Failed(_)),
            "a token without gist access is refused"
        );
    }

    #[test]
    fn a_matching_public_gist_is_never_used_for_sync() {
        let list = json!([
            { "public": true, "id": "public", "description": DESCRIPTION, "files": { FILE: {} } },
            { "public": false, "id": "secret", "description": DESCRIPTION, "files": { FILE: {} } }
        ]);
        assert_eq!(matching_ids(list.as_array().unwrap()).collect::<Vec<_>>(), ["secret"]);
    }

    #[test]
    fn the_sync_gist_is_found_by_description_and_file() {
        let list = json!([
            { "public": false, "id": "1", "description": "Snekkie sync", "files": { "notes.md": {} } },
            { "public": false, "id": "2", "description": "something else", "files": { FILE: {} } },
            { "public": false, "id": "3", "description": "Snekkie sync", "files": { FILE: {} } },
        ]);
        assert_eq!(matching_ids(list.as_array().unwrap()).collect::<Vec<_>>(), ["3"]);
        assert_eq!(matching_ids(&[]).next(), None);
    }
}
