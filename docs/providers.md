# Streaming Providers

MovieBox-TUI searches and streams media across multiple independent providers.

## Available Providers

| Provider | Description |
| :--- | :--- |
| **MovieBox** | Primary streaming catalog with multi-language audio, seasons, and subtitles. |
| **4KHDHub** | High-bitrate 4K UHD and 1080p releases with fast CDN mirrors. |
| **Dramachi** | Asian dramas and series catalog. |
| **Videasy** | Movie and TV source resolver with multiple embedded source backends. |
| **HdBox** | Movie and TV catalogue backed by the MovieBox / WeFeed playback service. |
| **FlixHQz** | Movie and TV source resolver. |
| **HDToday** | Movie and TV catalogue with AJAX-based episode and server resolution. |
| **SFlix** | Movie and TV catalogue with AJAX-based episode and server resolution. |
| **MultiEmbed** | Movie and TV streams resolved through the 2Embed / XPS player chain. |
| **VidCore** | Movie and TV source API with multiple server groups. |
| **HiAnime** | Anime catalogue and episode streams. |
| **Miruro** | Anime catalogue with multiple providers, language tracks, and stream mirrors. |
| **CircleFTP** | High-speed local BDIX mirror (Bangladesh ISPs). |
| **DhakaFlix** | Local BDIX media indexer (Bangladesh ISPs). |
| **Addons** | Community Stremio HTTP addons (Cinemeta catalog and streams). |

## Third-Party Movie and TV Providers

The seven additional movie/TV providers (**Videasy, HdBox, FlixHQz, HDToday, SFlix, MultiEmbed, and VidCore**) use TMDB to search for titles and match the selected movie or series before resolving provider streams. Configure a TMDB API key in **Settings → General → TMDB API Key** to use them. You can also provide the key through the `TMDB_API_KEY` environment variable.

The two anime providers (**HiAnime** and **Miruro**) use their own anime catalogues and do not require a TMDB key.

Provider toggles are off by default. Enable the providers you want from the provider selection menu after configuring any required key. Playback and downloads retain provider-specific request headers such as Referer, Origin, and cookies where the source requires them. Actual availability depends on the upstream provider and its current endpoints.

## Switching Providers

- **Cycle Provider**: Press **`Ctrl+P`** on the home screen to switch to the next provider.
- **Provider Menu**: Click the provider badge in the search bar (or press `Enter` on it) to open the provider selection menu.
- **Enable / Disable Providers**: Open `/settings` → **Content Modes** → **Streaming Sources** to toggle providers on or off.

## BDIX Network Detection

If you are connected through a Bangladeshi ISP supporting BDIX:
- MovieBox-TUI automatically tests local BDIX mirrors on startup and enables them if reachable.
- You can manually re-test your connection anytime via `/settings` → **Maintenance** → **Re-check BDIX Network**.

## Provider Architecture (For Developers)

All providers implement a shared Rust trait in `src/providers/`:

```rust
pub trait Provider: Send + Sync {
    fn id(&self) -> ProviderKind;
    fn capabilities(&self) -> ProviderCapabilities;
    async fn search(&self, query: &str, page: usize) -> Result<Vec<CatalogItem>, ProviderError>;
    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError>;
}
```

New providers implement `Provider` (and optionally `ReleaseProvider` for multi-mirror streams), then register in `src/service.rs`. Responses are automatically cached as MessagePack envelopes.

### MovieBox CDN Manifest & Failover Resolution

MovieBox CDN stream entries parse signed `CloudFront-Policy` and `Edge-Cache-Cookie` tokens to find stream roots. The manifest resolver accepts only `/dash/` resources. Unhosted legacy `/hls/` cookie targets are dropped to prevent 404 failures during playback or downloads.

When upstream APIs return placeholder deprecation notices, MovieBox-TUI automatically queries the `/resource-position/v2` failover endpoint with scoped episode resolution to recover genuine signed MP4 streams, omitting the DASH Referer to prevent CDN HTTP 429 throttling.
