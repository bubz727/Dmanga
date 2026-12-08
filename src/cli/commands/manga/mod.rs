pub mod browse;
pub mod download;
pub mod info;
pub mod read;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use url::Url;

use crate::cdp::CdpController;
use crate::cdp::cookies::CookieStore;
use crate::model::{Chapter, Manga, MangaStatus, SourceInfo};
use crate::providers::haruneko::catalog::{
    HaruNekoCatalog, HaruNekoEnabledRegistry, discover_haruneko_catalog,
};
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::providers::{
    CompositeConfig, CompositeProvider, ExtensionProvider, ProviderKind, provider_kind_for_id,
    qualify_haruneko_id, strip_haruneko_prefix,
};

/// Backend-agnostic handle to an extension or connector ready to be loaded via [`CompositeProvider`].
#[derive(Debug, Clone)]
pub(super) struct ResolvedExtension {
    pub pkg: String,
    pub name: String,
    pub artifact_path: PathBuf,
}

pub(super) async fn create_composite_provider(
    store: &ExtensionStore,
    runner_override: Option<&Path>,
) -> Result<(Arc<CompositeProvider>, Arc<CookieStore>)> {
    store.paths().ensure_dirs().await?;
    let cookies = Arc::new(CookieStore::load(&store.paths().cookies_dir()).await?);
    let cdp = Arc::new(CdpController::new(
        store.paths().root().join("browser-profile"),
        Arc::clone(&cookies),
    ));

    let mut config = CompositeConfig::new(store.paths().clone());
    config.runner_jar_override = runner_override.map(Path::to_path_buf);
    config.quiet_stderr = true;

    Ok((Arc::new(CompositeProvider::new(config, cdp)), cookies))
}

/// Resolves an extension for `raw_url`, honoring an optional `-e / --ext` override:
/// - `None`: checks Keiyoushi first, then falls back to HaruNeko by URL host.
/// - `Some("haruneko" | "haru")`: auto-detects the matching connector from HaruNeko's catalog by URL host.
/// - `Some("keiyoushi" | "kei")`: auto-detects from Keiyoushi's catalog by URL host only.
/// - `Some(other)`: resolves an explicit extension name or ID (e.g. `mangadex`, `haruneko:comicdays`).
pub(super) async fn resolve_extension_for_url_with_override(
    store: &ExtensionStore,
    raw_url: &str,
    ext_override: Option<&str>,
) -> Result<ResolvedExtension> {
    match ext_override.map(str::trim).filter(|s| !s.is_empty()) {
        None => resolve_extension_for_url(store, raw_url).await,
        Some(ext) if ext.eq_ignore_ascii_case("haruneko") || ext.eq_ignore_ascii_case("haru") => {
            let catalog_path = discover_haruneko_catalog(store.paths().root())
                .context("haruneko-catalog.json not found; build engines/haruneko first")?;
            let catalog = HaruNekoCatalog::load(&catalog_path).await?;
            let matches = catalog.find_by_url(raw_url)?;
            let entry = matches
                .first()
                .with_context(|| format!("no HaruNeko website matches URL '{raw_url}'"))?;
            Ok(ResolvedExtension {
                pkg: qualify_haruneko_id(&entry.id),
                name: entry.title.clone(),
                artifact_path: PathBuf::new(),
            })
        }
        Some(ext) if ext.eq_ignore_ascii_case("keiyoushi") || ext.eq_ignore_ascii_case("kei") => {
            let installed = store.ensure_installed_for_url(raw_url).await?;
            Ok(ResolvedExtension {
                pkg: installed.package_name,
                name: installed.name,
                artifact_path: installed.jar_path,
            })
        }
        Some(ext) => resolve_extension_by_name(store, ext).await,
    }
}

/// Resolves an extension for `raw_url`: checks Keiyoushi first, then falls back to HaruNeko's
/// static catalog when no Keiyoushi extension matches the URL host.
pub(super) async fn resolve_extension_for_url(
    store: &ExtensionStore,
    raw_url: &str,
) -> Result<ResolvedExtension> {
    match store.ensure_installed_for_url(raw_url).await {
        Ok(installed) => Ok(ResolvedExtension {
            pkg: installed.package_name,
            name: installed.name,
            artifact_path: installed.jar_path,
        }),
        Err(keiyoushi_err) => {
            if let Some(catalog_path) = discover_haruneko_catalog(store.paths().root())
                && let Ok(catalog) = HaruNekoCatalog::load(&catalog_path).await
                && let Ok(matches) = catalog.find_by_url(raw_url)
                && let Some(entry) = matches.first()
            {
                return Ok(ResolvedExtension {
                    pkg: qualify_haruneko_id(&entry.id),
                    name: entry.title.clone(),
                    artifact_path: PathBuf::new(),
                });
            }
            Err(keiyoushi_err.into())
        }
    }
}

/// Resolves an extension by name or package ID across Keiyoushi and HaruNeko.
///
/// Prefixing with `haruneko:` targets HaruNeko directly; otherwise Keiyoushi is tried first
/// and HaruNeko's static catalog is consulted as a fallback.
pub(super) async fn resolve_extension_by_name(
    store: &ExtensionStore,
    ext_name: &str,
) -> Result<ResolvedExtension> {
    if strip_haruneko_prefix(ext_name).is_some() {
        let catalog_path = discover_haruneko_catalog(store.paths().root())
            .context("haruneko-catalog.json not found; build engines/haruneko first")?;
        let catalog = HaruNekoCatalog::load(&catalog_path).await?;
        let entry = catalog
            .find_by_id_or_name(ext_name)
            .with_context(|| format!("HaruNeko site not found: '{ext_name}'"))?;
        return Ok(ResolvedExtension {
            pkg: qualify_haruneko_id(&entry.id),
            name: entry.title.clone(),
            artifact_path: PathBuf::new(),
        });
    }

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
        return Ok(ResolvedExtension {
            pkg: existing.package_name.clone(),
            name: existing.name.clone(),
            artifact_path: existing.jar_path.clone(),
        });
    }

    match store.install(ext_name).await {
        Ok(installed) => Ok(ResolvedExtension {
            pkg: installed.package_name,
            name: installed.name,
            artifact_path: installed.jar_path,
        }),
        Err(keiyoushi_err) => {
            if let Some(catalog_path) = discover_haruneko_catalog(store.paths().root())
                && let Ok(catalog) = HaruNekoCatalog::load(&catalog_path).await
                && let Some(entry) = catalog.find_by_id_or_name(ext_name)
            {
                return Ok(ResolvedExtension {
                    pkg: qualify_haruneko_id(&entry.id),
                    name: entry.title.clone(),
                    artifact_path: PathBuf::new(),
                });
            }
            Err(keiyoushi_err.into())
        }
    }
}

/// Lists all locally active extensions (installed Keiyoushi `.jar`s + enabled HaruNeko sites).
pub(super) async fn list_active_extensions(store: &ExtensionStore) -> Result<Vec<ResolvedExtension>> {
    let mut list = Vec::new();
    let reg = store.load_installed().await?;
    for ext in reg.extensions.into_values() {
        list.push(ResolvedExtension {
            pkg: ext.package_name,
            name: ext.name,
            artifact_path: ext.jar_path,
        });
    }

    if let Ok(hn_reg) =
        HaruNekoEnabledRegistry::load(&store.paths().haruneko_enabled_json()).await
    {
        for site in hn_reg.sites.into_values() {
            list.push(ResolvedExtension {
                pkg: qualify_haruneko_id(&site.id),
                name: site.title,
                artifact_path: PathBuf::new(),
            });
        }
    }

    list.sort_by_key(|a| a.name.to_lowercase());
    Ok(list)
}

pub(super) fn pick_source<'a>(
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

/// Attempts to fetch manga details using the standard relative URL first (for Keiyoushi),
/// or the full URL directly (for HaruNeko's `getMangaFromUrl`), then falls back to the trimmed
/// series path (e.g. `/title/<slug>`) and bare ID (`<slug>`).
pub(super) async fn resolve_manga_details<P: ExtensionProvider>(
    provider: &P,
    source_id: &str,
    raw_url: &str,
) -> Result<(String, Manga)> {
    if provider_kind_for_id(source_id) == ProviderKind::HaruNeko {
        let details = provider.manga_details(source_id, raw_url).await?;
        let resolved_id = details.url.clone();
        return Ok((resolved_id, details));
    }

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
pub(super) fn extract_relative_url(raw_url: &str) -> Result<String> {
    let parsed = Url::parse(raw_url).with_context(|| format!("invalid URL: {raw_url}"))?;
    let mut rel = parsed.path().to_string();
    if let Some(q) = parsed.query() {
        rel.push('?');
        rel.push_str(q);
    }
    Ok(rel)
}

/// Checks whether `raw_url` matches a specific chapter inside `chapters` by comparing
/// normalized relative paths first, then falling back to matching the chapter ID/slug segment
/// (handling extensions like MangaFire or MangaDex whose `SChapter.url` uses `/ajax/read/chapter/<id>`
/// or bare `<id>` instead of the browser URL path).
pub(super) fn find_matching_chapter_index(chapters: &[Chapter], raw_url: &str) -> Option<usize> {
    let target_rel = extract_relative_url(raw_url).ok()?;
    let target_norm = normalize_rel_path(&target_rel);
    if target_norm.is_empty() {
        return None;
    }

    // 1. Exact normalized relative path match.
    if let Some(pos) = chapters
        .iter()
        .position(|ch| normalize_rel_path(&chapter_rel_path(&ch.url)) == target_norm)
    {
        return Some(pos);
    }

    // 2. Chapter ID / suffix segment match when the URL explicitly contains a chapter segment
    //    (e.g. `/title/<slug>/chapter/<id>` or `/chapter/<id>`).
    let chapter_token = extract_chapter_token(raw_url)?;
    chapters.iter().position(|ch| {
        let lower = ch.url.to_ascii_lowercase();
        lower == chapter_token
            || lower
                .split(['/', '?', '&', '=', '#'])
                .any(|part| !part.is_empty() && part == chapter_token)
    })
}

fn chapter_rel_path(url: &str) -> String {
    Url::parse(url)
        .ok()
        .map(|u| {
            let mut r = u.path().to_string();
            if let Some(q) = u.query() {
                r.push('?');
                r.push_str(q);
            }
            r
        })
        .unwrap_or_else(|| url.to_string())
}

/// Extracts the chapter identifier token from URLs like `.../chapter/z54jn56`, `.../ch/12`,
/// `.../episode/99`, or `.../manga/<slug>/chapter-1000`.
pub(super) fn extract_chapter_token(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    let segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    if segments.len() >= 2 {
        let prev = segments[segments.len() - 2].to_ascii_lowercase();
        if matches!(
            prev.as_str(),
            "chapter" | "chapters" | "ch" | "ep" | "episode" | "read" | "viewer"
        ) {
            return Some(segments[segments.len() - 1].to_ascii_lowercase());
        }
    }
    None
}

/// Fallback for direct standalone chapter URLs (e.g. `https://mangadex.org/chapter/<uuid>`)
/// when `manga_details` fails because the URL points directly to a chapter instead of a series page.
pub(super) async fn resolve_direct_chapter<P: ExtensionProvider>(
    provider: &P,
    source: &SourceInfo,
    raw_url: &str,
) -> Result<(Manga, Chapter)> {
    let rel = extract_relative_url(raw_url)?;
    let slug = last_url_segment(raw_url).unwrap_or_else(|| "chapter".to_string());
    let chapter_num = parse_number_from_slug(&slug).unwrap_or(-1.0);
    let chapter_name = humanize_slug(&slug);

    let mut candidates = vec![rel.clone()];
    let trimmed = rel.trim_end_matches('/').to_string();
    if !trimmed.is_empty() && !candidates.contains(&trimmed) {
        candidates.push(trimmed);
    }

    let mut last_err = None;
    for candidate_url in candidates {
        let chapter = Chapter {
            url: candidate_url,
            name: chapter_name.clone(),
            number: chapter_num,
            date_upload: 0,
            scanlator: None,
            memo: serde_json::Value::Null,
        };
        match provider.pages(&source.id, &chapter).await {
            Ok(pages) if !pages.is_empty() => {
                let manga = Manga {
                    url: chapter.url.clone(),
                    title: format!("{} - {}", source.name, chapter_name),
                    author: None,
                    artist: None,
                    description: None,
                    genres: Vec::new(),
                    status: MangaStatus::Unknown,
                    thumbnail_url: None,
                    memo: serde_json::Value::Null,
                };
                return Ok((manga, chapter));
            }
            Ok(_) => {
                last_err = Some(anyhow::anyhow!("direct chapter URL returned 0 pages"));
            }
            Err(e) => {
                last_err = Some(anyhow::Error::from(e));
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("could not resolve chapter URL: {raw_url}")))
}

fn normalize_rel_path(path: &str) -> String {
    let trimmed = path.trim();
    match trimmed.split_once('?') {
        Some((p, q)) => format!("{}?{q}", p.trim_matches('/').to_ascii_lowercase()),
        None => trimmed.trim_matches('/').to_ascii_lowercase(),
    }
}

fn last_url_segment(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    parsed
        .path_segments()?
        .rfind(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn parse_number_from_slug(slug: &str) -> Option<f32> {
    let mut buf = String::new();
    let mut seen_dot = false;
    let mut last_num: Option<f32> = None;
    for ch in slug.chars() {
        if ch.is_ascii_digit() {
            buf.push(ch);
        } else if ch == '.' && !buf.is_empty() && !seen_dot {
            seen_dot = true;
            buf.push(ch);
        } else {
            if !buf.is_empty() {
                if let Ok(n) = buf.trim_end_matches('.').parse::<f32>() {
                    last_num = Some(n);
                }
                buf.clear();
                seen_dot = false;
            }
        }
    }
    if !buf.is_empty()
        && let Ok(n) = buf.trim_end_matches('.').parse::<f32>()
    {
        last_num = Some(n);
    }
    last_num
}

fn humanize_slug(slug: &str) -> String {
    let replaced = slug.replace(['-', '_'], " ");
    let trimmed = replaced.trim();
    if trimmed.is_empty() {
        "Chapter".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_chapter_by_normalized_relative_url() {
        let chapters = vec![
            Chapter {
                url: "/manga/one-piece/chapter-1000/".into(),
                name: "Chapter 1000".into(),
                number: 1000.0,
                date_upload: 0,
                scanlator: None,
                memo: serde_json::Value::Null,
            },
            Chapter {
                url: "https://example.com/chapter/abc-123".into(),
                name: "Chapter 1001".into(),
                number: 1001.0,
                date_upload: 0,
                scanlator: None,
                memo: serde_json::Value::Null,
            },
            Chapter {
                url: "/ajax/read/chapter/z54jn56".into(),
                name: "Ch. 12".into(),
                number: 12.0,
                date_upload: 0,
                scanlator: None,
                memo: serde_json::Value::Null,
            },
        ];

        assert_eq!(
            find_matching_chapter_index(
                &chapters,
                "https://voratoon.co/manga/one-piece/chapter-1000"
            ),
            Some(0)
        );
        assert_eq!(
            find_matching_chapter_index(&chapters, "https://example.com/chapter/abc-123/"),
            Some(1)
        );
        assert_eq!(
            find_matching_chapter_index(
                &chapters,
                "https://mangafire.to/title/17rzm-demo/chapter/z54jn56"
            ),
            Some(2)
        );
        assert_eq!(
            find_matching_chapter_index(&chapters, "https://voratoon.co/manga/one-piece"),
            None
        );
    }

    #[test]
    fn extracts_chapter_number_from_slug() {
        assert_eq!(parse_number_from_slug("chapter-14.5"), Some(14.5));
        assert_eq!(parse_number_from_slug("ch-1000"), Some(1000.0));
        assert_eq!(parse_number_from_slug("abc-def"), None);
    }
}
