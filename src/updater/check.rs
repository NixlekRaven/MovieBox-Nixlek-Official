use super::artifact::{Release, ReleaseAsset};

pub const OWNER: &str = "NixlekRaven";
pub const REPOSITORY: &str = "MovieBox-Nixlek-Official";

const MAX_RELEASE_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

/// Updater requests may only redirect among the trusted GitHub release hosts.
/// This check is also used by reqwest's redirect callback, before a new
/// connection is made to the redirect destination.
pub(crate) fn is_allowed_updater_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    match url.scheme() {
        "https" => matches!(
            host,
            "api.github.com"
                | "github.com"
                | "release-assets.githubusercontent.com"
                | "objects.githubusercontent.com"
        ),
        "http" => matches!(host, "localhost" | "127.0.0.1" | "[::1]"),
        _ => false,
    }
}

fn is_allowed_updater_redirect_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    url.scheme() == "https" && is_allowed_updater_url(raw)
}

fn updater_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 || !is_allowed_updater_redirect_url(attempt.url().as_str())
        {
            attempt.stop()
        } else {
            attempt.follow()
        }
    })
}

pub fn release_tag_url(tag: &str) -> String {
    let tag_clean = tag.trim_start_matches('v');
    format!("https://github.com/{OWNER}/{REPOSITORY}/releases/tag/v{tag_clean}")
}
pub async fn check_release(current: &str) -> Result<Option<Release>, String> {
    let release = match fetch_release().await {
        Ok(release) => release,
        Err(error) => {
            log::warn!("update check via API failed ({error}); falling back to release page");
            let tag = fetch_latest_tag().await?;
            log::info!("resolved latest release via redirect: {tag}");
            Release {
                version: tag.trim_start_matches('v').to_string(),
                tag_name: tag,
                notes: String::new(),
                assets: Vec::new(),
            }
        }
    };

    if !is_newer(current, &release.version) {
        return Ok(None);
    }

    Ok(Some(release))
}

pub async fn check(current: &str) -> Result<Option<(String, String)>, String> {
    let release = check_release(current).await?;
    Ok(release.map(|r| (r.version, r.notes)))
}

pub fn is_newer(current: &str, other: &str) -> bool {
    let parse = |v: &str| semver::Version::parse(v.trim_start_matches('v'));
    match (parse(current), parse(other)) {
        (Ok(cur), Ok(o)) => o > cur,
        // Preserve the explicitly supported legacy custom-build tag format,
        // but never treat arbitrary malformed release names as newer.
        (Ok(_), Err(_)) => custom_build_number(other).is_some(),
        (Err(_), Ok(_)) => false,
        (Err(_), Err(_)) => match (custom_build_number(current), custom_build_number(other)) {
            (Some(cur), Some(candidate)) => candidate > cur,
            _ => false,
        },
    }
}

fn custom_build_number(version: &str) -> Option<u64> {
    version
        .strip_prefix("custom-build-")
        .and_then(|number| number.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::{http_client, is_allowed_updater_redirect_url, is_newer};

    #[test]
    fn compares_semantic_versions_and_prereleases() {
        assert!(is_newer("0.1.9", "0.1.10"));
        assert!(is_newer("v0.1.9", "v0.2.0"));
        assert!(is_newer("0.2.0-beta.1", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.2.0-beta.1"));
        assert!(!is_newer("0.2.0", "0.2.0"));
    }

    #[test]
    fn rejects_malformed_versions_instead_of_treating_them_as_newer() {
        assert!(!is_newer("0.1.0", "latest"));
        assert!(!is_newer("0.1.0", "not-a-version"));
        assert!(!is_newer("invalid", "0.2.0"));
        assert!(!is_newer("invalid", "also-invalid"));
    }

    #[test]
    fn supports_only_numeric_legacy_custom_build_tags() {
        assert!(is_newer("0.1.12", "custom-build-1"));
        assert!(is_newer("custom-build-1", "custom-build-2"));
        assert!(!is_newer("custom-build-2", "custom-build-1"));
        assert!(!is_newer("custom-build-1", "custom-build-1"));
        assert!(!is_newer("0.1.12", "custom-build-latest"));
        assert!(!is_newer("0.1.12", "custom-build-"));
    }

    #[test]
    fn updater_redirects_require_https_even_for_loopback_hosts() {
        assert!(is_allowed_updater_redirect_url(
            "https://github.com/NixlekRaven/MovieBox-Nixlek-Official/releases/latest"
        ));
        assert!(is_allowed_updater_redirect_url(
            "https://release-assets.githubusercontent.com/file"
        ));
        assert!(!is_allowed_updater_redirect_url("http://127.0.0.1:8080/"));
        assert!(!is_allowed_updater_redirect_url("http://github.com/file"));
        assert!(!is_allowed_updater_redirect_url(
            "https://evil.example/file"
        ));
    }

    #[tokio::test]
    async fn release_response_reader_rejects_oversized_content_length() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\\r\\nContent-Length: 8\\r\\nConnection: close\\r\\n\\r\\n12345678",
                )
                .await
                .unwrap();
        });

        let response = http_client()
            .unwrap()
            .get(format!("http://{address}/release"))
            .send()
            .await
            .unwrap();

        let result = super::read_bounded_response(response, 4).await;
        assert!(matches!(result, Err(message) if message.contains("safety limit")));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn release_response_reader_accepts_bodies_within_limit() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\\r\\nContent-Length: 4\\r\\nConnection: close\\r\\n\\r\\nokay",
                )
                .await
                .unwrap();
        });

        let response = http_client()
            .unwrap()
            .get(format!("http://{address}/release"))
            .send()
            .await
            .unwrap();

        assert_eq!(
            super::read_bounded_response(response, 4).await.unwrap(),
            b"okay"
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn updater_client_stops_before_following_untrusted_redirects() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: https://evil.example/redirect-target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        });

        let response = http_client()
            .unwrap()
            .get(format!("http://{address}/release"))
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), reqwest::StatusCode::FOUND);
        assert_eq!(response.url().host_str(), Some("127.0.0.1"));
        server.await.unwrap();
    }
}

async fn fetch_release() -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{OWNER}/{REPOSITORY}/releases/latest");
    let client = http_client()?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("GitHub request failed: {e}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        return Err(format!("GitHub API rate limited ({status})"));
    }
    if !status.is_success() {
        // Error responses are diagnostic only; never buffer an unbounded body
        // from a remote endpoint just to include it in an update-check error.
        let body = read_error_body_prefix(resp, 16 * 1024).await;
        return Err(format!("GitHub API {status}: {body}"));
    }

    let body = read_bounded_response(resp, MAX_RELEASE_RESPONSE_BYTES).await?;
    let item: serde_json::Value =
        serde_json::from_slice(&body).map_err(|e| format!("bad JSON: {e}"))?;
    let tag = item["tag_name"].as_str().ok_or("missing tag_name")?;
    let notes = item["body"].as_str().unwrap_or("").to_string();
    let assets = if let Some(arr) = item["assets"].as_array() {
        arr.iter()
            .filter_map(|a| {
                let name = a["name"].as_str()?.to_string();
                let download_url = a["browser_download_url"].as_str()?.to_string();
                let size = a["size"].as_u64();
                Some(ReleaseAsset {
                    name,
                    download_url,
                    size,
                })
            })
            .collect()
    } else {
        Vec::new()
    };

    Ok(Release {
        version: tag.trim_start_matches('v').to_string(),
        tag_name: tag.to_string(),
        notes,
        assets,
    })
}

async fn fetch_latest_tag() -> Result<String, String> {
    let url = format!("https://github.com/{OWNER}/{REPOSITORY}/releases/latest");
    let client = http_client()?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("GitHub release page failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("GitHub release page {status}"));
    }

    let path = resp.url().path();
    let tag = path.rsplit('/').next().unwrap_or("");
    if tag.is_empty() || tag == "latest" {
        return Err("could not resolve the latest release tag".into());
    }
    Ok(tag.to_string())
}
async fn read_bounded_response(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if response
        .content_length()
        .is_some_and(|size| size > max_bytes as u64)
    {
        return Err(format!(
            "GitHub release response exceeds the {} MiB safety limit",
            max_bytes / (1024 * 1024)
        ));
    }

    let mut bytes = Vec::with_capacity(max_bytes.min(64 * 1024));
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("failed to read GitHub release response: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!(
                "GitHub release response exceeds the {} MiB safety limit",
                max_bytes / (1024 * 1024)
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn read_error_body_prefix(mut response: reqwest::Response, max_bytes: usize) -> String {
    let mut bytes = Vec::with_capacity(max_bytes.min(4 * 1024));
    while bytes.len() < max_bytes {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) | Err(_) => break,
        };
        let remaining = max_bytes - bytes.len();
        bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
    }

    let mut body = String::from_utf8_lossy(&bytes).into_owned();
    if bytes.len() == max_bytes {
        body.push_str("…(truncated)");
    }
    body
}

pub(crate) fn http_client() -> Result<reqwest::Client, String> {
    crate::net::http_client_builder()
        .user_agent("MovieBox-Nixlek")
        .redirect(updater_redirect_policy())
        .timeout(std::time::Duration::from_secs(30))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| format!("HTTP client: {e}"))
}

pub(crate) fn download_client() -> Result<reqwest::Client, String> {
    crate::net::http_client_builder()
        .user_agent("MovieBox-Nixlek")
        .redirect(updater_redirect_policy())
        .connect_timeout(std::time::Duration::from_secs(15))
        // Bound the complete archive transfer, including a server that keeps
        // the connection alive while sending data too slowly to finish.
        .timeout(std::time::Duration::from_secs(15 * 60))
        .build()
        .map_err(|e| format!("Download client: {e}"))
}
