        tokio::fs::create_dir_all(&temp_dir).await.unwrap();
        let destination = temp_dir.join("range_restricted.mp4");
        let client = reqwest::Client::new();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        let result = download(&client, &url, &destination, cancel, |_| {}).await;
        let (saw_range_probe, saw_plain_get) = server.await.unwrap();

        assert!(saw_range_probe);
        assert!(saw_plain_get);
        assert!(matches!(result, Ok(DownloadOutcome::Completed { .. })));
        assert_eq!(
            tokio::fs::read(&destination).await.unwrap(),
            b"download without range support"
        );

        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
    }

    #[tokio::test]
    async fn test_download_segmented_drops_fallback_to_sequential_download() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};