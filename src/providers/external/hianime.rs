//! HiAnime catalog and ZokoAnime HLS resolver.
use super::normalize_headers;
use crate::providers::{
    Provider, ProviderCapabilities, ReleaseProvider,
    models::{
        CatalogItem, Episode, MediaDetails, MediaType, ProviderError, ProviderKind,
        ProviderMediaId, Release, Season, SourceMirror,
    },
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::Client;
use scraper::{Html, Selector};
use serde::Deserialize;
use std::time::Duration;

const BASE: &str = "https://hianime.fm";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const EMBED_KEY: &[u8] = b"otaku-embed-v1";

#[derive(Debug, Clone)]
pub struct HiAnimeClient {
    client: Client,
}
impl Default for HiAnimeClient {
    fn default() -> Self {
        Self::new()
    }
}
impl HiAnimeClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(18))
            .build()
            .unwrap_or_default();
        Self { client }
    }
    fn request(&self, url: &str, referer: &str) -> reqwest::RequestBuilder {
        self.client
            .get(url)
            .header(reqwest::header::USER_AGENT, UA)
            .header(reqwest::header::REFERER, referer)
            .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
    }
    async fn text(&self, url: &str, referer: &str) -> Result<String, ProviderError> {
        self.request(url, referer)
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .error_for_status()
            .map_err(|e| ProviderError::Unavailable(e.to_string()))?
            .text()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))
    }
    async fn fragment(&self, url: &str, referer: &str) -> Result<String, ProviderError> {
        self.request(url, referer)
            .header("X-Requested-With", "XMLHttpRequest")
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/javascript, */*; q=0.01",
            )
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .error_for_status()
            .map_err(|e| ProviderError::Unavailable(e.to_string()))?
            .json::<Fragment>()
            .await
            .map(|v| v.html)
            .map_err(|e| ProviderError::Parsing(e.to_string()))
    }
    fn parse_identity(id: &str) -> Result<(String, String), ProviderError> {
        let clean = id.trim().trim_end_matches('/');
        let tail = clean.rsplit('/').next().unwrap_or(clean);
        let (slug, numeric) = tail.rsplit_once('-').ok_or(ProviderError::NotFound)?;
        if slug.is_empty() || numeric.parse::<u64>().is_err() {
            return Err(ProviderError::NotFound);
        }
        Ok((slug.to_string(), numeric.to_string()))
    }
    async fn episode_list(&self, id: &str) -> Result<Vec<EpisodeRow>, ProviderError> {
        let (_slug, anime_id) = Self::parse_identity(id)?;
        let html = self
            .fragment(
                &format!("{BASE}/api/theme/episode/list/{anime_id}"),
                &format!("{BASE}/"),
            )
            .await?;
        let episodes = {
            let doc = Html::parse_fragment(&html);
            let selector = Selector::parse(".ep-item").expect("static selector");
            doc.select(&selector)
                .filter_map(|node| {
                    let id = node
                        .value()
                        .attr("data-id")
                        .or_else(|| node.value().attr("data-episode-id"))?
                        .to_string();
                    let number = node
                        .value()
                        .attr("data-number")
                        .or_else(|| node.value().attr("data-episode-number"))
                        .and_then(|value| value.parse::<usize>().ok())
                        .or_else(|| {
                            node.value()
                                .attr("title")
                                .and_then(|title| title.trim().parse::<usize>().ok())
                        })?;
                    let title = node
                        .value()
                        .attr("title")
                        .map(str::to_string)
                        .filter(|title| !title.trim().is_empty());
                    Some(EpisodeRow { id, number, title })
                })
                .collect::<Vec<_>>()
        };
        if episodes.is_empty() {
            return Err(ProviderError::NotFound);
        }
        Ok(episodes)
    }

    async fn resolve_episode(
        &self,
        id: &str,
        episode: usize,
    ) -> Result<Vec<SourceMirror>, ProviderError> {
        let episodes = self.episode_list(id).await?;
        let row = episodes
            .iter()
            .find(|row| row.number == episode)
            .ok_or(ProviderError::NotFound)?;
        let html = self
            .fragment(
                &format!("{BASE}/api/theme/episode/servers?episodeId={}", row.id),
                &format!("{BASE}/"),
            )
            .await?;
        let servers = {
            let doc = Html::parse_fragment(&html);
            let selector = Selector::parse(".server-item").expect("static selector");
            let mut servers = doc
                .select(&selector)
                .filter_map(|server| {
                    let server_name = server
                        .value()
                        .attr("data-server-name")
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    // HiAnime now advertises ZokoStream as an alternative to
                    // ZokoAnime. Both are attempted through the same embed
                    // payload parser; an unknown payload is skipped safely.
                    if server_name != "zokoanime" && server_name != "zokostream" {
                        return None;
                    }
                    let hash = server.value().attr("data-hash")?.to_string();
                    let kind = server.value().attr("data-type").unwrap_or("").to_string();
                    Some((kind, hash))
                })
                .collect::<Vec<_>>();
            servers.sort_by_key(|(kind, _)| !kind.eq_ignore_ascii_case("sub"));
            servers
        };
        let mut mirrors = Vec::new();
        for (kind, hash) in servers {
            let Ok(embed_bytes) = STANDARD.decode(&hash) else {
                continue;
            };
            let Ok(embed_url) = String::from_utf8(embed_bytes) else {
                continue;
            };
            if !embed_url.starts_with("https://") {
                continue;
            }
            let Ok(page) = self.text(&embed_url, &format!("{BASE}/")).await else {
                continue;
            };
            let Some(blob) = extract_player_blob(&page) else {
                // Server implementations rotate independently. Do not let a
                // stale/unsupported embed format prevent trying the next one.
                continue;
            };
            let Ok(mut bytes) = STANDARD.decode(blob) else {
                continue;
            };
            for (i, byte) in bytes.iter_mut().enumerate() {
                *byte ^= EMBED_KEY[i % EMBED_KEY.len()];
            }
            let Ok(payload) = serde_json::from_slice::<EmbedPayload>(&bytes) else {
                continue;
            };
            if !payload.src.starts_with("http") {
                continue;
            }
            let embed_origin = reqwest::Url::parse(&embed_url)
                .ok()
                .map(|u| format!("{}://{}", u.scheme(), u.host_str().unwrap_or_default()))
                .unwrap_or_else(|| BASE.into());
            let mut headers = vec![
                ("User-Agent".into(), UA.into()),
                ("Referer".into(), format!("{embed_origin}/")),
                ("Origin".into(), embed_origin.clone()),
            ];
            if let Some(subtitle) = payload
                .subtitles
                .iter()
                .find(|subtitle| {
                    subtitle.default
                        && subtitle
                            .label
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains("english")
                })
                .or_else(|| {
                    payload.subtitles.iter().find(|subtitle| {
                        subtitle
                            .label
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains("english")
                    })
                })
                .or_else(|| payload.subtitles.iter().find(|subtitle| subtitle.default))
                .or_else(|| payload.subtitles.first())
            {
                let subtitle_url = reqwest::Url::parse(&subtitle.src)
                    .or_else(|_| reqwest::Url::parse(&embed_url)?.join(&subtitle.src))
                    .map(|url| url.to_string())
                    .unwrap_or_else(|_| subtitle.src.clone());
                headers.push(("X-MovieBox-Subtitle".into(), subtitle_url));
            }
            let headers = normalize_headers(headers);
            mirrors.push(SourceMirror {
                label: format!(
                    "HiAnime · {}",
                    if kind.is_empty() {
                        "sub"
                    } else {
                        kind.as_str()
                    }
                ),
                resolver_url: payload.src,
                headers,
                direct_file: false,
            });
            if !mirrors.is_empty() {
                break;
            }
        }
        if mirrors.is_empty() {
            return Err(ProviderError::Unavailable(
                "HiAnime has no supported ZokoAnime stream for this episode".into(),
            ));
        }
        Ok(mirrors)
    }
}

#[derive(Debug, Deserialize)]
struct Fragment {
    #[serde(default)]
    html: String,
}
#[derive(Debug, Deserialize)]
struct EmbedPayload {
    src: String,
    #[serde(default)]
    subtitles: Vec<EmbedSubtitle>,
}
#[derive(Debug, Deserialize)]
struct EmbedSubtitle {
    lang: Option<String>,
    label: Option<String>,
    src: String,
    #[serde(default)]
    default: bool,
}
#[derive(Debug, Clone)]
struct EpisodeRow {
    id: String,
    number: usize,
    title: Option<String>,
}

fn is_supported_server(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "zokoanime" | "zokostream"
    )
}

fn extract_player_blob(html: &str) -> Option<&str> {
    let marker = "window.__P";
    let start = html.find(marker)? + marker.len();
    let rest = html[start..].trim_start().strip_prefix('=')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

impl Provider for HiAnimeClient {
    fn id(&self) -> ProviderKind {
        ProviderKind::HiAnime
    }
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    async fn search(&self, query: &str, _page: usize) -> Result<Vec<CatalogItem>, ProviderError> {
        let url = format!(
            "{BASE}/search?keyword={}",
            url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>()
        );
        let html = self.text(&url, &format!("{BASE}/")).await?;
        let doc = Html::parse_document(&html);
        let card_sel = Selector::parse(".flw-item").expect("selector");
        let link_sel = Selector::parse(".film-name a").expect("selector");
        let image_sel = Selector::parse("img.film-poster-img").expect("selector");
        let mut results = Vec::new();
        for card in doc.select(&card_sel) {
            let Some(link) = card.select(&link_sel).next() else {
                continue;
            };
            let href = link.value().attr("href").unwrap_or("");
            let Some((slug, id)) = href.trim_end_matches('/').rsplit_once('-') else {
                continue;
            };
            if id.parse::<u64>().is_err() {
                continue;
            }
            let title = link
                .value()
                .attr("title")
                .map(str::to_string)
                .unwrap_or_else(|| link.text().collect::<String>().trim().to_string());
            if title.is_empty() {
                continue;
            }
            let poster = card
                .select(&image_sel)
                .next()
                .and_then(|img| {
                    img.value()
                        .attr("data-src")
                        .or_else(|| img.value().attr("src"))
                })
                .map(str::to_string);
            results.push(CatalogItem {
                id: ProviderMediaId {
                    provider: ProviderKind::HiAnime,
                    value: format!("{slug}-{id}"),
                },
                title,
                media_type: MediaType::Series,
                year: None,
                poster_url: poster,
                season_count: Some(1),
            });
        }
        Ok(results)
    }
    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError> {
        let (slug, _) = Self::parse_identity(id)?;
        let episodes = self.episode_list(id).await?;
        let title = slug.replace('-', " ");
        Ok(MediaDetails {
            id: ProviderMediaId {
                provider: ProviderKind::HiAnime,
                value: id.to_string(),
            },
            title,
            media_type: MediaType::Series,
            year: None,
            description: None,
            tagline: None,
            imdb_rating: None,
            director: None,
            stars: None,
            prints: None,
            audios: None,
            poster_url: None,
            duration: None,
            genres: Vec::new(),
            seasons: vec![Season {
                number: 1,
                episodes: episodes
                    .into_iter()
                    .map(|e| Episode {
                        season: 1,
                        number: e.number,
                        title: e.title,
                        overview: None,
                    })
                    .collect(),
            }],
            dubs: Vec::new(),
        })
    }
}
impl ReleaseProvider for HiAnimeClient {
    async fn episode_streams(
        &self,
        id: &str,
        _season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, ProviderError> {
        let mirrors = self.resolve_episode(id, episode).await?;
        Ok(vec![Release {
            provider: ProviderKind::HiAnime,
            filename: format!("Episode {episode}"),
            quality: Some("Auto".into()),
            codec: None,
            language: Some(
                if mirrors
                    .first()
                    .is_some_and(|mirror| mirror.label.to_ascii_lowercase().contains("dub"))
                {
                    "English"
                } else {
                    "Japanese"
                }
                .into(),
            ),
            size_bytes: None,
            season: Some(1),
            episode: Some(episode),
            mirrors,
            resource_id: None,
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_numeric_anime_identity() {
        assert_eq!(
            HiAnimeClient::parse_identity("naruto-20").unwrap(),
            ("naruto".into(), "20".into())
        );
        assert!(HiAnimeClient::parse_identity("not-valid").is_err());
    }
    #[test]
    fn recognizes_current_hianime_server_fallbacks() {
        assert!(is_supported_server("ZokoAnime"));
        assert!(is_supported_server("ZokoStream"));
        assert!(is_supported_server("zokostream"));
        assert!(!is_supported_server("MegaPlay"));
    }

    #[test]
    fn decodes_player_payload_shape() {
        assert_eq!(
            extract_player_blob(r#"<script>window.__P="YWJj"</script>"#),
            Some("YWJj")
        );
    }
}
