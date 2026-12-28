<div align="center">

<p align="center">
  <img src="assets/moviebox-promo-banner-2.png?v=20261228" width="100%" alt="MovieBox-Nixlek promotional banner">
</p>

**A cross-platform terminal app to discover, stream, and download movies, TV shows, anime, and live TV.**

[![Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4?logo=windows)](#requirements)
[![macOS](https://img.shields.io/badge/platform-macOS-000000?logo=apple)](#requirements)
[![Android](https://img.shields.io/badge/platform-Android-3DDC84?logo=android&logoColor=white)](#android-termux-support-temporarily-paused)
[![Language](https://img.shields.io/badge/language-Rust-orange?logo=rust)](https://www.rust-lang.org/)
[![Rust Version](https://img.shields.io/badge/Rust-1.90.0-orange?logo=rust)](https://www.rust-lang.org/)
[![Ratatui](https://img.shields.io/badge/framework-Ratatui-7E57C2?logo=rust)](https://ratatui.rs/)
[![Tokio](https://img.shields.io/badge/async-Tokio-000000?logo=rust)](https://tokio.rs/)
[![Crossterm](https://img.shields.io/badge/terminal-Crossterm-2E8B57?logo=rust)](https://github.com/crossterm-rs/crossterm)
[![Latest Release](https://img.shields.io/github/v/release/NixlekRaven/MovieBox-Nixlek-Official?display_name=tag&label=latest%20release&color=FF7A00)](https://github.com/NixlekRaven/MovieBox-Nixlek-Official/releases/latest)
[![License](https://img.shields.io/badge/license-Proprietary-red.svg)](#license)

[![Project Views](https://komarev.com/ghpvc/?username=NixlekRaven-MovieBox-Nixlek-Official&label=PROJECT+VIEWS&color=FF7A00&style=for-the-badge&base=2256&abbreviated=false&v=2)](https://komarev.com/ghpvc/?username=NixlekRaven-MovieBox-Nixlek-Official&label=PROJECT+VIEWS&color=FF7A00&style=for-the-badge&base=2256&abbreviated=false&v=2)

**Developed and maintained by NixlekRaven.**

</div>

> [!CAUTION]
> ## ⚠️ UNSTABLE RELEASE — v0.1.43
> All provider streaming bugs has been solved.
> Android / Termux remains **temporarily unsupported**.


> [!WARNING]
> ## ⬇️ Provider downloads Patched.
> Download mirrors status (v0.1.43):
> - MovieBox: Fixed and will be provided soon.
> - 4KHDHub: Fixed and will be provided soon.
> - Dramachi: Fixed and will be provided soon.
> - CircleFTP (BDIX): Fixed and will be provided soon.
> - DhakaFlix (BDIX): Fixed and will be provided soon.

## Contents

- [What's New](#-whats-new-in-v0143)
- [Features](#-features)
- [Requirements](#requirements)
- [Installation](#installation)
- [Quick Start](#quick-start)
- [Documentation](#documentation)
- [Disclaimer](#disclaimer)
- [License](#license)

## ✨ What's New in v0.1.43

<details>
<summary><strong>View What's New in v0.1.43</strong></summary>

### 🚀 MovieBox H5 integration restored
- Replaced the failing mobile search route with the working H5-backed search flow.
- Added isolated guest-token harvesting and token-aware H5 requests.
- Restored MovieBox catalogue search and result parsing against the current H5 response format.
- Verified MovieBox search, details, metadata, movie playback, and TV episode playback in the terminal.

### 🖼️ Artwork experience highlighted
- Restored artwork in MovieBox search results and details.
- H5 result cover images now flow through the existing artwork pipeline.
- Poster and backdrop presentation remain part of the core browsing experience.

### 🔧 Provider compatibility and reliability
- Improved MovieBox request compatibility and session handling.
- Preserved provider host fallback and 4KHDHub server compatibility improvements.
- Added/updated provider regression coverage for the integration.

### ⚠️ Android / Termux support temporarily paused
- Android / Termux is not supported from v0.1.42 onward.
- Android / Termux source builds, CI builds, release archives, and installer downloads are disabled while platform issues are addressed.
- This is a temporary pause, not a permanent discontinuation.

### 🖥️ Supported release platforms
- Windows 10 / 11 (x64)
- macOS (Apple Silicon and Intel)

</details>

> **Release note:** v0.1.43 is an unstable release and is not presented as production-stable. Report reproducible issues through the repository's GitHub issue tracker.

## ✨ Features

A multi-source streaming experience with dedicated providers, flexible playback, and a built-in personal media toolkit.

<p align="center">
  <img src="https://img.shields.io/badge/MOVIEBOX-Movies%20%26%20TV-E85D04?style=for-the-badge&logo=film&logoColor=white" alt="MovieBox">
  <img src="https://img.shields.io/badge/4KHDHUB-4K%20Streaming-6C63FF?style=for-the-badge&logo=4k&logoColor=white" alt="4KHDHub">
  <img src="https://img.shields.io/badge/DRAMACHI-Anime%20%26%20Animation-E84393?style=for-the-badge&logo=crunchyroll&logoColor=white" alt="DramaChi">
  <img src="https://img.shields.io/badge/FTP-Local%20Streaming-16A085?style=for-the-badge&logo=server&logoColor=white" alt="FTP providers">
</p>

<details>
<summary><strong>🟠 MovieBox — Movies &amp; TV Catalogue</strong></summary>

A general-purpose catalogue for discovering newly added and trending entertainment.

- Movies and TV shows across a wide range of genres.
- Browse newly available titles and explore the wider catalogue.
- Open title details and select available playback sources.

</details>

<details>
<summary><strong>🟣 4KHDHub — High-Resolution Streaming</strong></summary>

A provider focused on high-resolution movie and TV streaming.

- Movies and TV shows with 4K-focused streaming options where available.
- Choose from the resolutions and playback sources offered for each title.
- Ideal for viewers who want to prioritize picture quality.

</details>

<details>
<summary><strong>🌸 DramaChi — Anime &amp; Animation</strong></summary>

A dedicated destination for animated entertainment.

- Anime series and animated movies.
- A catalogue centered on animation and related content.
- Find and play available episodes or titles through supported sources.

</details>

<details>
<summary><strong>🟢 FTP Providers — Local Network Streaming</strong></summary>

Connect to supported FTP-based media sources and stream content through the app's local playback workflow.

- Access movies, shows, and other media hosted on FTP servers.
- Stream supported media from configured FTP sources.
- Useful for personal media libraries and content shared across a local network.

</details>

| Feature | Details |
|:--|:--|
| **Live TV** | M3U playlists, channel categories, EPG support, and search. |
| **Resolution Picker** | Select 4K, 1080p, 720p, 480p, or Auto quality when provided by the source. |
| **External Players** | Launch streams in supported external media players. |
| **Subtitles** | Multi-language subtitle selection. |
| **Downloads** | Temporarily unavailable across all providers while external download gateways are being updated. Streaming remains available. |
| **Navigation** | Keyboard and mouse navigation with a command palette. |
| **Themes** | Built-in themes for a personalized terminal experience. |
| **Continue Watching** | Pick up where you left off. |
| **History & Favorites** | Keep track of watched titles and save favorites locally. |
| **Network Monitor** | Local adapter traffic and connection latency on supported platforms. |
| **Local Data** | Personal library information is stored locally. |
| **Privacy** | No telemetry or analytics. |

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
- VLC Media Player: install with `brew install --cask vlc` (Homebrew required), or download it from [VideoLAN](https://www.videolan.org/vlc/).

## Installation

### Windows

Open PowerShell and run the installer command:

```powershell
irm https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install.ps1 | iex
```

The installer downloads the latest Windows release, verifies its SHA-256 checksum, and installs the executable under your user profile. It can also add the install folder to your user PATH.

**You can use this same command to install, update, reinstall, or uninstall MovieBox-Nixlek:**

- **First-time installation:** Run the command to install the latest release.
- **Update or reinstall:** If the app is already installed, run the same command and choose **1) Reinstall / Update to latest version**.
- **Uninstall:** Run the same command and choose **2) Uninstall**.
- **Cancel:** Choose **3) Cancel** to exit without making changes.

The installer will show the available choices when it detects an existing installation.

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

## ⌨️ Keyboard Navigation — Windows & macOS

<details>
<summary><strong>Open the complete keyboard shortcut guide</strong></summary>

> **Platform support:** Every shortcut listed below works on both **Windows** and **macOS**. MovieBox-Nixlek uses **Ctrl** on both platforms — use the Control key, not Command (⌘), on a Mac.

### Global navigation

| Key / Shortcut | Action | Windows | macOS |
|:--|:--|:--:|:--:|
| `↑` / `↓` or `k` / `j` | Move selection up / down | ✓ | ✓ |
| `←` / `→` or `h` / `l` | Switch panes, move between columns, or move the input cursor | ✓ | ✓ |
| `Home` / `End` or `g` / `G` | Jump to the beginning / end of a list or text input | ✓ | ✓ |
| `PageUp` / `PageDown` | Scroll by a page | ✓ | ✓ |
| `Enter` | Open, play, confirm, or submit | ✓ | ✓ |
| `Space` / `P` | Play or resume supported playback | ✓ | ✓ |
| `Esc` | Close a dialog, dismiss a popup, or cancel an input | ✓ | ✓ |
| `Tab` / `Shift+Tab` | Switch tabs or panes; accept autocomplete suggestions | ✓ | ✓ |
| `?` | Open the interactive keyboard-help dialog | ✓ | ✓ |
| `q` or `Ctrl+C` | Quit the application | ✓ | ✓ |
| `Ctrl+P` | Cycle the active provider | ✓ | ✓ |
| `Ctrl+S` | Switch to Streaming Mode | ✓ | ✓ |
| `Ctrl+T` | Switch to TV Mode | ✓ | ✓ |
| `n` | Open the Network Monitor | ✓ | ✓ |
| `c` | Clear the active search query (Normal mode) | ✓ | ✓ |
| `f` | Toggle favorite for the selected title | ✓ | ✓ |
| `d` | Download the selected stream / season, or delete a supported entry | ✓ | ✓ |
| `p` | Pause the active download | ✓ | ✓ |
| `r` | Resume a paused download; otherwise refresh the current view | ✓ | ✓ |
| `x` / `X` | Cancel the active download | ✓ | ✓ |

### Search and text-input editing

| Key / Shortcut | Action | Windows | macOS |
|:--|:--|:--:|:--:|
| `←` / `→` | Move the text cursor one character | ✓ | ✓ |
| `Home` / `End` | Move to the start / end of the input | ✓ | ✓ |
| `Backspace` | Delete the character before the cursor | ✓ | ✓ |
| `Delete` | Delete the character at the cursor | ✓ | ✓ |
| `Ctrl+W` | Delete the word before the cursor | ✓ | ✓ |
| `Ctrl+U` | Clear the input line | ✓ | ✓ |
| `Tab` | Accept an autocomplete suggestion or command | ✓ | ✓ |
| `Enter` | Submit the input | ✓ | ✓ |
| `Esc` | Cancel the input prompt | ✓ | ✓ |

### Dialogs, popups, and selection lists

| Key / Shortcut | Action | Windows | macOS |
|:--|:--|:--:|:--:|
| `↑` / `↓` or `k` / `j` | Move through popup choices | ✓ | ✓ |
| `Home` / `End` | Select the first / last item | ✓ | ✓ |
| `PageUp` / `PageDown` | Move through a list by a page | ✓ | ✓ |
| `Enter` / `Space` | Confirm or activate the selected item | ✓ | ✓ |
| `Esc` / `q` | Close a popup without applying a selection | ✓ | ✓ |
| `r` | Reload TV playlist sources or addon catalogs (their managers) | ✓ | ✓ |
| `d` / `Delete` | Remove the selected TV playlist or addon source | ✓ | ✓ |

### Details screen

| Key / Shortcut | Action | Windows | macOS |
|:--|:--|:--:|:--:|
| `Tab` / `Shift+Tab` | Switch Languages, Seasons, Episodes, and Streams panes | ✓ | ✓ |
| `←` / `→` or `h` / `l` | Move between details panes | ✓ | ✓ |
| `↑` / `↓` or `k` / `j` | Move through items in the active pane | ✓ | ✓ |
| `Enter` / `Space` / `p` | Play a stream, expand a season, or select a language | ✓ | ✓ |
| `d` | Download the selected stream or the active season | ✓ | ✓ |
| `f` | Toggle the current title as a favorite | ✓ | ✓ |
| `i` | Open the synopsis and plot overview | ✓ | ✓ |
| `r` | Refresh streams for the selected title or episode | ✓ | ✓ |
| `Esc` / `q` | Return to the previous screen | ✓ | ✓ |

### Special dialogs and settings

| Screen | Key / Shortcut | Action | Windows | macOS |
|:--|:--|:--|:--:|:--:|
| Synopsis | `↑` / `↓` or `k` / `j` | Scroll one line | ✓ | ✓ |
| Synopsis | `PageUp` / `PageDown` | Scroll five lines | ✓ | ✓ |
| Synopsis | `Esc` / `q` / `i` / `Enter` | Close the synopsis | ✓ | ✓ |
| Settings | `Tab` / `Shift+Tab` | Switch settings categories | ✓ | ✓ |
| Settings | `↑` / `↓` or `k` / `j` | Move between settings | ✓ | ✓ |
| Settings | `←` / `→` or `h` / `l` | Change a value or toggle an option | ✓ | ✓ |
| Settings | `Enter` / `Space` | Open or activate the selected setting | ✓ | ✓ |
| Settings | `d` (Download Folder row) | Reset the download folder to its default | ✓ | ✓ |
| Settings | `Esc` / `q` | Close settings and save changes | ✓ | ✓ |
| Update prompt | `u` | Start the supported direct update | ✓ | ✓ |
| Update prompt | `b` / `s` | Acknowledge the Homebrew / Scoop installation notice when applicable | ✓ | ✓ |
| Update prompt | `o` | Open the release notes in the default browser | ✓ | ✓ |
| Update prompt | `Esc` / `q` | Dismiss the update prompt | ✓ | ✓ |
| Network Monitor | `n` / `Esc` | Close the Network Monitor | ✓ | ✓ |

### Slash commands

Type these commands in the Home screen search field:

| Command | Action |
|:--|:--|
| `/settings` | Open Settings |
| `/config` | Open the TV Playlist Manager or Addon Manager, depending on the active mode |
| `/browse` | Open curated browse views |
| `/history` | View watch history |
| `/favorites` | View favorite titles |
| `/list` | List loaded live TV channels |
| `/clear` | Clear the search and results |
| `/help` | Open keyboard help |
| `/exit` | Quit the application |

### Mouse controls

| Mouse action | Result |
|:--|:--|
| Left click | Select or activate cards, tabs, buttons, and playlist entries |
| Scroll wheel | Scroll results, seasons, episodes, and dialogs |
| Click outside a dialog | Dismiss the active dialog |

### macOS keyboard notes

- Use **Control (⌃)** for every `Ctrl+` shortcut above. **Command (⌘) shortcuts are not used** by the application.
- On MacBook keyboards without dedicated navigation keys, `Fn+↑` / `Fn+↓` commonly act as `PageUp` / `PageDown`, and `Fn+←` / `Fn+→` commonly act as `Home` / `End`.
- Terminal-emulator key mappings can vary. If a key is intercepted by the terminal, use the equivalent alternative shown in the tables (for example, arrow keys or `k` / `j`).

**Tip:** Press `?` inside MovieBox-Nixlek at any time to open its built-in shortcut help.

</details>

## Quick Start

Run `moviebox-nixlek` from Terminal.

- Type to search and press **Enter** to play.
- Press **?** for shortcuts.
- Use `/settings` to open preferences.

## Documentation

See [docs/](docs/) for [controls](docs/controls.md), [configuration](docs/config.md), [providers](docs/providers.md), [players](docs/players.md), [IPTV](docs/tv-mode.md), and [downloads](docs/downloads.md). Android / Termux setup documentation is archived while support is paused.

## Disclaimer

This application does not host or store media. It accesses streams provided by external sources. You are responsible for ensuring your use complies with applicable laws and source terms. MovieBox-Nixlek does not claim ownership of third-party catalogues, media, artwork, APIs, or streaming services.

## License

MovieBox-Nixlek is proprietary software, not an MIT- or Apache-2.0-licensed project. All rights to the original project code, interface, branding, and documentation are reserved by **NixlekRaven**. Reuse, copying, modification, recreation, redistribution, republishing, repackaging, sublicensing, or derivative works require prior written permission.

When permission is granted, users must clearly credit **NixlekRaven** as the original project owner and link to this repository, unless the written authorization explicitly waives that requirement. Credit alone does not grant permission. Third-party components remain subject to their respective licenses.

See [LICENSE](LICENSE) for the complete terms and permission details.
