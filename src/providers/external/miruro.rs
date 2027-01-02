//! Miruro anime catalogue and secure-pipe source integration.
//!
//! Catalogue metadata comes from AniList. Episode and playback data use
//! Miruro's current /api/secure/pipe protocol with a dedicated browser-like
//! TLS/HTTP2 transport. The browser transport is isolated to Miruro so the
//! other providers continue using the shared reqwest client.
use super::{normalize_headers, source_from_json};
use crate::providers::{
    Provider, ProviderCapabilities, ReleaseProvider,
    models::{
        CatalogItem, Episode, MediaDetails, MediaType, ProviderError, ProviderKind,
        ProviderMediaId, Release, Season, SourceMirror,
    },
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use flate2::read::GzDecoder;
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    time::Duration,
};

const BASE: &str = "https://www.miruro.tv";
const PIPE_BASES: [&str; 4] = [
    "https://www.miruro.ru",
    "https://www.miruro.to",
    "https://www.miruro.bz",
    "https://www.miruro.tv",
];
const ANILIST_URL: &str = "https://graphql.anilist.co";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/110.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct MiruroClient {
    browser_client: wreq::Client,
    catalogue_client: Client,
    probe_client: Client,
}

impl Default for MiruroClient {
    fn default() -> Self {
        Self::new()
    }
}

impl MiruroClient {
    pub fn new() -> Self {
        let mut headers = wreq::header::HeaderMap::new();
        headers.insert(
            wreq::header::USER_AGENT,
            wreq::header::HeaderValue::from_static(USER_AGENT),
        );
        headers.insert(
            wreq::header::ACCEPT,
            wreq::header::HeaderValue::from_static("*/*"),
        );
        headers.insert(
            wreq::header::ACCEPT_LANGUAGE,
            wreq::header::HeaderValue::from_static("en-US,en;q=0.9"),
        );
        headers.insert(
            wreq::header::ACCEPT_ENCODING,
            wreq::header::HeaderValue::from_static("gzip, deflate, br"),
        );
        headers.insert(
            "referer",
            wreq::header::HeaderValue::from_static("https://www.miruro.tv/"),
        );
        headers.insert(
            "origin",
            wreq::header::HeaderValue::from_static("https://www.miruro.tv"),
        );
        headers.insert(
            "sec-fetch-site",
            wreq::header::HeaderValue::from_static("same-origin"),
        );
        headers.insert(
            "sec-fetch-mode",
            wreq::header::HeaderValue::from_static("cors"),
        );
        headers.insert(
            "sec-fetch-dest",
            wreq::header::HeaderValue::from_static("empty"),
        );
        headers.insert(
            "sec-ch-ua",
            wreq::header::HeaderValue::from_static(
                r#""Chromium";v="110", "Not A(Brand";v="24", "Google Chrome";v="110""#,
            ),
        );
        headers.insert(
            "sec-ch-ua-mobile",
            wreq::header::HeaderValue::from_static("?0"),
        );
        headers.insert(
            "sec-ch-ua-platform",
            wreq::header::HeaderValue::from_static(r#""Windows""#),
        );

        // A focused Chrome 110-style profile. No GPL browser-profile crate is
        // required; wreq itself is Apache-2.0 and exposes these transport knobs.
        let tls = wreq::TlsConfig::builder()
            .alpn_protos(wreq::AlpnProtos::ALL)
            .grease_enabled(Some(true))
            .enable_ocsp_stapling(true)
            .enable_signed_cert_timestamps(true)
            .sigalgs_list(
                "ecdsa_secp256r1_sha256:rsa_pss_rsae_sha256:rsa_pkcs1_sha256:\
                 ecdsa_secp384r1_sha384:rsa_pss_rsae_sha384:rsa_pkcs1_sha384:\
                 rsa_pss_pss_sha256:rsa_pss_pss_sha384:rsa_pss_pss_sha512:rsa_pkcs1_sha512",
            )
            .cipher_list(
                "ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES128-GCM-SHA256:\
                 ECDHE-ECDSA-AES256-GCM-SHA384:ECDHE-RSA-AES256-GCM-SHA384:\
                 ECDHE-ECDSA-CHACHA20-POLY1305:ECDHE-RSA-CHACHA20-POLY1305:\
                 AES128-GCM-SHA256:AES256-GCM-SHA384",
            )
            .build();
        let http2 = wreq::Http2Config::builder()
            .initial_connection_window_size(Some(15_663_105))
            .initial_stream_window_size(Some(6_291_456))
            .max_concurrent_streams(Some(1_000))
            .header_table_size(Some(65_536))
            .enable_push(Some(false))
            .max_header_list_size(Some(262_144))
            .build();
        let emulation = wreq::EmulationProvider::builder()
            .tls_config(tls)
            .http2_config(http2)
            .default_headers(headers)
            .build();

        let browser_client = wreq::Client::builder()
            .emulation(emulation)
            .timeout(Duration::from_secs(22))
            .gzip(true)
            .brotli(true)
            .deflate(true)
            .build()
            .unwrap_or_default();

        let catalogue_client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(18))
            .build()
            .unwrap_or_default();
        let probe_client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_default();

        Self {
            browser_client,
            catalogue_client,
            probe_client,
        }
    }

    fn identity(value: &str) -> Result<u64, ProviderError> {
        let id = value
            .trim()
            .parse::<u64>()
            .map_err(|_| ProviderError::NotFound)?;
        if id == 0 {
            return Err(ProviderError::NotFound);
        }
        Ok(id)
    }

    async fn anilist_query(&self, query: &str, variables: Value) -> Result<Value, ProviderError> {
        let response = self
            .catalogue_client
            .post(ANILIST_URL)
            .json(&json!({
                "query": query,
                "variables": variables,
            }))
            .send()
            .await
            .map_err(|error| ProviderError::Network(error.to_string()))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| ProviderError::Network(error.to_string()))?;
        if !status.is_success() {
            return Err(ProviderError::Unavailable(format!(
                "AniList returned HTTP {}",
                status.as_u16()
            )));
        }
        let value: Value = serde_json::from_str(&body)
            .map_err(|error| ProviderError::Parsing(error.to_string()))?;
        if let Some(errors) = value.get("errors").and_then(Value::as_array) {
            if let Some(message) = errors
                .first()
                .and_then(|error| error.get("message"))
                .and_then(Value::as_str)
            {
                return Err(ProviderError::Unavailable(format!(
                    "AniList query failed: {message}"
                )));
            }
        }
        value
            .get("data")
            .cloned()
            .ok_or_else(|| ProviderError::Parsing("AniList response has no data object".into()))
    }

    async fn pipe(&self, path: &str, query: Value) -> Result<Value, ProviderError> {
        let payload = json!({
            "path": path,
            "method": "GET",
            "query": query,
            "body": null,
            "version": "0.1.0",
        });
        let bytes = serde_json::to_vec(&payload)
            .map_err(|error| ProviderError::Parsing(error.to_string()))?;
        let encoded = URL_SAFE_NO_PAD.encode(bytes);
        let mut last_error = None;
        for base in PIPE_BASES {
            let url = format!("{base}/api/secure/pipe?e={encoded}");
            let referer = format!("{base}/");
            let response = self
                .browser_client
                .get(&url)
                .header("referer", referer)
                .header("origin", base)
                .header("sec-fetch-site", "same-origin")
                .header("sec-fetch-mode", "cors")
                .header("sec-fetch-dest", "empty")
                .send()
                .await;
            let response = match response {
                Ok(response) => response,
                Err(error) => {
                    last_error = Some(ProviderError::Network(format!(
                        "Miruro secure-pipe request failed for {base}: {error}"
                    )));
                    continue;
                }
            };
            let status = response.status();
            let body = match response.text().await {
                Ok(body) => body,
                Err(error) => {
                    last_error = Some(ProviderError::Network(format!(
                        "Miruro response read failed for {base}: {error}"
                    )));
                    continue;
                }
            };
            if !status.is_success() {
                let detail = body.chars().take(120).collect::<String>();
                last_error = Some(ProviderError::Unavailable(format!(
                    "Miruro secure pipe at {base} returned HTTP {}: {}",
                    status.as_u16(),
                    detail
                )));
                continue;
            }
            match decode_pipe_response(&body) {
                Ok(value) => return Ok(value),
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| {
            ProviderError::Unavailable("Miruro secure pipe is unavailable on all mirrors".into())
        }))
    }

    async fn episode_catalogue(&self, anime_id: u64) -> Result<Value, ProviderError> {
        self.pipe("episodes", json!({ "anilistId": anime_id }))
            .await
    }

    fn episode_rows(data: &Value) -> Vec<Episode> {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        let Some(providers) = data.get("providers").and_then(Value::as_object) else {
            return rows;
        };
        for provider in providers.values() {
            let Some(episodes) = provider.get("episodes") else {
                continue;
            };
            if let Some(categories) = episodes.as_object() {
                for list in categories.values().filter_map(Value::as_array) {
                    for item in list {
                        let Some(number) = episode_number(item) else {
                            continue;
                        };
                        if number == 0 || !seen.insert(number) {
                            continue;
                        }
                        rows.push(Episode {
                            season: 1,
                            number,
                            title: item
                                .get("title")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            overview: item
                                .get("description")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                        });
                    }
                }
            } else if let Some(list) = episodes.as_array() {
                for item in list {
                    let Some(number) = episode_number(item) else {
                        continue;
                    };
                    if number == 0 || !seen.insert(number) {
                        continue;
                    }
                    rows.push(Episode {
                        season: 1,
                        number,
                        title: item
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        overview: item
                            .get("description")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    });
                }
            }
        }
        rows.sort_by_key(|episode| episode.number);
        rows
    }

    fn episode_ids(data: &Value, category: &str, wanted_episode: usize) -> Vec<(String, String)> {
        let mut found = Vec::new();
        let Some(providers) = data.get("providers").and_then(Value::as_object) else {
            return found;
        };
        for (provider_name, provider) in providers {
            let Some(episodes) = provider.get("episodes") else {
                continue;
            };
            let list = if let Some(categories) = episodes.as_object() {
                categories
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(category))
                    .and_then(|(_, list)| list.as_array())
            } else if category == "sub" {
                episodes.as_array()
            } else {
                None
            };
            let Some(list) = list else {
                continue;
            };
            let Some(item) = list
                .iter()
                .find(|item| episode_number(item) == Some(wanted_episode))
            else {
                continue;
            };
            let Some(id) = item.get("id").and_then(value_string) else {
                continue;
            };
            if !id.trim().is_empty() {
                found.push((provider_name.clone(), id));
            }
        }
        found
    }

    async fn probe_stream(&self, mirror: &SourceMirror) -> bool {
        let mut request = self
            .probe_client
            .get(&mirror.resolver_url)
            .header(reqwest::header::RANGE, "bytes=0-2047");
        for (name, value) in &mirror.headers {
            if !name.eq_ignore_ascii_case("X-MovieBox-Subtitle") {
                request = request.header(name, value);
            }
        }
        let response = match tokio::time::timeout(Duration::from_secs(7), request.send()).await {
            Ok(Ok(response))
                if response.status().is_success() || response.status().as_u16() == 206 =>
            {
                response
            }
            _ => return false,
        };
        if mirror.direct_file {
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
        anime_id: u64,
        episode: usize,
    ) -> Result<Vec<SourceMirror>, ProviderError> {
        let catalogue = self.episode_catalogue(anime_id).await?;
        let mut mirrors = Vec::new();
        let mut seen = HashSet::new();
        let mut last_source_error = None;

        for category in ["sub", "dub"] {
            for (provider_name, raw_episode_id) in Self::episode_ids(&catalogue, category, episode)
            {
                let encoded_episode_id = URL_SAFE_NO_PAD.encode(raw_episode_id.as_bytes());
                let sources = match self
                    .pipe(
                        "sources",
                        json!({
                            "episodeId": encoded_episode_id,
                            "provider": provider_name,
                            "category": category,
                            "anilistId": anime_id,
                        }),
                    )
                    .await
                {
                    Ok(sources) => sources,
                    Err(error) => {
                        last_source_error = Some(error.to_string());
                        continue;
                    }
                };
                for mirror in source_mirrors_from_data(&sources, &provider_name, category) {
                    if !seen.insert(mirror.resolver_url.clone()) {
                        continue;
                    }
                    if self.probe_stream(&mirror).await {
                        mirrors.push(mirror);
                        if mirrors.len() >= 8 {
                            return Ok(mirrors);
                        }
                    }
                }
            }
        }

        if mirrors.is_empty() {
            let detail = last_source_error
                .map(|error| format!(": {error}"))
                .unwrap_or_default();
            return Err(ProviderError::Unavailable(format!(
                "Miruro did not return a reachable HLS or MP4 source for this episode{detail}"
            )));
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

    async fn search(&self, query: &str, page: usize) -> Result<Vec<CatalogItem>, ProviderError> {
        let gql = r#"
            query ($search: String, $page: Int, $perPage: Int) {
                Page(page: $page, perPage: $perPage) {
                    media(search: $search, type: ANIME, sort: SEARCH_MATCH) {
                        id
                        title { english romaji native }
                        coverImage { large extraLarge }
                        seasonYear
                        episodes
                        format
                    }
                }
            }
        "#;
        let data = self
            .anilist_query(
                gql,
                json!({
                    "search": query,
                    "page": page.max(1),
                    "perPage": 20,
                }),
            )
            .await?;
        let items = data
            .pointer("/Page/media")
            .and_then(Value::as_array)
            .ok_or(ProviderError::NotFound)?;
        let mut results = Vec::new();
        let mut seen = HashSet::new();
        for item in items {
            let Some(id) = item.get("id").and_then(Value::as_u64) else {
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            let title = item
                .pointer("/title/english")
                .and_then(Value::as_str)
                .or_else(|| item.pointer("/title/romaji").and_then(Value::as_str))
                .or_else(|| item.pointer("/title/native").and_then(Value::as_str))
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let poster = item
                .pointer("/coverImage/extraLarge")
                .and_then(Value::as_str)
                .or_else(|| item.pointer("/coverImage/large").and_then(Value::as_str))
                .map(str::to_string);
            results.push(CatalogItem {
                id: ProviderMediaId {
                    provider: ProviderKind::Miruro,
                    value: id.to_string(),
                },
                title: title.to_string(),
                media_type: MediaType::Series,
                year: item
                    .get("seasonYear")
                    .and_then(Value::as_u64)
                    .map(|year| year.to_string()),
                poster_url: poster,
                season_count: Some(1),
            });
        }
        Ok(results)
    }

    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError> {
        let anime_id = Self::identity(id)?;
        let gql = r#"
            query ($id: Int) {
                Media(id: $id, type: ANIME) {
                    id
                    title { english romaji native }
                    description(asHtml: false)
                    coverImage { large extraLarge }
                    startDate { year }
                    duration
                    genres
                }
            }
        "#;
        let data = self.anilist_query(gql, json!({ "id": anime_id })).await?;
        let media = data.get("Media").ok_or(ProviderError::NotFound)?;
        let title = media
            .pointer("/title/english")
            .and_then(Value::as_str)
            .or_else(|| media.pointer("/title/romaji").and_then(Value::as_str))
            .or_else(|| media.pointer("/title/native").and_then(Value::as_str))
            .unwrap_or("Anime");
        let poster = media
            .pointer("/coverImage/extraLarge")
            .and_then(Value::as_str)
            .or_else(|| media.pointer("/coverImage/large").and_then(Value::as_str))
            .map(str::to_string);
        let catalogue = self.episode_catalogue(anime_id).await?;
        let episodes = Self::episode_rows(&catalogue);
        if episodes.is_empty() {
            return Err(ProviderError::NotFound);
        }
        Ok(MediaDetails {
            id: ProviderMediaId {
                provider: ProviderKind::Miruro,
                value: anime_id.to_string(),
            },
            title: title.to_string(),
            media_type: MediaType::Series,
            year: media
                .pointer("/startDate/year")
                .and_then(Value::as_u64)
                .map(|year| year.to_string()),
            description: media
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_string),
            tagline: None,
            imdb_rating: None,
            director: None,
            stars: None,
            prints: None,
            audios: None,
            poster_url: poster,
            duration: None,
            genres: media
                .get("genres")
                .and_then(Value::as_array)
                .map(|genres| {
                    genres
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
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
        let anime_id = Self::identity(id)?;
        let mirrors = self.resolve_episode(anime_id, episode).await?;
        let has_dub = mirrors
            .iter()
            .any(|mirror| mirror.label.to_ascii_lowercase().contains("· dub"));
        let has_sub = mirrors.iter().any(|mirror| {
            let label = mirror.label.to_ascii_lowercase();
            label.contains("· sub") || label.contains("· ssub")
        });
        let language = match (has_sub, has_dub) {
            (true, true) => "Japanese / English",
            (false, true) => "English",
            (true, false) => "Japanese",
            (false, false) => "Unknown",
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

fn decode_pipe_response(body: &str) -> Result<Value, ProviderError> {
    let encoded = body.trim().trim_end_matches('=');
    let compressed = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|error| ProviderError::Parsing(format!("invalid Miruro pipe base64: {error}")))?;
    let mut decoder = GzDecoder::new(compressed.as_slice());
    let mut decoded = Vec::new();
    decoder
        .read_to_end(&mut decoded)
        .map_err(|error| ProviderError::Parsing(format!("invalid Miruro pipe gzip: {error}")))?;
    serde_json::from_slice(&decoded)
        .map_err(|error| ProviderError::Parsing(format!("invalid Miruro pipe JSON: {error}")))
}

fn value_string(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::to_string)
        .or_else(|| value.as_u64().map(|number| number.to_string()))
}

fn episode_number(item: &Value) -> Option<usize> {
    item.get("number")
        .and_then(Value::as_u64)
        .and_then(|number| usize::try_from(number).ok())
        .or_else(|| {
            item.get("number")
                .and_then(Value::as_f64)
                .filter(|number| number.is_finite() && *number >= 0.0 && number.fract() == 0.0)
                .map(|number| number as usize)
        })
        .or_else(|| {
            item.get("number")
                .and_then(Value::as_str)
                .and_then(|number| number.parse::<usize>().ok())
        })
}

fn source_mirrors_from_data(
    data: &Value,
    provider_name: &str,
    requested_category: &str,
) -> Vec<SourceMirror> {
    let root = data
        .get("sourcesData")
        .or_else(|| data.get("data"))
        .unwrap_or(data);
    let Some(tracks) = root.get("tracks").and_then(Value::as_array) else {
        let inherited = vec![
            ("User-Agent".to_string(), USER_AGENT.to_string()),
            ("Referer".to_string(), format!("{BASE}/")),
            ("Origin".to_string(), BASE.to_string()),
        ];
        let candidates = root
            .get("streams")
            .or_else(|| root.get("sources"))
            .and_then(Value::as_array);
        let subtitle = choose_subtitle(root.get("subtitles").and_then(Value::as_array));
        return candidates
            .into_iter()
            .flatten()
            .filter_map(|source| {
                let mut normalized = source_from_json(source, "Miruro", &inherited).ok()?;
                if normalized.subtitles.is_empty() {
                    if let Some(subtitle) = &subtitle {
                        normalized
                            .subtitles
                            .push(("Miruro subtitle".to_string(), subtitle.clone()));
                    }
                }
                let is_mp4 = source
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("mp4"));
                let mut mirror = normalized.into_mirror();
                if is_mp4 {
                    mirror.direct_file = true;
                }
                mirror.label = format!(
                    "Miruro · {provider_name} · {requested_category} · {}",
                    mirror.label
                );
                Some(mirror)
            })
            .collect();
    };

    let provider_order = root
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
    for track in ordered_tracks {
        let track_name = track
            .get("track")
            .and_then(Value::as_str)
            .unwrap_or(requested_category);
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
            let source_provider = provider
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or(provider_name);
            let subtitle_url = if track_name == "ssub" || track_name == "sub" {
                choose_subtitle(provider.get("subtitles").and_then(Value::as_array))
            } else {
                None
            };
            let servers = provider
                .get("servers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            for server in servers {
                let mut headers = vec![("User-Agent".to_string(), USER_AGENT.to_string())];
                if let Some(object) = server.get("headers").and_then(Value::as_object) {
                    for (name, value) in object {
                        if let Some(value) = value.as_str() {
                            set_header(&mut headers, name.clone(), value.to_string());
                        }
                    }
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
                    let Some(raw_url) = stream.get("url").and_then(Value::as_str) else {
                        continue;
                    };
                    let url = if let Ok(url) = Url::parse(raw_url) {
                        url
                    } else if let Ok(base) = Url::parse(BASE) {
                        let Ok(url) = base.join(raw_url) else {
                            continue;
                        };
                        url
                    } else {
                        continue;
                    };
                    if !matches!(url.scheme(), "http" | "https") {
                        continue;
                    }
                    let format = stream
                        .get("format")
                        .or_else(|| stream.get("type"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let path = url.path().to_ascii_lowercase();
                    let is_hls = path.ends_with(".m3u8")
                        || format.eq_ignore_ascii_case("hls")
                        || format.eq_ignore_ascii_case("m3u8")
                        || format.eq_ignore_ascii_case("application/vnd.apple.mpegurl");
                    let is_dash = path.ends_with(".mpd")
                        || format.eq_ignore_ascii_case("dash")
                        || format.eq_ignore_ascii_case("mpd")
                        || format.eq_ignore_ascii_case("application/dash+xml");
                    let direct_file = path.ends_with(".mp4")
                        || path.ends_with(".mkv")
                        || path.ends_with(".webm")
                        || format.eq_ignore_ascii_case("mp4")
                        || format.eq_ignore_ascii_case("video/mp4")
                        || format.eq_ignore_ascii_case("webm")
                        || format.eq_ignore_ascii_case("mkv");
                    // The pipe can return extensionless URLs, but an absent
                    // format is not evidence that the URL is HLS. Only expose
                    // a stream when its URL or explicit metadata identifies a
                    // media format; never send an embed page to VLC.
                    if !is_hls && !is_dash && !direct_file {
                        continue;
                    }
                    let mut source_headers = headers.clone();
                    if let Some(object) = stream.get("headers").and_then(Value::as_object) {
                        for (name, value) in object {
                            if let Some(value) = value.as_str() {
                                set_header(&mut source_headers, name.clone(), value.to_string());
                            }
                        }
                    }
                    if !source_headers
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case("Referer"))
                    {
                        set_header(&mut source_headers, "Referer".into(), format!("{BASE}/"));
                    }
                    if !source_headers
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case("Origin"))
                    {
                        set_header(&mut source_headers, "Origin".into(), BASE.into());
                    }
                    if let Some(subtitle) = &subtitle_url {
                        set_header(
                            &mut source_headers,
                            "X-MovieBox-Subtitle".into(),
                            subtitle.clone(),
                        );
                    }
                    mirrors.push(SourceMirror {
                        label: format!(
                            "Miruro · {} · {} · {}",
                            source_provider, server_name, track_name
                        ),
                        resolver_url: url.to_string(),
                        headers: normalize_headers(source_headers),
                        direct_file,
                    });
                }
            }
        }
    }
    mirrors
}

fn set_header(headers: &mut Vec<(String, String)>, name: String, value: String) {
    if let Some((existing_name, existing_value)) = headers
        .iter_mut()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(&name))
    {
        *existing_name = name;
        *existing_value = value;
    } else {
        headers.push((name, value));
    }
}

fn choose_subtitle(subtitles: Option<&Vec<Value>>) -> Option<String> {
    let subtitles = subtitles?;
    let selected = subtitles
        .iter()
        .find(|subtitle| subtitle.get("default").and_then(Value::as_bool) == Some(true))
        .or_else(|| {
            subtitles.iter().find(|subtitle| {
                subtitle
                    .get("language")
                    .or_else(|| subtitle.get("label"))
                    .and_then(Value::as_str)
                    .is_some_and(|language| language.to_ascii_lowercase().contains("english"))
            })
        })
        .or_else(|| subtitles.first())?;
    selected
        .get("file")
        .or_else(|| selected.get("url"))
        .and_then(Value::as_str)
        .and_then(|raw| {
            Url::parse(raw)
                .or_else(|_| Url::parse(BASE).and_then(|base| base.join(raw)))
                .ok()
                .map(|url| url.to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    #[test]
    fn accepts_numeric_anilist_ids() {
        assert_eq!(MiruroClient::identity("20").unwrap(), 20);
    }

    #[test]
    fn rejects_invalid_anime_ids() {
        assert!(MiruroClient::identity("not-an-id").is_err());
        assert!(MiruroClient::identity("0").is_err());
    }

    #[test]
    fn decodes_secure_pipe_base64_gzip_json() {
        let source = json!({"providers": {"arc": {"episodes": {"sub": []}}}});
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(source.to_string().as_bytes()).unwrap();
        let compressed = encoder.finish().unwrap();
        let encoded = URL_SAFE_NO_PAD.encode(compressed);
        assert_eq!(decode_pipe_response(&encoded).unwrap(), source);
    }

    #[test]
    fn extracts_episode_ids_for_each_provider_and_category() {
        let catalogue = json!({
            "providers": {
                "arc": {
                    "episodes": {
                        "sub": [{"id": "arc:123", "number": 4}],
                        "dub": [{"id": "arc:456", "number": 4}]
                    }
                },
                "kiwi": {
                    "episodes": {
                        "sub": [{"id": "kiwi:789", "number": 4}]
                    }
                }
            }
        });
        assert_eq!(
            MiruroClient::episode_ids(&catalogue, "sub", 4),
            vec![
                ("arc".to_string(), "arc:123".to_string()),
                ("kiwi".to_string(), "kiwi:789".to_string())
            ]
        );
        assert_eq!(
            MiruroClient::episode_ids(&catalogue, "dub", 4),
            vec![("arc".to_string(), "arc:456".to_string())]
        );
    }

    #[test]
    fn maps_stream_headers_and_subtitle_metadata() {
        let sources = json!({
            "tracks": [{
                "track": "sub",
                "providers": [{
                    "provider": "arc",
                    "subtitles": [{
                        "language": "English",
                        "file": "https://subs.example/episode.vtt",
                        "default": true
                    }],
                    "servers": [{
                        "server": "Alpha",
                        "headers": {"Referer": "https://embed.example/"},
                        "streams": [{
                            "url": "https://cdn.example/episode.m3u8",
                            "format": "hls",
                            "headers": {"Origin": "https://stream.example"}
                        }]
                    }]
                }]
            }]
        });
        let mirrors = source_mirrors_from_data(&sources, "arc", "sub");
        assert_eq!(mirrors.len(), 1);
        assert!(!mirrors[0].direct_file);
        assert!(
            mirrors[0]
                .headers
                .iter()
                .any(|(name, value)| name == "Referer" && value == "https://embed.example/")
        );
        assert!(
            mirrors[0]
                .headers
                .iter()
                .any(|(name, value)| { name == "Origin" && value == "https://stream.example" })
        );
        assert!(mirrors[0].headers.iter().any(|(name, value)| {
            name == "X-MovieBox-Subtitle" && value == "https://subs.example/episode.vtt"
        }));
    }

    #[test]
    fn maps_current_miruro_pipe_streams_and_top_level_subtitles() {
        let sources = json!({
            "streams": [{
                "url": "https://cdn.example/master.m3u8",
                "type": "hls",
                "quality": "1080p"
            }],
            "subtitles": [{
                "file": "https://subs.example/episode.vtt",
                "label": "English",
                "kind": "captions"
            }]
        });
        let mirrors = source_mirrors_from_data(&sources, "arc", "sub");
        assert_eq!(mirrors.len(), 1);
        assert!(mirrors[0].label.contains("arc"));
        assert!(mirrors[0].headers.iter().any(|(name, value)| {
            name == "X-MovieBox-Subtitle" && value == "https://subs.example/episode.vtt"
        }));
        assert!(!mirrors[0].direct_file);
    }

    #[test]
    fn rejects_extensionless_miruro_player_urls_without_declared_format() {
        let sources = json!({
            "streams": [{
                "url": "https://player.example/embed/episode-1"
            }]
        });
        assert!(source_mirrors_from_data(&sources, "arc", "sub").is_empty());
    }

    #[test]
    fn accepts_extensionless_miruro_stream_only_with_explicit_format() {
        let sources = json!({
            "streams": [{
                "url": "https://cdn.example/stream?id=abc",
                "format": "hls"
            }]
        });
        let mirrors = source_mirrors_from_data(&sources, "arc", "sub");
        assert_eq!(mirrors.len(), 1);
        assert!(!mirrors[0].direct_file);
    }

    #[test]
    fn builds_episode_rows_from_multiple_providers_without_duplicates() {
        let catalogue = json!({
            "providers": {
                "arc": {
                    "episodes": {
                        "sub": [
                            {"id": "a:1", "number": 1, "title": "First"},
                            {"id": "a:2", "number": 2}
                        ]
                    }
                },
                "kiwi": {
                    "episodes": {
                        "sub": [
                            {"id": "k:1", "number": 1},
                            {"id": "k:3", "number": 3}
                        ]
                    }
                }
            }
        });
        let rows = MiruroClient::episode_rows(&catalogue);
        assert_eq!(
            rows.iter()
                .map(|episode| episode.number)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(rows[0].title.as_deref(), Some("First"));
    }
}
