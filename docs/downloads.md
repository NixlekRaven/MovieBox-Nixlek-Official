# Downloader

MovieBox-TUI includes a multi-segment HTTP chunked downloader supporting pause, resume, and authentication header forwarding.

## Overview

- **Storage Location**: Defaults to `~/Downloads/MovieBox-TUI/`. Configurable via `/settings` (General → Download Folder).
- **Multi-Segment Engine**: Files are partitioned into concurrent byte ranges using HTTP RFC 7233 `Range: bytes=X-Y` requests.
- **Single-Stream Fallback**: If an upstream server or CDN does not support range requests, rejects the initial range probe (HTTP 400, 403, 405, 416, or 501), or terminates concurrent connections with HTTP 403 or 429, the engine falls back to single-stream sequential downloading.
## File Lifecycle & State Files

During download, files are saved with temporary extensions:

```text
destination.mp4.part       # Pre-allocated in-place byte buffer across all workers
destination.mp4.part.json  # Download state (ETag, Last-Modified, total size, per-segment byte offsets)
destination.mp4            # Final verified output (atomic rename on completion)
```

Upon completion, temporary sidecars are verified and renamed atomically to the target filename.

## Download Controls

- Press **`d`** on a stream in the Details screen to begin the download flow. Choose a destination folder when prompted; the app validates the path and creates the folder if needed. The default download location is used when no custom folder is configured. Destination folders are restricted to the configured download root; paths that escape it through `..` segments or existing symlinks are rejected before new folders are created.
- Press **`p`** to pause an active transfer. The partial download is retained so it can be resumed.
- Press **`r`** to resume a paused transfer. Interrupted season-queue episodes are returned to the front of the queue.
- Press **`x`** to cancel the active or paused download. Cancellation preserves partial data on disk; it is distinct from pausing.
- The Downloads panel reports progress, downloaded and remaining size, transfer speed, ETA, and queue state when available. In compact terminal widths, speed and ETA take priority so the most useful live metrics remain visible.
- ETA values use compact day/hour/minute/second units and omit zero-value units (for example, `1h 12m 8s` or `42s`) so long transfers remain readable.
- Downloads run in the background, so you can browse or search while transfers continue.

## Header Forwarding

Authenticated streams (such as MovieBox DASH manifests or 4KHDHub mirrors) forward required headers (`User-Agent`, `Referer`, signed CloudFront cookies) to download workers so CDN transfers complete without `403 Forbidden` errors.

## Adaptive Streams (`yt-dlp`)

MovieBox DASH (`.mpd`) and HLS (`.m3u8`) streams require `yt-dlp` and `ffmpeg` to download and mux adaptive video and audio representations:

- **Windows**: `winget install yt-dlp.yt-dlp Gyan.FFmpeg`
- **macOS**: `brew install yt-dlp ffmpeg`
- **Android (Termux)**: `pkg install yt-dlp ffmpeg`
- **Linux**: Install `yt-dlp` and `ffmpeg` via system package manager.

The downloader checks both binaries before starting the transfer and reports which binary is missing if either is absent. Direct HLS (`.m3u8`) and DASH (`.mpd`) links are both routed through yt-dlp rather than saving a manifest as if it were a video file. Fragments are pulled with `--concurrent-fragments 32` and `--http-chunk-size 95K` (keeping individual range sub-requests under Tengine's `limit_rate_after 96k` throttle boundary) alongside retry bounds (`--fragment-retries 10`, `--retries 5`, `--socket-timeout 30`). Subprocess errors during transfer report the underlying `yt-dlp` diagnostic in the failure notification.

Direct-file releases from other providers (4KHDHub, Dramachi, BDIX, DhakaFlix, CircleFTP, Stremio Addons, TV mode) download through the internal HTTP engine. It probes range support conservatively and falls back to a sequential GET when a server rejects range requests (4 to 16 concurrent workers with 1 MiB write buffers writing in-place to the pre-allocated `.part` file).


## Provider mirror resolution

Provider mirror discovery happens before the shared HTTP downloader starts. If a provider reports that no downloadable mirrors were found, the transfer engine has not received a URL yet; range-request fallback cannot repair that failure. The provider-specific resolver or gateway extraction must first return a valid, current download URL. Once a URL is available, the shared downloader handles range support, sequential fallback, and adaptive-stream routing as described above.
