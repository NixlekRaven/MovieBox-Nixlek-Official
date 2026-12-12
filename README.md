<div align="center">

# MovieBox-Nixlek

**A Windows PowerShell terminal app to discover, stream, and download movies, TV shows, anime, and live TV.**

[![Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4?logo=windows)](#requirements)
[![PowerShell](https://img.shields.io/badge/installer-PowerShell-5391FE?logo=powershell)](#installation)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg)](#license)

**Windows-focused customization by Nixlek of the original [MovieBox-Tui](https://github.com/mesamirh/MovieBox-Tui) project.**

</div>

## Features

- **Streaming:** Movies, TV series, anime, Asian dramas, and community Stremio addons.
- **Live TV:** M3U playlists, channel categories, EPG support, and search.
- **Resolution Picker:** Select 4K, 1080p, 720p, 480p, or Auto quality.
- **Media Players:** Launch streams in supported Windows players such as mpv or VLC.
- **Batch Downloader:** Concurrent downloads with pause and resume.
- **Subtitles:** Multi-language subtitle selection.
- **Terminal UI:** Keyboard and mouse navigation, command palette, and built-in themes.
- **Library:** Continue-watching, history, and favorites stored locally.
- **Privacy:** No telemetry or analytics.

## Requirements

- Windows 10 or Windows 11, 64-bit (x64).
- PowerShell 5.1 or PowerShell 7.
- Windows Terminal is recommended.
- A supported external media player such as [mpv](https://mpv.io/) or [VLC](https://www.videolan.org/vlc/).

## Installation

Open **PowerShell** and run:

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

## Upstream project and credits

MovieBox-Nixlek is a customized fork of [mesamirh/MovieBox-Tui](https://github.com/mesamirh/MovieBox-Tui).

- **Original project and upstream contributors:** mesamirh/MovieBox-Tui.
- **Windows-focused customization and maintenance:** Nixlek.

Original copyright notices, attribution notices, and licence terms are retained. This fork is not represented as the original upstream project.

## Disclaimer

This application does not host or store media. It accesses streams provided by external sources. You are responsible for ensuring your use complies with applicable laws and source terms.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). See the licence files for full terms.
