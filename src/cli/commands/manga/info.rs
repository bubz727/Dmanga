use std::path::Path;

use anyhow::Result;

use crate::cli::commands::manga::{
    create_composite_provider, pick_source, resolve_extension_by_name, resolve_extension_for_url,
    resolve_manga_details,
};
use crate::cli::ui::spinner::Spinner;
use crate::cli::ui::style::{bold, bold_yellow, cyan, dim, green, red, yellow};
use crate::cli::ui::table::print_table;
use crate::model::{Manga, MangaStatus, SourceInfo};
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::providers::{ExtensionProvider, provider_kind_for_id};

pub async fn handle_info(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    raw_url: &str,
    ext_override: Option<&str>,
    preferred_lang: Option<&str>,
) -> Result<()> {
    let spinner = Spinner::start("Resolving extension for URL...");
    let resolved = match ext_override {
        Some(ext) => resolve_extension_by_name(store, ext).await?,
        None => resolve_extension_for_url(store, raw_url).await?,
    };
    let (provider, _cookies) = create_composite_provider(store, runner_override).await?;

    spinner.set_message(format!("Loading {}...", resolved.name));
    let sources = provider
        .load_extension(&resolved.pkg, &resolved.artifact_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    spinner.set_message("Fetching manga details...");
    let (manga_url, details) = resolve_manga_details(provider.as_ref(), &source.id, raw_url).await?;
    spinner.set_message("Fetching chapter list...");
    let chapters = provider.chapters(&source.id, &manga_url).await?;
    spinner.finish();

    print_manga_card(source, &details, chapters.len());
    let chapter_rows: Vec<Vec<String>> = chapters
        .iter()
        .take(10)
        .map(|ch| {
            vec![
                ch.number.to_string(),
                ch.name.clone(),
                ch.scanlator.as_deref().unwrap_or("-").to_string(),
            ]
        })
        .collect();
    if !chapter_rows.is_empty() {
        print_table(&["Chapter", "Name", "Scanlator"], &chapter_rows);
    }
    if chapters.len() > 10 {
        println!(
            "\n{}",
            dim(&format!("... and {} more chapter(s)", chapters.len() - 10))
        );
    }

    provider.shutdown().await;
    Ok(())
}

fn style_status(status: MangaStatus) -> String {
    let text = status.to_string();
    match status {
        MangaStatus::Ongoing => green(&text),
        MangaStatus::Completed | MangaStatus::PublishingFinished => cyan(&text),
        MangaStatus::OnHiatus => yellow(&text),
        MangaStatus::Cancelled => red(&text),
        _ => dim(&text),
    }
}

fn print_manga_card(source: &SourceInfo, manga: &Manga, chapter_count: usize) {
    println!("{} {}", cyan("Title   :"), bold(&manga.title));
    let backend = provider_kind_for_id(&source.id);
    println!(
        "{} {} {}",
        cyan("Source  :"),
        source.name,
        dim(&format!("({}) [{}]", source.lang, backend.badge()))
    );
    println!("{} {}", cyan("Status  :"), style_status(manga.status));
    println!(
        "{} {}",
        cyan("Author  :"),
        manga.author.as_deref().unwrap_or("-")
    );
    println!(
        "{} {}",
        cyan("Artist  :"),
        manga.artist.as_deref().unwrap_or("-")
    );
    println!(
        "{} {}",
        cyan("Genres  :"),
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
        println!("{} {}", cyan("Synopsis:"), preview.replace('\n', " "));
    }
    println!(
        "\n{} {}\n",
        bold_yellow("Chapters"),
        dim(&format!("({chapter_count} total):"))
    );
}
