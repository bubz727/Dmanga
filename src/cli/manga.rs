use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use url::Url;

use crate::bridge::provider::KeiyoushiJvmProvider;
use crate::bridge::{JvmSidecar, discover_runner_jar};
use crate::model::{Manga, SourceInfo};
use crate::provider::ExtensionProvider;
use crate::repo::ExtensionStore;

pub async fn handle_search(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    ext_name: &str,
    query: &str,
    preferred_lang: Option<&str>,
    page: u32,
) -> Result<()> {
    let installed = ensure_extension_by_name(store, ext_name).await?;
    let sidecar = spawn_sidecar(store, runner_override)?;
    let provider = KeiyoushiJvmProvider::new(Arc::clone(&sidecar));

    let sources = provider
        .load_extension(&installed.package_name, &installed.jar_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    let results = provider.search(&source.id, query, page).await?;
    println!(
        "Search results for '{}' on {} ({}) [page {}, hasNext={}]:",
        query, source.name, source.lang, page, results.has_next_page
    );
    for (idx, manga) in results.mangas.iter().enumerate() {
        println!("{:>2}. {}  [{}]", idx + 1, manga.title, manga.url);
    }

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
    let sidecar = spawn_sidecar(store, runner_override)?;
    let provider = KeiyoushiJvmProvider::new(Arc::clone(&sidecar));

    let sources = provider
        .load_extension(&installed.package_name, &installed.jar_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    let relative_url = extract_relative_url(raw_url)?;
    let details = provider.manga_details(&source.id, &relative_url).await?;
    let chapters = provider.chapters(&source.id, &relative_url).await?;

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

fn spawn_sidecar(store: &ExtensionStore, runner_override: Option<&Path>) -> Result<Arc<JvmSidecar>> {
    let runner_jar = runner_override
        .map(Path::to_path_buf)
        .or_else(discover_runner_jar)
        .context("dmanga-runner.jar not found; run 'dmanga doctor' for diagnostics")?;
    Ok(Arc::new(JvmSidecar::spawn(
        &runner_jar,
        Some(&store.paths().prefs_dir()),
    )?))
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

fn pick_source<'a>(sources: &'a [SourceInfo], preferred_lang: Option<&str>) -> Result<&'a SourceInfo> {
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
