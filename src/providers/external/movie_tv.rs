//! Dispatcher for implemented TMDB-backed movie/TV extractors.
use super::{
    ajax_catalog::{hdtoday_client, sflix_client},
    flixhqz::FlixHqzClient,
    hdbox::HdBoxClient,
    tmdb::TmdbClient,
    vidcore::VidCoreClient,
    videasy::VideasyClient,
    multiembed::MultiEmbedClient,
    ExternalProvider, ResolvedExternalSource,
};
use crate::providers::models::{MediaType, ProviderError};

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
            ProviderError::Unavailable("configure a TMDB API key in MovieBox settings to use these providers".into())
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
        match provider {
            ExternalProvider::Videasy => self.videasy.resolve(matched.id, media_type, season, episode).await,
            ExternalProvider::MultiEmbed => self.multiembed.resolve(matched.id, media_type, season, episode).await,
            ExternalProvider::HdBox => self.hdbox.resolve(clean_title, media_type, season, episode).await,
            ExternalProvider::FlixHqz => self.flixhqz.resolve(matched.id).await,
            ExternalProvider::HdToday => self.hdtoday.resolve(clean_title, media_type, season, episode).await,
            ExternalProvider::SFlix => self.sflix.resolve(clean_title, media_type, season, episode).await,
            ExternalProvider::VidCore => self.vidcore.resolve(matched.id, media_type, season, episode).await,
            ExternalProvider::HiAnime | ExternalProvider::Miruro => unreachable!("anime rejected above"),
        }
    }
}
