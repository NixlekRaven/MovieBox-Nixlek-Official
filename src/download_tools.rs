//! On-demand, checksum-verified DASH download tools.
//!
//! The tools are kept in the user's MovieBox cache and are not bundled into the
//! application release. Existing system installations are preferred.

use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[derive(Debug, Clone)]
pub struct DownloadTools {
    pub yt_dlp: String,
    pub ffmpeg: String,
}

const YTDLP_VERSION: &str = "2026.12.12";
const FFMPEG_VERSION: &str = "b6.1.1";

// Keep remote assets and decompressed binaries bounded even if a release URL is
// unexpectedly replaced or serves a malformed archive.
const MAX_TOOL_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_TOOL_BINARY_BYTES: u64 = 512 * 1024 * 1024;

fn tool_dir() -> PathBuf {
    crate::config::cache_dir().join("tools")
}

fn platform_assets()
-> Result<(&'static str, &'static str, &'static str, &'static str, bool), String> {
    #[cfg(target_os = "windows")]
    {
        if !cfg!(target_arch = "x86_64") {
            return Err(
                "Automatic DASH tools are currently available for Windows x64 only.".into(),
            );
        }
        return Ok((
            "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe",
            "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6",
            "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-win32-x64.gz",
            "8883a3dffbd0a16cf4ef95206ea05283f78908dbfb118f73c83f4951dcc06d77",
            true,
        ));
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        return Ok((
            "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp_macos",
            "1f5896e8d8f6a29c97ce1b9831923284cbe852d086a52b9d7286065e5bbed619",
            "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-darwin-arm64.gz",
            "8923876afa8db5585022d7860ec7e589af192f441c56793971276d450ed3bbfa",
            true,
        ));
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        return Ok((
            "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp_macos",
            "1f5896e8d8f6a29c97ce1b9831923284cbe852d086a52b9d7286065e5bbed619",
            "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-darwin-x64.gz",
            "929b375c1182d956c51f7ac25e0b2b0411fb01f6f407aa15c9758efeb4242106",
            true,
        ));
    }
    #[allow(unreachable_code)]
    Err("Automatic DASH tools are supported on Windows x64 and macOS Intel/Apple Silicon.".into())
}

async fn download_verified(
    client: &reqwest::Client,
    url: &str,
    expected_sha256: &str,
    destination: &Path,
    gzip: bool,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    if let Some(parent) = destination.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Could not create tool directory: {e}"))?;
    }

    let response = client
        .get(url)
        .header(
            reqwest::header::USER_AGENT,
            concat!("MovieBox-Nixlek/", env!("CARGO_PKG_VERSION")),
        )
        .send()
        .await
        .map_err(|e| format!("Tool download request failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Tool download failed: {e}"))?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_TOOL_ARCHIVE_BYTES)
    {
        return Err("Downloaded tool archive exceeds the size limit.".into());
    }
    let archive = response
        .bytes()
        .await
        .map_err(|e| format!("Could not read downloaded tool: {e}"))?;
    if archive.len() as u64 > MAX_TOOL_ARCHIVE_BYTES {
        return Err("Downloaded tool archive exceeds the size limit.".into());
    }

    let actual = Sha256::digest(&archive)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if actual != expected_sha256 {
        return Err(format!(
            "Tool checksum verification failed for {}.",
            destination.display()
        ));
    }

    let binary = if gzip {
        use flate2::read::GzDecoder;
        use std::io::Read;
        let mut decoded = Vec::new();
        GzDecoder::new(std::io::Cursor::new(archive))
            .take(MAX_TOOL_BINARY_BYTES + 1)
            .read_to_end(&mut decoded)
            .map_err(|e| format!("Could not unpack FFmpeg: {e}"))?;
        if decoded.len() as u64 > MAX_TOOL_BINARY_BYTES {
            return Err("Unpacked tool exceeds the size limit.".into());
        }
        decoded
    } else {
        archive.to_vec()
    };

    if binary.is_empty() {
        return Err("Downloaded tool was empty.".into());
    }

    // Include a high-resolution nonce so separate app processes cannot collide
    // on the same temporary filename while installing into the shared cache.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = destination.with_extension(format!("download-{}-{nonce}", std::process::id()));
    tokio::fs::write(&temp, binary)
        .await
        .map_err(|e| format!("Could not save downloaded tool: {e}"))?;

    #[cfg(unix)]
    if let Err(error) =
        tokio::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755)).await
    {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(format!("Could not mark tool executable: {error}"));
    }

    if destination.exists() {
        if let Err(error) = tokio::fs::remove_file(destination).await {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(format!("Could not replace cached tool: {error}"));
        }
    }
    if let Err(error) = tokio::fs::rename(&temp, destination).await {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(format!("Could not install downloaded tool: {error}"));
    }
    Ok(())
}

async fn is_executable(path: &Path, version_flag: &str) -> bool {
    if !path.is_file() {
        return false;
    }
    tokio::process::Command::new(path)
        .arg(version_flag)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .is_ok_and(|status| status.success())
}

/// Resolve system tools first, then install pinned binaries into the app cache.
pub async fn resolve() -> Result<DownloadTools, String> {
    let system_ytdlp = crate::player::find_in_path("yt-dlp");
    let system_ffmpeg = crate::player::find_in_path("ffmpeg");
    if let (Some(yt_dlp), Some(ffmpeg)) = (system_ytdlp.clone(), system_ffmpeg.clone()) {
        return Ok(DownloadTools { yt_dlp, ffmpeg });
    }

    let (yt_url, yt_hash, ff_url, ff_hash, ff_gzip) = platform_assets()?;
    // Multiple queued DASH tasks may resolve tools simultaneously. Serialize cache
    // installation so they never write to the same temporary executable paths.
    static INSTALL_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    let _install_guard = INSTALL_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;
    let dir = tool_dir();
    // Versioned cache names ensure a future app update cannot silently keep
    // executing an older cached downloader or FFmpeg build.
    let yt_path = dir.join(if cfg!(target_os = "windows") {
        format!("yt-dlp-{YTDLP_VERSION}.exe")
    } else {
        format!("yt-dlp-{YTDLP_VERSION}")
    });
    let ff_path = dir.join(if cfg!(target_os = "windows") {
        format!("ffmpeg-{FFMPEG_VERSION}.exe")
    } else {
        format!("ffmpeg-{FFMPEG_VERSION}")
    });
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| format!("Could not initialize tool downloader: {e}"))?;

    let yt_dlp = if let Some(path) = system_ytdlp {
        if is_executable(Path::new(&path), "--version").await {
            path
        } else {
            log::warn!(
                "yt-dlp found on PATH could not be executed ({path}); installing the pinned copy."
            );
            if !is_executable(&yt_path, "--version").await {
                log::info!("Installing yt-dlp {YTDLP_VERSION} for DASH downloads.");
                download_verified(&client, yt_url, yt_hash, &yt_path, false).await?;
            }
            yt_path.to_string_lossy().into_owned()
        }
    } else {
        if !is_executable(&yt_path, "--version").await {
            log::info!("Installing yt-dlp {YTDLP_VERSION} for DASH downloads.");
            download_verified(&client, yt_url, yt_hash, &yt_path, false).await?;
        }
        yt_path.to_string_lossy().into_owned()
    };

    let ffmpeg = if let Some(path) = system_ffmpeg {
        if is_executable(Path::new(&path), "-version").await {
            path
        } else {
            log::warn!(
                "FFmpeg found on PATH could not be executed ({path}); installing the pinned copy."
            );
            if !is_executable(&ff_path, "-version").await {
                log::info!("Installing FFmpeg {FFMPEG_VERSION} for DASH downloads.");
                download_verified(&client, ff_url, ff_hash, &ff_path, ff_gzip).await?;
            }
            ff_path.to_string_lossy().into_owned()
        }
    } else {
        if !is_executable(&ff_path, "-version").await {
            log::info!("Installing FFmpeg {FFMPEG_VERSION} for DASH downloads.");
            download_verified(&client, ff_url, ff_hash, &ff_path, ff_gzip).await?;
        }
        ff_path.to_string_lossy().into_owned()
    };

    if !is_executable(Path::new(&yt_dlp), "--version").await {
        return Err(format!("yt-dlp could not be executed from: {yt_dlp}"));
    }
    if !is_executable(Path::new(&ffmpeg), "-version").await {
        return Err(format!("FFmpeg could not be executed from: {ffmpeg}"));
    }
    Ok(DownloadTools { yt_dlp, ffmpeg })
}
