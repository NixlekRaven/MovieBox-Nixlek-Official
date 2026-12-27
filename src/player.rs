    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn adaptive_stream_detection_handles_dash_and_hls_urls() {
        assert!(is_adaptive_stream_url(
            "https://cdn.example/video.mpd?token=abc"
        ));
        assert!(is_adaptive_stream_url(
            "https://cdn.example/master.m3u8?token=abc"
        ));
        assert!(is_adaptive_stream_url("https://cdn.example/dash/manifest"));
        assert!(!is_adaptive_stream_url(
            "https://cdn.example/video.mp4?token=abc"
        ));
    }

    #[test]
    fn test_format_mpv_script_opts_windows_paths() {
        let win_path = PathBuf::from(
            r"C:\Users\User\AppData\Local\MovieBox-Tui\playback\moviebox_123_1_1.json",
        );
        let opts = format_mpv_script_opts("moviebox", "123", 1, 1, &win_path);
        assert!(!opts.contains(r"\"));
