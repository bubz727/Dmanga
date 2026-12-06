use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};

use crate::bridge::provider::KeiyoushiJvmProvider;
use crate::cdp::cookies::CookieStore;
use crate::cli::commands::manga::{
    extract_chapter_token, find_matching_chapter_index, pick_source, resolve_direct_chapter,
    resolve_manga_details, spawn_sidecar,
};
use crate::cli::ui::spinner::Spinner;
use crate::downloader::Downloader;
use crate::model::{Chapter, Manga, SourceInfo};
use crate::provider::ExtensionProvider;
use crate::reader::launch::open_reader_window;
use crate::reader::{ReaderSessionConfig, start_reader_server};
use crate::repo::ExtensionStore;
use crate::repo::config::AppConfig;
use crate::utils::filter::effective_chapter_number;
use crate::utils::naming::sanitize_path_component;

pub async fn handle_read(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    raw_url: &str,
    chapter_num: Option<f32>,
    preferred_lang: Option<&str>,
    output_root: Option<&Path>,
) -> Result<()> {
    let spinner = Spinner::start("Resolving extension for URL...");
    let installed = store.ensure_installed_for_url(raw_url).await?;
    spinner.set_message("Starting JVM sidecar...");
    let (sidecar, cookies) = spawn_sidecar(store, runner_override).await?;
    let provider = Arc::new(KeiyoushiJvmProvider::new(Arc::clone(&sidecar)));

    spinner.set_message(format!("Loading {}...", installed.name));
    let sources = provider
        .load_extension(&installed.package_name, &installed.jar_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    spinner.set_message("Fetching manga details...");
    let (details, chapters, matched_chapter_idx) =
        match resolve_manga_details(provider.as_ref(), &source.id, raw_url).await {
            Ok((manga_url, details)) => {
                spinner.set_message("Fetching chapter list...");
                let chapters = provider.chapters(&source.id, &manga_url).await?;
                if chapters.is_empty() {
                    spinner.finish();
                    sidecar.shutdown().await;
                    bail!("no chapters found for '{}'", details.title);
                }
                if chapter_num.is_none() {
                    if let Some(idx) = find_matching_chapter_index(&chapters, raw_url) {
                        spinner.finish();
                        (details, chapters, Some(idx))
                    } else if extract_chapter_token(raw_url).is_some() {
                        spinner.set_message("Resolving direct chapter URL...");
                        match resolve_direct_chapter(provider.as_ref(), source, raw_url).await {
                            Ok((_, direct_ch)) => {
                                spinner.finish();
                                (details, vec![direct_ch], Some(0))
                            }
                            Err(_) => {
                                spinner.finish();
                                (details, chapters, None)
                            }
                        }
                    } else {
                        spinner.finish();
                        (details, chapters, None)
                    }
                } else {
                    spinner.finish();
                    (details, chapters, None)
                }
            }
            Err(manga_err) => {
                spinner.set_message("Trying direct chapter URL...");
                match resolve_direct_chapter(provider.as_ref(), source, raw_url).await {
                    Ok((details, chapter)) => {
                        spinner.finish();
                        (details, vec![chapter], Some(0))
                    }
                    Err(_) => {
                        spinner.finish();
                        sidecar.shutdown().await;
                        return Err(manga_err);
                    }
                }
            }
        };

    let effective_chapter_num = if matched_chapter_idx.is_some() {
        None
    } else {
        chapter_num
    };

    let effective_output_root = match output_root {
        Some(path) => path.to_path_buf(),
        None => AppConfig::load(&store.paths().config_json()).await.output_dir,
    };

    launch_reader_session_at(
        provider,
        cookies,
        source,
        details,
        chapters,
        effective_chapter_num,
        matched_chapter_idx,
        Some(effective_output_root.as_path()),
    )
    .await?;

    sidecar.shutdown().await;
    Ok(())
}

pub async fn launch_reader_session(
    provider: Arc<KeiyoushiJvmProvider>,
    cookies: Arc<CookieStore>,
    source: &SourceInfo,
    details: Manga,
    chapters: Vec<Chapter>,
    chapter_num: Option<f32>,
    output_root: Option<&Path>,
) -> Result<()> {
    launch_reader_session_at(
        provider,
        cookies,
        source,
        details,
        chapters,
        chapter_num,
        None,
        output_root,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn launch_reader_session_at(
    provider: Arc<KeiyoushiJvmProvider>,
    cookies: Arc<CookieStore>,
    source: &SourceInfo,
    details: Manga,
    chapters: Vec<Chapter>,
    chapter_num: Option<f32>,
    explicit_idx: Option<usize>,
    output_root: Option<&Path>,
) -> Result<()> {
    let initial_idx = match (explicit_idx, chapter_num) {
        (Some(idx), _) if idx < chapters.len() => idx,
        (_, Some(target)) => chapters
            .iter()
            .enumerate()
            .find(|(_, ch)| {
                effective_chapter_number(ch)
                    .map(|n| (n - target).abs() < 1e-4)
                    .unwrap_or(false)
            })
            .map(|(i, _)| i)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "chapter {target} not found in '{}' ({} chapters available)",
                    details.title,
                    chapters.len()
                )
            })?,
        _ => chapters.len() - 1,
    };

    let local_manga_dir = output_root
        .map(|root| root.join(sanitize_path_component(&details.title)));
    let downloader = Arc::new(Downloader::new(cookies)?);
    let chapter_label = chapters[initial_idx].name.clone();

    let start_in_reader = explicit_idx.is_some() || chapter_num.is_some();
    let spinner = Spinner::start("Starting local reader server...");
    let handle = start_reader_server(
        ReaderSessionConfig {
            source_id: source.id.clone(),
            source_name: format!("{} ({})", source.name, source.lang),
            source_base_url: source.base_url.clone(),
            manga: details.clone(),
            chapters,
            initial_chapter_idx: initial_idx,
            start_in_reader,
            local_manga_dir,
        },
        Arc::clone(&provider),
        downloader,
    )
    .await?;
    spinner.finish();

    let url = handle.url().to_string();
    match open_reader_window(&url) {
        Ok(msg) => println!("{msg}: {} - {chapter_label}", details.title),
        Err(e) => println!("Could not auto-launch browser ({e}). Open manually: {url}"),
    }
    println!("Reader URL: {url}");
    println!("Press Ctrl+C to stop the reader server.");

    let _ = tokio::signal::ctrl_c().await;
    handle.shutdown();
    Ok(())
}
