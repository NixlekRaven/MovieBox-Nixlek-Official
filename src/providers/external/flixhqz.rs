//! FlixHQz catalogue and direct-media resolver.
use super::{ResolvedExternalSource, source_from_json};
use crate::providers::models::{MediaType, ProviderError};
use regex::{Captures, Regex};
use reqwest::{Client, Url};
use scraper::{Html, Selector};
use serde_json::{Value, json};
use std::time::Duration;

const BASE: &str = "https://flixhqz.net";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct FlixHqzClient {
    client: Client,
}

#[derive(Debug, Clone)]
struct FlixServer {
    name: String,
    link: Url,
}

impl Default for FlixHqzClient {
    fn default() -> Self {
        Self::new()
    }
}

impl FlixHqzClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(18))
            .build()
            .unwrap_or_default();
        Self { client }
    }

    pub async fn resolve(
        &self,
        title: &str,
        year: Option<&str>,
        media_type: MediaType,
        season: Option<usize>,
        episode: Option<usize>,
    ) -> Result<Vec<ResolvedExternalSource>, ProviderError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(ProviderError::NotFound);
        }
        let search_url = Url::parse_with_params(
            &format!("{BASE}/search"),
            &[("keyword", title), ("page", "1")],
        )
        .map_err(|error| ProviderError::Parsing(error.to_string()))?;
        let search_html = self
            .get_text(search_url.as_str(), &format!("{BASE}/"))
            .await?;
        let detail_url = find_detail_url(&search_html, title, year, media_type)
            .ok_or_else(|| ProviderError::NotFound)?;

        let (player_page, player_field, is_episode) = if media_type == MediaType::Series {
            let season = season.unwrap_or(1);
            let episode = episode.unwrap_or(1);
            let series_html = self
                .get_text(detail_url.as_str(), &format!("{BASE}/"))
                .await?;
            let episode_url = find_episode_url(&series_html, &detail_url, season, episode)
                .ok_or_else(|| {
                    ProviderError::Unavailable(format!(
                        "FlixHQz does not list season {season}, episode {episode}"
                    ))
                })?;
            (episode_url, "players_show", true)
        } else {
            (detail_url.clone(), "players", false)
        };

        let page_html = self
            .get_text(player_page.as_str(), &detail_url.to_string())
            .await?;
        let token = extract_player_token(&page_html, is_episode).ok_or_else(|| {
            ProviderError::Parsing("FlixHQz player page has no data-token".into())
        })?;
        let servers = self
            .fetch_servers(&player_page, player_field, &token)
            .await?;
        if servers.is_empty() {
            return Err(ProviderError::NotFound);
        }

        let mut sources = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut errors = Vec::new();
        for server in servers {
            match self.resolve_server(&server, &player_page).await {
                Ok(Some(source)) => {
                    if seen.insert(source.url.clone()) {
                        sources.push(source);
                    }
                }
                Ok(None) => errors.push(format!("{} did not expose direct media", server.name)),
                Err(error) => errors.push(format!("{}: {error}", server.name)),
            }
            if sources.len() >= 8 {
                break;
            }
        }
        if sources.is_empty() {
            let detail = errors.into_iter().take(5).collect::<Vec<_>>().join("; ");
            return Err(ProviderError::Unavailable(if detail.is_empty() {
                "FlixHQz returned no VLC-compatible direct media streams".into()
            } else {
                format!("FlixHQz returned no VLC-compatible direct media streams: {detail}")
            }));
        }
        Ok(sources)
    }

    async fn get_text(&self, url: &str, referer: &str) -> Result<String, ProviderError> {
        self.client
            .get(url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, referer)
            .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
            .send()
            .await
            .map_err(|error| {
                ProviderError::Network(format!("FlixHQz request to {url} failed: {error}"))
            })?
            .error_for_status()
            .map_err(|error| {
                ProviderError::Unavailable(format!("FlixHQz endpoint {url} failed: {error}"))
            })?
            .text()
            .await
            .map_err(|error| {
                ProviderError::Network(format!(
                    "FlixHQz response from {url} could not be read: {error}"
                ))
            })
    }

    async fn fetch_servers(
        &self,
        page: &Url,
        field: &str,
        token: &str,
    ) -> Result<Vec<FlixServer>, ProviderError> {
        let ajax_url = page
            .join("/ajax/ajax.php")
            .map_err(|error| ProviderError::Parsing(error.to_string()))?;
        let response = self
            .client
            .post(ajax_url.as_str())
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::REFERER, page.as_str())
            .header(reqwest::header::ORIGIN, BASE)
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/javascript, */*; q=0.01",
            )
            .header("X-Requested-With", "XMLHttpRequest")
            .header(
                "Content-Type",
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .form(&[(field, token)])
            .send()
            .await
            .map_err(|error| {
                ProviderError::Network(format!(
                    "FlixHQz player-list request to {ajax_url} failed: {error}"
                ))
            })?
            .error_for_status()
            .map_err(|error| {
                ProviderError::Unavailable(format!(
                    "FlixHQz player-list endpoint {ajax_url} failed: {error}"
                ))
            })?
            .text()
            .await
            .map_err(|error| ProviderError::Network(error.to_string()))?;
        parse_server_list(&response)
    }

    async fn resolve_server(
        &self,
        server: &FlixServer,
        referer: &Url,
    ) -> Result<Option<ResolvedExternalSource>, ProviderError> {
        let mut current = server.link.clone();
        let mut parent = referer.clone();
        for _ in 0..3 {
            let response = self
                .client
                .get(current.as_str())
                .header(reqwest::header::USER_AGENT, USER_AGENT)
                .header(reqwest::header::REFERER, parent.as_str())
                .send()
                .await
                .map_err(|error| ProviderError::Network(error.to_string()))?
                .error_for_status()
                .map_err(|error| ProviderError::Unavailable(error.to_string()))?;
            let final_url = response.url().clone();
            let html = response
                .text()
                .await
                .map_err(|error| ProviderError::Network(error.to_string()))?;

            if let Some((media_url, mime)) = extract_media_url(&html) {
                let origin = format!(
                    "{}://{}",
                    final_url.scheme(),
                    final_url.host_str().unwrap_or_default()
                );
                let headers = vec![
                    ("User-Agent".to_string(), USER_AGENT.to_string()),
                    ("Referer".to_string(), format!("{origin}/")),
                    ("Origin".to_string(), origin),
                ];
                if !self.probe_media(&media_url, mime, &headers).await {
                    return Ok(None);
                }
                let normalized = json!({
                    "url": media_url.as_str(),
                    "label": format!("FlixHQz · {} · {}", server.name, if mime == "application/vnd.apple.mpegurl" { "HLS" } else { "MP4" }),
                    "type": mime,
                    "headers": headers.iter().cloned().collect::<std::collections::HashMap<_, _>>()
                });
                return source_from_json(&normalized, "FlixHQz", &headers).map(Some);
            }

            let document = Html::parse_document(&html);
            let selector = Selector::parse("iframe[src]").expect("static selector");
            let Some(frame) = document.select(&selector).find_map(|node| {
                node.value()
                    .attr("src")
                    .and_then(|src| final_url.join(src).ok())
            }) else {
                return Ok(None);
            };
            parent = final_url;
            current = frame;
        }
        Ok(None)
    }

    async fn probe_media(&self, url: &Url, mime: &str, headers: &[(String, String)]) -> bool {
        let mut request = self.client.get(url.as_str());
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if mime == "video/mp4" {
            request = request.header(reqwest::header::RANGE, "bytes=0-31");
        }
        let response = match request.send().await {
            Ok(response) if response.status().is_success() || response.status().as_u16() == 206 => {
                response
            }
            _ => return false,
        };
        if mime == "application/vnd.apple.mpegurl" {
            return response
                .text()
                .await
                .map(|body| {
                    body.trim_start_matches('\u{feff}')
                        .trim_start()
                        .starts_with("#EXTM3U")
                })
                .unwrap_or(false);
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if content_type.starts_with("video/") || content_type.contains("octet-stream") {
            return true;
        }
        response
            .bytes()
            .await
            .map(|bytes| bytes.windows(4).any(|window| window == b"ftyp"))
            .unwrap_or(false)
    }
}

fn normalize_title(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn find_detail_url(
    html: &str,
    title: &str,
    year: Option<&str>,
    media_type: MediaType,
) -> Option<Url> {
    let document = Html::parse_document(html);
    let selector = Selector::parse("a[href]").expect("static selector");
    let target = normalize_title(title);
    let kind = if media_type == MediaType::Movie {
        "watch-movie"
    } else {
        "watch-series"
    };
    let wanted_year = year.and_then(|value| value.parse::<i32>().ok());
    let mut ranked = Vec::new();
    for node in document.select(&selector) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let Ok(url) =
            Url::parse(href).or_else(|_| Url::parse(BASE).and_then(|base| base.join(href)))
        else {
            continue;
        };
        let path = url.path().trim_matches('/');
        let Some((prefix, slug)) = path.split_once('/') else {
            continue;
        };
        if prefix != kind || slug.is_empty() {
            continue;
        }
        let slug = slug.trim_end_matches(".html");
        let slug_core = slug.strip_suffix("-watch-online").unwrap_or(slug);
        let (title_part, slug_year) = slug_core
            .rsplit_once('-')
            .and_then(|(part, suffix)| {
                (suffix.len() == 4 && suffix.chars().all(|character| character.is_ascii_digit()))
                    .then_some((part, suffix.parse::<i32>().ok()))
            })
            .unwrap_or((slug_core, None));
        let visible = node
            .value()
            .attr("title")
            .map(str::to_string)
            .unwrap_or_else(|| node.text().collect::<String>());
        let normalized_visible = normalize_title(&visible);
        let normalized_slug = normalize_title(title_part);
        let score = if normalized_visible == target || normalized_slug == target {
            4
        } else if normalized_visible.contains(&target) || normalized_slug.contains(&target) {
            3
        } else {
            continue;
        };
        if let (Some(wanted), Some(found)) = (wanted_year, slug_year) {
            if (wanted - found).abs() > 1 {
                continue;
            }
        }
        ranked.push((
            score,
            slug_year
                .map(|found| {
                    wanted_year
                        .map(|wanted| (wanted - found).abs())
                        .unwrap_or(0)
                })
                .unwrap_or(2),
            url,
        ));
    }
    ranked.sort_by_key(|(score, year_delta, _)| (std::cmp::Reverse(*score), *year_delta));
    ranked.into_iter().next().map(|(_, _, url)| url)
}

fn find_episode_url(html: &str, series_url: &Url, season: usize, episode: usize) -> Option<Url> {
    let document = Html::parse_document(html);
    let selector = Selector::parse("a[href]").expect("static selector");
    document.select(&selector).find_map(|node| {
        let href = node.value().attr("href")?;
        let url = series_url.join(href).ok()?;
        (url.path().contains("/episode/") && episode_path_matches(url.path(), season, episode))
            .then_some(url)
    })
}

fn episode_path_matches(path: &str, season: usize, episode: usize) -> bool {
    let Some(last) = path.trim_end_matches('/').rsplit('/').next() else {
        return false;
    };
    let Some((season_part, episode_part)) = last.split_once("-e") else {
        return false;
    };
    let Some(season_digits) = season_part.strip_prefix('s') else {
        return false;
    };
    season_digits.parse::<usize>().ok() == Some(season)
        && episode_part.parse::<usize>().ok() == Some(episode)
}

fn extract_player_token(html: &str, _is_episode: bool) -> Option<String> {
    let document = Html::parse_document(html);
    // The current flixhqz.net player shell uses #series-player for both movie
    // and episode pages. The older #main-wrapper selector belongs to a
    // different template and produces a false "missing data-token" result.
    let selector = Selector::parse("#series-player[data-token]").ok()?;
    document
        .select(&selector)
        .next()
        .and_then(|node| node.value().attr("data-token"))
        .map(str::to_string)
        .or_else(|| {
            let selector = Selector::parse("[data-token]").ok()?;
            document
                .select(&selector)
                .find_map(|node| node.value().attr("data-token").map(str::to_string))
        })
}

fn parse_server_list(body: &str) -> Result<Vec<FlixServer>, ProviderError> {
    let payload: Value =
        serde_json::from_str(body.trim_start_matches('\u{feff}')).map_err(|error| {
            ProviderError::Parsing(format!("FlixHQz player list is invalid JSON: {error}"))
        })?;
    let entries = payload
        .as_array()
        .map(Vec::as_slice)
        .or_else(|| {
            payload
                .get("servers")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
        })
        .unwrap_or(&[]);
    let mut servers = Vec::new();
    for entry in entries {
        let Some(link) = entry.get("link").and_then(Value::as_str) else {
            continue;
        };
        let Ok(link) = Url::parse(link) else {
            continue;
        };
        if !matches!(link.scheme(), "http" | "https") {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Server")
            .to_string();
        servers.push(FlixServer { name, link });
    }
    Ok(servers)
}

fn find_media_url_by_extension(text: &str, extension: &str) -> Option<Url> {
    let mut offset = 0;
    while offset < text.len() {
        let Some(relative_start) = text[offset..].find("http") else {
            break;
        };
        let start = offset + relative_start;
        let remaining = &text[start..];
        if !remaining.starts_with("https://") && !remaining.starts_with("http://") {
            offset = start + 4;
            continue;
        }
        let end = remaining
            .find(|character: char| {
                character.is_whitespace()
                    || matches!(character, '"' | '<' | '>')
                    || character == char::from(39)
                    || character == char::from(92)
            })
            .unwrap_or(remaining.len());
        let candidate = remaining[..end].trim_end_matches([')', ']', '}', ',', ';']);
        if let Ok(url) = Url::parse(candidate) {
            if url.path().to_ascii_lowercase().ends_with(extension) {
                return Some(url);
            }
        }
        offset = start + end.max(4);
    }
    None
}

fn extract_media_url(html: &str) -> Option<(Url, &'static str)> {
    let decoded = html.replace("\\/", "/").replace("&amp;", "&");
    let unpacked = unpack_packed_scripts(&decoded);
    std::iter::once(decoded.as_str())
        .chain(unpacked.iter().map(String::as_str))
        .find_map(|content| {
            find_media_url_by_extension(content, ".m3u8")
                .map(|url| (url, "application/vnd.apple.mpegurl"))
                .or_else(|| {
                    find_media_url_by_extension(content, ".mp4").map(|url| (url, "video/mp4"))
                })
        })
}

fn unpack_packed_scripts(html: &str) -> Vec<String> {
    // Decode Dean Edwards packed player scripts as text only; never execute page JavaScript.
    // Bound both script count and expanded size because provider HTML is untrusted.
    let Ok(packed) =
        Regex::new(r#"}\s*\(\s*'(.*?)'\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*'(.*?)'\.split\('\|'\)"#)
    else {
        return Vec::new();
    };
    let Ok(words_re) = Regex::new(r"\b\w+\b") else {
        return Vec::new();
    };
    let mut expanded = Vec::new();
    let mut total_size = 0usize;
    for captures in packed.captures_iter(html).take(8) {
        let (Some(payload), Some(radix), Some(count), Some(dictionary)) = (
            captures.get(1),
            captures.get(2),
            captures.get(3),
            captures.get(4),
        ) else {
            continue;
        };
        let Ok(radix) = radix.as_str().parse::<u32>() else {
            continue;
        };
        let Ok(count) = count.as_str().parse::<usize>() else {
            continue;
        };
        if !(2..=62).contains(&radix) {
            continue;
        }
        let words = dictionary.as_str().split('|').collect::<Vec<_>>();
        let source = payload.as_str().replace("\\'", "'").replace("\\\\", "\\");
        let decoded = words_re.replace_all(&source, |word: &Captures<'_>| {
            let token = word.get(0).map(|m| m.as_str()).unwrap_or_default();
            decode_packed_word(token, radix)
                .filter(|index| *index < words.len() && *index < count && !words[*index].is_empty())
                .map(|index| words[index].to_string())
                .unwrap_or_else(|| token.to_string())
        });
        total_size = total_size.saturating_add(decoded.len());
        if total_size > 8_000_000 {
            break;
        }
        expanded.push(decoded.into_owned());
    }
    expanded
}

fn decode_packed_word(word: &str, radix: u32) -> Option<usize> {
    const ALPHABET: &str = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut value = 0usize;
    for character in word.chars() {
        let digit = if radix <= 36 {
            ALPHABET.find(character.to_ascii_lowercase())?
        } else {
            ALPHABET.find(character)?
        };
        if digit >= radix as usize {
            return None;
        }
        value = value.checked_mul(radix as usize)?.checked_add(digit)?;
        if value > i32::MAX as usize {
            return None;
        }
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_movie_and_series_detail_pages_by_title_and_year() {
        let html = r#"
            <a href="https://flixhqz.net/watch-movie/example-film-2024-watch-online/" title="Example Film">Movie</a>
            <a href="https://flixhqz.net/watch-series/example-series-watch-online/" title="Example Series">Series</a>
            <a href="https://flixhqz.net/watch-movie/example-film-2018-watch-online/" title="Example Film">Old</a>
        "#;
        assert!(
            find_detail_url(html, "Example Film", Some("2024"), MediaType::Movie)
                .unwrap()
                .path()
                .contains("2024")
        );
        assert!(
            find_detail_url(html, "Example Series", None, MediaType::Series)
                .unwrap()
                .path()
                .contains("example-series")
        );
    }

    #[test]
    fn finds_episode_page_and_extracts_token() {
        let base = Url::parse("https://flixhqz.net/watch-series/example-watch-online/").unwrap();
        let html =
            r#"<a class="eps-item" href="/episode/example-watch-online/s01-e02/">Episode 2</a>"#;
        let episode = find_episode_url(html, &base, 1, 2).unwrap();
        assert!(episode.path().contains("s01-e02"));
        assert_eq!(
            extract_player_token(
                r#"<div id="series-player" data-token="token123"></div>"#,
                true
            )
            .as_deref(),
            Some("token123")
        );
        assert_eq!(
            extract_player_token(
                r#"<div id="series-player" data-token="token456"></div>"#,
                false
            )
            .as_deref(),
            Some("token456")
        );
    }

    #[test]
    fn parses_ajax_server_list_without_exposing_embeds_as_streams() {
        let servers = parse_server_list(r#"[{"name":"Vidmoly","link":"https://vidmoly.to/embed-abc"},{"name":"Byse","link":"https://byse.example/e/123"}]"#).unwrap();
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[0].name, "Vidmoly");
        assert_eq!(servers[0].link.host_str(), Some("vidmoly.to"));
    }

    #[test]
    fn decodes_packed_player_scripts_without_executing_them() {
        assert_eq!(decode_packed_word("10", 36), Some(36));
        assert_eq!(decode_packed_word("z", 36), Some(35));
        assert_eq!(decode_packed_word("Z", 62), Some(61));
        assert_eq!(decode_packed_word("z", 2), None);
    }

    #[test]
    fn extracts_direct_media_from_packed_player_scripts() {
        let html = r#"<script>function(p,a,c,k,e,d){} }('0', 62, 1, 'https://cdn.example/master.m3u8'.split('|'))</script>"#;
        let expanded = unpack_packed_scripts(html);
        assert_eq!(expanded, vec!["https://cdn.example/master.m3u8"]);
        assert_eq!(
            extract_media_url(html).unwrap().1,
            "application/vnd.apple.mpegurl"
        );
    }

    #[test]
    fn extracts_only_direct_media_urls_from_player_markup() {
        assert_eq!(
            extract_media_url(r#"sources: [{file: "https://cdn.example/master.m3u8?token=x"}]"#)
                .unwrap()
                .1,
            "application/vnd.apple.mpegurl"
        );
        assert!(
            extract_media_url(r#"<iframe src="https://player.example/embed/123"></iframe>"#)
                .is_none()
        );
    }
}
