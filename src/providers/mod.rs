pub mod composite;
pub mod haruneko;
pub mod keiyoushi;

pub use composite::{
    CompositeConfig, CompositeProvider, HARUNEKO_PREFIX, ProviderKind, provider_kind_for_id,
    qualify_haruneko_id, strip_haruneko_prefix,
};

use std::future::Future;
use std::path::Path;

use crate::error::Result;
use crate::model::{Chapter, FilterItem, Manga, MangasPage, Page, SourceInfo};

/// Backend-agnostic contract for manga extension providers.
///
/// Invariant: UI (`tui/`), CLI (`cli/`), and `downloader/` depend strictly on this trait
/// and never import Keiyoushi- or JVM-specific types, enabling v2 backends such as HaruNeko
/// to plug in without refactoring upper layers.
pub trait ExtensionProvider: Send + Sync {
    fn load_extension(
        &self,
        pkg: &str,
        artifact_path: &Path,
    ) -> impl Future<Output = Result<Vec<SourceInfo>>> + Send;

    fn popular(
        &self,
        source_id: &str,
        page: u32,
    ) -> impl Future<Output = Result<MangasPage>> + Send;

    fn latest(&self, source_id: &str, page: u32)
    -> impl Future<Output = Result<MangasPage>> + Send;

    fn filters(&self, source_id: &str) -> impl Future<Output = Result<Vec<FilterItem>>> + Send;

    fn search(
        &self,
        source_id: &str,
        query: &str,
        page: u32,
        filters: &[FilterItem],
    ) -> impl Future<Output = Result<MangasPage>> + Send;

    fn manga_details(
        &self,
        source_id: &str,
        manga_url: &str,
    ) -> impl Future<Output = Result<Manga>> + Send;

    fn chapters(
        &self,
        source_id: &str,
        manga_url: &str,
    ) -> impl Future<Output = Result<Vec<Chapter>>> + Send;

    fn pages(
        &self,
        source_id: &str,
        chapter: &Chapter,
    ) -> impl Future<Output = Result<Vec<Page>>> + Send;

    fn fetch_image(
        &self,
        source_id: &str,
        page: &Page,
        dest_path: &Path,
    ) -> impl Future<Output = Result<u64>> + Send;
}
