use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use url::Url;

use crate::bridge::provider::KeiyoushiJvmProvider;
use crate::bridge::{JvmSidecar, discover_runner_jar};
use crate::cdp::CdpController;
use crate::cdp::cookies::CookieStore;
use crate::downloader::{DownloadConfig, Downloader};
use crate::model::{Manga, SourceInfo};
use crate::provider::ExtensionProvider;
use crate::reader::launch::open_reader_window;
use crate::reader::{ReaderSessionConfig, start_reader_server};
use crate::repo::ExtensionStore;
use crate::utils::filter::{effective_chapter_number, select_chapters};
use crate::utils::naming::{format_chapter_folder, sanitize_path_component};

pub async fn handle_browse(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    ext_name: &str,
    latest: bool,
    preferred_lang: Option<&str>,
    page: u32,
) -> Result<()> {
    let installed = ensure_extension_by_name(store, ext_name).await?;
    let (sidecar, _cookies) = spawn_sidecar(store, runner_override).await?;
    let provider = KeiyoushiJvmProvider::new(Arc::clone(&sidecar));

    let sources = provider
        .load_extension(&installed.package_name, &installed.jar_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    let mode = if latest { "Latest" } else { "Popular" };
    let results = if latest {
        provider.latest(&source.id, page).await?
    } else {
        provider.popular(&source.id, page).await?
    };
    println!(
        "{mode} manga on {} ({}) [page {}, hasNext={}]:",
        source.name, source.lang, page, results.has_next_page
    );
    for (idx, manga) in results.mangas.iter().enumerate() {
        println!("{:>2}. {}  [{}]", idx + 1, manga.title, manga.url);
    }

    sidecar.shutdown().await;
    Ok(())
}

pub async fn handle_search(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    ext_name: Option<&str>,
    query: &str,
    preferred_lang: Option<&str>,
    page: u32,
) -> Result<()> {
    if let Some(ext_name) = ext_name {
        let installed = ensure_extension_by_name(store, ext_name).await?;
        let (sidecar, _cookies) = spawn_sidecar(store, runner_override).await?;
        let provider = KeiyoushiJvmProvider::new(Arc::clone(&sidecar));

        let sources = provider
            .load_extension(&installed.package_name, &installed.jar_path)
            .await?;
        let source = pick_source(&sources, preferred_lang)?;

        let results = provider.search(&source.id, query, page, &[]).await?;
        println!(
            "Search results for '{}' on {} ({}) [page {}, hasNext={}]:",
            query, source.name, source.lang, page, results.has_next_page
        );
        for (idx, manga) in results.mangas.iter().enumerate() {
            println!("{:>2}. {}  [{}]", idx + 1, manga.title, manga.url);
        }

        sidecar.shutdown().await;
        return Ok(());
    }

    // Global search across all locally installed extensions.
    let reg = store.load_installed().await?;
    if reg.extensions.is_empty() {
        bail!("no extensions installed yet; run 'dmanga ext install <name>' first");
    }

    let (sidecar, _cookies) = spawn_sidecar(store, runner_override).await?;
    let provider = KeiyoushiJvmProvider::new(Arc::clone(&sidecar));
    let mut installed_list: Vec<_> = reg.extensions.into_values().collect();
    installed_list.sort_by_key(|a| a.name.to_lowercase());

    println!(
        "Global search for '{}' across {} installed extension(s):",
        query,
        installed_list.len()
    );
    let mut total_hits = 0usize;

    for ext in installed_list {
        let sources = match provider
            .load_extension(&ext.package_name, &ext.jar_path)
            .await
        {
            Ok(s) => s,
            Err(e) => {
                println!("\n[{}] failed to load: {e}", ext.name);
                continue;
            }
        };
        let Ok(source) = pick_source(&sources, preferred_lang) else {
            continue;
        };
        match provider.search(&source.id, query, page, &[]).await {
            Ok(results) => {
                println!(
                    "\n[{} ({})] {} result(s):",
                    source.name,
                    source.lang,
                    results.mangas.len()
                );
                for (idx, manga) in results.mangas.iter().take(15).enumerate() {
                    println!("  {:>2}. {}  [{}]", idx + 1, manga.title, manga.url);
                }
                if results.mangas.len() > 15 {
                    println!("  ... and {} more", results.mangas.len() - 15);
                }
                total_hits += results.mangas.len();
            }
            Err(e) => {
                println!("\n[{} ({})] search failed: {e}", source.name, source.lang);
            }
        }
    }

    println!("\nTotal matches: {total_hits}");
    sidecar.shutdown().await;
    Ok(())
}

pub async fn handle_info(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    raw_url: &str,
    preferred_lang: Option<&str>,
) -> Result<()> {
    let installed = store.ensure_installed_for_url(raw_url).await?;
    let (sidecar, _cookies) = spawn_sidecar(store, runner_override).await?;
    let provider = KeiyoushiJvmProvider::new(Arc::clone(&sidecar));

    let sources = provider
        .load_extension(&installed.package_name, &installed.jar_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    let (manga_url, details) = resolve_manga_details(&provider, &source.id, raw_url).await?;
    let chapters = provider.chapters(&source.id, &manga_url).await?;

    print_manga_card(source, &details, chapters.len());
    for ch in chapters.iter().take(10) {
        println!(
            "  - [{}] {} (scanlator: {})",
            ch.number,
            ch.name,
            ch.scanlator.as_deref().unwrap_or("-")
        );
    }
    if chapters.len() > 10 {
        println!("  ... and {} more chapter(s)", chapters.len() - 10);
    }

    sidecar.shutdown().await;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn handle_download(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    raw_url: &str,
    range: Option<&str>,
    latest: Option<usize>,
    concurrency: usize,
    output_root: &Path,
    preferred_lang: Option<&str>,
    force: bool,
    via_provider: bool,
) -> Result<()> {
    let installed = store.ensure_installed_for_url(raw_url).await?;
    let (sidecar, cookies) = spawn_sidecar(store, runner_override).await?;
    let provider = Arc::new(KeiyoushiJvmProvider::new(Arc::clone(&sidecar)));

    let sources = provider
        .load_extension(&installed.package_name, &installed.jar_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    let (manga_url, details) =
        resolve_manga_details(provider.as_ref(), &source.id, raw_url).await?;
    let all_chapters = provider.chapters(&source.id, &manga_url).await?;
    let selected = select_chapters(&all_chapters, range, latest)?;

    if selected.is_empty() {
        println!("No chapters matched the selected filter.");
        sidecar.shutdown().await;
        return Ok(());
    }

    let manga_folder = sanitize_path_component(&details.title);
    let manga_dir = output_root.join(&manga_folder);
    println!(
        "Downloading '{}' ({} chapter(s)) -> {}",
        details.title,
        selected.len(),
        manga_dir.display()
    );

    let downloader = Downloader::new(cookies)?;
    let saved_cfg = crate::repo::config::AppConfig::load(&store.paths().config_json()).await;
    let config = DownloadConfig {
        concurrency,
        force,
        via_provider,
        page_prefix: saved_cfg.page_prefix,
        page_padding: saved_cfg.page_padding,
        image_format: saved_cfg.image_format,
        output_format: saved_cfg.output_format,
    };

    for (idx, ch) in selected.iter().enumerate() {
        let ch_folder = format_chapter_folder(ch);
        let ch_dir = manga_dir.join(&ch_folder);
        println!(
            "[{}/{}] Fetching pages for '{}'...",
            idx + 1,
            selected.len(),
            ch.name
        );

        let pages = provider.pages(&source.id, ch).await?;
        let stats = downloader
            .download_chapter(
                Arc::clone(&provider),
                &source.id,
                &pages,
                &ch_dir,
                &config,
                |done, total, status| {
                    if done == total || status.starts_with("failed") {
                        println!("    [{done}/{total}] {status}");
                    }
                },
            )
            .await?;

        println!(
            "    Done: {} downloaded, {} skipped, {} failed ({} total) -> {}",
            stats.downloaded,
            stats.skipped,
            stats.failed,
            stats.total,
            ch_dir.display()
        );
    }

    sidecar.shutdown().await;
    Ok(())
}

pub async fn handle_read(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    raw_url: &str,
    chapter_num: Option<f32>,
    preferred_lang: Option<&str>,
    output_root: Option<&Path>,
) -> Result<()> {
    let installed = store.ensure_installed_for_url(raw_url).await?;
    let (sidecar, cookies) = spawn_sidecar(store, runner_override).await?;
    let provider = Arc::new(KeiyoushiJvmProvider::new(Arc::clone(&sidecar)));

    let sources = provider
        .load_extension(&installed.package_name, &installed.jar_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    let (manga_url, details) = resolve_manga_details(provider.as_ref(), &source.id, raw_url).await?;
    let chapters = provider.chapters(&source.id, &manga_url).await?;
    if chapters.is_empty() {
        sidecar.shutdown().await;
        bail!("no chapters found for '{}'", details.title);
    }

    let initial_idx = match chapter_num {
        Some(target) => chapters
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
        None => chapters.len() - 1,
    };

    let local_manga_dir = output_root
        .map(|root| root.join(sanitize_path_component(&details.title)));
    let downloader = Arc::new(Downloader::new(cookies)?);
    let chapter_label = chapters[initial_idx].name.clone();

    let handle = start_reader_server(
        ReaderSessionConfig {
            source_id: source.id.clone(),
            source_name: format!("{} ({})", source.name, source.lang),
            manga: details.clone(),
            chapters,
            initial_chapter_idx: initial_idx,
            local_manga_dir,
        },
        Arc::clone(&provider),
        downloader,
    )
    .await?;

    let url = handle.url().to_string();
    match open_reader_window(&url) {
        Ok(msg) => println!("{msg}: {} - {chapter_label}", details.title),
        Err(e) => println!("Could not auto-launch browser ({e}). Open manually: {url}"),
    }
    println!("Reader URL: {url}");
    println!("Press Ctrl+C to stop the reader server.");

    let _ = tokio::signal::ctrl_c().await;
    handle.shutdown();
    sidecar.shutdown().await;
    Ok(())
}

pub async fn handle_auth(store: &ExtensionStore, raw_url: &str) -> Result<()> {
    store.paths().ensure_dirs().await?;
    let cookies = Arc::new(CookieStore::load(&store.paths().cookies_dir()).await?);
    let cdp = CdpController::new(store.paths().root().join("browser-profile"), cookies);
    println!("Opening visible browser for {raw_url}...");
    println!(
        "Complete any Cloudflare verification in the browser window; Dmanga will save the cookies automatically."
    );
    let solution = cdp.solve_cloudflare(raw_url, None).await?;
    println!(
        "Verification complete: saved {} cookie(s) (UA: {}).",
        solution.cookies.len(),
        solution.user_agent
    );
    Ok(())
}

async fn spawn_sidecar(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
) -> Result<(Arc<JvmSidecar>, Arc<CookieStore>)> {
    store.paths().ensure_dirs().await?;
    let cookies = Arc::new(CookieStore::load(&store.paths().cookies_dir()).await?);
    let cdp = Arc::new(CdpController::new(
        store.paths().root().join("browser-profile"),
        Arc::clone(&cookies),
    ));

    let runner_jar = runner_override
        .map(Path::to_path_buf)
        .or_else(discover_runner_jar)
        .context("dmanga-runner.jar not found; run 'dmanga doctor' for diagnostics")?;
    let sidecar = Arc::new(JvmSidecar::spawn(
        &runner_jar,
        Some(&store.paths().prefs_dir()),
        Some(cdp),
    )?);
    Ok((sidecar, cookies))
}

async fn ensure_extension_by_name(
    store: &ExtensionStore,
    ext_name: &str,
) -> Result<crate::repo::registry::InstalledExtension> {
    let reg = store.load_installed().await?;
    let q = ext_name.trim();
    if let Some(existing) = reg.extensions.values().find(|ext| {
        ext.package_name.eq_ignore_ascii_case(q)
            || ext.name.eq_ignore_ascii_case(q)
            || ext
                .package_name
                .to_ascii_lowercase()
                .ends_with(&format!(".{}", q.to_ascii_lowercase()))
    }) && tokio::fs::try_exists(&existing.jar_path)
        .await
        .unwrap_or(false)
    {
        return Ok(existing.clone());
    }

    Ok(store.install(ext_name).await?)
}

fn pick_source<'a>(
    sources: &'a [SourceInfo],
    preferred_lang: Option<&str>,
) -> Result<&'a SourceInfo> {
    if let Some(lang) = preferred_lang {
        if let Some(found) = sources.iter().find(|s| s.lang.eq_ignore_ascii_case(lang)) {
            return Ok(found);
        }
        bail!("no source with language '{lang}' found in extension");
    }
    sources
        .iter()
        .find(|s| s.lang.eq_ignore_ascii_case("en"))
        .or_else(|| sources.first())
        .context("extension returned zero sources")
}

/// Attempts to fetch manga details using the standard relative URL first, then falls back
/// to the trimmed series path (e.g. `/title/<slug>`) and finally bare ID (`<slug>`) for
/// extensions like AllManga or GigaViewer that store bare IDs in `SManga.url`.
async fn resolve_manga_details<P: ExtensionProvider>(
    provider: &P,
    source_id: &str,
    raw_url: &str,
) -> Result<(String, Manga)> {
    let relative = extract_relative_url(raw_url)?;
    let mut candidates = vec![relative];
    if let Some(series_path) = extract_series_path_fallback(raw_url)
        && !candidates.contains(&series_path)
    {
        candidates.push(series_path);
    }
    if let Some(id_candidate) = extract_manga_id_fallback(raw_url)
        && !candidates.contains(&id_candidate)
    {
        candidates.push(id_candidate);
    }

    let mut last_err = None;
    for candidate in candidates {
        match provider.manga_details(source_id, &candidate).await {
            Ok(details) => return Ok((candidate, details)),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err
        .map(anyhow::Error::from)
        .unwrap_or_else(|| anyhow::anyhow!("failed to resolve manga URL: {raw_url}")))
}

fn extract_series_path_fallback(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    let segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    if segments.len() >= 3
        && matches!(
            segments[0].to_ascii_lowercase().as_str(),
            "manga" | "title" | "series" | "comic" | "comics" | "episode"
        )
    {
        return Some(format!("/{}/{}", segments[0], segments[1]));
    }
    None
}

fn extract_manga_id_fallback(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    let segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    if segments.len() >= 2
        && matches!(
            segments[0].to_ascii_lowercase().as_str(),
            "manga" | "title" | "series" | "comic" | "comics" | "episode"
        )
    {
        return Some(segments[1].to_string());
    }
    None
}

/// Converts a full HTTP(S) URL into the path+query relative form expected by Tachiyomi/Keiyoushi `SManga.url`.
fn extract_relative_url(raw_url: &str) -> Result<String> {
    let parsed = Url::parse(raw_url).with_context(|| format!("invalid URL: {raw_url}"))?;
    let mut rel = parsed.path().to_string();
    if let Some(q) = parsed.query() {
        rel.push('?');
        rel.push_str(q);
    }
    Ok(rel)
}

fn print_manga_card(source: &SourceInfo, manga: &Manga, chapter_count: usize) {
    println!("============================================================");
    println!("Title   : {}", manga.title);
    println!("Source  : {} ({})", source.name, source.lang);
    println!("Status  : {}", manga.status);
    println!("Author  : {}", manga.author.as_deref().unwrap_or("-"));
    println!("Artist  : {}", manga.artist.as_deref().unwrap_or("-"));
    println!(
        "Genres  : {}",
        if manga.genres.is_empty() {
            "-".to_string()
        } else {
            manga.genres.join(", ")
        }
    );
    if let Some(desc) = manga.description.as_deref()
        && !desc.trim().is_empty()
    {
        let preview: String = desc.trim().chars().take(360).collect();
        println!("Synopsis: {}", preview.replace('\n', " "));
    }
    println!("============================================================");
    println!("Chapters ({chapter_count} total):");
}
