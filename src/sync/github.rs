//! GitHub's device sign-in and the gist API: only the `gist` scope, and no
//! client secret, since a desktop app can't keep one.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Snekkie's OAuth app. Public by design: device sign-in needs no secret.
pub const CLIENT_ID: &str = "Ov23lig06fm53gNt2cif";
const SCOPE: &str = "gist";
const DESCRIPTION: &str = "Snekkie sync";
pub const FILE: &str = "snekkie-sync.json";
const API: &str = "https://api.github.com";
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

fn agent() -> ureq::Agent {
    crate::update::agent(true)
}

fn failed(e: &ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(401) => "GitHub no longer accepts this sign-in. Sign in again.".into(),
        ureq::Error::StatusCode(403 | 429) => "GitHub is limiting requests. Try again in a few minutes.".into(),
        ureq::Error::StatusCode(404) => "GitHub could not find the sync gist. Try again.".into(),
        other => format!("could not reach GitHub ({other})"),
    }
}

fn post_form(url: &str, form: &[(&str, &str)]) -> Result<Value, String> {
    let mut response = agent()
        .post(url)
        .header("Accept", "application/json")
        .config()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .send_form(form.iter().copied())
        .map_err(|e| failed(&e))?;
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
    let url = format!("{API}{path}");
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
                .build()
                .send_json(body.unwrap_or(Value::Null))
        }
    };
    let mut response = result.map_err(|e| failed(&e))?;
    response.body_mut().with_config().limit(32 * 1024 * 1024).read_json().map_err(|e| failed(&e))
}

/// The id of the sync gist in this list, if it's there.
pub fn pick_gist(list: &Value) -> Option<String> {
    list.as_array()?
        .iter()
        .find(|gist| {
            gist.get("description").and_then(Value::as_str) == Some(DESCRIPTION)
                && gist.get("files").and_then(|f| f.get(FILE)).is_some()
        })
        .and_then(|gist| text(gist, "id"))
}

/// Find the sync gist and read its file.
pub fn find_gist(token: &str) -> Result<Option<(String, String)>, String> {
    // shortcut: looks through the newest 1000 gists; cache the id in settings if people have more.
    for page in 1..=10 {
        let list = api("GET", &format!("/gists?per_page=100&page={page}"), token, None)?;
        if let Some(id) = pick_gist(&list) {
            let gist = api("GET", &format!("/gists/{id}"), token, None)?;
            let file = gist.get("files").and_then(|f| f.get(FILE)).ok_or("the sync gist has no Snekkie file")?;
            let content = if file.get("truncated").and_then(Value::as_bool) == Some(true) {
                let raw = text(file, "raw_url").ok_or("the sync gist is too large to read")?;
                let mut response = agent().get(&raw).call().map_err(|e| failed(&e))?;
                response.body_mut().with_config().limit(32 * 1024 * 1024).read_to_string().map_err(|e| failed(&e))?
            } else {
                text(file, "content").unwrap_or_default()
            };
            return Ok(Some((id, content)));
        }
        if list.as_array().is_none_or(|gists| gists.len() < 100) {
            break;
        }
    }
    Ok(None)
}

pub fn create_gist(token: &str, content: &str) -> Result<(), String> {
    let body = json!({ "description": DESCRIPTION, "public": false, "files": { FILE: { "content": content } } });
    api("POST", "/gists", token, Some(body)).map(|_| ())
}

pub fn update_gist(token: &str, id: &str, content: &str) -> Result<(), String> {
    api("PATCH", &format!("/gists/{id}"), token, Some(json!({ "files": { FILE: { "content": content } } }))).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_sync_gist_is_found_by_description_and_file() {
        let list = json!([
            { "id": "1", "description": "Snekkie sync", "files": { "notes.md": {} } },
            { "id": "2", "description": "something else", "files": { FILE: {} } },
            { "id": "3", "description": "Snekkie sync", "files": { FILE: {} } },
        ]);
        assert_eq!(pick_gist(&list).as_deref(), Some("3"));
        assert_eq!(pick_gist(&json!([])), None);
    }
}
