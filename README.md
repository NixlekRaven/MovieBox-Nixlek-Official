<div align="center">

<p align="center">
  <img src="assets/moviebox_promo_banner_2.jpeg?v=20261228" width="100%" alt="MovieBox-Nixlek promotional banner">
</p>

**A cross-platform terminal app to discover, stream, and download movies, TV shows, anime, and live TV.**

[![Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4?logo=windows&logoColor=white)](#requirements)
[![macOS](https://img.shields.io/badge/platform-macOS-000000?logo=apple)](#requirements)
[![iOS](https://img.shields.io/badge/platform-iOS-555555?logo=apple&logoColor=white)](#requirements)
[![Android](https://img.shields.io/badge/platform-Android-3DDC84?logo=android&logoColor=white)](#requirements)
[![Google%20TV](https://img.shields.io/badge/platform-Google%20TV-4285F4?logo=google-tv&logoColor=white)](#requirements)

**Release & Downloads**

[![Latest Release](https://img.shields.io/github/v/release/NixlekRaven/MovieBox-Nixlek-Official?display_name=tag&label=latest%20version&color=FF7A00)](https://github.com/NixlekRaven/MovieBox-Nixlek-Official/releases/latest)
![Downloads](https://img.shields.io/badge/downloads-480-2E8B57?logo=github&logoColor=white)

**Language & Frameworks**

[![Language](https://img.shields.io/badge/language-Rust-orange?logo=rust)](https://www.rust-lang.org/)
[![Rust Version](https://img.shields.io/badge/Rust-1.90.0-orange?logo=rust)](https://www.rust-lang.org/)
[![Ratatui](https://img.shields.io/badge/framework-Ratatui-7E57C2?logo=rust)](https://ratatui.rs/)
[![Tokio](https://img.shields.io/badge/async-Tokio-000000?logo=rust)](https://tokio.rs/)
[![Crossterm](https://img.shields.io/badge/terminal-Crossterm-2E8B57?logo=rust)](https://github.com/crossterm-rs/crossterm)

**Other**

[![License](https://img.shields.io/badge/license-Proprietary-red.svg)](#license)

[![Project Views](https://komarev.com/ghpvc/?username=NixlekRaven-MovieBox-Nixlek-Official&label=PROJECT+VIEWS&color=FF7A00&style=for-the-badge&base=2256&abbreviated=false&v=2)](https://komarev.com/ghpvc/?username=NixlekRaven-MovieBox-Nixlek-Official&label=PROJECT+VIEWS&color=FF7A00&style=for-the-badge&base=2256&abbreviated=false&v=2)

**Developed and maintained by NixlekRaven.**

</div>

> [!IMPORTANT]
> ## Notice Board:
> 🚧 Under continuous deployments for streaming providers.
>
> ### ♻️ *Expected upcoming Websites we are trying to input:*
> - 7 Movie/TV Providers.
> - 2 Anime Providers.
>
> ### 🚧 *Upcoming Platforms:*
> - Android Phone + Tablets
> - iOS Phones + iTabs
> - Google TV

## Contents

- [What's New](#-whats-new-in-v0145)
- [Providers](#providers-available-in-moviebox-nixlek-official)
- [Features](#-features)
- [Requirements](#requirements)
- [Installation](#installation)
- [Quick Start](#quick-start)
- [Documentation](#documentation)
- [Disclaimer](#disclaimer)
- [License](#license)

## ✨ What's New in v0.1.45

<details>
<summary><strong>View What's New in v0.1.45</strong></summary>

### 📺 Live TV catalogue and country playlists
- Added a global Live TV catalogue powered by public iptv-org playlists.
- Added an alphabetical, searchable country browser with country names, codes, and flags.
- Added default Global, Bangladesh, and South Asia playlists for first-time setup.
- Existing user playlist settings are preserved when the catalogue is introduced.

### 🔎 Browse TV Channels
- Added a dedicated **Browse TV Channels** option directly below Search in Live TV mode.
- Displays loaded channels with artwork and channel names, sorted alphabetically.
- Reuses the existing artwork cache, fallback artwork, and playback flow.
- Country tags are intentionally not displayed on channel artwork or browse cards.

### 🛠️ Stream compatibility
- Improved M3U URL normalization for Markdown-linked and angle-bracket-wrapped stream URLs.
- Helps ensure external players receive the raw stream URL.

### 🖥️ Supported release platforms
- Windows 10 / 11 (x64)
- macOS (Apple Silicon and Intel)

### ⚠️ Android / Termux support temporarily paused
- Android / Termux remains unsupported while platform issues are addressed.
- Android / Termux source builds, CI builds, release archives, and installer downloads remain disabled.

</details>

## Providers Available in MovieBox-Nixlek-Official

MovieBox-Nixlek brings together dedicated streaming sources and community integrations. Each server has its own catalogue or media role, so you can switch sources without leaving the app.

<table>
  <tr>
    <td width="33%" valign="top">
      <h3>🎬 MovieBox</h3>
      <strong>Movies &amp; TV</strong>
      <p>Explore a broad movie and series catalogue, with available seasons, language options, and subtitles.</p>
      <sub>GENERAL STREAMING CATALOGUE</sub>
    </td>
    <td width="33%" valign="top">
      <h3>💜 4KHDHub</h3>
      <strong>High-resolution releases</strong>
      <p>Browse movie and TV releases with quality options such as 4K UHD and 1080p when provided by the source.</p>
      <sub>4K UHD · 1080P</sub>
    </td>
    <td width="33%" valign="top">
      <h3>🌸 Dramachi</h3>
      <strong>Anime &amp; Animation</strong>
      <p>A dedicated destination for anime, animated series, and animated movies.</p>
      <sub>ANIMATION CATALOGUE</sub>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h3>⚡ CircleFTP</h3>
      <strong>BDIX media server</strong>
      <p>Access a local media source designed for compatible Bangladesh ISP networks.</p>
      <sub>LOCAL BDIX STREAMING</sub>
    </td>
    <td width="33%" valign="top">
      <h3>📡 DhakaFlix</h3>
      <strong>BDIX media index</strong>
      <p>Discover locally indexed movies and shows through supported BDIX connectivity.</p>
      <sub>LOCAL BDIX CATALOGUE</sub>
    </td>
    <td width="33%" valign="top">
      <h3>🧩 Addons</h3>
      <strong>Community integrations</strong>
      <p>Connect compatible Stremio HTTP addons to extend catalogues and discover additional streams.</p>
      <sub>USER-CONFIGURED SOURCES</sub>
    </td>
  </tr>
</table>

## ✨ Features

A focused set of tools for discovering, watching, and managing your media in one terminal workspace.

<table>
  <tr>
    <td width="33%" valign="top">
      <h3>📺 Live TV</h3>
      <p>Browse M3U playlists, channel categories, EPG information, and searchable live channels.</p>
    </td>
    <td width="33%" valign="top">
      <h3>🎚️ Quality Control</h3>
      <p>Choose 4K, 1080p, 720p, 480p, or Auto when those resolutions are available from a source.</p>
    </td>
    <td width="33%" valign="top">
      <h3>▶️ Flexible Playback</h3>
      <p>Launch streams through supported external media players and keep playback controls close at hand.</p>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h3>💬 Subtitles</h3>
      <p>Select from available subtitle languages for supported titles and streams.</p>
    </td>
    <td width="33%" valign="top">
      <h3>⬇️ Smart Downloads</h3>
      <p>Use multi-source recovery, resumable transfers, and provider-aware source handling.</p>
    </td>
    <td width="33%" valign="top">
      <h3>⌨️ Fast Navigation</h3>
      <p>Move around with keyboard or mouse controls, shortcuts, and a built-in command palette.</p>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h3>🎨 Themes</h3>
      <p>Personalize the terminal interface with built-in visual themes.</p>
    </td>
    <td width="33%" valign="top">
      <h3>⏯️ Continue Watching</h3>
      <p>Return to supported titles and pick up where you left off.</p>
    </td>
    <td width="33%" valign="top">
      <h3>❤️ History &amp; Favorites</h3>
      <p>Keep a local record of watched titles and save favourites for quick access.</p>
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h3>📶 Network Monitor</h3>
      <p>View local adapter traffic and connection latency on supported platforms.</p>
    </td>
    <td width="33%" valign="top">
      <h3>🗂️ Local Data</h3>
      <p>Keep personal library information and app data stored locally.</p>
    </td>
    <td width="33%" valign="top">
      <h3>🔒 Privacy First</h3>
      <p>No telemetry or analytics are built into the application.</p>
    </td>
  </tr>
</table>

## Requirements

### Windows
- Windows 10 or Windows 11, 64-bit (x64).
- PowerShell 5.1 or PowerShell 7.
- Windows Terminal is recommended.
- VLC Media Player is the supported external player prerequisite. Install [VLC for Windows](https://www.videolan.org/vlc/).
- You can use MPV Player also. Install [MPV for Windows](https://mpv.io/installation/).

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
