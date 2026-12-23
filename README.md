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
<strong>Major update from v0.1.38</strong> — a refreshed interface, more capable downloads, improved artwork handling, and a more polished terminal experience.

### Interface & experience
- **New six-second NIXLEK intro:** animated brand sequence rendered inside the terminal, centred horizontally and vertically.
- **Live date and time:** persistent local clock in the terminal's bottom bar, refreshed every second.
- **Refined UI:** clearer provider identity, improved search and details layouts, responsive sizing, and more consistent keyboard/mouse navigation.
- **Better posters:** improved provider-specific artwork parsing, poster loading, cache handling, and safe fallbacks when artwork is unavailable.

### Downloads
- **Choose a save location:** destination prompt and path validation before a download starts.
- **Pause and resume:** retain partial data for resumable downloads.
- **Cancel safely:** preserve partial progress when cancelling.
- **Improved download panel:** progress, downloaded/remaining size, speed, queue state, and compact ETA formatting (for example, `1h 12m 8s` or `42s`).

### Reliability & security
- **Hardened updater:** safer download/redirect validation, bounded metadata and archive handling, checksum verification, and safer replacement/recovery behavior.
- **Safer local caches:** size limits and durable replacement handling for typed data and poster images.
- **More resilient transfers:** stricter resumed-download range validation and bounded subtitle transfers.
- **Network-monitor improvements:** more reliable live network telemetry after interface-counter read failures.

</blockquote>

> **Release note:** This section describes the changes planned for **v0.1.39** compared with **v0.1.38**. The v0.1.39 release is not published yet.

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
