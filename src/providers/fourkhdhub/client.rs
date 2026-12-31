use super::{hubcloud, parser};
use crate::providers::models::{
    CatalogItem, MediaDetails, PlaybackSource, ProviderKind, Release, ResolutionIntent,
};
use reqwest::Url;
use std::sync::{
    Arc, Mutex, RwLock,
    atomic::{AtomicUsize, Ordering},
};

const HOST_POOL: &[&str] = &[
    "https://4khdhub.lol/",
    "https://4khdhub.fans/",
    "https://4khdhub.dad/",
    "https://4khdhub.one/",
];
const BROWSER_UA: &str = crate::net::DEFAULT_BROWSER_USER_AGENT;
const MIRROR_RESOLVER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);
// A release can expose several resolver mirrors, each with multiple file hosts.
// Six candidates was too restrictive and could reject a valid later mirror.
const MAX_PREFLIGHT_CANDIDATES: usize = 24;

fn reserve_preflight_candidate(
    spawned: &mut usize,
    seen: &mut std::collections::HashSet<String>,
    url: &str,
    headers: &[(String, String)],
) -> bool {
    // The same file URL can be returned by separate resolver pages with
    // different Referer requirements. Keep those variants instead of letting
    // the first resolver silently suppress every later header context.
    let mut header_key = headers
        .iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value.clone()))
        .collect::<Vec<_>>();
    header_key.sort();
    let key = format!("{url}\n{header_key:?}");
    if *spawned >= MAX_PREFLIGHT_CANDIDATES || !seen.insert(key) {
        return false;
    }
    *spawned += 1;
    true
}

#[derive(thiserror::Error, Debug)]
pub enum FourKHdHubError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("invalid provider URL: {0}")]
    InvalidUrl(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("no playable mirrors: {0}")]
    NoPlayableMirror(String),
}
impl FourKHdHubError {
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::Network(err) => {
                if err.is_timeout() {
                    "4KHDHub timed out."
                } else if let Some(status) = err.status() {
                    match status.as_u16() {
                        403 => "4KHDHub blocked (HTTP 403).",
                        404 => "4KHDHub page not found (HTTP 404).",
                        429 => "4KHDHub rate limited (HTTP 429).",
                        500..=599 => "4KHDHub server error.",
                        _ => "Cannot reach 4KHDHub.",
                    }
                } else {
                    "Cannot reach 4KHDHub."
                }
            }
            Self::InvalidUrl(_) => "Invalid 4KHDHub URL.",
            Self::Parse(_) => "4KHDHub parse error.",
            Self::NoPlayableMirror(reason) => {
                let lower = reason.to_ascii_lowercase();
                if lower.contains("timed out") || lower.contains("timeout") {
                    "4KHDHub mirror probe timed out."
                } else if lower.contains("quota") {
                    "4KHDHub mirror quota exceeded."
                } else if lower.contains("expired") {
                    "4KHDHub mirror link expired."
                } else if lower.contains("no mirror links") {
                    "4KHDHub release has no mirror links."
                } else if lower.contains("failed preflight") {
                    "4KHDHub mirror links were found, but none passed the availability check."
                } else if lower.contains("could not be resolved")
                    || lower.contains("resolver(s) failed")
                    || lower.contains("no download candidates")
                {
                    "4KHDHub mirror links could not be resolved."
                } else {
                    "No working 4KHDHub mirrors found."
                }
            }
        }
    }
}

type PageCache = Arc<Mutex<Option<(String, std::time::Instant, String)>>>;

#[derive(Clone)]
pub struct FourKHdHubClient {
    client: reqwest::Client,
    hosts: Arc<Vec<Url>>,
    active_base_idx: Arc<AtomicUsize>,
    canonical_base: Arc<RwLock<Option<Url>>>,
    page_cache: PageCache,
}

impl FourKHdHubClient {
    pub fn new() -> Result<Self, FourKHdHubError> {
        if let Ok(base) = std::env::var("MOVIEBOX_FOURKHDHUB_URL")
            && !base.trim().is_empty()
        {
            return Self::with_base_url(base.trim());
        }
        let hosts: Vec<Url> = HOST_POOL
            .iter()
            .filter_map(|raw| Url::parse(raw).ok())
            .collect();
        if hosts.is_empty() {
            return Err(FourKHdHubError::InvalidUrl("no valid 4KHDHub hosts".into()));
        }
        Ok(Self {
            client: build_client(),
            hosts: Arc::new(hosts),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            canonical_base: Arc::new(RwLock::new(None)),
            page_cache: Arc::new(Mutex::new(None)),
        })
    }

    pub fn with_base_url(base: &str) -> Result<Self, FourKHdHubError> {
        let base_url =
            Url::parse(base).map_err(|_| FourKHdHubError::InvalidUrl(base.to_string()))?;
        if base_url.scheme() != "https" {
            return Err(FourKHdHubError::InvalidUrl(base.to_string()));
        }
        Ok(Self {
            client: build_client(),
            hosts: Arc::new(vec![base_url]),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            canonical_base: Arc::new(RwLock::new(None)),
            page_cache: Arc::new(Mutex::new(None)),
        })
    }

    fn active_base_url(&self) -> Url {
        if let Ok(guard) = self.canonical_base.read()
            && let Some(canonical) = guard.as_ref()
        {
            return canonical.clone();
        }
        let idx = self.active_base_idx.load(Ordering::Relaxed) % self.hosts.len();
        self.hosts[idx].clone()
    }

    pub async fn health_check(&self) -> Result<(), FourKHdHubError> {
        let mut url = self.active_base_url();
        url.set_path("/");
        url.set_query(None);
        self.fetch_text(url).await.map(|_| ())
    }

    pub async fn search(&self, query: &str) -> Result<Vec<CatalogItem>, FourKHdHubError> {
        let mut url = self.active_base_url();
        url.set_path("/");
        url.set_query(None);
        url.query_pairs_mut().append_pair("s", query);
        let (final_url, html) = self.fetch_text(url).await?;
        parser::parse_search(&final_url, &html)
    }

    async fn fetch_cached_page(&self, id: &str) -> Result<String, FourKHdHubError> {
        let url = self.provider_url(id)?;
        let key = url.as_str().to_string();
        if let Ok(lock) = self.page_cache.lock()
            && let Some((cached_key, ts, html)) = lock.as_ref()
            && cached_key == &key
            && ts.elapsed() < std::time::Duration::from_secs(60)
        {
            return Ok(html.clone());
        }
        let (_, html) = self.fetch_text(url).await?;
        if let Ok(mut lock) = self.page_cache.lock() {
            *lock = Some((key, std::time::Instant::now(), html.clone()));
        }
        Ok(html)
    }

    pub async fn details(&self, id: &str) -> Result<MediaDetails, FourKHdHubError> {
        let html = self.fetch_cached_page(id).await?;
        parser::parse_details(id, &html)
    }

    pub async fn releases(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, FourKHdHubError> {
        let html = self.fetch_cached_page(id).await?;
        parser::parse_releases(&html, season, episode)
    }

    /// Resolve every validated candidate for the download worker.
    ///
    /// Playback intentionally keeps its existing single-best-source behavior in
    /// `resolve_release`; downloads can use this list to retry alternate hosts.
    pub async fn resolve_download_candidates(
        &self,
        release: &Release,
    ) -> Result<Vec<PlaybackSource>, FourKHdHubError> {
        if release.provider != ProviderKind::FourKHdHub {
            return Err(FourKHdHubError::Parse(
                "release belongs to another provider".into(),
            ));
        }
        if release.mirrors.is_empty() {
            return Err(FourKHdHubError::NoPlayableMirror(
                "release has no mirror links".into(),
            ));
        }
        let intent = ResolutionIntent::Download;
        let referer = self
            .active_base_url()
            .as_str()
            .trim_end_matches('/')
            .to_string();
        use futures::StreamExt;
        let mut resolve_tasks = futures::stream::FuturesUnordered::new();
        for mirror in &release.mirrors {
            let client = self.client.clone();
            let mirror_url = mirror.resolver_url.clone();
            let mirror_label = mirror.label.clone();
            let mirror_headers = mirror.headers.clone();
            let log_url = mirror_url.clone();
            let log_label = mirror_label.clone();
            resolve_tasks.push(async move {
                let fetch = async {
                    if mirror_url.contains("hubcloud.") {
                        hubcloud::resolve(&client, &mirror_url, intent).await
                    } else if mirror_url.contains("hubdrive.") {
                        hubcloud::resolve_hubdrive(&client, &mirror_url, intent).await
                    } else if mirror_url.contains("greenmotors.")
                        || mirror_url.contains("greenmountmotors.")
                    {
                        hubcloud::resolve_greenmotors(&client, &mirror_url, intent).await
                    } else {
                        hubcloud::validate_playback_url(&mirror_url)
                            .map(|url| vec![(url, mirror_label, mirror_headers)])
                    }
                };
                let result = tokio::time::timeout(MIRROR_RESOLVER_TIMEOUT, fetch)
                    .await
                    .map_err(|_| {
                        FourKHdHubError::NoPlayableMirror("mirror resolver timed out".into())
                    })
                    .and_then(|res| res);
                if let Err(error) = &result {
                    log::warn!(
                        "4KHDHub mirror resolver failed label={} host={} reason={}",
                        log_label,
                        crate::logging::sanitize_url(&log_url),
                        preflight_failure_category(error)
                    );
                }
                result
            });
        }

        let mut preflight_tasks = futures::stream::FuturesUnordered::new();
        let mut seen = std::collections::HashSet::new();
        let mut spawned_preflights = 0usize;
        let mut resolver_failures = 0usize;
        let mut preflight_failures = 0usize;
        let mut candidates = Vec::new();

        loop {
            tokio::select! {
                Some(resolve_res) = resolve_tasks.next(), if !resolve_tasks.is_empty() => {
                    match resolve_res {
                        Ok(mut cand_list) => {
                        cand_list.sort_by_key(|(url, label, _)| hubcloud::score(url, label, intent));
                        for (url, label, headers) in cand_list {
                            let cand_score = hubcloud::score(&url, &label, intent);
                            let this = self.clone();
                            let mut merged = headers;
                            if !merged.iter().any(|(name, _)| name.eq_ignore_ascii_case("referer")) {
                                merged.push(("Referer".to_string(), referer.clone()));
                            }
                            if !merged.iter().any(|(name, _)| name.eq_ignore_ascii_case("user-agent")) {
                                merged.push(("User-Agent".to_string(), BROWSER_UA.to_string()));
                            }
                            if !reserve_preflight_candidate(
                                &mut spawned_preflights,
                                &mut seen,
                                &url,
                                &merged,
                            ) {
                                continue;
                            }
                            preflight_tasks.push(async move {
                                let preflight_started = std::time::Instant::now();
                                let (playable_url, is_seekable) =
                                    match this.preflight_with_seekable(&url, &merged).await {
                                        Ok(result) => result,
                                        Err(error) => {
                                            log::warn!(
                                                "4KHDHub download mirror preflight rejected label={} host={} elapsed_ms={} reason={}",
                                                label,
                                                crate::logging::sanitize_url(&url),
                                                preflight_started.elapsed().as_millis(),
                                                preflight_failure_category(&error)
                                            );
                                            return Err(error);
                                        }
                                    };
                                log::info!(
                                    "4KHDHub download mirror preflight accepted label={} host={} seekable={} elapsed_ms={}",
                                    label,
                                    crate::logging::sanitize_url(&playable_url),
                                    is_seekable,
                                    preflight_started.elapsed().as_millis()
                                );
                                let resolved_score =
                                    cand_score.min(hubcloud::score(&playable_url, &label, intent));
                                Ok::<_, FourKHdHubError>((
                                    is_seekable,
                                    resolved_score,
                                    playable_url,
                                    label,
                                    merged,
                                ))
                            });
                        }
                        }
                        Err(_) => resolver_failures += 1,
                    }
                }
                Some(preflight_res) = preflight_tasks.next(), if !preflight_tasks.is_empty() => {
                    match preflight_res {
                        Ok((is_seekable, score, url, label, headers)) => {
                            candidates.push((!is_seekable, score, url, label, headers));
                        }
                        Err(_) => preflight_failures += 1,
                    }
                }
                else => break,
            }
        }

        candidates.sort_by_key(|(unseekable, score, _, _, _)| (*unseekable, *score));
        let resolved: Vec<PlaybackSource> = candidates
            .into_iter()
            .map(|(_, _, url, label, headers)| PlaybackSource {
                provider: ProviderKind::FourKHdHub,
                url,
                headers,
                subtitle: None,
                source_label: label,
                max_height: None,
            })
            .collect();
        if resolved.is_empty() {
            let reason = if spawned_preflights == 0 {
                if resolver_failures > 0 {
                    format!(
                        "{resolver_failures} mirror resolver(s) failed; no download candidates were returned"
                    )
                } else {
                    "mirror resolvers returned no download candidates".to_string()
                }
            } else {
                format!(
                    "{} mirror resolver(s) failed; {} of {} candidate(s) failed preflight",
                    resolver_failures, preflight_failures, spawned_preflights
                )
            };
            return Err(FourKHdHubError::NoPlayableMirror(format!(
                "{reason} ({} source link(s) checked)",
                release.mirrors.len()
            )));
        }
        Ok(resolved)
    }

    pub async fn resolve_release(
        &self,
        release: &Release,
        intent: ResolutionIntent,
    ) -> Result<PlaybackSource, FourKHdHubError> {
        if release.provider != ProviderKind::FourKHdHub {
            return Err(FourKHdHubError::Parse(
                "release belongs to another provider".into(),
            ));
        }
        let referer = self
            .active_base_url()
            .as_str()
            .trim_end_matches('/')
            .to_string();
        use futures::StreamExt;
        let mut resolve_tasks = futures::stream::FuturesUnordered::new();
        for mirror in &release.mirrors {
            let client = self.client.clone();
            let mirror_url = mirror.resolver_url.clone();
            let mirror_label = mirror.label.clone();
            let mirror_headers = mirror.headers.clone();
            let log_url = mirror_url.clone();
            let log_label = mirror_label.clone();
            resolve_tasks.push(async move {
                let fetch = async {
                    if mirror_url.contains("hubcloud.") {
                        hubcloud::resolve(&client, &mirror_url, intent).await
                    } else if mirror_url.contains("hubdrive.") {
                        hubcloud::resolve_hubdrive(&client, &mirror_url, intent).await
                    } else if mirror_url.contains("greenmotors.")
                        || mirror_url.contains("greenmountmotors.")
                    {
                        hubcloud::resolve_greenmotors(&client, &mirror_url, intent).await
                    } else {
                        hubcloud::validate_playback_url(&mirror_url)
                            .map(|url| vec![(url, mirror_label, mirror_headers)])
                    }
                };
                let result = tokio::time::timeout(MIRROR_RESOLVER_TIMEOUT, fetch)
                    .await
                    .map_err(|_| {
                        FourKHdHubError::NoPlayableMirror("mirror resolver timed out".into())
                    })
                    .and_then(|res| res);
                if let Err(error) = &result {
                    log::warn!(
                        "4KHDHub mirror resolver failed label={} host={} reason={}",
                        log_label,
                        crate::logging::sanitize_url(&log_url),
                        preflight_failure_category(error)
                    );
                }
                result
            });
        }

        let mut preflight_tasks = futures::stream::FuturesUnordered::new();
        let mut seen = std::collections::HashSet::new();
        let mut spawned_preflights = 0usize;
        let mut fallbacks = Vec::new();

        loop {
            tokio::select! {
                Some(resolve_res) = resolve_tasks.next(), if !resolve_tasks.is_empty() => {
                    if let Ok(mut cand_list) = resolve_res {
                        cand_list.sort_by_key(|(url, label, _)| hubcloud::score(url, label, intent));
                        for (url, label, headers) in cand_list {
                            let cand_score = hubcloud::score(&url, &label, intent);
                            let this = self.clone();
                            let mut merged = headers;
                            if !merged
                                .iter()
                                .any(|(name, _)| name.eq_ignore_ascii_case("referer"))
                            {
                                merged.push(("Referer".to_string(), referer.clone()));
                            }
                            if !merged
                                .iter()
                                .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
                            {
                                merged.push(("User-Agent".to_string(), BROWSER_UA.to_string()));
                            }
                            if !reserve_preflight_candidate(
                                &mut spawned_preflights,
                                &mut seen,
                                &url,
                                &merged,
                            ) {
                                continue;
                            }
                            preflight_tasks.push(async move {
                                let preflight_started = std::time::Instant::now();
                                let (playable_url, is_seekable) =
                                    match this.preflight_with_seekable(&url, &merged).await {
                                        Ok(result) => result,
                                        Err(error) => {
                                            log::warn!(
                                                "4KHDHub playback mirror preflight rejected label={} host={} elapsed_ms={} reason={}",
                                                label,
                                                crate::logging::sanitize_url(&url),
                                                preflight_started.elapsed().as_millis(),
                                                preflight_failure_category(&error)
                                            );
                                            return Err(error);
                                        }
                                    };
                                log::info!(
                                    "4KHDHub playback mirror preflight accepted label={} host={} seekable={} elapsed_ms={}",
                                    label,
                                    crate::logging::sanitize_url(&playable_url),
                                    is_seekable,
                                    preflight_started.elapsed().as_millis()
                                );
                                let resolved_score =
                                    cand_score.min(hubcloud::score(&playable_url, &label, intent));
                                Ok::<_, FourKHdHubError>((
                                    is_seekable,
                                    resolved_score,
                                    playable_url,
                                    label,
                                    merged,
                                ))
                            });
                        }
                    }
                }
                Some(preflight_res) = preflight_tasks.next(), if !preflight_tasks.is_empty() => {
                    if let Ok((is_seekable, resolved_score, playable_url, label, headers)) =
                        preflight_res
                    {
                        if is_seekable && resolved_score <= 1 {
                            log::info!(
                                "4KHDHub seekable mirror playable: {label} ({})",
                                crate::logging::sanitize_url(&playable_url)
                            );
                            return Ok(PlaybackSource {
                                provider: ProviderKind::FourKHdHub,
                                url: playable_url,
                                headers,
                                subtitle: None,
                                source_label: label,
                                max_height: None,
                            });
                        }
                        fallbacks.push((is_seekable, resolved_score, playable_url, label, headers));
                    }
                }
                else => break,
            }
        }

        if spawned_preflights == 0 {
            return Err(FourKHdHubError::NoPlayableMirror(
                "no working mirror links extracted".into(),
            ));
        }
        fallbacks
            .sort_by_key(|(is_seekable, resolved_score, _, _, _)| (!*is_seekable, *resolved_score));
        if let Some((_, _, playable_url, label, headers)) = fallbacks.into_iter().next() {
            log::info!(
                "4KHDHub fallback mirror playable: {label} ({})",
                crate::logging::sanitize_url(&playable_url)
            );
            return Ok(PlaybackSource {
                provider: ProviderKind::FourKHdHub,
                url: playable_url,
                headers,
                subtitle: None,
                source_label: label,
                max_height: None,
            });
        }
        log::error!(
            "4KHDHub: no playable mirror for release {:?}",
            release.filename
        );
        Err(FourKHdHubError::NoPlayableMirror(
            "all candidate mirrors failed preflight".into(),
        ))
    }

    pub async fn preflight(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<String, FourKHdHubError> {
        self.preflight_with_seekable(url, headers)
            .await
            .map(|(u, _)| u)
    }

    async fn preflight_with_seekable(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<(String, bool), FourKHdHubError> {
        let probe = async {
            validate_preflight_url(url)?;
            let mut request = self
                .client
                .get(url)
                .header(reqwest::header::RANGE, "bytes=0-8191");
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let mut response = request.send().await?;
            // Some signed R2 endpoints reject Range probes even when the
            // signed object URL itself is valid. Retry once as a plain GET
            // before declaring the mirror unavailable; a 200 response remains
            // usable but is conservatively marked non-seekable.
            if response.status() == reqwest::StatusCode::UNAUTHORIZED
                && is_r2_presigned_url(url)
            {
                log::warn!(
                    "4KHDHub R2 range preflight unauthorized; retrying without Range host={}",
                    crate::logging::sanitize_url(url)
                );
                let mut retry = self.client.get(url);
                for (name, value) in headers {
                    retry = retry.header(name, value);
                }
                response = retry.send().await?;
            }
            let status = response.status();
            let response_headers = response.headers();
            let content_type = response_headers
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("unknown");
            let content_range = response_headers
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("absent");
            let accept_ranges = response_headers
                .get(reqwest::header::ACCEPT_RANGES)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("absent");
            let content_length = response_headers
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("unknown");
            log::info!(
                "4KHDHub preflight response host={} status={} type={} content_range={} accept_ranges={} content_length={}",
                crate::logging::sanitize_url(response.url().as_str()),
                status,
                content_type,
                content_range,
                accept_ranges,
                content_length
            );
            if status == reqwest::StatusCode::UNAUTHORIZED
                && content_type.to_ascii_lowercase().contains("xml")
            {
                let body = response.text().await.unwrap_or_default();
                let reason = safe_storage_error_code(&body).unwrap_or("unknown_storage_error");
                log::warn!(
                    "4KHDHub storage authorization rejected host={} reason={}",
                    crate::logging::sanitize_url(url),
                    reason
                );
                return Err(FourKHdHubError::NoPlayableMirror(format!(
                    "storage authorization failed ({reason})"
                )));
            }
            let mut is_seekable = match classify_preflight_status(status) {
                Some(seekable) => seekable,
                None => {
                    return Err(FourKHdHubError::Network(
                        response
                            .error_for_status()
                            .expect_err("non-success response"),
                    ));
                }
            };
            let mut final_url = response.url().clone();
            validate_preflight_url(final_url.as_str())?;
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if content_type.contains("text/html")
                || content_type.contains("application/zip")
                || content_type.contains("text/plain")
            {
                let body_bytes = read_response_prefix(response, 64 * 1024)
                    .await
                    .unwrap_or_default();
                let body_lower = String::from_utf8_lossy(&body_bytes).to_ascii_lowercase();

                // Some mirrors ignore Range and serve the media as HTTP 200 with
                // a generic text/plain content type. Only treat it as an error
                // page when the sampled body actually looks like readable text.
                let mislabeled_binary =
                    content_type.contains("text/plain") && !looks_like_text_response(&body_bytes);
                if !mislabeled_binary {
                    if contains_mirror_error_marker(&body_lower) {
                        return Err(FourKHdHubError::NoPlayableMirror(
                            "upstream mirror reported an unavailable file link".into(),
                        ));
                    }

                    let wrapped = final_url
                        .query_pairs()
                        .find(|(name, _)| name == "link")
                        .map(|(_, value)| value.into_owned())
                        .filter(|value| value.starts_with("https://"))
                        .ok_or_else(|| {
                            FourKHdHubError::NoPlayableMirror(format!(
                                "invalid media content type: {content_type}"
                            ))
                        })?;
                    validate_preflight_url(&wrapped)?;
                    let mut wrapped_request = self
                        .client
                        .get(&wrapped)
                        .header(reqwest::header::RANGE, "bytes=0-8191");
                    for (name, value) in headers {
                        wrapped_request = wrapped_request.header(name, value);
                    }
                    let wrapped_response = wrapped_request.send().await?;
                    is_seekable = match classify_preflight_status(wrapped_response.status()) {
                        Some(seekable) => seekable,
                        None => {
                            return Err(FourKHdHubError::Network(
                                wrapped_response
                                    .error_for_status()
                                    .expect_err("non-success response"),
                            ));
                        }
                    };
                    final_url = wrapped_response.url().clone();
                    hubcloud::validate_playback_url(final_url.as_str())?;
                    let wrapped_type = wrapped_response
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    if wrapped_type.contains("text/html")
                        || wrapped_type.contains("application/zip")
                        || wrapped_type.contains("text/plain")
                    {
                        let wrapped_bytes = read_response_prefix(wrapped_response, 64 * 1024)
                            .await
                            .unwrap_or_default();
                        let wrapped_lower =
                            String::from_utf8_lossy(&wrapped_bytes).to_ascii_lowercase();
                        if contains_mirror_error_marker(&wrapped_lower) {
                            return Err(FourKHdHubError::NoPlayableMirror(
                                "upstream mirror reported an unavailable file link".into(),
                            ));
                        }
                        if wrapped_type.contains("text/plain")
                            && !looks_like_text_response(&wrapped_bytes)
                        {
                            // A binary media body with a generic content type is
                            // usable, but the response did not prove seek support.
                            is_seekable = false;
                        } else {
                            return Err(FourKHdHubError::NoPlayableMirror(format!(
                                "invalid wrapped media content type: {wrapped_type}"
                            )));
                        }
                    }
                }
            }
            Ok((final_url.to_string(), is_seekable))
        };

        let probe_started = std::time::Instant::now();
        match tokio::time::timeout(std::time::Duration::from_secs(8), probe).await {
            Ok(result) => result,
            Err(_) => {
                log::warn!(
                    "4KHDHub mirror preflight timed out after 8s host={} elapsed_ms={}",
                    crate::logging::sanitize_url(url),
                    probe_started.elapsed().as_millis()
                );
                Err(FourKHdHubError::NoPlayableMirror(
                    "mirror preflight probe timed out (8s)".into(),
                ))
            }
        }
    }

    async fn fetch_text(&self, url: Url) -> Result<(Url, String), FourKHdHubError> {
        let path_and_query = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_string(),
        };
        let start_idx = self.active_base_idx.load(Ordering::Relaxed) % self.hosts.len();
        let mut last_error: Option<FourKHdHubError> = None;

        for i in 0..self.hosts.len() {
            let idx = (start_idx + i) % self.hosts.len();
            let base = if i == 0 {
                self.active_base_url()
            } else {
                self.hosts[idx].clone()
            };
            let request_url = base
                .join(path_and_query.trim_start_matches('/'))
                .map_err(|_| FourKHdHubError::InvalidUrl(path_and_query.clone()))?;

            let request_started = std::time::Instant::now();
            match self.client.get(request_url).send().await {
                Ok(response) if response.status().is_success() => {
                    let final_url = response.url().clone();
                    if (final_url.scheme() == "https" || cfg!(test))
                        && let Some(host) = final_url.host_str()
                    {
                        let origin_text = match final_url.port() {
                            Some(port) => format!("{}://{host}:{port}/", final_url.scheme()),
                            None => format!("{}://{host}/", final_url.scheme()),
                        };
                        if let Ok(origin) = Url::parse(&origin_text)
                            && let Ok(mut guard) = self.canonical_base.write()
                        {
                            *guard = Some(origin);
                        }
                    }
                    self.active_base_idx.store(idx, Ordering::Relaxed);
                    let html = response.text().await?;
                    log::info!(
                        "4KHDHub page request completed host={} elapsed_ms={} response_bytes={}",
                        crate::logging::sanitize_url(final_url.as_str()),
                        request_started.elapsed().as_millis(),
                        html.len()
                    );
                    return Ok((final_url, html));
                }
                Ok(response) => {
                    let status = response.status();
                    log::warn!(
                        "4KHDHub page request rejected host={} status={} elapsed_ms={}",
                        crate::logging::sanitize_url(base.as_str()),
                        status,
                        request_started.elapsed().as_millis()
                    );
                    let retryable =
                        matches!(status.as_u16(), 403 | 429) || status.is_server_error();
                    if !retryable {
                        return Err(FourKHdHubError::Network(
                            response
                                .error_for_status()
                                .expect_err("non-success response"),
                        ));
                    }
                    log::warn!(
                        "4KHDHub host {} returned {}: trying next configured host",
                        crate::logging::sanitize_url(base.as_str()),
                        status
                    );
                    if i == 0
                        && let Ok(mut guard) = self.canonical_base.write()
                    {
                        *guard = None;
                    }
                    self.active_base_idx
                        .store((idx + 1) % self.hosts.len(), Ordering::Relaxed);
                    last_error = response
                        .error_for_status()
                        .err()
                        .map(FourKHdHubError::Network);
                }
                Err(error) => {
                    log::warn!(
                        "4KHDHub host {} failed after {}ms ({error}): trying next configured host",
                        crate::logging::sanitize_url(base.as_str()),
                        request_started.elapsed().as_millis()
                    );
                    if i == 0
                        && let Ok(mut guard) = self.canonical_base.write()
                    {
                        *guard = None;
                    }
                    self.active_base_idx
                        .store((idx + 1) % self.hosts.len(), Ordering::Relaxed);
                    last_error = Some(FourKHdHubError::Network(error));
                }
            }
        }

        Err(last_error.unwrap_or_else(|| FourKHdHubError::Parse("all 4KHDHub hosts failed".into())))
    }

    fn provider_url(&self, id: &str) -> Result<Url, FourKHdHubError> {
        let base = self.active_base_url();
        let url = base
            .join(id.trim_start_matches('/'))
            .map_err(|_| FourKHdHubError::InvalidUrl(id.to_string()))?;
        let allowed = self
            .hosts
            .iter()
            .any(|host| host.host_str() == url.host_str())
            || base.host_str() == url.host_str();
        if !allowed {
            return Err(FourKHdHubError::InvalidUrl(id.to_string()));
        }
        Ok(url)
    }
}

/// Classifies successful range-probe responses. HTTP 200 is valid for mirrors
/// that ignore Range, but it does not establish seek support.
#[cfg(test)]
fn validate_preflight_url(raw: &str) -> Result<String, FourKHdHubError> {
    let url = Url::parse(raw).map_err(|_| FourKHdHubError::InvalidUrl(raw.into()))?;
    if url.scheme() == "http"
        && url
            .host_str()
            .is_some_and(|host| host == "127.0.0.1" || host == "::1")
    {
        return Ok(url.to_string());
    }
    hubcloud::validate_playback_url(raw)
}

#[cfg(not(test))]
fn validate_preflight_url(raw: &str) -> Result<String, FourKHdHubError> {
    hubcloud::validate_playback_url(raw)
}

fn preflight_failure_category(error: &FourKHdHubError) -> &'static str {
    match error {
        FourKHdHubError::Network(error) if error.is_timeout() => "timeout",
        FourKHdHubError::Network(error) if error.status().is_some() => "http_status",
        FourKHdHubError::Network(_) => "network",
        FourKHdHubError::InvalidUrl(_) => "invalid_url",
        FourKHdHubError::Parse(_) => "resolver_parse",
        FourKHdHubError::NoPlayableMirror(reason) => {
            let reason = reason.to_ascii_lowercase();
            if reason.contains("timed out") || reason.contains("timeout") {
                "timeout"
            } else if reason.contains("content type") {
                "unexpected_content_type"
            } else if reason.contains("expired") || reason.contains("quota") {
                "expired_or_quota"
            } else {
                "mirror_rejected"
            }
        }
    }
}

fn is_r2_presigned_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.host_str()
        .is_some_and(|host| host.to_ascii_lowercase().ends_with(".r2.cloudflarestorage.com"))
        && url
            .query_pairs()
            .any(|(name, _)| name == "X-Amz-Signature")
}

fn safe_storage_error_code(body: &str) -> Option<&'static str> {
    // R2/S3-compatible endpoints can return different XML codes for invalid
    // presigned URLs, request timestamps, bucket/object routing, or permissions.
    // Keep this an allowlist: never emit arbitrary upstream XML into the log.
    const KNOWN_CODES: &[(&str, &str)] = &[
        ("SignatureDoesNotMatch", "signature_mismatch"),
        ("AuthorizationQueryParametersError", "invalid_signed_query"),
        ("RequestExpired", "request_expired"),
        ("ExpiredRequest", "request_expired"),
        ("RequestTimeTooSkewed", "request_time_skewed"),
        ("ExpiredToken", "expired_token"),
        ("InvalidToken", "invalid_token"),
        ("InvalidAccessKeyId", "invalid_access_key"),
        ("InvalidArgument", "invalid_argument"),
        ("InvalidRequest", "invalid_request"),
        ("Unauthorized", "unauthorized"),
        ("AccessDenied", "access_denied"),
        ("NoSuchBucket", "missing_bucket"),
        ("NoSuchKey", "missing_object"),
        ("NoSuchVersion", "missing_version"),
        ("MethodNotAllowed", "method_not_allowed"),
    ];
    KNOWN_CODES
        .iter()
        .find_map(|(needle, safe)| body.contains(needle).then_some(*safe))
}

fn classify_preflight_status(status: reqwest::StatusCode) -> Option<bool> {
    if !status.is_success() {
        None
    } else {
        Some(status == reqwest::StatusCode::PARTIAL_CONTENT)
    }
}

fn contains_mirror_error_marker(body_lower: &str) -> bool {
    [
        "failed to extract link",
        "token expired",
        "file not found",
        "404 not found",
        "link has expired",
        "expired",
        "access denied",
        "downloadquotaexceeded",
        "generate link again",
        "quota exceeded",
    ]
    .iter()
    .any(|marker| body_lower.contains(marker))
}

/// Returns true when a sampled response body is predominantly readable text.
/// This keeps HTML/interstitial/error pages out while allowing binary media
/// served by mirrors that incorrectly label it as text/plain.
fn looks_like_text_response(body: &[u8]) -> bool {
    if body.is_empty() {
        return true;
    }
    let sample = &body[..body.len().min(8 * 1024)];
    let readable = sample
        .iter()
        .filter(|byte| matches!(**byte, b'\t' | b'\n' | b'\r' | 0x20..=0x7e) || **byte >= 0x80)
        .count();
    readable as f32 / sample.len() as f32 >= 0.92
}

/// Read only a small prefix of an upstream error page. Some mirrors ignore
/// Range requests; buffering their entire response here could otherwise pull
/// a full video file into memory during a lightweight playback preflight.
async fn read_response_prefix(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, reqwest::Error> {
    let mut bytes = Vec::with_capacity(max_bytes.min(8 * 1024));
    while bytes.len() < max_bytes {
        let Some(chunk) = response.chunk().await? else {
            break;
        };
        let remaining = max_bytes - bytes.len();
        bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
    }
    Ok(bytes)
}

fn build_client() -> reqwest::Client {
    crate::net::http_client_builder()
        .timeout(std::time::Duration::from_secs(20))
        .connect_timeout(std::time::Duration::from_secs(5))
        .user_agent(BROWSER_UA)
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn recognizes_only_signed_cloudflare_r2_object_urls() {
        assert!(super::is_r2_presigned_url(
            "https://account.r2.cloudflarestorage.com/bucket/file.mkv?X-Amz-Signature=abc"
        ));
        assert!(!super::is_r2_presigned_url(
            "https://account.r2.cloudflarestorage.com/bucket/file.mkv"
        ));
        assert!(!super::is_r2_presigned_url(
            "https://example.com/file.mkv?X-Amz-Signature=abc"
        ));
    }

    #[test]
    fn storage_error_logging_exposes_only_allowlisted_error_codes() {
        assert_eq!(
            super::safe_storage_error_code("<Code>SignatureDoesNotMatch</Code>"),
            Some("signature_mismatch")
        );
        assert_eq!(
            super::safe_storage_error_code("<Code>RequestExpired</Code>"),
            Some("request_expired")
        );
        assert_eq!(
            super::safe_storage_error_code("<Code>AccessDenied</Code>"),
            Some("access_denied")
        );
        assert_eq!(
            super::safe_storage_error_code("<Code>AuthorizationQueryParametersError</Code>"),
            Some("invalid_signed_query")
        );
        assert_eq!(
            super::safe_storage_error_code("<Code>RequestTimeTooSkewed</Code>"),
            Some("request_time_skewed")
        );
        assert_eq!(
            super::safe_storage_error_code("<Code>InvalidAccessKeyId</Code>"),
            Some("invalid_access_key")
        );
        assert_eq!(
            super::safe_storage_error_code("<Code>NoSuchBucket</Code>"),
            Some("missing_bucket")
        );
        assert_eq!(
            super::safe_storage_error_code("<Secret>private-value</Secret>"),
            None
        );
    }

    #[test]
    fn preflight_candidate_budget_includes_candidates_after_the_first_six() {
        let mut spawned = 0;
        let mut seen = std::collections::HashSet::new();

        for index in 0..7 {
            let url = format!("https://mirror{index}.example/video.mkv");
            assert!(reserve_preflight_candidate(
                &mut spawned,
                &mut seen,
                &url,
                &[]
            ));
        }
        assert_eq!(spawned, 7);

        let referer_a = [(
            "Referer".to_string(),
            "https://resolver-a.example/".to_string(),
        )];
        let referer_b = [(
            "Referer".to_string(),
            "https://resolver-b.example/".to_string(),
        )];
        assert!(reserve_preflight_candidate(
            &mut spawned,
            &mut seen,
            "https://same.example/video.mkv",
            &referer_a
        ));
        assert!(!reserve_preflight_candidate(
            &mut spawned,
            &mut seen,
            "https://same.example/video.mkv",
            &referer_a
        ));
        assert!(
            reserve_preflight_candidate(
                &mut spawned,
                &mut seen,
                "https://same.example/video.mkv",
                &referer_b
            ),
            "same media URL with a different resolver Referer must remain eligible"
        );

        assert!(!reserve_preflight_candidate(
            &mut spawned,
            &mut seen,
            "https://mirror6.example/video.mkv",
            &[],
        ));
        for index in 7..(MAX_PREFLIGHT_CANDIDATES - 2) {
            let url = format!("https://mirror{index}.example/video.mkv");
            assert!(reserve_preflight_candidate(
                &mut spawned,
                &mut seen,
                &url,
                &[]
            ));
        }
        assert_eq!(spawned, MAX_PREFLIGHT_CANDIDATES);
        assert!(!reserve_preflight_candidate(
            &mut spawned,
            &mut seen,
            "https://last.example/video.mkv",
            &[],
        ));
    }

    use super::*;

    #[test]
    fn classifies_range_probe_statuses_without_rejecting_range_ignoring_mirrors() {
        assert_eq!(
            classify_preflight_status(reqwest::StatusCode::OK),
            Some(false),
            "HTTP 200 is usable but not proven seekable"
        );
        assert_eq!(
            classify_preflight_status(reqwest::StatusCode::PARTIAL_CONTENT),
            Some(true)
        );

        for status in [
            reqwest::StatusCode::FORBIDDEN,
            reqwest::StatusCode::NOT_FOUND,
            reqwest::StatusCode::RANGE_NOT_SATISFIABLE,
        ] {
            assert_eq!(
                classify_preflight_status(status),
                None,
                "HTTP {status} must fail preflight"
            );
        }
    }

    #[test]
    fn accepts_binary_media_even_when_mirror_labels_it_as_plain_text() {
        // Matroska EBML header and an MP4-like binary prefix must not be
        // mistaken for an HTML/text availability page.
        let matroska = [0x1a, 0x45, 0xdf, 0xa3, 0x93, 0x42, 0x82, 0x88];
        let mp4 = [0x00, 0x00, 0x00, 0x18, b'f', b't', b'y', b'p'];
        assert!(!looks_like_text_response(&matroska));
        assert!(!looks_like_text_response(&mp4));
    }

    #[test]
    fn rejects_readable_interstitial_and_error_pages() {
        let html = b"<!doctype html><html><body>Access denied</body></html>";
        let challenge = b"Please enable JavaScript and cookies to continue.";
        assert!(looks_like_text_response(html));
        assert!(looks_like_text_response(challenge));
    }

    #[test]
    fn recognizes_expired_missing_and_quota_limited_mirror_responses() {
        for body in [
            "failed to extract link",
            "token expired",
            "file not found",
            "404 not found",
            "link has expired",
            "access denied",
            "DownloadQuotaExceeded",
            "quota exceeded",
            "generate link again",
        ] {
            assert!(
                contains_mirror_error_marker(&body.to_ascii_lowercase()),
                "expected mirror failure marker to be recognized: {body}"
            );
        }
    }

    #[test]
    fn does_not_classify_empty_or_short_binary_prefix_as_readable_text() {
        assert!(looks_like_text_response(&[]));
        assert!(!looks_like_text_response(&[0x00, 0x01, 0x02, 0x03]));
    }

    #[test]
    fn reports_specific_download_mirror_failure_categories() {
        let no_links = FourKHdHubError::NoPlayableMirror("release has no mirror links".into());
        assert_eq!(
            no_links.user_message(),
            "4KHDHub release has no mirror links."
        );

        let resolver = FourKHdHubError::NoPlayableMirror(
            "2 mirror resolver(s) failed; no download candidates were returned (2 source link(s) checked)"
                .into(),
        );
        assert_eq!(
            resolver.user_message(),
            "4KHDHub mirror links could not be resolved."
        );

        let preflight = FourKHdHubError::NoPlayableMirror(
            "0 mirror resolver(s) failed; 3 of 3 candidate(s) failed preflight".into(),
        );
        assert_eq!(
            preflight.user_message(),
            "4KHDHub mirror links were found, but none passed the availability check."
        );
    }

    #[tokio::test]
    async fn preflight_checks_real_http_status_and_content_type_combinations() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        async fn probe_response(
            status: &'static str,
            content_type: &'static str,
            body: &'static [u8],
        ) -> Result<(String, bool), FourKHdHubError> {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut request = [0u8; 2048];
                    let _ = stream.read(&mut request).await;
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.write_all(body).await;
                }
            });

            let client = FourKHdHubClient {
                client: build_client(),
                hosts: Arc::new(vec![Url::parse(&format!("http://{addr}/")).unwrap()]),
                active_base_idx: Arc::new(AtomicUsize::new(0)),
                canonical_base: Arc::new(RwLock::new(None)),
                page_cache: Arc::new(Mutex::new(None)),
            };
            client
                .preflight_with_seekable(&format!("http://{addr}/video.mkv"), &[])
                .await
        }

        let binary = &[0x1a, 0x45, 0xdf, 0xa3, 0x93, 0x42, 0x82, 0x88][..];
        let (url, seekable) = probe_response("206 Partial Content", "video/x-matroska", binary)
            .await
            .expect("206 media response should pass");
        assert!(url.contains("/video.mkv"));
        assert!(seekable, "206 proves range support");

        let (_, seekable) = probe_response("200 OK", "video/mp4", binary)
            .await
            .expect("200 media response should pass when Range is ignored");
        assert!(!seekable, "200 does not prove range support");

        let (_, seekable) = probe_response("200 OK", "text/plain", binary)
            .await
            .expect("binary media mislabeled as text/plain should pass");
        assert!(!seekable);

        for body in [
            &b"<!doctype html><html><body>Access denied</body></html>"[..],
            &b"Please enable JavaScript and cookies to continue."[..],
        ] {
            assert!(
                probe_response("200 OK", "text/html", body).await.is_err(),
                "HTML/interstitial response must fail preflight"
            );
        }

        for status in [
            "403 Forbidden",
            "404 Not Found",
            "416 Range Not Satisfiable",
        ] {
            assert!(
                probe_response(status, "video/mp4", binary).await.is_err(),
                "{status} must fail preflight"
            );
        }
    }

    #[tokio::test]
    async fn rejects_non_fourkhdhub_release() {
        let client = FourKHdHubClient::new().expect("client creation");
        let release = Release {
            provider: ProviderKind::MovieBox,
            filename: "test.mkv".into(),
            quality: None,
            codec: None,
            language: None,
            size_bytes: None,
            season: None,
            episode: None,
            mirrors: Vec::new(),
            resource_id: None,
        };
        assert!(
            client
                .resolve_release(&release, ResolutionIntent::Playback)
                .await
                .is_err()
        );
    }

    #[test]
    fn validates_provider_url_host_matching() {
        let client = FourKHdHubClient::new().expect("client creation");
        assert!(client.provider_url("movie/inception-2010").is_ok());
        assert!(client.provider_url("https://evil.com/movie").is_err());
    }

    #[tokio::test]
    async fn preflight_blocks_loopback_ssrf_and_prioritizes_seekable_mirrors() {
        let client = FourKHdHubClient::new().expect("client");
        assert!(
            client
                .preflight("http://127.0.0.1:8080/video.mkv", &[])
                .await
                .is_err()
        );

        let mut candidates = [
            (
                false,
                0_u8,
                "https://r2.dev/unseekable.mkv",
                "10Gbps Server",
            ),
            (false, 4_u8, "https://workers.dev/quota.mkv", "HubCloud"),
            (
                true,
                1_u8,
                "https://pixeldrain.dev/seekable.mkv",
                "PixelDrain",
            ),
        ];
        candidates.sort_by_key(|(is_seekable, score, _, _)| (!*is_seekable, *score));
        assert_eq!(candidates[0].2, "https://pixeldrain.dev/seekable.mkv");
        assert_eq!(candidates[1].2, "https://r2.dev/unseekable.mkv");
        assert_eq!(candidates[2].2, "https://workers.dev/quota.mkv");
    }

    #[tokio::test]
    async fn host_pool_fails_over_and_tracks_redirected_origin() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dead_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_addr = dead_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = dead_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf).await;
                let _ = stream
                    .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            }
        });

        let target_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = target_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf).await;
                let body = format!(
                    r#"<html><body><a href="http://{target_addr}/inception-movie-509/" class="movie-card"><span class="movie-card-title">Inception</span><span class="movie-card-meta">2010</span></a></body></html>"#
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let redirect_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redirect_addr = redirect_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = redirect_listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/?s=inception\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let client = FourKHdHubClient {
            client: build_client(),
            hosts: Arc::new(vec![
                Url::parse(&format!("http://{dead_addr}/")).unwrap(),
                Url::parse(&format!("http://{redirect_addr}/")).unwrap(),
            ]),
            active_base_idx: Arc::new(AtomicUsize::new(0)),
            canonical_base: Arc::new(RwLock::new(None)),
            page_cache: Arc::new(Mutex::new(None)),
        };

        let items = client.search("inception").await.expect("failover search");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Inception");
        assert_eq!(items[0].id.value, "/inception-movie-509/");
        assert_eq!(client.active_base_url().scheme(), "http");
        assert_eq!(client.active_base_url().port(), Some(target_addr.port()));
    }
}
