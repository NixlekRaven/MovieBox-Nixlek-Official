use super::App;
use crate::providers::models::ProviderKind;
use crate::tui::{
    action::Action,
    event::EventHandler,
    state::{InputMode, Screen},
};
use ratatui::{Frame, layout::Rect};
use std::time::Duration;

enum ForcedProtocol {
    None,
    Type(ratatui_image::picker::ProtocolType),
}

impl App {
    pub async fn run<B: ratatui::backend::Backend>(
        &mut self,
        terminal: &mut ratatui::Terminal<B>,
    ) -> std::io::Result<()>
    where
        std::io::Error: From<<B as ratatui::backend::Backend>::Error>,
    {
        let should_probe = self.state.image_supported;
        if self.state.image_picker.is_none() && should_probe {
            self.probe_terminal().await;
            Self::drain_probe_replies().await;
        }

        let mut events = EventHandler::new(Duration::from_millis(100));
        // Poll local interface counters in the background; never run a speed test.
        let network_sender = self.action_sender.clone();
        tokio::spawn(async move {
            let mut monitor = crate::tui::network::NetworkMonitor::default();
            let mut ticker = tokio::time::interval(Duration::from_secs(2));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                // Keep samples on a two-second cadence instead of waiting two seconds
                // after each probe (which can itself take up to 1.2 seconds).
                ticker.tick().await;
                let snapshot = monitor.sample().await;
                if network_sender
                    .send(Action::NetworkStatsUpdated(snapshot))
                    .is_err()
                {
                    break;
                }
            }
        });

        if self.state.active_provider == ProviderKind::MovieBox {
            let client = self.service.client.clone();
            tokio::spawn(async move {
                let _ = client.init().await;
            });
        }

        if !self.state.bdix_probed {
            self.action_sender.send(Action::CheckBdixNetwork).ok();
        }

        // Check on every launch when automatic updates are enabled; hourly throttling
        // could leave users on an old build after reopening the application.
        if self.state.auto_update {
            self.state.manual_update_check = false;
            self.action_sender.send(Action::CheckForUpdates).ok();
        }
        self.state.active_screen = Screen::Home;

        self.state.available_players = crate::tui::player::detect();
        if crate::player::has_graphical_display()
            && std::env::var(crate::player::ENV_MOVIEBOX_PLAYER).is_err()
            && self.state.default_player.as_deref().is_some_and(|p| {
                p.eq_ignore_ascii_case("android")
                    || p.eq_ignore_ascii_case("androidintent")
                    || p.eq_ignore_ascii_case("android-intent")
            })
            && self
                .state
                .available_players
                .iter()
                .any(|&p| p != crate::tui::state::PlayerKind::AndroidIntent)
        {
            self.state.default_player = None;
            self.persist_config();
        }
        let preferred = std::env::var(crate::player::ENV_MOVIEBOX_PLAYER)
            .ok()
            .and_then(|value| crate::tui::state::PlayerKind::parse(&value))
            .or_else(|| {
                self.state
                    .default_player
                    .as_deref()
                    .filter(|p| !p.eq_ignore_ascii_case("auto"))
                    .and_then(crate::tui::state::PlayerKind::parse)
            });
        if let Some(preferred) = preferred
            && let Some(index) = self
                .state
                .available_players
                .iter()
                .position(|&k| k == preferred)
        {
            let kind = self.state.available_players.remove(index);
            self.state.available_players.insert(0, kind);
        }
        let mut last_window_title = String::new();

        loop {
            let want_beam =
                self.state.input_mode == InputMode::Editing && !self.state.basic_terminal;
            if want_beam != self.state.cursor_beam {
                use crossterm::cursor::SetCursorStyle;
                let style = if want_beam {
                    SetCursorStyle::SteadyBar
                } else {
                    SetCursorStyle::DefaultUserShape
                };
                let _ = crossterm::execute!(std::io::stdout(), style);
                self.state.cursor_beam = want_beam;
            }
            if self.state.dirty || last_window_title.is_empty() {
                let title = self.contextual_title();
                if title != last_window_title {
                    let _ = crate::tui::terminal::set_window_title(&title);
                    last_window_title = title;
                }
            }
            self.state.normalize_result_view();
            if self.state.clear_terminal_before_draw {
                if let Err(err) = terminal.clear() {
                    log::debug!("terminal clear warning: {err}");
                    let _ = terminal.backend_mut().clear();
                }
                self.state.clear_poster_protocols();
                self.state.clear_terminal_before_draw = false;
                self.state.dirty = true;
            }
            if self.state.dirty {
                if let Err(err) = terminal.draw(|frame| self.draw(frame)) {
                    log::warn!("transient draw warning: {err}");
                }
                self.state.dirty = false;
            }

            tokio::select! {
                Some(action) = events.next() => {
                    if let Some(quit) = self.handle_action(action).await {
                        return Ok(quit);
                    }
                    while let Ok(action) = events.try_recv() {
                        if let Some(quit) = self.handle_action(action).await {
                            return Ok(quit);
                        }
                    }
                }
                Some(action) = self.action_receiver.recv() => {
                    if let Some(quit) = self.handle_action(action).await {
                        return Ok(quit);
                    }
                    while let Ok(action) = self.action_receiver.try_recv() {
                        if let Some(quit) = self.handle_action(action).await {
                            return Ok(quit);
                        }
                    }
                }
            }
        }
    }

    pub(super) async fn probe_terminal(&mut self) {
        use ratatui_image::picker::{Capability, ProtocolType};

        match Self::forced_protocol() {
            Some(ForcedProtocol::None) => {
                self.state.image_supported = false;
                self.state.image_picker = None;
                return;
            }
            Some(ForcedProtocol::Type(ProtocolType::Halfblocks)) => {
                // Half-block rendering is a valid compatibility fallback for
                // terminals without a native Kitty, Sixel, or iTerm2 protocol.
                let picker = Self::create_picker_with_font_size(
                    Self::cell_size_override(),
                    ProtocolType::Halfblocks,
                );
                self.accept_picker(picker);
                return;
            }
            Some(ForcedProtocol::Type(protocol)) => {
                let picker =
                    Self::create_picker_with_font_size(Self::cell_size_override(), protocol);
                self.accept_picker(picker);
                return;
            }
            None => {}
        }
        let picker = self.query_picker().await;

        if self.state.theme_is_auto
            && let Some(background) = picker.as_ref().and_then(|p| {
                p.capabilities()
                    .iter()
                    .find_map(|capability| match capability {
                        Capability::Background(red, green, blue) => Some((*red, *green, *blue)),
                        _ => None,
                    })
            })
        {
            let luminance = 0.2126 * f32::from(background.0)
                + 0.7152 * f32::from(background.1)
                + 0.0722 * f32::from(background.2);
            let is_light = luminance > 128.0;
            self.theme = crate::tui::theme::Theme::detect_with_light(Some(is_light));
            self.state.active_theme_kind = if is_light { "Latte" } else { "Mocha" }.to_string();
        }

        let mut picker = match (picker, Self::cell_size_override()) {
            (Some(picker), None) => picker,
            (probed, cell_size) => {
                let target_protocol = Self::forced_protocol()
                    .and_then(|p| match p {
                        ForcedProtocol::Type(proto) => Some(proto),
                        _ => None,
                    })
                    .or_else(|| probed.as_ref().map(|p| p.protocol_type()))
                    .unwrap_or(ProtocolType::Halfblocks);
                Self::create_picker_with_font_size(cell_size, target_protocol)
            }
        };

        let capabilities_empty = picker.capabilities().is_empty();
        if matches!(picker.protocol_type(), ProtocolType::Halfblocks) && !capabilities_empty {
            let caps = picker.capabilities();
            let salvaged = if caps.iter().any(|c| matches!(c, Capability::Kitty)) {
                Some(ProtocolType::Kitty)
            } else if caps.iter().any(|c| matches!(c, Capability::Sixel)) {
                Some(ProtocolType::Sixel)
            } else {
                None
            };
            if let Some(protocol) = salvaged {
                log::info!(
                    "salvaging graphics-capable terminal that answered as halfblocks: {:?}",
                    protocol
                );
                picker.set_protocol_type(protocol);
            }
        }

        if matches!(picker.protocol_type(), ProtocolType::Halfblocks) {
            log::info!(
                "native terminal image protocol unavailable; using half-block poster rendering"
            );
        }
        self.accept_picker(picker);
    }

    fn accept_picker(&mut self, picker: ratatui_image::picker::Picker) {
        let font_size = picker.font_size();
        log::info!(
            "terminal image protocol enabled: {:?} (cell {}x{})",
            picker.protocol_type(),
            font_size.width,
            font_size.height
        );
        let cell_h = picker.font_size().height;
        if cell_h > 0 {
            self.state.poster_rows = (96_u16.div_ceil(cell_h)).max(3);
        }

        self.state.image_picker = Some(picker);
        self.state.image_supported = true;
    }

    async fn drain_probe_replies() {
        let _ = tokio::task::spawn_blocking(|| {
            let deadline = std::time::Instant::now() + Duration::from_millis(150);
            while std::time::Instant::now() < deadline {
                match crossterm::event::poll(Duration::from_millis(30)) {
                    Ok(true) => {
                        let _ = crossterm::event::read();
                    }
                    _ => break,
                }
            }
        })
        .await;
    }

    async fn query_picker(&self) -> Option<ratatui_image::picker::Picker> {
        if !crate::tui::terminal::should_query_images() {
            return None;
        }
        tokio::task::spawn_blocking(|| {
            let options = ratatui_image::picker::cap_parser::QueryStdioOptions {
                timeout: Duration::from_millis(400),
                terminal_background_color_osc: true,
                ..Default::default()
            };
            ratatui_image::picker::Picker::from_query_stdio_with_options(options).ok()
        })
        .await
        .unwrap_or_default()
    }

    fn forced_protocol() -> Option<ForcedProtocol> {
        match std::env::var("MOVIEBOX_IMAGE_PROTOCOL")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "none" | "off" | "false" => Some(ForcedProtocol::None),

            "sixel" => Some(ForcedProtocol::Type(
                ratatui_image::picker::ProtocolType::Sixel,
            )),
            "kitty" => Some(ForcedProtocol::Type(
                ratatui_image::picker::ProtocolType::Kitty,
            )),
            "iterm2" => Some(ForcedProtocol::Type(
                ratatui_image::picker::ProtocolType::Iterm2,
            )),
            _ => None,
        }
    }

    fn cell_size_override() -> Option<ratatui_image::FontSize> {
        let raw = std::env::var("MOVIEBOX_CELL_SIZE").ok()?;
        let raw = raw.trim().to_ascii_lowercase();
        let (width, height) = raw.split_once(['x', '*'])?;
        let width: u16 = width.trim().parse().ok()?;
        let height: u16 = height.trim().parse().ok()?;
        if width == 0 || height == 0 {
            return None;
        }
        Some(ratatui_image::FontSize { width, height })
    }

    fn create_picker_with_font_size(
        font_size: Option<ratatui_image::FontSize>,
        protocol: ratatui_image::picker::ProtocolType,
    ) -> ratatui_image::picker::Picker {
        let mut picker = match font_size {
            Some(size) =>
            {
                #[allow(deprecated)]
                ratatui_image::picker::Picker::from_fontsize(size)
            }
            None => ratatui_image::picker::Picker::halfblocks(),
        };
        picker.set_protocol_type(protocol);
        picker
    }
    pub fn contextual_title(&self) -> String {
        match self.state.active_screen {
            Screen::Home => match self.state.mode() {
                crate::tui::state::AppMode::Streaming => {
                    if self.state.active_provider == crate::providers::models::ProviderKind::Addons
                    {
                        "MovieBox-Nixlek — Addons".to_string()
                    } else {
                        "MovieBox-Nixlek — Streaming".to_string()
                    }
                }
                crate::tui::state::AppMode::Tv => "MovieBox-Nixlek — Live TV".to_string(),
            },
            Screen::Details => {
                if let Some(details) = &self.state.selected_details {
                    let clean = crate::providers::moviebox::clean_moviebox_title(&details.title);
                    if !clean.is_empty() {
                        return format!("MovieBox-Nixlek — {clean}");
                    }
                }
                "MovieBox-Nixlek — Details".to_string()
            }
        }
    }

    pub async fn handle_action(&mut self, action: Action) -> Option<()> {
        if self.state.last_resize_time.is_some() || !matches!(action, Action::UpdateDownload(..)) {
            self.state.dirty = true;
        }
        match action {
            Action::Quit => {
                self.request_tasks.cancel_all();
                self.state
                    .cancel_download
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                self.state
                    .fetch_cancel
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                return Some(());
            }

            Action::Key(key) => {
                self.handle_key(key).await;
            }

            Action::MouseClick(col, row) => {
                self.handle_mouse(col, row);
            }

            Action::WheelScroll { up } => {
                if self.state.show_help {
                    let delta = 3 * if up { -1i32 } else { 1 };
                    self.state.help_scroll =
                        (self.state.help_scroll as i32 + delta).max(0) as usize;
                    return None;
                }
                let steps = if self.state.active_screen == Screen::Home
                    && !self.state.favorites_focus
                    && !self.state.search_results.is_empty()
                    && self.state.input_mode != InputMode::Editing
                {
                    self.state.effective_row_height().min(8)
                } else {
                    2
                };
                let step = if up { Action::MoveUp } else { Action::MoveDown };
                for _ in 0..steps {
                    let action = step.clone();
                    if let Some(quit) = self.handle_navigation(action).await {
                        return Some(quit);
                    }
                }
            }

            Action::Tick
            | Action::NetworkStatsUpdated(..)
            | Action::ToggleNetworkMonitor
            | Action::FocusChange
            | Action::Resize(..)
            | Action::SwitchProvider(..)
            | Action::ToggleHelp
            | Action::Refresh
            | Action::ClearCache
            | Action::CacheCleared(..)
            | Action::ToggleThemePopup
            | Action::SelectTheme(..)
            | Action::ShowBrowseMenu
            | Action::SetStatus(..)
            | Action::CheckForUpdates
            | Action::UpdateAvailable(..)
            | Action::StartSelfUpdate
            | Action::SelfUpdateProgress(..)
            | Action::SelfUpdateComplete(..)
            | Action::ToggleSettingsPopup
            | Action::SelectSettingsCategory(..)
            | Action::SettingsAdjustValue(..)
            | Action::SettingsActivateRow
            | Action::SettingsResetDownloadDir
            | Action::PromptDownloadPath(..)
            | Action::ToggleProvider(..)
            | Action::CheckBdixNetwork
            | Action::BdixProbeResult { .. } => {
                self.handle_system(action).await;
            }

            Action::SwitchToTvMode
            | Action::ShowTvConfig
            | Action::TvPlaylistAdd(..)
            | Action::TvPlaylistRemove(..)
            | Action::TvReloadPlaylists
            | Action::TvInputToggle(..)
            | Action::TvChannelsLoaded(..)
            | Action::TvCountriesLoaded(..)
            | Action::TvCountriesFailed(..)
            | Action::TvBrowseCountries
            | Action::TvBrowseChannels
            | Action::TvCountrySelect(..) => {
                self.handle_tv(action).await;
            }

            Action::SwitchToStreamingMode
            | Action::ShowAddonManager
            | Action::AddonAddManifest(..)
            | Action::AddonToggleEnabled(..)
            | Action::AddonRemove(..)
            | Action::AddonInputToggle(..) => {
                self.handle_addons(action).await;
            }

            Action::MoveUp
            | Action::MoveDown
            | Action::MoveLeft
            | Action::MoveRight
            | Action::Submit
            | Action::GoBack
            | Action::TabPane
            | Action::BackTabPane
            | Action::SelectLanguage(..) => {
                self.handle_navigation(action).await;
            }

            Action::Suggest(..)
            | Action::SuggestSuccess(..)
            | Action::SelectSuggestion { .. }
            | Action::Search { .. }
            | Action::FetchHomepage { .. }
            | Action::SelectBrowse(..)
            | Action::SelectAddonCatalog(..)
            | Action::SearchSuccess { .. }
            | Action::SearchFailure(..)
            | Action::HomepageSuccess { .. }
            | Action::HomepageFailure(..)
            | Action::FetchDetails(..)
            | Action::DetailsSuccess(..)
            | Action::DetailsFailure(..)
            | Action::FetchPreview(..)
            | Action::PreviewSuccess(..)
            | Action::PreviewFailure(..)
            | Action::FetchEpisodeStreams { .. }
            | Action::EpisodeStreamsReady(..)
            | Action::EpisodeStreamsFailed(..)
            | Action::InitStreamPool(..)
            | Action::StreamPoolInitialized(..)
            | Action::PosterSuccess(..)
            | Action::SearchPosterLoaded(..)
            | Action::SearchPosterCancelled(..) => {
                self.handle_requests(action).await;
            }

            Action::PlayStream
            | Action::ShowSubtitlePopup(..)
            | Action::ShowDownloadSubtitlePopup(..)
            | Action::LaunchPlayback(..)
            | Action::DispatchPlayback(..)
            | Action::MarkWatched(..)
            | Action::UpdateProgress { .. }
            | Action::ReconcileHistory
            | Action::PlayerCrashed(..)
            | Action::PlayerExited => {
                self.handle_playback(action).await;
            }

            Action::ToggleFavorite
            | Action::ShowFavorites
            | Action::OpenFavorite(..)
            | Action::OpenContinueWatching(..) => {
                self.handle_favorites(action).await;
            }

            Action::DownloadStream(..)
            | Action::StartDownload(..)
            | Action::DownloadEpisode
            | Action::DownloadSeason
            | Action::ProcessDownloadQueue
            | Action::UpdateDownload(..)
            | Action::DownloadCompleted(..)
            | Action::DownloadFailed(..)
            | Action::DownloadPaused(..)
            | Action::ClearDownload
            | Action::PauseDownload
            | Action::ResumeDownload
            | Action::CancelDownload => {
                self.handle_download(action).await;
            }
        }
        None
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let clock_area = Rect {
            x: area.x,
            y: area.y + area.height.saturating_sub(1),
            width: area.width,
            height: u16::from(area.height > 0),
        };
        let content_area = Rect {
            height: area.height.saturating_sub(1),
            ..area
        };

        if self.draw_resize_badge(frame, content_area) {
            self.draw_nixlek_watermark(frame, area);
            self.draw_clock_bar(frame, clock_area);
            return;
        }

        if self.draw_too_small_gate(frame, content_area) {
            self.draw_nixlek_watermark(frame, area);
            self.draw_clock_bar(frame, clock_area);
            return;
        }

        let mut main_area = content_area;
        let mut download_area = None;

        let download_status = self.state.download_status.as_deref();
        let download_panel_visible = self.state.download_progress.is_some()
            || matches!(
                download_status,
                Some("Paused" | "Resuming..." | "Pausing..." | "Cancelling...")
            );
        if download_panel_visible {
            let [m, d] = Self::split_main_and_download(main_area);
            main_area = m;
            download_area = Some(d);
        }

        match self.state.active_screen {
            Screen::Home => {
                crate::tui::screens::home::draw(frame, main_area, &mut self.state, &self.theme);
            }
            Screen::Details => {
                crate::tui::screens::details::draw(frame, main_area, &mut self.state, &self.theme);
            }
        }

        if self.state.show_help {
            crate::tui::screens::help::draw(frame, main_area, &self.state, &self.theme);
        }

        self.draw_download_gauge(frame, download_area);

        self.draw_settings_modal(frame, area);
        self.draw_network_monitor(frame, area);
        self.draw_sources_picker(frame, area);
        self.draw_theme_picker(frame, area);
        self.draw_player_picker(frame, area);
        self.draw_subtitle_picker(frame, area);
        self.draw_update_modal(frame, area);
        self.draw_updating_modal(frame, area);
        crate::tui::overlay::notifications(
            frame,
            area,
            &self.state.notifications,
            &self.theme,
            self.state.basic_terminal,
            self.state.download_progress.is_some()
                || matches!(
                    self.state.download_status.as_deref(),
                    Some("Paused" | "Resuming..." | "Pausing...")
                ),
        );
        self.draw_nixlek_watermark(frame, area);
        self.draw_clock_bar(frame, clock_area);
    }

    fn draw_nixlek_watermark(&self, frame: &mut Frame, area: Rect) {
        if area.width < 8 || area.height == 0 {
            return;
        }
        use ratatui::{
            layout::Alignment,
            style::{Color, Style},
            text::{Line, Span},
            widgets::Paragraph,
        };

        let palette = [
            Color::Rgb(255, 72, 112),
            Color::Rgb(255, 166, 64),
            Color::Rgb(235, 230, 72),
            Color::Rgb(72, 235, 150),
            Color::Rgb(72, 190, 255),
            Color::Rgb(176, 105, 255),
        ];
        let phase = (chrono::Local::now().timestamp_millis().max(0) / 180) as usize;
        let spans = "NIXLEK"
            .chars()
            .enumerate()
            .map(|(index, ch)| {
                let color = palette[(phase / 3 + index * 2) % palette.len()];
                Span::styled(ch.to_string(), Style::default().fg(color))
            })
            .collect::<Vec<_>>();
        let watermark_width = 8_u16.min(area.width);
        let watermark_area = Rect {
            x: area.x + area.width.saturating_sub(watermark_width),
            y: area.y,
            width: watermark_width,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(Line::from(spans)).alignment(Alignment::Right),
            watermark_area,
        );
    }

    fn draw_clock_bar(&self, frame: &mut Frame, area: Rect) {
        if area.height == 0 || area.width < 8 {
            return;
        }

        let now = chrono::Local::now();
        let stamp = now.format("%d-%m-%Y %I:%M:%S %p").to_string();
        use ratatui::layout::Alignment;
        use ratatui::text::{Line, Span};
        use ratatui::widgets::Paragraph;

        let stamp_width = stamp.chars().count() as u16;
        let show_icon = area.width >= stamp_width.saturating_add(3);
        let clock_width = stamp_width
            .saturating_add(if show_icon { 3 } else { 0 })
            .min(area.width);
        let clock_x = area.x + area.width.saturating_sub(clock_width);
        let left_width = clock_x.saturating_sub(area.x);

        if left_width >= 8 {
            let isp_name = self.state.network_snapshot.isp_name.as_deref().unwrap_or(
                if self.state.network_snapshot.checked {
                    "Unavailable"
                } else {
                    "Checking..."
                },
            );
            let label_text = format!(" ISP: {isp_name}");
            let label = crate::tui::text::truncate_width(&label_text, left_width as usize);
            let isp_area = Rect {
                x: area.x,
                y: area.y,
                width: left_width,
                height: area.height,
            };
            frame.render_widget(
                Paragraph::new(Span::styled(label, self.theme.subtext1)).alignment(Alignment::Left),
                isp_area,
            );
        }

        let mut spans = Vec::with_capacity(2);
        if show_icon {
            spans.push(Span::styled(" ◷ ", self.theme.lavender));
        }
        spans.push(Span::styled(stamp, self.theme.subtext1));
        let clock_area = Rect {
            x: clock_x,
            y: area.y,
            width: clock_width,
            height: area.height,
        };
        frame.render_widget(
            Paragraph::new(Line::from(spans)).alignment(Alignment::Right),
            clock_area,
        );
    }

    fn draw_network_monitor(&self, frame: &mut Frame, area: Rect) {
        if !self.state.show_network_monitor {
            return;
        }
        use ratatui::layout::{Constraint, Direction, Layout};
        use ratatui::text::{Line, Span};
        use ratatui::widgets::{Block, Borders, Clear, Paragraph};

        let width = area.width.min(76).max(1);
        let height = area.height.min(18).max(1);
        let popup = Rect {
            x: area.x + area.width.saturating_sub(width) / 2,
            y: area.y + area.height.saturating_sub(height) / 2,
            width,
            height,
        };
        frame.render_widget(Clear, popup);
        let block = Block::default()
            .title(" ◈ NIXLEK NETWORK MONITOR ")
            .borders(Borders::ALL)
            .border_style(self.theme.border_focus);
        let inner = block.inner(popup);
        frame.render_widget(block, popup);
        let net = &self.state.network_snapshot;
        let status = if net.connected {
            "ONLINE"
        } else if !net.checked {
            "CHECKING"
        } else if !net.adapter.is_empty() {
            "LIMITED"
        } else {
            "OFFLINE"
        };
        let status_style = if net.connected {
            self.theme.success
        } else if !net.checked {
            self.theme.muted
        } else if !net.adapter.is_empty() {
            self.theme.accent
        } else {
            self.theme.error
        };
        let latency = net
            .latency_ms
            .map(|v| format!("{v} ms"))
            .unwrap_or_else(|| "Unavailable".to_string());
        let adapter = if net.adapter.is_empty() {
            "Detecting network adapter..."
        } else {
            net.adapter.as_str()
        };
        // Keep long OS adapter names from wrapping and pushing live rate fields
        // outside the monitor on minimum-size terminals.
        let adapter = crate::tui::text::truncate_width(
            adapter,
            inner.width.saturating_sub(" ADAPTER     ".len() as u16) as usize,
        );
        let isp_name = net.isp_name.as_deref().unwrap_or(if net.checked {
            "Unavailable"
        } else {
            "Checking..."
        });
        let isp_name = crate::tui::text::truncate_width(
            isp_name,
            inner.width.saturating_sub(" ISP PROVIDER ".len() as u16) as usize,
        );
        let lines = vec![
            Line::from(vec![
                Span::styled(" CONNECTION  ", self.theme.subtext1),
                Span::styled(status, status_style),
            ]),
            Line::from(vec![
                Span::styled(" ADAPTER     ", self.theme.subtext1),
                Span::styled(adapter, self.theme.text),
            ]),
            Line::from(vec![
                Span::styled(" ISP PROVIDER ", self.theme.subtext1),
                Span::styled(isp_name, self.theme.text),
            ]),
            Line::from(vec![
                Span::styled(" TCP LATENCY ", self.theme.subtext1),
                Span::styled(latency, self.theme.text),
            ]),
            Line::from(vec![
                Span::styled(" DOWNLOAD    ", self.theme.subtext1),
                Span::styled(
                    crate::tui::network::format_rate(net.received_bytes_per_sec),
                    self.theme.text,
                ),
            ]),
            Line::from(vec![
                Span::styled(" UPLOAD      ", self.theme.subtext1),
                Span::styled(
                    crate::tui::network::format_rate(net.sent_bytes_per_sec),
                    self.theme.text,
                ),
            ]),
            Line::from(Span::styled(
                "LIVE ACTIVITY",
                self.theme
                    .title
                    .add_modifier(ratatui::style::Modifier::BOLD),
            )),
        ];
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(7),
                Constraint::Length(2),
                Constraint::Min(1),
            ])
            .split(inner);
        frame.render_widget(Paragraph::new(lines), chunks[0]);
        let graph: Vec<u64> = self.state.network_history.iter().copied().collect();
        frame.render_widget(
            ratatui::widgets::Sparkline::default()
                .data(&graph)
                .style(self.theme.accent),
            chunks[1],
        );
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    "2s updates · Local adapter counters",
                    self.theme.muted,
                )),
                Line::from(Span::styled(
                    "ISP lookup: ipwho.is · 10m refresh",
                    self.theme.muted,
                )),
                Line::from(Span::styled(
                    "No speed tests · N / Esc to close",
                    self.theme.muted,
                )),
            ]),
            chunks[2],
        );
    }

    pub fn split_main_and_download(area: ratatui::layout::Rect) -> [ratatui::layout::Rect; 2] {
        use ratatui::layout::{Constraint, Direction, Layout};
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(5)])
            .split(area);
        [chunks[0], chunks[1]]
    }

    fn draw_resize_badge(&self, frame: &mut Frame, area: Rect) -> bool {
        if let Some((_, w, h)) = self.state.last_resize_time {
            let sep = if self.state.basic_terminal { "x" } else { "×" };
            let label = format!("{} {} {}", w, sep, h);
            let label_len = label.chars().count() as u16 + 4;
            let badge_w = label_len.min(area.width);
            let badge_h = 1_u16;
            let badge_x = area.x + (area.width.saturating_sub(badge_w)) / 2;
            let badge_y = area.y + (area.height.saturating_sub(badge_h)) / 2;
            let badge_area = ratatui::layout::Rect {
                x: badge_x,
                y: badge_y,
                width: badge_w,
                height: badge_h,
            };
            let line = ratatui::text::Line::from(vec![ratatui::text::Span::styled(
                label,
                self.theme.title,
            )]);
            frame.render_widget(
                ratatui::widgets::Paragraph::new(line)
                    .alignment(ratatui::layout::Alignment::Center),
                badge_area,
            );
            true
        } else {
            false
        }
    }

    fn draw_too_small_gate(&self, frame: &mut Frame, area: Rect) -> bool {
        if area.width < 50 || area.height < 14 {
            use ratatui::layout::Alignment;
            use ratatui::text::Line;
            use ratatui::widgets::{Block, Borders, Paragraph};

            if area.width < 4 || area.height < 2 {
                return true;
            }

            if area.width < 25 || area.height < 5 {
                let p = Paragraph::new(format!("{}×{} (min 50×14)", area.width, area.height))
                    .style(self.theme.lavender)
                    .alignment(Alignment::Center);
                frame.render_widget(p, area);
                return true;
            }

            let msg_lines = vec![
                Line::from(format!(
                    "Terminal too small ({}×{}).",
                    area.width, area.height
                )),
                Line::from("Minimum required size: 50×14"),
                Line::from("Enlarge terminal window."),
            ];

            let padding_top = area.height.saturating_sub(2).saturating_sub(3) / 2;
            let mut msg = Vec::new();
            for _ in 0..padding_top {
                msg.push(Line::from(""));
            }
            msg.extend(msg_lines);

            let p = Paragraph::new(msg)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(self.theme.border),
                )
                .alignment(Alignment::Center);

            frame.render_widget(p, area);
            true
        } else {
            false
        }
    }

    fn draw_download_gauge(&self, frame: &mut Frame, download_area: Option<Rect>) {
        let Some(dl_area) = download_area else {
            return;
        };
        let download_status = self.state.download_status.as_deref();
        let is_paused = download_status == Some("Paused");
        let is_resuming = download_status == Some("Resuming...");
        let is_pausing = download_status == Some("Pausing...");
        let is_cancelling = download_status == Some("Cancelling...");
        let is_completed = download_status == Some("Completed");
        let prog = self.state.download_progress.unwrap_or(0.0);
        if dl_area.width < 16 || dl_area.height < 4 {
            return;
        }

        use ratatui::layout::Alignment;
        use ratatui::style::Modifier;
        use ratatui::text::{Line, Span};
        use ratatui::widgets::{Block, Borders, Paragraph};

        let is_compact = dl_area.width < 60;
        let basic = self.state.basic_terminal;
        let modal_active = self.state.has_active_modal();
        let pause_label = if is_completed {
            if is_compact { "[✓]" } else { "[✓] Done" }
        } else if is_paused {
            if is_compact { "[r]" } else { "[r] Resume" }
        } else if is_resuming {
            if is_compact {
                "[...]"
            } else {
                "[...] Preparing"
            }
        } else if is_pausing {
            if is_compact { "[...]" } else { "[...] Pausing" }
        } else if is_cancelling {
            if is_compact {
                "[...]"
            } else {
                "[...] Cancelling"
            }
        } else if is_compact {
            "[p]"
        } else {
            "[p] Pause"
        };
        let show_cancel = !is_completed && !is_resuming && !is_pausing && !is_cancelling;
        let cancel_label = if is_compact { "[x]" } else { "[x] Cancel" };

        let mut left_title_spans = Vec::new();
        let prefix_style = if modal_active {
            self.theme.muted
        } else {
            self.theme.teal.add_modifier(Modifier::BOLD)
        };
        if basic {
            left_title_spans.push(Span::styled(
                if is_completed {
                    " [DONE] "
                } else if is_paused {
                    " [PAUSED] "
                } else if is_resuming {
                    " [WAIT] "
                } else if is_pausing {
                    " [PAUSING] "
                } else if is_cancelling {
                    " [CANCEL] "
                } else {
                    " [DL] "
                },
                prefix_style,
            ));
        } else if is_completed {
            left_title_spans.push(Span::styled(" ✓ Download Complete ", prefix_style));
        } else if is_paused {
            left_title_spans.push(Span::styled(" ⏸ Download Paused ", prefix_style));
        } else if is_resuming {
            left_title_spans.push(Span::styled(" ◷ Preparing Download ", prefix_style));
        } else if is_pausing {
            left_title_spans.push(Span::styled(" ◷ Pausing Download ", prefix_style));
        } else if is_cancelling {
            left_title_spans.push(Span::styled(" ◷ Cancelling Download ", prefix_style));
        } else {
            const DOWNLOAD_FRAMES: [&str; 4] = ["◴", "◷", "◶", "◵"];
            let frame =
                DOWNLOAD_FRAMES[(self.state.tick_count as usize / 2) % DOWNLOAD_FRAMES.len()];
            left_title_spans.push(Span::styled(format!(" {frame} Downloading "), prefix_style));
        }

        if self.state.download_queue_total > 0 {
            let total = self.state.download_queue_total;
            let remaining = self.state.download_queue.len();
            let current = total.saturating_sub(remaining);
            let queue_str = format!(
                "S{:02}E{:02} ({}/{}): ",
                self.state.selected_season, self.state.selected_episode, current, total
            );
            left_title_spans.push(Span::styled(
                queue_str,
                if modal_active {
                    self.theme.muted
                } else {
                    self.theme.sapphire
                },
            ));
        }

        let left_title = Line::from(left_title_spans);
        let pause_style = if modal_active {
            self.theme.muted
        } else if is_paused || is_completed {
            self.theme.success.add_modifier(Modifier::BOLD)
        } else if is_resuming || is_pausing || is_cancelling {
            self.theme.muted
        } else {
            self.theme.accent.add_modifier(Modifier::BOLD)
        };
        let mut right_title_spans = vec![Span::styled(format!(" {pause_label} "), pause_style)];
        if show_cancel {
            right_title_spans.push(Span::raw(" "));
            right_title_spans.push(Span::styled(
                format!(" {cancel_label} "),
                if modal_active {
                    self.theme.muted
                } else {
                    self.theme.error.add_modifier(Modifier::BOLD)
                },
            ));
        }
        let right_title = Line::from(right_title_spans).alignment(Alignment::Right);

        let block = Block::default()
            .borders(Borders::ALL)
            .title(left_title)
            .title(right_title)
            .border_style(if modal_active {
                self.theme.muted
            } else {
                self.theme.lavender
            })
            .border_type(crate::tui::overlay::border_type(basic));
        let inner_area =
            crate::tui::overlay::render_modal_frame(frame, dl_area, block, &self.theme);

        if inner_area.height == 0 || inner_area.width < 10 {
            return;
        }

        let status_str = self
            .state
            .download_status
            .as_deref()
            .unwrap_or("Downloading...");

        let pct_val = prog.clamp(0.0, 100.0);
        let pct_badge = format!(" {:>5.1}% ", pct_val);
        let pct_width = 8usize;

        let available_for_rest = (inner_area.width as usize).saturating_sub(pct_width + 1);

        let bar_width = if available_for_rest < 20 {
            10usize.min(available_for_rest)
        } else {
            (available_for_rest / 2).clamp(12, 38)
        };

        let track_cells = bar_width.saturating_sub(2);
        let ratio = (pct_val / 100.0).clamp(0.0, 1.0);
        let filled_cells = ((track_cells as f64) * ratio).round() as usize;
        let unfilled_cells = track_cells.saturating_sub(filled_cells);

        let mut row_spans = Vec::new();
        row_spans.push(Span::styled(
            pct_badge,
            if modal_active {
                self.theme.muted
            } else {
                self.theme.sapphire.add_modifier(Modifier::BOLD)
            },
        ));

        row_spans.push(Span::styled(
            "[",
            if modal_active {
                self.theme.muted
            } else {
                self.theme.surface1
            },
        ));
        if basic {
            if filled_cells > 0 && unfilled_cells > 0 {
                row_spans.push(Span::styled(
                    "=".repeat(filled_cells.saturating_sub(1)),
                    if modal_active {
                        self.theme.muted
                    } else {
                        self.theme.accent.add_modifier(Modifier::BOLD)
                    },
                ));
                row_spans.push(Span::styled(
                    ">",
                    if modal_active {
                        self.theme.muted
                    } else {
                        self.theme.accent.add_modifier(Modifier::BOLD)
                    },
                ));
            } else {
                row_spans.push(Span::styled(
                    "=".repeat(filled_cells),
                    if modal_active {
                        self.theme.muted
                    } else {
                        self.theme.accent.add_modifier(Modifier::BOLD)
                    },
                ));
            }
            row_spans.push(Span::styled(
                "-".repeat(unfilled_cells),
                if modal_active {
                    self.theme.muted
                } else {
                    self.theme.surface1
                },
            ));
        } else {
            let filled_style = if modal_active {
                self.theme.muted
            } else {
                self.theme.teal.add_modifier(Modifier::BOLD)
            };
            if filled_cells > 0 && unfilled_cells > 0 {
                row_spans.push(Span::styled(
                    "━".repeat(filled_cells.saturating_sub(1)),
                    filled_style,
                ));
                let marker = if (self.state.tick_count / 2) % 2 == 0 {
                    "◆"
                } else {
                    "◇"
                };
                row_spans.push(Span::styled(
                    marker,
                    if modal_active {
                        self.theme.muted
                    } else {
                        self.theme.lavender
                    },
                ));
            } else {
                row_spans.push(Span::styled("━".repeat(filled_cells), filled_style));
            }
            row_spans.push(Span::styled(
                "─".repeat(unfilled_cells),
                if modal_active {
                    self.theme.muted
                } else {
                    self.theme.surface1
                },
            ));
        }
        row_spans.push(Span::styled(
            "]  ",
            if modal_active {
                self.theme.muted
            } else {
                self.theme.surface1
            },
        ));

        let status_budget = available_for_rest.saturating_sub(bar_width + 2);
        if status_budget >= 6 {
            if status_str.contains(" | ") {
                let mut size_part = None;
                let mut speed_part = None;
                let mut eta_part = None;
                let mut extra_parts = Vec::new();

                for part in status_str.split(" | ") {
                    let part = part.trim();
                    if part.starts_with("ETA") {
                        eta_part = Some(part);
                    } else if part.contains("/s") {
                        speed_part = Some(part);
                    } else if part.ends_with("B")
                        || part.ends_with("MB")
                        || part.ends_with("GB")
                        || part.ends_with("MiB")
                        || part.ends_with("GiB")
                        || part.ends_with("KB")
                        || part.ends_with("KiB")
                    {
                        if size_part.is_none() {
                            size_part = Some(part);
                        } else {
                            extra_parts.push(part);
                        }
                    } else {
                        extra_parts.push(part);
                    }
                }

                let compact = status_budget < 34;
                let mut metrics: Vec<(String, ratatui::style::Style)> = Vec::new();
                if compact {
                    if let Some(speed) = speed_part {
                        metrics.push((
                            speed.to_string(),
                            if modal_active {
                                self.theme.muted
                            } else {
                                self.theme.teal.add_modifier(Modifier::BOLD)
                            },
                        ));
                    }
                    if let Some(eta) = eta_part {
                        let clean = eta.strip_prefix("ETA").unwrap_or(eta).trim();
                        let display = if clean.ends_with("left") || clean.ends_with("remaining") {
                            clean.to_string()
                        } else {
                            format!("{clean} left")
                        };
                        metrics.push((
                            display,
                            if modal_active {
                                self.theme.muted
                            } else {
                                self.theme.rating
                            },
                        ));
                    }
                    if let Some(size) = size_part {
                        metrics.push((
                            size.to_string(),
                            if modal_active {
                                self.theme.muted
                            } else {
                                self.theme.text
                            },
                        ));
                    }
                } else {
                    if let Some(size) = size_part {
                        metrics.push((
                            size.to_string(),
                            if modal_active {
                                self.theme.muted
                            } else {
                                self.theme.text
                            },
                        ));
                    }
                    if let Some(speed) = speed_part {
                        metrics.push((
                            speed.to_string(),
                            if modal_active {
                                self.theme.muted
                            } else {
                                self.theme.teal.add_modifier(Modifier::BOLD)
                            },
                        ));
                    }
                    if let Some(eta) = eta_part {
                        let clean = eta.strip_prefix("ETA").unwrap_or(eta).trim();
                        let display = if clean.ends_with("left") || clean.ends_with("remaining") {
                            clean.to_string()
                        } else {
                            format!("{clean} left")
                        };
                        metrics.push((
                            display,
                            if modal_active {
                                self.theme.muted
                            } else {
                                self.theme.rating
                            },
                        ));
                    }
                }
                for extra in extra_parts {
                    metrics.push((
                        extra.to_string(),
                        if modal_active {
                            self.theme.muted
                        } else {
                            self.theme.subtext1
                        },
                    ));
                }

                let mut used = 0usize;
                for (label, style) in metrics {
                    let separator = if used == 0 { "" } else { "  " };
                    let required = separator.len() + label.chars().count();
                    if used + required > status_budget {
                        continue;
                    }
                    if !separator.is_empty() {
                        row_spans.push(Span::raw(separator));
                    }
                    used += required;
                    row_spans.push(Span::styled(label, style));
                }
            } else {
                row_spans.push(Span::styled(
                    crate::tui::text::truncate_width(status_str, status_budget),
                    if modal_active {
                        self.theme.muted
                    } else {
                        self.theme.subtext1
                    },
                ));
            }
        }

        let title = self
            .state
            .download_title
            .as_deref()
            .unwrap_or("Preparing media...");
        let title_line = Line::from(vec![
            Span::styled(
                if basic { "FILE  " } else { "▰  " },
                if modal_active {
                    self.theme.muted
                } else {
                    self.theme.lavender.add_modifier(Modifier::BOLD)
                },
            ),
            Span::styled(
                crate::tui::text::truncate_width(
                    title,
                    inner_area.width.saturating_sub(7) as usize,
                ),
                if modal_active {
                    self.theme.muted
                } else {
                    self.theme.text.add_modifier(Modifier::BOLD)
                },
            ),
        ]);
        let destination = crate::service::resolve_download_dir(self.state.download_dir.as_deref())
            .display()
            .to_string();
        let destination_line = Line::from(vec![
            Span::styled(
                if basic { "SAVE TO  " } else { "↳ SAVE TO  " },
                if modal_active {
                    self.theme.muted
                } else {
                    self.theme.subtext1.add_modifier(Modifier::BOLD)
                },
            ),
            Span::styled(
                crate::tui::text::truncate_width(
                    &destination,
                    inner_area.width.saturating_sub(if basic { 9 } else { 11 }) as usize,
                ),
                if modal_active {
                    self.theme.muted
                } else {
                    self.theme.subtext1
                },
            ),
        ]);
        frame.render_widget(
            Paragraph::new(vec![title_line, Line::from(row_spans), destination_line]),
            inner_area,
        );
    }

    fn draw_theme_picker(&mut self, frame: &mut Frame, area: Rect) {
        if self.state.show_theme_popup {
            use ratatui::text::{Line, Span};

            let theme_names = crate::tui::theme::AVAILABLE_THEMES;
            let longest_name = theme_names
                .iter()
                .map(|name| crate::tui::text::width(name))
                .max()
                .unwrap_or(10);
            let raw_items: Vec<String> = theme_names
                .iter()
                .map(|name| {
                    if self.state.basic_terminal {
                        format!("  {name:<pad$}   * * *  ", pad = longest_name)
                    } else {
                        format!("  {name:<pad$}   ■ ■ ■  ", pad = longest_name)
                    }
                })
                .collect();

            let lines: Vec<Line<'static>> = theme_names
                .iter()
                .map(|name| {
                    let mut spans = vec![
                        Span::raw("  "),
                        Span::styled(format!("{name:<pad$}", pad = longest_name), self.theme.text),
                        Span::raw("   "),
                    ];
                    spans.extend(crate::tui::theme::Theme::palette_swatch_spans(
                        name,
                        self.state.basic_terminal,
                    ));
                    spans.push(Span::raw("  "));
                    Line::from(spans)
                })
                .collect();

            let popup = if self.state.show_settings_popup {
                crate::tui::overlay::settings_picker_layout(
                    area,
                    self.state.settings_category,
                    &raw_items,
                    16,
                )
            } else {
                crate::tui::overlay::picker_layout(area, &raw_items, "Apply", 16)
            };

            crate::tui::overlay::picker_with_lines_at(
                frame,
                area,
                popup,
                &lines,
                &raw_items,
                &mut self.state.theme_list_state,
                crate::tui::overlay::PickerSpec {
                    title: "",
                    confirm_label: "Apply",
                    minimum_width: 16,
                    show_counter: false,
                },
                &self.theme,
                self.state.basic_terminal,
            );
        }
    }
    fn draw_settings_modal(&mut self, frame: &mut Frame, area: Rect) {
        if self.state.show_settings_popup {
            crate::tui::widgets::settings::draw(frame, area, &mut self.state, &self.theme);
        }
    }
    fn draw_sources_picker(&mut self, frame: &mut Frame, area: Rect) {
        if self.state.show_sources_popup {
            let providers = crate::providers::models::ProviderKind::ENABLED;
            let raw_items: Vec<String> = providers
                .iter()
                .map(|p| format!("  [✓] {}  ", p.label()))
                .collect();
            let lines: Vec<ratatui::text::Line<'static>> = providers
                .iter()
                .map(|p| {
                    let is_enabled = self.state.provider_enabled(*p);
                    let (check, check_style) = if is_enabled {
                        if self.state.basic_terminal {
                            (
                                "[X] ",
                                self.theme
                                    .success
                                    .add_modifier(ratatui::style::Modifier::BOLD),
                            )
                        } else {
                            (
                                "[✓] ",
                                self.theme
                                    .success
                                    .add_modifier(ratatui::style::Modifier::BOLD),
                            )
                        }
                    } else {
                        ("[ ] ", self.theme.text_dim)
                    };
                    let label_style = if is_enabled {
                        self.theme.text
                    } else {
                        self.theme.text_dim
                    };
                    ratatui::text::Line::from(vec![
                        ratatui::text::Span::raw("  "),
                        ratatui::text::Span::styled(check, check_style),
                        ratatui::text::Span::styled(p.label(), label_style),
                        ratatui::text::Span::raw("  "),
                    ])
                })
                .collect();

            let popup = crate::tui::overlay::settings_picker_layout(
                area,
                self.state.settings_category,
                &raw_items,
                20,
            );
            crate::tui::overlay::picker_with_lines_at(
                frame,
                area,
                popup,
                &lines,
                &raw_items,
                &mut self.state.sources_list_state,
                crate::tui::overlay::PickerSpec {
                    title: "",
                    confirm_label: "Toggle",
                    minimum_width: 20,
                    show_counter: false,
                },
                &self.theme,
                self.state.basic_terminal,
            );
        }
    }
    fn draw_player_picker(&mut self, frame: &mut Frame, area: Rect) {
        if self.state.player_picker_popup {
            let raw_items = self
                .state
                .available_players
                .iter()
                .map(|k| k.label().to_string())
                .collect::<Vec<_>>();
            let confirm_label = if self.state.settings_player_picker {
                "Select"
            } else {
                "Play"
            };
            let popup = if self.state.settings_player_picker {
                crate::tui::overlay::settings_picker_layout(
                    area,
                    self.state.settings_category,
                    &raw_items,
                    10,
                )
            } else {
                crate::tui::overlay::picker_layout(area, &raw_items, confirm_label, 10)
            };
            crate::tui::overlay::picker_at(
                frame,
                area,
                popup,
                &raw_items,
                &mut self.state.player_picker_state,
                crate::tui::overlay::PickerSpec {
                    title: "",
                    confirm_label,
                    minimum_width: 10,
                    show_counter: false,
                },
                &self.theme,
                self.state.basic_terminal,
            );
        }
    }
    fn draw_subtitle_picker(&mut self, frame: &mut Frame, area: Rect) {
        if self.state.subtitle_popup || self.state.is_download_subtitle_popup {
            let items = self
                .state
                .subtitle_list
                .iter()
                .map(|(name, _)| crate::tui::text::format_subtitle_label(name))
                .collect::<Vec<_>>();
            let confirm_label = if self.state.is_download_subtitle_popup {
                "Download"
            } else {
                "Use"
            };
            crate::tui::overlay::picker(
                frame,
                area,
                &items,
                &mut self.state.subtitle_list_state,
                crate::tui::overlay::PickerSpec {
                    title: "Subtitles",
                    confirm_label,
                    minimum_width: 20,
                    show_counter: true,
                },
                &self.theme,
                self.state.basic_terminal,
            );
        }
    }

    fn draw_update_modal(&self, frame: &mut Frame, area: Rect) {
        if self.state.input_mode == crate::tui::state::InputMode::Editing {
            return;
        }

        if let Some((version, notes)) = &self.state.update_available {
            use ratatui::text::{Line, Span};
            use ratatui::widgets::Paragraph;

            let env = std::env::current_exe()
                .ok()
                .map(|p| crate::updater::apply::detect_environment(&p))
                .unwrap_or(crate::updater::apply::InstallationEnvironment::DirectReplace);

            let layout = crate::tui::overlay::update_modal_layout_with_env(
                area,
                notes,
                env.has_managed_notice(),
            );
            let popup_area = layout.popup_area;
            let display_count = layout.display_count;
            let _ = layout.has_more;

            let note_lines: Vec<&str> = notes
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .filter(|l| {
                    let lower = l.to_ascii_lowercase();
                    !lower.contains("read full changelog")
                        && !lower.contains("press [o]")
                        && !lower.contains("press o to")
                })
                .collect();

            let title_str = format!("Update Available: v{version}");
            let is_compact_modal = popup_area.width < 50;
            let buttons = match env {
                crate::updater::apply::InstallationEnvironment::Homebrew => {
                    if is_compact_modal {
                        vec![
                            Span::styled("[b]", self.theme.shortcut),
                            Span::styled(" Copy ", self.theme.text),
                            Span::styled("[o]", self.theme.shortcut),
                            Span::styled(" GitHub", self.theme.text),
                        ]
                    } else {
                        vec![
                            Span::styled("[b]", self.theme.shortcut),
                            Span::styled(" Copy Command ──── ", self.theme.text),
                            Span::styled("[o]", self.theme.shortcut),
                            Span::styled(" GitHub", self.theme.text),
                        ]
                    }
                }
                crate::updater::apply::InstallationEnvironment::Scoop => {
                    if is_compact_modal {
                        vec![
                            Span::styled("[s]", self.theme.shortcut),
                            Span::styled(" Copy ", self.theme.text),
                            Span::styled("[o]", self.theme.shortcut),
                            Span::styled(" GitHub", self.theme.text),
                        ]
                    } else {
                        vec![
                            Span::styled("[s]", self.theme.shortcut),
                            Span::styled(" Copy Command ──── ", self.theme.text),
                            Span::styled("[o]", self.theme.shortcut),
                            Span::styled(" GitHub", self.theme.text),
                        ]
                    }
                }
                crate::updater::apply::InstallationEnvironment::Termux
                | crate::updater::apply::InstallationEnvironment::Flatpak
                | crate::updater::apply::InstallationEnvironment::Snap
                | crate::updater::apply::InstallationEnvironment::ReadOnly => vec![
                    Span::styled("[o]", self.theme.shortcut),
                    Span::styled(" Open GitHub", self.theme.text),
                ],
                crate::updater::apply::InstallationEnvironment::DirectReplace
                | crate::updater::apply::InstallationEnvironment::WindowsHelper => {
                    if is_compact_modal {
                        vec![
                            Span::styled("[u]", self.theme.shortcut),
                            Span::styled(" Update ", self.theme.text),
                            Span::styled("[o]", self.theme.shortcut),
                            Span::styled(" GitHub", self.theme.text),
                        ]
                    } else {
                        vec![
                            Span::styled("[u]", self.theme.shortcut),
                            Span::styled(" Update ──── ", self.theme.text),
                            Span::styled("[o]", self.theme.shortcut),
                            Span::styled(" GitHub", self.theme.text),
                        ]
                    }
                }
            };

            let inner_area = crate::tui::widgets::ModalFrame::new(
                &title_str,
                &self.theme,
                self.state.basic_terminal,
            )
            .title_bottom(Line::from(buttons))
            .render(frame, popup_area, area);

            let mut text = vec![Line::from("")];
            match env {
                crate::updater::apply::InstallationEnvironment::Homebrew => {
                    text.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled("Homebrew Managed • Run: ", self.theme.text_dim),
                        Span::styled(
                            "brew upgrade moviebox-tui",
                            self.theme
                                .shortcut
                                .add_modifier(ratatui::style::Modifier::BOLD),
                        ),
                    ]));
                    text.push(Line::from(""));
                }
                crate::updater::apply::InstallationEnvironment::Scoop => {
                    text.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled("Scoop Managed • Run: ", self.theme.text_dim),
                        Span::styled(
                            "scoop update moviebox-tui",
                            self.theme
                                .shortcut
                                .add_modifier(ratatui::style::Modifier::BOLD),
                        ),
                    ]));
                    text.push(Line::from(""));
                }
                crate::updater::apply::InstallationEnvironment::Termux => {
                    text.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(
                            "Termux / Android • Re-run installer script to update",
                            self.theme.accent,
                        ),
                    ]));
                    text.push(Line::from(""));
                }
                crate::updater::apply::InstallationEnvironment::Flatpak => {
                    text.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled("Flatpak sandbox • Run: flatpak update", self.theme.accent),
                    ]));
                    text.push(Line::from(""));
                }
                crate::updater::apply::InstallationEnvironment::Snap => {
                    text.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(
                            "Snap sandbox • Run: sudo snap refresh moviebox-tui",
                            self.theme.accent,
                        ),
                    ]));
                    text.push(Line::from(""));
                }
                crate::updater::apply::InstallationEnvironment::ReadOnly => {
                    text.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(
                            "Binary is read-only • Update via package manager",
                            self.theme.accent,
                        ),
                    ]));
                    text.push(Line::from(""));
                }
                crate::updater::apply::InstallationEnvironment::DirectReplace
                | crate::updater::apply::InstallationEnvironment::WindowsHelper => {}
            }

            let mut current_category = "Added";
            let mut rendered_bullets = 0;

            for line in &note_lines {
                let trimmed = line.trim();
                if trimmed.starts_with("### ")
                    || trimmed.starts_with("## ")
                    || trimmed.starts_with("# ")
                {
                    let title = trimmed.trim_start_matches('#').trim();
                    if title.eq_ignore_ascii_case("Fixed") || title.eq_ignore_ascii_case("Fixes") {
                        current_category = "Fixed";
                    } else if title.eq_ignore_ascii_case("Added")
                        || title.eq_ignore_ascii_case("Features")
                        || title.eq_ignore_ascii_case("New Features")
                    {
                        current_category = "Added";
                    } else if title.eq_ignore_ascii_case("Changed") {
                        current_category = "Changed";
                    } else if title.eq_ignore_ascii_case("Performance")
                        || title.eq_ignore_ascii_case("Perf")
                    {
                        current_category = "Perf";
                    } else {
                        current_category = title;
                    }
                    continue;
                }

                if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
                    if rendered_bullets >= display_count {
                        break;
                    }
                    rendered_bullets += 1;
                    let bullet = trimmed[2..].trim();
                    let mut spans = vec![Span::raw("  ")];

                    let (badge_style, badge_text) = match current_category {
                        "Fixed" => (
                            self.theme
                                .rating
                                .add_modifier(ratatui::style::Modifier::BOLD),
                            "[Fixed] ",
                        ),
                        "Changed" => (
                            self.theme
                                .sapphire
                                .add_modifier(ratatui::style::Modifier::BOLD),
                            "[Changed] ",
                        ),
                        "Perf" => (
                            self.theme
                                .accent
                                .add_modifier(ratatui::style::Modifier::BOLD),
                            "[Perf] ",
                        ),
                        _ => (
                            self.theme.teal.add_modifier(ratatui::style::Modifier::BOLD),
                            "[Added] ",
                        ),
                    };
                    spans.push(Span::styled(badge_text, badge_style));

                    if let Some(rest) = bullet.strip_prefix("**") {
                        if let Some(end) = rest.find("**") {
                            let title = &rest[..end];
                            let after = &rest[end + 2..];
                            let (colon, rest) = if let Some(stripped) = after.strip_prefix(':') {
                                (": ", stripped.trim())
                            } else {
                                ("", after.trim())
                            };
                            let clean_rest = rest.replace('`', "");
                            spans.push(Span::styled(
                                title,
                                self.theme.text.add_modifier(ratatui::style::Modifier::BOLD),
                            ));
                            if !colon.is_empty() {
                                spans.push(Span::styled(colon, self.theme.subtext1));
                            }
                            if !clean_rest.is_empty() {
                                let prefix_w = 2
                                    + badge_text.len()
                                    + crate::tui::text::width(title)
                                    + colon.len();
                                let budget =
                                    (inner_area.width as usize).saturating_sub(prefix_w + 2);
                                if budget > 0 {
                                    spans.push(Span::styled(
                                        crate::tui::text::truncate_width(&clean_rest, budget)
                                            .into_owned(),
                                        self.theme.text_dim,
                                    ));
                                }
                            }
                        } else {
                            let clean = bullet.replace('`', "");
                            let budget = (inner_area.width as usize)
                                .saturating_sub(2 + badge_text.len() + 2);
                            spans.push(Span::styled(
                                crate::tui::text::truncate_width(&clean, budget).into_owned(),
                                self.theme.text,
                            ));
                        }
                    } else {
                        let clean = bullet.replace('`', "");
                        let budget =
                            (inner_area.width as usize).saturating_sub(2 + badge_text.len() + 2);
                        spans.push(Span::styled(
                            crate::tui::text::truncate_width(&clean, budget).into_owned(),
                            self.theme.text,
                        ));
                    }
                    text.push(Line::from(spans));
                }
            }

            if rendered_bullets == 0 {
                text.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled("No release highlights provided.", self.theme.text_dim),
                ]));
            }
            text.push(Line::from(""));

            let popup = Paragraph::new(text);
            frame.render_widget(popup, inner_area);
        }
    }

    fn draw_updating_modal(&self, frame: &mut Frame, area: Rect) {
        if !self.state.is_updating {
            return;
        }

        use ratatui::layout::Alignment;
        use ratatui::text::{Line, Span};
        use ratatui::widgets::Paragraph;

        let width = 42.min(area.width.saturating_sub(4)).max(32);
        let height = 5.min(area.height.saturating_sub(2)).max(3);
        let x = area.x + area.width.saturating_sub(width) / 2;
        let search_y = crate::tui::overlay::home_search_y(area);
        let y = search_y.min(area.bottom().saturating_sub(height));
        let popup_area = ratatui::layout::Rect::new(x, y, width, height);

        let target_version = self
            .state
            .update_release
            .as_ref()
            .map(|r| r.version.as_str())
            .unwrap_or("latest");
        let title_str = format!("Updating: v{target_version}");

        let inner_area = crate::tui::widgets::ModalFrame::new(
            &title_str,
            &self.theme,
            self.state.basic_terminal,
        )
        .render(frame, popup_area, area);

        let spinner =
            crate::tui::widgets::loading_spinner(self.state.tick_count, self.state.basic_terminal);

        let progress_msg = self
            .state
            .update_progress_msg
            .as_deref()
            .unwrap_or("Applying update...");

        let action_text = if progress_msg.contains("SHA256") || progress_msg.contains("checksum") {
            "Verifying checksum"
        } else if progress_msg.contains("Extracting") || progress_msg.contains("Applying") {
            "Installing binary"
        } else {
            "Downloading release"
        };

        let text = vec![
            Line::from(""),
            Line::from(vec![
                Span::styled(
                    format!("{spinner} "),
                    self.theme
                        .accent
                        .add_modifier(ratatui::style::Modifier::BOLD),
                ),
                Span::styled(
                    action_text,
                    self.theme.text.add_modifier(ratatui::style::Modifier::BOLD),
                ),
            ])
            .alignment(Alignment::Center),
            Line::from(""),
        ];
        let popup = Paragraph::new(text);
        frame.render_widget(popup, inner_area);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn test_download_bar_rendering_modern_and_basic() {
        let backend = TestBackend::new(100, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        app.state.download_progress = Some(93.2);
        app.state.download_title = Some("Ek Deewane Ki Deewaniyat".to_string());
        app.state.download_status = Some("778.6 MB | 4.6 MB/s | ETA 00:12".to_string());
        app.state.basic_terminal = false;
        terminal
            .draw(|f| {
                app.draw(f);
            })
            .unwrap();

        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..100 {
                let cell = terminal.backend().buffer().cell((x, y)).unwrap();
                rendered.push_str(cell.symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("Downloading"));
        assert!(rendered.contains("Ek Deewane Ki Deewaniyat"));
        assert!(rendered.contains("[p] Pause"));
        assert!(rendered.contains("[x] Cancel"));
        assert!(rendered.contains("93.2%"));
        assert!(rendered.contains("778.6 MB"));
        assert!(rendered.contains("4.6 MB/s"));
        assert!(rendered.contains("00:12 left"));

        app.state.basic_terminal = true;
        terminal
            .draw(|f| {
                app.draw(f);
            })
            .unwrap();

        let mut basic_rendered = String::new();
        for y in 0..24 {
            for x in 0..100 {
                let cell = terminal.backend().buffer().cell((x, y)).unwrap();
                basic_rendered.push_str(cell.symbol());
            }
            basic_rendered.push('\n');
        }

        assert!(basic_rendered.contains("[DL]"));
        assert!(basic_rendered.contains("===="));
        assert!(basic_rendered.contains("[p] Pause"));
        assert!(basic_rendered.contains("[x] Cancel"));

        let narrow_backend = TestBackend::new(45, 24);
        let mut narrow_terminal = Terminal::new(narrow_backend).unwrap();
        let res = narrow_terminal.draw(|f| {
            app.draw(f);
        });
        assert!(res.is_ok());
    }

    #[test]
    fn network_monitor_keeps_metrics_visible_with_long_adapter_names() {
        // The clock bar reserves one row, so 50×15 is the minimum full
        // terminal size that leaves the 50×14 content viewport available.
        let backend = TestBackend::new(50, 15);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        app.state.show_network_monitor = true;
        app.state.network_snapshot = crate::tui::network::NetworkSnapshot {
            adapter: "A very long wireless network adapter name that would otherwise wrap".into(),
            isp_name: None,
            received_bytes_per_sec: 1024 * 1024,
            sent_bytes_per_sec: 512 * 1024,
            latency_ms: Some(24),
            connected: true,
            available: true,
            checked: true,
        };

        terminal.draw(|frame| app.draw(frame)).unwrap();

        let mut rendered = String::new();
        for y in 0..14 {
            for x in 0..50 {
                rendered.push_str(terminal.backend().buffer().cell((x, y)).unwrap().symbol());
            }
            rendered.push('\n');
        }
        assert!(rendered.contains("TCP LATENCY"));
        assert!(rendered.contains("DOWNLOAD"));
        assert!(rendered.contains("UPLOAD"));
        assert!(rendered.contains("2s updates"));
        assert!(rendered.contains("N / Esc to close"));
    }

    #[test]
    fn test_download_panel_stays_visible_while_resuming() {
        let backend = TestBackend::new(100, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        app.state.download_status = Some("Resuming...".to_string());
        app.state.download_title = Some("Test Movie".to_string());

        terminal
            .draw(|frame| {
                app.draw(frame);
            })
            .unwrap();

        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..100 {
                rendered.push_str(terminal.backend().buffer().cell((x, y)).unwrap().symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("Resuming..."));
        assert!(rendered.contains("Preparing"));
        assert!(rendered.contains("Test Movie"));

        // Use ASCII-safe rendering for this cross-platform state assertion.
        // macOS terminals can report a different display width for the pause glyph.
        app.state.basic_terminal = true;
        app.state.download_status = Some("Paused".to_string());
        app.state.download_progress = Some(42.0);
        app.state.download_queue_total = 3;
        app.state.download_queue.push_back((1, 2));
        app.state.download_queue.push_back((1, 3));
        terminal.draw(|frame| app.draw(frame)).unwrap();

        let mut paused_rendered = String::new();
        for y in 0..24 {
            for x in 0..100 {
                paused_rendered
                    .push_str(terminal.backend().buffer().cell((x, y)).unwrap().symbol());
            }
            paused_rendered.push('\n');
        }
        assert!(paused_rendered.contains("[PAUSED]"));
        assert!(paused_rendered.contains("[r] Resume"));
        assert!(paused_rendered.contains("S01E01 (1/3)"));

        app.state.download_status = Some("Completed".to_string());
        app.state.download_progress = Some(100.0);
        terminal.draw(|frame| app.draw(frame)).unwrap();

        let mut completed_rendered = String::new();
        for y in 0..24 {
            for x in 0..100 {
                completed_rendered
                    .push_str(terminal.backend().buffer().cell((x, y)).unwrap().symbol());
            }
            completed_rendered.push('\n');
        }
        assert!(completed_rendered.contains("[DONE]"));
        assert!(completed_rendered.contains("[✓] Done"));
        assert!(!completed_rendered.contains("[x] Cancel"));
    }

    #[test]
    fn test_download_bar_dimmed_when_modal_active() {
        let backend = TestBackend::new(100, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        app.state.download_progress = Some(50.0);
        app.state.download_title = Some("Test Movie".to_string());
        app.state.show_settings_popup = true;

        let res = terminal.draw(|f| {
            app.draw(f);
        });
        assert!(res.is_ok());
    }

    #[test]
    fn test_update_modal_rendering_and_markdown_formatting() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        let notes = "### Added\n- **Anchored Provider Selection Menu**: Replaced immediate mouse cycling\n- Added dedicated keyboard navigation\n### Fixed\n- **Stream Table Alignment**: Corrected column budget\n";
        app.state.update_available = Some(("0.1.18".to_string(), notes.to_string()));

        terminal
            .draw(|f| {
                app.draw(f);
            })
            .unwrap();

        let mut rendered = String::new();
        for y in 0..30 {
            for x in 0..100 {
                let cell = terminal.backend().buffer().cell((x, y)).unwrap();
                rendered.push_str(cell.symbol());
            }
            rendered.push('\n');
        }
        assert!(rendered.contains("Update Available: v0.1.18"));
        assert!(rendered.contains("v0.1.18"));
        assert!(!rendered.contains("▌"));
        assert!(rendered.contains("[Added]"));
        assert!(rendered.contains("[Fixed]"));
        assert!(rendered.contains("Anchored Provider Selection Menu:"));
        assert!(rendered.contains("Stream Table Alignment:"));
        assert!(!rendered.contains("**Anchored"));
        assert!(!rendered.contains("**Stream"));
        assert!(rendered.contains("[u]"));
        assert!(rendered.contains("[o]"));
    }

    #[test]
    fn test_updating_modal_pipeline_rendering_and_geometry() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        app.state.is_updating = true;
        app.state.update_progress_msg =
            Some("Downloading MovieBox_macOS_Universal.tar.gz...".to_string());
        app.state.basic_terminal = false;

        terminal
            .draw(|f| {
                app.draw(f);
            })
            .unwrap();

        let mut rendered = String::new();
        for y in 0..30 {
            for x in 0..100 {
                let cell = terminal.backend().buffer().cell((x, y)).unwrap();
                rendered.push_str(cell.symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("Updating: v"));
        assert!(rendered.contains("Downloading release"));
        assert!(!rendered.contains("⚠"));

        app.state.basic_terminal = true;
        app.state.update_progress_msg = Some("Applying update...".to_string());
        terminal
            .draw(|f| {
                app.draw(f);
            })
            .unwrap();

        let mut basic_rendered = String::new();
        for y in 0..30 {
            for x in 0..100 {
                let cell = terminal.backend().buffer().cell((x, y)).unwrap();
                basic_rendered.push_str(cell.symbol());
            }
            basic_rendered.push('\n');
        }
        assert!(basic_rendered.contains("Updating: v"));
        assert!(basic_rendered.contains("Installing binary"));
        assert!(!basic_rendered.contains("[!]"));

        // One row is reserved for the persistent clock bar.
        let min_backend = TestBackend::new(50, 15);
        let mut min_terminal = Terminal::new(min_backend).unwrap();
        app.state.basic_terminal = false;
        app.state.update_progress_msg =
            Some("Downloading MovieBox_macOS_Universal.tar.gz...".to_string());
        min_terminal
            .draw(|f| {
                app.draw(f);
            })
            .unwrap();
        let mut min_rendered = String::new();
        for y in 0..15 {
            for x in 0..50 {
                let cell = min_terminal.backend().buffer().cell((x, y)).unwrap();
                min_rendered.push_str(cell.symbol());
            }
            min_rendered.push('\n');
        }
        assert!(min_rendered.contains("Updating: v"));
        assert!(min_rendered.contains("Downloading release"));
        assert!(!min_rendered.contains("Please wait"));
    }

    #[test]
    fn compact_download_panel_prioritizes_speed_and_eta() {
        let backend = TestBackend::new(60, 8);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        app.state.download_progress = Some(47.5);
        app.state.download_title = Some("Compact Layout Regression".to_string());
        app.state.download_status = Some("512 MB | 3.2 MB/s | ETA 02:10".to_string());

        terminal
            .draw(|frame| {
                app.draw_download_gauge(frame, Some(frame.area()));
            })
            .unwrap();

        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(rendered.contains("3.2 MB/s"));
        assert!(rendered.contains("02:10 left"));
    }

    #[test]
    fn download_gauge_renders_safely_across_compact_terminal_sizes() {
        for (width, height) in [(16, 4), (20, 5), (32, 6), (45, 8), (60, 8), (100, 12)] {
            let backend = TestBackend::new(width, height);
            let mut terminal = Terminal::new(backend).unwrap();
            let mut app = App::new();
            app.state.download_progress = Some(47.5);
            app.state.download_title = Some("Compact Layout Regression".to_string());
            app.state.download_status = Some("512 MB | 3.2 MB/s | ETA 02:10".to_string());

            terminal
                .draw(|frame| {
                    app.draw_download_gauge(frame, Some(frame.area()));
                })
                .unwrap();

            if width >= 32 && height >= 6 {
                let rendered = terminal
                    .backend()
                    .buffer()
                    .content()
                    .iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>();
                assert!(
                    rendered.contains("47.5%"),
                    "progress percentage missing at {width}x{height}"
                );
            }
        }
    }
}
