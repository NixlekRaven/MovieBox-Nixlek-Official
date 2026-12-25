# Android / Termux

> [!CAUTION]
> ## ⚠️ Android / Termux support is temporarily paused
> This guide is retained as legacy reference material only. Installation, updates, playback, and troubleshooting on Android are currently unsupported while maintenance is underway. Please wait for an explicit notice that support has resumed before relying on these instructions.

MovieBox-Nixlek's Termux edition runs the existing keyboard-driven terminal interface on **64-bit ARM Android**. It is not the native APK; the separate touch-first Android app is a later project stage.

## Requirements

- Android 7.0 or later on ARM64 (aarch64).
- A current [Termux app](https://github.com/termux/termux-app).
- An Android video player such as [VLC for Android](https://www.videolan.org/vlc/download-android.html), mpv-android, MX Player, or Just Player.
- Enough free storage for the application, cache, and downloaded media.

## Install

Open Termux and run:

~~~bash
pkg update && pkg upgrade
pkg install curl coreutils tar
curl -fsSL https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install-termux.sh -o install-termux.sh
bash install-termux.sh
~~~

The installer checks that the device is ARM64 and running inside Termux, downloads the latest official GitHub release and SHA256SUMS, verifies the archive checksum, and installs moviebox-nixlek into $PREFIX/bin.

Start the application:

~~~bash
moviebox-nixlek
~~~

## Playback

MovieBox-Nixlek does not decode video inside the terminal. It hands the selected stream to an Android media player.

- Install your preferred video player separately.
- MovieBox uses Termux's termux-open integration to show Android's app chooser.
- Choose VLC, mpv-android, MX Player, or another player that supports the stream format.
- Some providers require custom request headers. Android's generic VIEW intent cannot pass every header to every player, so those particular streams may not work in all external players.

## Subtitles and shared storage

If you want MovieBox to save subtitles in shared Downloads storage, grant Termux storage access once:

~~~bash
termux-setup-storage
~~~

Accept Android's permission prompt. If you skip this, subtitle handling may use the app's private temporary storage where supported.

## Terminal notes

- Termux is a keyboard-first terminal environment. A physical keyboard is helpful, but the on-screen keyboard can also be used.
- Inline poster images are disabled by default because the standard Termux terminal does not consistently support terminal image protocols. The normal text interface remains available.
- The app uses Android's /proc/net/dev counters for network traffic monitoring.
- Landscape orientation is recommended to leave enough room for the TUI.

## Update

Run the same installer again whenever a new release is available:

~~~bash
curl -fsSL https://raw.githubusercontent.com/NixlekRaven/MovieBox-Nixlek-Official/main/install-termux.sh -o install-termux.sh
bash install-termux.sh
~~~

The in-app updater displays this manual command for Termux installations rather than attempting to replace a running Android executable.

## Build from source

Advanced users can compile directly inside Termux:

~~~bash
pkg update && pkg upgrade
pkg install rust clang git
git clone https://github.com/NixlekRaven/MovieBox-Nixlek-Official.git
cd MovieBox-Nixlek-Official
cargo build --release --locked
install -Dm755 target/release/moviebox-nixlek "$PREFIX/bin/moviebox-nixlek"
~~~

The prebuilt release installer is the simpler option for most users.
