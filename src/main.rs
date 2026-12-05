use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, bail};

use dmanga::bridge::JvmSidecar;
use dmanga::bridge::provider::KeiyoushiJvmProvider;
use dmanga::provider::ExtensionProvider;

/// Phase 0 PoC entry point:
/// Spawns `dmanga-runner.jar`, loads an official Keiyoushi extension `.jar`,
/// searches for a manga title, and prints full metadata, chapters, and page URLs.
#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        bail!(
            "Usage: dmanga <extension.jar> <search_query> [runner.jar]\n\
             Example: dmanga ./mangadex.jar \"Solo Leveling\""
        );
    }

    let ext_jar = PathBuf::from(&args[0]);
    let query = &args[1];
    let runner_jar = args
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("runner/build/libs/dmanga-runner.jar"));

    let sidecar = Arc::new(
        JvmSidecar::spawn(&runner_jar)
            .with_context(|| format!("failed to start runner JAR at {}", runner_jar.display()))?,
    );

    let ping = sidecar.ping().await?;
    println!(
        "[sidecar] status={} jvm={} extLib={}",
        ping.status, ping.jvm_version, ping.ext_lib
    );

    let provider = KeiyoushiJvmProvider::new(Arc::clone(&sidecar));
    let sources = provider.load_extension("poc.extension", &ext_jar).await?;
    println!("[ext.load] loaded {} source(s)", sources.len());

    let selected = sources
        .iter()
        .find(|s| s.lang.eq_ignore_ascii_case("en"))
        .or_else(|| sources.first())
        .context("extension returned zero sources")?;
    println!(
        "[source] using {} (lang={}, id={}, baseUrl={})",
        selected.name, selected.lang, selected.id, selected.base_url
    );

    let search = provider.search(&selected.id, query, 1).await?;
    println!(
        "[search] query='{}' returned {} result(s) (hasNextPage={})",
        query,
        search.mangas.len(),
        search.has_next_page
    );

    let first = search
        .mangas
        .first()
        .context("search returned no manga results")?;
    let details = provider.manga_details(&selected.id, &first.url).await?;
    println!("--- Manga Details ---");
    println!("Title  : {}", details.title);
    println!("Status : {}", details.status);
    println!("Author : {}", details.author.as_deref().unwrap_or("-"));
    println!("Artist : {}", details.artist.as_deref().unwrap_or("-"));
    println!("Genres : {}", details.genres.join(", "));
    if let Some(desc) = details.description.as_deref() {
        let preview: String = desc.chars().take(240).collect();
        println!("Desc   : {}", preview.replace('\n', " "));
    }

    let chapters = provider.chapters(&selected.id, &first.url).await?;
    println!("--- Chapters ({} total) ---", chapters.len());
    for ch in chapters.iter().take(5) {
        println!(
            "  - [{}] {} (scanlator: {})",
            ch.number,
            ch.name,
            ch.scanlator.as_deref().unwrap_or("-")
        );
    }

    if let Some(first_ch) = chapters.first() {
        let pages = provider.pages(&selected.id, &first_ch.url).await?;
        println!(
            "--- Pages for '{}' ({} total) ---",
            first_ch.name,
            pages.len()
        );
        for page in pages.iter().take(3) {
            println!(
                "  [{}] {}",
                page.index,
                page.image_url.as_deref().unwrap_or("<unresolved>")
            );
        }
    }

    sidecar.shutdown().await;
    Ok(())
}
