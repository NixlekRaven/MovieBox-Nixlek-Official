use crate::providers::moviebox::client::ScraperError;
use crate::providers::moviebox::session::MovieBoxSession;
use reqwest::header::{ACCEPT, CONTENT_TYPE, REFERER, USER_AGENT};
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

const H5_API: &str = "https://h5-api.aoneroom.com";
const H5_HOST: &str = "movieboxhd.net";
const H5_ORIGIN: &str = "https://movieboxhd.net";
const H5_REFERER: &str = "https://movieboxhd.net/";

type TokenState = Arc<Mutex<Option<MovieBoxSession>>>;

fn token_state() -> &'static TokenState {
    static STATE: OnceLock<TokenState> = OnceLock::new();
    STATE.get_or_init(|| Arc::new(Mutex::new(None)))
}

fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .connect_timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap_or_default()
    })
}

fn web_user_agent() -> &'static str {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"
}

fn token_from_x_user(headers: &reqwest::header::HeaderMap) -> Option<MovieBoxSession> {
    let raw = headers.get("x-user")?.to_str().ok()?;
    let value: Value = serde_json::from_str(raw).ok()?;
    let token = value.get("token")?.as_str()?.trim();
    if token.is_empty() {
        return None;
    }
    let uid = value
        .get("uid")
        .or_else(|| value.get("userId"))
        .and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_i64().map(|n| n.to_string()))
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        });
    Some(MovieBoxSession::from_token_and_payload(
        token.to_owned(),
        uid,
    ))
}

async fn acquire_guest_token() -> Result<MovieBoxSession, ScraperError> {
    // Keep this request deliberately minimal. Additional browser fingerprint headers
    // can prevent the H5 gateway from issuing its x-user guest token.
    let response = http_client()
        .get(format!("{H5_API}/wefeed-h5api-bff/home?host={H5_HOST}"))
        .header(USER_AGENT, web_user_agent())
        .header(REFERER, H5_REFERER)
        .send()
        .await?;
    let status = response.status();
    let session = token_from_x_user(response.headers());
    if !status.is_success() {
        return Err(ScraperError::ApiStatus(status.as_u16()));
    }
    session
        .filter(MovieBoxSession::is_valid)
        .ok_or(ScraperError::MissingToken)
}

async fn guest_token() -> Result<String, ScraperError> {
    let state = token_state();
    {
        let guard = state.lock().await;
        if let Some(session) = guard.as_ref().filter(|s| s.is_valid()) {
            return Ok(session.token.clone());
        }
    }

    let mut guard = state.lock().await;
    if let Some(session) = guard.as_ref().filter(|s| s.is_valid()) {
        return Ok(session.token.clone());
    }
    let session = acquire_guest_token().await?;
    let token = session.token.clone();
    *guard = Some(session);
    Ok(token)
}

fn rotate_guest_token(headers: &reqwest::header::HeaderMap) {
    if let Some(session) = token_from_x_user(headers).filter(MovieBoxSession::is_valid) {
        // The response header may rotate the guest token. Update the shared cache
        // without ever persisting it alongside the separate mobile-app session.
        if let Ok(mut guard) = token_state().try_lock() {
            *guard = Some(session);
        }
    }
}

fn is_invalid_token(body: &Value) -> bool {
    body.get("message")
        .and_then(Value::as_str)
        .is_some_and(|message| message.eq_ignore_ascii_case("invalid token"))
        || body.get("code").and_then(Value::as_i64) == Some(400)
}

pub async fn search(query: &str, page: usize) -> Result<Value, ScraperError> {
    for attempt in 0..2 {
        let token = guest_token().await?;
        let referer_query =
            url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
        let referer = format!("{H5_ORIGIN}/web/searchResult?keyword={referer_query}");
        let payload = json!({
            "keyword": query,
            "page": page.max(1),
            "perPage": 28,
            "subjectType": 0
        });

        let response = http_client()
            .post(format!("{H5_API}/wefeed-h5api-bff/subject/search"))
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .header("authorization", format!("Bearer {token}"))
            .header("origin", H5_ORIGIN)
            .header(REFERER, referer)
            .header("x-request-lang", "en")
            .header("x-no-high-risk-restrict", "0")
            .header("x-vip-restrict", "1")
            .header("x-client-info", r#"{"timezone":"Asia/Dhaka"}"#)
            .header(USER_AGENT, web_user_agent())
            .json(&payload)
            .send()
            .await?;

        let status = response.status();
        let headers = response.headers().clone();
        let text = response.text().await?;
        let body: Value = serde_json::from_str(&text)?;

        if is_invalid_token(&body) || status.as_u16() == 401 {
            *token_state().lock().await = None;
            if attempt == 0 {
                continue;
            }
            return Err(ScraperError::ApiStatus(401));
        }
        if !status.is_success() {
            return Err(ScraperError::ApiStatus(status.as_u16()));
        }
        if body
            .get("code")
            .and_then(Value::as_i64)
            .is_some_and(|code| code != 0)
        {
            return Err(ScraperError::ApiStatus(
                body.get("code").and_then(Value::as_u64).unwrap_or(500) as u16,
            ));
        }

        rotate_guest_token(&headers);
        return Ok(body.get("data").cloned().unwrap_or(body));
    }
    Err(ScraperError::ApiStatus(401))
}

fn subject_id_string(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_i64().map(|n| n.to_string()))
        .or_else(|| value.as_u64().map(|n| n.to_string()))
}

fn find_detail_path(value: &Value, subject_id: &str) -> Option<String> {
    if let Some(object) = value.as_object() {
        let candidate_id = object
            .get("subjectId")
            .or_else(|| object.get("id"))
            .and_then(subject_id_string);
        if candidate_id.as_deref() == Some(subject_id) {
            if let Some(path) = object
                .get("detailPath")
                .or_else(|| object.get("detail_path"))
                .and_then(Value::as_str)
                .filter(|path| !path.trim().is_empty())
            {
                return Some(path.to_owned());
            }
        }
        for child in object.values() {
            if let Some(path) = find_detail_path(child, subject_id) {
                return Some(path);
            }
        }
    } else if let Some(array) = value.as_array() {
        for child in array {
            if let Some(path) = find_detail_path(child, subject_id) {
                return Some(path);
            }
        }
    }
    None
}

/// Resolves current downloadable metadata through the H5 website API.
/// The H5 search result supplies the detailPath required by subject/download.
pub async fn download_for_subject(
    subject_id: &str,
    title: &str,
    season: usize,
    episode: usize,
) -> Result<Value, ScraperError> {
    let search_result = search(title, 1).await?;
    let detail_path =
        find_detail_path(&search_result, subject_id).ok_or(ScraperError::MissingToken)?;

    let query_string = {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query
            .append_pair("subjectId", subject_id)
            .append_pair("se", &season.to_string())
            .append_pair("ep", &episode.to_string())
            .append_pair("detailPath", &detail_path);
        query.finish()
    };
    let url = format!("{H5_API}/wefeed-h5api-bff/subject/download?{query_string}");

    for attempt in 0..2 {
        let token = guest_token().await?;
        let response = http_client()
            .get(&url)
            .header(ACCEPT, "application/json")
            .header("authorization", format!("Bearer {token}"))
            .header("origin", H5_ORIGIN)
            .header(REFERER, format!("{H5_ORIGIN}/"))
            .header("x-request-lang", "en")
            .header("x-no-high-risk-restrict", "0")
            .header("x-vip-restrict", "1")
            .header("x-client-info", r#"{"timezone":"Asia/Dhaka"}"#)
            .header(USER_AGENT, web_user_agent())
            .send()
            .await?;

        let status = response.status();
        let headers = response.headers().clone();
        let text = response.text().await?;
        let body: Value = serde_json::from_str(&text)?;

        if is_invalid_token(&body) || status.as_u16() == 401 {
            *token_state().lock().await = None;
            if attempt == 0 {
                continue;
            }
            return Err(ScraperError::ApiStatus(401));
        }
        if !status.is_success() {
            return Err(ScraperError::ApiStatus(status.as_u16()));
        }
        if body
            .get("code")
            .and_then(Value::as_i64)
            .is_some_and(|code| code != 0)
        {
            return Err(ScraperError::ApiStatus(
                body.get("code").and_then(Value::as_u64).unwrap_or(500) as u16,
            ));
        }

        rotate_guest_token(&headers);
        return Ok(body.get("data").cloned().unwrap_or(body));
    }

    Err(ScraperError::ApiStatus(401))
}

#[cfg(test)]
mod download_tests {
    use super::*;

    #[test]
    fn finds_detail_path_for_matching_subject_id() {
        let payload = serde_json::json!({
            "items": [
                {"subjectId": "wrong", "detailPath": "wrong-title"},
                {"subjectId": 12345, "detailPath": "right-title"}
            ]
        });
        assert_eq!(
            find_detail_path(&payload, "12345").as_deref(),
            Some("right-title")
        );
    }

    #[test]
    fn does_not_use_detail_path_from_different_subject() {
        let payload = serde_json::json!({
            "items": [{"subjectId": "123", "detailPath": "another-title"}]
        });
        assert_eq!(find_detail_path(&payload, "456"), None);
    }
}
