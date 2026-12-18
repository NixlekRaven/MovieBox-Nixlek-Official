use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const INTRO_VIDEO: &[u8] = include_bytes!("../assets/nixlek_intro.mp4");

#[derive(Clone, Copy, PartialEq, Eq)]
enum IntroPlayer {
    Mpv,
    Vlc,
    Iina,
}

impl IntroPlayer {
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Mpv => &["mpv", "mpv.exe"],
            Self::Vlc => &["vlc", "vlc.exe"],
            Self::Iina => &["iina-cli"],
        }
    }

    fn configured_path(self, config: &crate::config::Config) -> Option<PathBuf> {
        let (key, saved_path) = match self {
            Self::Mpv => ("MOVIEBOX_MPV_PATH", config.mpv_path.as_deref()),
            Self::Vlc => ("MOVIEBOX_VLC_PATH", config.vlc_path.as_deref()),
            Self::Iina => ("MOVIEBOX_IINA_PATH", config.iina_path.as_deref()),
        };
        std::env::var_os(key)
            .map(PathBuf::from)
            .or_else(|| saved_path.map(PathBuf::from))
            .filter(|p| !p.as_os_str().is_empty())
    }

    fn command(self, executable: &Path, video: &Path) -> Command {
        let mut command = Command::new(executable);
        match self {
            Self::Mpv | Self::Iina => {
                command
                    .arg("--no-audio")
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
                    .arg("--play-and-exit")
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
    // Android's headless Termux session cannot guarantee a separate window or
    // wait for an external Android intent player to finish. Only attempt playback
    // there when a real X11/Wayland desktop is present.
    if cfg!(target_os = "android") && !crate::player::has_graphical_display() {
        log::info!("skipping windowed intro in headless Termux");
        return false;
    }

    let video = match video_path() {
        Ok(path) => path,
        Err(error) => {
            log::warn!("could not prepare the packaged intro video: {error}");
            return false;
        }
    };

    let config = crate::config::load();
    #[cfg(target_os = "macos")]
    let players = [IntroPlayer::Mpv, IntroPlayer::Iina, IntroPlayer::Vlc];
    #[cfg(not(target_os = "macos"))]
    let players = [IntroPlayer::Mpv, IntroPlayer::Vlc, IntroPlayer::Iina];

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
        {
            let app_path = match player {
                IntroPlayer::Vlc => Some("/Applications/VLC.app/Contents/MacOS/VLC"),
                IntroPlayer::Iina => Some("/Applications/IINA.app/Contents/MacOS/iina-cli"),
                IntroPlayer::Mpv => None,
            };
            if let Some(path) = app_path.map(PathBuf::from) {
                if path.is_file() && !candidates.contains(&path) {
                    candidates.push(path);
                }
            }
        }

        for executable in candidates {
            match player.command(&executable, &video).status() {
                Ok(status) => {
                    if !status.success() {
                        log::warn!("intro player exited with status {status}");
                    }
                    return status.success();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intro_player_commands_are_windowed_and_muted() {
        let video = Path::new("intro.mp4");
        for player in [IntroPlayer::Mpv, IntroPlayer::Vlc, IntroPlayer::Iina] {
            let command = player.command(Path::new("player"), video);
            let args: Vec<String> = command
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            assert!(args.iter().any(|arg| arg == "--no-audio"));
            assert!(!args
                .iter()
                .any(|arg| arg == "--fullscreen" || arg == "-f"));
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
