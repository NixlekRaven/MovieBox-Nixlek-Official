//! Shared AJAX player resolver used by HDToday and SFlix.
use super::{ResolvedExternalSource, source_from_json};
use crate::providers::models::{MediaType, ProviderError};
use reqwest::{Client, Url};
use scraper::{Html, Selector};
use serde_json::Value;
use std::time::Duration;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct AjaxCatalogClient {
    client: Client,
    domains: &'static [&'static str],
    label: &'static str,
}

impl AjaxCatalogClient {
    pub fn new(domains: &'static [&'static str], label: &'static str) -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(18))
            .build()
            .unwrap_or_default();
        Self {
            client,
            domains,
            label,
        }
    }

    async fn get_text(
        &self,
        url: &str,
        referer: &str,
        ajax: bool,
    ) -> Result<String, ProviderError> {
        let mut request = self
            .client
            .get(url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, referer)
            .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
            .header(
                reqwest::header::ACCEPT,
                if ajax {
                    "application/json, text/javascript, */*; q=0.01"
                } else {
                    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"
                },
            )
            .header("sec-fetch-site", "same-origin")
            .header("sec-fetch-mode", if ajax { "cors" } else { "navigate" })
            .header("sec-fetch-dest", if ajax { "empty" } else { "document" });
        if let Ok(parsed) = Url::parse(referer) {
            request = request.header(
                reqwest::header::ORIGIN,
                parsed.origin().ascii_serialization(),
            );
        }
        if ajax {
            request = request.header("X-Requested-With", "XMLHttpRequest");
        }

        let mut last_error = None;
        for attempt in 0..3u64 {
            let retry = request.try_clone().ok_or_else(|| {
                ProviderError::Unavailable("Could not retry provider catalogue request".into())
            })?;
            match retry.send().await {
                Ok(response)
                    if response.status().is_server_error()
                        || response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS =>
                {
                    last_error = Some(ProviderError::Unavailable(format!(
                        "{} request to {} returned HTTP {}",
                        self.label,
                        url,
                        response.status().as_u16()
                    )));
                }
                Ok(response) => {
                    return response
                        .error_for_status()
                        .map_err(|error| {
                            ProviderError::Unavailable(format!(
                                "{} request to {} failed: {}",
                                self.label, url, error
                            ))
                        })?
                        .text()
                        .await
                        .map_err(|error| {
                            ProviderError::Network(format!(
                                "{} response from {} could not be read: {}",
                                self.label, url, error
                            ))
                        });
                }
                Err(error) => {
                    last_error = Some(ProviderError::Network(format!(
                        "{} connection to {} failed: {}",
                        self.label, url, error
                    )));
                }
            }
            if attempt < 2 {
                tokio::time::sleep(std::time::Duration::from_millis(300 * (attempt + 1))).await;
            }
        }
        Err(last_error.unwrap_or(ProviderError::NotFound))
    }

    async fn get_json(&self, url: &str, referer: &str) -> Result<Value, ProviderError> {
        let body = self.get_text(url, referer, true).await?;
        serde_json::from_str(&body).map_err(|error| {
            ProviderError::Parsing(format!(
                "{} returned invalid JSON from {}: {}",
                self.label, url, error
            ))
        })
    }

    pub async fn resolve(
        &self,
        clean_title: &str,
        media_type: MediaType,
        season: Option<usize>,
        episode: Option<usize>,
    ) -> Result<Vec<ResolvedExternalSource>, ProviderError> {
        let title_slug = clean_title
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        if title_slug.is_empty() {
            return Err(ProviderError::NotFound);
        }

        let kind = match media_type {
            MediaType::Movie => "movie",
            MediaType::Series => "tv",
        };
        let mut last_error = None;
        for base in self.domains {
            let search_url = format!("{base}/search/{title_slug}");
            let search_html = match self.get_text(&search_url, &format!("{base}/"), false).await {
                Ok(html) => html,
                Err(error) => {
                    last_error = Some(error);
                    continue;
                }
            };
            let watch_path = {
                let document = Html::parse_document(&search_html);
                let selector = Selector::parse("a[href]").expect("static selector");
                let target_title = normalize_slug(clean_title);
                document.select(&selector).find_map(|node| {
                    let href = node.value().attr("href")?;
                    if !href.starts_with(&format!("/{kind}/watch-")) {
                        return None;
                    }
                    let result_title = node
                        .value()
                        .attr("title")
                        .map(str::to_string)
                        .unwrap_or_else(|| node.text().collect::<String>());
                    let result_title = normalize_slug(&result_title);
                    if !result_title.is_empty()
                        && (result_title == target_title
                            || result_title.starts_with(&target_title)
                            || target_title.starts_with(&result_title))
                    {
                        Some(href.to_string())
                    } else {
                        None
                    }
                })
            };
            let Some(watch_path) = watch_path else {
                continue;
            };
            let watch_url = if watch_path.starts_with("http") {
                watch_path.clone()
            } else {
                format!("{base}{watch_path}")
            };

            let watch_html = match self.get_text(&watch_url, &format!("{base}/"), false).await {
                Ok(html) => html,
                Err(error) => {
                    last_error = Some(error);
                    continue;
                }
            };
            let media_id = {
                let watch_doc = Html::parse_document(&watch_html);
                let data_selector = Selector::parse("[data-id]").expect("static selector");
                watch_doc
                    .select(&data_selector)
                    .filter_map(|node| node.value().attr("data-id"))
                    .find(|value| value.chars().all(|c| c.is_ascii_digit()) && !value.is_empty())
                    .map(str::to_string)
            }
            .or_else(|| {
                watch_path
                    .rsplit('-')
                    .next()
                    .filter(|v| v.chars().all(|c| c.is_ascii_digit()))
                    .map(str::to_string)
            });
            let Some(media_id) = media_id else { continue };

            let is_sflix = self.label == "SFlix";
            let (_episode_html, server_ids) = if is_sflix && media_type == MediaType::Movie {
                let html = match self
                    .get_text(
                        &format!("{base}/ajax/movie/episodes/{media_id}"),
                        &watch_url,
                        true,
                    )
                    .await
                {
                    Ok(value) => value,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
                let doc = Html::parse_fragment(&html);
                let selector = Selector::parse(".link-item[data-id]").expect("static selector");
                let ids = doc
                    .select(&selector)
                    .filter_map(|node| node.value().attr("data-id").map(str::to_string))
                    .take(4)
                    .collect::<Vec<_>>();
                (html, ids)
            } else if is_sflix {
                let seasons_html = match self
                    .get_text(
                        &format!("{base}/ajax/v2/tv/seasons/{media_id}"),
                        &watch_url,
                        true,
                    )
                    .await
                {
                    Ok(value) => value,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
                let wanted_season = season.unwrap_or(1);
                let season_id = extract_sflix_season_id(&seasons_html, wanted_season);
                let Some(season_id) = season_id else {
                    last_error = Some(ProviderError::NotFound);
                    continue;
                };
                let episodes_html = match self
                    .get_text(
                        &format!("{base}/ajax/v2/season/episodes/{season_id}"),
                        &watch_url,
                        true,
                    )
                    .await
                {
                    Ok(value) => value,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
                let episode_id = {
                    let episodes_doc = Html::parse_fragment(&episodes_html);
                    let episode_selector = Selector::parse(r#"div.flw-item[id^="episode-"], .episode-item[data-id], [data-id][data-number]"#).expect("static selector");
                    let wanted_episode = episode.unwrap_or(1);
                    episodes_doc.select(&episode_selector).find_map(|node| {
                        let number = node
                            .value()
                            .attr("data-number")
                            .and_then(|value| value.parse::<usize>().ok())
                            .or_else(|| {
                                let title = node
                                    .value()
                                    .attr("title")
                                    .or_else(|| node.value().attr("data-title"))
                                    .unwrap_or_default();
                                title
                                    .split(|c: char| !c.is_ascii_digit())
                                    .filter(|part| !part.is_empty())
                                    .next()
                                    .and_then(|part| part.parse::<usize>().ok())
                            });
                        if number != Some(wanted_episode) {
                            return None;
                        }
                        node.value()
                            .attr("data-id")
                            .map(str::to_string)
                            .or_else(|| {
                                node.value()
                                    .attr("id")
                                    .and_then(|value| value.strip_prefix("episode-"))
                                    .map(str::to_string)
                            })
                    })
                };
                let Some(episode_id) = episode_id else {
                    last_error = Some(ProviderError::NotFound);
                    continue;
                };
                let servers_html = match self
                    .get_text(
                        &format!("{base}/ajax/v2/episode/servers/{episode_id}"),
                        &watch_url,
                        true,
                    )
                    .await
                {
                    Ok(value) => value,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
                let ids = {
                    let servers_doc = Html::parse_fragment(&servers_html);
                    let server_selector =
                        Selector::parse(".link-item[data-id]").expect("static selector");
                    servers_doc
                        .select(&server_selector)
                        .filter_map(|node| node.value().attr("data-id").map(str::to_string))
                        .take(4)
                        .collect::<Vec<_>>()
                };
                (episodes_html, ids)
            } else {
                let episode_data = match self
                    .get_json(&format!("{base}/ajax/episode/list/{media_id}"), &watch_url)
                    .await
                {
                    Ok(value) => value,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
                let episode_html = episode_data
                    .get("html")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let target_episode_id = {
                    let episode_doc = Html::parse_fragment(&episode_html);
                    let episode_selector = Selector::parse(r#"div.flw-item[id^="episode-"], .episode-item[data-id], [data-id][data-number]"#).expect("static selector");
                    if media_type == MediaType::Series {
                        let wanted = episode.ok_or_else(|| {
                            ProviderError::Unavailable(
                                "episode number is required for series playback".into(),
                            )
                        })?;
                        let number_selector =
                            Selector::parse("[data-number]").expect("static selector");
                        episode_doc.select(&number_selector).find_map(|node| {
                            let number = node.value().attr("data-number")?.parse::<usize>().ok()?;
                            let listed_season = node
                                .value()
                                .attr("data-season")
                                .and_then(|value| value.parse::<usize>().ok());
                            let season_matches =
                                listed_season.is_none_or(|listed| listed == season.unwrap_or(1));
                            if number == wanted && season_matches {
                                node.value().attr("data-id").map(str::to_string)
                            } else {
                                None
                            }
                        })
                    } else {
                        episode_doc
                            .select(&episode_selector)
                            .find_map(|node| node.value().attr("data-id").map(str::to_string))
                    }
                };
                let Some(target_episode_id) = target_episode_id else {
                    continue;
                };
                let servers = match self
                    .get_json(
                        &format!("{base}/ajax/episode/servers/{target_episode_id}"),
                        &watch_url,
                    )
                    .await
                {
                    Ok(value) => value,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
                let server_html = servers
                    .get("html")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let ids = {
                    let server_doc = Html::parse_fragment(server_html);
                    let selector = Selector::parse("[data-id]").expect("static selector");
                    server_doc
                        .select(&selector)
                        .filter_map(|node| node.value().attr("data-id").map(str::to_string))
                        .take(4)
                        .collect::<Vec<_>>()
                };
                (episode_html, ids)
            };
            let inherited = vec![
                ("Referer".to_string(), format!("{base}/")),
                ("Origin".to_string(), base.to_string()),
                ("User-Agent".to_string(), USER_AGENT.to_string()),
            ];
            let mut sources = Vec::new();
            for server_id in server_ids {
                let source_data = if is_sflix {
                    match self
                        .get_json(&format!("{base}/ajax/sources/{server_id}"), &watch_url)
                        .await
                    {
                        Ok(value) => value,
                        Err(error) => {
                            last_error = Some(error);
                            continue;
                        }
                    }
                } else {
                    match self
                        .get_json(
                            &format!("{base}/ajax/episode/sources/{server_id}"),
                            &watch_url,
                        )
                        .await
                    {
                        Ok(value) => value,
                        Err(error) => {
                            last_error = Some(error);
                            continue;
                        }
                    }
                };
                let Some(raw_url) = source_data.get("link").and_then(Value::as_str) else {
                    continue;
                };
                let url = if let Ok(absolute) = Url::parse(raw_url) {
                    absolute.to_string()
                } else {
                    match Url::parse(base).and_then(|origin| origin.join(raw_url)) {
                        Ok(url) => url.to_string(),
                        Err(_) => continue,
                    }
                };
                let quality = source_data
                    .get("quality")
                    .or_else(|| source_data.get("label"))
                    .or_else(|| source_data.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("Auto");
                let source_type = source_data
                    .get("type")
                    .or_else(|| source_data.get("mimeType"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let Some(mime) = classify_media_mime(&url, source_type) else {
                    // The AJAX "link" is often an embed page. Do not label it
                    // as HLS merely to make it appear in the source picker.
                    continue;
                };
                let mut normalized = serde_json::json!({
                    "url": url,
                    "label": format!("{} · {}", self.label, quality),
                    "type": mime
                });
                if let Some(headers) = source_data.get("headers") {
                    normalized["headers"] = headers.clone();
                }
                if let Some(subtitles) = source_data.get("subtitles") {
                    normalized["subtitles"] = subtitles.clone();
                }
                if let Ok(source) = source_from_json(&normalized, self.label, &inherited) {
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

fn extract_sflix_season_id(html: &str, wanted_season: usize) -> Option<String> {
    let document = Html::parse_fragment(html);
    let selector = Selector::parse(".dropdown-item[data-id], a[data-id]").expect("static selector");

    document
        .select(&selector)
        .find_map(|node| {
            let label = node.text().collect::<String>();
            let number = label
                .split(|c: char| !c.is_ascii_digit())
                .find(|part| !part.is_empty())
                .and_then(|part| part.parse::<usize>().ok());
            let id = node.value().attr("data-id")?;
            (number == Some(wanted_season)).then(|| id.to_string())
        })
        .or_else(|| {
            (wanted_season == 1)
                .then(|| {
                    document
                        .select(&selector)
                        .find_map(|node| node.value().attr("data-id").map(str::to_string))
                })
                .flatten()
        })
}

/// Classify only URLs that identify a media format. Embed-player pages must
/// never be mislabeled as HLS: VLC cannot play an HTML player page.
fn classify_media_mime(url: &str, source_type: &str) -> Option<&'static str> {
    let lower_url = url.to_ascii_lowercase();
    let path = lower_url.split(['?', '#']).next().unwrap_or(&lower_url);
    let lower_type = source_type.to_ascii_lowercase();

    if path.ends_with(".mp4") || lower_type.contains("mp4") {
        Some("video/mp4")
    } else if path.ends_with(".m3u8")
        || lower_type.contains("mpegurl")
        || lower_type.contains("m3u8")
        || lower_type.contains("hls")
    {
        Some("application/vnd.apple.mpegurl")
    } else if path.ends_with(".mpd") || lower_type.contains("dash") {
        Some("application/dash+xml")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::classify_media_mime;

    #[test]
    fn classifies_direct_mp4_and_hls_sources() {
        assert_eq!(
            classify_media_mime("https://cdn.example/video.mp4?token=x", ""),
            Some("video/mp4")
        );
        assert_eq!(
            classify_media_mime("https://cdn.example/master.m3u8?token=x", ""),
            Some("application/vnd.apple.mpegurl")
        );
        assert_eq!(
            classify_media_mime("https://cdn.example/play", "application/x-mpegURL"),
            Some("application/vnd.apple.mpegurl")
        );
        assert_eq!(
            classify_media_mime("https://cdn.example/play", "hls"),
            Some("application/vnd.apple.mpegurl")
        );
        assert_eq!(
            classify_media_mime("https://cdn.example/manifest.mpd", ""),
            Some("application/dash+xml")
        );
    }

    #[test]
    fn does_not_treat_embed_pages_as_hls_streams() {
        assert_eq!(
            classify_media_mime("https://embed.example/embed-4/abc123", ""),
            None
        );
        assert_eq!(
            classify_media_mime("https://embed.example/watch?id=123", "text/html"),
            None
        );
    }
}

pub fn hdtoday_client() -> AjaxCatalogClient {
    AjaxCatalogClient::new(&["https://hdtodayz.to", "https://hdtoday.tv"], "HDToday")
}

pub fn sflix_client() -> AjaxCatalogClient {
    AjaxCatalogClient::new(
        &["https://sflix.to", "https://sflix.ps", "https://sflix2.to"],
        "SFlix",
    )
}

fn normalize_slug(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
