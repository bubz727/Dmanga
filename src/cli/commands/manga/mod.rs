pub mod browse;
pub mod download;
pub mod info;
pub mod read;

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use url::Url;

use crate::bridge::{JvmSidecar, discover_runner_jar};
use crate::cdp::CdpController;
use crate::cdp::cookies::CookieStore;
use crate::model::{Manga, SourceInfo};
use crate::provider::ExtensionProvider;
use crate::repo::ExtensionStore;
use crate::repo::registry::InstalledExtension;

pub(super) async fn spawn_sidecar(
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
    let sidecar = Arc::new(JvmSidecar::spawn_quiet(
        &runner_jar,
        Some(&store.paths().prefs_dir()),
        Some(cdp),
    )?);
    Ok((sidecar, cookies))
}

pub(super) async fn ensure_extension_by_name(
    store: &ExtensionStore,
    ext_name: &str,
) -> Result<InstalledExtension> {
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

/// Attempts to fetch manga details using the standard relative URL first, then falls back
/// to the trimmed series path (e.g. `/title/<slug>`) and finally bare ID (`<slug>`) for
/// extensions like AllManga or GigaViewer that store bare IDs in `SManga.url`.
pub(super) async fn resolve_manga_details<P: ExtensionProvider>(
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
