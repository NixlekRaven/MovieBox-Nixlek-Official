//! Videasy encrypted-source API resolver.
//! The response is XOR-obfuscated with a per-title seed; the "mvm1" prefix
//! is checked before parsing so stale or invalid seeds never yield fake URLs.
use super::{ResolvedExternalSource, validate_media_url};
use crate::providers::models::{MediaType, ProviderError};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::Client;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

const API: &str = "https://api.speedracelight.com";
const TMDB_PROXY: &str = "https://db.speedracelight.com/3";
const PLAYER: &str = "https://player.videasy.to";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const F: [u32; 16] = [
    1116352408, 1899447441, 3049323471, 3921009573, 961987163, 1508970993, 2453635748, 2870763221,
    3624381080, 310598401, 607225278, 1426881987, 1925078388, 2162078206, 2614888103, 3248222580,
];
const MAGIC: &[u8; 4] = b"mvm1";
const PROVIDERS: [(&str, &str); 5] = [
    ("/cdn/sources-with-title", "Yoru"),
    ("/neon2/sources-with-title", "Neon"),
    ("/m4uhd/sources-with-title", "Breach"),
    ("/meine/sources-with-title", "Killjoy"),
    ("/lamovie/sources-with-title", "Omen"),
];

#[derive(Debug, Clone)]
pub struct VideasyClient {
    client: Client,
    seed_cache: Arc<tokio::sync::Mutex<HashMap<u64, (String, Instant)>>>,
}

impl Default for VideasyClient {
    fn default() -> Self {
        Self::new()
    }
}

impl VideasyClient {
    pub fn new() -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default();
        Self {
            client,
            seed_cache: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        }
    }

    async fn json(&self, url: String) -> Result<Value, ProviderError> {
        self.client
            .get(url)
            .headers(default_headers())
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .error_for_status()
            .map_err(|e| ProviderError::Unavailable(e.to_string()))?
            .json()
            .await
            .map_err(|e| ProviderError::Parsing(e.to_string()))
    }

    async fn provider_payload(
        &self,
        path: &str,
        tmdb_id: u64,
        kind: &str,
        title: &str,
        year: &str,
        imdb: &str,
        tv_episode: bool,
        season: Option<usize>,
        episode: Option<usize>,
        total_seasons: u64,
        seed: &str,
    ) -> Result<String, ProviderError> {
        let mut params = vec![
            ("title".to_string(), title.to_string()),
            ("mediaType".to_string(), kind.to_string()),
            ("tmdbId".to_string(), tmdb_id.to_string()),
            ("enc".to_string(), "2".to_string()),
            ("seed".to_string(), seed.to_string()),
        ];
        if !year.is_empty() {
            params.push(("year".into(), year.to_string()));
        }
        if !imdb.is_empty() {
            params.push(("imdbId".into(), imdb.to_string()));
        }
        if tv_episode {
            params.push(("seasonId".into(), season.unwrap_or(1).to_string()));
            params.push(("episodeId".into(), episode.unwrap_or(1).to_string()));
            params.push(("totalSeasons".into(), total_seasons.to_string()));
        }
        self.client
            .get(format!("{API}{path}"))
            .headers(default_headers())
            .query(&params)
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .error_for_status()
            .map_err(|e| ProviderError::Unavailable(e.to_string()))?
            .text()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))
    }

    async fn get_seed(&self, tmdb_id: u64) -> Result<String, ProviderError> {
        {
            let cache = self.seed_cache.lock().await;
            if let Some((seed, expires_at)) = cache.get(&tmdb_id) {
                if Instant::now() + Duration::from_secs(5) < *expires_at {
                    return Ok(seed.clone());
                }
            }
        }
        let mut last_error = None;
        for attempt in 0..4u64 {
            match self.json(format!("{API}/seed?mediaId={tmdb_id}")).await {
                Ok(payload) => {
                    if let Some(seed) = payload.get("seed").and_then(Value::as_str) {
                        let ttl = payload
                            .get("ttlMs")
                            .and_then(Value::as_u64)
                            .unwrap_or(30_000);
                        self.seed_cache.lock().await.insert(
                            tmdb_id,
                            (
                                seed.to_string(),
                                Instant::now() + Duration::from_millis(ttl),
                            ),
                        );
                        return Ok(seed.to_string());
                    }
                    last_error = Some(ProviderError::Unavailable(
                        "Videasy seed endpoint returned no seed".into(),
                    ));
                }
                Err(error) => last_error = Some(error),
            }
            tokio::time::sleep(Duration::from_millis(400 * (attempt + 1))).await;
        }
        Err(last_error.unwrap_or(ProviderError::NotFound))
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
        let kind = match media_type {
            MediaType::Movie => "movie",
            MediaType::Series => "tv",
        };
        let tv_episode = media_type == MediaType::Series && season.is_some() && episode.is_some();
        let metadata_path = if tv_episode {
            format!("/tv/{tmdb_id}?append_to_response=external_ids")
        } else {
            format!("/movie/{tmdb_id}?append_to_response=external_ids")
        };
        let metadata = self.json(format!("{TMDB_PROXY}{metadata_path}")).await?;
        let title = metadata
            .get("title")
            .or_else(|| metadata.get("name"))
            .or_else(|| metadata.get("original_title"))
            .or_else(|| metadata.get("original_name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if title.is_empty() {
            return Err(ProviderError::NotFound);
        }
        let year = metadata
            .get("release_date")
            .or_else(|| metadata.get("first_air_date"))
            .and_then(Value::as_str)
            .and_then(|date| date.get(..4))
            .unwrap_or("");
        let imdb = metadata
            .get("imdb_id")
            .or_else(|| metadata.pointer("/external_ids/imdb_id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let mut seed = self.get_seed(tmdb_id).await?;

        let mut sources = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut subtitles = Vec::new();
        for (path, label) in PROVIDERS {
            let body = match self
                .provider_payload(
                    path,
                    tmdb_id,
                    kind,
                    title,
                    year,
                    imdb,
                    tv_episode,
                    season,
                    episode,
                    metadata
                        .get("number_of_seasons")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    &seed,
                )
                .await
            {
                Ok(body) => body,
                Err(_) => continue,
            };
            let mut body = body.trim().to_string();
            if body.starts_with('"') {
                if let Ok(unquoted) = serde_json::from_str::<String>(&body) {
                    body = unquoted;
                }
            }
            let decoded = match decrypt_payload(&body, &seed, tmdb_id as u32) {
                Ok(decoded) => decoded,
                Err(_) => {
                    self.seed_cache.lock().await.remove(&tmdb_id);
                    let fresh = match self.get_seed(tmdb_id).await {
                        Ok(seed) => seed,
                        Err(_) => continue,
                    };
                    seed = fresh;
                    let retry_body = match self
                        .provider_payload(
                            path,
                            tmdb_id,
                            kind,
                            title,
                            year,
                            imdb,
                            tv_episode,
                            season,
                            episode,
                            metadata
                                .get("number_of_seasons")
                                .and_then(Value::as_u64)
                                .unwrap_or(0),
                            &seed,
                        )
                        .await
                    {
                        Ok(body) => body,
                        Err(_) => continue,
                    };
                    let mut retry_body = retry_body.trim().to_string();
                    if retry_body.starts_with('"') {
                        if let Ok(unquoted) = serde_json::from_str::<String>(&retry_body) {
                            retry_body = unquoted;
                        }
                    }
                    match decrypt_payload(&retry_body, &seed, tmdb_id as u32) {
                        Ok(decoded) => decoded,
                        Err(_) => continue,
                    }
                }
            };
            let payload: Value = match serde_json::from_str(&decoded) {
                Ok(value) => value,
                Err(_) => continue,
            };
            let inherited = vec![
                ("User-Agent".into(), UA.into()),
                ("Referer".into(), format!("{PLAYER}/")),
                ("Origin".into(), PLAYER.into()),
            ];
            if let Some(entries) = payload.get("sources").and_then(Value::as_array) {
                for entry in entries {
                    let Some(url) = entry
                        .get("url")
                        .or_else(|| entry.get("file"))
                        .and_then(Value::as_str)
                    else {
                        continue;
                    };
                    if validate_media_url(url).is_err() || !seen.insert(url.to_string()) {
                        continue;
                    }
                    let quality = entry
                        .get("quality")
                        .and_then(Value::as_str)
                        .unwrap_or("Auto");
                    let mime = if entry
                        .get("type")
                        .and_then(Value::as_str)
                        .is_some_and(|v| v == "dash" || v == "mpd")
                        || url.contains(".mpd")
                    {
                        "application/dash+xml"
                    } else {
                        "application/vnd.apple.mpegurl"
                    };
                    sources.push(ResolvedExternalSource {
                        label: format!("Videasy {label} · {quality}"),
                        url: url.to_string(),
                        headers: inherited.clone(),
                        mime_type: Some(mime.into()),
                        subtitles: Vec::new(),
                    });
                }
            }
            if let Some(entries) = payload.get("subtitles").and_then(Value::as_array) {
                for entry in entries {
                    if let Some(url) = entry
                        .get("url")
                        .or_else(|| entry.get("file"))
                        .and_then(Value::as_str)
                    {
                        if validate_media_url(url).is_ok() {
                            let lang = entry
                                .get("label")
                                .or_else(|| entry.get("language"))
                                .or_else(|| entry.get("lang"))
                                .and_then(Value::as_str)
                                .unwrap_or("Unknown");
                            if !subtitles
                                .iter()
                                .any(|(label, existing): &(String, String)| {
                                    label == lang && existing == url
                                })
                            {
                                subtitles.push((lang.to_string(), url.to_string()));
                            }
                        }
                    }
                }
            }
            if sources.len() >= 8 {
                break;
            }
        }
        for source in &mut sources {
            source.subtitles = subtitles.clone();
        }
        if sources.is_empty() {
            return Err(ProviderError::NotFound);
        }
        Ok(sources)
    }
}

fn default_headers() -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::USER_AGENT, UA.parse().unwrap());
    headers.insert(
        reqwest::header::REFERER,
        format!("{PLAYER}/").parse().unwrap(),
    );
    headers.insert(reqwest::header::ORIGIN, PLAYER.parse().unwrap());
    headers.insert(
        reqwest::header::ACCEPT,
        "application/json, text/plain, */*".parse().unwrap(),
    );
    headers
}

fn mix(mut value: u32) -> u32 {
    value ^= value >> 16;
    value = value.wrapping_mul(2_246_822_507);
    value ^= value >> 13;
    value = value.wrapping_mul(3_266_489_909);
    value ^ (value >> 16)
}
fn rotl(value: u32, bits: u32) -> u32 {
    value.rotate_left(bits & 31)
}
fn fnv1a(value: &str) -> u32 {
    let mut hash = 2_166_136_261u32;
    for byte in value.bytes() {
        hash = (hash ^ byte as u32).wrapping_mul(16_777_619);
    }
    mix(hash)
}
fn build_state(seed: &str, media_id: u32) -> (Vec<u32>, u32) {
    let mut state = vec![0u32; 61];
    let mut a = mix(fnv1a(seed) ^ mix(media_id ^ 2_654_435_769));
    for e in 0..8usize {
        if ((e * (e + 1)) & 1) == 0 {
            let slot = (a % 61) as usize;
            a = rotl(a.wrapping_add(2_654_435_769), 7 + (7 & e as u32));
            state[slot] = a ^ mix(a);
            a = mix(a.wrapping_add(slot as u32));
        } else {
            state[e] = F[15 & e];
        }
    }
    (state, mix(2_779_096_485 ^ a))
}
fn next_word(state: &mut [u32], acc: &mut u32, counter: u32) -> u32 {
    let n = (*acc % 61) as usize;
    let l = state[n];
    let a = l ^ 2_654_435_769u32.wrapping_mul(counter.wrapping_add(1));
    let mut d = (*acc ^ a) | (*acc & a);
    d = rotl(d.wrapping_add(*acc), 31 & n as u32) ^ rotl(*acc, 31 & (n as u32).wrapping_mul(7));
    *acc = mix(d.wrapping_add(2_654_435_769));
    state[n] = *acc;
    *acc
}
fn decrypt_payload(payload: &str, seed: &str, media_id: u32) -> Result<String, ProviderError> {
    let mut normalized = payload.replace('-', "+").replace('_', "/");
    while normalized.len() % 4 != 0 {
        normalized.push('=');
    }
    let bytes = STANDARD
        .decode(normalized)
        .map_err(|_| ProviderError::Parsing("Videasy payload is not valid base64".into()))?;
    if bytes.len() < MAGIC.len() {
        return Err(ProviderError::Parsing(
            "Videasy payload is truncated".into(),
        ));
    }
    let (mut state, mut acc) = build_state(seed, media_id);
    let mut plain = bytes;
    let mut offset = 0usize;
    let mut counter = 0u32;
    while offset < plain.len() {
        let word = next_word(&mut state, &mut acc, counter);
        counter = counter.wrapping_add(1);
        for shift in [0, 8, 16, 24] {
            if offset == plain.len() {
                break;
            }
            plain[offset] ^= (word >> shift) as u8;
            offset += 1;
        }
    }
    if &plain[..4] != MAGIC {
        return Err(ProviderError::Parsing(
            "Videasy seed validation failed".into(),
        ));
    }
    String::from_utf8(plain[4..].to_vec()).map_err(|e| ProviderError::Parsing(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn magic_prefix_is_fixed() {
        assert_eq!(MAGIC, b"mvm1");
    }
    #[test]
    fn seed_mixer_is_deterministic() {
        assert_eq!(mix(123456), mix(123456));
        assert_eq!(build_state("sample", 123).1, build_state("sample", 123).1);
    }
}
