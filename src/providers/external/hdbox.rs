//! HdBox / WeFeed playback API integration.
use super::{ResolvedExternalSource, source_from_json};
use crate::providers::models::{MediaType, ProviderError};
use reqwest::Client;
use scraper::{Html, Selector};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const SEARCH_BASE: &str = "https://moviebox.ph";
const API_BASE: &str = "https://h5-api.aoneroom.com/wefeed-h5api-bff";
const PLAYER_BASE: &str = "https://netfilm.world";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct HdBoxClient {
    client: Client,
    token_cache: Arc<tokio::sync::Mutex<Option<(String, Instant)>>>,
}

impl Default for HdBoxClient {
    fn default() -> Self {
        Self::new()
    }
}

fn parse_guest_token(value: &str) -> Option<String> {
    serde_json::from_str::<Value>(value)
        .ok()?
        .get("token")
        .and_then(Value::as_str)
        .filter(|token| !token.trim().is_empty())
        .map(str::to_string)
}

fn parse_cookie_token(value: &str) -> Option<String> {
    value.split(';').find_map(|part| {
        let (name, token) = part.trim().split_once('=')?;
        (name.eq_ignore_ascii_case("token") && !token.trim().is_empty())
            .then(|| token.trim().to_string())
    })
}

impl HdBoxClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(16))
            .build()
            .unwrap_or_default();
        Self {
            client,
            token_cache: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    async fn guest_token(&self) -> Result<Option<String>, ProviderError> {
        {
            let cache = self.token_cache.lock().await;
            if let Some((token, expires_at)) = cache.as_ref() {
                if Instant::now() < *expires_at {
                    return Ok(Some(token.clone()));
                }
            }
        }

        let response = self
            .client
            .get(format!("{API_BASE}/home?host=moviebox.ph"))
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, format!("{SEARCH_BASE}/"))
            .header(reqwest::header::ORIGIN, SEARCH_BASE)
            .header(reqwest::header::ACCEPT, "application/json")
            .header("X-Client-Info", r#"{"timezone":"Asia/Dhaka"}"#)
            .header("X-Request-Lang", "en")
            .send()
            .await
            .map_err(|error| {
                ProviderError::Network(format!("HdBox guest-token request failed: {error}"))
            })?
            .error_for_status()
            .map_err(|error| {
                ProviderError::Unavailable(format!("HdBox guest-token endpoint failed: {error}"))
            })?;

        let token = response
            .headers()
            .get("x-user")
            .and_then(|value| value.to_str().ok())
            .and_then(parse_guest_token)
            .or_else(|| {
                response
                    .headers()
                    .get_all(reqwest::header::SET_COOKIE)
                    .iter()
                    .filter_map(|value| value.to_str().ok())
                    .find_map(parse_cookie_token)
            });
        if let Some(token) = token {
            *self.token_cache.lock().await =
                Some((token.clone(), Instant::now() + Duration::from_secs(300)));
            Ok(Some(token))
        } else {
            // Some mirrors still allow tokenless guest requests. Continue
            // without Authorization, but don't invent a token.
            Ok(None)
        }
    }

    async fn get_json(
        &self,
        url: &str,
        referer: &str,
        origin: &str,
        token: Option<&str>,
    ) -> Result<Value, ProviderError> {
        let mut request = self
            .client
            .get(url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, referer)
            .header(reqwest::header::ORIGIN, origin)
            .header(reqwest::header::ACCEPT, "application/json")
            .header("X-Client-Info", r#"{"timezone":"Asia/Dhaka"}"#)
            .header("X-Request-Lang", "en");
        if let Some(token) = token.filter(|value| !value.is_empty()) {
            request = request.bearer_auth(token);
        }
        request
            .send()
            .await
            .map_err(|error| {
                ProviderError::Network(format!("HdBox request to {url} failed: {error}"))
            })?
            .error_for_status()
            .map_err(|error| {
                ProviderError::Unavailable(format!("HdBox endpoint {url} failed: {error}"))
            })?
            .json()
            .await
            .map_err(|error| {
                ProviderError::Parsing(format!(
                    "HdBox endpoint {url} returned invalid JSON: {error}"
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
        let title = clean_title.trim();
        if title.is_empty() {
            return Err(ProviderError::NotFound);
        }
        let guest_token = self.guest_token().await?;
        // Prefer the structured search API. The SSR search page is retained
        // as a fallback because MovieBox sometimes changes its search payload.
        let search_payload = json!({ "keyword": title, "page": 1, "perPage": 20 });
        let mut search_request = self
            .client
            .post(format!("{API_BASE}/subject/search"))
            .json(&search_payload)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::ORIGIN, SEARCH_BASE)
            .header(reqwest::header::REFERER, format!("{SEARCH_BASE}/"))
            .header(reqwest::header::ACCEPT, "application/json")
            .header("X-Client-Info", r#"{"timezone":"Asia/Dhaka"}"#)
            .header("X-Request-Lang", "en");
        if let Some(token) = guest_token.as_deref().filter(|value| !value.is_empty()) {
            search_request = search_request.bearer_auth(token);
        }
        let api_search = search_request.send().await;
        let mut selected = match api_search {
            Ok(response) if response.status().is_success() => response
                .json::<Value>()
                .await
                .ok()
                .and_then(|payload| find_matching_subject(&payload, title, media_type)),
            _ => None,
        };

        if selected.is_none() {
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
                .map_err(|error| {
                    ProviderError::Network(format!(
                        "HdBox search request to {search_url} failed: {error}"
                    ))
                })?
                .error_for_status()
                .map_err(|error| {
                    ProviderError::Unavailable(format!(
                        "HdBox search endpoint {search_url} failed: {error}"
                    ))
                })?
                .text()
                .await
                .map_err(|error| {
                    ProviderError::Network(format!(
                        "HdBox search response could not be read: {error}"
                    ))
                })?;
            selected = find_matching_detail_slug(&search_html, title, media_type)
                .map(|slug| (slug, String::new()));
        }
        let (resolved_slug, search_subject_id) = selected.ok_or(ProviderError::NotFound)?;

        let subject_id = if !search_subject_id.is_empty() {
            search_subject_id
        } else {
            let detail = self
                .get_json(
                    &format!(
                        "{API_BASE}/detail?detailPath={}",
                        url::form_urlencoded::byte_serialize(resolved_slug.as_bytes())
                            .collect::<String>()
                    ),
                    &format!("{SEARCH_BASE}/"),
                    SEARCH_BASE,
                    guest_token.as_deref(),
                )
                .await?;
            detail
                .pointer("/data/subject/subjectId")
                .or_else(|| detail.pointer("/subject/subjectId"))
                .and_then(|value| {
                    value
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| value.as_u64().map(|number| number.to_string()))
                })
                .filter(|id| !id.is_empty())
                .ok_or_else(|| {
                    ProviderError::Parsing(format!(
                        "HdBox detail response did not contain data.subject.subjectId for slug {resolved_slug}"
                    ))
                })?
        };

        let player_base = self
            .get_json(
                &format!("{API_BASE}/media-player/get-domain"),
                &format!("{SEARCH_BASE}/"),
                SEARCH_BASE,
                guest_token.as_deref(),
            )
            .await
            .ok()
            .and_then(|payload| {
                payload
                    .get("data")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .and_then(|value| {
                reqwest::Url::parse(&value)
                    .ok()
                    .filter(|url| url.scheme() == "https" && url.host_str().is_some())
                    .map(|url| url.origin().ascii_serialization())
            })
            .unwrap_or_else(|| PLAYER_BASE.to_string());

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
        let mut play_request = self
            .client
            .post(format!("{API_BASE}/v1/videoplay/info"))
            .json(&payload)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ORIGIN, player_base.as_str())
            .header(
                reqwest::header::REFERER,
                format!(
                    "{player_base}/spa/videoPlayPage/movies/{resolved_slug}?id={subject_id}&type={}&detailSe={season_num}&detailEp={episode_num}&lang=en",
                    if is_tv { "/show/detail" } else { "/movie/detail" }
                ),
            )
            .header("X-Client-Info", r#"{"timezone":"Asia/Dhaka"}"#)
            .header("X-Source", "")
            .header("sec-fetch-site", "same-origin")
            .header("sec-fetch-mode", "cors")
            .header("sec-fetch-dest", "empty");
        if let Some(token) = guest_token.as_deref().filter(|value| !value.is_empty()) {
            play_request = play_request.bearer_auth(token);
        }
        let play_response = play_request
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
            ("Referer".to_string(), format!("{player_base}/")),
            ("Origin".to_string(), player_base.clone()),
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
                    .unwrap_or(if index == 0 { "Auto" } else { "Unknown" });
                let declared_type = stream
                    .get("type")
                    .or_else(|| stream.get("mimeType"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let lower_url = url.to_ascii_lowercase();
                let path = lower_url.split(['?', '#']).next().unwrap_or(&lower_url);
                let mime = if path.ends_with(".m3u8")
                    || declared_type.contains("mpegurl")
                    || declared_type.contains("hls")
                {
                    "application/vnd.apple.mpegurl"
                } else if path.ends_with(".mp4") || declared_type.contains("mp4") {
                    "video/mp4"
                } else if path.ends_with(".mpd") || declared_type.contains("dash") {
                    "application/dash+xml"
                } else {
                    continue;
                };
                let normalized = json!({"url":url,"label":format!("HdBox · {quality}"),"type":mime,"headers":stream.get("headers").cloned().unwrap_or(json!({}))});
                if let Ok(source) = source_from_json(&normalized, "HdBox", &inherited) {
                    sources.push(source);
                }
            }
        } else if let Some(url) = data.get("videoUrl").and_then(Value::as_str) {
            let lower_url = url.to_ascii_lowercase();
            let path = lower_url.split(['?', '#']).next().unwrap_or(&lower_url);
            let mime = if path.ends_with(".m3u8") {
                "application/vnd.apple.mpegurl"
            } else if path.ends_with(".mp4") {
                "video/mp4"
            } else if path.ends_with(".mpd") {
                "application/dash+xml"
            } else {
                ""
            };
            if mime.is_empty() {
                return Err(ProviderError::Parsing(
                    "HdBox returned a non-media videoUrl instead of a direct stream".into(),
                ));
            }
            let normalized = json!({"url":url,"label":"HdBox · Auto","type":mime});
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
                "{player_base}/api/source/{subject_id}?slug={slug}&s={}&e={}&type={source_type}",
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
                .get_json(
                    &fallback_url,
                    &format!("{player_base}/"),
                    player_base.as_str(),
                    guest_token.as_deref(),
                )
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

fn find_matching_subject(
    payload: &Value,
    title: &str,
    media_type: MediaType,
) -> Option<(String, String)> {
    let target = normalize_slug(title);
    if target.is_empty() {
        return None;
    }
    let items = payload
        .pointer("/data/items")
        .or_else(|| payload.pointer("/data/list"))
        .or_else(|| payload.get("items"))
        .or_else(|| payload.get("list"))?
        .as_array()?;
    let expected_subject_type = |subject_type: u64| match media_type {
        MediaType::Series => subject_type == 2,
        // Current API models use 1 for movies; the site's SSR catalogue has
        // also emitted 24 for movie entries on older pages.
        MediaType::Movie => subject_type == 1 || subject_type == 24,
    };
    let mut ranked = Vec::new();
    for item in items {
        let subject = item.get("subject").unwrap_or(item);
        if let Some(subject_type) = subject
            .get("subjectType")
            .or_else(|| item.get("subjectType"))
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|text| text.parse::<u64>().ok()))
            })
        {
            if !expected_subject_type(subject_type) {
                continue;
            }
        }
        let candidate_title = subject
            .get("title")
            .or_else(|| item.get("title"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(slug) = subject
            .get("detailPath")
            .or_else(|| item.get("detailPath"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let subject_id = subject
            .get("subjectId")
            .or_else(|| item.get("subjectId"))
            .and_then(|value| {
                value
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| value.as_u64().map(|number| number.to_string()))
            })
            .unwrap_or_default();
        let normalized_title = normalize_slug(candidate_title);
        let normalized_slug = normalize_slug(slug);
        let score = if normalized_title == target || normalized_slug == target {
            4
        } else if (!normalized_title.is_empty() && normalized_title.contains(&target))
            || normalized_slug.starts_with(&target)
            || normalized_slug.contains(&target)
        {
            3
        } else if target.starts_with(&normalized_title) && normalized_title.len() >= 5 {
            2
        } else {
            continue;
        };
        ranked.push((score, slug.to_string(), subject_id));
    }
    ranked.sort_by(|left, right| right.0.cmp(&left.0));
    ranked
        .into_iter()
        .next()
        .map(|(_, slug, subject_id)| (slug, subject_id))
}

/// Select only a search result that actually matches the requested title.
/// The old implementation assigned unrelated results a fallback score of 1,
/// which meant it could resolve the first unrelated title on an unsuccessful
/// search and later report the misleading "Item not found on provider" error.
fn find_matching_detail_slug(
    search_html: &str,
    title: &str,
    media_type: MediaType,
) -> Option<String> {
    let document = Html::parse_document(search_html);
    let selector = Selector::parse("a[href]").expect("static selector");
    let target_kind = match media_type {
        MediaType::Movie => "moviedetail",
        MediaType::Series => "tvdetail",
    };
    let target = normalize_slug(title);
    if target.is_empty() {
        return None;
    }

    let mut ranked = Vec::new();
    for node in document.select(&selector) {
        let href = node.value().attr("href")?;
        if !href.contains(target_kind) && !href.contains("/detail/") {
            continue;
        }
        let clean_href = href.split(['?', '#']).next().unwrap_or(href);
        let slug = clean_href.rsplit('/').next().unwrap_or_default();
        if slug.is_empty() {
            continue;
        }
        let visible_title = node
            .value()
            .attr("title")
            .map(str::to_string)
            .unwrap_or_else(|| node.text().collect::<String>());
        let normalized_visible = normalize_slug(&visible_title);
        let normalized_slug = normalize_slug(slug);
        let score = if normalized_visible == target || normalized_slug == target {
            4
        } else if (!normalized_visible.is_empty() && normalized_visible.contains(&target))
            || normalized_slug.starts_with(&target)
            || normalized_slug.contains(&target)
        {
            3
        } else if target.starts_with(&normalized_visible) && normalized_visible.len() >= 5 {
            2
        } else {
            continue;
        };
        ranked.push((score, slug.to_string()));
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    ranked.first().map(|(_, slug)| slug.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_guest_token_header_and_cookie() {
        assert_eq!(
            parse_guest_token(r#"{"token":"guest-123"}"#).as_deref(),
            Some("guest-123")
        );
        assert_eq!(
            parse_cookie_token("sid=abc; token=guest-456; Path=/").as_deref(),
            Some("guest-456")
        );
        assert_eq!(parse_cookie_token("sid=abc; Path=/"), None);
    }

    #[test]
    fn api_search_selects_matching_subject_and_id() {
        let payload = serde_json::json!({
            "data": {"items": [
                {"title":"Unrelated Film","detailPath":"unrelated-film-123","subjectId":"1"},
                {"title":"Naruto","detailPath":"naruto-2D7JgAQBGX3","subjectId":"3325889774849773352"}
            ]}
        });
        assert_eq!(
            find_matching_subject(&payload, "Naruto", MediaType::Movie),
            Some(("naruto-2D7JgAQBGX3".into(), "3325889774849773352".into()))
        );
    }

    #[test]
    fn api_search_prefers_the_requested_movie_or_series_type() {
        let payload = serde_json::json!({
            "data": {"items": [
                {"title":"Naruto","detailPath":"naruto-series-123","subjectId":"1","subjectType":2},
                {"title":"Naruto","detailPath":"naruto-movie-456","subjectId":"2","subjectType":1}
            ]}
        });
        assert_eq!(
            find_matching_subject(&payload, "Naruto", MediaType::Movie),
            Some(("naruto-movie-456".into(), "2".into()))
        );
        assert_eq!(
            find_matching_subject(&payload, "Naruto", MediaType::Series),
            Some(("naruto-series-123".into(), "1".into()))
        );
    }

    #[test]
    fn api_search_does_not_choose_an_unrelated_subject() {
        let payload = serde_json::json!({
            "data": {"items": [
                {"title":"Unrelated Film","detailPath":"unrelated-film-123","subjectId":"1"}
            ]}
        });
        assert_eq!(
            find_matching_subject(&payload, "Naruto", MediaType::Movie),
            None
        );
    }

    #[test]
    fn search_never_selects_an_unrelated_fallback_result() {
        let html = r#"
            <a href="/web/detail/unrelated-title-123" title="Unrelated Title">Unrelated</a>
            <a href="/web/moviedetail/spider-man-brand-new-day-456" title="Spider-Man: Brand New Day">Spider-Man</a>
        "#;
        assert_eq!(
            find_matching_detail_slug(html, "Spider-Man: Brand New Day", MediaType::Movie)
                .as_deref(),
            Some("spider-man-brand-new-day-456")
        );
    }

    #[test]
    fn html_search_accepts_current_detail_route_shape() {
        let html = r#"<a href="/detail/naruto-2D7JgAQBGX3" class="card"><h2 title="Naruto">Naruto</h2></a>"#;
        assert_eq!(
            find_matching_detail_slug(html, "Naruto", MediaType::Movie).as_deref(),
            Some("naruto-2D7JgAQBGX3")
        );
    }

    #[test]
    fn search_returns_none_when_only_unrelated_titles_exist() {
        let html = r#"<a href="/web/moviedetail/unrelated-title-123" title="Unrelated Title">Unrelated</a>"#;
        assert_eq!(
            find_matching_detail_slug(html, "Spider-Man: Brand New Day", MediaType::Movie),
            None
        );
    }
}

fn normalize_slug(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
