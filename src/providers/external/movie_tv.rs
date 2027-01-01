//! TMDB catalog adapter shared by the seven movie/TV source providers.
use super::{
    ExternalProvider, ResolvedExternalSource,
    ajax_catalog::{hdtoday_client, sflix_client},
    flixhqz::FlixHqzClient,
    hdbox::HdBoxClient,
    multiembed::MultiEmbedClient,
    tmdb::TmdbClient,
    vidcore::VidCoreClient,
    videasy::VideasyClient,
};
use crate::providers::{
    Provider, ProviderCapabilities, ReleaseProvider,
    models::{
        CatalogItem, Episode, MediaDetails, MediaType, ProviderError, ProviderKind,
        ProviderMediaId, Release, Season,
    },
};

#[derive(Debug, Clone)]
pub struct MovieTvExtractors {
    tmdb: TmdbClient,
    hdbox: HdBoxClient,
    flixhqz: FlixHqzClient,
    vidcore: VidCoreClient,
    hdtoday: super::ajax_catalog::AjaxCatalogClient,
    sflix: super::ajax_catalog::AjaxCatalogClient,
    videasy: VideasyClient,
    multiembed: MultiEmbedClient,
}

impl MovieTvExtractors {
    pub fn from_config(config: &crate::config::Config) -> Result<Self, ProviderError> {
        let key = config.tmdb_api_key.as_deref().ok_or_else(|| {
            ProviderError::Unavailable(
                "configure a TMDB API key in MovieBox settings to use these providers".into(),
            )
        })?;
        Self::new(key.to_string())
    }
    pub fn new(tmdb_api_key: impl Into<String>) -> Result<Self, ProviderError> {
        Ok(Self {
            tmdb: TmdbClient::new(tmdb_api_key)?,
            hdbox: HdBoxClient::new(),
            flixhqz: FlixHqzClient::new(),
            vidcore: VidCoreClient::new(),
            hdtoday: hdtoday_client(),
            sflix: sflix_client(),
            videasy: VideasyClient::new(),
            multiembed: MultiEmbedClient::new(),
        })
    }
    pub async fn resolve(
        &self,
        provider: ExternalProvider,
        title: &str,
        year: Option<&str>,
        media_type: MediaType,
        season: Option<usize>,
        episode: Option<usize>,
    ) -> Result<Vec<ResolvedExternalSource>, ProviderError> {
        if provider.is_anime() {
            return Err(ProviderError::Unavailable(
                "anime providers use their own catalog and episode identifiers".into(),
            ));
        }
        let matched = self.tmdb.match_title(title, year, media_type).await?;
        let clean_title = matched.display_title().ok_or(ProviderError::NotFound)?;
        self.resolve_by_id(
            provider,
            matched.id,
            clean_title,
            media_type,
            season,
            episode,
        )
        .await
    }

    pub async fn resolve_by_id(
        &self,
        provider: ExternalProvider,
        tmdb_id: u64,
        clean_title: &str,
        media_type: MediaType,
        season: Option<usize>,
        episode: Option<usize>,
    ) -> Result<Vec<ResolvedExternalSource>, ProviderError> {
        if provider.is_anime() {
            return Err(ProviderError::Unavailable(
                "anime providers use their own catalog and episode identifiers".into(),
            ));
        }
        match provider {
            ExternalProvider::Videasy => {
                self.videasy
                    .resolve(&self.tmdb, tmdb_id, media_type, season, episode)
                    .await
            }
            ExternalProvider::HdBox => {
                self.hdbox
                    .resolve(clean_title, media_type, season, episode)
                    .await
            }
            ExternalProvider::FlixHqz => {
                self.flixhqz
                    .resolve(tmdb_id, media_type, season, episode)
                    .await
            }
            ExternalProvider::HdToday => {
                self.hdtoday
                    .resolve(clean_title, media_type, season, episode)
                    .await
            }
            ExternalProvider::SFlix => {
                self.sflix
                    .resolve(clean_title, media_type, season, episode)
                    .await
            }
            ExternalProvider::MultiEmbed => {
                self.multiembed
                    .resolve(tmdb_id, media_type, season, episode)
                    .await
            }
            ExternalProvider::VidCore => {
                self.vidcore
                    .resolve(tmdb_id, media_type, season, episode)
                    .await
            }
            ExternalProvider::HiAnime | ExternalProvider::Miruro => {
                unreachable!("anime provider rejected above")
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct MovieTvProvider {
    kind: ProviderKind,
    extractor: ExternalProvider,
    sources: std::sync::Arc<MovieTvExtractors>,
}
impl MovieTvProvider {
    pub fn with_sources(
        kind: ProviderKind,
        extractor: ExternalProvider,
        sources: std::sync::Arc<MovieTvExtractors>,
    ) -> Self {
        Self {
            kind,
            extractor,
            sources,
        }
    }
    fn parse_id(&self, id: &str) -> Result<(u64, MediaType), ProviderError> {
        let (kind, value) = id.trim().split_once(':').ok_or(ProviderError::NotFound)?;
        let media_type = match kind {
            "movie" => MediaType::Movie,
            "tv" => MediaType::Series,
            _ => return Err(ProviderError::NotFound),
        };
        Ok((
            value.parse::<u64>().map_err(|_| ProviderError::NotFound)?,
            media_type,
        ))
    }
}
impl Provider for MovieTvProvider {
    fn id(&self) -> ProviderKind {
        self.kind
    }
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    async fn search(&self, query: &str, _page: usize) -> Result<Vec<CatalogItem>, ProviderError> {
        let mut results = Vec::new();
        for media_type in [MediaType::Movie, MediaType::Series] {
            let entries = self.sources.tmdb.search(query, None, media_type).await?;
            for entry in entries {
                let Some(title) = entry.display_title() else {
                    continue;
                };
                let year = entry.release_year().map(str::to_string);
                let poster_url = entry
                    .poster_path
                    .as_deref()
                    .map(|path| format!("https://image.tmdb.org/t/p/w500{path}"));
                results.push(CatalogItem {
                    id: ProviderMediaId {
                        provider: self.kind,
                        value: format!(
                            "{}:{}",
                            if media_type == MediaType::Movie {
                                "movie"
                            } else {
                                "tv"
                            },
                            entry.id
                        ),
                    },
                    title: title.to_string(),
                    media_type,
                    year,
                    poster_url,
                    season_count: None,
                });
            }
        }
        Ok(results)
    }
    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError> {
        let (tmdb_id, media_type) = self.parse_id(id)?;
        let detail = self.sources.tmdb.details(tmdb_id, media_type).await?;
        let title = detail
            .display_title()
            .ok_or(ProviderError::NotFound)?
            .to_string();
        let seasons = if media_type == MediaType::Series {
            detail
                .seasons
                .iter()
                .filter(|s| s.season_number > 0)
                .map(|s| Season {
                    number: s.season_number,
                    episodes: (1..=s.episode_count.unwrap_or(0))
                        .map(|number| Episode {
                            season: s.season_number,
                            number,
                            title: Some(format!("Episode {number}")),
                            overview: None,
                        })
                        .collect(),
                })
                .collect()
        } else {
            Vec::new()
        };
        let poster_url = detail.poster_url();
        Ok(MediaDetails {
            id: ProviderMediaId {
                provider: self.kind,
                value: id.to_string(),
            },
            title,
            media_type,
            year: detail.year(),
            description: detail.overview,
            tagline: None,
            imdb_rating: None,
            director: None,
            stars: None,
            prints: None,
            audios: None,
            poster_url,
            duration: None,
            genres: detail.genres.into_iter().map(|g| g.name).collect(),
            seasons,
            dubs: Vec::new(),
        })
    }
}
impl ReleaseProvider for MovieTvProvider {
    async fn episode_streams(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, ProviderError> {
        let details = self.details(id).await?;
        let (tmdb_id, _) = self.parse_id(id)?;
        let is_series = details.media_type == MediaType::Series;
        let season_arg = is_series.then_some(season);
        let episode_arg = is_series.then_some(episode);
        let sources = self
            .sources
            .resolve_by_id(
                self.extractor,
                tmdb_id,
                &details.title,
                details.media_type,
                season_arg,
                episode_arg,
            )
            .await?;
        let mut groups: Vec<(Option<String>, Vec<crate::providers::models::SourceMirror>)> =
            Vec::new();
        for source in sources {
            let quality = source_quality(&source.label);
            let mirror = source.into_mirror();
            if let Some((_, mirrors)) = groups
                .iter_mut()
                .find(|(existing, _)| existing.as_ref() == quality.as_ref())
            {
                mirrors.push(mirror);
            } else {
                groups.push((quality, vec![mirror]));
            }
        }
        if groups.is_empty() {
            return Err(ProviderError::NotFound);
        }
        let filename = if is_series {
            format!("{} - S{:02}E{:02}", details.title, season, episode)
        } else {
            details.title.clone()
        };
        Ok(groups
            .into_iter()
            .map(|(quality, mirrors)| Release {
                provider: self.kind,
                filename: filename.clone(),
                quality: Some(quality.unwrap_or_else(|| "Auto".into())),
                codec: None,
                language: None,
                size_bytes: None,
                season: is_series.then_some(season),
                episode: is_series.then_some(episode),
                mirrors,
                resource_id: None,
            })
            .collect())
    }
}

fn source_quality(label: &str) -> Option<String> {
    let lower = label.to_ascii_lowercase();
    for (digits, quality) in [
        ("2160", "2160p"),
        ("1440", "1440p"),
        ("1080", "1080p"),
        ("720", "720p"),
        ("576", "576p"),
        ("480", "480p"),
        ("360", "360p"),
    ] {
        if lower.contains(quality) || lower.contains(digits) {
            return Some(quality.to_string());
        }
    }
    None
}
