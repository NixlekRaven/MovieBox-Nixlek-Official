<div align="center">

# MovieBox-Nixlek

**A cross-platform terminal app to discover, stream, and download movies, TV shows, anime, and live TV.**

[![Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4?logo=windows)](#requirements)
[![macOS](https://img.shields.io/badge/platform-macOS-000000?logo=apple)](#macos)
[![Android](https://img.shields.io/badge/platform-Android%20%E2%9A%A0%EF%B8%8F%20Temporarily%20Off-orange?logo=android&logoColor=white)](#android-termux-support-temporarily-paused)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg)](#license)

**Windows and macOS builds by Nixlek.**

</div>

> [!CAUTION]
> ## ⚠️ ANDROID / TERMUX SUPPORT TEMPORARILY PAUSED
> **From v0.1.42 onward, MovieBox-Nixlek is NOT available for Android.**
>
> Android users **cannot download, install, build, or run MovieBox-Nixlek** during this pause. Android / Termux release files and installation instructions have been disabled.
>
> This is a **temporary support pause**, not a permanent discontinuation. Please do not use older Android / Termux installation instructions with v0.1.42 or later.

> [!WARNING]
> ## ⚠️ MOVIEBOX & 4KHDHUB SERVICES TEMPORARILY UNAVAILABLE
> We are currently investigating an unexpected restriction affecting the external **MovieBox** and **4KHDHub** search and streaming databases used by MovieBox-Nixlek. These provider databases appear to have been blocked unintentionally, and their status is currently **under review**.
>
> **Search and streaming through these providers may not work until access is restored.** This is a provider-side service interruption—not a permanent shutdown of MovieBox-Nixlek.
>
> We are working to resolve the issue and restore service. **MovieBox-Nixlek is expected to be live again once the review is completed and provider access is restored.**
>
> Thank you for your patience and support. Updates will be shared here as soon as there is confirmed progress.

## ✨ What's New in v0.1.42

<details>
<summary><strong>View What's New in v0.1.42</strong></summary>

### ⚠️ Android / Termux support temporarily paused
- Android / Termux is not supported from v0.1.42 onward.
- Android / Termux source builds, CI builds, release archives, and installer downloads are disabled while platform issues are addressed.
- This is a temporary pause, not a permanent discontinuation.

### ⚠️ Provider service interruption
- MovieBox and 4KHDHub search and streaming databases are currently under review following an unexpected access restriction.
- Search and streaming may remain unavailable until provider access is restored.
- Service restoration work is ongoing; updates will be posted when confirmed.

### Supported release platforms for automatic update installer
- Windows 10 / 11 (x64)
- macOS (Apple Silicon and Intel)

</details>


> **Release note:** For bugs or issues, kindly report via Git @NixlekRaven.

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

## Installation

### Windows

Open PowerShell and run:

```powershell
irm https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install.ps1 | iex
```

The installer downloads the latest Windows release, verifies its SHA-256 checksum, installs the executable under your user profile, and can add the install folder to your user PATH.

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

See [docs/](docs/) for [controls](docs/controls.md), [configuration](docs/config.md), [providers](docs/providers.md), [players](docs/players.md), [IPTV](docs/tv-mode.md), and [downloads](docs/downloads.md). Android / Termux setup documentation is archived while support is paused.

## Disclaimer

This application does not host or store media. It accesses streams provided by external sources. You are responsible for ensuring your use complies with applicable laws and source terms.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). See the licence files for full terms. Required copyright and license notices remain included in the source distribution.
