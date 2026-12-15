# Installation

- [Windows](#windows-installation)
- [Android / Termux](termux.md)

# Windows Installation

MovieBox-Nixlek is distributed for **64-bit Windows (x64)** and installed through its PowerShell installer.

## Requirements

- Windows 10 or Windows 11, 64-bit (x64).
- PowerShell 5.1 or PowerShell 7.
- Windows Terminal is recommended.
- A supported media player such as mpv or VLC for playback.

## Install or update

Open PowerShell and run:

```powershell
irm https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install.ps1 | iex
```

The installer downloads the latest GitHub release, verifies its SHA-256 checksum, installs the executable to your user profile, and can add the install folder to your user PATH.

## Installer options

Download `install.ps1` if you want to inspect it or run it with options:

```powershell
.\install.ps1 -Help
.\install.ps1 -DryRun
.\install.ps1 -Version v0.1.30
.\install.ps1 -InstallDir "$env:LOCALAPPDATA\Apps\MovieBox-Nixlek"
.\install.ps1 -NoModifyPath
.\install.ps1 -Uninstall
```

## Verify the release archive

The installer automatically verifies the SHA-256 checksum before installing. To verify manually, run:

```powershell
Get-FileHash .\MovieBox-Nixlek_Windows_x64.zip -Algorithm SHA256
```

Compare the result with the matching entry in the release's `SHA256SUMS` file.

## Build from source

Install Rust with the MSVC Windows target, clone this repository, then run:

```powershell
git clone https://github.com/NixlekRaven/MovieBox-Nixlek-Official.git
Set-Location MovieBox-Nixlek-Official
cargo build --release --locked
```

The executable is written to `target\release\moviebox-nixlek.exe`.
