use super::App;
use crate::providers::models::ProviderKind;
use crate::tui::{action::Action, overlay::NotificationKind, state::Screen};

fn clean_download_title(provider: ProviderKind, raw_title: &str) -> String {
    let title = crate::providers::moviebox::title::clean_title_for_provider(provider, raw_title);
    crate::download::safe_file_stem(title)
}

impl App {
    pub(super) fn start_resilient_download(
        &mut self,
        subtitle_url: Option<String>,
        mut sources: Vec<crate::providers::models::SourceMirror>,
        max_height: Option<u64>,
    ) {
        if self.state.download_progress.is_some()
            || (self.state.active_screen != Screen::Details
                && self.state.download_status.as_deref() != Some("Resuming..."))
        {
            return;
        }
        let mut seen_sources = std::collections::HashSet::new();
        sources.retain(|source| {
            if source.resolver_url.trim().is_empty() {
                return false;
            }
            let identity = format!(
                "{}\0{}",
                source.resolver_url,
                source
                    .headers
                    .iter()
                    .map(|(name, value)| format!("{name}:{value}"))
                    .collect::<Vec<_>>()
                    .join("\0")
            );
            seen_sources.insert(identity)
        });
        let Some(primary_source) = sources.first().cloned() else {
            if self.state.is_fetching_streams {
                self.state.is_waiting_for_download_stream = true;
                self.state.notify(
                    NotificationKind::Info,
                    "Preparing download",
                    "Waiting for stream details.",
                );
            } else {
                self.state.notify(
                    NotificationKind::Warning,
                    "Download unavailable",
                    "Select a downloadable stream first.",
                );
            }
            return;
        };

        let link = primary_source.resolver_url.clone();
        let headers = primary_source.headers.clone();

        let raw_title = self
            .state
            .selected_details
            .as_ref()
            .map(|details| details.title.as_str())
            .unwrap_or(crate::download::DEFAULT_STREAM_NAME);
        let provider = self
            .state
            .selected_details
            .as_ref()
            .map(|details| details.id.provider)
            .unwrap_or(self.state.active_provider);
        let is_series = self
            .state
            .selected_details
            .as_ref()
            .is_some_and(|d| d.is_series())
            || !self.state.available_seasons.is_empty();
        let season = self.state.selected_season;
        let episode = self.state.selected_episode;
        let safe_title = clean_download_title(provider, raw_title);

        let extension = link
            .split('?')
            .next()
            .and_then(|path| path.rsplit('.').next())
            .filter(|ext| {
                let lower = ext.to_ascii_lowercase();
                matches!(lower.as_str(), "mp4" | "mkv" | "webm" | "ts")
            })
            .unwrap_or("mp4")
            .to_ascii_lowercase();

        let base_dir = crate::service::resolve_download_dir(self.state.download_dir.as_deref());
        let (target_dir, base_name) = crate::download::resolve_media_target(
            &base_dir,
            &safe_title,
            is_series,
            season,
            episode,
        );
        let destination = target_dir.join(format!("{base_name}.{extension}"));
        {
            let resolved_base =
                normalize_unc(std::fs::canonicalize(&base_dir).unwrap_or(base_dir.clone()));
            let resolved_dest = normalize_unc(
                std::fs::canonicalize(target_dir.parent().unwrap_or(&target_dir))
                    .unwrap_or(target_dir.clone()),
            );
            if !resolved_dest.starts_with(&resolved_base) {
                self.state.notify(
                    NotificationKind::Warning,
                    "Download blocked",
                    "Destination path is outside the download directory.",
                );
                return;
            }
        }
        if is_media_already_downloaded(&target_dir, &base_name) {
            self.state.is_waiting_for_download_stream = false;
            self.state.notify(
                NotificationKind::Warning,
                "Already downloaded",
                format!("{base_name} already exists on disk."),
            );
            return;
        }

        let sub_lang = self
            .state
            .last_download_subtitle_language
            .take()
            .or_else(|| self.state.season_subtitle_preference.clone().flatten());

        self.state.is_waiting_for_download_stream = false;
        self.state.download_title = Some(base_name.clone());
        self.state.download_status = Some("Preparing download...".into());
        self.state.download_progress = Some(0.0);
        self.state
            .cancel_download
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.state.notify(
            NotificationKind::Info,
            "Download Started",
            format!("Downloading {base_name}.{extension} (resumable)."),
        );

        let cancel = self.state.cancel_download.clone();
        let sender = self.action_sender.clone();
        let user_agent = self.service.client.user_agent().to_string();

        let fallback_client = self.service.http_client.clone();
        let sub_headers = sources
            .first()
            .map(|source| source.headers.clone())
            .unwrap_or_default();

        self.request_tasks.cancel_download();
        let validation_base_dir = base_dir.clone();
        let sub_http_client = self.service.http_client.clone();
        let handle = tokio::spawn(async move {
            if let Err(error) = prepare_target_dir(&validation_base_dir, &target_dir).await {
                sender.send(Action::DownloadFailed(error)).ok();
                return;
            }
            if let Some(subtitle_url) = subtitle_url {
                let subtitle_extension = crate::service::subtitle_extension_from_url(&subtitle_url);

                let lang_code = sub_lang
                    .as_deref()
                    .and_then(crate::providers::moviebox::title::language_to_code)
                    .or_else(|| subtitle_language_from_url(&subtitle_url));

                let final_ext = if let Some(code) = lang_code {
                    format!("{code}.{subtitle_extension}")
                } else {
                    subtitle_extension.to_string()
                };

                let subtitle_path = destination.with_extension(final_ext);
                let mut sub_req = sub_http_client.get(&subtitle_url);
                let sub_host = crate::proxy::extract_host_authority(&subtitle_url);
                let referer_host = sub_headers
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("referer"))
                    .and_then(|(_, val)| crate::proxy::extract_host_authority(val));
                let same_host = sub_host.is_some() && sub_host == referer_host;
                for (name, val) in &sub_headers {
                    if crate::proxy::should_forward_header(same_host, name) {
                        sub_req = sub_req.header(name.as_str(), val.as_str());
                    }
                }
                let result =
                    tokio::time::timeout(std::time::Duration::from_secs(30), sub_req.send()).await;
                match result {
                    Ok(Ok(mut response)) => {
                        let status = response.status();
                        if !status.is_success() {
                            sender
                                .send(Action::SetStatus(format!(
                                    "Warning: Subtitle unavailable (HTTP {}).",
                                    status.as_u16()
                                )))
                                .ok();
                        } else {
                            const MAX_SUBTITLE_BYTES: usize = 20 * 1024 * 1024;
                            if response
                                .content_length()
                                .is_some_and(|length| length > MAX_SUBTITLE_BYTES as u64)
                            {
                                sender
                                    .send(Action::SetStatus(
                                        "Warning: Subtitle file exceeds the 20 MiB limit."
                                            .to_string(),
                                    ))
                                    .ok();
                            } else {
                                let mut bytes = Vec::new();
                                let mut too_large = false;
                                // Per-chunk timeouts alone allow a slow server to keep a
                                // subtitle transfer alive forever by trickling data.
                                let subtitle_deadline = tokio::time::Instant::now()
                                    + std::time::Duration::from_secs(30);
                                loop {
                                    let chunk_deadline = (tokio::time::Instant::now()
                                        + std::time::Duration::from_secs(8))
                                    .min(subtitle_deadline);
                                    match tokio::time::timeout_at(chunk_deadline, response.chunk())
                                        .await
                                    {
                                        Ok(Ok(Some(chunk))) => {
                                            if bytes.len().saturating_add(chunk.len())
                                                > MAX_SUBTITLE_BYTES
                                            {
                                                too_large = true;
                                                break;
                                            }
                                            bytes.extend_from_slice(&chunk);
                                        }
                                        Ok(Ok(None)) => break,
                                        Ok(Err(_)) => {
                                            sender
                                                .send(Action::SetStatus(
                                                    "Warning: Subtitle read interrupted."
                                                        .to_string(),
                                                ))
                                                .ok();
                                            bytes.clear();
                                            too_large = true;
                                            break;
                                        }
                                        Err(_) => {
                                            sender
                                                .send(Action::SetStatus(
                                                    "Warning: Subtitle download stalled."
                                                        .to_string(),
                                                ))
                                                .ok();
                                            bytes.clear();
                                            too_large = true;
                                            break;
                                        }
                                    }
                                }
                                if too_large {
                                    sender
                                        .send(Action::SetStatus(
                                            "Warning: Subtitle file exceeded the 20 MiB limit or could not be read.".to_string(),
                                        ))
                                        .ok();
                                } else if let Err(io_err) =
                                    tokio::fs::write(subtitle_path, bytes).await
                                {
                                    sender
                                        .send(Action::SetStatus(format!(
                                            "Warning: Subtitle save failed ({}).",
                                            io_err.kind()
                                        )))
                                        .ok();
                                }
                            }
                        }
                    }
                    Ok(Err(req_err)) => {
                        let reason = if req_err.is_timeout() {
                            "timed out"
                        } else {
                            "connection failed"
                        };
                        sender
                            .send(Action::SetStatus(format!(
                                "Warning: Subtitle download {reason}."
                            )))
                            .ok();
                    }
                    Err(_) => {
                        sender
                            .send(Action::SetStatus(
                                "Warning: Subtitle download timed out.".to_string(),
                            ))
                            .ok();
                    }
                }
            }

            let final_destination = destination.clone();
            let mut source_errors = Vec::new();
            let source_count = sources.len();
            for (source_index, source) in sources.into_iter().enumerate() {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    sender
                        .send(Action::DownloadPaused(
                            final_destination.to_string_lossy().into_owned(),
                        ))
                        .ok();
                    return;
                }
                let link = source.resolver_url.clone();
                let headers = source.headers.clone();
                let source_label = source.label.clone();
                let destination =
                    source_partial_destination(&target_dir, &base_name, &extension, &source);
                let mut client_builder = crate::net::http_client_builder_base()
                    .connect_timeout(std::time::Duration::from_secs(15))
                    .tcp_keepalive(std::time::Duration::from_secs(30))
                    .pool_max_idle_per_host(32);
                let mut has_custom_ua = false;
                let mut header_map = reqwest::header::HeaderMap::new();
                for (k, v) in &headers {
                    if k.eq_ignore_ascii_case("user-agent") {
                        has_custom_ua = true;
                        client_builder = client_builder.user_agent(v);
                    } else if let (Ok(name), Ok(val)) = (
                        reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                        reqwest::header::HeaderValue::from_str(v),
                    ) {
                        header_map.insert(name, val);
                    }
                }
                if !has_custom_ua {
                    client_builder = client_builder.user_agent(user_agent.clone());
                }
                let client = client_builder
                    .default_headers(header_map)
                    .build()
                    .unwrap_or_else(|err| {
                        log::warn!(
                            "failed to build custom download client ({err}), falling back to default"
                        );
                        fallback_client.clone()
                    });
                let is_manifest = crate::player::is_download_manifest_url(&link);
                sender
                    .send(Action::SetStatus(format!(
                        "Trying source {}/{}: {}",
                        source_index + 1,
                        source_count,
                        source_label
                    )))
                    .ok();
                if is_manifest {
                    sender
                        .send(Action::SetStatus(
                            "Preparing manifest download tools (first run may download components)..."
                                .to_string(),
                        ))
                        .ok();
                    let tools = match crate::download_tools::resolve().await {
                        Ok(tools) => tools,
                        Err(err) => {
                            log::error!("manifest tool setup failed: {err}");
                            source_errors
                                .push(format!("{source_label}: manifest tools unavailable: {err}"));
                            continue;
                        }
                    };

                    let mut cmd = tokio::process::Command::new(&tools.yt_dlp);
                    cmd.arg("--ffmpeg-location").arg(&tools.ffmpeg);
                    for (k, v) in &headers {
                        let clean_k: String = k
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                            .collect();
                        let clean_v: String = v
                            .chars()
                            .filter(|c| !c.is_control() && *c != '\r' && *c != '\n')
                            .collect();
                        if clean_k.is_empty() || clean_v.is_empty() {
                            continue;
                        }
                        if clean_k.eq_ignore_ascii_case("user-agent") {
                            cmd.arg("--user-agent").arg(clean_v);
                        } else {
                            cmd.arg("--add-header").arg(format!("{clean_k}: {clean_v}"));
                        }
                    }
                    let format_spec = crate::player::ytdlp_format_selector(max_height);
                    // Keep yt-dlp's .part file resumable; --force-overwrites implies --no-continue.
                    cmd.arg("-f")
                        .arg(format_spec)
                        .arg("--newline")
                        .arg("--part")
                        .arg("--continue")
                        .arg("--concurrent-fragments")
                        .arg("32")
                        .arg("--http-chunk-size")
                        .arg("95K")
                        .arg("--fragment-retries")
                        .arg("10")
                        .arg("--retries")
                        .arg("5")
                        .arg("--socket-timeout")
                        .arg("30")
                        .arg("-o")
                        .arg(&destination)
                        .arg(&link);
                    #[cfg(target_os = "windows")]
                    {
                        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
                        cmd.creation_flags(
                            crate::player::CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
                        );
                    }
                    cmd.kill_on_drop(true);
                    cmd.stdout(std::process::Stdio::piped());
                    cmd.stderr(std::process::Stdio::piped());
                    let mut child = match cmd.spawn() {
                        Ok(child) => child,
                        Err(err) => {
                            source_errors.push(format!(
                                "{source_label}: yt-dlp launch failed ({}).",
                                err.kind()
                            ));
                            continue;
                        }
                    };

                    let captured_stderr =
                        std::sync::Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
                    let stderr_collector = std::sync::Arc::clone(&captured_stderr);
                    if let Some(stderr) = child.stderr.take() {
                        tokio::spawn(async move {
                            use tokio::io::AsyncBufReadExt;
                            let mut reader = tokio::io::BufReader::new(stderr).lines();
                            while let Ok(Some(line)) = reader.next_line().await {
                                log::debug!("yt-dlp stderr: {line}");
                                let mut buf = stderr_collector.lock().await;
                                // Keep the most recent diagnostics so a long-running
                                // transfer's final ERROR line is not discarded.
                                if buf.len() == 20 {
                                    buf.remove(0);
                                }
                                buf.push(line);
                            }
                        });
                    }

                    if let Some(stdout) = child.stdout.take() {
                        use tokio::io::AsyncBufReadExt;
                        let mut reader = tokio::io::BufReader::new(stdout).lines();
                        let mut stream_index: usize = 0;
                        let mut max_progress: f64 = 0.0;
                        let mut last_send =
                            std::time::Instant::now() - std::time::Duration::from_secs(1);

                        loop {
                            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                let _ = child.kill().await;
                                sender
                                    .send(Action::DownloadPaused(
                                        destination.to_string_lossy().into_owned(),
                                    ))
                                    .ok();
                                return;
                            }
                            tokio::select! {
                                _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {
                                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                        let _ = child.kill().await;
                                        sender
                                            .send(Action::DownloadPaused(
                                                destination.to_string_lossy().into_owned(),
                                            ))
                                            .ok();
                                        return;
                                    }
                                }
                                line_res = reader.next_line() => {
                                    match line_res {
                                        Ok(Some(line)) => {
                                            if line.contains("[download] Destination:") {
                                                stream_index = stream_index.saturating_add(1);
                                            } else if let Some((raw_pct, status)) = parse_ytdlp_progress(&line) {
                                                let current_stream = stream_index.max(1);
                                                let (normalized_pct, display_status) = if current_stream <= 1 {
                                                    (raw_pct * 0.90, status)
                                                } else {
                                                    (90.0 + (raw_pct * 0.08), format!("Audio | {status}"))
                                                };
                                                max_progress = max_progress.max(normalized_pct);
                                                if last_send.elapsed() >= std::time::Duration::from_millis(250) || raw_pct >= 99.9 {
                                                    sender
                                                        .send(Action::UpdateDownload(Some(max_progress), Some(display_status)))
                                                        .ok();
                                                    last_send = std::time::Instant::now();
                                                }
                                            } else if line.contains("[Merger]") || line.contains("[ffmpeg]") {
                                                max_progress = max_progress.max(99.0);
                                                sender
                                                    .send(Action::UpdateDownload(
                                                        Some(max_progress),
                                                        Some("Merging audio & video...".to_string()),
                                                    ))
                                                    .ok();
                                                last_send = std::time::Instant::now();
                                            }
                                        }
                                        Ok(None) => break,
                                        Err(_) => break,
                                    }
                                }
                            }
                        }
                    }

                    let status = child.wait().await;
                    match status {
                        Ok(s) if s.success() => {
                            if let Err(error) =
                                promote_download_file(&destination, &final_destination).await
                            {
                                source_errors.push(format!("{source_label}: {error}"));
                                continue;
                            }
                            sender
                                .send(Action::DownloadCompleted(
                                    final_destination.to_string_lossy().into_owned(),
                                ))
                                .ok();
                            return;
                        }
                        Ok(s) => {
                            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                sender
                                    .send(Action::DownloadPaused(
                                        destination.to_string_lossy().into_owned(),
                                    ))
                                    .ok();
                                return;
                            } else {
                                let lines = captured_stderr.lock().await;
                                let last_err = lines
                                    .iter()
                                    .rev()
                                    .find(|l| l.contains("ERROR:") || !l.trim().is_empty())
                                    .cloned();
                                drop(lines);
                                let err_msg = match last_err {
                                    Some(e) => clean_ytdlp_error(&e),
                                    None => format!("yt-dlp exited ({s})."),
                                };
                                source_errors.push(format!("{source_label}: {err_msg}"));
                            }
                        }
                        Err(err) => {
                            source_errors
                                .push(format!("{source_label}: failed to wait for yt-dlp: {err}"));
                            continue;
                        }
                    }
                } else {
                    let progress_sender = sender.clone();
                    let mut last_progress_send = std::time::Instant::now();
                    let result = crate::download::download(
                        &client,
                        &link,
                        &destination,
                        cancel.clone(),
                        move |progress| {
                            if last_progress_send.elapsed() < std::time::Duration::from_millis(100)
                                && progress.downloaded < progress.total.unwrap_or_default()
                            {
                                return;
                            }
                            last_progress_send = std::time::Instant::now();
                            let total = progress.total.unwrap_or_default();
                            let percentage = if total > 0 {
                                progress.downloaded as f64 / total as f64 * 100.0
                            } else {
                                0.0
                            };
                            let speed = progress.bytes_per_second / 1024.0 / 1024.0;
                            let remaining = total.saturating_sub(progress.downloaded);
                            let eta = if total > progress.downloaded && progress.bytes_per_second > 0.0
                            {
                                remaining as f64 / progress.bytes_per_second
                            } else {
                                0.0
                            };
                            let status = if total > 0 {
                                format!(
                                    "{:.1}/{:.1} MB | {:.1} MB remaining | {:.1} MB/s | ETA {} | {}x | attempt {}",
                                    progress.downloaded as f64 / 1024.0 / 1024.0,
                                    total as f64 / 1024.0 / 1024.0,
                                    remaining as f64 / 1024.0 / 1024.0,
                                    speed,
                                    format_eta_seconds(eta),
                                    progress.workers,
                                    progress.attempt
                                )
                            } else {
                                format!(
                                    "{:.1} MB | {:.1} MB/s | {}x | attempt {}",
                                    progress.downloaded as f64 / 1024.0 / 1024.0,
                                    speed,
                                    progress.workers,
                                    progress.attempt
                                )
                            };
                            progress_sender
                                .send(Action::UpdateDownload(Some(percentage), Some(status)))
                                .ok();
                        },
                    )
                    .await;

                    match result {
                        Ok(crate::download::DownloadOutcome::Completed { .. }) => {
                            if let Err(error) =
                                promote_download_file(&destination, &final_destination).await
                            {
                                source_errors.push(format!("{source_label}: {error}"));
                                continue;
                            }
                            sender
                                .send(Action::DownloadCompleted(
                                    final_destination.to_string_lossy().into_owned(),
                                ))
                                .ok();
                            return;
                        }
                        Ok(crate::download::DownloadOutcome::Paused { .. }) => {
                            sender
                                .send(Action::DownloadPaused(
                                    destination.to_string_lossy().into_owned(),
                                ))
                                .ok();
                            return;
                        }
                        Err(error) => {
                            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                sender
                                    .send(Action::DownloadPaused(
                                        destination.to_string_lossy().into_owned(),
                                    ))
                                    .ok();
                                return;
                            }
                            log::error!(
                                "download of {} failed: {error}",
                                crate::logging::sanitize_url(&link)
                            );
                            source_errors.push(format!("{source_label}: {}", error.user_message()));
                        }
                    }
                }
            }
            let detail = source_errors
                .last()
                .cloned()
                .unwrap_or_else(|| "No source completed successfully.".to_string());
            sender
                .send(Action::DownloadFailed(format!(
                    "All {source_count} download sources failed. {detail}"
                )))
                .ok();
        });
        let fail_sender = self.action_sender.clone();
        let watcher = tokio::spawn(async move {
            if let Err(e) = handle.await
                && e.is_panic()
            {
                log::error!("download task panicked: {e}");
                let _ = fail_sender.send(Action::DownloadFailed(
                    "Download task failed unexpectedly".to_string(),
                ));
            }
        });
        self.request_tasks.download = Some(watcher);
    }
}

impl App {
    fn finish_cancelled_download(&mut self, path: Option<String>) {
        let display_name = path
            .as_deref()
            .and_then(|value| std::path::Path::new(value).file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .or_else(|| self.state.download_title.clone())
            .unwrap_or_else(|| "download".to_string());

        self.state.download_progress = None;
        self.state.download_status = None;
        self.state.download_title = None;
        self.state.download_queue.clear();
        self.state.download_queue_total = 0;
        self.state
            .cancel_download
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.state.notify(
            NotificationKind::Warning,
            "Download cancelled",
            format!("Cancelled {display_name}. Partial data was preserved."),
        );
        self.state.dirty = true;
    }

    pub(super) async fn handle_download(&mut self, action: Action) -> Option<()> {
        match action {
            Action::DownloadStream(subtitle_url) => {
                if self.state.is_resolving_playback {
                    return None;
                }
                self.state.is_resolving_playback = true;
                if self.current_subject_provider() == ProviderKind::FourKHdHub
                    || self.current_subject_provider() == ProviderKind::Addons
                    || self.current_subject_provider() == ProviderKind::Dramachi
                    || self.current_subject_provider().is_bdix()
                    || matches!(
                        self.current_subject_provider(),
                        ProviderKind::Videasy
                            | ProviderKind::HdBox
                            | ProviderKind::FlixHqz
                            | ProviderKind::HdToday
                            | ProviderKind::SFlix
                            | ProviderKind::MultiEmbed
                            | ProviderKind::VidCore
                            | ProviderKind::HiAnime
                            | ProviderKind::Miruro
                    )
                {
                    if let Some(release) = self.get_selected_release() {
                        let Some(first_mirror) = release.mirrors.first().cloned() else {
                            self.state.is_resolving_playback = false;
                            self.state.notify(
                                NotificationKind::Error,
                                "Download unavailable",
                                "No downloadable mirrors were found for this release.",
                            );
                            return None;
                        };
                        self.state.notify(
                            NotificationKind::Info,
                            "Preparing download",
                            format!(
                                "Resolving {} from {}...",
                                first_mirror.label,
                                release.provider.label()
                            ),
                        );
                        let client = if release.provider == ProviderKind::Addons
                            || release.provider == ProviderKind::Dramachi
                            || release.provider == ProviderKind::BdixCircleFtp
                            || release.provider == ProviderKind::BdixDhakaFlix
                            || matches!(
                                release.provider,
                                ProviderKind::Videasy
                                    | ProviderKind::HdBox
                                    | ProviderKind::FlixHqz
                                    | ProviderKind::HdToday
                                    | ProviderKind::SFlix
                                    | ProviderKind::MultiEmbed
                                    | ProviderKind::VidCore
                                    | ProviderKind::HiAnime
                                    | ProviderKind::Miruro
                            ) {
                            let sender_clone = self.action_sender.clone();
                            let max_height = Some(release.resolution_u64()).filter(|&h| h > 0);
                            let mut download_mirrors = release.mirrors.clone();
                            for mirror in &mut download_mirrors {
                                mirror.headers.retain(|(name, _)| {
                                    !name.eq_ignore_ascii_case("X-MovieBox-Subtitle")
                                });
                            }
                            sender_clone
                                .send(Action::StartDownload(
                                    subtitle_url,
                                    download_mirrors,
                                    max_height,
                                ))
                                .ok();
                            return None;
                        } else {
                            match self.service.fourk_client.clone() {
                                Some(client) => client,
                                None => {
                                    self.state.is_resolving_playback = false;
                                    self.action_sender
                                        .send(Action::SetStatus(
                                            "Error: 4KHDHub provider is unavailable".to_string(),
                                        ))
                                        .ok();
                                    return None;
                                }
                            }
                        };
                        let sender = self.action_sender.clone();
                        self.request_tasks.spawn_playback_resolve(async move {
                            let result = tokio::time::timeout(
                                std::time::Duration::from_secs(45),
                                client.resolve_download_candidates(&release),
                            )
                            .await;
                            match result {
                                Ok(Ok(candidates)) => {
                                    let mirrors = candidates
                                        .into_iter()
                                        .map(|source| crate::providers::models::SourceMirror {
                                            label: source.source_label,
                                            resolver_url: source.url,
                                            headers: source.headers,
                                            direct_file: true,
                                        })
                                        .collect();
                                    let max_height =
                                        Some(release.resolution_u64()).filter(|&h| h > 0);
                                    sender
                                        .send(Action::StartDownload(
                                            subtitle_url,
                                            mirrors,
                                            max_height,
                                        ))
                                        .ok();
                                }
                                Ok(Err(error)) => {
                                    log::error!("4KHDHub download resolve failed: {error}");
                                    sender.send(Action::PlayerExited).ok();
                                    sender
                                        .send(Action::DownloadFailed(format!(
                                            "4KHDHub: {}",
                                            error.user_message()
                                        )))
                                        .ok();
                                }
                                Err(_) => {
                                    log::error!("4KHDHub download resolve timed out");
                                    sender.send(Action::PlayerExited).ok();
                                    sender
                                        .send(Action::DownloadFailed(
                                            "4KHDHub: Timed out.".to_string(),
                                        ))
                                        .ok();
                                }
                            }
                        });
                    } else {
                        self.action_sender
                            .send(Action::StartDownload(subtitle_url, Vec::new(), None))
                            .ok();
                    }
                } else {
                    let release = self.get_selected_release();
                    let link = self.get_selected_link();
                    let mut sources = release
                        .as_ref()
                        .map(|r| r.mirrors.clone())
                        .unwrap_or_default();
                    if let Some(link) = link {
                        if sources
                            .first()
                            .map_or(true, |source| source.resolver_url != link)
                        {
                            sources.insert(
                                0,
                                crate::providers::models::SourceMirror {
                                    label: "Selected source".to_string(),
                                    resolver_url: link.clone(),
                                    // A selected URL that is not one of the resolver's
                                    // known sources must not inherit another source's headers.
                                    // Keep credentials/referers attached only to their exact URL.
                                    headers: sources
                                        .iter()
                                        .find(|source| source.resolver_url == link)
                                        .map(|source| source.headers.clone())
                                        .unwrap_or_default(),
                                    direct_file: true,
                                },
                            );
                        }
                    }
                    let max_height = release
                        .as_ref()
                        .map(|r| r.resolution_u64())
                        .filter(|&h| h > 0);
                    self.action_sender
                        .send(Action::StartDownload(subtitle_url, sources, max_height))
                        .ok();
                }
                return None;
            }
            Action::StartDownload(subtitle_url, sources, max_height) => {
                self.state.is_resolving_playback = false;
                self.start_resilient_download(subtitle_url, sources, max_height);
                return None;
            }
            Action::DownloadEpisode => {
                let subject_id = self.state.active_subject_id.clone().unwrap_or_default();
                let resource_id = self.get_selected_resource_id();

                if let Some(rid) = resource_id {
                    self.state.notify(
                        NotificationKind::Info,
                        "Preparing download",
                        "Resolving episode stream...",
                    );
                    let service = self.service.clone();
                    let sender = self.action_sender.clone();
                    let sibling_ids: Vec<String> = self
                        .state
                        .selected_details
                        .as_ref()
                        .map(|d| d.sibling_ids())
                        .unwrap_or_default();
                    let season = self.state.selected_season;
                    let episode = self.state.selected_episode;
                    self.request_tasks.spawn_playback_resolve(async move {
                        if let Ok(res) = service
                            .get_ext_captions(&subject_id, &rid, &sibling_ids, season, episode)
                            .await
                        {
                            sender.send(Action::ShowDownloadSubtitlePopup(res)).ok();
                        } else {
                            sender.send(Action::DownloadStream(None)).ok();
                        }
                    });
                } else {
                    self.action_sender.send(Action::DownloadStream(None)).ok();
                }
            }
            Action::DownloadSeason => {
                self.state.season_subtitle_preference = None;
                let season_num = self.state.selected_season;

                let season_array_idx = self
                    .state
                    .available_seasons
                    .iter()
                    .position(|s| s.number == season_num);

                if let Some(idx) = season_array_idx {
                    if idx < self.state.available_episode_numbers.len() {
                        let ep_numbers = self.state.available_episode_numbers[idx].clone();
                        self.state.download_queue.clear();

                        for ep in ep_numbers {
                            self.state.download_queue.push_back((season_num, ep));
                        }
                        self.state.download_queue_total = self.state.download_queue.len();
                        self.action_sender.send(Action::ProcessDownloadQueue).ok();
                    }
                }
            }

            Action::ProcessDownloadQueue => {
                if self.state.download_progress.is_some() {
                    return None;
                }

                if let Some((season, episode)) = self.state.download_queue.pop_front() {
                    self.state.selected_season = season;
                    self.state.selected_episode = episode;
                    let remaining = self.state.download_queue.len();
                    let total = self.state.download_queue_total;
                    let num = total - remaining;

                    let raw_title = self
                        .state
                        .selected_details
                        .as_ref()
                        .map(|details| details.title.as_str())
                        .unwrap_or(crate::download::DEFAULT_STREAM_NAME);
                    let provider = self
                        .state
                        .selected_details
                        .as_ref()
                        .map(|details| details.id.provider)
                        .unwrap_or(self.state.active_provider);
                    let safe_title = clean_download_title(provider, raw_title);

                    let base_dir =
                        crate::service::resolve_download_dir(self.state.download_dir.as_deref());
                    let (target_dir, base_name) = crate::download::resolve_media_target(
                        &base_dir,
                        &safe_title,
                        true,
                        season,
                        episode,
                    );

                    if is_media_already_downloaded(&target_dir, &base_name) {
                        self.state.notify(
                            NotificationKind::Info,
                            "Skipping episode",
                            format!(
                                "S{season:02}E{episode:02} already downloaded ({num}/{total})."
                            ),
                        );
                        self.action_sender.send(Action::ProcessDownloadQueue).ok();
                        return None;
                    }

                    self.state.notify(
                        NotificationKind::Info,
                        "Preparing episode",
                        format!("S{season:02}E{episode:02} · {num}/{total}"),
                    );

                    let subject_id = self.state.active_subject_id.clone().unwrap_or_default();

                    self.state.selected_resources.clear();
                    self.state.is_fetching_streams = true;
                    self.state.is_waiting_for_download_stream = true;

                    self.action_sender
                        .send(Action::FetchEpisodeStreams {
                            subject_id,
                            season,
                            episode,
                            force_refresh: false,
                        })
                        .ok();
                } else if self.state.download_queue_total > 0 {
                    self.state.notify(
                        NotificationKind::Success,
                        "Season downloaded",
                        format!("{} files completed.", self.state.download_queue_total),
                    );
                    self.state.download_queue_total = 0;
                }
            }

            Action::UpdateDownload(prog, stat) => {
                if self.state.download_progress != prog || self.state.download_status != stat {
                    self.state.download_progress = prog;
                    self.state.download_status = stat;
                    self.state.dirty = true;
                }
            }
            Action::DownloadCompleted(path) => {
                self.state.download_progress = Some(100.0);
                self.state.download_status = Some("Completed".into());
                let display_name = std::path::Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or(path);
                self.state.notify(
                    NotificationKind::Success,
                    "Download Complete",
                    format!("Saved {display_name}"),
                );
                let sender = self.action_sender.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    sender.send(Action::ClearDownload).ok();
                });
            }
            Action::DownloadFailed(error) => {
                if self.state.download_status.as_deref() == Some("Cancelling...") {
                    self.finish_cancelled_download(None);
                    return None;
                }
                self.state.download_progress = None;
                self.state.download_status = None;
                self.state.download_title = None;
                if self.state.download_queue_total > 0 {
                    let total = self.state.download_queue_total;
                    let remaining = self.state.download_queue.len();
                    let completed = total.saturating_sub(remaining + 1);
                    self.state.notify(
                        NotificationKind::Error,
                        "Season Download Halted",
                        format!("{completed}/{total} done: {error}"),
                    );
                } else {
                    self.state
                        .notify(NotificationKind::Error, "Download Failed", error);
                }
                self.state.download_queue.clear();
                self.state.download_queue_total = 0;
            }
            Action::DownloadPaused(path) => {
                if self.state.download_status.as_deref() == Some("Cancelling...") {
                    self.finish_cancelled_download(Some(path));
                    return None;
                }
                self.state.download_status = Some("Paused".to_string());
                if self.state.download_queue_total > 0 {
                    // ProcessDownloadQueue removes the active episode before fetching its
                    // stream. Put it back so Resume can continue this episode before the rest.
                    self.state
                        .download_queue
                        .push_front((self.state.selected_season, self.state.selected_episode));
                    let total = self.state.download_queue_total;
                    let remaining = self.state.download_queue.len();
                    let completed = total.saturating_sub(remaining);
                    self.state.notify(
                        NotificationKind::Warning,
                        "Season Download Paused",
                        format!("{completed}/{total} finished. Press R to resume."),
                    );
                } else {
                    let file_name = std::path::Path::new(&path)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or(path);
                    self.state.notify(
                        NotificationKind::Warning,
                        "Download Paused",
                        format!("Paused {file_name}. Press R to resume."),
                    );
                }
            }
            Action::ResumeDownload => {
                if self.state.download_status.as_deref() != Some("Paused") {
                    return None;
                }
                self.state.download_status = Some("Resuming...".to_string());
                self.state.download_progress = None;
                self.state
                    .cancel_download
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                if self.state.download_queue_total > 0 {
                    self.action_sender.send(Action::ProcessDownloadQueue).ok();
                } else {
                    self.action_sender.send(Action::DownloadEpisode).ok();
                }
            }
            Action::ClearDownload => {
                self.state.download_progress = None;
                self.state.download_status = None;
                self.state.download_title = None;
                if !self.state.download_queue.is_empty() {
                    self.action_sender.send(Action::ProcessDownloadQueue).ok();
                } else if self.state.download_queue_total > 0 {
                    self.state.notify(
                        NotificationKind::Success,
                        "Season downloaded",
                        format!("{} files completed.", self.state.download_queue_total),
                    );
                    self.state.download_queue_total = 0;
                }
            }
            Action::PauseDownload => {
                if self.state.download_progress.is_none()
                    || matches!(
                        self.state.download_status.as_deref(),
                        Some(
                            "Paused" | "Pausing..." | "Resuming..." | "Cancelling..." | "Completed"
                        )
                    )
                {
                    return None;
                }
                self.state
                    .cancel_download
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                self.state.download_status = Some("Pausing...".to_string());
                self.state.notify(
                    NotificationKind::Info,
                    "Pausing download",
                    "The current progress will be preserved for resume.",
                );
            }
            Action::CancelDownload => {
                if self.state.download_status.as_deref() == Some("Paused") {
                    self.finish_cancelled_download(None);
                } else if self.state.download_progress.is_some()
                    && !matches!(
                        self.state.download_status.as_deref(),
                        Some("Pausing..." | "Resuming..." | "Cancelling..." | "Completed")
                    )
                {
                    self.state
                        .cancel_download
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    self.state.download_status = Some("Cancelling...".to_string());
                    self.state.notify(
                        NotificationKind::Warning,
                        "Cancelling download",
                        "Partial data will be preserved.",
                    );
                }
            }
            _ => return None,
        }
        None
    }
}

fn subtitle_language_from_url(url: &str) -> Option<&'static str> {
    let lower = url.to_lowercase();
    if lower.contains(".en.")
        || lower.contains("_en.")
        || lower.contains("/en/")
        || lower.contains("english")
    {
        Some("en")
    } else if lower.contains(".es.")
        || lower.contains("_es.")
        || lower.contains("/es/")
        || lower.contains("spanish")
    {
        Some("es")
    } else if lower.contains(".hi.")
        || lower.contains("_hi.")
        || lower.contains("/hi/")
        || lower.contains("hindi")
    {
        Some("hi")
    } else if lower.contains(".fr.")
        || lower.contains("_fr.")
        || lower.contains("/fr/")
        || lower.contains("french")
    {
        Some("fr")
    } else if lower.contains(".de.")
        || lower.contains("_de.")
        || lower.contains("/de/")
        || lower.contains("german")
    {
        Some("de")
    } else if lower.contains(".ar.")
        || lower.contains("_ar.")
        || lower.contains("/ar/")
        || lower.contains("arabic")
    {
        Some("ar")
    } else if lower.contains(".pt.")
        || lower.contains("_pt.")
        || lower.contains("/pt/")
        || lower.contains("portuguese")
    {
        Some("pt")
    } else if lower.contains(".ru.")
        || lower.contains("_ru.")
        || lower.contains("/ru/")
        || lower.contains("russian")
    {
        Some("ru")
    } else if lower.contains(".ja.")
        || lower.contains("_ja.")
        || lower.contains("/ja/")
        || lower.contains("japanese")
    {
        Some("ja")
    } else if lower.contains(".ko.")
        || lower.contains("_ko.")
        || lower.contains("/ko/")
        || lower.contains("korean")
    {
        Some("ko")
    } else if lower.contains(".zh.")
        || lower.contains("_zh.")
        || lower.contains("/zh/")
        || lower.contains("chinese")
    {
        Some("zh")
    } else if lower.contains(".it.")
        || lower.contains("_it.")
        || lower.contains("/it/")
        || lower.contains("italian")
    {
        Some("it")
    } else if lower.contains(".bn.")
        || lower.contains("_bn.")
        || lower.contains("/bn/")
        || lower.contains("bengali")
    {
        Some("bn")
    } else {
        None
    }
}

fn is_media_already_downloaded(target_dir: &std::path::Path, base_name: &str) -> bool {
    let extensions = ["mp4", "mkv", "webm", "ts"];
    for ext in extensions {
        let final_file = target_dir.join(format!("{base_name}.{ext}"));
        if final_file.exists() {
            let part_json = target_dir.join(format!("{base_name}.{ext}.part.json"));
            let part_file = target_dir.join(format!("{base_name}.{ext}.part"));
            let part_0 = target_dir.join(format!("{base_name}.{ext}.part.0"));
            if !part_json.exists() && !part_file.exists() && !part_0.exists() {
                if let Ok(metadata) = std::fs::metadata(&final_file) {
                    if metadata.len() > 1024 * 1024 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn normalize_unc(p: std::path::PathBuf) -> std::path::PathBuf {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return std::path::PathBuf::from(stripped);
        }
    }
    p
}

fn source_partial_destination(
    target_dir: &std::path::Path,
    base_name: &str,
    extension: &str,
    source: &crate::providers::models::SourceMirror,
) -> std::path::PathBuf {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(source.resolver_url.as_bytes());
    hasher.update([0, u8::from(source.direct_file)]);
    // Header order is not semantically significant. Canonicalize the pairs so a
    // provider returning the same source with reordered headers can resume it.
    let mut headers = source
        .headers
        .iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value.clone()))
        .collect::<Vec<_>>();
    headers.sort_unstable();
    for (name, value) in headers {
        hasher.update([0]);
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(value.as_bytes());
    }
    let digest = hasher.finalize();
    let fingerprint = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    target_dir.join(format!("{base_name}.source-{fingerprint}.{extension}"))
}

async fn promote_download_file(
    source: &std::path::Path,
    destination: &std::path::Path,
) -> Result<(), String> {
    let metadata = tokio::fs::metadata(source)
        .await
        .map_err(|error| format!("source output is missing: {error}"))?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err("source produced an empty or invalid output file".to_string());
    }
    if tokio::fs::rename(source, destination).await.is_ok() {
        return Ok(());
    }

    let destination_metadata = match tokio::fs::symlink_metadata(destination).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("cannot finalize downloaded file: {error}"));
        }
        Err(error) => return Err(format!("cannot inspect existing destination: {error}")),
    };
    if !destination_metadata.file_type().is_file() {
        return Err("cannot replace destination: existing path is not a file".to_string());
    }

    // Windows cannot rename over an existing file. Move the old file aside
    // first and restore it if promoting the completed source fails.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let backup = destination.with_extension(format!(
        "{}.backup-{}-{stamp}",
        destination
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("download"),
        std::process::id()
    ));
    tokio::fs::rename(destination, &backup)
        .await
        .map_err(|error| format!("cannot preserve existing destination: {error}"))?;

    match tokio::fs::rename(source, destination).await {
        Ok(()) => {
            let _ = tokio::fs::remove_file(backup).await;
            Ok(())
        }
        Err(replace_error) => {
            if let Err(restore_error) = tokio::fs::rename(&backup, destination).await {
                return Err(format!(
                    "cannot finalize downloaded file: {replace_error}; previous file remains at {}: {restore_error}",
                    backup.display()
                ));
            }
            Err(format!("cannot finalize downloaded file: {replace_error}"))
        }
    }
}

async fn prepare_target_dir(
    base_dir: &std::path::Path,
    target_dir: &std::path::Path,
) -> Result<(), String> {
    tokio::fs::create_dir_all(base_dir)
        .await
        .map_err(|error| format!("Cannot create download root: {error}"))?;
    let resolved_base = normalize_unc(
        tokio::fs::canonicalize(base_dir)
            .await
            .map_err(|error| format!("Invalid download root: {error}"))?,
    );

    // Validate the nearest existing ancestor before creating anything. This prevents
    // create_dir_all from writing through an existing symlink outside the download root.
    let mut existing_ancestor = target_dir;
    let resolved_ancestor = loop {
        match tokio::fs::canonicalize(existing_ancestor).await {
            Ok(path) => break normalize_unc(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                existing_ancestor = existing_ancestor.parent().ok_or_else(|| {
                    "Invalid download destination path: no existing parent.".to_string()
                })?;
            }
            Err(error) => {
                return Err(format!("Invalid download destination path: {error}"));
            }
        }
    };
    if !resolved_ancestor.starts_with(&resolved_base) {
        return Err(
            "Download blocked: destination path is outside download directory.".to_string(),
        );
    }

    tokio::fs::create_dir_all(target_dir)
        .await
        .map_err(|error| format!("Cannot create download directory: {error}"))?;
    let resolved_dest = normalize_unc(
        tokio::fs::canonicalize(target_dir)
            .await
            .map_err(|error| format!("Invalid download destination path: {error}"))?,
    );
    if !resolved_dest.starts_with(&resolved_base) {
        return Err(
            "Download blocked: destination path is outside download directory.".to_string(),
        );
    }
    Ok(())
}
pub(crate) fn clean_ytdlp_error(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches("ERROR:").trim();
    let stripped = if let Some(rest) = trimmed.strip_prefix('[')
        && let Some((_, after_bracket)) = rest.split_once(']')
    {
        let after = after_bracket.trim();
        if let Some((_, msg)) = after.split_once(": ") {
            msg.trim()
        } else {
            after
        }
    } else {
        trimmed
    };
    let lower = stripped.to_ascii_lowercase();
    if lower.contains("http error 403") || lower.contains("403: forbidden") {
        return "Server refused download (HTTP 403).".to_string();
    }
    if lower.contains("http error 404") || lower.contains("404: not found") {
        return "Stream file not found (HTTP 404).".to_string();
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return "Connection timed out.".to_string();
    }
    if lower.contains("ffmpeg") || lower.contains("ffprobe") {
        return "Missing ffmpeg for DASH stream muxing.".to_string();
    }
    crate::tui::text::truncate_width(stripped, 64).into_owned()
}

pub(super) fn format_eta_seconds(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "0s".to_string();
    }

    let mut remaining = seconds.ceil() as u64;
    let days = remaining / 86_400;
    remaining %= 86_400;
    let hours = remaining / 3_600;
    remaining %= 3_600;
    let minutes = remaining / 60;
    let secs = remaining % 60;

    let mut parts = Vec::with_capacity(4);
    if days > 0 {
        parts.push(format!("{days}d"));
    }
    if hours > 0 {
        parts.push(format!("{hours}h"));
    }
    if minutes > 0 {
        parts.push(format!("{minutes}m"));
    }
    if secs > 0 {
        parts.push(format!("{secs}s"));
    }
    if parts.is_empty() {
        parts.push("0s".to_string());
    }
    parts.join(" ")
}

fn parse_eta_seconds(raw: &str) -> Option<f64> {
    let value = raw.trim().trim_end_matches(['s', 'S']);
    if value.contains(':') {
        let parts = value
            .split(':')
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let seconds = match parts.as_slice() {
            [minutes, seconds] if *seconds < 60 => {
                minutes.checked_mul(60)?.checked_add(*seconds)?
            }
            [hours, minutes, seconds] if *minutes < 60 && *seconds < 60 => hours
                .checked_mul(3_600)?
                .checked_add(minutes.checked_mul(60)?)?
                .checked_add(*seconds)?,
            [days, hours, minutes, seconds] if *hours < 24 && *minutes < 60 && *seconds < 60 => {
                days.checked_mul(86_400)?
                    .checked_add(hours.checked_mul(3_600)?)?
                    .checked_add(minutes.checked_mul(60)?)?
                    .checked_add(*seconds)?
            }
            _ => return None,
        };
        Some(seconds as f64)
    } else {
        let seconds = value.parse::<f64>().ok()?;
        (seconds.is_finite() && seconds >= 0.0).then_some(seconds)
    }
}

fn format_ytdlp_eta(raw: &str) -> Option<String> {
    parse_eta_seconds(raw).map(format_eta_seconds)
}

pub(crate) fn parse_ytdlp_progress(line: &str) -> Option<(f64, String)> {
    if !line.contains("[download]") || line.contains("Destination:") {
        return None;
    }
    let trimmed = line.split("[download]").nth(1)?.trim();
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.is_empty() {
        return None;
    }

    let pct_str = words.iter().find(|w| w.ends_with('%'))?;
    let pct: f64 = pct_str.trim_end_matches('%').parse().ok()?;
    // External downloader output must not inject NaN, infinity, or out-of-range
    // values into the TUI progress state and its rendering calculations.
    if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
        return None;
    }

    if trimmed.contains(" in ") {
        let size = words
            .iter()
            .position(|&w| w == "of")
            .and_then(|idx| words.get(idx + 1))
            .copied()
            .unwrap_or("");
        let duration = words
            .iter()
            .position(|&w| w == "in")
            .and_then(|idx| words.get(idx + 1))
            .copied()
            .unwrap_or("");
        if !size.is_empty() && !duration.is_empty() {
            let formatted_duration =
                format_ytdlp_eta(duration).unwrap_or_else(|| duration.to_string());
            return Some((pct, format!("{size} in {formatted_duration}")));
        }
    }

    let mut size_parts = Vec::new();
    let mut speed = "";
    let mut eta = "";

    if let Some(of_idx) = words.iter().position(|&w| w == "of") {
        let at_idx = words
            .iter()
            .skip(of_idx + 1)
            .position(|&w| w == "at")
            .map(|rel| of_idx + 1 + rel)
            .unwrap_or(words.len());
        for &w in &words[of_idx + 1..at_idx] {
            let clean = w.trim_matches('~').trim();
            if !clean.is_empty() {
                size_parts.push(clean);
            }
        }
    }

    if let Some(at_idx) = words.iter().position(|&w| w == "at") {
        if let Some(&s) = words.get(at_idx + 1) {
            speed = s;
        }
    }

    if let Some(eta_idx) = words.iter().position(|&w| w == "ETA") {
        if let Some(&e) = words.get(eta_idx + 1) {
            let clean_eta = e.trim_end_matches(['(', ')', ',']);
            if !clean_eta.eq_ignore_ascii_case("unknown") {
                eta = clean_eta;
            }
        }
    }

    let size = size_parts.join(" ");
    let mut parts = Vec::new();
    if !size.is_empty() {
        parts.push(size);
    }
    if !speed.is_empty() {
        parts.push(speed.to_string());
    }
    if !eta.is_empty() {
        let formatted = format_ytdlp_eta(eta).unwrap_or_else(|| eta.to_string());
        parts.push(format!("ETA {formatted}"));
    }

    let status = if parts.is_empty() {
        trimmed.to_string()
    } else {
        parts.join(" | ")
    };

    Some((pct, status))
}

#[cfg(test)]
mod tests {
    use crate::providers::models::{ProviderKind, Release, SourceMirror};
    use crate::tui::action::Action;
    use crate::tui::app::App;
    use crate::tui::overlay::NotificationKind;
    use crate::tui::state::Screen;

    #[tokio::test]
    async fn test_confirm_download_episode_emits_resolving_stream_notification() {
        let mut app = App::new();
        app.state.active_screen = Screen::Details;
        app.state.selected_resources = vec![Release {
            provider: ProviderKind::MovieBox,
            filename: "Episode.mkv".to_string(),
            quality: Some("1080p".to_string()),
            codec: Some("hevc".to_string()),
            language: None,
            size_bytes: Some(1024),
            season: Some(1),
            episode: Some(1),
            mirrors: vec![SourceMirror {
                label: "Direct".to_string(),
                resolver_url: "https://example.com/stream.mp4".to_string(),
                headers: vec![],
                direct_file: true,
            }],
            resource_id: Some("98765".to_string()),
        }];
        app.state.resource_list_state.select(Some(0));

        app.handle_download(Action::DownloadEpisode).await;

        let notif = app.state.notifications.back().expect("notification posted");
        assert_eq!(notif.kind, NotificationKind::Info);
        assert_eq!(notif.title, "Preparing download");
        assert_eq!(notif.message, "Resolving episode stream...");
    }

    #[tokio::test]
    async fn test_download_stream_missing_mirror_reports_downloadable_error() {
        let mut app = App::new();
        app.state.active_provider = ProviderKind::FourKHdHub;
        app.state.active_screen = Screen::Details;
        app.state.selected_resources = vec![Release {
            provider: ProviderKind::FourKHdHub,
            filename: "Unavailable.mkv".to_string(),
            quality: Some("1080p".to_string()),
            codec: Some("hevc".to_string()),
            language: None,
            size_bytes: Some(1024),
            season: None,
            episode: None,
            mirrors: vec![],
            resource_id: None,
        }];
        app.state.resource_list_state.select(Some(0));

        app.handle_download(Action::DownloadStream(None)).await;

        let notif = app.state.notifications.back().expect("notification posted");
        assert_eq!(notif.kind, NotificationKind::Error);
        assert_eq!(notif.title, "Download unavailable");
        assert_eq!(
            notif.message,
            "No downloadable mirrors were found for this release."
        );
    }
    #[test]
    fn test_season_download_title_cleaning_is_provider_aware() {
        assert_eq!(
            super::clean_download_title(ProviderKind::MovieBox, "Film - Hindi Dub"),
            "Film"
        );
        assert_eq!(
            super::clean_download_title(ProviderKind::FourKHdHub, "Film - Hindi Dub"),
            "Film - Hindi Dub"
        );
        assert_eq!(
            super::clean_download_title(ProviderKind::BdixCircleFtp, "Director's Cut (Extended)"),
            "Director's Cut (Extended)"
        );
    }

    #[tokio::test]
    async fn promoting_download_replaces_existing_file_without_losing_output() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source.partial");
        let destination = temp.path().join("movie.mp4");
        tokio::fs::write(&source, b"new completed movie")
            .await
            .unwrap();
        tokio::fs::write(&destination, b"old movie").await.unwrap();

        super::promote_download_file(&source, &destination)
            .await
            .unwrap();

        assert_eq!(
            tokio::fs::read(&destination).await.unwrap(),
            b"new completed movie"
        );
        assert!(!source.exists());
        let remaining = std::fs::read_dir(temp.path())
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .collect::<Vec<_>>();
        assert_eq!(remaining.len(), 1, "temporary backup should be removed");
    }

    #[tokio::test]
    async fn missing_source_preserves_the_previous_destination() {
        let temp = tempfile::tempdir().unwrap();
        let missing_source = temp.path().join("missing.partial");
        let destination = temp.path().join("movie.mp4");
        tokio::fs::write(&destination, b"previous valid movie")
            .await
            .unwrap();

        let error = super::promote_download_file(&missing_source, &destination)
            .await
            .unwrap_err();

        assert!(error.contains("source output is missing"));
        assert_eq!(
            tokio::fs::read(&destination).await.unwrap(),
            b"previous valid movie",
            "failed promotion must restore the previous completed download"
        );
        let remaining = std::fs::read_dir(temp.path())
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .collect::<Vec<_>>();
        assert_eq!(
            remaining.len(),
            1,
            "restored backup must not be left behind"
        );
    }

    #[test]
    fn source_partial_paths_are_stable_and_isolated() {
        let dir = std::path::Path::new("downloads");
        let first = SourceMirror {
            label: "mirror one".to_string(),
            resolver_url: "https://cdn-one.example/video.mp4".to_string(),
            headers: vec![(
                "Referer".to_string(),
                "https://provider.example".to_string(),
            )],
            direct_file: true,
        };
        let second = SourceMirror {
            label: "mirror two".to_string(),
            resolver_url: "https://cdn-two.example/video.mp4".to_string(),
            headers: vec![(
                "Referer".to_string(),
                "https://provider.example".to_string(),
            )],
            direct_file: true,
        };
        let same_url_different_headers = SourceMirror {
            label: "mirror one with another session".to_string(),
            resolver_url: first.resolver_url.clone(),
            headers: vec![("Cookie".to_string(), "session=other".to_string())],
            direct_file: true,
        };
        let reordered_headers = SourceMirror {
            label: "mirror one with reordered headers".to_string(),
            resolver_url: first.resolver_url.clone(),
            headers: vec![
                ("user-agent".to_string(), "MovieBox test".to_string()),
                (
                    "referer".to_string(),
                    "https://provider.example".to_string(),
                ),
            ],
            direct_file: true,
        };
        let original_with_two_headers = SourceMirror {
            label: "mirror one".to_string(),
            resolver_url: first.resolver_url.clone(),
            headers: vec![
                (
                    "Referer".to_string(),
                    "https://provider.example".to_string(),
                ),
                ("User-Agent".to_string(), "MovieBox test".to_string()),
            ],
            direct_file: true,
        };
        let different_mode = SourceMirror {
            label: "mirror one resolved as non-direct".to_string(),
            resolver_url: first.resolver_url.clone(),
            headers: first.headers.clone(),
            direct_file: false,
        };

        let first_path = super::source_partial_destination(dir, "Film", "mp4", &first);
        assert_eq!(
            first_path,
            super::source_partial_destination(dir, "Film", "mp4", &first)
        );
        assert_ne!(
            first_path,
            super::source_partial_destination(dir, "Film", "mp4", &second)
        );
        assert_ne!(
            first_path,
            super::source_partial_destination(dir, "Film", "mp4", &same_url_different_headers)
        );
        assert_eq!(
            super::source_partial_destination(dir, "Film", "mp4", &original_with_two_headers),
            super::source_partial_destination(dir, "Film", "mp4", &reordered_headers),
            "header ordering must not invalidate an otherwise identical partial"
        );
        assert_ne!(
            first_path,
            super::source_partial_destination(dir, "Film", "mp4", &different_mode),
            "direct-file and resolved-source modes must not share partial data"
        );
    }

    #[test]
    fn eta_formatter_shows_only_required_units() {
        assert_eq!(super::format_eta_seconds(42.0), "42s");
        assert_eq!(super::format_eta_seconds(60.0), "1m");
        assert_eq!(super::format_eta_seconds(3_728.0), "1h 2m 8s");
        assert_eq!(super::format_eta_seconds(90_061.0), "1d 1h 1m 1s");
        assert_eq!(super::format_eta_seconds(f64::INFINITY), "0s");
    }

    #[test]
    fn test_parse_ytdlp_progress_variants() {
        let line1 = "[download]   0.0% of ~   5.19MiB at      0.00B/s ETA Unknown (frag 0/1676)";
        let res1 = super::parse_ytdlp_progress(line1);
        assert!(res1.is_some());
        let (pct1, status1) = res1.unwrap();
        assert!((pct1 - 0.0).abs() < f64::EPSILON);
        assert_eq!(status1, "5.19MiB | 0.00B/s");
        assert!(!status1.contains('~'));
        assert!(!status1.contains("Unknown"));
        assert!(!status1.contains("(frag"));

        let line2 = "[download]  45.2% of ~ 1.45GiB at 12.3MiB/s ETA 00:45 (frag 500/1676)";
        let res2 = super::parse_ytdlp_progress(line2);
        assert!(res2.is_some());
        let (pct2, status2) = res2.unwrap();
        assert!((pct2 - 45.2).abs() < f64::EPSILON);
        assert_eq!(status2, "1.45GiB | 12.3MiB/s | ETA 45s");

        let line3 = "[download] 100% of 1.45GiB in 02:15";
        let res3 = super::parse_ytdlp_progress(line3);
        assert!(res3.is_some());
        let (pct3, status3) = res3.unwrap();
        assert!((pct3 - 100.0).abs() < f64::EPSILON);
        assert_eq!(status3, "1.45GiB in 2m 15s");

        let line_non = "[generic] Extracting URL: https://example.com/index.mpd";
        assert!(super::parse_ytdlp_progress(line_non).is_none());

        let line_dest = "[download] Destination: /tmp/test.mp4";
        assert!(super::parse_ytdlp_progress(line_dest).is_none());

        for malformed in [
            "[download] NaN% of 1.0MiB at 1.0MiB/s ETA 00:01",
            "[download] inf% of 1.0MiB at 1.0MiB/s ETA 00:01",
            "[download] -1% of 1.0MiB at 1.0MiB/s ETA 00:01",
            "[download] 100.1% of 1.0MiB at 1.0MiB/s ETA 00:01",
        ] {
            assert!(
                super::parse_ytdlp_progress(malformed).is_none(),
                "malformed progress must be ignored: {malformed}"
            );
        }
    }

    #[test]
    fn test_clean_ytdlp_error_extracts_concise_reason() {
        assert_eq!(
            super::clean_ytdlp_error(
                "ERROR: [generic] index: Unable to download webpage: HTTP Error 403: Forbidden"
            ),
            "Server refused download (HTTP 403)."
        );
        assert_eq!(
            super::clean_ytdlp_error(
                "ERROR: You have requested merging of multiple formats but ffmpeg is not installed"
            ),
            "Missing ffmpeg for DASH stream muxing."
        );
    }

    #[tokio::test]
    async fn test_download_stream_forwards_mirror_headers() {
        let mut app = App::new();
        app.state.active_provider = ProviderKind::MovieBox;
        app.state.active_screen = Screen::Details;
        app.state.selected_resources = vec![Release {
            provider: ProviderKind::MovieBox,
            filename: "Movie.mp4".to_string(),
            quality: Some("1080p".to_string()),
            codec: Some("hevc".to_string()),
            language: None,
            size_bytes: Some(1024),
            season: None,
            episode: None,
            mirrors: vec![
                SourceMirror {
                    label: "H.265".to_string(),
                    resolver_url: "https://example.com/dash/123/index.mpd".to_string(),
                    headers: vec![
                        ("Cookie".to_string(), "CloudFront-Policy=xyz".to_string()),
                        ("Referer".to_string(), "https://sportslive.wine".to_string()),
                    ],
                    direct_file: true,
                },
                SourceMirror {
                    label: "H.265 backup".to_string(),
                    resolver_url: "https://backup.example/video.mp4".to_string(),
                    headers: vec![("Referer".to_string(), "https://backup.example".to_string())],
                    direct_file: true,
                },
            ],
            resource_id: Some("12345".to_string()),
        }];
        app.state.resource_list_state.select(Some(0));

        app.handle_download(Action::DownloadStream(None)).await;

        let dispatched = app.action_receiver.try_recv().expect("action dispatched");
        match dispatched {
            Action::StartDownload(_, sources, max_height) => {
                assert_eq!(max_height, Some(1080));
                assert_eq!(sources.len(), 2);
                assert_eq!(
                    sources[0].resolver_url,
                    "https://example.com/dash/123/index.mpd"
                );
                assert_eq!(sources[0].headers.len(), 2);
                assert_eq!(sources[0].headers[0].0, "Cookie");
                assert_eq!(sources[0].headers[0].1, "CloudFront-Policy=xyz");
                assert_eq!(sources[0].headers[1].0, "Referer");
                assert_eq!(sources[0].headers[1].1, "https://sportslive.wine");
                assert_eq!(sources[1].resolver_url, "https://backup.example/video.mp4");
                assert_eq!(sources[1].headers[0].1, "https://backup.example");
            }
            other => panic!("expected StartDownload, got {:?}", other),
        }
    }
    #[tokio::test]
    async fn test_download_stream_respects_highlighted_resolution() {
        let mut app = App::new();
        app.state.active_provider = ProviderKind::MovieBox;
        app.state.active_screen = Screen::Details;
        app.state.selected_resources = vec![
            Release {
                provider: ProviderKind::MovieBox,
                filename: "Ek Deewane Ki Deewaniyat 1080p HEVC".to_string(),
                quality: Some("1080p".to_string()),
                codec: Some("hevc".to_string()),
                language: None,
                size_bytes: Some(1_600_000_000),
                season: None,
                episode: None,
                mirrors: vec![SourceMirror {
                    label: "1080p HEVC".to_string(),
                    resolver_url: "https://example.com/dash/123/index.mpd".to_string(),
                    headers: vec![],
                    direct_file: true,
                }],
                resource_id: Some("123".to_string()),
            },
            Release {
                provider: ProviderKind::MovieBox,
                filename: "Ek Deewane Ki Deewaniyat 720p HEVC".to_string(),
                quality: Some("720p".to_string()),
                codec: Some("hevc".to_string()),
                language: None,
                size_bytes: Some(839_000_000),
                season: None,
                episode: None,
                mirrors: vec![SourceMirror {
                    label: "720p HEVC".to_string(),
                    resolver_url: "https://example.com/dash/123/index.mpd".to_string(),
                    headers: vec![],
                    direct_file: true,
                }],
                resource_id: Some("123".to_string()),
            },
            Release {
                provider: ProviderKind::MovieBox,
                filename: "Ek Deewane Ki Deewaniyat 480p HEVC".to_string(),
                quality: Some("480p".to_string()),
                codec: Some("hevc".to_string()),
                language: None,
                size_bytes: Some(438_000_000),
                season: None,
                episode: None,
                mirrors: vec![SourceMirror {
                    label: "480p HEVC".to_string(),
                    resolver_url: "https://example.com/dash/123/index.mpd".to_string(),
                    headers: vec![],
                    direct_file: true,
                }],
                resource_id: Some("123".to_string()),
            },
        ];

        app.state.resource_list_state.select(Some(2));
        assert_eq!(
            app.get_selected_release().unwrap().quality.as_deref(),
            Some("480p")
        );

        app.handle_download(Action::DownloadStream(None)).await;

        let dispatched = app.action_receiver.try_recv().expect("action dispatched");
        match dispatched {
            Action::StartDownload(_, sources, max_height) => {
                assert_eq!(
                    sources[0].resolver_url,
                    "https://example.com/dash/123/index.mpd"
                );
                assert_eq!(max_height, Some(480));
                let format_spec = crate::player::ytdlp_format_selector(max_height);
                assert_eq!(
                    format_spec,
                    "bestvideo[height<=480]+bestaudio/best[height<=480]/bestvideo+bestaudio/best"
                );
            }
            other => panic!("expected StartDownload, got {:?}", other),
        }
        app.state.is_resolving_playback = false;
        app.state.resource_list_state.select(Some(1));
        assert_eq!(
            app.get_selected_release().unwrap().quality.as_deref(),
            Some("720p")
        );

        app.handle_download(Action::DownloadStream(None)).await;

        let dispatched = app.action_receiver.try_recv().expect("action dispatched");
        match dispatched {
            Action::StartDownload(_, _, max_height) => {
                assert_eq!(max_height, Some(720));
                let format_spec = crate::player::ytdlp_format_selector(max_height);
                assert_eq!(
                    format_spec,
                    "bestvideo[height<=720]+bestaudio/best[height<=720]/bestvideo+bestaudio/best"
                );
            }
            other => panic!("expected StartDownload, got {:?}", other),
        }
    }

    #[test]
    fn test_ytdlp_format_selector_specs() {
        assert_eq!(
            crate::player::ytdlp_format_selector(Some(480)),
            "bestvideo[height<=480]+bestaudio/best[height<=480]/bestvideo+bestaudio/best"
        );
        assert_eq!(
            crate::player::ytdlp_format_selector(Some(720)),
            "bestvideo[height<=720]+bestaudio/best[height<=720]/bestvideo+bestaudio/best"
        );
        assert_eq!(
            crate::player::ytdlp_format_selector(Some(1080)),
            "bestvideo[height<=1080]+bestaudio/best[height<=1080]/bestvideo+bestaudio/best"
        );
        assert_eq!(
            crate::player::ytdlp_format_selector(None),
            "bestvideo+bestaudio/best"
        );
        assert_eq!(
            crate::player::ytdlp_format_selector(Some(0)),
            "bestvideo+bestaudio/best"
        );
    }
    #[test]
    fn test_download_directory_and_filename_conventions() {
        let base_dir = std::path::PathBuf::from("/tmp/MovieBox-TUI");

        let movie_title = "Ek Deewane Ki Deewaniyat";
        let (movie_target, movie_base) =
            crate::download::resolve_media_target(&base_dir, movie_title, false, 1, 1);
        let movie_file = movie_target.join(format!("{movie_base}.mp4"));
        let movie_sub = movie_target.join(format!("{movie_base}.en.srt"));

        let expected_movie_file = base_dir
            .join("Movies")
            .join(movie_title)
            .join(format!("{movie_title}.mp4"));
        let expected_movie_sub = base_dir
            .join("Movies")
            .join(movie_title)
            .join(format!("{movie_title}.en.srt"));
        assert_eq!(movie_file, expected_movie_file);
        assert_eq!(movie_sub, expected_movie_sub);

        let series_title = "Breaking Bad";
        let season: usize = 1;
        let episode: usize = 1;
        let (series_target, base_name) =
            crate::download::resolve_media_target(&base_dir, series_title, true, season, episode);
        let series_file = series_target.join(format!("{base_name}.mp4"));
        let series_sub = series_target.join(format!("{base_name}.en.srt"));

        let expected_series_file = base_dir
            .join("Series")
            .join(series_title)
            .join(format!("Season {season}"))
            .join(format!("{base_name}.mp4"));
        let expected_series_sub = base_dir
            .join("Series")
            .join(series_title)
            .join(format!("Season {season}"))
            .join(format!("{base_name}.en.srt"));
        assert_eq!(series_file, expected_series_file);
        assert_eq!(series_sub, expected_series_sub);
    }
    #[tokio::test]
    async fn test_process_download_queue_sets_waiting_flag_without_immediate_download() {
        let mut app = App::new();
        app.state.active_screen = Screen::Details;
        app.state.active_subject_id = Some("test_subject".to_string());
        app.state.download_queue.push_back((2, 1));
        app.state.download_queue_total = 1;

        app.handle_download(Action::ProcessDownloadQueue).await;

        assert!(app.state.is_waiting_for_download_stream);
        assert!(app.state.is_fetching_streams);

        let mut fetched = false;
        let mut downloaded = false;
        while let Ok(action) = app.action_receiver.try_recv() {
            match action {
                Action::FetchEpisodeStreams {
                    season, episode, ..
                } => {
                    assert_eq!(season, 2);
                    assert_eq!(episode, 1);
                    fetched = true;
                }
                Action::DownloadStream(_) => {
                    downloaded = true;
                }
                _ => {}
            }
        }
        assert!(fetched);
        assert!(!downloaded);
    }

    #[tokio::test]
    async fn test_cancel_active_download_preserves_partial_and_clears_queue() {
        let mut app = App::new();
        app.state.download_progress = Some(42.0);
        app.state.download_title = Some("Test Movie".to_string());
        app.state.download_queue.push_back((1, 2));
        app.state.download_queue_total = 2;

        app.handle_download(Action::CancelDownload).await;
        assert_eq!(app.state.download_status.as_deref(), Some("Cancelling..."));
        assert!(
            app.state
                .cancel_download
                .load(std::sync::atomic::Ordering::SeqCst)
        );

        app.handle_download(Action::DownloadPaused("/tmp/Test Movie.mp4".to_string()))
            .await;
        assert!(app.state.download_progress.is_none());
        assert!(app.state.download_status.is_none());
        assert!(app.state.download_title.is_none());
        assert!(app.state.download_queue.is_empty());
        assert_eq!(app.state.download_queue_total, 0);
        assert_eq!(
            app.state.notifications.back().unwrap().title,
            "Download cancelled"
        );
    }

    #[tokio::test]
    async fn test_cancel_paused_download_clears_controls_without_deleting_partial() {
        let mut app = App::new();
        app.state.download_status = Some("Paused".to_string());
        app.state.download_progress = Some(42.0);
        app.state.download_title = Some("Test Movie".to_string());

        app.handle_download(Action::CancelDownload).await;

        assert!(app.state.download_progress.is_none());
        assert!(app.state.download_status.is_none());
        assert!(app.state.download_title.is_none());
        assert!(
            !app.state
                .cancel_download
                .load(std::sync::atomic::Ordering::SeqCst)
        );
        assert_eq!(
            app.state.notifications.back().unwrap().title,
            "Download cancelled"
        );
    }

    #[tokio::test]
    async fn test_paused_season_download_keeps_queue_and_resumes_current_episode() {
        let mut app = App::new();
        let download_root = tempfile::tempdir().unwrap();
        let chosen_download_dir = download_root.path().join("Chosen Downloads");
        app.state.download_dir = Some(chosen_download_dir.clone());
        app.state.selected_season = 2;
        app.state.selected_episode = 4;
        app.state.download_progress = Some(42.0);
        app.state.download_queue.push_back((2, 5));
        app.state.download_queue_total = 3;
        app.state
            .cancel_download
            .store(true, std::sync::atomic::Ordering::SeqCst);

        app.handle_download(Action::DownloadPaused(
            "/tmp/Breaking Bad - S02E04.mp4".to_string(),
        ))
        .await;

        assert_eq!(
            app.state.download_queue.front(),
            Some(&(2, 4)),
            "the interrupted episode must be retried first"
        );
        assert_eq!(app.state.download_queue.len(), 2);
        assert_eq!(app.state.download_queue_total, 3);
        assert_eq!(app.state.download_status.as_deref(), Some("Paused"));
        assert_eq!(app.state.download_progress, Some(42.0));

        app.handle_download(Action::ResumeDownload).await;

        assert!(matches!(
            app.action_receiver.try_recv().ok(),
            Some(Action::ProcessDownloadQueue)
        ));
        assert_eq!(app.state.download_status.as_deref(), Some("Resuming..."));
        assert_eq!(
            app.state.download_dir.as_deref(),
            Some(chosen_download_dir.as_path()),
            "resuming a season must retain the folder explicitly chosen by the user"
        );
        assert!(
            !app.state
                .cancel_download
                .load(std::sync::atomic::Ordering::SeqCst),
            "resume must clear the pause cancellation signal before restarting"
        );
    }

    #[tokio::test]
    async fn test_prepare_target_dir_creates_nested_directory_inside_download_root() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("Downloads");
        let target = base.join("Series").join("Example").join("Season 1");

        super::prepare_target_dir(&base, &target).await.unwrap();

        assert!(target.is_dir());
        let canonical_base = tokio::fs::canonicalize(&base).await.unwrap();
        let canonical_target = tokio::fs::canonicalize(&target).await.unwrap();
        assert!(canonical_target.starts_with(canonical_base));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_prepare_target_dir_rejects_symlink_escape_from_download_root() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("Downloads");
        let outside = temp.path().join("Outside");
        tokio::fs::create_dir_all(&base).await.unwrap();
        tokio::fs::create_dir_all(&outside).await.unwrap();

        std::os::unix::fs::symlink(&outside, base.join("Linked")).unwrap();
        let target = base.join("Linked").join("Series");

        let result = super::prepare_target_dir(&base, &target).await;

        assert!(matches!(result, Err(message) if message.contains("outside download directory")));
        assert!(
            !outside.join("Series").exists(),
            "validation must reject the symlink before creating folders outside the download root"
        );
    }

    #[tokio::test]
    async fn test_prepare_target_dir_rejects_parent_directory_escape() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("Downloads");
        let outside = temp.path().join("Outside");
        tokio::fs::create_dir_all(&base).await.unwrap();
        let target = base.join("..").join("Outside").join("Series");

        let result = super::prepare_target_dir(&base, &target).await;

        assert!(matches!(result, Err(message) if message.contains("outside download directory")));
        assert!(!outside.join("Series").exists());
    }
}
