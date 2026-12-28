use serde::Deserialize;

/// Country metadata published by iptv-org's public catalogue.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct TvCountry {
    pub name: String,
    pub code: String,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub flag: String,
}

/// Returns the public country-specific playlist URL for a valid iptv-org country code.
pub fn country_playlist_url(code: &str) -> Option<String> {
    let code = code.trim();
    if code.len() != 2
        || !code.bytes().all(|byte| byte.is_ascii_alphabetic())
    {
        return None;
    }

    Some(format!(
        "https://iptv-org.github.io/iptv/countries/{}.m3u",
        code.to_ascii_lowercase()
    ))
}

/// Fetches the current country catalogue. This keeps MovieBox's country list in sync
/// with iptv-org instead of shipping a stale, manually maintained country-code table.
pub async fn fetch_countries(
) -> Result<Vec<TvCountry>, Box<dyn std::error::Error + Send + Sync>> {
    const CATALOG_URL: &str = "https://iptv-org.github.io/api/countries.json";
    const MAX_CATALOG_BYTES: usize = 2 * 1024 * 1024;

    let client = crate::net::http_client_builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let response = client.get(CATALOG_URL).send().await?.error_for_status()?;

    if response
        .content_length()
        .is_some_and(|length| length as usize > MAX_CATALOG_BYTES)
    {
        return Err("country catalogue exceeds 2MB size limit".into());
    }

    let body = response.bytes().await?;
    if body.len() > MAX_CATALOG_BYTES {
        return Err("country catalogue exceeds 2MB size limit".into());
    }

    let mut countries: Vec<TvCountry> = serde_json::from_slice(&body)?;
    countries.retain(|country| country_playlist_url(&country.code).is_some());
    countries.sort_by(|left, right| {
        left.name.to_lowercase().cmp(&right.name.to_lowercase())
    });
    Ok(countries)
}

#[cfg(test)]
mod tests {
    use super::country_playlist_url;

    #[test]
    fn country_playlist_urls_cover_country_codes() {
        assert_eq!(
            country_playlist_url("BD").as_deref(),
            Some("https://iptv-org.github.io/iptv/countries/bd.m3u")
        );
        assert_eq!(
            country_playlist_url("us").as_deref(),
            Some("https://iptv-org.github.io/iptv/countries/us.m3u")
        );
        assert_eq!(
            country_playlist_url("UK").as_deref(),
            Some("https://iptv-org.github.io/iptv/countries/uk.m3u")
        );
    }

    #[test]
    fn country_playlist_urls_reject_invalid_codes() {
        assert!(country_playlist_url("").is_none());
        assert!(country_playlist_url("U").is_none());
        assert!(country_playlist_url("USA").is_none());
        assert!(country_playlist_url("USA!").is_none());
        assert!(country_playlist_url("../bd").is_none());
    }
}
