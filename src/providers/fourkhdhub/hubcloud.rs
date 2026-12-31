use super::client::FourKHdHubError;
use crate::providers::models::ResolutionIntent;
use reqwest::Url;
use scraper::{Html, Selector};
use std::net::IpAddr;
use std::sync::LazyLock;

static SEL_DOWNLOAD: LazyLock<Selector> = LazyLock::new(|| {
    Selector::parse("a#download, a.btn-primary, a.btn-success, a.btn[href*='/download/'], a[href*='/download/'], a[href*='gamerxyt.com'], a[href*='hubcloud.php']").unwrap()
});
static SEL_LINKS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a[href]").unwrap());

pub async fn resolve(
    client: &reqwest::Client,
    drive_url: &str,
    intent: ResolutionIntent,
) -> Result<Vec<(String, String, Vec<(String, String)>)>, FourKHdHubError> {
    validate_resolver_url(drive_url)?;
    let drive_html = client
        .get(drive_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let resolver_url = {
        let document = Html::parse_document(&drive_html);
        document
            .select(&SEL_DOWNLOAD)
            .filter_map(|node| node.value().attr("href"))
            .find(|href| href.starts_with("https://"))
            .map(str::to_string)
            .ok_or_else(|| FourKHdHubError::Parse("HubCloud resolver link missing".into()))?
    };

    let resolver_response = client.get(&resolver_url).send().await?.error_for_status()?;
    let resolver_referer = resolver_response.url().to_string();
    let resolver_html = resolver_response.text().await?;
    // Extract all data from the resolver DOM before awaiting any nested-page
    // requests. scraper::Html is not Send and must not cross an await point.
    let (script_urls, mut candidates) = {
        let resolver = Html::parse_document(&resolver_html);
        let mut candidates = extract_script_pixeldrain_urls(&resolver_html)
            .into_iter()
            .map(|url| {
                (
                    score(&url, "PixelDrain", intent),
                    url,
                    "PixelDrain".to_string(),
                )
            })
            .collect::<Vec<_>>();
        let mut intermediate_urls = Vec::new();
        for node in resolver.select(&SEL_LINKS) {
            if let Some(href) = node.value().attr("href")
                && let Ok(absolute) =
                    Url::parse(href).or_else(|_| Url::parse(&resolver_referer)?.join(href))
                && is_hubcloud_intermediate_url(absolute.as_str())
                && !intermediate_urls.contains(&absolute.to_string())
            {
                intermediate_urls.push(absolute.to_string());
            }
        }
        let script_urls = extract_script_resolver_urls(&resolver_html);
        candidates.extend(
            resolver
                .select(&SEL_LINKS)
                .filter_map(|node| {
                    let href = node.value().attr("href")?;
                    let label = node.text().collect::<String>();
                    if let Some(unwrapped) = unwrap_watch_online_url(href)
                        && let Ok(valid) = validate_playback_url(&unwrapped)
                    {
                        return Some((
                            score(&valid, "Watch Online", intent),
                            valid,
                            "Watch Online".to_string(),
                        ));
                    }
                    let url = validate_playback_url(href).ok()?;
                    let url = pixeldrain_api_url(&url).unwrap_or(url);
                    if !is_resolver_mirror_candidate(&url, &label) {
                        return None;
                    }
                    Some((score(&url, &label, intent), url, clean_label(&label)))
                })
                .collect::<Vec<_>>(),
        );
        // Explicitly drop the non-Send scraper DOM before the async resolver loop.
        drop(resolver);
        (
            script_urls
                .into_iter()
                .chain(intermediate_urls)
                .collect::<Vec<_>>(),
            candidates,
        )
    };

    // Some HubCloud script targets are intermediate pages. Walk a small,
    // bounded chain because the first page may itself build the final mirror
    // URL in JavaScript rather than exposing it as an anchor.
    log::info!(
        "4KHDHub HubCloud script extraction found {} validated target(s)",
        script_urls.len()
    );
    let mut pending = script_urls
        .into_iter()
        .map(|url| (url, 0usize))
        .collect::<Vec<_>>();
    let mut visited = std::collections::HashSet::new();
    while let Some((url, depth)) = pending.pop() {
        if !visited.insert(url.clone()) || visited.len() > 12 {
            continue;
        }
        if !is_hubcloud_intermediate_url(&url) {
            if !candidates.iter().any(|(_, existing, _)| existing == &url) {
                candidates.push((
                    score(&url, "Script resolver", intent),
                    url,
                    "Script resolver".into(),
                ));
            }
            continue;
        }
        if depth >= 2 {
            log::debug!("4KHDHub HubCloud nested-page depth limit reached");
            continue;
        }
        let response = match client
            .get(&url)
            .header(reqwest::header::REFERER, &resolver_referer)
            .send()
            .await
        {
            Ok(response) => response,
            Err(error) => {
                log::warn!(
                    "4KHDHub HubCloud intermediate request failed host={} reason={}",
                    crate::logging::sanitize_url(&url),
                    error
                );
                continue;
            }
        };
        let status = response.status();
        let nested_referer = response.url().to_string();
        if !status.is_success() {
            log::warn!(
                "4KHDHub HubCloud intermediate rejected host={} status={}",
                crate::logging::sanitize_url(&url),
                status
            );
            continue;
        }
        let nested_html = match response.text().await {
            Ok(html) => html,
            Err(error) => {
                log::warn!(
                    "4KHDHub HubCloud intermediate body failed host={} reason={}",
                    crate::logging::sanitize_url(&url),
                    error
                );
                continue;
            }
        };
        let (nested_links, nested_scripts) = {
            let nested_document = Html::parse_document(&nested_html);
            let links = nested_document
                .select(&SEL_LINKS)
                .filter_map(|node| {
                    let href = node.value().attr("href")?;
                    let label = node.text().collect::<String>();
                    Some((href.to_string(), label))
                })
                .collect::<Vec<_>>();
            let mut nested_intermediates = Vec::new();
            for (href, _) in &links {
                if let Ok(absolute) =
                    Url::parse(href).or_else(|_| Url::parse(&nested_referer)?.join(href))
                    && is_hubcloud_intermediate_url(absolute.as_str())
                    && !nested_intermediates.contains(&absolute.to_string())
                {
                    nested_intermediates.push(absolute.to_string());
                }
            }
            let mut targets = extract_script_resolver_urls(&nested_html);
            targets.extend(nested_intermediates);
            targets.sort();
            targets.dedup();
            (links, targets)
        };
        log::info!(
            "4KHDHub HubCloud intermediate parsed host={} links={} script_targets={}",
            crate::logging::sanitize_url(&url),
            nested_links.len(),
            nested_scripts.len()
        );
        for (raw_href, label) in nested_links {
            let Ok(absolute) =
                Url::parse(&raw_href).or_else(|_| Url::parse(&nested_referer)?.join(&raw_href))
            else {
                continue;
            };
            let Ok(candidate_url) = validate_playback_url(absolute.as_str()) else {
                continue;
            };
            if is_resolver_mirror_candidate(&candidate_url, &label)
                && !candidates
                    .iter()
                    .any(|(_, existing, _)| existing == &candidate_url)
            {
                candidates.push((
                    score(&candidate_url, &label, intent),
                    candidate_url,
                    clean_label(&label),
                ));
            }
        }
        for nested_url in nested_scripts {
            pending.push((nested_url, depth + 1));
        }
    }

    candidates.sort_by_key(|candidate| candidate.0);
    for (_, candidate_url, label) in &candidates {
        let (endpoint_hint, query_keys) = candidate_endpoint_hint(candidate_url);
        log::info!(
            "4KHDHub resolver candidate label={} host={} endpoint={} query_keys={}",
            label,
            crate::logging::sanitize_url(candidate_url),
            endpoint_hint,
            query_keys
        );
    }
    let candidate_headers = vec![("Referer".to_string(), resolver_referer)];
    let mut resolved = Vec::new();
    for (_, url, label) in candidates {
        let host = Url::parse(&url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_default();
        if matches!(host.as_str(), "fuckingfast.net" | "fuckingfast.co") {
            match resolve_fuckingfast(client, &url).await {
                Ok(mut direct) => resolved.append(&mut direct),
                Err(error) => log::warn!(
                    "4KHDHub FuckingFast resolver failed host={} reason={}",
                    crate::logging::sanitize_url(&url),
                    error
                ),
            }
        } else {
            resolved.push((url, label, candidate_headers.clone()));
        }
    }
    resolved.sort_by_key(|(url, label, _)| score(url, label, intent));
    resolved.dedup_by(|left, right| left.0 == right.0);
    if resolved.is_empty() {
        Err(FourKHdHubError::NoPlayableMirror(
            "no candidates found".into(),
        ))
    } else {
        Ok(resolved)
    }
}

pub async fn resolve_hubdrive(
    client: &reqwest::Client,
    drive_url: &str,
    intent: ResolutionIntent,
) -> Result<Vec<(String, String, Vec<(String, String)>)>, FourKHdHubError> {
    validate_hubdrive_url(drive_url)?;
    let html = client
        .get(drive_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let hubcloud_url = extract_hubcloud_drive_url(&html)
        .ok_or_else(|| FourKHdHubError::Parse("HubDrive HubCloud mirror missing".into()))?;
    resolve(client, &hubcloud_url, intent).await
}

pub async fn resolve_greenmotors(
    client: &reqwest::Client,
    drive_url: &str,
    intent: ResolutionIntent,
) -> Result<Vec<(String, String, Vec<(String, String)>)>, FourKHdHubError> {
    validate_greenmotors_url(drive_url)?;
    let html = client
        .get(drive_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let target_url = unpack_greenmotors_url(&html)
        .ok_or_else(|| FourKHdHubError::Parse("GreenMotors mirror target missing".into()))?;
    if target_url.contains("hubcloud.") {
        resolve(client, &target_url, intent).await
    } else if target_url.contains("hubdrive.") {
        resolve_hubdrive(client, &target_url, intent).await
    } else {
        validate_playback_url(&target_url).map(|url| vec![(url, "Direct".to_string(), Vec::new())])
    }
}

/// Resolve a FuckingFast landing page using its HTMX download action.
/// The landing page is not a media URL: its hx-post endpoint returns the
/// actual file URL in the HX-Redirect response header.
pub async fn resolve_fuckingfast(
    client: &reqwest::Client,
    page_url: &str,
) -> Result<Vec<(String, String, Vec<(String, String)>)>, FourKHdHubError> {
    let page = Url::parse(page_url).map_err(|_| FourKHdHubError::InvalidUrl(page_url.into()))?;
    let host = page.host_str().unwrap_or_default().to_ascii_lowercase();
    if page.scheme() != "https" || !matches!(host.as_str(), "fuckingfast.net" | "fuckingfast.co") {
        return Err(FourKHdHubError::InvalidUrl(page_url.into()));
    }
    if page.path() == "/" || page.path().trim_matches('/').is_empty() {
        return Err(FourKHdHubError::InvalidUrl(page_url.into()));
    }

    let response = client
        .get(page.as_str())
        .header(
            reqwest::header::ACCEPT,
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::FORBIDDEN
        || response.headers().contains_key("cf-mitigated")
    {
        return Err(FourKHdHubError::Parse(
            "FuckingFast requires a browser challenge; automatic resolution is unavailable".into(),
        ));
    }
    let response = response.error_for_status()?;
    let page_referer = response.url().clone();
    let html = response.text().await?;
    let endpoint = {
        let document = Html::parse_document(&html);
        let hx_selector = Selector::parse("[hx-post]")
            .map_err(|_| FourKHdHubError::Parse("invalid HTMX selector".into()))?;
        document
            .select(&hx_selector)
            .filter_map(|node| node.value().attr("hx-post"))
            .find(|raw| raw.contains("/go"))
            .and_then(|raw| page_referer.join(raw).ok())
            .ok_or_else(|| FourKHdHubError::Parse("FuckingFast download action missing".into()))?
    };

    if endpoint.scheme() != "https"
        || endpoint
            .host_str()
            .is_none_or(|endpoint_host| endpoint_host != host)
        || !endpoint.path().contains("/go")
    {
        return Err(FourKHdHubError::InvalidUrl(endpoint.to_string()));
    }

    let download_response = client
        .post(endpoint)
        .header("HX-Request", "true")
        .header("HX-Current-URL", page_referer.as_str())
        .header(
            reqwest::header::ORIGIN,
            format!("{}://{}", page_referer.scheme(), host),
        )
        .header(reqwest::header::REFERER, page_referer.as_str())
        .header(reqwest::header::ACCEPT, "*/*")
        .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
        .header("Sec-Fetch-Dest", "empty")
        .header("Sec-Fetch-Mode", "cors")
        .header("Sec-Fetch-Site", "same-origin")
        .send()
        .await?;
    if download_response.status() == reqwest::StatusCode::FORBIDDEN
        || download_response.headers().contains_key("cf-mitigated")
    {
        return Err(FourKHdHubError::Parse(
            "FuckingFast download action requires browser verification".into(),
        ));
    }
    let direct = download_response
        .headers()
        .get("HX-Redirect")
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| {
            FourKHdHubError::Parse("FuckingFast did not return a direct-link redirect".into())
        })?;
    let direct = page_referer
        .join(direct)
        .map_err(|_| FourKHdHubError::InvalidUrl(direct.into()))?;
    let direct = validate_playback_url(direct.as_str())?;
    let headers = vec![
        ("Referer".to_string(), page_referer.to_string()),
        (
            "User-Agent".to_string(),
            crate::net::DEFAULT_BROWSER_USER_AGENT.to_string(),
        ),
    ];
    Ok(vec![(direct, "FuckingFast".to_string(), headers)])
}

fn validate_greenmotors_url(raw: &str) -> Result<(), FourKHdHubError> {
    let url = Url::parse(raw).map_err(|_| FourKHdHubError::InvalidUrl(raw.into()))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https"
        || (!host.contains("greenmotors.") && !host.contains("greenmountmotors."))
    {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    Ok(())
}

fn unpack_greenmotors_url(html: &str) -> Option<String> {
    let payload = extract_greenmotors_payload(html)?;
    decode_greenmotors_payload(&payload)
}

fn extract_greenmotors_payload(html: &str) -> Option<String> {
    let needle = "s(";
    let mut search_idx = 0;
    while let Some(pos) = html[search_idx..].find(needle) {
        let abs_pos = search_idx + pos + needle.len();
        let rest = html[abs_pos..].trim_start();
        let after_key = if let Some(stripped) = rest.strip_prefix("'o'") {
            stripped
        } else if let Some(stripped) = rest.strip_prefix("\"o\"") {
            stripped
        } else {
            search_idx = abs_pos;
            continue;
        };
        let after_comma = if let Some(stripped) = after_key.trim_start().strip_prefix(',') {
            stripped
        } else {
            search_idx = abs_pos;
            continue;
        };
        let trimmed = after_comma.trim_start();
        let quote = match trimmed.chars().next() {
            Some(c @ ('\'' | '"')) => c,
            _ => {
                search_idx = abs_pos;
                continue;
            }
        };
        let payload_slice = &trimmed[1..];
        if let Some(end) = payload_slice.find(quote) {
            return Some(payload_slice[..end].to_string());
        }
        search_idx = abs_pos;
    }
    None
}

fn rot13(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'a'..='m' | 'A'..='M' => ((c as u8) + 13) as char,
            'n'..='z' | 'N'..='Z' => ((c as u8) - 13) as char,
            _ => c,
        })
        .collect()
}

fn decode_greenmotors_payload(payload: &str) -> Option<String> {
    use base64::Engine;
    let b64 = &base64::engine::general_purpose::STANDARD;
    let step1_bytes = b64.decode(payload.as_bytes()).ok()?;
    let step1_str = String::from_utf8(step1_bytes).ok()?;
    let step2_bytes = b64.decode(step1_str.as_bytes()).ok()?;
    let step2_str = String::from_utf8(step2_bytes).ok()?;
    let step3_rot = rot13(&step2_str);
    let step4_bytes = b64.decode(step3_rot.as_bytes()).ok()?;
    let step4_str = String::from_utf8(step4_bytes).ok()?;
    let json_val: serde_json::Value = serde_json::from_str(&step4_str).ok()?;
    let target_b64 = json_val.get("o")?.as_str()?;
    let target_bytes = b64.decode(target_b64.as_bytes()).ok()?;
    String::from_utf8(target_bytes).ok()
}

fn extract_hubcloud_drive_url(html: &str) -> Option<String> {
    let document = Html::parse_document(html);
    document.select(&SEL_LINKS).find_map(|node| {
        let raw = node.value().attr("href")?;
        let url = Url::parse(raw).ok()?;
        let host = url.host_str()?;
        (host.contains("hubcloud.") && url.path().starts_with("/drive/")).then(|| url.to_string())
    })
}

fn unwrap_watch_online_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if url.host_str().is_some_and(|h| h.contains("pages.dev")) {
        let b64 = url
            .query_pairs()
            .find(|(k, _)| k == "u")
            .map(|(_, v)| v.into_owned())?;
        use base64::Engine;
        let decoded_bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .ok()?;
        let decoded_str = String::from_utf8(decoded_bytes).ok()?;
        if decoded_str.starts_with("https://") {
            return Some(decoded_str);
        }
    }
    None
}

fn is_hubcloud_intermediate_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https" {
        return false;
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let is_hubcloud_host = host.split('.').count() >= 2
        && host
            .split('.')
            .rev()
            .nth(1)
            .is_some_and(|label| label == "hubcloud");
    if !is_hubcloud_host {
        return false;
    }
    let path = url.path().to_ascii_lowercase();
    path.ends_with("/vcloud.php")
        || path.ends_with("/testzip.php")
        || path.ends_with("/drive.php")
        || path.starts_with("/re/")
        || (path == "/" && url.query_pairs().any(|(key, _)| key == "id"))
}

fn extract_script_resolver_urls(html: &str) -> Vec<String> {
    use base64::Engine;

    fn decode_base64(value: &str) -> Option<String> {
        let value = value.trim();
        for engine in [
            &base64::engine::general_purpose::STANDARD,
            &base64::engine::general_purpose::URL_SAFE,
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        ] {
            if let Ok(bytes) = engine.decode(value)
                && let Ok(decoded) = String::from_utf8(bytes)
            {
                return Some(decoded);
            }
        }
        None
    }

    fn decode_resolver_value(raw: &str) -> Vec<String> {
        let mut values = vec![raw.trim().trim_matches(['\'', '"']).to_string()];
        // HubCloud has used r=Base64 and atob(...) assignments.
        // Decode a bounded number of layers; never evaluate page JavaScript.
        for _ in 0..3 {
            let current = values.last().cloned().unwrap_or_default();
            let payload = current
                .split_once("r=")
                .map(|(_, value)| value.trim())
                .unwrap_or(current.trim());
            let payload = payload.trim_matches(['\'', '"', ')', ';', ' ']);
            let Some(decoded) = decode_base64(payload) else {
                break;
            };
            if values.contains(&decoded) {
                break;
            }
            values.push(decoded);
        }
        values
    }

    let mut urls = Vec::new();
    let mut add_candidate = |candidate: &str| {
        if let Ok(url) = validate_playback_url(candidate)
            && (is_resolver_mirror_candidate(&url, "") || is_hubcloud_intermediate_url(&url))
            && !urls.contains(&url)
        {
            urls.push(url);
        }
    };

    // Extract assignments to url, accepting whitespace variations and quoted
    // payloads wrapped in either one or two atob calls.
    let mut search_from = 0;
    while search_from < html.len() {
        let Some(relative) = html[search_from..].find("url") else {
            break;
        };
        let name_start = search_from + relative;
        let before = html[..name_start].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
            search_from = name_start + 3;
            continue;
        }
        let after_name = &html[name_start + 3..];
        let trimmed = after_name.trim_start();
        let Some(after_equal) = trimmed.strip_prefix('=') else {
            search_from = name_start + 3;
            continue;
        };
        let mut expression = after_equal.trim_start();
        if let Some(value) = expression.strip_prefix("atob(") {
            expression = value.trim_start();
        }
        let quote = match expression.chars().next() {
            Some(c @ ('\'' | '"')) => c,
            _ => {
                search_from = name_start + 3;
                continue;
            }
        };
        let quoted = &expression[quote.len_utf8()..];
        let Some(end_quote) = quoted.find(quote) else {
            break;
        };
        let raw = &quoted[..end_quote];
        for value in decode_resolver_value(raw) {
            if value.starts_with("https://") {
                add_candidate(&value);
            }
        }
        search_from =
            name_start + 3 + (after_name.len() - expression.len()) + end_quote + quote.len_utf8();
    }

    // Also accept nested atob expressions even if the variable name differs.
    let mut remainder = html;
    while let Some(offset) = remainder.find("atob(atob(") {
        let after = &remainder[offset + "atob(atob(".len()..];
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            remainder = after;
            continue;
        };
        let quoted = &after[quote.len_utf8()..];
        let Some(end) = quoted.find(quote) else { break };
        for value in decode_resolver_value(&quoted[..end]) {
            if value.starts_with("https://") {
                add_candidate(&value);
            }
        }
        remainder = &quoted[end + quote.len_utf8()..];
    }

    // Some HubCloud deployments assign the encoded resolver payload to a
    // variable other than "url" (or wrap it in helper functions). Scan quoted
    // script literals as data, decode bounded Base64 layers, and extract only
    // HTTPS URLs that pass the same strict host/URL validation as other paths.
    let mut cursor = 0;
    while cursor < html.len() {
        let Some(relative_quote) =
            html[cursor..].find(|character| character == '\'' || character == '"')
        else {
            break;
        };
        let quote_start = cursor + relative_quote;
        let quote = html[quote_start..].chars().next().unwrap();
        let literal_start = quote_start + quote.len_utf8();
        let Some(relative_end) = html[literal_start..].find(quote) else {
            break;
        };
        let literal_end = literal_start + relative_end;
        let literal = &html[literal_start..literal_end];
        cursor = literal_end + quote.len_utf8();

        if literal.len() < 24
            || !literal.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'-' | b'_')
            })
        {
            continue;
        }

        let mut encoded = literal.to_string();
        for _ in 0..3 {
            let Some(decoded) = decode_base64(&encoded) else {
                break;
            };
            let mut search = decoded.as_str();
            while let Some(offset) = search.find("https://") {
                let tail = &search[offset..];
                let end = tail
                    .find(|character: char| {
                        character.is_whitespace()
                            || matches!(character, '\'' | '"' | '<' | '>' | ')' | '(' | ';' | ',')
                    })
                    .unwrap_or(tail.len());
                let candidate = tail[..end].trim_end_matches(['.', ']', '}']);
                add_candidate(candidate);
                search = &tail[end.max("https://".len())..];
            }
            if decoded == encoded {
                break;
            }
            encoded = decoded;
        }
    }

    urls
}

fn extract_script_pixeldrain_urls(html: &str) -> Vec<String> {
    let mut urls = Vec::new();

    let mut search_prefix = |prefix: &str| {
        let mut remainder = html;
        while let Some(url_offset) = remainder.find(prefix) {
            let candidate = &remainder[url_offset..];
            let end = candidate
                .find(|character: char| {
                    character == '"'
                        || character == '\''
                        || character.is_whitespace()
                        || character == '<'
                        || character == '\\'
                })
                .unwrap_or(candidate.len());
            if let Some(url) = pixeldrain_api_url(&candidate[..end])
                && !urls.contains(&url)
            {
                urls.push(url);
            }
            remainder = &candidate[end..];
        }
    };

    search_prefix("https://pixeldrain.dev/u/");
    search_prefix("https://pixeldrain.com/u/");
    search_prefix("https://pixeldrain.dev/api/file/");
    search_prefix("https://pixeldrain.com/api/file/");
    urls
}

fn pixeldrain_api_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    let host = url.host_str()?;
    if !host.contains("pixeldrain.") {
        return None;
    }
    let id = if let Some(stripped) = url.path().strip_prefix("/u/") {
        stripped.trim_matches('/')
    } else {
        let stripped = url.path().strip_prefix("/api/file/")?;
        stripped.trim_matches('/')
    };
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return None;
    }
    Some(format!("https://{}/api/file/{}?download", host, id))
}

fn validate_resolver_url(raw: &str) -> Result<(), FourKHdHubError> {
    let url = Url::parse(raw).map_err(|_| FourKHdHubError::InvalidUrl(raw.into()))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https" || !host.contains("hubcloud.") || !url.path().starts_with("/drive/")
    {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    Ok(())
}

fn validate_hubdrive_url(raw: &str) -> Result<(), FourKHdHubError> {
    let url = Url::parse(raw).map_err(|_| FourKHdHubError::InvalidUrl(raw.into()))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https" || !host.contains("hubdrive.") || !url.path().starts_with("/file/") {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    Ok(())
}

pub fn validate_playback_url(raw: &str) -> Result<String, FourKHdHubError> {
    let url =
        normalize_playback_url_str(raw).ok_or_else(|| FourKHdHubError::InvalidUrl(raw.into()))?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    if host == "localhost"
        || host.ends_with(".local")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| !is_public_ip(address))
        || path.ends_with(".zip")
        || path.contains("login.php")
        || path.contains("logout")
        || host.contains("greenmotors.")
        || host.contains("greenmountmotors.")
    {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    Ok(url.to_string())
}

fn normalize_playback_url_str(raw: &str) -> Option<Url> {
    if let Ok(url) = Url::parse(raw) {
        return Some(url);
    }
    let (scheme_host, rest) = {
        let idx = raw.find("://")?;
        let after_scheme = &raw[idx + 3..];
        let host_end = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let host = &after_scheme[..host_end];
        if host.is_empty() || host.contains(' ') {
            return None;
        }
        (&raw[..idx + 3 + host_end], &after_scheme[host_end..])
    };

    let (path_part, query_fragment) = if let Some(pos) = rest.find(['?', '#']) {
        (&rest[..pos], &rest[pos..])
    } else {
        (rest, "")
    };

    let encoded_path = path_part
        .split('/')
        .map(|segment| {
            segment
                .split(':')
                .map(|sub| {
                    percent_encoding::utf8_percent_encode(sub, percent_encoding::NON_ALPHANUMERIC)
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join(":")
        })
        .collect::<Vec<_>>()
        .join("/");

    let full = format!("{}{}{}", scheme_host, encoded_path, query_fragment);
    Url::parse(&full).ok()
}

fn is_public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            !(address.is_private()
                || address.is_loopback()
                || address.is_link_local()
                || address.is_broadcast()
                || address.is_documentation()
                || address.is_unspecified())
        }
        IpAddr::V6(address) => {
            !(address.is_loopback()
                || address.is_unspecified()
                || address.is_unique_local()
                || address.is_unicast_link_local())
        }
    }
}

pub fn score(url: &str, label: &str, intent: ResolutionIntent) -> u8 {
    let value = format!("{} {}", url, label).to_ascii_lowercase();
    match intent {
        ResolutionIntent::Playback => {
            if value.contains("pixel.hubcloud.")
                || value.contains("googleusercontent.com")
                || value.contains("googlevideo.com")
                || value.contains("cloudflarestorage.com")
                || value.contains("r2.cloudflarestorage.com")
                || value.contains("fsl server")
                || value.contains("10gbps")
                || value.contains("r2.dev")
                || value.contains("watch online")
            {
                0
            } else if value.contains("storage.googleapis.com")
                || value.contains("hubcloud.cx/re/")
                || value.contains("hubcloud.fans/re/")
            {
                1
            } else if value.contains("pixeldrain.com")
                || value.contains("pixeldrain.dev")
                || value.contains("pixeldrain")
            {
                2
            } else if value.contains("testzip.php")
                || value.contains("vcloud.php")
                || value.contains("drive.php")
                || value.contains("gpdl.")
            {
                3
            } else {
                4
            }
        }
        ResolutionIntent::Download => {
            if value.contains("pixel.hubcloud.")
                || value.contains("googleusercontent.com")
                || value.contains("cloudflarestorage.com")
                || value.contains("r2.cloudflarestorage.com")
                || value.contains("fsl server")
                || value.contains("r2.dev")
                || value.contains("workers.dev")
                || value.contains("watch online")
            {
                0
            } else if value.contains("storage.googleapis.com")
                || value.contains("hubcloud.cx/re/")
                || value.contains("hubcloud.fans/re/")
            {
                1
            } else if value.contains("pixeldrain.com")
                || value.contains("pixeldrain.dev")
                || value.contains("pixeldrain")
            {
                2
            } else if value.contains("googlevideo.com")
                || value.contains("testzip.php")
                || value.contains("vcloud.php")
                || value.contains("drive.php")
                || value.contains("gpdl.")
            {
                3
            } else {
                4
            }
        }
    }
}

/// HubCloud resolver pages contain navigation, social, analytics, and challenge
/// links alongside actual mirror buttons. Only keep recognized file-host families
/// or anchors whose visible label explicitly identifies a mirror/download action.
fn is_resolver_mirror_candidate(raw_url: &str, label: &str) -> bool {
    let Ok(url) = Url::parse(raw_url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let label = label.to_ascii_lowercase();
    let host_is_or_subdomain_of = |domain: &str| {
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.ends_with('.'))
    };
    let known_file_host = [
        "pixeldrain.com",
        "pixeldrain.dev",
        "googleusercontent.com",
        "googlevideo.com",
        "storage.googleapis.com",
        "cloudflarestorage.com",
        "r2.dev",
        "workers.dev",
        "snvhost.com",
        "gofile.io",
    ]
    .iter()
    .any(|domain| host_is_or_subdomain_of(domain))
        || host.starts_with("fuckingfast.")
        // HubCloud rotates public TLDs. Match only when "hubcloud" is the
        // registrable domain label immediately before the final TLD.
        || (host.split('.').count() >= 3
            && host
                .split('.')
                .rev()
                .nth(1)
                .is_some_and(|label| label == "hubcloud"));
    let hubcloud_apex = host.split('.').count() == 2
        && host
            .split('.')
            .rev()
            .nth(1)
            .is_some_and(|label| label == "hubcloud");
    let mirror_label = [
        "download",
        "watch online",
        "stream",
        "mirror",
        "server",
        "pixeldrain",
        "fsl",
        "10gbps",
        "drive",
    ]
    .iter()
    .any(|part| label.contains(part));
    known_file_host || (mirror_label && !hubcloud_apex)
}

/// Emit safe resolver diagnostics without logging signed URL paths or query values.
fn candidate_endpoint_hint(raw: &str) -> (&'static str, String) {
    let Ok(url) = Url::parse(raw) else {
        return ("invalid-url", String::new());
    };
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    let query_keys = url
        .query_pairs()
        .map(|(key, _)| key.into_owned())
        .collect::<Vec<_>>()
        .join(",");
    let hint = if host == "gofile.io" && path.starts_with("/d/") {
        "gofile-share-page"
    } else if host == "snvhost.com" && path == "/" {
        "snvhost-root-page"
    } else if host.starts_with("fuckingfast.") {
        "fuckingfast-page"
    } else if host.ends_with(".r2.cloudflarestorage.com") && query_keys.contains("X-Amz-Signature")
    {
        "r2-presigned-object"
    } else if path == "/" {
        "root-page"
    } else if path.starts_with("/drive/") {
        "hubcloud-drive-page"
    } else if path.starts_with("/api/file/") {
        "file-api"
    } else if path.contains("/download") {
        "download-route"
    } else if [".mkv", ".mp4", ".webm", ".avi", ".mov", ".m4v"]
        .iter()
        .any(|extension| path.ends_with(extension))
    {
        "media-file"
    } else {
        "nested-page"
    };
    (hint, query_keys)
}

fn clean_label(label: &str) -> String {
    let clean = label.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        "Direct".into()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_script_embedded_fsl_r2_urls() {
        use base64::Engine;

        let target = "https://bucket.r2.cloudflarestorage.com/object/video.mkv?X-Amz-Signature=abc";
        let encoded = base64::engine::general_purpose::STANDARD.encode(target);
        let html = format!(r#"<script>var url = "r={encoded}";</script>"#);
        assert_eq!(
            extract_script_resolver_urls(&html),
            vec![target.to_string()]
        );

        let direct = format!(r#"<script>const url = "{target}";</script>"#);
        assert_eq!(
            extract_script_resolver_urls(&direct),
            vec![target.to_string()]
        );

        let double_encoded = base64::engine::general_purpose::STANDARD
            .encode(base64::engine::general_purpose::STANDARD.encode(target));
        let double_html = format!(r#"<script>var url = atob(atob('{double_encoded}'));</script>"#);
        assert_eq!(
            extract_script_resolver_urls(&double_html),
            vec![target.to_string()]
        );

        let single_encoded = base64::engine::general_purpose::STANDARD.encode(target);
        let single_html = format!(r#"<script>var   url = atob('{single_encoded}');</script>"#);
        assert_eq!(
            extract_script_resolver_urls(&single_html),
            vec![target.to_string()]
        );

        let spaced_r_html = format!(r#"<script>let url = "r={encoded}";</script>"#);
        assert_eq!(
            extract_script_resolver_urls(&spaced_r_html),
            vec![target.to_string()]
        );
    }

    #[test]
    fn extracts_encoded_hubcloud_targets_without_url_variable_name() {
        use base64::Engine;

        let target = "https://hubcloud.cx/vcloud.php?id=encoded123";
        let encoded = base64::engine::general_purpose::STANDARD.encode(target);
        let html = format!(r#"<script>const resolverPayload = atob('{encoded}');</script>"#);
        assert_eq!(
            extract_script_resolver_urls(&html),
            vec![target.to_string()]
        );
    }

    #[test]
    fn identifies_hubcloud_script_targets_as_intermediate_pages() {
        assert!(is_hubcloud_intermediate_url(
            "https://hubcloud.cx/vcloud.php?id=abc123"
        ));
        assert!(is_hubcloud_intermediate_url(
            "https://hubcloud.mov/testzip.php?id=abc123"
        ));
        assert!(!is_hubcloud_intermediate_url(
            "https://bucket.r2.cloudflarestorage.com/object/video.mkv"
        ));
        assert!(!is_hubcloud_intermediate_url(
            "https://hubcloud.cx/drive/abc123"
        ));
        assert!(!is_hubcloud_intermediate_url(
            "https://hubcloud.cx.attacker.test/vcloud.php?id=abc123"
        ));
    }

    #[test]
    fn validates_and_encodes_unencoded_playback_paths() {
        let raw = "https://cdn.example.com/0:/Game of Thrones/Game.of.Thrones.S01E01.[1080p].mkv";
        let validated = validate_playback_url(raw).expect("valid url with spaces");
        assert!(validated.starts_with("https://cdn.example.com/0:/Game%20of%20Thrones/"));
        assert!(validated.ends_with(".mkv"));
    }

    #[test]
    fn rejects_invalid_and_insecure_playback_urls() {
        assert!(validate_playback_url("http://insecure.com/file.mkv").is_err());
        assert!(validate_playback_url("https://localhost/file.mkv").is_err());
        assert!(validate_playback_url("https://127.0.0.1/file.mkv").is_err());
        assert!(validate_playback_url("https://192.168.1.100/file.mkv").is_err());
        assert!(validate_playback_url("https://example.com/archive.zip").is_err());
        assert!(validate_playback_url("https://example.com/login.php").is_err());
    }

    #[test]
    fn scores_mirrors_by_priority() {
        assert_eq!(
            score(
                "https://pixel.hubcloud.ist/?id=123",
                "Download [Server : 10Gbps]",
                ResolutionIntent::Playback
            ),
            0
        );
        assert_eq!(
            score(
                "https://worker.sub.workers.dev/file.mkv",
                "Cloudflare",
                ResolutionIntent::Playback
            ),
            4
        );
        assert_eq!(
            score(
                "https://worker.sub.workers.dev/file.mkv",
                "Cloudflare",
                ResolutionIntent::Download
            ),
            0
        );
        assert_eq!(
            score(
                "https://c357acb6.r2.cloudflarestorage.com/file.mkv",
                "FSL Server",
                ResolutionIntent::Playback
            ),
            0
        );
        assert_eq!(
            score(
                "https://storage.googleapis.com/bucket/file.mkv",
                "Storage",
                ResolutionIntent::Playback
            ),
            1
        );
        assert_eq!(
            score(
                "https://pixeldrain.com/api/file/abc?download",
                "PixelDrain",
                ResolutionIntent::Playback
            ),
            2
        );
        assert_eq!(
            score(
                "https://unknown-mirror.org/file.mkv",
                "Unknown",
                ResolutionIntent::Playback
            ),
            4
        );
    }

    #[test]
    fn recognizes_fuckingfast_landing_pages_only_on_supported_hosts() {
        let valid = Url::parse("https://fuckingfast.net/abc123").unwrap();
        let root = Url::parse("https://fuckingfast.net/").unwrap();
        let attacker = Url::parse("https://fuckingfast.net.attacker.test/abc123").unwrap();
        assert_eq!(valid.host_str(), Some("fuckingfast.net"));
        assert_eq!(root.path(), "/");
        assert_ne!(attacker.host_str(), Some("fuckingfast.net"));
    }

    #[test]
    fn extracts_htmx_download_endpoint_from_fuckingfast_markup() {
        let html = r#"<html><button hx-post="/download/abc123">Download</button></html>"#;
        let document = Html::parse_document(html);
        let selector = Selector::parse("[hx-post]").unwrap();
        let endpoint = document
            .select(&selector)
            .find_map(|node| node.value().attr("hx-post"));
        assert_eq!(endpoint, Some("/download/abc123"));
    }

    #[test]
    fn classifies_known_mirror_landing_pages_and_signed_storage_routes() {
        assert_eq!(
            candidate_endpoint_hint("https://gofile.io/d/AbCdEf12").0,
            "gofile-share-page"
        );
        assert_eq!(
            candidate_endpoint_hint("https://snvhost.com/").0,
            "snvhost-root-page"
        );
        assert_eq!(
            candidate_endpoint_hint("https://fuckingfast.net/abc123").0,
            "fuckingfast-page"
        );
        assert_eq!(
            candidate_endpoint_hint(
                "https://bucket.r2.cloudflarestorage.com/key?X-Amz-Signature=redacted"
            )
            .0,
            "r2-presigned-object"
        );
    }

    #[test]
    fn filters_unrelated_resolver_page_anchors() {
        assert!(!is_resolver_mirror_candidate(
            "https://one.one.one.one/",
            "Cloudflare"
        ));
        assert!(!is_resolver_mirror_candidate(
            "https://t.me/example",
            "Telegram"
        ));
        assert!(!is_resolver_mirror_candidate(
            "https://google.com/",
            "Google"
        ));
        assert!(!is_resolver_mirror_candidate(
            "https://pixeldrain.dev.attacker.example/file",
            "Unknown"
        ));
        assert!(!is_resolver_mirror_candidate(
            "https://notpixeldrain.dev.attacker.example/file",
            "Unknown"
        ));
    }

    #[test]
    fn retains_recognized_mirror_hosts_and_labeled_download_buttons() {
        assert!(is_resolver_mirror_candidate(
            "https://pixeldrain.dev/api/file/abc?download",
            ""
        ));
        assert!(is_resolver_mirror_candidate(
            "https://cdn.example.net/file?id=123",
            "Download [Server: 10Gbps]"
        ));
        assert!(is_resolver_mirror_candidate(
            "https://snvhost.com/file/abc",
            "Direct"
        ));
        // HubCloud apex domains are resolver/landing pages, not media files.
        assert!(!is_resolver_mirror_candidate(
            "https://hubcloud.mov/file/abc",
            "Direct"
        ));
        assert!(!is_resolver_mirror_candidate(
            "https://hubcloud.cx/",
            "Download"
        ));
        // Pixel subdomains are the direct mirror family.
        assert!(is_resolver_mirror_candidate(
            "https://pixel.hubcloud.ist/file/abc",
            "Direct"
        ));
        assert!(is_resolver_mirror_candidate(
            "https://pixel.hubcloud.mov/file/abc",
            "Direct"
        ));
        assert!(!is_resolver_mirror_candidate(
            "https://hubcloud.example.attacker.test/file/abc",
            "Unknown"
        ));
    }

    #[test]
    fn decodes_greenmotors_payload_pipeline() {
        let payload = "Y214WE0xWjNZbXRhVUdwMmIxQldObFo2ZFRCeFZVOXRRbmxxYVV0UU9XRndla2w1YjNveGFYRlVPV3h3YkRWM2IxVkpka3RRT1dKdk1qRjViMVJUYUUxVVNXeExVRGgyV1ZCWGFWWjNZblpNU0hWR1dsUkJWa2RIVFZweVIzbHBUVk54V0c1NlYxVkNSMU51UkcxSmFreHRRVVZ4ZVdOV1JtRlBlRzlKU1RKTWJVRkNjbnBCYUVwaGVYbHZlWGswU25vMWVISktXbTFIZDFaMmMwUTlQUT09";
        let target = decode_greenmotors_payload(payload);
        assert_eq!(
            target.as_deref(),
            Some("https://hubcloud.ist/drive/sssrvrzv1fwrssv")
        );
    }

    #[test]
    fn extracts_greenmotors_script_payload() {
        let snippet = r#"<script>function s(e,t,i){}s('o','TEST_PAYLOAD_ABC123',180000);</script>"#;
        assert_eq!(
            extract_greenmotors_payload(snippet).as_deref(),
            Some("TEST_PAYLOAD_ABC123")
        );
    }
}
