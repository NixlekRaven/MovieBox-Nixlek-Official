use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const INTRO_VIDEO: &[u8] = include_bytes!("../assets/nixlek_intro.mp4");

#[derive(Clone, Copy, PartialEq, Eq)]
enum IntroPlayer {
    Mpv,
    Vlc,
}

impl IntroPlayer {
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Mpv => &["mpv", "mpv.exe"],
            Self::Vlc => &["vlc", "vlc.exe"],
        }
    }

    fn configured_path(self, config: &crate::config::Config) -> Option<PathBuf> {
        let (key, saved_path) = match self {
            Self::Mpv => ("MOVIEBOX_MPV_PATH", config.mpv_path.as_deref()),
            Self::Vlc => ("MOVIEBOX_VLC_PATH", config.vlc_path.as_deref()),
        };
        std::env::var_os(key)
            .map(PathBuf::from)
            .or_else(|| saved_path.map(PathBuf::from))
            .filter(|p| !p.as_os_str().is_empty())
    }

    fn command(self, executable: &Path, video: &Path) -> Command {
        let mut command = Command::new(executable);
        match self {
            Self::Mpv => {
                command
                    .arg("--no-audio")
                    .arg("--length=10")
                    .arg("--force-window=yes")
                    .arg("--keep-open=no")
                    .arg("--really-quiet")
                    .arg("--osc=no")
                    .arg("--input-default-bindings=no")
                    .arg("--input-vo-keyboard=no")
                    .arg("--")
                    .arg(video);
            }
            Self::Vlc => {
                command
                    .arg("--no-audio")
                    .arg("--run-time=10")
                    .arg("--play-and-exit")
                    .arg("--no-one-instance")
                    .arg("--no-video-title-show")
                    .arg("--qt-minimal-view")
                    .arg("--key-quit=0")
                    .arg("--key-play-pause=0")
                    .arg("--key-stop=0")
                    .arg("--key-next=0")
                    .arg("--key-prev=0")
                    .arg(video);
            }
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }
}

fn executable_in_path(name: &str) -> Option<PathBuf> {
    let candidate = Path::new(name);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|directory| {
        let path = directory.join(name);
        path.is_file().then_some(path)
    })
}

fn video_path() -> std::io::Result<PathBuf> {
    let path = crate::config::cache_dir()
        .join("intro")
        .join("nixlek_intro.mp4");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::read(&path).ok().as_deref() != Some(INTRO_VIDEO) {
        crate::cache::atomic_write_file(&path, INTRO_VIDEO)?;
    }
    Ok(path)
}

/// Plays the packaged intro in a separate window and waits for playback to finish.
pub fn play() -> bool {
    // Android and Termux use a self-contained terminal animation: it works in
    // both headless shells and graphical terminal sessions without an external
    // video player or Android intent hand-off.
    #[cfg(target_os = "android")]
    {
        return play_android_terminal_intro();
    }

    let video = match video_path() {
        Ok(path) => path,
        Err(error) => {
            log::warn!("could not prepare the packaged intro video: {error}");
            return false;
        }
    };

    let config = crate::config::load();
    let players = [IntroPlayer::Mpv, IntroPlayer::Vlc];

    for player in players {
        let mut candidates = Vec::new();
        if let Some(path) = player.configured_path(&config) {
            candidates.push(path);
        }
        for name in player.names() {
            if let Some(path) = executable_in_path(name) {
                if !candidates.contains(&path) {
                    candidates.push(path);
                }
            }
        }

        #[cfg(target_os = "windows")]
        if player == IntroPlayer::Vlc {
            for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
                if let Some(root) = std::env::var_os(variable) {
                    let path = PathBuf::from(root)
                        .join("VideoLAN")
                        .join("VLC")
                        .join("vlc.exe");
                    if path.is_file() && !candidates.contains(&path) {
                        candidates.push(path);
                    }
                }
            }
        }

        #[cfg(target_os = "macos")]
        if player == IntroPlayer::Vlc {
            let mut app_paths = vec![PathBuf::from("/Applications/VLC.app/Contents/MacOS/VLC")];
            if let Some(home) = dirs::home_dir() {
                app_paths.push(home.join("Applications/VLC.app/Contents/MacOS/VLC"));
            }
            for path in app_paths {
                if path.is_file() && !candidates.contains(&path) {
                    candidates.push(path);
                }
            }
        }

        for executable in candidates {
            match player.command(&executable, &video).status() {
                Ok(status) => {
                    // VLC may report exit code 1 after a normal GUI playback session.
                    let completed = status.success()
                        || (matches!(player, IntroPlayer::Vlc) && status.code() == Some(1));
                    if completed {
                        return true;
                    }
                    log::warn!(
                        "intro player {} exited with status {status}; trying the next available player",
                        executable.display()
                    );
                }
                Err(error) => {
                    log::debug!(
                        "could not start intro player {}: {error}",
                        executable.display()
                    );
                }
            }
        }
    }

    log::warn!("no supported video player found; skipping the packaged intro");
    false
}

#[cfg(target_os = "android")]
fn play_android_terminal_intro() -> bool {
    use std::{
        io::{self, Write},
        thread,
        time::Duration,
    };

    use crossterm::{
        cursor,
        queue,
        style::{Color, Print, ResetColor, SetForegroundColor},
        terminal::{self, Clear, ClearType},
    };

    const FRAMES: u32 = 30;
    const FRAME_DELAY: Duration = Duration::from_millis(100);
    const LOGO: [&str; 5] = [
        "╔══════════════════════════════════════════════════════════════╗",
        "║   ███╗   ██╗██╗██╗  ██╗██╗     ███████╗██╗  ██╗             ║",
        "║   ████╗  ██║██║╚██╗██╔╝██║     ██╔════╝██║ ██╔╝             ║",
        "║   ██╔██╗ ██║██║ ╚███╔╝ ██║     █████╗  █████╔╝              ║",
        "║   ██║╚██╗██║██║ ██╔██╗ ██║     ██╔══╝  ██╔═██╗              ║",
        "║   ██║ ╚████║██║██╔╝ ██╗███████╗███████╗██║  ██╗             ║",
        "╚══════════════════════════════════════════════════════════════╝",
    ];

    fn centered(line: &str, width: usize) -> String {
        let len = line.chars().count();
        let left = width.saturating_sub(len) / 2;
        format!("{}{}\r\n", " ".repeat(left), line)
    }

    let (width, height) = terminal::size().unwrap_or((80, 24));
    let width = usize::from(width);
    let mut stdout = io::stdout();

    if crossterm::execute!(stdout, cursor::Hide, Clear(ClearType::All)).is_err() {
        return false;
    }

    for frame in 0..FRAMES {
        let progress = (frame + 1) * 100 / FRAMES;
        let filled = (width.saturating_sub(26) * progress as usize) / 100;
        let bar_width = width.saturating_sub(26).min(42);
        let filled = filled.min(bar_width);
        let bar = format!(
            "[{}{}] {:>3}%",
            "█".repeat(filled),
            "─".repeat(bar_width.saturating_sub(filled)),
            progress
        );
        let pulse = (frame % 20) as u8;
        let accent = if pulse < 10 {
            Color::Rgb(155, 90 + pulse.saturating_mul(10), 255)
        } else {
            Color::Rgb(70, 190 + pulse.saturating_mul(5), 255)
        };

        let mut scene = String::new();
        let top = "✦  N I X L E K   /   CINEMATIC TERMINAL BOOT  ✦";
        scene.push_str(&"\r\n".repeat(usize::from(height.saturating_sub(14)) / 2));
        scene.push_str(&centered("╭──────────────────────────────────────────────────────────────╮", width));
        scene.push_str(&centered(top, width));
        scene.push_str(&centered("╰──────────────────────────────────────────────────────────────╯", width));
        for line in LOGO.iter().skip(1).take(5) {
            scene.push_str(&centered(line, width));
        }
        scene.push_str(&centered("B U I L T   F O R   P E R F O R M A N C E", width));
        scene.push_str(&centered(&bar, width));
        let scan = match frame % 4 {
            0 => "◈  INITIALIZING VISUAL ENGINE       ···········",
            1 => "◈  LOADING PROVIDER INTERFACE       ▰··········",
            2 => "◈  CALIBRATING STREAM DECK          ▰▰▰········",
            _ => "◈  READYING YOUR MOVIE EXPERIENCE   ▰▰▰▰▰▰▰▰▰▰",
        };
        scene.push_str(&centered(scan, width));

        if queue!(
            stdout,
            cursor::MoveTo(0, 0),
            Clear(ClearType::All),
            SetForegroundColor(accent),
            Print(scene),
            ResetColor
        )
        .and_then(|_| stdout.flush())
        .is_err()
        {
            let _ = crossterm::execute!(stdout, cursor::Show, Clear(ClearType::All));
            return false;
        }
        thread::sleep(FRAME_DELAY);
    }

    let _ = crossterm::execute!(stdout, ResetColor, cursor::Show, Clear(ClearType::All));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intro_player_commands_are_windowed_and_muted() {
        let video = Path::new("intro.mp4");
        for player in [IntroPlayer::Mpv, IntroPlayer::Vlc] {
            let command = player.command(Path::new("player"), video);
            let args: Vec<String> = command
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            assert!(args.iter().any(|arg| arg == "--no-audio"));\n            assert!(args.iter().any(|arg| arg == "--length=10" || arg == "--run-time=10"));
            assert!(!args.iter().any(|arg| arg == "--fullscreen" || arg == "-f"));
            assert!(args.iter().any(|arg| arg == "intro.mp4"));
        }
    }

    #[test]
    fn packaged_intro_is_materialized_in_the_cache() {
        let path = video_path().expect("intro asset should be materialized");
        let bytes = std::fs::read(path).expect("cached intro should be readable");
        assert_eq!(bytes.as_slice(), INTRO_VIDEO);
    }

    #[test]
    fn intro_asset_is_packaged() {
        assert!(INTRO_VIDEO.len() > 100_000);
        assert_eq!(&INTRO_VIDEO[4..8], b"ftyp");
    }
}
