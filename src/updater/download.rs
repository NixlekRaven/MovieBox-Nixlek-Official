use std::path::Path;

use futures::StreamExt;
use tokio::io::AsyncWriteExt;
use url::Url;

use super::check::{download_client, http_client};

const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_CHECKSUMS_BYTES: usize = 1024 * 1024;

fn is_allowed_download_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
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
            "github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com"
        ),
        "http" => matches!(host, "localhost" | "127.0.0.1" | "[::1]"),
        _ => false,
    }
}

pub async fn download_file(url: &str, destination: &Path) -> Result<(), String> {
    if !is_allowed_download_url(url) {
        return Err("refusing updater download from an untrusted URL".to_string());
    }

    let client = download_client()?;
    let mut attempts = 0;
    let max_attempts = 3;

    loop {
        attempts += 1;
        let resp = match client.get(url).send().await {
            Ok(resp) => resp,
            Err(e) => {
                if attempts < max_attempts {
                    tokio::time::sleep(std::time::Duration::from_millis(500 * attempts as u64))
                        .await;
                    continue;
                }
                return Err(format!("download network error: {e}"));
            }
        };

        if !is_allowed_download_url(resp.url().as_str()) {
            return Err("refusing updater redirect to an untrusted URL".to_string());
        }

        if !resp.status().is_success() {
            let status = resp.status();
            if attempts < max_attempts
                && (status.is_server_error() || status == reqwest::StatusCode::REQUEST_TIMEOUT)
            {
                tokio::time::sleep(std::time::Duration::from_millis(500 * attempts as u64)).await;
                continue;
            }
            return Err(format!("download failed with status {status}"));
        }

        if resp
            .content_length()
            .is_some_and(|size| size > MAX_ARCHIVE_BYTES)
        {
            return Err(format!(
                "updater archive exceeds the {} MiB safety limit",
                MAX_ARCHIVE_BYTES / (1024 * 1024)
            ));
        }

        let mut file = match tokio::fs::File::create(destination).await {
            Ok(f) => f,
            Err(e) => return Err(format!("failed to create temp download file: {e}")),
        };

        let mut stream = resp.bytes_stream();
        let mut downloaded = 0u64;
        let mut write_err = None;

        while let Some(chunk_res) = stream.next().await {
            match chunk_res {
                Ok(chunk) => {
                    downloaded = downloaded.saturating_add(chunk.len() as u64);
                    if downloaded > MAX_ARCHIVE_BYTES {
                        write_err = Some(format!(
                            "updater archive exceeds the {} MiB safety limit",
                            MAX_ARCHIVE_BYTES / (1024 * 1024)
                        ));
                        break;
                    }
                    if let Err(e) = file.write_all(&chunk).await {
                        write_err = Some(format!("failed to write download data: {e}"));
                        break;
                    }
                }
                Err(e) => {
                    write_err = Some(format!("download chunk stream error: {e}"));
                    break;
                }
            }
        }

        if let Some(err) = write_err {
            drop(file);
            let _ = tokio::fs::remove_file(destination).await;
            if err.contains("safety limit") {
                return Err(err);
            }
            if attempts < max_attempts {
                log::warn!(
                    "updater download chunk failed (attempt {attempts}/{max_attempts}): {err}; retrying"
                );
                tokio::time::sleep(std::time::Duration::from_millis(500 * attempts as u64)).await;
                continue;
            }
            return Err(err);
        }

        if let Err(e) = file.flush().await {
            drop(file);
            let _ = tokio::fs::remove_file(destination).await;
            return Err(format!("failed to flush download file: {e}"));
        }

        return Ok(());
    }
}

pub async fn download_text(url: &str) -> Result<String, String> {
    if !is_allowed_download_url(url) {
        return Err("refusing updater text from an untrusted URL".to_string());
    }

    let client = http_client()?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("failed to download text: {e}"))?;

    if !is_allowed_download_url(resp.url().as_str()) {
        return Err("refusing updater text redirect to an untrusted URL".to_string());
    }
    if !resp.status().is_success() {
        return Err(format!(
            "failed to download text, status: {}",
            resp.status()
        ));
    }
    if resp
        .content_length()
        .is_some_and(|size| size > MAX_CHECKSUMS_BYTES as u64)
    {
        return Err("SHA256SUMS response exceeds the 1 MiB safety limit".to_string());
    }

    let mut stream = resp.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("failed to download checksum data: {e}"))?;
        if bytes.len().saturating_add(chunk.len()) > MAX_CHECKSUMS_BYTES {
            return Err("SHA256SUMS response exceeds the 1 MiB safety limit".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }

    String::from_utf8(bytes)
        .map_err(|e| format!("failed to decode checksum response as UTF-8: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updater_urls_are_limited_to_github_and_loopback() {
        for url in [
            "https://github.com/NixlekRaven/MovieBox-Nixlek-Official/releases/download/v1/file.zip",
            "https://release-assets.githubusercontent.com/file",
            "https://objects.githubusercontent.com/file",
            "http://localhost:8080/test-asset",
            "http://127.0.0.1:8080/test-asset",
            "http://[::1]:8080/test-asset",
        ] {
            assert!(is_allowed_download_url(url), "expected allowed: {url}");
        }

        for url in [
            "http://github.com/file",
            "https://evil.example/file",
            "https://github.com.evil.example/file",
            "https://user@github.com/file",
            "https://github.com@evil.example/file",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "not a url",
        ] {
            assert!(!is_allowed_download_url(url), "expected rejected: {url}");
        }
    }
}
