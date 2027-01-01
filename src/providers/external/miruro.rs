//! Miruro SvelteKit catalog and multi-mirror stream integration.
use super::normalize_headers;
use crate::providers::{
    Provider, ProviderCapabilities, ReleaseProvider,
    models::{
        CatalogItem, Episode, MediaDetails, MediaType, ProviderError, ProviderKind,
        ProviderMediaId, Release, Season, SourceMirror,
    },
};
use reqwest::{Client, Url};
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

const BASE: &str = "https://miruro.cx";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct MiruroClient {
    client: Client,
}
impl Default for MiruroClient {
    fn default() -> Self {
        Self::new()
    }
}
impl MiruroClient {
    pub fn new() -> Self {
        Self {
            client: crate::net::http_client_builder()
                .timeout(Duration::from_secs(20))
                .build()
                .unwrap_or_default(),
        }
    }
    async fn data(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Vec<Value>, ProviderError> {
        let mut current_path = path.to_string();
        let mut current_query = query
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect::<Vec<_>>();
        for _ in 0..3 {
            let mut url = format!("{BASE}{}/__data.json", current_path.trim_end_matches('/'));
            if !current_query.is_empty() {
                let qs = url::form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(
                        current_query
                            .iter()
                            .map(|(key, value)| (key.as_str(), value.as_str())),
                    )
                    .finish();
                url.push('?');
                url.push_str(&qs);
            }
            let body = self
                .client
                .get(&url)
                .header(reqwest::header::USER_AGENT, UA)
                .header(reqwest::header::REFERER, format!("{BASE}/"))
                .header(reqwest::header::ACCEPT, "application/json, */*;q=0.8")
                .send()
                .await
                .map_err(|e| ProviderError::Network(e.to_string()))?
                .error_for_status()
                .map_err(|e| ProviderError::Unavailable(e.to_string()))?
                .text()
                .await
                .map_err(|e| ProviderError::Network(e.to_string()))?;
            let head: Value = serde_json::from_str(body.lines().next().unwrap_or_default())
                .map_err(|e| ProviderError::Parsing(e.to_string()))?;
            match head.get("type").and_then(Value::as_str) {
                Some("redirect") => {
                    let location = head
                        .get("location")
                        .and_then(Value::as_str)
                        .ok_or(ProviderError::NotFound)?;
                    let base = Url::parse(&format!("{BASE}/"))
                        .map_err(|e| ProviderError::Parsing(e.to_string()))?;
                    let target = base
                        .join(location)
                        .map_err(|e| ProviderError::Parsing(e.to_string()))?;
                    if target.host_str() != Some("miruro.cx") {
                        return Err(ProviderError::Unavailable(
                            "Miruro returned an off-site redirect".into(),
                        ));
                    }
                    current_path = target.path().to_string();
                    current_query = target.query_pairs().into_owned().collect();
                }
                Some("data") => return parse_devalue_lines(&body),
                Some("error") => {
                    return Err(ProviderError::Unavailable(
                        "Miruro page returned a SvelteKit error".into(),
                    ));
                }
                _ => {
                    return Err(ProviderError::Parsing(
                        "unknown Miruro data response".into(),
                    ));
                }
            }
        }
        Err(ProviderError::Unavailable(
            "Miruro redirected too many times".into(),
        ))
    }
    fn identity(value: &str) -> Result<(String, String), ProviderError> {
        let clean = value.trim();
        let (id, slug) = clean.split_once('|').unwrap_or((clean, "x"));
        // Miruro uses AniList IDs (ordinary decimal integers) for its catalog.
        // Keep accepting opaque IDs too, in case the site changes its key format.
        let numeric_id = !id.is_empty() && id.len() <= 10 && id.parse::<u64>().is_ok();
        let opaque_id = (16..=64).contains(&id.len())
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !numeric_id && !opaque_id {
            return Err(ProviderError::NotFound);
        }
        if slug.is_empty() || !slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(ProviderError::NotFound);
        }
        Ok((id.to_string(), slug.to_string()))
    }
    async fn watch(&self, id: &str, slug: &str, ep: &str) -> Result<Value, ProviderError> {
        let nodes = self
            .data(&format!("/watch/{id}/{slug}"), &[("ep", ep.to_string())])
            .await?;
        nodes
            .into_iter()
            .find(|node| node.get("episodesData").is_some() || node.get("sourcesData").is_some())
            .ok_or_else(|| {
                ProviderError::Parsing("Miruro watch page data is missing expected fields".into())
            })
    }
    async fn episode_rows(&self, id: &str, slug: &str) -> Result<Vec<Episode>, ProviderError> {
        let page = self.watch(id, slug, "1").await?;
        let episodes = page
            .pointer("/episodesData/episodes")
            .and_then(Value::as_array)
            .ok_or(ProviderError::NotFound)?;
        let mut out = Vec::new();
        for ep in episodes {
            let number = ep
                .get("number")
                .and_then(Value::as_f64)
                .or_else(|| {
                    ep.get("number")
                        .and_then(Value::as_str)
                        .and_then(|value| value.parse::<f64>().ok())
                })
                .unwrap_or(0.0);
            if number < 0.0 || number.fract() != 0.0 {
                continue;
            }
            let n = number as usize;
            out.push(Episode {
                season: 1,
                number: n,
                title: ep.get("title").and_then(Value::as_str).map(str::to_string),
                overview: ep
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            });
        }
        out.sort_by_key(|ep| ep.number);
        if out.is_empty() {
            return Err(ProviderError::NotFound);
        }
        Ok(out)
    }
    async fn probe_stream(
        &self,
        url: &str,
        headers: &[(String, String)],
        direct_file: bool,
    ) -> bool {
        let mut request = self
            .client
            .get(url)
            .header(reqwest::header::USER_AGENT, UA)
            .header(reqwest::header::RANGE, "bytes=0-2047");
        for (name, value) in headers {
            if name.eq_ignore_ascii_case("X-MovieBox-Subtitle") {
                continue;
            }
            request = request.header(name, value);
        }
        let response = match tokio::time::timeout(Duration::from_secs(6), request.send()).await {
            Ok(Ok(response))
                if response.status().is_success() || response.status().as_u16() == 206 =>
            {
                response
            }
            _ => return false,
        };
        if direct_file {
            return true;
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if content_type.contains("mpegurl") {
            return true;
        }
        match tokio::time::timeout(Duration::from_secs(4), response.bytes()).await {
            Ok(Ok(bytes)) => bytes.starts_with(b"#EXTM3U"),
            _ => false,
        }
    }

    async fn resolve_episode(
        &self,
        id: &str,
        slug: &str,
        episode: usize,
    ) -> Result<Vec<SourceMirror>, ProviderError> {
        let page = self.watch(id, slug, &episode.to_string()).await?;
        let sources_data = page.get("sourcesData").ok_or(ProviderError::NotFound)?;
        let tracks = sources_data
            .get("tracks")
            .and_then(Value::as_array)
            .ok_or(ProviderError::NotFound)?;
        let provider_order = sources_data
            .get("providerOrder")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .enumerate()
                    .map(|(index, name)| (name.to_string(), index))
                    .collect::<HashMap<_, _>>()
            })
            .unwrap_or_default();
        let mut ordered_tracks = tracks.iter().collect::<Vec<_>>();
        ordered_tracks.sort_by_key(|track| {
            match track.get("track").and_then(Value::as_str).unwrap_or("") {
                "ssub" => 0,
                "sub" => 1,
                "dub" => 2,
                _ => 3,
            }
        });
        let mut mirrors = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for track in ordered_tracks {
            let track_name = track.get("track").and_then(Value::as_str).unwrap_or("sub");
            let mut providers = track
                .get("providers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            providers.sort_by_key(|provider| {
                provider
                    .get("provider")
                    .and_then(Value::as_str)
                    .and_then(|name| provider_order.get(name).copied())
                    .unwrap_or(usize::MAX)
            });
            for provider in providers {
                let provider_name = provider
                    .get("provider")
                    .and_then(Value::as_str)
                    .unwrap_or("Mirror");
                let subtitle_url = if track_name == "ssub" {
                    provider
                        .get("subtitles")
                        .and_then(Value::as_array)
                        .and_then(|subs| {
                            subs.iter()
                                .find(|sub| {
                                    sub.get("default").and_then(Value::as_bool) == Some(true)
                                })
                                .or_else(|| {
                                    subs.iter().find(|sub| {
                                        sub.get("language")
                                            .or_else(|| sub.get("label"))
                                            .and_then(Value::as_str)
                                            .is_some_and(|value| {
                                                value.to_ascii_lowercase().contains("english")
                                            })
                                    })
                                })
                                .or_else(|| subs.first())
                        })
                        .and_then(|sub| {
                            sub.get("file")
                                .and_then(Value::as_str)
                                .filter(|file| !file.trim().is_empty())
                        })
                        .map(|file| {
                            Url::parse(file)
                                .map(|url| url.to_string())
                                .or_else(|_| {
                                    Url::parse(BASE)
                                        .and_then(|base| base.join(file).map(|url| url.to_string()))
                                })
                                .unwrap_or_else(|_| file.to_string())
                        })
                } else {
                    None
                };
                if track_name == "ssub" && subtitle_url.is_none() {
                    continue;
                }
                let servers = provider
                    .get("servers")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for server in servers {
                    let headers_obj = server.get("headers").and_then(Value::as_object);
                    let mut headers = vec![("User-Agent".into(), UA.into())];
                    if let Some(object) = headers_obj {
                        for (name, value) in object {
                            if let Some(value) = value.as_str() {
                                headers.push((name.clone(), value.to_string()));
                            }
                        }
                    }
                    if !headers
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case("Referer"))
                    {
                        headers.push(("Referer".into(), format!("{BASE}/")));
                    }
                    if !headers
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case("Origin"))
                    {
                        headers.push(("Origin".into(), BASE.into()));
                    }
                    if let Some(subtitle_url) = &subtitle_url {
                        headers.push(("X-MovieBox-Subtitle".into(), subtitle_url.clone()));
                    }
                    let server_name = server
                        .get("server")
                        .and_then(Value::as_str)
                        .unwrap_or("Mirror");
                    let streams = server
                        .get("streams")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    for stream in streams {
                        let Some(url) = stream.get("url").and_then(Value::as_str) else {
                            continue;
                        };
                        if !url.starts_with("http://") && !url.starts_with("https://") {
                            continue;
                        }
                        if !seen.insert(url.to_string()) {
                            continue;
                        }
                        let format = stream
                            .get("format")
                            .and_then(Value::as_str)
                            .unwrap_or("hls");
                        let direct_file = format.eq_ignore_ascii_case("mp4")
                            || url.split('?').next().unwrap_or(url).ends_with(".mp4");
                        if !self.probe_stream(url, &headers, direct_file).await {
                            continue;
                        }
                        let headers = normalize_headers(headers.clone());
                        mirrors.push(SourceMirror {
                            label: format!(
                                "Miruro · {} · {} · {}",
                                provider_name, server_name, track_name
                            ),
                            resolver_url: url.to_string(),
                            headers: headers.clone(),
                            direct_file,
                        });
                        if mirrors.len() >= 8 {
                            return Ok(mirrors);
                        }
                    }
                }
            }
        }
        if mirrors.is_empty() {
            return Err(ProviderError::Unavailable(
                "Miruro did not return a working HLS or MP4 mirror for this episode".into(),
            ));
        }
        Ok(mirrors)
    }
}

impl Provider for MiruroClient {
    fn id(&self) -> ProviderKind {
        ProviderKind::Miruro
    }
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    async fn search(&self, query: &str, _page: usize) -> Result<Vec<CatalogItem>, ProviderError> {
        let nodes = self.data("/search", &[("q", query.to_string())]).await?;
        let root = nodes
            .into_iter()
            .find(|node| node.get("items").is_some())
            .ok_or(ProviderError::NotFound)?;
        let items = root
            .get("items")
            .and_then(Value::as_array)
            .ok_or(ProviderError::NotFound)?;
        let mut out = Vec::new();
        let mut seen_ids = HashSet::new();
        for item in items {
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    item.get("id")
                        .and_then(Value::as_u64)
                        .map(|value| value.to_string())
                })
                .unwrap_or_default();
            let valid_id = (!id.is_empty() && id.len() <= 10 && id.parse::<u64>().is_ok())
                || ((16..=64).contains(&id.len())
                    && id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
            if !valid_id || !seen_ids.insert(id.clone()) {
                continue;
            }
            if item.get("status").and_then(Value::as_str) == Some("NOT_YET_RELEASED") {
                continue;
            }
            let title_obj = item.get("title");
            let title = title_obj
                .and_then(|v| v.get("english"))
                .and_then(Value::as_str)
                .or_else(|| {
                    title_obj
                        .and_then(|v| v.get("romaji"))
                        .and_then(Value::as_str)
                })
                .or_else(|| {
                    title_obj
                        .and_then(|v| v.get("native"))
                        .and_then(Value::as_str)
                })
                .unwrap_or("");
            if title.is_empty() {
                continue;
            }
            let slug = title
                .to_ascii_lowercase()
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("-");
            out.push(CatalogItem {
                id: ProviderMediaId {
                    provider: ProviderKind::Miruro,
                    value: format!("{id}|{slug}"),
                },
                title: title.to_string(),
                media_type: MediaType::Series,
                year: item
                    .get("season_year")
                    .and_then(Value::as_u64)
                    .map(|y| y.to_string()),
                poster_url: item
                    .get("cover_url")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                season_count: Some(1),
            });
        }
        Ok(out)
    }
    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError> {
        let (anime_id, slug) = Self::identity(id)?;
        let episodes = self.episode_rows(&anime_id, &slug).await?;
        Ok(MediaDetails {
            id: ProviderMediaId {
                provider: ProviderKind::Miruro,
                value: id.to_string(),
            },
            title: slug.replace('-', " "),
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
                episodes,
            }],
            dubs: Vec::new(),
        })
    }
}
impl ReleaseProvider for MiruroClient {
    async fn episode_streams(
        &self,
        id: &str,
        _season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, ProviderError> {
        let (anime_id, slug) = Self::identity(id)?;
        let mirrors = self.resolve_episode(&anime_id, &slug, episode).await?;
        let language = if mirrors
            .first()
            .is_some_and(|mirror| mirror.label.to_ascii_lowercase().contains("· dub"))
        {
            "English"
        } else {
            "Japanese"
        };
        Ok(vec![Release {
            provider: ProviderKind::Miruro,
            filename: format!("Episode {episode}"),
            quality: Some("Auto".into()),
            codec: None,
            language: Some(language.into()),
            size_bytes: None,
            season: Some(1),
            episode: Some(episode),
            mirrors,
            resource_id: None,
        }])
    }
}

// SvelteKit/devalue serializes a page as newline-delimited flat reference arrays.
fn parse_devalue_lines(body: &str) -> Result<Vec<Value>, ProviderError> {
    let mut lines = body.lines();
    let head: Value = serde_json::from_str(lines.next().ok_or(ProviderError::NotFound)?)
        .map_err(|e| ProviderError::Parsing(e.to_string()))?;
    if head.get("type").and_then(Value::as_str) != Some("data") {
        return Err(ProviderError::NotFound);
    }
    let mut chunks: HashMap<i64, Value> = HashMap::new();
    for line in lines {
        if let Ok(chunk) = serde_json::from_str::<Value>(line) {
            if chunk.get("type").and_then(Value::as_str) == Some("chunk") {
                if let (Some(id), Some(data)) =
                    (chunk.get("id").and_then(Value::as_i64), chunk.get("data"))
                {
                    chunks.insert(id, data.clone());
                }
            }
        }
    }
    let nodes = head
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or(ProviderError::NotFound)?;
    let mut out = Vec::new();
    for node in nodes {
        if node.get("type").and_then(Value::as_str) != Some("data") {
            continue;
        }
        let flat = node.get("data").ok_or(ProviderError::NotFound)?;
        let mut visiting = Vec::new();
        out.push(hydrate_flat(flat, &chunks, &mut visiting, 0)?);
    }
    Ok(out)
}
fn hydrate_flat(
    flat: &Value,
    chunks: &HashMap<i64, Value>,
    visiting: &mut Vec<i64>,
    depth: usize,
) -> Result<Value, ProviderError> {
    if depth > 128 {
        return Err(ProviderError::Parsing(
            "Miruro data nesting is too deep".into(),
        ));
    }
    if let Some(array) = flat.as_array() {
        if array.is_empty() {
            return Err(ProviderError::Parsing("Miruro data array is empty".into()));
        }
        hydrate_ref(&Value::from(0), array, chunks, visiting, depth + 1)
    } else if let Some(index) = flat.as_i64() {
        constant(index)
    } else {
        Ok(flat.clone())
    }
}
fn hydrate_ref(
    raw: &Value,
    flat: &[Value],
    chunks: &HashMap<i64, Value>,
    visiting: &mut Vec<i64>,
    depth: usize,
) -> Result<Value, ProviderError> {
    let idx = raw
        .as_i64()
        .ok_or_else(|| ProviderError::Parsing("Miruro reference is not numeric".into()))?;
    if idx < 0 {
        return constant(idx);
    }
    let value = flat
        .get(idx as usize)
        .ok_or_else(|| ProviderError::Parsing("Miruro reference is out of range".into()))?;
    hydrate_value(value, flat, chunks, visiting, depth + 1)
}
fn hydrate_value(
    raw: &Value,
    flat: &[Value],
    chunks: &HashMap<i64, Value>,
    visiting: &mut Vec<i64>,
    depth: usize,
) -> Result<Value, ProviderError> {
    if depth > 128 {
        return Err(ProviderError::Parsing(
            "Miruro data nesting is too deep".into(),
        ));
    }
    if let Some(object) = raw.as_object() {
        let mut result = Map::new();
        for (key, reference) in object {
            result.insert(
                key.clone(),
                hydrate_ref(reference, flat, chunks, visiting, depth + 1)?,
            );
        }
        return Ok(Value::Object(result));
    }
    if let Some(array) = raw.as_array() {
        if array.first().and_then(Value::as_str).is_some() {
            let tag = array[0].as_str().unwrap_or("");
            if tag == "Promise" && array.len() > 1 {
                let promise_id = hydrate_ref(&array[1], flat, chunks, visiting, depth + 1)?
                    .as_i64()
                    .ok_or(ProviderError::NotFound)?;
                if visiting.contains(&promise_id) {
                    return Err(ProviderError::Parsing("Miruro promise cycle".into()));
                }
                let Some(chunk) = chunks.get(&promise_id) else {
                    return Ok(Value::Null);
                };
                visiting.push(promise_id);
                let result = hydrate_flat(chunk, chunks, visiting, depth + 1);
                visiting.pop();
                return result;
            }
            if tag == "Date" || tag == "URL" || tag == "BigInt" {
                if array.len() > 1 {
                    return hydrate_ref(&array[1], flat, chunks, visiting, depth + 1);
                }
                return Ok(Value::Null);
            }
            if tag == "Object" && array.len() == 2 {
                return hydrate_ref(&array[1], flat, chunks, visiting, depth + 1);
            }
            if tag == "Set" {
                let mut values = Vec::new();
                for reference in array.iter().skip(1) {
                    values.push(hydrate_ref(reference, flat, chunks, visiting, depth + 1)?);
                }
                return Ok(Value::Array(values));
            }
            if tag == "Map" || tag == "null" {
                let mut values = Map::new();
                let mut index = 1;
                while index + 1 < array.len() {
                    let key_value = if tag == "null" {
                        array[index].clone()
                    } else {
                        hydrate_ref(&array[index], flat, chunks, visiting, depth + 1)?
                    };
                    let key = key_value
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| key_value.to_string());
                    let value = hydrate_ref(&array[index + 1], flat, chunks, visiting, depth + 1)?;
                    values.insert(key, value);
                    index += 2;
                }
                return Ok(Value::Object(values));
            }
            return Ok(Value::Null);
        }
        let mut result = Vec::new();
        for reference in array {
            result.push(hydrate_ref(reference, flat, chunks, visiting, depth + 1)?);
        }
        return Ok(Value::Array(result));
    }
    Ok(raw.clone())
}
fn constant(index: i64) -> Result<Value, ProviderError> {
    if (-6..=-1).contains(&index) {
        Ok(Value::Null)
    } else {
        Err(ProviderError::Parsing(
            "Miruro unknown reference constant".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_devalue_primitive_root() {
        assert_eq!(
            parse_devalue_lines(r#"{"type":"data","nodes":[{"type":"data","data":["hello"]}]}"#)
                .unwrap()[0],
            Value::String("hello".into())
        );
    }
    #[test]
    fn rejects_invalid_anime_id() {
        assert!(MiruroClient::identity("not-an-id").is_err());
    }
    #[test]
    fn hydrates_object_references() {
        let body =
            r#"{"type":"data","nodes":[{"type":"data","data":[{"title":1},"Miruro Anime"]}]}"#;
        let parsed = parse_devalue_lines(body).unwrap();
        assert_eq!(parsed[0]["title"], "Miruro Anime");
    }

    #[test]
    fn resolves_promise_chunks() {
        let body = concat!(
            r#"{"type":"data","nodes":[{"type":"data","data":[["Promise",1],99]}]}"#,
            "\n",
            r#"{"type":"chunk","id":99,"data":["resolved"]}"#
        );
        let parsed = parse_devalue_lines(body).unwrap();
        assert_eq!(parsed[0], "resolved");
    }

    #[test]
    fn numeric_anilist_ids_are_accepted() {
        let (id, slug) = MiruroClient::identity("20|naruto").unwrap();
        assert_eq!(id, "20");
        assert_eq!(slug, "naruto");
    }

    #[test]
    fn malformed_slugs_are_rejected() {
        assert!(MiruroClient::identity("20|../watch").is_err());
    }
}
