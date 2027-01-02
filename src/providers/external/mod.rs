//! Shared primitives for third-party streaming providers.
//! Provider-specific clients live in this module's submodules. This layer keeps
//! source URLs and request headers together so playback and downloads use the
//! same authenticated request context.

pub mod ajax_catalog;
pub mod flixhqz;
pub mod hdbox;
pub mod hianime;
pub mod miruro;
pub mod movie_tv;
pub mod multiembed;
pub mod tmdb;
pub mod vidcore;
pub mod videasy;

use std::collections::HashSet;

use crate::providers::models::{ProviderError, SourceMirror};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExternalProvider {
    Videasy,
    HdBox,
    FlixHqz,
    HdToday,
    SFlix,
    MultiEmbed,
    VidCore,
    HiAnime,
    Miruro,
}

impl ExternalProvider {
    pub const ALL: [Self; 9] = [
        Self::Videasy,
        Self::HdBox,
        Self::FlixHqz,
        Self::HdToday,
        Self::SFlix,
        Self::MultiEmbed,
        Self::VidCore,
        Self::HiAnime,
        Self::Miruro,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Videasy => "videasy",
            Self::HdBox => "hdbox",
            Self::FlixHqz => "flixhqz",
            Self::HdToday => "hdtoday",
            Self::SFlix => "sflix",
            Self::MultiEmbed => "multiembed",
            Self::VidCore => "vidcore",
            Self::HiAnime => "hianime",
            Self::Miruro => "miruro",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Videasy => "Videasy",
            Self::HdBox => "HdBox",
            Self::FlixHqz => "FlixHQz",
            Self::HdToday => "HDToday",
            Self::SFlix => "SFlix",
            Self::MultiEmbed => "MultiEmbed",
            Self::VidCore => "VidCore",
            Self::HiAnime => "HiAnime",
            Self::Miruro => "Miruro",
        }
    }

    pub const fn is_anime(self) -> bool {
        matches!(self, Self::HiAnime | Self::Miruro)
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|provider| {
            provider.key().eq_ignore_ascii_case(value.trim())
                || provider.label().eq_ignore_ascii_case(value.trim())
        })
    }
}

/// A normalized playable source. Headers are deliberately retained as a
/// first-class field; many hosts reject requests that omit their origin,
/// referer, user-agent, or session cookies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedExternalSource {
    pub label: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub mime_type: Option<String>,
    pub subtitles: Vec<(String, String)>,
}

impl ResolvedExternalSource {
    pub fn into_mirror(self) -> SourceMirror {
        let direct_file = is_direct_media_url(&self.url, self.mime_type.as_deref());
        let mut headers = self.headers;
        if let Some((_, subtitle_url)) = self.subtitles.first() {
            headers.push(("X-MovieBox-Subtitle".into(), subtitle_url.clone()));
        }
        SourceMirror {
            label: self.label,
            resolver_url: self.url,
            headers: normalize_headers(headers),
            direct_file,
        }
    }
}

/// Reject malformed and non-web URLs before a source reaches a player or
/// downloader. This is intentionally a syntax check, not a domain allowlist:
/// provider CDNs are frequently rotated.
pub fn validate_media_url(value: &str) -> Result<(), ProviderError> {
    let parsed = reqwest::Url::parse(value)
        .map_err(|_| ProviderError::Parsing("provider returned an invalid media URL".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(ProviderError::Parsing(
            "provider returned a non-HTTP media URL".into(),
        ));
    }
    Ok(())
}

pub fn is_direct_media_url(url: &str, mime_type: Option<&str>) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or(&lower);
    matches!(
        mime_type.unwrap_or("").to_ascii_lowercase().as_str(),
        "video/mp4" | "video/webm" | "video/x-matroska"
    ) || [".mp4", ".mkv", ".webm", ".avi", ".mov"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

pub fn normalize_headers(headers: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for (name, value) in headers {
        let name = name.trim();
        let value = value.trim();
        if name.is_empty()
            || value.is_empty()
            || name.bytes().any(|b| b <= 32 || b >= 127 || b == b':')
            || value.contains('\r')
            || value.contains('\n')
        {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if seen.insert(key) {
            result.push((name.to_string(), value.to_string()));
        }
    }
    result
}

/// Read common source payload shapes without discarding the provider's
/// headers. Individual extractors should map their native response into this
/// normalized representation rather than inventing a headerless URL.
pub fn source_from_json(
    value: &serde_json::Value,
    default_label: &str,
    inherited_headers: &[(String, String)],
) -> Result<ResolvedExternalSource, ProviderError> {
    let url = ["url", "file", "src", "link", "stream", "hls", "mp4"]
        .iter()
        .find_map(|key| value.get(*key).and_then(serde_json::Value::as_str))
        .filter(|url| !url.trim().is_empty())
        .ok_or_else(|| ProviderError::Parsing("source entry has no media URL".into()))?
        .to_string();
    validate_media_url(&url)?;

    // Never advertise an embed/player page as a playable source. VLC needs a
    // media playlist or file URL, not an HTML document that happens to have a
    // URL field in a provider response.
    let media_type = value
        .get("type")
        .or_else(|| value.get("mimeType"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let lower_url = url.to_ascii_lowercase();
    let path = lower_url.split(['?', '#']).next().unwrap_or(&lower_url);
    let known_media_url = [".m3u8", ".mpd", ".mp4", ".webm", ".mkv", ".avi", ".mov"]
        .iter()
        .any(|extension| path.ends_with(extension));
    let known_media_type = [
        "mpegurl",
        "m3u8",
        "hls",
        "dash",
        "mpd",
        "mp4",
        "webm",
        "mkv",
        "video/mp4",
        "video/webm",
        "matroska",
    ]
    .iter()
    .any(|kind| media_type.contains(kind));
    if !known_media_url && !known_media_type {
        return Err(ProviderError::Parsing(
            "provider returned a player/embed URL instead of a direct media stream".into(),
        ));
    }

    let mut headers = Vec::new();
    if let Some(object) = value.get("headers").and_then(serde_json::Value::as_object) {
        for (name, value) in object {
            if let Some(value) = value.as_str() {
                headers.push((name.clone(), value.to_string()));
            }
        }
    }
    for (name, value) in inherited_headers {
        if !headers
            .iter()
            .any(|(existing, _): &(String, String)| existing.eq_ignore_ascii_case(name))
        {
            headers.push((name.clone(), value.clone()));
        }
    }
    let subtitles = value
        .get("subtitles")
        .or_else(|| value.get("tracks"))
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|track| {
            let url = track
                .get("url")
                .or_else(|| track.get("file"))?
                .as_str()?
                .to_string();
            let label = track
                .get("label")
                .or_else(|| track.get("language"))
                .or_else(|| track.get("lang"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Unknown")
                .to_string();
            Some((label, url))
        })
        .collect();

    Ok(ResolvedExternalSource {
        label: value
            .get("label")
            .or_else(|| value.get("quality"))
            .or_else(|| value.get("name"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(default_label)
            .to_string(),
        url,
        headers: normalize_headers(headers),
        mime_type: value
            .get("type")
            .or_else(|| value.get("mimeType"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        subtitles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_nine_provider_ids_are_stable_and_parseable() {
        assert_eq!(ExternalProvider::ALL.len(), 9);
        for provider in ExternalProvider::ALL {
            assert_eq!(ExternalProvider::parse(provider.key()), Some(provider));
        }
    }

    #[test]
    fn anime_providers_are_classified_separately() {
        assert!(ExternalProvider::HiAnime.is_anime());
        assert!(ExternalProvider::Miruro.is_anime());
        assert!(!ExternalProvider::Videasy.is_anime());
    }

    #[test]
    fn direct_media_detection_ignores_query_strings() {
        assert!(is_direct_media_url(
            "https://cdn.example/file.mp4?token=x",
            None
        ));
        assert!(!is_direct_media_url(
            "https://cdn.example/master.m3u8",
            None
        ));
        assert!(is_direct_media_url(
            "https://cdn.example/video",
            Some("video/mp4")
        ));
    }

    #[test]
    fn headers_are_sanitized_and_deduplicated_case_insensitively() {
        let headers = normalize_headers(vec![
            ("Referer".into(), "https://site.example/".into()),
            ("referer".into(), "https://evil.example/".into()),
            ("Cookie".into(), "sid=abc".into()),
            ("Bad\rName".into(), "x".into()),
            ("Origin".into(), "https://site.example".into()),
        ]);
        assert_eq!(headers.len(), 3);
        assert_eq!(headers[0].0, "Referer");
        assert_eq!(headers[1].0, "Cookie");
        assert_eq!(headers[2].0, "Origin");
    }

    #[test]
    fn source_mapping_preserves_inherited_and_provider_headers() {
        let value = serde_json::json!({
            "file": "https://cdn.example/episode.m3u8",
            "headers": {"Origin": "https://player.example"},
            "label": "Mirror A",
            "subtitles": [{"url":"https://cdn.example/en.vtt","lang":"English"}]
        });
        let inherited = vec![("Referer".into(), "https://player.example/".into())];
        let source = source_from_json(&value, "Provider", &inherited).unwrap();
        assert_eq!(source.url, "https://cdn.example/episode.m3u8");
        assert_eq!(source.headers.len(), 2);
        assert_eq!(source.subtitles[0].0, "English");
        let mirror = source.into_mirror();
        assert!(!mirror.direct_file);
        assert_eq!(mirror.headers.len(), 3);
        assert!(mirror.headers.iter().any(|(name, value)| {
            name == "X-MovieBox-Subtitle" && value == "https://cdn.example/en.vtt"
        }));
    }

    #[test]
    fn provider_headers_override_inherited_defaults() {
        let value = serde_json::json!({
            "url": "https://cdn.example/video.m3u8",
            "headers": {"Referer": "https://player.example/watch"}
        });
        let inherited = vec![
            ("Referer".into(), "https://provider.example/".into()),
            ("Origin".into(), "https://provider.example".into()),
        ];
        let source = source_from_json(&value, "Provider", &inherited).unwrap();
        assert_eq!(
            source.headers[0],
            ("Referer".into(), "https://player.example/watch".into())
        );
        assert_eq!(
            source.headers[1],
            ("Origin".into(), "https://provider.example".into())
        );
    }

    #[test]
    fn rejects_embed_pages_even_when_they_have_a_url_field() {
        let embed = serde_json::json!({
            "url": "https://player.example/embed/episode-123",
            "type": "text/html"
        });
        assert!(source_from_json(&embed, "Provider", &[]).is_err());
    }

    #[test]
    fn accepts_direct_hls_and_mp4_sources() {
        let hls = serde_json::json!({"url":"https://cdn.example/master.m3u8?token=x"});
        let mp4 = serde_json::json!({"url":"https://cdn.example/stream","type":"video/mp4"});
        assert!(source_from_json(&hls, "Provider", &[]).is_ok());
        assert!(source_from_json(&mp4, "Provider", &[]).is_ok());
    }

    #[test]
    fn rejects_non_http_media_urls() {
        assert!(validate_media_url("javascript:alert(1)").is_err());
        assert!(validate_media_url("file:///tmp/video.mp4").is_err());
    }
}
