//! MultiEmbed / 2embed resolver. Follows the XPS player chain to actual
//! playlist JSON and preserves the player-origin headers required by CDNs.
use super::{source_from_json, validate_media_url, ResolvedExternalSource};
use crate::providers::models::{MediaType, ProviderError};
use reqwest::{Client, Url};
use scraper::{Html, Selector};
use serde_json::Value;
use std::{collections::HashMap, sync::Arc, time::Duration};

const API: &str = "https://api.2embed.cc";
const EMBED: &str = "https://www.2embed.cc";
const STREAMSRC: &str = "https://streamsrcs.2embed.cc/";
const PLAYER: &str = "https://play.xpass.top/";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct MultiEmbedClient {
    client: Client,
    cookies: Arc<tokio::sync::Mutex<HashMap<String, HashMap<String, String>>>>,
}
impl Default for MultiEmbedClient { fn default() -> Self { Self::new() } }
impl MultiEmbedClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder().timeout(Duration::from_secs(18)).build().unwrap_or_default();
        Self { client, cookies: Arc::new(tokio::sync::Mutex::new(HashMap::new())) }
    }
    async fn text(&self, url: &str, referer: &str) -> Result<String, ProviderError> {
        let host = Url::parse(url).ok().and_then(|parsed| parsed.host_str().map(str::to_string))
            .unwrap_or_default().to_ascii_lowercase();
        let cookie_header = {
            let jar = self.cookies.lock().await;
            jar.iter()
                .filter(|(domain, _)| host == domain.as_str() || host.ends_with(&format!(".{domain}")))
                .flat_map(|(_, values)| values.iter().map(|(name,value)| format!("{name}={value}")))
                .collect::<Vec<_>>().join("; ")
        };
        let mut request = self.client.get(url)
            .header(reqwest::header::USER_AGENT, UA)
            .header(reqwest::header::REFERER, referer);
        if !cookie_header.is_empty() {
            request = request.header(reqwest::header::COOKIE, cookie_header);
        }
        let response = request.send().await
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .error_for_status().map_err(|e| ProviderError::Unavailable(e.to_string()))?;
        let response_host = response.url().host_str().unwrap_or(&host).to_ascii_lowercase();
        let set_cookies = response.headers().get_all(reqwest::header::SET_COOKIE).iter()
            .filter_map(|value| value.to_str().ok().map(str::to_string))
            .collect::<Vec<_>>();
        if !set_cookies.is_empty() {
            let mut jar = self.cookies.lock().await;
            for cookie in set_cookies {
                let mut parts = cookie.split(';');
                let Some(pair) = parts.next().map(str::trim) else { continue };
                let Some((name,value)) = pair.split_once('=') else { continue };
                let mut domain = response_host.clone();
                for attribute in parts {
                    let attribute = attribute.trim();
                    if let Some(value) = attribute.strip_prefix("Domain=").or_else(|| attribute.strip_prefix("domain=")) {
                        domain = value.trim_start_matches('.').to_ascii_lowercase();
                    }
                }
                jar.entry(domain).or_default().insert(name.trim().to_string(), value.trim().to_string());
            }
        }
        response.text().await.map_err(|e| ProviderError::Network(e.to_string()))
    }
    async fn json(&self, url: &str, referer: &str) -> Result<Value, ProviderError> {
        let body = self.text(url, referer).await?;
        serde_json::from_str(&body).map_err(|e| ProviderError::Parsing(e.to_string()))
    }
    pub async fn resolve(&self, tmdb_id: u64, media_type: MediaType, season: Option<usize>, episode: Option<usize>) -> Result<Vec<ResolvedExternalSource>, ProviderError> {
        if tmdb_id == 0 { return Err(ProviderError::NotFound); }
        let tv = media_type == MediaType::Series;
        let embed_path = if tv {
            format!("/embedtv/{tmdb_id}&s={}&e={}", season.unwrap_or(1), episode.unwrap_or(1))
        } else {
            let imdb_url = format!("{API}/movie?tmdb_id={tmdb_id}");
            let imdb = self.json(&imdb_url, EMBED).await.ok()
                .and_then(|v| v.get("imdb_id").and_then(Value::as_str).map(str::to_string));
            format!("/embed/{}", imdb.unwrap_or_else(|| tmdb_id.to_string()))
        };
        let embed_url = format!("{EMBED}{embed_path}");
        let html = self.text(&embed_url, &format!("{EMBED}/")).await?;
        let doc = Html::parse_document(&html);
        let selector = Selector::parse("[onclick],iframe[data-src]").expect("static selector");
        let mut xps_url = None;
        for node in doc.select(&selector) {
            if let Some(value) = node.value().attr("onclick") {
                if let Some(start) = value.find("https://streamsrcs.2embed.cc/xps") {
                    let tail = &value[start..];
                    let end = tail.find(|ch: char| ch == '\'' || ch == '"' || ch == ')').unwrap_or(tail.len());
                    xps_url = Some(tail[..end].to_string());
                    break;
                }
            }
            if let Some(value) = node.value().attr("data-src") {
                if value.contains("streamsrcs.2embed.cc/xps") { xps_url = Some(value.to_string()); break; }
            }
        }
        let xps_url = xps_url.ok_or(ProviderError::NotFound)?;
        let xps_html = self.text(&xps_url, STREAMSRC).await?;
        let playlist = extract_string_assignment(&xps_html, "var data=", "playlist")
            .or_else(|| extract_quoted_assignment(&xps_html, "var dataUrl="));
        let sub_url = extract_quoted_assignment(&xps_html, "var suburl=");
        let xps_base = Url::parse(&xps_url).map_err(|e| ProviderError::Parsing(e.to_string()))?;
        let mut sources = Vec::new();
        if let Some(playlist) = playlist {
            let playlist_url = xps_base.join(&playlist).map_err(|e| ProviderError::Parsing(e.to_string()))?;
            if let Ok(data) = self.json(playlist_url.as_str(), &xps_url).await {
                if let Some(items) = data.get("playlist").and_then(Value::as_array) {
                    for item in items {
                        if let Some(entries) = item.get("sources").and_then(Value::as_array) {
                            for entry in entries {
                                let Some(file) = entry.get("file").and_then(Value::as_str) else { continue };
                                if file.contains("/error") { continue; }
                                let media_url = playlist_url.join(file).map(|u| u.to_string()).unwrap_or_else(|_| file.to_string());
                                if validate_media_url(&media_url).is_err() { continue; }
                                let quality = entry.get("label").or_else(|| entry.get("id")).and_then(Value::as_str).unwrap_or("Auto");
                                let mime = if entry.get("type").and_then(Value::as_str) == Some("hls") || media_url.contains(".m3u8") {
                                    "application/vnd.apple.mpegurl"
                                } else { "video/mp4" };
                                let normalized = serde_json::json!({"url":media_url,"label":format!("MultiEmbed · {quality}"),"type":mime});
                                let inherited = vec![
                                    ("User-Agent".into(), UA.into()),
                                    ("Referer".into(), format!("{PLAYER}")),
                                    ("Origin".into(), "https://play.xpass.top".into()),
                                ];
                                if let Ok(source) = source_from_json(&normalized, "MultiEmbed", &inherited) {
                                    if !sources.iter().any(|existing: &ResolvedExternalSource| existing.url == source.url) { sources.push(source); }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(sub_url) = sub_url {
            let subtitle_url = xps_base.join(&sub_url).map(|url| url.to_string()).unwrap_or(sub_url);
            if let Ok(subtitle_data) = self.json(&subtitle_url, &xps_url).await {
                let tracks = subtitle_data.as_array().or_else(|| subtitle_data.get("subtitles").and_then(Value::as_array));
                if let Some(tracks) = tracks {
                    let mut subs = Vec::new();
                    for track in tracks {
                        if let Some(url) = track.get("file").or_else(|| track.get("url")).and_then(Value::as_str) {
                            if validate_media_url(url).is_ok() {
                                let label = track.get("label").or_else(|| track.get("language")).and_then(Value::as_str).unwrap_or("Subtitle");
                                subs.push((label.to_string(), url.to_string()));
                            }
                        }
                    }
                    if let Some(first) = sources.first_mut() { first.subtitles = subs; }
                }
            }
        }
        if sources.is_empty() { return Err(ProviderError::NotFound); }
        Ok(sources)
    }
}

fn extract_quoted_assignment(html: &str, key: &str) -> Option<String> {
    let start = html.find(key)? + key.len();
    let rest = html[start..].trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' { return None; }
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
    if quote != '"' && quote != '\'' { return None; }
    let end = after[1..].find(quote)? + 1;
    Some(after[1..end].replace("\\/", "/"))
}
