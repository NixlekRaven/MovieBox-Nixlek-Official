//! MultiEmbed / 2embed resolver. Follows the XPS player chain to actual
//! playlist JSON and preserves the player-origin headers required by CDNs.
use super::{ResolvedExternalSource, source_from_json, validate_media_url};
use crate::providers::models::{MediaType, ProviderError};
use reqwest::{Client, Url};
use scraper::{Html, Selector};
use serde_json::Value;
use std::{collections::HashMap, sync::Arc, time::Duration};

const API: &str = "https://api.2embed.cc";
const EMBED: &str = "https://2embed.skin";
const STREAMSRC: &str = "https://streamsrcs.2embed.cc/";
const PLAYER: &str = "https://play.xpass.top/";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct MultiEmbedClient {
    client: Client,
    cookies: Arc<tokio::sync::Mutex<HashMap<String, HashMap<String, String>>>>,
}
impl Default for MultiEmbedClient {
    fn default() -> Self {
        Self::new()
    }
}
impl MultiEmbedClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(18))
            .build()
            .unwrap_or_default();
        Self {
            client,
            cookies: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        }
    }
    async fn text(&self, url: &str, referer: &str) -> Result<String, ProviderError> {
        let host = Url::parse(url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_string))
            .unwrap_or_default()
            .to_ascii_lowercase();
        let cookie_header = {
            let jar = self.cookies.lock().await;
            jar.iter()
                .filter(|(domain, _)| {
                    host == domain.as_str() || host.ends_with(&format!(".{domain}"))
                })
                .flat_map(|(_, values)| {
                    values.iter().map(|(name, value)| format!("{name}={value}"))
                })
                .collect::<Vec<_>>()
                .join("; ")
        };
        let mut request = self
            .client
            .get(url)
            .header(reqwest::header::USER_AGENT, UA)
            .header(reqwest::header::REFERER, referer);
        if let Ok(parsed) = Url::parse(url) {
            request = request.header(
                reqwest::header::ORIGIN,
                parsed.origin().ascii_serialization(),
            );
        }
        if !cookie_header.is_empty() {
            request = request.header(reqwest::header::COOKIE, cookie_header);
        }
        let response = request.send().await.map_err(|error| {
            ProviderError::Network(format!(
                "MultiEmbed request to {url} failed: {error}"
            ))
        })?;
        let status = response.status();
        if !status.is_success() {
            return Err(ProviderError::Unavailable(format!(
                "MultiEmbed endpoint {url} returned HTTP {}",
                status.as_u16()
            )));
        }
        let response_host = response
            .url()
            .host_str()
            .unwrap_or(&host)
            .to_ascii_lowercase();
        let set_cookies = response
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok().map(str::to_string))
            .collect::<Vec<_>>();
        if !set_cookies.is_empty() {
            let mut jar = self.cookies.lock().await;
            for cookie in set_cookies {
                let mut parts = cookie.split(';');
                let Some(pair) = parts.next().map(str::trim) else {
                    continue;
                };
                let Some((name, value)) = pair.split_once('=') else {
                    continue;
                };
                let mut domain = response_host.clone();
                for attribute in parts {
                    let attribute = attribute.trim();
                    if let Some(value) = attribute
                        .strip_prefix("Domain=")
                        .or_else(|| attribute.strip_prefix("domain="))
                    {
                        domain = value.trim_start_matches('.').to_ascii_lowercase();
                    }
                }
                jar.entry(domain)
                    .or_default()
                    .insert(name.trim().to_string(), value.trim().to_string());
            }
        }
        response
            .text()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))
    }
    async fn json(&self, url: &str, referer: &str) -> Result<Value, ProviderError> {
        let body = self.text(url, referer).await?;
        serde_json::from_str(&body).map_err(|e| ProviderError::Parsing(e.to_string()))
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
        let tv = media_type == MediaType::Series;
        let embed_path = if tv {
            format!(
                "/embedtv/{tmdb_id}&s={}&e={}",
                season.unwrap_or(1),
                episode.unwrap_or(1)
            )
        } else {
            let imdb_url = format!("{API}/movie?tmdb_id={tmdb_id}");
            let imdb = self
                .json(&imdb_url, EMBED)
                .await
                .ok()
                .and_then(|v| v.get("imdb_id").and_then(Value::as_str).map(str::to_string));
            format!("/embed/{}", imdb.unwrap_or_else(|| tmdb_id.to_string()))
        };
        let embed_url = format!("{EMBED}{embed_path}");
        let html = self.text(&embed_url, &format!("{EMBED}/")).await?;
        let xps_url = {
            let doc = Html::parse_document(&html);
            let selector = Selector::parse("[onclick],iframe[data-src]").expect("static selector");
            let mut found = None;
            for node in doc.select(&selector) {
                if let Some(value) = node.value().attr("onclick") {
                    if let Some(start) = value.find("https://streamsrcs.2embed.cc/xps") {
                        let tail = &value[start..];
                        let end = tail
                            .find(|ch: char| ch == '\'' || ch == '"' || ch == ')')
                            .unwrap_or(tail.len());
                        found = Some(tail[..end].to_string());
                        break;
                    }
                }
                if let Some(value) = node.value().attr("data-src") {
                    if value.contains("streamsrcs.2embed.cc/xps") {
                        found = Some(value.to_string());
                        break;
                    }
                }
            }
            found
        }
        .ok_or(ProviderError::NotFound)?;
        let player_url = resolve_player_url(&xps_url, media_type, season, episode, tmdb_id)?;
        let player_html = self.text(&player_url, &xps_url).await?;
        let player_base =
            Url::parse(&player_url).map_err(|e| ProviderError::Parsing(e.to_string()))?;
        let player_origin = player_base.origin().ascii_serialization();
        let primary = extract_json_assignment(&player_html, "var data=", '{').and_then(|data| {
            data.get("playlist")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        let backups = extract_json_assignment(&player_html, "var backups=", '[')
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default();
        let sub_url = extract_quoted_assignment(&player_html, "var suburl=");
        let mut playlist_paths = Vec::new();
        if let Some(primary) = primary {
            playlist_paths.push(primary);
        }
        for backup in backups.iter().take(8) {
            if let Some(url) = backup.get("url").and_then(Value::as_str) {
                if !url.is_empty() && !playlist_paths.iter().any(|existing| existing == url) {
                    playlist_paths.push(url.to_string());
                }
            }
        }

        let mut sources = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for playlist_path in playlist_paths {
            let playlist_url = if let Ok(absolute) = Url::parse(&playlist_path) {
                absolute
            } else {
                player_base
                    .join(&playlist_path)
                    .map_err(|e| ProviderError::Parsing(e.to_string()))?
            };
            let Ok(data) = self.json(playlist_url.as_str(), &player_url).await else {
                continue;
            };
            let Some(items) = data.get("playlist").and_then(Value::as_array) else {
                continue;
            };
            for item in items {
                let Some(entries) = item.get("sources").and_then(Value::as_array) else {
                    continue;
                };
                for entry in entries {
                    let Some(file) = entry.get("file").and_then(Value::as_str) else {
                        continue;
                    };
                    if file.contains("/error") {
                        continue;
                    }
                    let media_url = if let Ok(absolute) = Url::parse(file) {
                        absolute.to_string()
                    } else {
                        match playlist_url.join(file) {
                            Ok(url) => url.to_string(),
                            Err(_) => continue,
                        }
                    };
                    if validate_media_url(&media_url).is_err() || !seen.insert(media_url.clone()) {
                        continue;
                    }
                    let quality = entry
                        .get("label")
                        .or_else(|| entry.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("Auto");
                    let declared_type = entry
                        .get("type")
                        .or_else(|| entry.get("mimeType"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let lower_url = media_url.to_ascii_lowercase();
                    let path = lower_url.split(['?', '#']).next().unwrap_or(&lower_url);
                    let mime = if path.ends_with(".m3u8")
                        || declared_type.contains("hls")
                        || declared_type.contains("mpegurl")
                    {
                        "application/vnd.apple.mpegurl"
                    } else if path.ends_with(".mp4") || declared_type.contains("mp4") {
                        "video/mp4"
                    } else if path.ends_with(".mpd") || declared_type.contains("dash") {
                        "application/dash+xml"
                    } else {
                        // Unknown extensionless links may be embed HTML. Let
                        // the shared mapper reject them instead of assuming MP4.
                        continue;
                    };
                    let normalized = serde_json::json!({
                        "url": media_url,
                        "label": format!("MultiEmbed · {quality}"),
                        "type": mime
                    });
                    let inherited = vec![
                        ("User-Agent".into(), UA.into()),
                        ("Referer".into(), format!("{player_origin}/")),
                        ("Origin".into(), player_origin.clone()),
                    ];
                    if let Ok(source) = source_from_json(&normalized, "MultiEmbed", &inherited) {
                        sources.push(source);
                    }
                }
            }
            if sources.len() >= 6 {
                break;
            }
        }

        if sources.is_empty() {
            for media_url in extract_direct_m3u8s(&player_html) {
                if !seen.insert(media_url.clone()) {
                    continue;
                }
                let normalized = serde_json::json!({
                    "url": media_url,
                    "label": "MultiEmbed · Auto",
                    "type": "application/vnd.apple.mpegurl"
                });
                let inherited = vec![
                    ("User-Agent".into(), UA.into()),
                    ("Referer".into(), format!("{player_origin}/")),
                    ("Origin".into(), player_origin.clone()),
                ];
                if let Ok(source) = source_from_json(&normalized, "MultiEmbed", &inherited) {
                    sources.push(source);
                }
            }
        }

        if let Some(sub_url) = sub_url {
            let subtitle_url = if let Ok(absolute) = Url::parse(&sub_url) {
                absolute.to_string()
            } else {
                player_base
                    .join(&sub_url)
                    .map(|url| url.to_string())
                    .unwrap_or(sub_url)
            };
            if let Ok(subtitle_data) = self.json(&subtitle_url, &player_url).await {
                let tracks = subtitle_data
                    .as_array()
                    .or_else(|| subtitle_data.get("subtitles").and_then(Value::as_array));
                if let Some(tracks) = tracks {
                    let mut subs = Vec::new();
                    for track in tracks {
                        if let Some(url) = track
                            .get("file")
                            .or_else(|| track.get("url"))
                            .and_then(Value::as_str)
                        {
                            let resolved = player_base
                                .join(url)
                                .map(|value| value.to_string())
                                .unwrap_or_else(|_| url.to_string());
                            if validate_media_url(&resolved).is_ok() {
                                let label = track
                                    .get("label")
                                    .or_else(|| track.get("language"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("Subtitle");
                                subs.push((label.to_string(), resolved));
                            }
                        }
                    }
                    for source in &mut sources {
                        source.subtitles = subs.clone();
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

fn resolve_player_url(
    raw_xps_url: &str,
    media_type: MediaType,
    season: Option<usize>,
    episode: Option<usize>,
    tmdb_id: u64,
) -> Result<String, ProviderError> {
    let xps = Url::parse(raw_xps_url).map_err(|e| ProviderError::Parsing(e.to_string()))?;
    if xps.host_str() == Some("play.xpass.top") {
        return Ok(raw_xps_url.to_string());
    }
    let params = xps
        .query_pairs()
        .into_owned()
        .collect::<HashMap<String, String>>();
    if media_type == MediaType::Series {
        let tmdb = params
            .get("tmdb")
            .or_else(|| params.get("id"))
            .map(String::as_str)
            .unwrap_or("");
        let tmdb = if tmdb.is_empty() {
            tmdb_id.to_string()
        } else {
            tmdb.to_string()
        };
        let season = params
            .get("s")
            .cloned()
            .unwrap_or_else(|| season.unwrap_or(1).to_string());
        let episode = params
            .get("e")
            .cloned()
            .unwrap_or_else(|| episode.unwrap_or(1).to_string());
        Ok(format!(
            "{PLAYER}e/tv/{tmdb}/{season}/{episode}?autostart=true"
        ))
    } else {
        let imdb = params
            .get("imdb")
            .or_else(|| params.get("id"))
            .or_else(|| params.get("tmdb"))
            .map(String::as_str)
            .unwrap_or("");
        if imdb.is_empty() {
            return Err(ProviderError::NotFound);
        }
        Ok(format!("{PLAYER}e/movie/{imdb}?autostart=true"))
    }
}

fn extract_json_assignment(html: &str, marker: &str, open: char) -> Option<Value> {
    let marker_pos = html.find(marker)?;
    let rest = &html[marker_pos + marker.len()..];
    let open_pos = rest.find(open)? + marker_pos + marker.len();
    let json = extract_balanced_json(html, open_pos)?;
    serde_json::from_str(&json).ok()
}

fn extract_balanced_json(html: &str, open_index: usize) -> Option<String> {
    let open = *html.as_bytes().get(open_index)? as char;
    let close = match open {
        '{' => '}',
        '[' => ']',
        _ => return None,
    };
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, character) in html[open_index..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        if character == '"' {
            in_string = true;
            continue;
        }
        if character == open {
            depth += 1;
        } else if character == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(
                    html[open_index..open_index + offset + character.len_utf8()].to_string(),
                );
            }
        }
    }
    None
}

fn extract_direct_m3u8s(html: &str) -> Vec<String> {
    let normalized = html.replace("\\/", "/").replace("&amp;", "&");
    let mut urls = Vec::new();
    let mut rest = normalized.as_str();
    while let Some(index) = rest.find("https://") {
        rest = &rest[index..];
        let end = rest
            .find(|character: char| {
                character == '"' || character == '\'' || character.is_whitespace()
            })
            .unwrap_or(rest.len());
        let candidate = rest[..end].replace("&amp;", "&").replace("\\/", "/");
        if candidate.to_ascii_lowercase().contains(".m3u8") && !urls.contains(&candidate) {
            urls.push(candidate);
        }
        if end == 0 || end >= rest.len() {
            break;
        }
        rest = &rest[end + 1..];
    }
    urls
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_xps_server_to_the_xpass_player() {
        let movie = resolve_player_url(
            "https://streamsrcs.2embed.cc/xps?imdb=tt123&tmdb=123",
            MediaType::Movie,
            None,
            None,
            123,
        )
        .unwrap();
        assert_eq!(movie, "https://play.xpass.top/e/movie/tt123?autostart=true");
        let tv = resolve_player_url(
            "https://streamsrcs.2embed.cc/xps?tmdb=456&s=2&e=7",
            MediaType::Series,
            Some(1),
            Some(1),
            456,
        )
        .unwrap();
        assert_eq!(tv, "https://play.xpass.top/e/tv/456/2/7?autostart=true");
    }

    #[test]
    fn extracts_balanced_playlist_json() {
        let html = r#"var data={"playlist":"/mdata/123/playlist.json","other":{"ok":true}};"#;
        let value = extract_json_assignment(html, "var data=", '{').unwrap();
        assert_eq!(value["playlist"], "/mdata/123/playlist.json");
    }
}

fn extract_quoted_assignment(html: &str, key: &str) -> Option<String> {
    let start = html.find(key)? + key.len();
    let rest = html[start..].trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let end = rest[1..].find(quote)? + 1;
    Some(rest[1..end].replace("\\/", "/"))
}
fn extract_string_assignment(html: &str, key: &str, field: &str) -> Option<String> {
    let start = html.find(key)?;
    let rest = &html[start..];
    let field_pos = rest.find(&format!("\"{field}\""))?;
    let after = rest[field_pos + field.len() + 2..].trim_start();
    let after = after.strip_prefix(':')?.trim_start();
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let end = after[1..].find(quote)? + 1;
    Some(after[1..end].replace("\\/", "/"))
}
