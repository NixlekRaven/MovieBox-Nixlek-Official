use std::path::Path;

use futures::StreamExt;
use tokio::io::AsyncWriteExt;

use super::check::{download_client, http_client, is_allowed_updater_url};

const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_CHECKSUMS_BYTES: usize = 1024 * 1024;

pub async fn download_file(url: &str, destination: &Path) -> Result<(), String> {
    download_file_with_progress(url, destination, None, "update archive").await
}

pub async fn download_file_with_progress(
    url: &str,
    destination: &Path,
    progress_sender: Option<&tokio::sync::mpsc::UnboundedSender<String>>,
    label: &str,
) -> Result<(), String> {
    if !is_allowed_updater_url(url) {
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

        if !is_allowed_updater_url(resp.url().as_str()) {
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

        let total_bytes = resp.content_length();
        let mut stream = resp.bytes_stream();
        let mut downloaded = 0u64;
        let mut write_err = None;

        while let Some(chunk_res) = stream.next().await {
            match chunk_res {
                Ok(chunk) => {
                    downloaded = downloaded.saturating_add(chunk.len() as u64);
                    if let Some(sender) = progress_sender {
                        let message = match total_bytes.filter(|total| *total > 0) {
                            Some(total) => format!(
                                "Downloading {label}: {}% ({downloaded}/{total} bytes)",
                                downloaded
                                    .saturating_mul(100)
                                    .checked_div(total)
                                    .unwrap_or(0)
                                    .min(100)
                            ),
                            None => format!("Downloading {label}: {downloaded} bytes"),
                        };
                        let _ = sender.send(message);
                    }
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
    if !is_allowed_updater_url(url) {
        return Err("refusing updater text from an untrusted URL".to_string());
    }

    let client = http_client()?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("failed to download text: {e}"))?;

    if !is_allowed_updater_url(resp.url().as_str()) {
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
            assert!(is_allowed_updater_url(url), "expected allowed: {url}");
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
            assert!(!is_allowed_updater_url(url), "expected rejected: {url}");
        }
    }

    #[tokio::test]
    async fn checksum_download_rejects_oversized_stream_without_content_length() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await.unwrap();

            let payload = vec![b'x'; MAX_CHECKSUMS_BYTES + 1];
            let header = format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:X}\r\n",
                payload.len()
            );
            stream.write_all(header.as_bytes()).await.unwrap();
            stream.write_all(&payload).await.unwrap();
            stream.write_all(b"\r\n0\r\n\r\n").await.unwrap();
        });

        let result = download_text(&format!("http://{address}/checksums")).await;
        assert!(matches!(result, Err(message) if message.contains("1 MiB safety limit")));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn checksum_download_accepts_valid_bounded_text() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\nabc123  file.zip",
                )
                .await
                .unwrap();
        });

        let result = download_text(&format!("http://{address}/checksums")).await;
        assert_eq!(result.unwrap(), "abc123  file.zip");
        server.await.unwrap();
    }
}
