use std::path::Path;
use std::sync::Arc;

use anyhow::Result;

use crate::cdp::cookies::CookieStore;
use crate::cli::commands::manga::{
    create_composite_provider, extract_chapter_token, find_matching_chapter_index, pick_source,
    resolve_direct_chapter, resolve_extension_by_name, resolve_extension_for_url,
    resolve_manga_details,
};
use crate::cli::ui::spinner::{InlineProgress, Spinner};
use crate::cli::ui::style::{bold_cyan, bold_yellow, dim, green, red, yellow};
use crate::config::AppConfig;
use crate::downloader::{DownloadConfig, Downloader};
use crate::model::{Chapter, Manga, SourceInfo};
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::providers::{CompositeProvider, ExtensionProvider};
use crate::utils::filter::select_chapters;
use crate::utils::naming::{format_chapter_folder, sanitize_path_component};

#[allow(clippy::too_many_arguments)]
pub async fn handle_download(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    raw_url: &str,
    ext_override: Option<&str>,
    range: Option<&str>,
    latest: Option<usize>,
    concurrency: usize,
    output_root: &Path,
    preferred_lang: Option<&str>,
    force: bool,
    via_provider: bool,
) -> Result<()> {
    let spinner = Spinner::start("Resolving extension for URL...");
    let resolved = match ext_override {
        Some(ext) => resolve_extension_by_name(store, ext).await?,
        None => resolve_extension_for_url(store, raw_url).await?,
    };
    let (provider, cookies) = create_composite_provider(store, runner_override).await?;

    spinner.set_message(format!("Loading {}...", resolved.name));
    let sources = provider
        .load_extension(&resolved.pkg, &resolved.artifact_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    spinner.set_message("Fetching manga details...");
    let (details, selected) =
        match resolve_manga_details(provider.as_ref(), &source.id, raw_url).await {
            Ok((manga_url, details)) => {
                spinner.set_message("Fetching chapter list...");
                let all_chapters = provider.chapters(&source.id, &manga_url).await?;
                let selected = if range.is_none() && latest.is_none() {
                    if let Some(matched_idx) = find_matching_chapter_index(&all_chapters, raw_url) {
                        spinner.finish();
                        vec![all_chapters[matched_idx].clone()]
                    } else if extract_chapter_token(raw_url).is_some() {
                        spinner.set_message("Resolving direct chapter URL...");
                        match resolve_direct_chapter(provider.as_ref(), source, raw_url).await {
                            Ok((_, direct_ch)) => {
                                spinner.finish();
                                vec![direct_ch]
                            }
                            Err(_) => {
                                spinner.finish();
                                select_chapters(&all_chapters, range, latest)?
                            }
                        }
                    } else {
                        spinner.finish();
                        select_chapters(&all_chapters, range, latest)?
                    }
                } else {
                    spinner.finish();
                    select_chapters(&all_chapters, range, latest)?
                };
                (details, selected)
            }
            Err(manga_err) => {
                spinner.set_message("Trying direct chapter URL...");
                match resolve_direct_chapter(provider.as_ref(), source, raw_url).await {
                    Ok((details, chapter)) => {
                        spinner.finish();
                        (details, vec![chapter])
                    }
                    Err(_) => {
                        spinner.finish();
                        provider.shutdown().await;
                        return Err(manga_err);
                    }
                }
            }
        };

    if selected.is_empty() {
        println!("No chapters matched the selected filter.");
        provider.shutdown().await;
        return Ok(());
    }

    let saved_cfg = AppConfig::load(&store.paths().config_json()).await;
    let config = DownloadConfig {
        concurrency,
        force,
        via_provider,
        page_prefix: saved_cfg.page_prefix,
        page_padding: saved_cfg.page_padding,
        image_format: saved_cfg.image_format,
        output_format: saved_cfg.output_format,
    };

    download_selected_chapters(
        Arc::clone(&provider),
        cookies,
        source,
        &details,
        &selected,
        output_root,
        &config,
    )
    .await?;

    provider.shutdown().await;
    Ok(())
}

pub async fn download_selected_chapters(
    provider: Arc<CompositeProvider>,
    cookies: Arc<CookieStore>,
    source: &SourceInfo,
    details: &Manga,
    selected: &[Chapter],
    output_root: &Path,
    config: &DownloadConfig,
) -> Result<()> {
    let manga_folder = sanitize_path_component(&details.title);
    let manga_dir = output_root.join(&manga_folder);
    println!(
        "Downloading {} {} {}",
        bold_cyan(&format!("'{}'", details.title)),
        dim(&format!("({} chapter(s))", selected.len())),
        dim(&format!("-> {}", manga_dir.display()))
    );

    let downloader = Downloader::new(cookies)?;
    for (idx, ch) in selected.iter().enumerate() {
        let ch_folder = format_chapter_folder(ch);
        let ch_dir = manga_dir.join(&ch_folder);
        println!(
            "{} {}",
            bold_yellow(&format!("[{}/{}]", idx + 1, selected.len())),
            ch.name
        );

        let page_spinner = Spinner::start(format!("Fetching page list for '{}'...", ch.name));
        let pages = provider.pages(&source.id, ch).await?;
        page_spinner.finish();

        let progress = Arc::new(std::sync::Mutex::new(InlineProgress::new()));
        let progress_cb = Arc::clone(&progress);
        let stats = downloader
            .download_chapter(
                Arc::clone(&provider),
                &source.id,
                &pages,
                &ch_dir,
                config,
                move |done, total, status| {
                    if let Ok(mut bar) = progress_cb.lock() {
                        bar.update(done, total, status);
                    }
                    if status.starts_with("failed") {
                        if let Ok(mut bar) = progress_cb.lock() {
                            bar.clear();
                        }
                        println!("    {} {}", dim(&format!("[{done}/{total}]")), red(status));
                    }
                },
            )
            .await?;
        if let Ok(mut bar) = progress.lock() {
            bar.clear();
        }

        let downloaded = green(&format!("{} downloaded", stats.downloaded));
        let skipped = if stats.skipped > 0 {
            yellow(&format!("{} skipped", stats.skipped))
        } else {
            dim("0 skipped")
        };
        let failed = if stats.failed > 0 {
            red(&format!("{} failed", stats.failed))
        } else {
            dim("0 failed")
        };
        println!(
            "    {} {downloaded}, {skipped}, {failed} {} {}",
            green("Done:"),
            dim(&format!("({} total)", stats.total)),
            dim(&format!("-> {}", ch_dir.display()))
        );
    }

    Ok(())
}
