//! FlixHQz source API resolver.
use super::{ResolvedExternalSource, source_from_json};
use crate::providers::models::{MediaType, ProviderError};
use reqwest::Client;
use serde_json::Value;
use std::time::Duration;

const BASES: [&str; 2] = ["https://www.flixhqz.to", "https://flixhqz.to"];
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct FlixHqzClient {
    client: Client,
}

impl Default for FlixHqzClient {
    fn default() -> Self {
        Self::new()
    }
}

impl FlixHqzClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(16))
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
        let mut last_error = None;
        for base in BASES {
            let mut params = vec![
                ("id".to_string(), tmdb_id.to_string()),
                (
                    "type".to_string(),
                    if media_type == MediaType::Movie {
                        "movie".to_string()
                    } else {
                        "tv".to_string()
                    },
                ),
            ];
            if media_type == MediaType::Series {
                if let Some(season) = season {
                    params.push(("season".into(), season.to_string()));
                }
                if let Some(episode) = episode {
                    params.push(("episode".into(), episode.to_string()));
                }
            }
            let response = match self
                .client
                .get(format!("{base}/api/movie/{tmdb_id}"))
                .query(&params)
                .header(reqwest::header::USER_AGENT, USER_AGENT)
                .header(reqwest::header::REFERER, format!("{base}/"))
                .header(reqwest::header::ORIGIN, base)
                .header(reqwest::header::ACCEPT, "application/json")
                .send()
                .await
            {
                Ok(response) => match response.error_for_status() {
                    Ok(response) => response,
                    Err(error) => {
                        last_error = Some(ProviderError::Unavailable(error.to_string()));
                        continue;
                    }
                },
                Err(error) => {
                    last_error = Some(ProviderError::Network(error.to_string()));
                    continue;
                }
            };
            let payload: Value = response
                .json()
                .await
                .map_err(|error| ProviderError::Parsing(error.to_string()))?;
            let Some(entries) = payload.get("sources").and_then(Value::as_array) else {
                continue;
            };
            let inherited = vec![
                ("Referer".to_string(), format!("{base}/")),
                ("Origin".to_string(), base.to_string()),
                ("User-Agent".to_string(), USER_AGENT.to_string()),
            ];
            let mut sources = Vec::new();
            for entry in entries {
                let mut normalized = entry.clone();
                if normalized.get("type").is_none() {
                    normalized["type"] = Value::String("application/vnd.apple.mpegurl".into());
                }
                if let Ok(source) = source_from_json(&normalized, "FlixHQz", &inherited) {
                    if !sources
                        .iter()
                        .any(|item: &ResolvedExternalSource| item.url == source.url)
                    {
                        sources.push(source);
                    }
                }
            }
            if !sources.is_empty() {
                return Ok(sources);
            }
        }
        Err(last_error.unwrap_or(ProviderError::NotFound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_hosts_are_https() {
        assert!(BASES.iter().all(|host| host.starts_with("https://")));
    }
}
