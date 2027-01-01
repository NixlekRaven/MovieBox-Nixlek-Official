//! HdBox / WeFeed playback API integration.
use super::{ResolvedExternalSource, source_from_json};
use crate::providers::models::{MediaType, ProviderError};
use reqwest::Client;
use scraper::{Html, Selector};
use serde_json::{Value, json};
use std::time::Duration;

const SEARCH_BASE: &str = "https://moviebox.ph";
const API_BASE: &str = "https://h5-api.aoneroom.com/wefeed-h5api-bff";
const PLAYER_BASE: &str = "https://netfilm.world";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct HdBoxClient {
    client: Client,
}

impl Default for HdBoxClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HdBoxClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(16))
            .build()
            .unwrap_or_default();
        Self { client }
    }

    async fn get_json(
        &self,
        url: &str,
        referer: &str,
        origin: &str,
    ) -> Result<Value, ProviderError> {
        self.client
            .get(url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, referer)
            .header(reqwest::header::ORIGIN, origin)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .error_for_status()
            .map_err(|e| ProviderError::Unavailable(e.to_string()))?
            .json()
            .await
            .map_err(|e| ProviderError::Parsing(e.to_string()))
    }

    pub async fn resolve(
        &self,
        clean_title: &str,
        media_type: MediaType,
        season: Option<usize>,
        episode: Option<usize>,
    ) -> Result<Vec<ResolvedExternalSource>, ProviderError> {
        let title = clean_title.trim();
        if title.is_empty() {
            return Err(ProviderError::NotFound);
        }
        let search_url = format!(
            "{SEARCH_BASE}/web/searchResult?keyword={}",
            url::form_urlencoded::byte_serialize(title.as_bytes()).collect::<String>()
        );
        let search_html = self
            .client
            .get(&search_url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::ORIGIN, SEARCH_BASE)
            .header(reqwest::header::REFERER, format!("{SEARCH_BASE}/"))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .error_for_status()
            .map_err(|e| ProviderError::Unavailable(e.to_string()))?
            .text()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let resolved_slug = {
            let document = Html::parse_document(&search_html);
            let selector = Selector::parse("a[href]").expect("static selector");
            let target = match media_type {
                MediaType::Movie => "moviedetail",
                MediaType::Series => "tvdetail",
            };
            let links = document
                .select(&selector)
                .filter_map(|node| node.value().attr("href"))
                .filter(|href| href.contains(target) || href.contains("/detail/"))
                .map(str::to_string)
                .collect::<Vec<_>>();
            let normalized_title = normalize_slug(title);
            let mut ranked = links
                .into_iter()
                .filter_map(|href| {
                    let clean_href = href.split(['?', '#']).next().unwrap_or(href.as_str());
                    let slug = clean_href
                        .rsplit('/')
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    if slug.is_empty() {
                        return None;
                    }
                    let score = if normalize_slug(&slug).contains(&normalized_title) {
                        2
                    } else {
                        1
                    };
                    Some((score, slug))
                })
                .collect::<Vec<_>>();
            ranked.sort_by(|a, b| b.0.cmp(&a.0));
            ranked
                .first()
                .map(|(_, slug)| slug.clone())
                .ok_or(ProviderError::NotFound)?
        };

        let detail = self
            .get_json(
                &format!(
                    "{API_BASE}/detail?detailPath={}",
                    url::form_urlencoded::byte_serialize(resolved_slug.as_bytes())
                        .collect::<String>()
                ),
                &format!("{SEARCH_BASE}/"),
                SEARCH_BASE,
            )
            .await?;
        let subject_id = detail
            .pointer("/data/subject/subjectId")
            .or_else(|| detail.pointer("/subject/subjectId"))
            .and_then(|value| {
                value
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| value.as_u64().map(|number| number.to_string()))
            })
            .filter(|id| !id.is_empty())
            .ok_or(ProviderError::NotFound)?;

        let is_tv = media_type == MediaType::Series;
        let season_num = season.unwrap_or(1);
        let episode_num = episode.unwrap_or(1);
        let payload = json!({
            "subjectId": subject_id,
            "category": if is_tv { 2 } else { 1 },
            "season": if is_tv { Some(season_num) } else { None },
            "episode": if is_tv { Some(episode_num) } else { None },
            "language": "en"
        });
        let play_response = self
            .client
            .post(format!("{API_BASE}/v1/videoplay/info"))
            .json(&payload)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ORIGIN, PLAYER_BASE)
            .header(reqwest::header::REFERER, format!("{PLAYER_BASE}/"))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .error_for_status()
            .map_err(|e| ProviderError::Unavailable(e.to_string()))?
            .json::<Value>()
            .await
            .map_err(|e| ProviderError::Parsing(e.to_string()))?;
        let data = play_response.get("data").unwrap_or(&play_response);
        let inherited = vec![
            ("Referer".to_string(), format!("{PLAYER_BASE}/")),
            ("Origin".to_string(), PLAYER_BASE.to_string()),
            ("User-Agent".to_string(), USER_AGENT.to_string()),
        ];
        let mut sources = Vec::new();
        if let Some(streams) = data.get("streams").and_then(Value::as_array) {
            for (index, stream) in streams.iter().enumerate() {
                let Some(url) = stream.get("url").and_then(Value::as_str) else {
                    continue;
                };
                let quality = stream
                    .get("resolution")
                    .or_else(|| stream.get("quality"))
                    .and_then(Value::as_str)
                    .unwrap_or(if index == 0 { "1080p" } else { "720p" });
                let normalized = json!({"url":url,"label":format!("HdBox · {quality}"),"type":"application/vnd.apple.mpegurl","headers":stream.get("headers").cloned().unwrap_or(json!({}))});
                if let Ok(source) = source_from_json(&normalized, "HdBox", &inherited) {
                    sources.push(source);
                }
            }
        } else if let Some(url) = data.get("videoUrl").and_then(Value::as_str) {
            let normalized =
                json!({"url":url,"label":"HdBox · Auto","type":"application/vnd.apple.mpegurl"});
            if let Ok(source) = source_from_json(&normalized, "HdBox", &inherited) {
                sources.push(source);
            }
        }
        if sources.is_empty() {
            let slug =
                url::form_urlencoded::byte_serialize(resolved_slug.as_bytes()).collect::<String>();
            let source_type = if is_tv {
                "%2Fshow%2Fdetail"
            } else {
                "%2Fmovie%2Fdetail"
            };
            let fallback_url = format!(
                "{PLAYER_BASE}/api/source/{subject_id}?slug={slug}&s={}&e={}&type={source_type}",
                if is_tv {
                    season_num.to_string()
                } else {
                    String::new()
                },
                if is_tv {
                    episode_num.to_string()
                } else {
                    String::new()
                },
            );
            // This endpoint is a source API, not a media URL. Resolve its JSON
            // payload before exposing anything to playback or the downloader.
            if let Ok(fallback_data) = self
                .get_json(&fallback_url, &format!("{PLAYER_BASE}/"), PLAYER_BASE)
                .await
            {
                let mut candidates = Vec::new();
                collect_source_objects(&fallback_data, &mut candidates, 0);
                for candidate in candidates {
                    if let Ok(source) = source_from_json(&candidate, "HdBox", &inherited) {
                        if !sources
                            .iter()
                            .any(|existing: &ResolvedExternalSource| existing.url == source.url)
                        {
                            sources.push(source);
                        }
                    }
                }
            }
        }
        if let Some(subtitles) = data.get("subtitles").and_then(Value::as_array) {
            for subtitle in subtitles {
                if let Some(url) = subtitle
                    .get("url")
                    .or_else(|| subtitle.get("file"))
                    .and_then(Value::as_str)
                {
                    let label = subtitle
                        .get("label")
                        .or_else(|| subtitle.get("language"))
                        .or_else(|| subtitle.get("lang"))
                        .and_then(Value::as_str)
                        .unwrap_or("Subtitle");
                    for source in &mut sources {
                        source.subtitles.push((label.to_string(), url.to_string()));
                    }
                }
            }
        }
        if sources.is_empty() {
            return Err(ProviderError::NotFound);
        }
        Ok(sources)
    }
}

fn collect_source_objects(value: &Value, output: &mut Vec<Value>, depth: usize) {
    if depth > 8 {
        return;
    }
    if let Some(object) = value.as_object() {
        let has_url = ["url", "file", "src", "link", "stream", "hls", "mp4"]
            .iter()
            .any(|key| object.get(*key).and_then(Value::as_str).is_some());
        if has_url {
            output.push(value.clone());
        }
        for child in object.values() {
            if child.is_object() || child.is_array() {
                collect_source_objects(child, output, depth + 1);
            }
        }
    } else if let Some(array) = value.as_array() {
        for child in array {
            collect_source_objects(child, output, depth + 1);
        }
    }
}

fn normalize_slug(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
