//! Videasy source resolver using the current speedracelight source API.
//! Videasy rotates its source servers and encryption format; decryption is
//! delegated to the maintained EncDec endpoint rather than guessing a local
//! cipher implementation.
use super::tmdb::TmdbClient;
use super::{ResolvedExternalSource, validate_media_url};
use crate::providers::models::{MediaType, ProviderError};
use futures::future::join_all;
use reqwest::Client;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

const DECRYPT_API: &str = "https://enc-dec.app/api/dec-videasy";
const PLAYER: &str = "https://vidy.st";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/137.0.0.0 Safari/537.36";
const CURRENT_PROVIDERS: [(&str, &str); 18] = [
    ("miami", "Miami"),
    ("boise", "Boise"),
    ("vegas", "Vegas"),
    ("reno", "Reno"),
    ("oakland", "Oakland"),
    ("seattle", "Seattle"),
    ("phoenix", "Phoenix"),
    ("atlanta", "Atlanta"),
    ("portland", "Portland"),
    ("austin", "Austin"),
    ("dallas", "Dallas"),
    ("tampa", "Tampa"),
    ("orlando", "Orlando"),
    ("munich", "Munich"),
    ("berlin", "Berlin"),
    ("paris", "Paris"),
    ("delhi", "Delhi"),
    ("cancun", "Cancun"),
];
// The maintained Videasy integration currently documents only the
// wecollege API. The former speedracelight fallback is retired and returns
// 404s from its /seed endpoint, so do not send users through that dead route.
const API_CONFIGS: [(&str, &str, &[(&str, &str)]); 1] = [(
    "https://api.wecollege.net",
    "sources",
    &CURRENT_PROVIDERS,
)];

#[derive(Debug, Clone)]
pub struct VideasyClient {
    client: Client,
    seed_cache: Arc<tokio::sync::Mutex<HashMap<u64, (String, String, Instant)>>>,
}

impl Default for VideasyClient {
    fn default() -> Self {
        Self::new()
    }
}

impl VideasyClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default();
        Self {
            client,
            seed_cache: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        }
    }

    fn headers() -> reqwest::header::HeaderMap {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(reqwest::header::USER_AGENT, UA.parse().unwrap());
        headers.insert(
            reqwest::header::REFERER,
            format!("{PLAYER}/").parse().unwrap(),
        );
        headers.insert(reqwest::header::ORIGIN, PLAYER.parse().unwrap());
        headers.insert(reqwest::header::ACCEPT, "*/*".parse().unwrap());
        headers.insert("sec-fetch-site", "cross-site".parse().unwrap());
        headers.insert("sec-fetch-mode", "cors".parse().unwrap());
        headers.insert("sec-fetch-dest", "empty".parse().unwrap());
        headers
    }

    async fn get_seed(&self, tmdb_id: u64) -> Result<(String, String), ProviderError> {
        {
            let cache = self.seed_cache.lock().await;
            if let Some((seed, api_base, expires_at)) = cache.get(&tmdb_id) {
                if Instant::now() + Duration::from_secs(5) < *expires_at {
                    return Ok((seed.clone(), api_base.clone()));
                }
            }
        }
        let mut endpoint_errors = Vec::new();
        for (api_base, _, _) in API_CONFIGS {
            let response = self
                .client
                .get(format!("{api_base}/seed"))
                .headers(Self::headers())
                .query(&[("mediaId", tmdb_id.to_string())])
                .send()
                .await;
            match response {
                Ok(response) if response.status().is_success() => {
                    match response.json::<Value>().await {
                        Ok(payload) => {
                            if let Some(seed) = payload.get("seed").and_then(Value::as_str) {
                                self.seed_cache.lock().await.insert(
                                    tmdb_id,
                                    (
                                        seed.to_string(),
                                        api_base.to_string(),
                                        Instant::now() + Duration::from_secs(25),
                                    ),
                                );
                                return Ok((seed.to_string(), api_base.to_string()));
                            }
                            endpoint_errors.push(format!(
                                "{api_base}/seed returned no seed in its JSON response"
                            ));
                        }
                        Err(error) => endpoint_errors
                            .push(format!("{api_base}/seed returned invalid JSON: {error}")),
                    }
                }
                Ok(response) => endpoint_errors.push(format!(
                    "{api_base}/seed returned HTTP {}",
                    response.status().as_u16()
                )),
                Err(error) => {
                    endpoint_errors.push(format!("{api_base}/seed request failed: {error}"))
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(ProviderError::Unavailable(format!(
            "Videasy could not obtain a source seed: {}",
            endpoint_errors.join("; ")
        )))
    }

    async fn provider_payload(
        &self,
        api_base: &str,
        server: &str,
        tmdb_id: u64,
        kind: &str,
        title: &str,
        year: &str,
        imdb: &str,
        season: Option<usize>,
        episode: Option<usize>,
        endpoint: &str,
        seed: &str,
    ) -> Result<String, ProviderError> {
        // The source API expects the title to be URL-encoded twice. reqwest's
        // query builder performs the second pass on this already-encoded value.
        let encoded_title = url::form_urlencoded::byte_serialize(title.as_bytes())
            .collect::<String>()
            .replace('+', "%20");
        let mut params = vec![
            ("title", encoded_title),
            ("mediaType", kind.to_string()),
            ("year", year.to_string()),
            ("tmdbId", tmdb_id.to_string()),
            ("imdbId", imdb.to_string()),
            ("enc", "2".to_string()),
            ("seed", seed.to_string()),
        ];
        if kind == "tv" {
            params.push(("seasonId", season.unwrap_or(1).to_string()));
            params.push(("episodeId", episode.unwrap_or(1).to_string()));
        }
        let url = format!("{api_base}/{server}/{endpoint}");
        let response = self
            .client
            .get(&url)
            .headers(Self::headers())
            .query(&params)
            .send()
            .await
            .map_err(|error| {
                ProviderError::Network(format!(
                    "Videasy {server} source request to {url} failed: {error}"
                ))
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(ProviderError::Unavailable(format!(
                "Videasy {server} source endpoint {url} returned HTTP {}",
                status.as_u16()
            )));
        }
        response.text().await.map_err(|error| {
            ProviderError::Network(format!(
                "Videasy {server} response from {url} could not be read: {error}"
            ))
        })
    }

    async fn decrypt(&self, text: &str, tmdb_id: u64, seed: &str) -> Result<Value, ProviderError> {
        let response = self
            .client
            .post(DECRYPT_API)
            .headers(Self::headers())
            .json(&videasy_decrypt_payload(text, tmdb_id, seed))
            .send()
            .await
            .map_err(|error| ProviderError::Network(error.to_string()))?
            .error_for_status()
            .map_err(|error| ProviderError::Unavailable(error.to_string()))?;
        let envelope: Value = response
            .json()
            .await
            .map_err(|error| ProviderError::Parsing(error.to_string()))?;
        if envelope.get("status").and_then(Value::as_u64) != Some(200) {
            return Err(ProviderError::Unavailable(
                envelope
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("Videasy decryption service rejected the payload")
                    .to_string(),
            ));
        }
        let result = envelope.get("result").ok_or_else(|| {
            ProviderError::Parsing("Videasy decryption response has no result".into())
        })?;
        match result {
            Value::Object(_) | Value::Array(_) => Ok(result.clone()),
            Value::String(text) => serde_json::from_str(text)
                .map_err(|error| ProviderError::Parsing(error.to_string())),
            _ => Err(ProviderError::Parsing(
                "Videasy decryption returned an unsupported result".into(),
            )),
        }
    }

    pub async fn resolve(
        &self,
        tmdb: &TmdbClient,
        tmdb_id: u64,
        media_type: MediaType,
        season: Option<usize>,
        episode: Option<usize>,
    ) -> Result<Vec<ResolvedExternalSource>, ProviderError> {
        if tmdb_id == 0 {
            return Err(ProviderError::NotFound);
        }
        let details = tmdb.details(tmdb_id, media_type).await?;
        let title = details
            .display_title()
            .filter(|title| !title.trim().is_empty())
            .ok_or(ProviderError::NotFound)?;
        let year = details.year().unwrap_or_default();
        let imdb = details
            .external_ids
            .as_ref()
            .and_then(|ids| ids.imdb_id.as_deref())
            .unwrap_or_default();
        let kind = match media_type {
            MediaType::Movie => "movie",
            MediaType::Series => "tv",
        };
        let (seed, api_base) = self.get_seed(tmdb_id).await?;
        let (_, endpoint, providers) = API_CONFIGS
            .iter()
            .find(|(base, _, _)| *base == api_base)
            .copied()
            .ok_or_else(|| ProviderError::Unavailable("Unknown Videasy API endpoint".into()))?;
        let mut sources = Vec::new();
        let mut seen = HashSet::new();
        let mut provider_errors = Vec::new();

        // Query all independently hosted source servers together. Sequential
        // requests made a full fallback sweep unnecessarily slow.
        let payloads = join_all(providers.iter().map(|(server, label)| async {
            (
                *label,
                self.provider_payload(
                    &api_base, server, tmdb_id, kind, title, &year, imdb, season, episode,
                    endpoint, &seed,
                )
                .await,
            )
        }))
        .await;

        for (label, body_result) in payloads {
            let body = match body_result {
                Ok(body) if !body.trim().is_empty() => body,
                Ok(_) => {
                    provider_errors.push(format!("{label} returned an empty source payload"));
                    continue;
                }
                Err(error) => {
                    provider_errors.push(format!("{label}: {error}"));
                    continue;
                }
            };
            let payload = match self.decrypt(&body, tmdb_id, &seed).await {
                Ok(payload) => payload,
                Err(error) => {
                    provider_errors.push(format!("{label} decryption failed: {error}"));
                    continue;
                }
            };
            let inherited = vec![
                ("User-Agent".into(), UA.into()),
                ("Referer".into(), format!("{PLAYER}/")),
                ("Origin".into(), PLAYER.into()),
            ];
            let server_source_start = sources.len();
            if let Some(entries) = payload.get("sources").and_then(Value::as_array) {
                for entry in entries {
                    let Some(url) = entry
                        .get("url")
                        .or_else(|| entry.get("file"))
                        .and_then(Value::as_str)
                    else {
                        continue;
                    };
                    if validate_media_url(url).is_err() || !seen.insert(url.to_string()) {
                        continue;
                    }
                    let quality = entry
                        .get("quality")
                        .and_then(Value::as_str)
                        .unwrap_or("Auto");
                    let source_type = entry
                        .get("type")
                        .or_else(|| entry.get("mimeType"))
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let Some(mime) = classify_videasy_media_mime(url, source_type) else {
                        // An unknown URL may be an iframe/player page. Never
                        // default it to HLS; VLC requires an actual media URL.
                        continue;
                    };
                    sources.push(ResolvedExternalSource {
                        label: format!("Videasy {label} · {quality}"),
                        url: url.to_string(),
                        headers: inherited.clone(),
                        mime_type: Some(mime.into()),
                        subtitles: Vec::new(),
                    });
                }
            }
            if let Some(entries) = payload.get("subtitles").and_then(Value::as_array) {
                for entry in entries {
                    if let Some(url) = entry
                        .get("url")
                        .or_else(|| entry.get("file"))
                        .and_then(Value::as_str)
                    {
                        if validate_media_url(url).is_ok() {
                            let lang = entry
                                .get("label")
                                .or_else(|| entry.get("language"))
                                .or_else(|| entry.get("lang"))
                                .and_then(Value::as_str)
                                .unwrap_or("Unknown");
                            for source in &mut sources[server_source_start..] {
                                if !source.subtitles.iter().any(|(_, existing)| existing == url) {
                                    source.subtitles.push((lang.to_string(), url.to_string()));
                                }
                            }
                        }
                    }
                }
            }
        }
        if sources.is_empty() {
            let details = provider_errors
                .into_iter()
                .take(6)
                .collect::<Vec<_>>()
                .join("; ");
            return Err(if details.is_empty() {
                ProviderError::NotFound
            } else {
                ProviderError::Unavailable(format!(
                    "Videasy returned no playable direct media sources: {details}"
                ))
            });
        }
        Ok(sources)
    }
}

fn videasy_decrypt_payload(text: &str, tmdb_id: u64, seed: &str) -> Value {
    serde_json::json!({
        "text": text,
        "id": tmdb_id,
        "seed": seed
    })
}

fn classify_videasy_media_mime(url: &str, source_type: &str) -> Option<&'static str> {
    let lower_url = url.to_ascii_lowercase();
    let path = lower_url.split(['?', '#']).next().unwrap_or(&lower_url);
    let lower_type = source_type.to_ascii_lowercase();
    if path.ends_with(".m3u8") || lower_type.contains("mpegurl") || lower_type.contains("hls") {
        Some("application/vnd.apple.mpegurl")
    } else if path.ends_with(".mp4") || lower_type.contains("mp4") {
        Some("video/mp4")
    } else if path.ends_with(".mpd") || lower_type.contains("dash") {
        Some("application/dash+xml")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decrypt_payload_uses_numeric_tmdb_id() {
        let payload = videasy_decrypt_payload("encrypted", 1399, "seed");
        assert_eq!(payload.get("id").and_then(Value::as_u64), Some(1399));
        assert_eq!(
            payload.get("text").and_then(Value::as_str),
            Some("encrypted")
        );
    }

    #[test]
    fn classifies_only_known_videasy_media_formats() {
        assert_eq!(
            classify_videasy_media_mime("https://cdn.example/master.m3u8?token=x", ""),
            Some("application/vnd.apple.mpegurl")
        );
        assert_eq!(
            classify_videasy_media_mime("https://cdn.example/video", "video/mp4"),
            Some("video/mp4")
        );
        assert_eq!(
            classify_videasy_media_mime("https://cdn.example/embed/123", "text/html"),
            None
        );
    }

    #[test]
    fn uses_only_the_current_wecollege_api() {
        assert_eq!(API_CONFIGS.len(), 1);
        assert_eq!(API_CONFIGS[0].0, "https://api.wecollege.net");
        assert_eq!(API_CONFIGS[0].1, "sources");
    }

    #[test]
    fn current_server_list_is_unique_and_complete() {
        let unique = CURRENT_PROVIDERS
            .iter()
            .map(|(server, _)| *server)
            .collect::<HashSet<_>>();
        assert_eq!(unique.len(), CURRENT_PROVIDERS.len());
        for expected in ["miami", "boise", "austin", "delhi", "cancun"] {
            assert!(
                unique.contains(expected),
                "missing Videasy server: {expected}"
            );
        }
    }

    #[test]
    fn current_api_is_tried_before_legacy_speedracelight() {
        assert_eq!(API_CONFIGS[0].0, "https://api.wecollege.net");
        assert_eq!(API_CONFIGS[0].1, "sources");
        assert_eq!(API_CONFIGS[1].0, "https://api.speedracelight.com");
        assert_eq!(API_CONFIGS[1].1, "sources-with-title");
    }

    #[test]
    fn title_is_pre_encoded_before_reqwest_query_encoding() {
        let encoded = url::form_urlencoded::byte_serialize("Game of Thrones".as_bytes())
            .collect::<String>()
            .replace('+', "%20");
        assert_eq!(encoded, "Game%20of%20Thrones");
    }
}
