use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dmanga::cdp::cookies::CookieStore;
use dmanga::downloader::{DownloadConfig, Downloader};
use dmanga::error::{DmangaError, Result};
use dmanga::model::{Chapter, FilterItem, Manga, MangaStatus, MangasPage, Page, SourceInfo};
use dmanga::providers::ExtensionProvider;
use dmanga::reader::{ReaderSessionConfig, start_reader_server};

/// Simulated flaky provider that fails the first attempt for every 5th page to verify
/// retry recovery, zero corrupted output, and atomic resume semantics under batch load.
struct FlakyBatchProvider {
    png_payload: Vec<u8>,
    attempts: AtomicUsize,
}

impl ExtensionProvider for FlakyBatchProvider {
    async fn load_extension(&self, _: &str, _: &Path) -> Result<Vec<SourceInfo>> {
        Ok(vec![])
    }

    async fn popular(&self, _: &str, _: u32) -> Result<MangasPage> {
        Ok(MangasPage {
            mangas: vec![],
            has_next_page: false,
        })
    }

    async fn latest(&self, _: &str, _: u32) -> Result<MangasPage> {
        Ok(MangasPage {
            mangas: vec![],
            has_next_page: false,
        })
    }

    async fn filters(&self, _: &str) -> Result<Vec<FilterItem>> {
        Ok(vec![])
    }

    async fn search(&self, _: &str, _: &str, _: u32, _: &[FilterItem]) -> Result<MangasPage> {
        Ok(MangasPage {
            mangas: vec![],
            has_next_page: false,
        })
    }

    async fn manga_details(&self, _: &str, _: &str) -> Result<Manga> {
        Ok(Manga {
            url: "/soak".into(),
            title: "Soak Test Manga".into(),
            thumbnail_url: None,
            author: None,
            artist: None,
            description: None,
            genres: vec![],
            status: MangaStatus::Ongoing,
            memo: serde_json::json!({}),
        })
    }

    async fn chapters(&self, _: &str, _: &str) -> Result<Vec<Chapter>> {
        Ok(vec![])
    }

    async fn pages(&self, _: &str, chapter: &Chapter) -> Result<Vec<Page>> {
        Ok((0..15)
            .map(|i| Page {
                index: i,
                url: format!("soak://{}/page-{i}", chapter.url),
                image_url: None,
                headers: HashMap::new(),
                requires_provider_fetch: true,
            })
            .collect())
    }

    async fn fetch_image(&self, _: &str, page: &Page, dest_path: &Path) -> Result<u64> {
        let n = self.attempts.fetch_add(1, Ordering::Relaxed);
        // Inject a transient error on every 5th attempt to exercise retry & `.part` cleanup.
        if n.is_multiple_of(5) && page.index.is_multiple_of(3) {
            return Err(DmangaError::CorruptedArtifact(
                "simulated transient network drop".to_string(),
            ));
        }
        tokio::fs::write(dest_path, &self.png_payload).await?;
        Ok(self.png_payload.len() as u64)
    }
}

fn minimal_png() -> Vec<u8> {
    let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    png.resize(64, 0xAB);
    png
}

#[tokio::test]
async fn soak_multi_chapter_batch_download_retry_and_resume() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cookies = Arc::new(CookieStore::load(tmp.path()).await.expect("cookie store"));
    let downloader = Arc::new(Downloader::new(cookies).expect("downloader"));
    let provider = Arc::new(FlakyBatchProvider {
        png_payload: minimal_png(),
        attempts: AtomicUsize::new(1),
    });

    let config = DownloadConfig {
        concurrency: 8,
        force: false,
        via_provider: true,
        ..DownloadConfig::default()
    };

    // Simulate 10 consecutive chapters (150 total pages) with injected transient errors.
    for ch_num in 1..=10 {
        let chapter = Chapter {
            url: format!("/ch-{ch_num}"),
            name: format!("Chapter {ch_num}"),
            number: ch_num as f32,
            date_upload: 0,
            scanlator: None,
            memo: serde_json::json!({}),
        };
        let pages = provider.pages("soak-src", &chapter).await.expect("pages");
        let chapter_dir = tmp.path().join(format!("Ch_{ch_num:03}"));

        let stats = downloader
            .download_chapter(
                Arc::clone(&provider),
                "soak-src",
                &pages,
                &chapter_dir,
                &config,
                |_, _, _| {},
            )
            .await
            .expect("download chapter");

        assert_eq!(stats.total, 15);
        assert_eq!(
            stats.failed, 0,
            "chapter {ch_num} should recover all transient errors"
        );
        assert_eq!(stats.downloaded, 15);

        // Verify zero leftover `.part` files exist after completion.
        let mut rd = tokio::fs::read_dir(&chapter_dir).await.expect("read_dir");
        let mut file_count = 0usize;
        while let Some(entry) = rd.next_entry().await.expect("next_entry") {
            let name = entry.file_name().to_string_lossy().to_string();
            assert!(
                !name.ends_with(".part"),
                "leftover .part file found: {name}"
            );
            file_count += 1;
        }
        assert_eq!(file_count, 15);

        // Re-running download on the same directory must resume cleanly by skipping all 15 pages.
        let resume_stats = downloader
            .download_chapter(
                Arc::clone(&provider),
                "soak-src",
                &pages,
                &chapter_dir,
                &config,
                |_, _, _| {},
            )
            .await
            .expect("resume chapter");
        assert_eq!(resume_stats.skipped, 15);
        assert_eq!(resume_stats.downloaded, 0);
        assert_eq!(resume_stats.failed, 0);
    }
}

#[tokio::test]
async fn soak_reader_server_handles_concurrent_chapter_navigation_and_clean_shutdown() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cookies = Arc::new(CookieStore::load(tmp.path()).await.expect("cookie store"));
    let downloader = Arc::new(Downloader::new(cookies).expect("downloader"));
    let provider = Arc::new(FlakyBatchProvider {
        png_payload: minimal_png(),
        attempts: AtomicUsize::new(1),
    });

    let chapters: Vec<Chapter> = (1..=5)
        .rev()
        .map(|n| Chapter {
            url: format!("/ch-{n}"),
            name: format!("Chapter {n}"),
            number: n as f32,
            date_upload: 0,
            scanlator: None,
            memo: serde_json::json!({}),
        })
        .collect();

    let handle = start_reader_server(
        ReaderSessionConfig {
            source_id: "soak-src".into(),
            source_name: "SoakSource".into(),
            source_base_url: "https://example.com".into(),
            manga: Manga {
                url: "/soak".into(),
                title: "Soak Manga".into(),
                thumbnail_url: None,
                author: None,
                artist: None,
                description: None,
                genres: vec![],
                status: MangaStatus::Ongoing,
                memo: serde_json::json!({}),
            },
            chapters,
            initial_chapter_idx: 4,
            start_in_reader: true,
            local_manga_dir: None,
        },
        provider,
        downloader,
    )
    .await
    .expect("start reader");

    let client = reqwest::Client::new();
    let (base, query) = handle.url().split_once('?').expect("query");

    // Concurrently fetch pages & images across 3 chapters.
    let mut joins = Vec::new();
    for ch_idx in 0..3 {
        let client = client.clone();
        let base = base.to_string();
        let query = query.to_string();
        joins.push(tokio::spawn(async move {
            let pages: serde_json::Value = client
                .get(format!("{base}api/chapter/{ch_idx}/pages?{query}"))
                .send()
                .await
                .expect("pages req")
                .json()
                .await
                .expect("pages json");
            assert_eq!(pages["total_pages"], 15);
            let first_url = pages["pages"][0]["url"].as_str().expect("first page url");
            let img = client
                .get(format!("{}{}", base.trim_end_matches('/'), first_url))
                .send()
                .await
                .expect("img req");
            assert_eq!(img.status(), reqwest::StatusCode::OK);
        }));
    }
    for j in joins {
        j.await.expect("join");
    }

    // Drop/shutdown must cleanly close the listener.
    let shutdown_url = format!("{base}api/session?{query}");
    handle.shutdown();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(
        client.get(&shutdown_url).send().await.is_err(),
        "reader server should stop accepting connections after shutdown"
    );
}
