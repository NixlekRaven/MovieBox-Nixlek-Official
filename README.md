<div align="center">

# MovieBox-Nixlek

**A Windows terminal app to discover, stream, and download movies, TV shows, anime, and live TV.**

[![Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4?logo=windows)](#requirements)
[![PowerShell](https://img.shields.io/badge/installer-PowerShell-5391FE?logo=powershell)](#installation)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg)](#license)

**Windows release and ongoing maintenance by Nixlek.**

</div>

## Features

- **Streaming:** Movies, TV series, anime, Asian dramas, and community Stremio addons.
- **Live TV:** M3U playlists, channel categories, EPG support, and search.
- **Resolution Picker:** Select 4K, 1080p, 720p, 480p, or Auto quality.
- **Media Players:** Launch streams in supported Windows players such as [mpv](https://mpv.io/) or [VLC](https://www.videolan.org/vlc/).
- **Batch Downloader:** Concurrent downloads with pause and resume.
- **Subtitles:** Multi-language subtitle selection.
- **Interface:** Keyboard and mouse navigation, command palette, and built-in themes.
- **Library:** Continue-watching, history, and favorites stored locally.
- **Privacy:** No telemetry or analytics.

## Requirements

- Windows 10 or Windows 11, 64-bit (x64).
- PowerShell 5.1 or PowerShell 7.
- Windows Terminal is recommended.
- **VLC Media Player is required. Install VLC before opening Windows Terminal or launching MovieBox-Nixlek:** [Download VLC for Windows](https://www.videolan.org/vlc/).
  - Complete the VLC installation first, then open a new PowerShell or Windows Terminal window.
  - MovieBox-Nixlek can also work with other supported external players, but VLC must be installed as the required media-player prerequisite.

## Installation

**Before installation:** Install [VLC Media Player for Windows](https://www.videolan.org/vlc/) first. After VLC finishes installing, open **PowerShell** and run:

```powershell
irm https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install.ps1 | iex
```

The installer downloads the latest Windows release, verifies its SHA-256 checksum, installs the executable under your user profile, and can add the install folder to your user PATH.

### Installer options

Download `install.ps1` and run:

```powershell
.\install.ps1 -Help
```

Options include `-Version <tag>`, `-InstallDir <path>`, `-Force`, `-DryRun`, `-NoModifyPath`, and `-Uninstall`.

### Uninstall

Download `install.ps1` and run:

```powershell
.\install.ps1 -Uninstall
```

## Quick Start

Open a new PowerShell or Windows Terminal window and run:

```powershell
moviebox-nixlek
```

- Type to search and press **Enter** to play.
- Press **?** for shortcuts.
- Use `/settings` to open preferences.

## Documentation

See [`docs/`](docs/) for [controls](docs/controls.md), [configuration](docs/config.md), [providers](docs/providers.md), [players](docs/players.md), [IPTV](docs/tv-mode.md), and [downloads](docs/downloads.md).

## Disclaimer

This application does not host or store media. It accesses streams provided by external sources. You are responsible for ensuring your use complies with applicable laws and source terms.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). See the licence files for full terms. Required copyright and license notices remain included in the source distribution.

## NixHub Web Edition

The repository also includes **NixHub**, a responsive open-cinema web experience in [`web/`](web/). It uses the Internet Archive's public search and metadata APIs to discover openly licensed films, and enables browser playback or direct downloads only when an explicit public-domain or Creative Commons licence is identified.

- [Open NixHub source](web/index.html)
- [NixHub setup and deployment guide](web/README.md)

NixHub does not host media. Check each source item's rights statement before reuse or redistribution.
