use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};

use crate::cdp::cookies::CookieStore;
use crate::cli::commands::manga::{
    ensure_extension_by_name, extract_chapter_token, find_matching_chapter_index, pick_source,
    resolve_direct_chapter, resolve_manga_details, spawn_sidecar,
};
use crate::cli::ui::spinner::Spinner;
use crate::config::AppConfig;
use crate::downloader::Downloader;
use crate::model::{Chapter, Manga, SourceInfo};
use crate::providers::ExtensionProvider;
use crate::providers::keiyoushi::provider::KeiyoushiJvmProvider;
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::reader::launch::open_reader_window_with_options;
use crate::reader::{ReaderSessionConfig, start_reader_server};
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
        None => {
            AppConfig::load(&store.paths().config_json())
                .await
                .output_dir
        }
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
        false,
        false,
    )
    .await?;

    sidecar.shutdown().await;
    Ok(())
}

/// Searches for a manga whose title contains `query`, resolves the requested chapter,
/// and opens the built-in reader directly in native fullscreen mode.
#[allow(clippy::too_many_arguments)]
pub async fn handle_go(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
    query: &str,
    chapter_num: Option<f32>,
    ext_name: Option<&str>,
    preferred_lang: Option<&str>,
    output_root: Option<&Path>,
) -> Result<()> {
    let trimmed_query = query.trim();
    if trimmed_query.is_empty() {
        bail!("search query cannot be empty");
    }

    let app_cfg = AppConfig::load(&store.paths().config_json()).await;
    let effective_output_root = match output_root {
        Some(path) => path.to_path_buf(),
        None => app_cfg.output_dir.clone(),
    };

    let targets: Vec<crate::providers::keiyoushi::registry::InstalledExtension> = if let Some(
        ext_name,
    ) = ext_name
    {
        let spinner = Spinner::start(format!("Preparing extension '{ext_name}'..."));
        let installed = ensure_extension_by_name(store, ext_name).await?;
        spinner.finish();
        vec![installed]
    } else {
        let reg = store.load_installed().await?;
        if reg.extensions.is_empty() {
            bail!("no extensions installed yet; run 'dmanga ext install <name>' first");
        }
        let all_installed: Vec<_> = reg.extensions.into_values().collect();
        if app_cfg.go_extensions.is_empty() {
            let mut list = all_installed;
            list.sort_by_key(|a| a.name.to_lowercase());
            list
        } else {
            let filtered = select_go_extensions(&all_installed, &app_cfg.go_extensions);
            if filtered.is_empty() {
                bail!(
                    "none of the configured go-extensions ({}) are installed; run 'dmanga ext list --installed' or update 'dmanga config set go-extensions <list|all>'",
                    app_cfg.go_extensions.join(", ")
                );
            }
            filtered
        }
    };

    let spinner = Spinner::start("Starting JVM sidecar...");
    let (sidecar, cookies) = spawn_sidecar(store, runner_override).await?;
    let provider = Arc::new(KeiyoushiJvmProvider::new(Arc::clone(&sidecar)));

    let total_exts = targets.len();
    let mut matched_without_chapter: Option<String> = None;
    let mut found: Option<(SourceInfo, Manga, Vec<Chapter>)> = None;

    for (idx, ext) in targets.into_iter().enumerate() {
        spinner.set_message(format!(
            "[{}/{}] Searching '{}' on {}...",
            idx + 1,
            total_exts,
            trimmed_query,
            ext.name
        ));

        let Ok(sources) = provider
            .load_extension(&ext.package_name, &ext.jar_path)
            .await
        else {
            continue;
        };

        let candidate_sources: Vec<SourceInfo> = if let Some(lang) = preferred_lang {
            sources
                .into_iter()
                .filter(|s| s.lang.eq_ignore_ascii_case(lang))
                .collect()
        } else {
            sources
        };

        for source in candidate_sources {
            let Ok(page) = provider.search(&source.id, trimmed_query, 1, &[]).await else {
                continue;
            };
            let Some(matched) = find_best_title_match(trimmed_query, &page.mangas) else {
                continue;
            };

            spinner.set_message(format!(
                "Checking chapters for '{}' on {} ({})...",
                matched.title, source.name, source.lang
            ));
            let Ok(chapters) = provider.chapters(&source.id, &matched.url).await else {
                continue;
            };
            if chapters.is_empty() {
                continue;
            }

            if let Some(target_ch) = chapter_num {
                let has_chapter = chapters.iter().any(|ch| {
                    effective_chapter_number(ch)
                        .map(|n| (n - target_ch).abs() < 1e-4)
                        .unwrap_or(false)
                });
                if !has_chapter {
                    matched_without_chapter = Some(format!(
                        "'{}' on {} ({}) has {} chapters, but not chapter {target_ch}",
                        matched.title,
                        source.name,
                        source.lang,
                        chapters.len()
                    ));
                    continue;
                }
            }

            spinner.set_message(format!("Loading '{}'...", matched.title));
            let details = provider
                .manga_details(&source.id, &matched.url)
                .await
                .unwrap_or_else(|_| matched.clone());
            found = Some((source, details, chapters));
            break;
        }

        if found.is_some() {
            break;
        }
    }

    spinner.finish();

    let Some((source, details, chapters)) = found else {
        sidecar.shutdown().await;
        if let Some(note) = matched_without_chapter {
            bail!("{note}");
        }
        bail!("no manga title containing '{trimmed_query}' was found in installed extensions");
    };

    launch_reader_session_at(
        provider,
        cookies,
        &source,
        details,
        chapters,
        chapter_num,
        None,
        Some(effective_output_root.as_path()),
        true,
        true,
    )
    .await?;

    sidecar.shutdown().await;
    Ok(())
}

/// Filters and orders installed extensions according to `go_extensions` preference order.
///
/// Each configured entry matches an installed extension by exact package ID, exact display name,
/// or case-insensitive substring (in that priority order), deduplicating by package name.
fn select_go_extensions(
    installed: &[crate::providers::keiyoushi::registry::InstalledExtension],
    configured: &[String],
) -> Vec<crate::providers::keiyoushi::registry::InstalledExtension> {
    let mut selected = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for raw in configured {
        let needle = raw.trim().to_ascii_lowercase();
        if needle.is_empty() {
            continue;
        }
        let matched = installed
            .iter()
            .find(|e| e.package_name.eq_ignore_ascii_case(&needle))
            .or_else(|| {
                installed
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case(&needle))
            })
            .or_else(|| {
                installed.iter().find(|e| {
                    e.name.to_ascii_lowercase().contains(&needle)
                        || e.package_name.to_ascii_lowercase().contains(&needle)
                })
            });

        if let Some(ext) = matched
            && seen.insert(ext.package_name.clone())
        {
            selected.push(ext.clone());
        }
    }

    selected
}

/// Normalizes a title or query to lowercase with collapsed single ASCII spaces.
fn normalize_title(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Selects the best manga whose title contains the exact normalized `query` phrase.
///
/// Ranking order:
/// 1. Exact normalized match (`"one piece"` == `"one piece"`).
/// 2. Word-boundary prefix match (`"one piece (official)"`).
/// 3. Shortest title containing the exact normalized phrase.
fn find_best_title_match<'a>(query: &str, mangas: &'a [Manga]) -> Option<&'a Manga> {
    let q = normalize_title(query);
    if q.is_empty() {
        return None;
    }

    mangas
        .iter()
        .filter_map(|m| {
            let t = normalize_title(&m.title);
            if !t.contains(&q) {
                return None;
            }
            let rank = if t == q {
                0u8
            } else if t.starts_with(&q)
                && t.as_bytes()
                    .get(q.len())
                    .is_none_or(|b| !b.is_ascii_alphanumeric())
            {
                1u8
            } else {
                2u8
            };
            Some((rank, t.len(), m))
        })
        .min_by_key(|(rank, len, _)| (*rank, *len))
        .map(|(_, _, m)| m)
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
        false,
        false,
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
    force_start_in_reader: bool,
    fullscreen: bool,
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

    let local_manga_dir =
        output_root.map(|root| root.join(sanitize_path_component(&details.title)));
    let downloader = Arc::new(Downloader::new(cookies)?);
    let chapter_label = chapters[initial_idx].name.clone();

    let start_in_reader = force_start_in_reader || explicit_idx.is_some() || chapter_num.is_some();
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
    match open_reader_window_with_options(&url, fullscreen) {
        Ok(msg) => println!("{msg}: {} - {chapter_label}", details.title),
        Err(e) => println!("Could not auto-launch browser ({e}). Open manually: {url}"),
    }
    println!("Reader URL: {url}");
    println!("Press Ctrl+C to stop the reader server.");

    let _ = tokio::signal::ctrl_c().await;
    handle.shutdown();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MangaStatus;

    fn stub_manga(title: &str) -> Manga {
        Manga {
            url: format!("/manga/{title}"),
            title: title.to_string(),
            thumbnail_url: None,
            author: None,
            artist: None,
            description: None,
            genres: vec![],
            status: MangaStatus::Unknown,
            memo: serde_json::json!({}),
        }
    }

    #[test]
    fn title_matcher_prefers_exact_then_prefix_and_rejects_non_matches() {
        let candidates = vec![
            stub_manga("One Punch Man"),
            stub_manga("The Making of One Piece"),
            stub_manga("One Piece Digital Colored Comics"),
            stub_manga("One Piece"),
        ];
        let best = find_best_title_match("  one   piece ", &candidates).expect("exact match");
        assert_eq!(best.title, "One Piece");

        let without_exact = vec![
            stub_manga("One Punch Man"),
            stub_manga("The Making of One Piece"),
            stub_manga("One Piece: Episode A"),
        ];
        let prefix = find_best_title_match("one piece", &without_exact).expect("prefix match");
        assert_eq!(prefix.title, "One Piece: Episode A");

        let none_matching = vec![stub_manga("One Punch Man"), stub_manga("Piece of Mind")];
        assert!(find_best_title_match("one piece", &none_matching).is_none());
    }

    #[test]
    fn go_extensions_filters_and_preserves_priority_order() {
        let mk =
            |pkg: &str, name: &str| crate::providers::keiyoushi::registry::InstalledExtension {
                package_name: pkg.to_string(),
                name: name.to_string(),
                version_code: 1,
                version_name: "1.0".to_string(),
                extension_lib: "1.6".to_string(),
                jar_path: std::path::PathBuf::from("demo.jar"),
                sha256: String::new(),
            };
        let installed = vec![
            mk("eu.kanade.tachiyomi.extension.en.slowsite", "SlowSite"),
            mk("eu.kanade.tachiyomi.extension.en.mangadex", "MangaDex"),
            mk("eu.kanade.tachiyomi.extension.id.komikcast", "KomikCast"),
        ];
        let configured = vec!["komikcast".to_string(), "MangaDex".to_string()];
        let selected = select_go_extensions(&installed, &configured);
        let names: Vec<&str> = selected.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["KomikCast", "MangaDex"]);
    }
}
