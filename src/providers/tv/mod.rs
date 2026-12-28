pub mod catalog;
pub mod models;
pub mod parser;

pub use catalog::{country_playlist_url, fetch_countries, TvCountry};
pub use models::Channel;
pub use parser::M3UParser;

/// Public, community-maintained IPTV playlists used to seed Live TV on first launch.
/// The global index covers channels worldwide; regional playlists provide narrower
/// starting points. Individual streams remain subject to broadcaster availability
/// and regional distribution rights.
pub const DEFAULT_PLAYLISTS: &[&str] = &[
    "https://iptv-org.github.io/iptv/index.m3u",
    "https://iptv-org.github.io/iptv/countries/bd.m3u",
    "https://iptv-org.github.io/iptv/regions/sas.m3u",
];

#[cfg(test)]
mod tests {
    use super::DEFAULT_PLAYLISTS;

    #[test]
    fn default_playlists_use_public_iptv_org_sources() {
        assert_eq!(DEFAULT_PLAYLISTS.len(), 3);
        assert!(DEFAULT_PLAYLISTS.iter().all(|url| {
            url.starts_with("https://iptv-org.github.io/iptv/")
                && url.ends_with(".m3u")
        }));
        assert!(DEFAULT_PLAYLISTS.contains(&"https://iptv-org.github.io/iptv/index.m3u"));
    }
}
