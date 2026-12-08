use std::path::PathBuf;
use std::sync::Arc;

use crate::providers::haruneko::catalog::{
    HaruNekoCatalog, HaruNekoEnabledRegistry, discover_haruneko_catalog,
};
use crate::providers::keiyoushi::catalog::{
    CatalogSourceEntry, ExtensionEntry, ExtensionResources,
};
use crate::providers::keiyoushi::registry::InstalledExtension;
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::providers::{qualify_haruneko_id, strip_haruneko_prefix};
use crate::tui::state::BgEvent;
use crate::tui::worker::TuiWorker;

/// Loads installed Keiyoushi extensions merged with enabled HaruNeko sites.
async fn load_merged_installed(store: &ExtensionStore) -> Vec<InstalledExtension> {
    let mut installed: Vec<InstalledExtension> = store
        .load_installed()
        .await
        .map(|r| r.extensions.into_values().collect())
        .unwrap_or_default();

    if let Ok(hn_reg) =
        HaruNekoEnabledRegistry::load(&store.paths().haruneko_enabled_json()).await
    {
        for site in hn_reg.sites.into_values() {
            installed.push(InstalledExtension {
                package_name: qualify_haruneko_id(&site.id),
                name: site.title,
                version_code: 0,
                version_name: "bundled".to_string(),
                extension_lib: "haruneko".to_string(),
                jar_path: PathBuf::new(),
                sha256: String::new(),
            });
        }
    }

    installed
}

/// Appends HaruNeko static catalog entries (if available on disk) to Keiyoushi's catalog list.
async fn append_haruneko_catalog(store: &ExtensionStore, extensions: &mut Vec<ExtensionEntry>) {
    let Some(cat_path) = discover_haruneko_catalog(store.paths().root()) else {
        return;
    };
    let Ok(hn_cat) = HaruNekoCatalog::load(&cat_path).await else {
        return;
    };
    for site in hn_cat.websites {
        let pkg = qualify_haruneko_id(&site.id);
        let sources: Vec<CatalogSourceEntry> = site
            .languages()
            .into_iter()
            .map(|lang| CatalogSourceEntry {
                id: pkg.clone(),
                name: site.title.clone(),
                language: lang.to_string(),
                home_url: site.url.clone(),
            })
            .collect();
        extensions.push(ExtensionEntry {
            name: site.title,
            package_name: pkg,
            resources: ExtensionResources::default(),
            extension_lib: "haruneko".to_string(),
            version_code: "0".to_string(),
            version_name: "bundled".to_string(),
            content_warning: String::new(),
            sources,
        });
    }
}

impl TuiWorker {
    pub fn load_initial_catalog(&self, force_sync: bool) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let (catalog_res, loaded_from_cache) = if force_sync {
                let res = match store.sync().await {
                    Ok(_) => store.load_catalog().await,
                    Err(e) => Err(e),
                };
                (res, false)
            } else {
                match store.load_catalog().await {
                    Ok(index) => (Ok(index), true),
                    Err(crate::error::DmangaError::CatalogNotSynced) => {
                        let res = match store.sync().await {
                            Ok(_) => store.load_catalog().await,
                            Err(e) => Err(e),
                        };
                        (res, false)
                    }
                    Err(e) => (Err(e), false),
                }
            };
            match catalog_res {
                Ok(index) => {
                    let mut extensions = index.extension_list.extensions;
                    append_haruneko_catalog(&store, &mut extensions).await;
                    let installed = load_merged_installed(&store).await;
                    let _ = tx.send(BgEvent::CatalogLoaded {
                        extensions,
                        installed,
                    });

                    // Silently refresh the cached catalog in the background using ETag so
                    // stale GitHub release tags in `jarUrl` are kept fresh without slowing startup.
                    if loaded_from_cache
                        && let Ok(report) = store.sync().await
                        && report.updated
                        && let Ok(fresh_index) = store.load_catalog().await
                    {
                        let mut fresh_exts = fresh_index.extension_list.extensions;
                        append_haruneko_catalog(&store, &mut fresh_exts).await;
                        let fresh_installed = load_merged_installed(&store).await;
                        let _ = tx.send(BgEvent::CatalogSilentlyRefreshed {
                            extensions: fresh_exts,
                            installed: fresh_installed,
                        });
                    }
                }
                Err(e) => {
                    // Even if Keiyoushi catalog fails (e.g. offline), still surface HaruNeko if present.
                    let mut extensions = Vec::new();
                    append_haruneko_catalog(&store, &mut extensions).await;
                    if !extensions.is_empty() {
                        let installed = load_merged_installed(&store).await;
                        let _ = tx.send(BgEvent::CatalogLoaded {
                            extensions,
                            installed,
                        });
                    }
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn install_extension(&self, pkg: String) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            if strip_haruneko_prefix(&pkg).is_some() {
                let Some(cat_path) = discover_haruneko_catalog(store.paths().root()) else {
                    let _ = tx.send(BgEvent::Error(
                        "haruneko-catalog.json not found".to_string(),
                    ));
                    return;
                };
                match HaruNekoCatalog::load(&cat_path).await {
                    Ok(cat) => {
                        let Some(entry) = cat.find_by_id_or_name(&pkg) else {
                            let _ = tx.send(BgEvent::Error(format!(
                                "HaruNeko site not found: {pkg}"
                            )));
                            return;
                        };
                        let reg_path = store.paths().haruneko_enabled_json();
                        match HaruNekoEnabledRegistry::load(&reg_path).await {
                            Ok(mut reg) => {
                                let enabled = reg.enable(entry);
                                if let Err(e) = reg.save(&reg_path).await {
                                    let _ = tx.send(BgEvent::Error(e.to_string()));
                                    return;
                                }
                                let _ = tx.send(BgEvent::Status(format!(
                                    "Enabled {} [HaruNeko].",
                                    enabled.title
                                )));
                                let installed = load_merged_installed(&store).await;
                                if let Ok(index) = store.load_catalog().await {
                                    let mut extensions = index.extension_list.extensions;
                                    append_haruneko_catalog(&store, &mut extensions).await;
                                    let _ = tx.send(BgEvent::CatalogSilentlyRefreshed {
                                        extensions,
                                        installed: installed.clone(),
                                    });
                                }
                                let _ = tx.send(BgEvent::InstalledRefreshed(installed));
                            }
                            Err(e) => {
                                let _ = tx.send(BgEvent::Error(e.to_string()));
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(BgEvent::Error(e.to_string()));
                    }
                }
                return;
            }

            let _ = tx.send(BgEvent::Status(format!("Installing {pkg}...")));
            match store.install(&pkg).await {
                Ok(ext) => {
                    let _ = tx.send(BgEvent::Status(format!(
                        "Installed {} v{}.",
                        ext.name, ext.version_name
                    )));
                    let installed = load_merged_installed(&store).await;
                    if let Ok(index) = store.load_catalog().await {
                        let mut extensions = index.extension_list.extensions;
                        append_haruneko_catalog(&store, &mut extensions).await;
                        let _ = tx.send(BgEvent::CatalogSilentlyRefreshed {
                            extensions,
                            installed: installed.clone(),
                        });
                    }
                    let _ = tx.send(BgEvent::InstalledRefreshed(installed));
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn update_extensions(&self, pkg: Option<String>) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let label = pkg.as_deref().unwrap_or("all extensions");
            let _ = tx.send(BgEvent::Status(format!("Updating {label}...")));
            match store.update(pkg.as_deref()).await {
                Ok(report) => {
                    let _ = tx.send(BgEvent::Status(format!(
                        "Updated {} extension(s), {} already up-to-date.",
                        report.updated.len(),
                        report.up_to_date
                    )));
                    if let Ok(index) = store.load_catalog().await {
                        let mut extensions = index.extension_list.extensions;
                        append_haruneko_catalog(&store, &mut extensions).await;
                        let installed = load_merged_installed(&store).await;
                        let _ = tx.send(BgEvent::CatalogLoaded {
                            extensions,
                            installed,
                        });
                    }
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn remove_extension(&self, pkg: String) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            if strip_haruneko_prefix(&pkg).is_some() {
                let reg_path = store.paths().haruneko_enabled_json();
                match HaruNekoEnabledRegistry::load(&reg_path).await {
                    Ok(mut reg) => {
                        let Some(removed) = reg.disable(&pkg) else {
                            let _ = tx.send(BgEvent::Error(format!(
                                "HaruNeko site is not enabled: {pkg}"
                            )));
                            return;
                        };
                        if let Err(e) = reg.save(&reg_path).await {
                            let _ = tx.send(BgEvent::Error(e.to_string()));
                            return;
                        }
                        let _ = tx.send(BgEvent::Status(format!(
                            "Disabled {} [HaruNeko].",
                            removed.title
                        )));
                        let installed = load_merged_installed(&store).await;
                        if let Ok(index) = store.load_catalog().await {
                            let mut extensions = index.extension_list.extensions;
                            append_haruneko_catalog(&store, &mut extensions).await;
                            let _ = tx.send(BgEvent::CatalogSilentlyRefreshed {
                                extensions,
                                installed: installed.clone(),
                            });
                        }
                        let _ = tx.send(BgEvent::InstalledRefreshed(installed));
                    }
                    Err(e) => {
                        let _ = tx.send(BgEvent::Error(e.to_string()));
                    }
                }
                return;
            }

            match store.remove(&pkg).await {
                Ok(removed) => {
                    let _ = tx.send(BgEvent::Status(format!("Removed {}.", removed.name)));
                    let installed = load_merged_installed(&store).await;
                    if let Ok(index) = store.load_catalog().await {
                        let mut extensions = index.extension_list.extensions;
                        append_haruneko_catalog(&store, &mut extensions).await;
                        let _ = tx.send(BgEvent::CatalogSilentlyRefreshed {
                            extensions,
                            installed: installed.clone(),
                        });
                    }
                    let _ = tx.send(BgEvent::InstalledRefreshed(installed));
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    /// Automatically syncs and updates any outdated installed extensions in the background.
    pub fn auto_update_outdated_extensions(&self) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let Ok(report) = store.update(None).await else {
                return;
            };
            if report.updated.is_empty() {
                return;
            }
            if let Ok(index) = store.load_catalog().await {
                let mut extensions = index.extension_list.extensions;
                append_haruneko_catalog(&store, &mut extensions).await;
                let installed = load_merged_installed(&store).await;
                let _ = tx.send(BgEvent::CatalogLoaded {
                    extensions,
                    installed,
                });
            }
            let _ = tx.send(BgEvent::Status(format!(
                "Auto-updated {} extension(s).",
                report.updated.len()
            )));
        });
    }

    /// Silently checks for and installs a newer Dmanga release in the background.
    pub fn auto_update_dmanga(&self) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            if let Some(tag) = crate::cli::commands::update::try_auto_update_silent().await {
                let _ = tx.send(BgEvent::Status(format!(
                    "Auto-updated Dmanga to {tag} (restart to use new version)."
                )));
            }
        });
    }
}
