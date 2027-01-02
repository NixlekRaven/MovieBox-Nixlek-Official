//! VidCore staged token, server, and stream resolver.
use super::{ResolvedExternalSource, source_from_json};
use crate::providers::models::{MediaType, ProviderError};
use reqwest::{Client, Url};
use serde_json::Value;
use std::{collections::HashSet, time::Duration};

const PLAYER: &str = "https://vidcore.io";
const API: &str = "https://enc-dec.app/api";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct VidCoreClient {
    client: Client,
}

impl Default for VidCoreClient {
    fn default() -> Self {
        Self::new()
    }
}

impl VidCoreClient {
    pub fn new() -> Self {
        Self {
            client: crate::net::http_client_builder()
                .timeout(Duration::from_secs(20))
                .build()
                .unwrap_or_default(),
        }
    }

    fn headers(csrf: Option<&str>) -> reqwest::header::HeaderMap {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(reqwest::header::USER_AGENT, USER_AGENT.parse().unwrap());
        headers.insert(
            reqwest::header::REFERER,
            format!("{PLAYER}/").parse().unwrap(),
        );
        headers.insert("X-Requested-With", "XMLHttpRequest".parse().unwrap());
        headers.insert(reqwest::header::ORIGIN, PLAYER.parse().unwrap());
        headers.insert(reqwest::header::ACCEPT, "*/*".parse().unwrap());
        if let Some(token) = csrf.filter(|token| !token.is_empty()) {
            if let Ok(value) = token.parse() {
                headers.insert("X-CSRF-Token", value);
            }
        }
        headers
    }

    async fn send_retry(
        &self,
        request: reqwest::RequestBuilder,
        stage: &str,
    ) -> Result<reqwest::Response, ProviderError> {
        let mut last_error = None;
        for attempt in 0..3u64 {
            let cloned = request.try_clone().ok_or_else(|| {
                ProviderError::Unavailable(format!("VidCore {stage} request could not be retried"))
            })?;
            match cloned.send().await {
                Ok(response)
                    if response.status().is_server_error()
                        || response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS =>
                {
                    let status = response.status();
                    last_error = Some(ProviderError::Unavailable(format!(
                        "VidCore {stage} returned HTTP {}",
                        status.as_u16()
                    )));
                }
                Ok(response) => return Ok(response),
                Err(error) => {
                    last_error = Some(ProviderError::Network(format!(
                        "VidCore {stage} request failed: {error}"
                    )))
                }
            }
            if attempt < 2 {
                tokio::time::sleep(Duration::from_millis(350 * (attempt + 1))).await;
            }
        }
        Err(last_error.unwrap_or(ProviderError::NotFound))
    }

    async fn json_get(&self, url: &str) -> Result<Value, ProviderError> {
        self.send_retry(
            self.client.get(url).headers(Self::headers(None)),
            "metadata",
        )
        .await?
        .error_for_status()
        .map_err(|e| ProviderError::Unavailable(format!("VidCore metadata failed: {e}")))?
        .json()
        .await
        .map_err(|e| ProviderError::Parsing(e.to_string()))
    }

    async fn text_post(&self, url: &str, csrf: &str) -> Result<String, ProviderError> {
        self.send_retry(
            self.client.post(url).headers(Self::headers(Some(csrf))),
            "server handshake",
        )
        .await?
        .error_for_status()
        .map_err(|e| ProviderError::Unavailable(format!("VidCore server handshake failed: {e}")))?
        .text()
        .await
        .map_err(|e| ProviderError::Network(e.to_string()))
    }

    async fn decrypt(&self, encrypted: &str) -> Result<Value, ProviderError> {
        let request = self
            .client
            .post(format!("{API}/dec-vidcore"))
            .headers(Self::headers(None))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&serde_json::json!({"text": encrypted}));
        let response: Value = self
            .send_retry(request, "decrypt service")
            .await?
            .error_for_status()
            .map_err(|e| {
                ProviderError::Unavailable(format!("VidCore decrypt service failed: {e}"))
            })?
            .json()
            .await
            .map_err(|e| ProviderError::Parsing(e.to_string()))?;
        Self::result(response)
    }

    fn result(payload: Value) -> Result<Value, ProviderError> {
        if payload.get("status").and_then(Value::as_u64) != Some(200) {
            return Err(ProviderError::Unavailable(
                payload
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("VidCore API rejected the request")
                    .to_string(),
            ));
        }
        payload
            .get("result")
            .cloned()
            .ok_or_else(|| ProviderError::Parsing("VidCore API response has no result".into()))
    }

    fn extract_token(page: &str) -> Result<String, ProviderError> {
        for key in ["en", "token"] {
            for marker in [format!(r#"\"{key}\":\""#), format!(r#""{key}":""#)] {
                if let Some(start) = page.find(&marker) {
                    let value = &page[start + marker.len()..];
                    if let Some(end) = value.find(['\\', '"']) {
                        let token = &value[..end];
                        if !token.is_empty() {
                            return Ok(token.to_string());
                        }
                    }
                }
            }
        }
        Err(ProviderError::Parsing(
            "VidCore page did not contain an encryption token".into(),
        ))
    }

    fn object_string<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
        keys.iter()
            .find_map(|key| value.get(*key).and_then(Value::as_str))
    }

    fn collect_sources(
        value: &Value,
        label: &str,
        inherited: &[(String, String)],
        output: &mut Vec<ResolvedExternalSource>,
        seen: &mut HashSet<String>,
    ) {
        match value {
            Value::Array(items) => {
                for item in items {
                    Self::collect_sources(item, label, inherited, output, seen);
                }
            }
            Value::Object(map) => {
                if Self::object_string(
                    value,
                    &["url", "file", "src", "link", "stream", "hls", "mp4"],
                )
                .is_some()
                {
                    if let Ok(source) = source_from_json(value, label, inherited) {
                        if seen.insert(source.url.clone()) {
                            output.push(source);
                        }
                    }
                }
                // A wrapper object can contain an embed URL alongside a
                // nested direct source list. Recurse even when the wrapper's
                // own URL is rejected, so valid VLC media URLs aren't lost.
                for child in map.values() {
                    Self::collect_sources(child, label, inherited, output, seen);
                }
            }
            _ => {}
        }
    }

    pub async fn resolve(
        &self,
        tmdb_id: u64,
        media_type: MediaType,
        season: Option<usize>,
        episode: Option<usize>,
    ) -> Result<Vec<ResolvedExternalSource>, ProviderError> {
        if tmdb_id == 0 {
            return Err(ProviderError::NotFound);
        }
        let embed_url = match media_type {
            MediaType::Movie => format!("{PLAYER}/movie/{tmdb_id}"),
            MediaType::Series => format!(
                "{PLAYER}/tv/{tmdb_id}/{}/{}",
                season.unwrap_or(1),
                episode.unwrap_or(1)
            ),
        };
        let page = self
            .send_retry(
                self.client.get(&embed_url).headers(Self::headers(None)),
                "player page",
            )
            .await?
            .error_for_status()
            .map_err(|e| ProviderError::Unavailable(format!("VidCore player page failed: {e}")))?
            .text()
            .await
            .map_err(|e| ProviderError::Network(format!("VidCore player page read failed: {e}")))?;
        let token = Self::extract_token(&page)?;

        // VidCore uses a two-stage server-token exchange. Each stage returns
        // a URL that must be POSTed with its corresponding CSRF token.
        let stage1_url = Url::parse_with_params(
            &format!("{API}/enc-vidcore"),
            &[("text", token.as_str()), ("stage", "1")],
        )
        .map_err(|e| ProviderError::Parsing(e.to_string()))?;
        let stage1 = Self::result(self.json_get(stage1_url.as_str()).await?)?;
        let stage1_target = Self::object_string(&stage1, &["stage1"])
            .ok_or_else(|| ProviderError::Parsing("VidCore stage one URL is missing".into()))?;
        let csrf1 = Self::object_string(&stage1, &["token"])
            .ok_or_else(|| ProviderError::Parsing("VidCore stage one token is missing".into()))?;
        let stage1_text = self.text_post(stage1_target, csrf1).await?;

        let stage2_url = Url::parse_with_params(
            &format!("{API}/enc-vidcore"),
            &[("text", stage1_text.as_str()), ("stage", "2")],
        )
        .map_err(|e| ProviderError::Parsing(e.to_string()))?;
        let stage2 = Self::result(self.json_get(stage2_url.as_str()).await?)?;
        let servers_url = Self::object_string(&stage2, &["servers"])
            .ok_or_else(|| ProviderError::Parsing("VidCore server-list URL is missing".into()))?;
        let stream_url = Self::object_string(&stage2, &["stream"])
            .ok_or_else(|| ProviderError::Parsing("VidCore stream URL is missing".into()))?;
        let csrf2 = Self::object_string(&stage2, &["token"])
            .ok_or_else(|| ProviderError::Parsing("VidCore stage two token is missing".into()))?;

        let encrypted_servers = self.text_post(servers_url, csrf2).await?;
        let servers = self.decrypt(&encrypted_servers).await?;
        let server_list = servers.as_array().ok_or_else(|| {
            ProviderError::Parsing("VidCore decrypted server list is not an array".into())
        })?;
        let mut output = Vec::new();
        let mut seen = HashSet::new();
        let mut last_stream_error = None;
        let inherited = vec![
            ("User-Agent".into(), USER_AGENT.into()),
            ("Referer".into(), format!("{PLAYER}/")),
            ("Origin".into(), PLAYER.into()),
        ];
        for (index, server) in server_list.iter().enumerate() {
            let Some(data) = server.get("data").and_then(Value::as_str) else {
                continue;
            };
            let target = format!(
                "{}/{}",
                stream_url.trim_end_matches('/'),
                data.trim_start_matches('/')
            );
            let encrypted_stream = match self.text_post(&target, csrf2).await {
                Ok(value) => value,
                Err(error) => {
                    last_stream_error = Some(error);
                    continue;
                }
            };
            let decrypted = match self.decrypt(&encrypted_stream).await {
                Ok(value) => value,
                Err(error) => {
                    last_stream_error = Some(error);
                    continue;
                }
            };
            let server_name =
                Self::object_string(server, &["name", "title", "provider"]).unwrap_or("Server");
            Self::collect_sources(
                &decrypted,
                &format!("VidCore {server_name} {}", index + 1),
                &inherited,
                &mut output,
                &mut seen,
            );
        }
        if output.is_empty() {
            return Err(last_stream_error.unwrap_or(ProviderError::NotFound));
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_extractor_supports_escaped_and_plain_json_fragments() {
        assert_eq!(
            VidCoreClient::extract_token(r#"\"en\":\"abc123\""#).unwrap(),
            "abc123"
        );
        assert_eq!(
            VidCoreClient::extract_token(r#"{"token":"xyz"}"#).unwrap(),
            "xyz"
        );
    }

    #[test]
    fn nested_direct_sources_are_found_even_when_wrapper_is_an_embed() {
        let value = serde_json::json!({
            "url": "https://player.example/embed/123",
            "type": "text/html",
            "sources": [{
                "file": "https://cdn.example/master.m3u8?token=abc",
                "type": "hls"
            }]
        });
        let inherited = vec![("Referer".into(), "https://vidcore.io/".into())];
        let mut output = Vec::new();
        let mut seen = HashSet::new();
        VidCoreClient::collect_sources(
            &value,
            "VidCore test",
            &inherited,
            &mut output,
            &mut seen,
        );
        assert_eq!(output.len(), 1);
        assert_eq!(output[0].url, "https://cdn.example/master.m3u8?token=abc");
    }

    #[test]
    fn rejects_empty_api_result() {
        assert!(VidCoreClient::result(serde_json::json!({"status": 500, "error": "bad"})).is_err());
    }
}
