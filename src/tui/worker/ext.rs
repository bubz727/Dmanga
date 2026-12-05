use std::sync::Arc;

use crate::tui::state::BgEvent;
use crate::tui::worker::TuiWorker;

impl TuiWorker {
    pub fn load_initial_catalog(&self, force_sync: bool) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let catalog_res = if force_sync {
                match store.sync().await {
                    Ok(_) => store.load_catalog().await,
                    Err(e) => Err(e),
                }
            } else {
                store.load_or_sync_catalog().await
            };
            match catalog_res {
                Ok(index) => {
                    let installed = store
                        .load_installed()
                        .await
                        .map(|r| r.extensions.into_values().collect())
                        .unwrap_or_default();
                    let _ = tx.send(BgEvent::CatalogLoaded {
                        extensions: index.extension_list.extensions,
                        installed,
                    });
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn install_extension(&self, pkg: String) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(BgEvent::Status(format!("Installing {pkg}...")));
            match store.install(&pkg).await {
                Ok(ext) => {
                    let _ = tx.send(BgEvent::Status(format!(
                        "Installed {} v{}.",
                        ext.name, ext.version_name
                    )));
                    if let Ok(reg) = store.load_installed().await {
                        let _ = tx.send(BgEvent::InstalledRefreshed(
                            reg.extensions.into_values().collect(),
                        ));
                    }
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
                        let installed = store
                            .load_installed()
                            .await
                            .map(|r| r.extensions.into_values().collect())
                            .unwrap_or_default();
                        let _ = tx.send(BgEvent::CatalogLoaded {
                            extensions: index.extension_list.extensions,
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
            match store.remove(&pkg).await {
                Ok(removed) => {
                    let _ = tx.send(BgEvent::Status(format!("Removed {}.", removed.name)));
                    if let Ok(reg) = store.load_installed().await {
                        let _ = tx.send(BgEvent::InstalledRefreshed(
                            reg.extensions.into_values().collect(),
                        ));
                    }
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }
}
