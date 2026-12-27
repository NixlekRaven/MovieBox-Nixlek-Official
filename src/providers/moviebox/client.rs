use crate::providers::moviebox::crypto::{
    DEFAULT_VIEWER_ADDRESS, build_signed_headers_with_viewer,
};
use crate::providers::moviebox::session::{
    MovieBoxSession, clear_persisted_session, load_persisted_session, save_session,
};
use reqwest::Response;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const WEBSITE_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const WEB_BEARER_TTL: Duration = Duration::from_secs(30 * 60);

const HOST_POOL: &[&str] = &[
    "https://api6.aoneroom.com",
    "https://api5.aoneroom.com",
    "https://api4.aoneroom.com",
    "https://api4sg.aoneroom.com",
    "https://api3.aoneroom.com",
    "https://api6sg.aoneroom.com",
    "https://api.inmoviebox.com",
];

const RETRY_STATUS_CODES: &[u16] = &[406, 407, 429, 500, 502, 503, 504];

fn viewer_address_attempts(prefer_withheld: bool) -> [Option<&'static str>; 2] {
    if prefer_withheld {
        [Some(DEFAULT_VIEWER_ADDRESS), None]
    } else {
        [None, Some(DEFAULT_VIEWER_ADDRESS)]
    }
}

#[derive(thiserror::Error, Debug)]
pub enum ScraperError {
    #[error("Reqwest error: {0}")]
    Reqwest(#[from] reqwest::Error),
    #[error("API error status: {0}")]
    ApiStatus(u16),
    #[error("All hosts exhausted")]
    HostsExhausted,
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Missing expected token")]
    MissingToken,
}

#[derive(Clone)]
pub struct MovieBoxClient {
    client: reqwest::Client,
    session: Arc<RwLock<Option<MovieBoxSession>>>,
    init_lock: Arc<tokio::sync::Mutex<()>>,
    active_base_idx: Arc<AtomicUsize>,
    prefer_withheld_viewer: Arc<AtomicBool>,
    user_agent: String,
    client_info: String,
    spoofed_ip: String,
    ugc_uploads_cache: Arc<Mutex<HashMap<String, Value>>>,
    website_detail_urls: Arc<Mutex<HashMap<String, String>>>,
    website_streams_cache: Arc<
        Mutex<
            HashMap<
                String,
                (
                    Instant,
                    bool,
                    Vec<crate::providers::moviebox::website::WebStream>,
                ),
            >,
        >,
    >,
    website_captions_cache: Arc<
        Mutex<
            HashMap<
                String,
                (Instant, Vec<crate::providers::models::SubtitleOption>),
            >,
        >,
    >,
    web_bearer: Arc<RwLock<Option<(Instant, String)>>>,
    web_bearer_lock: Arc<tokio::sync::Mutex<()>>,
}

impl Default for MovieBoxClient {
    fn default() -> Self {
        Self::new()
    }
}

impl MovieBoxClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(12))
            .connect_timeout(std::time::Duration::from_secs(3))
            .tcp_keepalive(std::time::Duration::from_secs(30))
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .build()
            .unwrap_or_default();

        let (user_agent, client_info) =
            crate::providers::moviebox::crypto::generate_client_info_and_ua();
        let spoofed_ip = crate::providers::moviebox::crypto::random_spoofed_ip();

        Self {
            client,
            session: Arc::new(RwLock::new(None)),
            init_lock: Arc::new(tokio::sync::Mutex::new(())),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            prefer_withheld_viewer: Arc::new(AtomicBool::new(false)),
            user_agent,
            client_info,
            spoofed_ip,
            ugc_uploads_cache: Arc::new(Mutex::new(HashMap::new())),
            website_detail_urls: Arc::new(Mutex::new(HashMap::new())),
            website_streams_cache: Arc::new(Mutex::new(HashMap::new())),
            website_captions_cache: Arc::new(Mutex::new(HashMap::new())),
            web_bearer: Arc::new(RwLock::new(None)),
            web_bearer_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.client
    }

    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    pub(crate) fn uses_custom_hosts(&self) -> bool {
        false
    }

    pub(crate) fn cached_ugc_upload(&self, subject_id: &str) -> Option<Value> {
        self.ugc_uploads_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(subject_id)
            .cloned()
    }

    pub(crate) fn cache_ugc_upload(&self, subject_id: &str, upload: Value) {
        let mut cache = self
            .ugc_uploads_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 64 && !cache.contains_key(subject_id) {
            cache.clear();
        }
        cache.insert(subject_id.to_string(), upload);
    }

    pub(crate) fn cached_website_detail_url(&self, subject_id: &str) -> Option<String> {
        self.website_detail_urls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(subject_id)
            .cloned()
    }

    pub(crate) fn cache_website_detail_url(&self, subject_id: &str, detail_url: String) {
        let mut cache = self
            .website_detail_urls
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 128 && !cache.contains_key(subject_id) {
            cache.clear();
        }
        cache.insert(subject_id.to_string(), detail_url);
    }

    pub(crate) fn web_bearer_lock(&self) -> &tokio::sync::Mutex<()> {
        &self.web_bearer_lock
    }

    pub(crate) fn cached_web_bearer(&self) -> Option<String> {
        let guard = self.web_bearer.read().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .filter(|(stored_at, token)| {
                stored_at.elapsed() < WEB_BEARER_TTL && !token.is_empty()
            })
            .map(|(_, token)| token.clone())
    }

    pub(crate) fn cache_web_bearer(&self, token: String) {
        *self.web_bearer.write().unwrap_or_else(|e| e.into_inner()) =
            Some((Instant::now(), token));
    }

    pub(crate) fn clear_web_bearer(&self) {
        *self.web_bearer.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(crate) fn cached_website_streams(
        &self,
        key: &str,
    ) -> Option<(bool, Vec<crate::providers::moviebox::website::WebStream>)> {
        let mut cache = self
            .website_streams_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match cache.get(key) {
            Some((stored_at, is_h5, streams)) if stored_at.elapsed() < WEBSITE_CACHE_TTL => {
                Some((*is_h5, streams.clone()))
            }
            _ => {
                cache.remove(key);
                None
            }
        }
    }

    pub(crate) fn cache_website_streams(
        &self,
        key: &str,
        is_h5: bool,
        streams: Vec<crate::providers::moviebox::website::WebStream>,
    ) {
        let mut cache = self
            .website_streams_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 64 && !cache.contains_key(key) {
            cache.clear();
        }
        cache.insert(key.to_string(), (Instant::now(), is_h5, streams));
    }

    pub(crate) fn cached_website_captions(
        &self,
        key: &str,
    ) -> Option<Vec<crate::providers::models::SubtitleOption>> {
        let mut cache = self
            .website_captions_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match cache.get(key) {
            Some((stored_at, captions)) if stored_at.elapsed() < WEBSITE_CACHE_TTL => {
                Some(captions.clone())
            }
            _ => {
                cache.remove(key);
                None
            }
        }
    }

    pub(crate) fn cache_website_captions(
        &self,
        key: &str,
        captions: Vec<crate::providers::models::SubtitleOption>,
    ) {
        let mut cache = self
            .website_captions_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 64 && !cache.contains_key(key) {
            cache.clear();
        }
        cache.insert(key.to_string(), (Instant::now(), captions));
    }

    pub async fn init(&self) -> Result<(), ScraperError> {
        self.ensure_session().await.map(|_| ())
    }

    pub async fn ensure_session(&self) -> Result<String, ScraperError> {
        if let Some(session) = self
            .session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if session.is_valid() {
                return Ok(session.token.clone());
            }
        }

        if let Some(persisted) = load_persisted_session() {
            if persisted.is_valid() {
                let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
                *write_guard = Some(persisted.clone());
                return Ok(persisted.token);
            }
        }

        let _guard = self.init_lock.lock().await;

        if let Some(session) = self
            .session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if session.is_valid() {
                return Ok(session.token.clone());
            }
        }

        let session = self.fetch_fresh_session().await?;
        let token = session.token.clone();

        let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
        *write_guard = Some(session.clone());
        save_session(&session);

        Ok(token)
    }

    async fn fetch_fresh_session(&self) -> Result<MovieBoxSession, ScraperError> {
        let path = "/wefeed-mobile-bff/user-api/visitor-login";
        let body_str = "{}";
        let val = self
            .request_hosts("POST", path, Some(body_str), None)
            .await?;

        let token = val
            .get("token")
            .and_then(|t| t.as_str())
            .filter(|t| !t.trim().is_empty())
            .ok_or(ScraperError::MissingToken)?;

        let explicit_uid = val.get("uid").or_else(|| val.get("userId")).and_then(|v| {
            v.as_str()
                .map(|s| s.to_string())
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        });

        Ok(MovieBoxSession::from_token_and_payload(
            token.to_string(),
            explicit_uid,
        ))
    }

    pub fn invalidate_session(&self) {
        let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
        *write_guard = None;
        drop(write_guard);
        clear_persisted_session();
    }

    fn invalidate_if_matches(&self, sent_token: &str) {
        let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
        let still_current = write_guard.as_ref().is_some_and(|s| s.token == sent_token);
        if still_current {
            *write_guard = None;
        }
        drop(write_guard);
        if still_current {
            clear_persisted_session();
        }
    }

    async fn absorb_x_user(&self, headers: &reqwest::header::HeaderMap) {
        let Some(x_user_val) = headers.get("x-user") else {
            return;
        };
        let Ok(x_user_str) = x_user_val.to_str() else {
            return;
        };
        let Ok(json): Result<Value, _> = serde_json::from_str(x_user_str) else {
            return;
        };
        let Some(token) = json.get("token").and_then(|t| t.as_str()) else {
            return;
        };
        if !token.is_empty() {
            {
                let guard = self.session.read().unwrap_or_else(|e| e.into_inner());
                if guard.as_ref().is_some_and(|s| s.token == token) {
                    return;
                }
            }
            let uid = json
                .get("uid")
                .or_else(|| json.get("userId"))
                .and_then(|v| {
                    v.as_str()
                        .map(|s| s.to_string())
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                });
            let session = MovieBoxSession::from_token_and_payload(token.to_string(), uid);
            let mut write_guard = self.session.write().unwrap_or_else(|e| e.into_inner());
            let stale = match (&*write_guard, session.expires_at) {
                (Some(current), Some(new_exp)) => {
                    current.expires_at.is_some_and(|cur| new_exp < cur)
                }
                _ => false,
            };
            if stale {
                return;
            }
            *write_guard = Some(session.clone());
            drop(write_guard);
            save_session(&session);
        }
    }

    pub async fn get(&self, path_and_query: &str) -> Result<Value, ScraperError> {
        self.request("GET", path_and_query, None).await
    }

    pub async fn post(&self, path_and_query: &str, body: &Value) -> Result<Value, ScraperError> {
        let body_str = serde_json::to_string(body)?;
        self.request("POST", path_and_query, Some(&body_str)).await
    }

    async fn request(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
    ) -> Result<Value, ScraperError> {
        let token = self.ensure_session().await?;

        match self
            .request_hosts(method, path_and_query, body, Some(&token))
            .await
        {
            Err(ScraperError::ApiStatus(401 | 403)) => {
                self.invalidate_if_matches(&token);
                let fresh_token = self.ensure_session().await?;
                self.request_hosts(method, path_and_query, body, Some(&fresh_token))
                    .await
            }
            result => result,
        }
    }

    async fn request_hosts(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
    ) -> Result<Value, ScraperError> {
        let prefer_withheld = self.prefer_withheld_viewer.load(Ordering::Relaxed);
        let mut last_error = None;
        for viewer_address in viewer_address_attempts(prefer_withheld) {
            match self
                .request_hosts_with_viewer(method, path_and_query, body, auth_token, viewer_address)
                .await
            {
                Ok(val) => {
                    let used_withheld = viewer_address.is_some();
                    if used_withheld != prefer_withheld {
                        self.prefer_withheld_viewer
                            .store(used_withheld, Ordering::Relaxed);
                    }
                    return Ok(val);
                }
                Err(error @ ScraperError::ApiStatus(403 | 406)) => last_error = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(last_error.unwrap_or(ScraperError::ApiStatus(403)))
    }

    async fn request_hosts_with_viewer(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&str>,
        auth_token: Option<&str>,
        viewer_address: Option<&str>,
    ) -> Result<Value, ScraperError> {
        let start_idx = self.active_base_idx.load(Ordering::Relaxed);
        let mut backoff_ms: u64 = 50;
        let mut saw_not_acceptable = false;

        for i in 0..HOST_POOL.len() {
            if i > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                backoff_ms = 50;
            }
            let idx = (start_idx + i) % HOST_POOL.len();
            let base = HOST_POOL[idx];
            let url = format!("{}{}", base, path_and_query);

            let headers = build_signed_headers_with_viewer(
                method,
                &url,
                body,
                auth_token,
                &self.user_agent,
                &self.client_info,
                &self.spoofed_ip,
                viewer_address,
            );

            let mut builder = match method {
                "POST" => self.client.post(&url),
                _ => self.client.get(&url),
            };

            builder = builder.headers(headers);
            if let Some(b) = body {
                builder = builder.body(b.to_string());
            }

            match builder.send().await {
                Ok(resp) => {
                    self.absorb_x_user(resp.headers()).await;
                    let status = resp.status().as_u16();

                    if resp.status().is_redirection() {
                        log::warn!(
                            "moviebox host {idx} returned redirect {status}: {}",
                            crate::logging::sanitize_url(&url)
                        );
                        self.active_base_idx
                            .store((idx + 1) % HOST_POOL.len(), Ordering::Relaxed);
                        continue;
                    }

                    if RETRY_STATUS_CODES.contains(&status) {
                        saw_not_acceptable |= status == 406;
                        log::warn!(
                            "moviebox host {idx} returned retryable status {status}: {}",
                            crate::logging::sanitize_url(&url)
                        );
                        self.active_base_idx
                            .store((idx + 1) % HOST_POOL.len(), Ordering::Relaxed);
                        if status == 429 {
                            backoff_ms = resp
                                .headers()
                                .get(reqwest::header::RETRY_AFTER)
                                .and_then(|v| v.to_str().ok())
                                .and_then(|v| v.parse::<u64>().ok())
                                .map(|secs| secs.saturating_mul(1000).min(3000))
                                .unwrap_or(400);
                        }
                        if status == 406 {
                            let header_value = |name: reqwest::header::HeaderName| {
                                resp.headers()
                                    .get(name)
                                    .and_then(|value| value.to_str().ok())
                                    .unwrap_or("-")
                                    .to_string()
                            };
                            let server = header_value(reqwest::header::SERVER);
                            let content_type = header_value(reqwest::header::CONTENT_TYPE);
                            let via = header_value(reqwest::header::HeaderName::from_static("via"));
                            let cf_ray =
                                header_value(reqwest::header::HeaderName::from_static("cf-ray"));
                            let x_cache =
                                header_value(reqwest::header::HeaderName::from_static("x-cache"));
                            let body_preview = crate::net::read_capped_text(resp, 2048)
                                .await
                                .map(|body| body.chars().take(512).collect::<String>())
                                .unwrap_or_else(|error| format!("<body unavailable: {error}>"));
                            log::debug!(
                                "moviebox HTTP 406 diagnostics | server={server} | content-type={content_type} | via={via} | cf-ray={cf_ray} | x-cache={x_cache} | body={body_preview:?}"
                            );
                        }
                        continue;
                    }

                    self.active_base_idx.store(idx, Ordering::Relaxed);

                    match self.parse_response(resp).await {
                        Ok(val) => return Ok(val),
                        Err(e @ ScraperError::ApiStatus(code)) => {
                            log::warn!(
                                "moviebox host {idx} returned terminal status {code}: {}",
                                crate::logging::sanitize_url(&url)
                            );
                            return Err(e);
                        }
                        Err(error) => {
                            log::warn!(
                                "moviebox host {idx} parse failed: {error} [{}]",
                                crate::logging::sanitize_url(&url)
                            );
                            continue;
                        }
                    }
                }
                Err(error) => {
                    log::warn!(
                        "moviebox host {idx} request failed: {error} [{}]",
                        crate::logging::sanitize_url(&url)
                    );
                    self.active_base_idx
                        .store((idx + 1) % HOST_POOL.len(), Ordering::Relaxed);
                    continue;
                }
            }
        }

        if saw_not_acceptable {
            log::warn!(
                "moviebox: all hosts rejected the request with HTTP 406; retrying alternate viewer-header mode"
            );
            Err(ScraperError::ApiStatus(406))
        } else {
            log::error!("moviebox: all hosts exhausted for [redacted]");
            Err(ScraperError::HostsExhausted)
        }
    }

    async fn parse_response(&self, resp: Response) -> Result<Value, ScraperError> {
        let status = resp.status();
        if !status.is_success() {
            return Err(ScraperError::ApiStatus(status.as_u16()));
        }

        let raw_text = match crate::net::read_capped_text(resp, 16 * 1024 * 1024).await {
            Ok(t) => t,
            Err(e) => {
                log::warn!("moviebox response read failed: {e}");
                return Err(ScraperError::HostsExhausted);
            }
        };

        let body_val: Value =
            match tokio::task::spawn_blocking(move || serde_json::from_str(&raw_text)).await {
                Ok(Ok(v)) => v,
                Ok(Err(e)) => return Err(ScraperError::Json(e)),
                Err(_) => {
                    return Err(ScraperError::HostsExhausted);
                }
            };

        if let Some(data) = body_val.get("data") {
            Ok(data.clone())
        } else {
            Ok(body_val)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_viewer_attempts_try_stock_first_with_sticky_fallback() {
        assert_eq!(viewer_address_attempts(false), [None, Some("0.0.0.0:443")]);
        assert_eq!(viewer_address_attempts(true), [Some("0.0.0.0:443"), None]);
    }

    #[tokio::test]
    async fn test_client_in_memory_session_reuse() {
        let client = MovieBoxClient::new();
        let session = MovieBoxSession::new(
            "token_123".to_string(),
            Some("u1".to_string()),
            Some(u64::MAX),
        );
        {
            let mut write_guard = client.session.write().unwrap();
            *write_guard = Some(session.clone());
        }

        let token1 = client.ensure_session().await.expect("ensure session 1");
        assert_eq!(token1, "token_123");

        let token2 = client.ensure_session().await.expect("ensure session 2");
        assert_eq!(token2, "token_123");
    }

    #[tokio::test]
    async fn test_client_invalidation_clears_session() {
        let client = MovieBoxClient::new();
        let session = MovieBoxSession::new("token_abc".to_string(), None, Some(u64::MAX));
        {
            let mut write_guard = client.session.write().unwrap();
            *write_guard = Some(session);
        }

        assert!(client.session.read().unwrap().is_some());
        client.invalidate_session();
        assert!(client.session.read().unwrap().is_none());
    }

    #[tokio::test]
    async fn test_client_concurrent_session_reuse() {
        let client = MovieBoxClient::new();
        let session = MovieBoxSession::new("concurrent_token".to_string(), None, Some(u64::MAX));
        {
            let mut write_guard = client.session.write().unwrap();
            *write_guard = Some(session);
        }

        let mut handles = Vec::new();
        for _ in 0..10 {
            let c = client.clone();
            handles.push(tokio::spawn(async move { c.ensure_session().await }));
        }

        for h in handles {
            let res = h.await.expect("task join").expect("token result");
            assert_eq!(res, "concurrent_token");
        }
    }
    // Live compatibility probe. Run manually with:
    // cargo test --release probe_h5_search_with_visitor_session -- --ignored --nocapture
    // This deliberately reports metadata only; it never prints the visitor token.
    #[tokio::test]
    #[ignore = "requires network access to the live MovieBox H5 API"]
    async fn probe_h5_search_with_visitor_session() {
        let client = MovieBoxClient::new();
        let token = client
            .ensure_session()
            .await
            .expect("obtain the TUI's own MovieBox visitor session");
        let session = client
            .session
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .cloned()
            .expect("visitor session should be cached");

        let uid = session.user_id.as_deref();
        let attempts: Vec<(&str, Option<&str>)> = match uid {
            Some(uid) => vec![
                ("without_x_u_aid", None),
                ("with_session_uid_candidate", Some(uid)),
            ],
            None => vec![("without_x_u_aid", None)],
        };

        for (label, x_u_aid) in attempts {
            let mut request = client
                .client
                .post("https://h5-api.aoneroom.com/wefeed-h5api-bff/subject/search")
                .header("accept", "application/json")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .header("origin", "https://movieboxhd.net")
                .header(
                    "referer",
                    "https://movieboxhd.net/web/searchResult?keyword=avatar",
                )
                .header("x-request-lang", "en")
                .header("x-no-high-risk-restrict", "0")
                .header("x-vip-restrict", "1")
                .header("x-client-info", r#"{"timezone":"Asia/Dhaka"}"#)
                .header(
                    reqwest::header::USER_AGENT,
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",
                )
                .body(r#"{"keyword":"avatar","page":1,"perPage":28,"subjectType":0}"#);

            if let Some(uid) = x_u_aid {
                request = request.header("x-u-aid", uid);
            }

            let response = request.send().await.expect("send H5 compatibility probe");
            let status = response.status();
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("unknown")
                .to_string();
            let response_text = response
                .text()
                .await
                .expect("read H5 compatibility response");

            match serde_json::from_str::<Value>(&response_text) {
                Ok(body) => {
                    let data = body.get("data").unwrap_or(&body);
                    let items = data
                        .get("items")
                        .and_then(Value::as_array)
                        .map_or(0, |items| items.len());
                    let has_cover = data
                        .get("items")
                        .and_then(Value::as_array)
                        .and_then(|items| items.first())
                        .and_then(|item| item.get("cover"))
                        .and_then(|cover| cover.get("url"))
                        .and_then(Value::as_str)
                        .is_some_and(|url| !url.is_empty());

                    println!(
                        "MovieBox H5 probe [{label}]: status={}, content_type={}, visitor_uid_available={}, code={:?}, message={:?}, total={:?}, items={}, first_item_has_cover={}",
                        status,
                        content_type,
                        session.user_id.is_some(),
                        body.get("code"),
                        body.get("message"),
                        data.get("pager").and_then(|pager| pager.get("total")),
                        items,
                        has_cover
                    );
                }
                Err(_) => println!(
                    "MovieBox H5 probe [{label}]: status={}, content_type={}, response_json=false; response body omitted",
                    status, content_type
                ),
            }
        }
    }
    // H5 guest-token harvest probe based on the observed web-client flow.
    // Run manually with:
    // cargo test --release probe_h5_guest_token_harvest -- --ignored --nocapture
    // Never print the token or the raw x-user response header.
    #[tokio::test]
    #[ignore = "requires network access to the live MovieBox H5 API"]
    async fn probe_h5_guest_token_harvest() {
        let user_agent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .expect("build isolated H5 probe client");

        // The initial token-harvest request intentionally sends only these two headers.
        let harvest = client
            .get("https://h5-api.aoneroom.com/wefeed-h5api-bff/home?host=movieboxhd.net")
            .header(reqwest::header::USER_AGENT, user_agent)
            .header(reqwest::header::REFERER, "https://movieboxhd.net/")
            .send()
            .await
            .expect("send minimal H5 token-harvest request");

        let harvest_status = harvest.status();
        let x_user = harvest
            .headers()
            .get("x-user")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let set_cookie_present = harvest.headers().contains_key(reqwest::header::SET_COOKIE);
        let harvest_body = harvest.text().await.unwrap_or_default();

        let token = x_user
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .and_then(|value| {
                value
                    .get("token")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });

        println!(
            "MovieBox H5 token harvest: status={}, x_user_present={}, token_found={}, set_cookie_present={}, home_body_json={}",
            harvest_status,
            x_user.is_some(),
            token.is_some(),
            set_cookie_present,
            serde_json::from_str::<Value>(&harvest_body).is_ok()
        );

        let token = token.expect("minimal H5 home request should provide x-user guest token");

        let response = client
            .post("https://h5-api.aoneroom.com/wefeed-h5api-bff/subject/search")
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .header("origin", "https://movieboxhd.net")
            .header(
                "referer",
                "https://movieboxhd.net/web/searchResult?keyword=avatar",
            )
            .header("x-request-lang", "en")
            .header("x-no-high-risk-restrict", "0")
            .header("x-vip-restrict", "1")
            .header("x-client-info", r#"{"timezone":"Asia/Dhaka"}"#)
            .header(reqwest::header::USER_AGENT, user_agent)
            .body(r#"{"keyword":"avatar","page":1,"perPage":28,"subjectType":0}"#)
            .send()
            .await
            .expect("send H5 search with harvested guest token");

        let status = response.status();
        let response_text = response.text().await.expect("read H5 search response");
        match serde_json::from_str::<Value>(&response_text) {
            Ok(body) => {
                let data = body.get("data").unwrap_or(&body);
                let items = data
                    .get("items")
                    .and_then(Value::as_array)
                    .map_or(0, |items| items.len());
                let has_cover = data
                    .get("items")
                    .and_then(Value::as_array)
                    .and_then(|items| items.first())
                    .and_then(|item| item.get("cover"))
                    .and_then(|cover| cover.get("url"))
                    .and_then(Value::as_str)
                    .is_some_and(|url| !url.is_empty());

                println!(
                    "MovieBox H5 search with harvested token: status={}, code={:?}, message={:?}, total={:?}, items={}, first_item_has_cover={}",
                    status,
                    body.get("code"),
                    body.get("message"),
                    data.get("pager").and_then(|pager| pager.get("total")),
                    items,
                    has_cover
                );
            }
            Err(_) => println!(
                "MovieBox H5 search with harvested token: status={}, response_json=false; response body omitted",
                status
            ),
        }

        assert!(status.is_success(), "H5 search returned HTTP {status}");
    }
}
