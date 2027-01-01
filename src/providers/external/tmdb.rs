//! Optional TMDB lookup used to match third-party movie/TV catalogs.
//!
//! Matching is deliberately conservative: a provider lookup is only attempted
//! when the result title and requested media type agree, and a supplied year
//! must also agree. This avoids silently resolving a similarly named title.

use crate::providers::models::{MediaType, ProviderError};
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct TmdbClient {
    client: Client,
    base_url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TmdbMatch {
    pub id: u64,
    pub title: Option<String>,
    pub name: Option<String>,
    pub original_title: Option<String>,
    pub original_name: Option<String>,
    pub release_date: Option<String>,
    pub first_air_date: Option<String>,
    pub media_type: Option<String>,
    pub poster_path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    results: Vec<TmdbMatch>,
}

impl TmdbMatch {
    pub fn display_title(&self) -> Option<&str> {
        self.title
            .as_deref()
            .or(self.name.as_deref())
            .or(self.original_title.as_deref())
            .or(self.original_name.as_deref())
    }

    pub fn release_year(&self) -> Option<&str> {
        self.release_date
            .as_deref()
            .or(self.first_air_date.as_deref())
            .and_then(|date| date.get(..4))
    }

    pub fn matches(&self, title: &str, year: Option<&str>, media_type: MediaType) -> bool {
        let expected_type = match media_type {
            MediaType::Movie => "movie",
            MediaType::Series => "tv",
        };
        if self
            .media_type
            .as_deref()
            .is_some_and(|kind| kind != expected_type)
        {
            return false;
        }
        let Some(actual) = self.display_title() else {
            return false;
        };
        if normalize_title(actual) != normalize_title(title) {
            return false;
        }
        match (
            year.map(str::trim).filter(|s| !s.is_empty()),
            self.release_year(),
        ) {
            (Some(expected), Some(actual)) => expected == actual,
            (Some(_), None) => false,
            (None, _) => true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TmdbDetails {
    pub id: u64,
    pub title: Option<String>,
    pub name: Option<String>,
    pub overview: Option<String>,
    pub poster_path: Option<String>,
    pub release_date: Option<String>,
    pub first_air_date: Option<String>,
    pub number_of_seasons: Option<usize>,
    #[serde(default)]
    pub genres: Vec<TmdbGenre>,
    #[serde(default)]
    pub seasons: Vec<TmdbSeason>,
    #[serde(default)]
    pub external_ids: Option<TmdbExternalIds>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TmdbExternalIds {
    pub imdb_id: Option<String>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct TmdbSeason {
    pub season_number: usize,
    pub episode_count: Option<usize>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct TmdbGenre {
    pub name: String,
}

impl TmdbDetails {
    pub fn display_title(&self) -> Option<&str> {
        self.title.as_deref().or(self.name.as_deref())
    }
    pub fn year(&self) -> Option<String> {
        self.release_date
            .as_deref()
            .or(self.first_air_date.as_deref())
            .and_then(|date| date.get(..4))
            .map(str::to_string)
    }
    pub fn poster_url(&self) -> Option<String> {
        self.poster_path
            .as_deref()
            .map(|path| format!("https://image.tmdb.org/t/p/w500{path}"))
    }
}

impl TmdbClient {
    pub fn new_proxy(base_url: impl Into<String>) -> Result<Self, ProviderError> {
        let base_url = base_url.into().trim().trim_end_matches('/').to_string();
        let parsed = url::Url::parse(&base_url).map_err(|_| {
            ProviderError::Unavailable("TMDB proxy URL is invalid".into())
        })?;
        if parsed.scheme() != "https"
            || parsed.host_str().is_none()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(ProviderError::Unavailable(
                "TMDB proxy must be an HTTPS base URL without query or fragment".into(),
            ));
        }
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|error| ProviderError::Network(error.to_string()))?;
        Ok(Self { client, base_url })
    }

    pub async fn details(
        &self,
        id: u64,
        media_type: MediaType,
    ) -> Result<TmdbDetails, ProviderError> {
        let kind = match media_type {
            MediaType::Movie => "movie",
            MediaType::Series => "tv",
        };
        self.client
            .get(format!("{}/3/{kind}/{id}", self.base_url))
            .query(&[("append_to_response", "external_ids")])
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .error_for_status()
            .map_err(|e| ProviderError::Unavailable(e.to_string()))?
            .json()
            .await
            .map_err(|e| ProviderError::Parsing(e.to_string()))
    }

    pub async fn search(
        &self,
        title: &str,
        year: Option<&str>,
        media_type: MediaType,
    ) -> Result<Vec<TmdbMatch>, ProviderError> {
        let endpoint = match media_type {
            MediaType::Movie => "search/movie",
            MediaType::Series => "search/tv",
        };
        let mut request = self
            .client
            .get(format!("{}/3/{endpoint}", self.base_url))
            .query(&[("query", title)]);
        if let Some(year) = year.map(str::trim).filter(|value| value.len() == 4) {
            let key = match media_type {
                MediaType::Movie => "year",
                MediaType::Series => "first_air_date_year",
            };
            request = request.query(&[(key, year)]);
        }
        let response = request
            .send()
            .await
            .map_err(|error| ProviderError::Network(error.to_string()))?
            .error_for_status()
            .map_err(|error| ProviderError::Unavailable(error.to_string()))?;
        let body: SearchResponse = response
            .json()
            .await
            .map_err(|error| ProviderError::Parsing(error.to_string()))?;
        Ok(body.results)
    }

    /// Returns only an exact, type-safe match. Multiple exact matches are
    /// treated as ambiguous rather than choosing an arbitrary result.
    pub async fn match_title(
        &self,
        title: &str,
        year: Option<&str>,
        media_type: MediaType,
    ) -> Result<TmdbMatch, ProviderError> {
        let results = self.search(title, year, media_type).await?;
        let mut matches = results
            .into_iter()
            .filter(|item| item.matches(title, year, media_type));
        let first = matches.next().ok_or(ProviderError::NotFound)?;
        if matches.next().is_some() {
            return Err(ProviderError::Unavailable(
                "TMDB returned multiple exact matches; refusing an ambiguous lookup".into(),
            ));
        }
        Ok(first)
    }
}

fn normalize_title(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> TmdbMatch {
        TmdbMatch {
            id: 123,
            title: Some("Mission Cross".into()),
            name: None,
            original_title: None,
            original_name: None,
            release_date: Some("2024-08-07".into()),
            first_air_date: None,
            media_type: Some("movie".into()),
            poster_path: None,
        }
    }

    #[test]
    fn proxy_url_requires_https_and_a_host() {
        assert!(TmdbClient::new_proxy("http://localhost:8787").is_err());
        assert!(TmdbClient::new_proxy("not-a-url").is_err());
        assert!(TmdbClient::new_proxy("https://example.workers.dev").is_ok());
    }

    #[test]
    fn accepts_exact_title_and_year() {
        assert!(sample().matches("mission-cross", Some("2024"), MediaType::Movie));
    }

    #[test]
    fn rejects_wrong_year_or_media_type() {
        assert!(!sample().matches("Mission Cross", Some("2023"), MediaType::Movie));
        assert!(!sample().matches("Mission Cross", Some("2024"), MediaType::Series));
    }

    #[test]
    fn rejects_similar_but_not_identical_titles() {
        assert!(!sample().matches("Mission Cross 2", Some("2024"), MediaType::Movie));
    }
}
