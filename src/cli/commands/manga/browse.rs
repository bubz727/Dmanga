use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};

use crate::cdp::cookies::CookieStore;
use crate::cli::commands::manga::download::download_selected_chapters;
use crate::cli::commands::manga::read::launch_reader_session;
use crate::cli::commands::manga::{ensure_extension_by_name, pick_source, spawn_sidecar};
use crate::cli::ui::picker::{
    PickerAction, SearchGroup, is_interactive_terminal, parse_chapter_prompt, run_search_picker,
};
use crate::cli::ui::spinner::Spinner;
use crate::cli::ui::table::print_table;
use crate::config::AppConfig;
use crate::downloader::DownloadConfig;
use crate::providers::ExtensionProvider;
use crate::providers::keiyoushi::provider::KeiyoushiJvmProvider;
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::utils::filter::select_chapters;

pub async fn handle_browse(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    ext_name: &str,
    latest: bool,
    preferred_lang: Option<&str>,
    page: u32,
) -> Result<()> {
    let spinner = Spinner::start(format!("Preparing extension '{ext_name}'..."));
    let installed = ensure_extension_by_name(store, ext_name).await?;
    spinner.set_message("Starting JVM sidecar...");
    let (sidecar, _cookies) = spawn_sidecar(store, runner_override).await?;
    let provider = KeiyoushiJvmProvider::new(Arc::clone(&sidecar));

    spinner.set_message(format!("Loading {}...", installed.name));
    let sources = provider
        .load_extension(&installed.package_name, &installed.jar_path)
        .await?;
    let source = pick_source(&sources, preferred_lang)?;

    let mode = if latest { "Latest" } else { "Popular" };
    spinner.set_message(format!(
        "Fetching {} manga from {} ({})...",
        mode.to_ascii_lowercase(),
        source.name,
        source.lang
    ));
    let results = if latest {
        provider.latest(&source.id, page).await?
    } else {
        provider.popular(&source.id, page).await?
    };
    spinner.finish();
    println!(
        "{mode} manga on {} ({}) [page {}, hasNext={}]:\n",
        source.name, source.lang, page, results.has_next_page
    );
    let rows: Vec<Vec<String>> = results
        .mangas
        .iter()
        .enumerate()
        .map(|(idx, manga)| {
            vec![
                (idx + 1).to_string(),
                manga.title.clone(),
                manga.url.clone(),
            ]
        })
        .collect();
    print_table(&["No", "Title", "Url"], &rows);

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
        let spinner = Spinner::start(format!("Preparing extension '{ext_name}'..."));
        let installed = ensure_extension_by_name(store, ext_name).await?;
        spinner.set_message("Starting JVM sidecar...");
        let (sidecar, cookies) = spawn_sidecar(store, runner_override).await?;
        let provider = Arc::new(KeiyoushiJvmProvider::new(Arc::clone(&sidecar)));

        spinner.set_message(format!("Loading {}...", installed.name));
        let sources = provider
            .load_extension(&installed.package_name, &installed.jar_path)
            .await?;
        let source = pick_source(&sources, preferred_lang)?.clone();

        spinner.set_message(format!(
            "Searching '{}' on {} ({})...",
            query, source.name, source.lang
        ));
        let results = provider.search(&source.id, query, page, &[]).await?;
        spinner.finish();

        if results.mangas.is_empty() {
            println!(
                "No results found for '{query}' on {} ({}).",
                source.name, source.lang
            );
            sidecar.shutdown().await;
            return Ok(());
        }

        if is_interactive_terminal() {
            let groups = vec![SearchGroup {
                source,
                mangas: results.mangas,
                expanded: true,
            }];
            let action = run_search_picker(query, groups)?;
            handle_picker_action(store, Arc::clone(&provider), cookies, action).await?;
        } else {
            println!(
                "Search results for '{}' on {} ({}) [page {}, hasNext={}]:\n",
                query, source.name, source.lang, page, results.has_next_page
            );
            let rows: Vec<Vec<String>> = results
                .mangas
                .iter()
                .enumerate()
                .map(|(idx, manga)| {
                    vec![
                        (idx + 1).to_string(),
                        manga.title.clone(),
                        manga.url.clone(),
                    ]
                })
                .collect();
            print_table(&["No", "Title", "Url"], &rows);
        }

        sidecar.shutdown().await;
        return Ok(());
    }

    // Global search across all locally installed extensions.
    let reg = store.load_installed().await?;
    if reg.extensions.is_empty() {
        bail!("no extensions installed yet; run 'dmanga ext install <name>' first");
    }

    let spinner = Spinner::start("Starting JVM sidecar...");
    let (sidecar, cookies) = spawn_sidecar(store, runner_override).await?;
    let provider = Arc::new(KeiyoushiJvmProvider::new(Arc::clone(&sidecar)));
    let mut installed_list: Vec<_> = reg.extensions.into_values().collect();
    installed_list.sort_by_key(|a| a.name.to_lowercase());
    let total_exts = installed_list.len();

    let mut groups: Vec<SearchGroup> = Vec::new();
    for (idx, ext) in installed_list.into_iter().enumerate() {
        spinner.set_message(format!(
            "[{}/{}] Searching {}...",
            idx + 1,
            total_exts,
            ext.name
        ));
        let Ok(sources) = provider
            .load_extension(&ext.package_name, &ext.jar_path)
            .await
        else {
            continue;
        };
        let Ok(source) = pick_source(&sources, preferred_lang) else {
            continue;
        };
        if let Ok(results) = provider.search(&source.id, query, page, &[]).await
            && !results.mangas.is_empty()
        {
            groups.push(SearchGroup {
                source: source.clone(),
                mangas: results.mangas,
                expanded: false,
            });
        }
    }
    spinner.finish();

    groups.sort_by(|a, b| {
        b.mangas.len().cmp(&a.mangas.len()).then_with(|| {
            a.source
                .name
                .to_lowercase()
                .cmp(&b.source.name.to_lowercase())
        })
    });

    if groups.is_empty() {
        println!("No results found for '{query}' across {total_exts} installed extension(s).");
        sidecar.shutdown().await;
        return Ok(());
    }

    if is_interactive_terminal() {
        let action = run_search_picker(query, groups)?;
        handle_picker_action(store, Arc::clone(&provider), cookies, action).await?;
    } else {
        let total_hits: usize = groups.iter().map(|g| g.mangas.len()).sum();
        println!("Global search for '{query}' across {total_exts} installed extension(s):");
        for group in &groups {
            println!(
                "\n[{} ({})] {} result(s):\n",
                group.source.name,
                group.source.lang,
                group.mangas.len()
            );
            let rows: Vec<Vec<String>> = group
                .mangas
                .iter()
                .take(15)
                .enumerate()
                .map(|(hit_idx, manga)| {
                    vec![
                        (hit_idx + 1).to_string(),
                        manga.title.clone(),
                        manga.url.clone(),
                    ]
                })
                .collect();
            print_table(&["No", "Title", "Url"], &rows);
            if group.mangas.len() > 15 {
                println!("... and {} more", group.mangas.len() - 15);
            }
        }
        println!("\nTotal matches: {total_hits}");
    }

    sidecar.shutdown().await;
    Ok(())
}

async fn handle_picker_action(
    store: &ExtensionStore,
    provider: Arc<KeiyoushiJvmProvider>,
    cookies: Arc<CookieStore>,
    action: PickerAction,
) -> Result<()> {
    match action {
        PickerAction::Quit => Ok(()),
        PickerAction::View { source, manga } => {
            let spinner = Spinner::start(format!("Loading '{}'...", manga.title));
            let details = provider
                .manga_details(&source.id, &manga.url)
                .await
                .unwrap_or_else(|_| manga.clone());
            spinner.set_message("Fetching chapter list...");
            let chapters = provider.chapters(&source.id, &manga.url).await?;
            spinner.finish();

            if chapters.is_empty() {
                bail!("no chapters found for '{}'", details.title);
            }

            let saved_cfg = AppConfig::load(&store.paths().config_json()).await;
            launch_reader_session(
                provider,
                cookies,
                &source,
                details,
                chapters,
                None,
                Some(&saved_cfg.output_dir),
            )
            .await
        }
        PickerAction::Download { source, manga } => {
            let spinner = Spinner::start(format!("Loading '{}'...", manga.title));
            let details = provider
                .manga_details(&source.id, &manga.url)
                .await
                .unwrap_or_else(|_| manga.clone());
            spinner.set_message("Fetching chapter list...");
            let all_chapters = provider.chapters(&source.id, &manga.url).await?;
            spinner.finish();

            if all_chapters.is_empty() {
                bail!("no chapters found for '{}'", details.title);
            }

            println!(
                "Selected: '{}' [{} ({})] - {} chapter(s) available.",
                details.title,
                source.name,
                source.lang,
                all_chapters.len()
            );
            print!("Chapters (e.g. 1-10, latest 5, or Enter for all): ");
            std::io::stdout().flush()?;
            let mut input = String::new();
            std::io::stdin().read_line(&mut input)?;
            let (range, latest) = parse_chapter_prompt(&input);

            let selected = select_chapters(&all_chapters, range.as_deref(), latest)?;
            if selected.is_empty() {
                println!("No chapters matched the selected filter.");
                return Ok(());
            }

            let saved_cfg = AppConfig::load(&store.paths().config_json()).await;
            let config = DownloadConfig {
                concurrency: saved_cfg.concurrency,
                force: saved_cfg.force_redownload,
                via_provider: false,
                page_prefix: saved_cfg.page_prefix,
                page_padding: saved_cfg.page_padding,
                image_format: saved_cfg.image_format,
                output_format: saved_cfg.output_format,
            };

            download_selected_chapters(
                provider,
                cookies,
                &source,
                &details,
                &selected,
                &saved_cfg.output_dir,
                &config,
            )
            .await
        }
    }
}
