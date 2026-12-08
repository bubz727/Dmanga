use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::OnceCell;

use crate::cdp::CdpController;
use crate::config::AppPaths;
use crate::error::{DmangaError, Result};
use crate::model::{Chapter, FilterItem, Manga, MangasPage, Page, SourceInfo};
use crate::providers::ExtensionProvider;
use crate::providers::haruneko::catalog::discover_haruneko_engine;
use crate::providers::haruneko::provider::HaruNekoProvider;
use crate::providers::haruneko::proxy::EngineBundleSource;
use crate::providers::haruneko::runtime::HaruNekoRuntime;
use crate::providers::keiyoushi::provider::KeiyoushiJvmProvider;
use crate::providers::keiyoushi::{JvmSidecar, discover_runner_jar};

/// Prefix applied to HaruNeko website IDs when exposed through [`CompositeProvider`].
///
/// Keiyoushi source IDs are numeric strings (64-bit hashes), so prefixing HaruNeko IDs
/// with `haruneko:` guarantees collision-free routing across backends.
pub const HARUNEKO_PREFIX: &str = "haruneko:";

/// Identifies which extension backend owns a source or catalog entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    Keiyoushi,
    HaruNeko,
}

impl ProviderKind {
    /// Short badge label suitable for compact CLI tables and TUI lists.
    pub fn badge(self) -> &'static str {
        match self {
            Self::Keiyoushi => "Keiyoushi",
            Self::HaruNeko => "HaruNeko",
        }
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.badge())
    }
}

/// Returns the backend owning `source_id` based on the `haruneko:` prefix convention.
pub fn provider_kind_for_id(source_id: &str) -> ProviderKind {
    if strip_haruneko_prefix(source_id).is_some() {
        ProviderKind::HaruNeko
    } else {
        ProviderKind::Keiyoushi
    }
}

/// Strips a case-insensitive `haruneko:` prefix if present, returning the bare connector ID.
pub fn strip_haruneko_prefix(id: &str) -> Option<&str> {
    let trimmed = id.trim();
    if trimmed.len() >= HARUNEKO_PREFIX.len()
        && trimmed[..HARUNEKO_PREFIX.len()].eq_ignore_ascii_case(HARUNEKO_PREFIX)
    {
        Some(&trimmed[HARUNEKO_PREFIX.len()..])
    } else {
        None
    }
}

/// Ensures a HaruNeko website ID is qualified with the `haruneko:` prefix.
pub fn qualify_haruneko_id(website_id: &str) -> String {
    match strip_haruneko_prefix(website_id) {
        Some(bare) => format!("{HARUNEKO_PREFIX}{bare}"),
        None => format!("{HARUNEKO_PREFIX}{}", website_id.trim()),
    }
}

fn is_haruneko_pkg(pkg: &str) -> bool {
    let trimmed = pkg.trim();
    trimmed.eq_ignore_ascii_case("haruneko") || strip_haruneko_prefix(trimmed).is_some()
}

/// Configuration for lazily initializing backend runtimes inside [`CompositeProvider`].
#[derive(Debug, Clone)]
pub struct CompositeConfig {
    pub paths: AppPaths,
    pub runner_jar_override: Option<PathBuf>,
    pub haruneko_bundle_override: Option<PathBuf>,
    pub quiet_stderr: bool,
}

impl CompositeConfig {
    pub fn new(paths: AppPaths) -> Self {
        Self {
            paths,
            runner_jar_override: None,
            haruneko_bundle_override: None,
            quiet_stderr: true,
        }
    }
}

struct KeiyoushiSlot {
    sidecar: Arc<JvmSidecar>,
    provider: Arc<KeiyoushiJvmProvider>,
}

struct HaruNekoSlot {
    runtime: Arc<HaruNekoRuntime>,
    provider: Arc<HaruNekoProvider>,
}

/// Single backend-agnostic [`ExtensionProvider`] router over Keiyoushi (JVM) and HaruNeko (CDP).
///
/// Invariants:
/// - Both backends are lazily initialized on first use via [`OnceCell`], so Keiyoushi-only
///   sessions never spawn Chromium for HaruNeko, and HaruNeko-only sessions never spawn `java`.
/// - Both backends share a single [`CdpController`] and cookie store.
/// - Calling [`CompositeProvider::shutdown`] cleanly stops whichever runtimes were started.
pub struct CompositeProvider {
    config: CompositeConfig,
    cdp: Arc<CdpController>,
    keiyoushi: OnceCell<KeiyoushiSlot>,
    haruneko: OnceCell<HaruNekoSlot>,
}

impl CompositeProvider {
    /// Creates a new lazily-initialized [`CompositeProvider`]. Neither JVM nor Chromium is
    /// spawned until a request targets that backend.
    pub fn new(config: CompositeConfig, cdp: Arc<CdpController>) -> Self {
        Self {
            config,
            cdp,
            keiyoushi: OnceCell::new(),
            haruneko: OnceCell::new(),
        }
    }

    /// Returns the shared [`CdpController`] used by both backends.
    pub fn cdp(&self) -> &Arc<CdpController> {
        &self.cdp
    }

    /// Returns `true` if the Keiyoushi JVM sidecar has been started in this session.
    pub fn is_keiyoushi_running(&self) -> bool {
        self.keiyoushi.initialized()
    }

    /// Returns `true` if the HaruNeko CDP runtime has been started in this session.
    pub fn is_haruneko_running(&self) -> bool {
        self.haruneko.initialized()
    }

    async fn get_keiyoushi(&self) -> Result<&KeiyoushiSlot> {
        self.keiyoushi
            .get_or_try_init(|| async {
                let runner_jar = self
                    .config
                    .runner_jar_override
                    .clone()
                    .or_else(discover_runner_jar)
                    .ok_or_else(|| DmangaError::EngineUnavailable {
                        engine: "keiyoushi",
                        reason: "keiyoushi-engine.jar not found; run 'dmanga doctor' for diagnostics"
                            .to_string(),
                    })?;

                let prefs_dir = self.config.paths.prefs_dir();
                let sidecar = if self.config.quiet_stderr {
                    JvmSidecar::spawn_quiet(&runner_jar, Some(&prefs_dir), Some(Arc::clone(&self.cdp)))?
                } else {
                    JvmSidecar::spawn(&runner_jar, Some(&prefs_dir), Some(Arc::clone(&self.cdp)))?
                };
                let sidecar = Arc::new(sidecar);
                let provider = Arc::new(KeiyoushiJvmProvider::new(Arc::clone(&sidecar)));
                Ok(KeiyoushiSlot { sidecar, provider })
            })
            .await
    }

    async fn get_haruneko(&self) -> Result<&HaruNekoSlot> {
        self.haruneko
            .get_or_try_init(|| async {
                let bundle_path = self
                    .config
                    .haruneko_bundle_override
                    .clone()
                    .or_else(|| discover_haruneko_engine(self.config.paths.root()))
                    .ok_or_else(|| DmangaError::EngineUnavailable {
                        engine: "haruneko",
                        reason: "haruneko-engine.js not found; build it in engines/haruneko or set DMANGA_HARUNEKO_ENGINE"
                            .to_string(),
                    })?;

                let runtime = Arc::new(
                    HaruNekoRuntime::start(
                        Arc::clone(&self.cdp),
                        EngineBundleSource::File(bundle_path),
                    )
                    .await?,
                );
                let provider = Arc::new(HaruNekoProvider::with_cache_dir(
                    Arc::clone(&runtime),
                    self.config.paths.haruneko_cache_dir(),
                ));
                Ok(HaruNekoSlot { runtime, provider })
            })
            .await
    }

    /// Gracefully shuts down whichever backend runtimes were initialized during this session.
    pub async fn shutdown(&self) {
        if let Some(slot) = self.haruneko.get() {
            slot.runtime.shutdown().await;
        }
        if let Some(slot) = self.keiyoushi.get() {
            slot.sidecar.shutdown().await;
        }
    }
}

impl ExtensionProvider for CompositeProvider {
    async fn load_extension(&self, pkg: &str, artifact_path: &Path) -> Result<Vec<SourceInfo>> {
        if is_haruneko_pkg(pkg) {
            let slot = self.get_haruneko().await?;
            let mut sources = slot.provider.load_extension(pkg, artifact_path).await?;
            if let Some(target_id) = strip_haruneko_prefix(pkg).filter(|s| !s.is_empty()) {
                sources.retain(|s| s.id.eq_ignore_ascii_case(target_id));
            }
            for src in &mut sources {
                src.id = qualify_haruneko_id(&src.id);
            }
            return Ok(sources);
        }

        let slot = self.get_keiyoushi().await?;
        slot.provider.load_extension(pkg, artifact_path).await
    }

    async fn popular(&self, source_id: &str, page: u32) -> Result<MangasPage> {
        if let Some(bare_id) = strip_haruneko_prefix(source_id) {
            let slot = self.get_haruneko().await?;
            return slot.provider.popular(bare_id, page).await;
        }
        let slot = self.get_keiyoushi().await?;
        slot.provider.popular(source_id, page).await
    }

    async fn latest(&self, source_id: &str, page: u32) -> Result<MangasPage> {
        if let Some(bare_id) = strip_haruneko_prefix(source_id) {
            let slot = self.get_haruneko().await?;
            return slot.provider.latest(bare_id, page).await;
        }
        let slot = self.get_keiyoushi().await?;
        slot.provider.latest(source_id, page).await
    }

    async fn filters(&self, source_id: &str) -> Result<Vec<FilterItem>> {
        if let Some(bare_id) = strip_haruneko_prefix(source_id) {
            let slot = self.get_haruneko().await?;
            return slot.provider.filters(bare_id).await;
        }
        let slot = self.get_keiyoushi().await?;
        slot.provider.filters(source_id).await
    }

    async fn search(
        &self,
        source_id: &str,
        query: &str,
        page: u32,
        filters: &[FilterItem],
    ) -> Result<MangasPage> {
        if let Some(bare_id) = strip_haruneko_prefix(source_id) {
            let slot = self.get_haruneko().await?;
            return slot.provider.search(bare_id, query, page, filters).await;
        }
        let slot = self.get_keiyoushi().await?;
        slot.provider.search(source_id, query, page, filters).await
    }

    async fn manga_details(&self, source_id: &str, manga_url: &str) -> Result<Manga> {
        if let Some(bare_id) = strip_haruneko_prefix(source_id) {
            let slot = self.get_haruneko().await?;
            return slot.provider.manga_details(bare_id, manga_url).await;
        }
        let slot = self.get_keiyoushi().await?;
        slot.provider.manga_details(source_id, manga_url).await
    }

    async fn chapters(&self, source_id: &str, manga_url: &str) -> Result<Vec<Chapter>> {
        if let Some(bare_id) = strip_haruneko_prefix(source_id) {
            let slot = self.get_haruneko().await?;
            return slot.provider.chapters(bare_id, manga_url).await;
        }
        let slot = self.get_keiyoushi().await?;
        slot.provider.chapters(source_id, manga_url).await
    }

    async fn pages(&self, source_id: &str, chapter: &Chapter) -> Result<Vec<Page>> {
        if let Some(bare_id) = strip_haruneko_prefix(source_id) {
            let slot = self.get_haruneko().await?;
            return slot.provider.pages(bare_id, chapter).await;
        }
        let slot = self.get_keiyoushi().await?;
        slot.provider.pages(source_id, chapter).await
    }

    async fn fetch_image(&self, source_id: &str, page: &Page, dest_path: &Path) -> Result<u64> {
        if let Some(bare_id) = strip_haruneko_prefix(source_id) {
            let slot = self.get_haruneko().await?;
            return slot.provider.fetch_image(bare_id, page, dest_path).await;
        }
        let slot = self.get_keiyoushi().await?;
        slot.provider.fetch_image(source_id, page, dest_path).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdp::cookies::CookieStore;

    #[test]
    fn routes_source_ids_by_prefix() {
        assert_eq!(
            provider_kind_for_id("2499283573021220255"),
            ProviderKind::Keiyoushi
        );
        assert_eq!(
            provider_kind_for_id("haruneko:shueishamangaplus"),
            ProviderKind::HaruNeko
        );
        assert_eq!(
            provider_kind_for_id("HARUNEKO:weebcentral"),
            ProviderKind::HaruNeko
        );

        assert_eq!(strip_haruneko_prefix("haruneko:demo"), Some("demo"));
        assert_eq!(strip_haruneko_prefix("HARUNEKO:demo"), Some("demo"));
        assert_eq!(strip_haruneko_prefix("2499283573021220255"), None);

        assert_eq!(qualify_haruneko_id("demo"), "haruneko:demo");
        assert_eq!(qualify_haruneko_id("haruneko:demo"), "haruneko:demo");
        assert_eq!(qualify_haruneko_id("HARUNEKO:demo"), "haruneko:demo");

        assert!(is_haruneko_pkg("haruneko"));
        assert!(is_haruneko_pkg("haruneko:shueishamangaplus"));
        assert!(!is_haruneko_pkg("eu.kanade.tachiyomi.extension.all.mangadex"));
    }

    #[tokio::test]
    async fn lazy_provider_does_not_spawn_unused_backends_on_shutdown() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(tmp.path().to_path_buf());
        let cookies = Arc::new(CookieStore::load(&paths.cookies_dir()).await.unwrap());
        let cdp = Arc::new(CdpController::new(tmp.path().join("profile"), cookies));

        let composite = CompositeProvider::new(CompositeConfig::new(paths), cdp);
        assert!(!composite.is_keiyoushi_running());
        assert!(!composite.is_haruneko_running());

        composite.shutdown().await;
        assert!(!composite.is_keiyoushi_running());
        assert!(!composite.is_haruneko_running());
    }
}
