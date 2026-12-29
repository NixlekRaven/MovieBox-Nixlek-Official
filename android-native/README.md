# MovieBox Native Android

This directory contains two independently installable native Android applications backed by one shared core module.

- `:mobile` — Android phones and tablets.
- `:tv` — Google TV / Android TV, with Leanback launcher support and remote-first focus navigation.
- `:core` — shared domain models and the future provider/playback integration boundary.

## Package identities

- Mobile: `com.nixlek.moviebox.android`
- TV: `com.nixlek.moviebox.tv`

The apps have separate package identities, version codes, APK outputs, and update tracks. Installing or updating one does not replace the other.

## Architecture decisions

- Kotlin and Jetpack Compose for native interfaces.
- Media3 / ExoPlayer will provide native playback integration.
- Provider integration will be ported behind Kotlin interfaces or bridged through a carefully audited Rust/JNI layer. The terminal executable itself is not embedded in either app.
- Mobile and TV navigation remain separate; TV screens must support D-pad focus and visible focus states.

## Update safety requirements (release blocker)

- Updates are opt-in/user-confirmed through Android's supported package installation flow; no silent installation assumptions.
- Check and download in the background; never interrupt playback to apply an update.
- Validate HTTPS metadata, package ID, signing-certificate continuity, version monotonicity, APK length, and SHA-256 before offering installation.
- Download to an app-private temporary file; fsync and atomically promote only after verification.
- Never delete or replace the currently installed APK manually.
- Preserve app data and use Android Package Installer for package replacement.
- On network, storage, checksum, signature, or installer failure, keep the installed version untouched and report a recoverable error.
- Defer installation while playback is active; installation/restart remains under the user's control.
- Test interrupted downloads, process death, low storage, corrupt APKs, wrong signatures, downgrade attempts, cancellation, and upgrades from previous releases.

## Build

Open this directory in a current Android Studio release with Android SDK 37 and JDK 17 or newer. Build the `mobile` and `tv` application variants independently.
