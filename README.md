<div align="center">

# MovieBox-Nixlek

**A cross-platform terminal app to discover, stream, and download movies, TV shows, anime, and live TV.**

[![Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4?logo=windows)](#requirements)
[![macOS](https://img.shields.io/badge/platform-macOS-000000?logo=apple)](#macos)
[![Android support paused](https://img.shields.io/badge/Android%20support-temporarily%20paused-red?logo=android&logoColor=white)](#android-termux)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg)](#license)

**Windows and macOS builds by Nixlek. Android / Termux support is temporarily paused.**

</div>

> [!CAUTION]
> ## ⚠️ Android users cannot currently use MovieBox-Nixlek
> **Android / Termux support is OFF and temporarily paused.** MovieBox-Nixlek is currently unavailable on Android: users cannot install or use a supported Android/Termux version in this release. Do not run old Termux installation commands or rely on existing Android instructions. Windows and macOS are the only supported platforms during this pause. We will announce separately if Android support is restored.

## ✨ What's New in v0.1.41

<details>
<summary><strong>View What's New in v0.1.41</strong></summary>

**A critical updater compatibility fix** for macOS users.

### 🍎 Fixed macOS automatic updates
- Corrected update asset selection for **Apple Silicon (ARM64)** and **Intel (x86_64)** Macs.
- Matched the updater to the actual macOS release archive names.
- Corrected the executable name expected during archive extraction.
- Added regression tests covering both macOS architectures and release asset matching.

### 🧪 Cross-platform verification
- Verified the updater fix through CI on macOS Intel and Apple Silicon.
- Windows x64 and Android / Termux ARM64 CI jobs also passed.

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

### ⚠️ Android — Unavailable

> [!CAUTION]
> **Android users cannot currently install or use MovieBox-Nixlek through Termux.** Android support is OFF for this release while maintenance is underway. There is no supported Android build or installation path at this time. This is a temporary pause, not a permanent removal; we will publish an announcement if support resumes.

## Installation

### Windows

Open PowerShell and run:

```powershell
irm https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install.ps1 | iex
```

The installer downloads the latest Windows release, verifies its SHA-256 checksum, installs the executable under your user profile, and can add the install folder to your user PATH.

### ⚠️ Android / Termux — Not Available

> [!CAUTION]
> **Do not try to install or run MovieBox-Nixlek on Android through Termux during this pause.** Android support is OFF, and Android users cannot currently use a supported version of MovieBox-Nixlek. The previous Termux installation commands have been withdrawn. Windows and macOS are the supported platforms for this release.

We will update this section and publish an announcement if Android / Termux support is restored.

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
