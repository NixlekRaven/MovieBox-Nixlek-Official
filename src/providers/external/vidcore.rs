//! VidCore's public source API integration.
//!
//! The provider returns nested server/source objects. We flatten both levels,
//! retain per-server headers, de-duplicate URLs, and use its skip parameter to
//! request additional server groups without depending on a third-party proxy.

use super::{ResolvedExternalSource, source_from_json, validate_media_url};
use crate::providers::models::{MediaType, ProviderError};
use reqwest::Client;
use serde_json::Value;
use std::{collections::HashSet, time::Duration};

const BASES: [&str; 2] = ["https://www.vidcore.org", "https://vidcore.org"];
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
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(18))
            .build()
            .unwrap_or_default();
        Self { client }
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
        let kind = match media_type {
            MediaType::Movie => "movie",
            MediaType::Series => "tv",
        };
        let mut output = Vec::new();
        let mut seen_urls = HashSet::new();
        let mut skipped = HashSet::new();
        let mut last_error = None;

        for base in BASES {
            for round in 0..4 {
                let mut request = self
                    .client
                    .get(format!("{base}/api/sources"))
                    .query(&[("id", tmdb_id.to_string()), ("type", kind.to_string())])
                    .header(reqwest::header::USER_AGENT, USER_AGENT)
                    .header(
                        reqwest::header::REFERER,
                        format!("{base}/embed/{kind}/{tmdb_id}"),
                    )
                    .header(reqwest::header::ORIGIN, base)
                    .header(reqwest::header::ACCEPT, "application/json");
                if media_type == MediaType::Series {
                    if let Some(value) = season {
                        request = request.query(&[("season", value.to_string())]);
                    }
                    if let Some(value) = episode {
                        request = request.query(&[("episode", value.to_string())]);
                    }
                }
                if round > 0 && !skipped.is_empty() {
                    request = request.query(&[(
                        "skip",
                        skipped.iter().cloned().collect::<Vec<_>>().join(","),
                    )]);
                }

                let response = match request.send().await {
                    Ok(response) => match response.error_for_status() {
                        Ok(response) => response,
                        Err(error) => {
                            last_error = Some(ProviderError::Unavailable(error.to_string()));
                            break;
                        }
                    },
                    Err(error) => {
                        last_error = Some(ProviderError::Network(error.to_string()));
                        break;
                    }
                };
                let payload: Value = match response.json().await {
                    Ok(payload) => payload,
                    Err(error) => {
                        last_error = Some(ProviderError::Parsing(error.to_string()));
                        break;
                    }
                };
                let groups = payload
                    .get("sources")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if groups.is_empty() {
                    break;
                }

                for group in groups {
                    let label = group
                        .get("label")
                        .or_else(|| group.get("provider"))
                        .or_else(|| group.get("server"))
                        .and_then(Value::as_str)
                        .unwrap_or("VidCore");
                    skipped.insert(label.to_string());

                    let mut inherited = Vec::new();
                    if let Some(headers) = group.get("headers").and_then(Value::as_object) {
                        for (name, value) in headers {
                            if let Some(value) = value.as_str() {
                                inherited.push((name.clone(), value.to_string()));
                            }
                        }
                    }
                    for (name, value) in [
                        ("Referer".to_string(), format!("{base}/")),
                        ("Origin".to_string(), base.to_string()),
                        ("User-Agent".to_string(), USER_AGENT.to_string()),
                    ] {
                        if !inherited.iter().any(|(existing, _): &(String, String)| {
                            existing.eq_ignore_ascii_case(&name)
                        }) {
                            inherited.push((name, value));
                        }
                    }
                    let group_subtitles = group
                        .get("data")
                        .and_then(|data| data.get("subtitles"))
                        .and_then(Value::as_array)
                        .map(|subs| {
                            subs.iter()
                                .filter_map(|sub| {
                                    let url = sub
                                        .get("url")
                                        .or_else(|| sub.get("file"))
                                        .and_then(Value::as_str)?;
                                    if validate_media_url(url).is_err() {
                                        return None;
                                    }
                                    let label = sub
                                        .get("label")
                                        .or_else(|| sub.get("lang"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("Subtitle");
                                    Some((label.to_string(), url.to_string()))
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    let nested = group
                        .get("data")
                        .and_then(|data| data.get("sources"))
                        .or_else(|| group.get("sources"))
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_else(|| {
                            if group.get("url").and_then(Value::as_str).is_some() {
                                vec![group.clone()]
                            } else {
                                Vec::new()
                            }
                        });

                    for source in nested {
                        let mut headers = inherited.clone();
                        if let Some(object) = source.get("headers").and_then(Value::as_object) {
                            for (name, value) in object {
                                if let Some(value) = value.as_str() {
                                    headers.push((name.clone(), value.to_string()));
                                }
                            }
                        }
                        match source_from_json(&source, label, &headers) {
                            Ok(mut source) => {
                                if !seen_urls.insert(source.url.clone()) {
                                    continue;
                                }
                                if source.mime_type.is_none() {
                                    source.mime_type = source
                                        .url
                                        .to_ascii_lowercase()
                                        .contains(".mpd")
                                        .then(|| "application/dash+xml".into());
                                }
                                for (label, url) in &group_subtitles {
                                    if !source
                                        .subtitles
                                        .iter()
                                        .any(|(existing, _)| existing == label)
                                    {
                                        source.subtitles.push((label.clone(), url.clone()));
                                    }
                                }
                                output.push(source);
                            }
                            Err(_) => continue,
                        }
                    }
                }
                if output.is_empty() || round == 3 || skipped.len() >= 12 {
                    break;
                }
            }
            if !output.is_empty() {
                break;
            }
        }

        if output.is_empty() {
            return Err(last_error.unwrap_or(ProviderError::NotFound));
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_domains_are_https_and_distinct() {
        assert!(BASES.iter().all(|base| base.starts_with("https://")));
        assert_ne!(BASES[0], BASES[1]);
    }
}
