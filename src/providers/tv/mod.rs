pub mod models;
pub mod parser;

pub use models::Channel;
pub use parser::M3UParser;

/// Public, community-maintained IPTV playlists used to seed Live TV on first launch.
/// Individual streams remain subject to broadcaster availability and regional rights.
pub const DEFAULT_PLAYLISTS: &[&str] = &[
    "https://iptv-org.github.io/iptv/countries/bd.m3u",
    "https://iptv-org.github.io/iptv/regions/sas.m3u",
];

#[cfg(test)]
mod tests {
    use super::DEFAULT_PLAYLISTS;

    #[test]
    fn default_playlists_use_public_iptv_org_sources() {
        assert!(!DEFAULT_PLAYLISTS.is_empty());
        assert!(DEFAULT_PLAYLISTS.iter().all(|url| {
            url.starts_with("https://iptv-org.github.io/iptv/")
                && url.ends_with(".m3u")
        }));
    }
}
