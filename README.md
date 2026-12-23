<div align="center">

# MovieBox-Nixlek

**A cross-platform terminal app to discover, stream, and download movies, TV shows, anime, and live TV.**

[![Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4?logo=windows)](#requirements)
[![macOS](https://img.shields.io/badge/platform-macOS-000000?logo=apple)](#macos)
[![Android](https://img.shields.io/badge/platform-Android%20Termux-3DDC84?logo=android&logoColor=white)](#android-termux)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg)](#license)

**Windows, macOS, and Android Termux builds by Nixlek.**

</div>

## ✨ What's New in v0.1.39
<blockquote>
<strong>What's changed since v0.1.38</strong> — this update brings a broad terminal-UI refresh, improved provider/search/poster handling, a more complete download manager, a redesigned startup experience, and substantial reliability and security hardening.

### 🎨 Interface, navigation & startup
- **New six-second NIXLEK startup intro:** a built-in, animated brand sequence with a boot-status progression, rendered directly in the terminal on every supported platform.
- **Centred intro layout:** the animation is positioned horizontally and vertically using the current terminal dimensions and adapts to the available viewport.
- **No external intro video:** the startup animation does not require VLC, MPV, a video file, a network connection, or a separate window.
- **Full-terminal presentation:** the app uses the terminal alternate screen and renders across the available terminal viewport; the host terminal window remains under the user's control.
- **Persistent live clock:** local date and time stay visible in the bottom bar and refresh every second.
- **Responsive home/catalogue layout:** result columns adapt to terminal width, with layout handling for narrow, resized, and very small terminals.
- **Refined home, search and details screens:** clearer information hierarchy, improved spacing, responsive panes, and better synopsis placement.
- **Provider-specific visual identity:** distinct provider accents and glyphs for MovieBox, 4KHDHub, BDIX CircleFTP, BDIX DhakaFlix, Stremio Add-ons, and DramaChi, with readable ASCII alternatives for basic terminals.
- **Improved poster placeholders:** animated loading states show that artwork is being fetched; fallback placeholders use the title's initials and provider identity when artwork is unavailable.
- **Better keyboard and mouse interaction:** more consistent controls across screens, clickable download actions, and safer handling of active text-entry fields and popups.
- **More useful help and controls documentation:** updated shortcuts include pause, resume, and the Network Monitor.

### 🔎 Search, catalogue & provider improvements
- **Provider-aware result identity:** results with matching IDs or titles from different providers remain separate instead of overwriting or incorrectly deduplicating one another.
- **Smarter result enrichment:** later homepage pages can fill missing posters and release years without replacing already-known titles or useful metadata.
- **Provider-scoped browse metrics:** rating, trending, and popularity data are kept separate for each provider.
- **Improved search previews:** matching preview metadata can supply missing synopsis/details without mixing results from different providers.
- **More reliable artwork discovery:** search posters are validated before being cached; when a search poster is missing or unusable, the app can try the canonical artwork from the details response.
- **4KHDHub poster parsing:** lazy-loaded image attributes and `srcset` candidates are checked in order; empty, placeholder, data, and unsafe URLs are skipped in favour of valid artwork.
- **BDIX CircleFTP poster URLs:** relative and absolute poster paths are normalized, while empty and non-HTTP(S) URLs are rejected.
- **BDIX DhakaFlix artwork lookup:** details can retrieve poster images from the provider's folder-items endpoint, recognizing common image formats while ignoring video files.
- **Safer poster downloads:** interrupted or truncated image responses are rejected rather than decoded or cached as if they were complete.
- **Provider-aware title cleanup:** MovieBox-specific tags are cleaned only for MovieBox results; other providers retain legitimate title suffixes and director's/extended-cut parentheses in details and download filenames.

### ⬇️ Downloads & subtitles
- **Choose the destination before downloading:** the download flow prompts for a save folder before starting an episode or season download.
- **Destination validation:** paths support home-directory expansion and spaces, are checked before use, and invalid folders can be corrected without silently starting a download.
- **Safer destination boundaries:** paths that escape the configured download root through parent segments or existing symlinks are rejected.
- **Pause and resume controls:** press `p` to pause and `r` to resume; partial data is retained for resumable transfers.
- **Season-queue recovery:** an interrupted episode is returned to the front of the queue when resuming, rather than being lost behind later episodes.
- **Separate cancel behaviour:** press `x` to cancel; partial download data is preserved, and cancellation is distinct from pausing.
- **Mouse download controls:** the download panel provides pause/resume and cancel hit areas, with guards against clicks during state transitions.
- **More informative progress panel:** displays progress, downloaded and remaining size, transfer speed, ETA, and queue state when available.
- **Compact ETA formatting:** days, hours, minutes, and seconds use only the necessary `d`, `h`, `m`, and `s` units (for example, `1d 2h 8m`, `1h 12m 8s`, or `42s`).
- **Better compact-terminal priorities:** speed and ETA remain prioritised when the terminal is too narrow to show every metric.
- **Safer replacement of existing downloads:** a completed file is backed up while a replacement is installed and restored if installation fails.
- **Stricter download validation:** resumed and segmented transfers validate the full HTTP Content-Range values and reject impossible, truncated, inverted, or over-wide ranges.
- **Chunk-size protection:** regular and segmented downloads reject chunks that exceed the remaining expected size before writing invalid data.
- **More dependable segmented progress:** progress batches are retained when the receiver is temporarily back-pressured, and valid partial data is flushed and synced before a transfer error is returned.
- **Safer filenames:** Windows reserved device names—including extended device-name variants—are handled when generating download filenames.
- **Bounded resume metadata:** oversized or corrupt resume sidecars are discarded rather than read without a size limit.
- **Bounded subtitle transfers:** subtitle downloads have a 20 MiB maximum, an 8-second per-read timeout, and a 30-second overall deadline; empty or interrupted responses are rejected.

### 🌐 Network monitor & automatic updates
- **Live Network Monitor:** open it with `n`; view connection status, TCP latency, local adapter information, and live upload/download traffic where supported.
- **More reliable telemetry:** a failed interface-counter read resets the sampling baseline instead of producing a misleading bandwidth spike when readings recover.
- **Faster update checks:** automatic update checks run on application startup when enabled, rather than waiting for an hourly check window.
- **Hardened update source validation:** updater requests are restricted to trusted GitHub release hosts; redirect destinations are checked before following them and redirect chains are limited.
- **Bounded update downloads:** release metadata, checksum manifests, archives, extracted binaries, and diagnostic error responses have explicit size limits.
- **Checksum verification:** downloaded release assets are verified against their SHA-256 checksums before installation.
- **Safer archive extraction:** archive paths are checked against traversal, only the expected binary is extracted, and extracted file size is capped.
- **Safer self-update replacement:** staging, backup, rollback, and recovery handling protect the existing executable; a pre-existing recovery backup is never silently overwritten.
- **Safer Windows updater helper:** installation paths are escaped for batch execution and the helper is launched from a fixed working directory.
- **More robust version comparison:** semantic versions and supported numeric `custom-build-N` tags are compared correctly; malformed version strings are not treated as newer releases.

### 🧰 Cache, reliability & platform improvements
- **Provider-isolated poster caches:** identical content IDs from different providers no longer share or overwrite each other's artwork.
- **Cache size limits:** typed cache files are capped at 64 MiB and poster image cache files at 5 MiB, with limits enforced during reads as well as from file metadata.
- **Durable cache replacement:** cache writes use synced temporary files and preserve/restore the previous file if replacement fails.
- **Safer cache cleanup:** oversized, expired, or unreadable cache entries are discarded instead of causing unbounded reads or invalid image decoding.
- **Improved playback preflight:** 4KHDHub error responses are read only up to a small prefix, avoiding accidental buffering of a full media response when a mirror ignores range requests.
- **Terminal recovery:** the terminal restoration/panic-recovery path is installed before the startup intro so the terminal can be restored if startup fails.
- **Termux installer reliability:** the Android/Termux installer uses the GitHub latest-release redirect rather than relying on the Releases API endpoint that can return rate-limit/403 errors.
- **Cross-platform release builds:** CI builds and checks Windows x64, macOS Intel, macOS Apple Silicon, and Android/Termux ARM64; Windows and both macOS architecture executables are uploaded as workflow artifacts for testing.
- **Expanded regression coverage:** new tests cover provider-scoped result/poster identity, artwork URL parsing and fallbacks, responsive layouts, download path validation and controls, transfer limits/range validation, cache replacement, updater security, and intro/clock/ETA behaviour.

</blockquote>

> **Release note:** This is the consolidated change list for the work since **v0.1.38**, prepared for **v0.1.39**. Platform builds and automated checks are tracked separately from device-level manual verification. The v0.1.39 release is not published yet.


## Features

- **Streaming:** Movies, TV series, anime, Asian dramas, and community Stremio addons.
- **Live TV:** M3U playlists, channel categories, EPG support, and search.
- **Resolution Picker:** Select 4K, 1080p, 720p, 480p, or Auto quality.
- **Media Players:** Launch streams in supported external media players.
- **Batch Downloader:** Concurrent downloads with pause and resume.
- **Subtitles:** Multi-language subtitle selection.
- **Interface:** Keyboard and mouse navigation, command palette, and built-in themes.
- **Library:** Continue-watching, history, and favorites stored locally.
- **Network Monitor:** Local adapter traffic and connection latency on supported platforms.
- **Privacy:** No telemetry or analytics.


## In-terminal updates

- Open **Settings → Storage Info → Check for Updates** to check the latest stable GitHub release from inside MovieBox-Nixlek.
- The checker compares the installed build version with the latest release tag and shows the release notes when a newer version is available.
- Choose **Update Now** (press `U`) to download the matching package for the current operating system and architecture. The terminal displays live download progress.
- The updater verifies the downloaded archive against the release's `SHA256SUMS`, extracts only the expected application binary, safely stages the replacement, and restarts MovieBox-Nixlek after a successful update.
- Press `O` in the update prompt to open the GitHub release page, or `Esc` to dismiss it.
- **Automatic Updates** can be enabled or disabled under **Settings → General**. When enabled, the app checks on startup and may install an available update when it is safe to do so.
- Package-managed or protected installations (such as Homebrew, Scoop, Termux, Flatpak, Snap, or read-only install locations) show the appropriate manual upgrade instructions instead of replacing files managed by another installer.

## Requirements

### Windows
- Windows 10 or Windows 11, 64-bit (x64).
- PowerShell 5.1 or PowerShell 7.
- Windows Terminal is recommended.
- VLC Media Player is the supported external player prerequisite. Install [VLC for Windows](https://www.videolan.org/vlc/).

### macOS

- macOS 13 or later (recommended).
- Apple Silicon (M1/M2/M3/M4/M5) or Intel Mac.
- Terminal.app or iTerm2.
- VLC Media Player: install with 'brew install --cask vlc' (Homebrew required), or download it from [VideoLAN](https://www.videolan.org/vlc/).

### Android / Termux

- Android 7.0 or later on a **64-bit ARM device (ARM64 / aarch64)**. 32-bit ARM and x86 Android devices are not supported by the prebuilt release.
- Install Termux from the [official Termux GitHub project](https://github.com/termux/termux-app) or its F-Droid distribution. Avoid outdated or unofficial builds, and install Termux plugins from the same source as the main app.
- An external Android media player such as [VLC for Android](https://www.videolan.org/vlc/download-android.html), mpv-android, or MX Player.
- Termux's `termux-open` integration (provided by `termux-tools`) for handing streams to Android players.

> **Android support means the terminal app running inside Termux — not a native APK.** A separate touch-first Android app is not included in this release.

## Installation

### Windows

Open PowerShell and run:

```powershell
irm https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install.ps1 | iex
```

The installer downloads the latest Windows release, verifies its SHA-256 checksum, installs the executable under your user profile, and can add the install folder to your user PATH.

### Android / Termux

1. Install and open Termux from the official source noted above. Then update packages and install the required tools:

~~~bash
pkg update && pkg upgrade
pkg install curl coreutils tar termux-tools
~~~

2. Download and run the official installer:

~~~bash
curl -fsSL https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install-termux.sh -o install-termux.sh
bash install-termux.sh
~~~

3. Launch MovieBox:

~~~bash
moviebox-nixlek
~~~

The installer checks for a 64-bit ARM Termux environment, downloads the latest official release, verifies the archive using **SHA-256**, and installs the executable into Termux's command path. Run the installer again to update MovieBox when a newer release is available.

**Playback:** MovieBox is a terminal interface, not a video decoder. Install VLC, mpv-android, MX Player, or another compatible Android player. When you select a stream, choose your player from Android's app chooser. Some streams that require special HTTP headers may not work with every external player.

**Optional shared storage:** To allow Termux to access shared files such as Downloads, run this once and approve Android's permission prompt:

~~~bash
termux-setup-storage
~~~

**Usage tips:** Landscape orientation gives the interface more room. A physical keyboard is helpful, but the on-screen keyboard works too. Poster images are disabled by default in Termux to keep the terminal interface reliable.

For troubleshooting, playback limitations, updates, and advanced setup, see [Termux setup and troubleshooting](docs/termux.md).

### macOS

1. Open the [latest GitHub Release](https://github.com/NixlekRaven/MovieBox-Nixlek-Official/releases).
2. Download the archive matching your Mac:
   - **Apple Silicon:** `MovieBox-Nixlek_macOS_arm64.tar.gz`
   - **Intel:** `MovieBox-Nixlek_macOS_x64.tar.gz`
3. In Terminal, go to the folder containing the downloaded archive (usually Downloads), then extract and enter the extracted folder:

```bash
cd ~/Downloads
mkdir -p MovieBox-Nixlek
tar -xzf MovieBox-Nixlek_macOS_arm64.tar.gz -C MovieBox-Nixlek
cd MovieBox-Nixlek
chmod +x moviebox-nixlek
./moviebox-nixlek --version
```

For an Intel Mac, replace the archive name with `MovieBox-Nixlek_macOS_x64.tar.gz`.

To make the command available from any Terminal window:

```bash
mkdir -p "$HOME/.local/bin"
cp moviebox-nixlek "$HOME/.local/bin/"
echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.zshrc"
source "$HOME/.zshrc"
moviebox-nixlek
```

If macOS blocks the downloaded unsigned executable, only after confirming it came from this project's official GitHub Release, remove the download quarantine attribute:

```bash
xattr -d com.apple.quarantine "$HOME/.local/bin/moviebox-nixlek"
```

## Quick Start

Run `moviebox-nixlek` from Terminal.

- Type to search and press **Enter** to play.
- Press **?** for shortcuts.
- Use `/settings` to open preferences.

## Documentation

See [docs/](docs/) for [controls](docs/controls.md), [configuration](docs/config.md), [providers](docs/providers.md), [players](docs/players.md), [Termux setup](docs/termux.md), [IPTV](docs/tv-mode.md), and [downloads](docs/downloads.md).

## Disclaimer

This application does not host or store media. It accesses streams provided by external sources. You are responsible for ensuring your use complies with applicable laws and source terms.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). See the licence files for full terms. Required copyright and license notices remain included in the source distribution.
