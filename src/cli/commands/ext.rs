use anyhow::{Context, Result};

use crate::cli::ExtAction;
use crate::cli::ui::spinner::Spinner;
use crate::cli::ui::table::print_table;
use crate::providers::haruneko::catalog::{
    HaruNekoCatalog, HaruNekoEnabledRegistry, discover_haruneko_catalog,
};
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::providers::{ProviderKind, qualify_haruneko_id, strip_haruneko_prefix};

pub async fn handle(store: &ExtensionStore, action: ExtAction) -> Result<()> {
    match action {
        ExtAction::Sync => {
            let spinner = Spinner::start("Syncing Keiyoushi extension catalog...");
            let report = store.sync().await?;
            spinner.finish();
            let status = if report.updated {
                "updated"
            } else {
                "already up-to-date"
            };
            println!(
                "Catalog '{}' {}: {} extensions available.",
                report.repo_name, status, report.total_extensions
            );
            if let Some(hn_path) = discover_haruneko_catalog(store.paths().root())
                && let Ok(hn_cat) = HaruNekoCatalog::load(&hn_path).await
            {
                println!(
                    "HaruNeko static catalog detected: {} website(s) available.",
                    hn_cat.websites.len()
                );
            }
            Ok(())
        }

        ExtAction::List {
            lang,
            search,
            installed,
            limit,
        } => {
            let reg = store.load_installed().await?;
            let hn_reg =
                HaruNekoEnabledRegistry::load(&store.paths().haruneko_enabled_json()).await?;
            if installed {
                if reg.extensions.is_empty() && hn_reg.sites.is_empty() {
                    println!("No extensions installed yet. Run 'dmanga ext install <name>'.");
                    return Ok(());
                }
                let mut rows: Vec<Vec<String>> = reg
                    .extensions
                    .values()
                    .map(|ext| {
                        vec![
                            truncate(&ext.name, 28),
                            ProviderKind::Keiyoushi.badge().to_string(),
                            ext.version_name.clone(),
                            ext.package_name.clone(),
                        ]
                    })
                    .collect();
                for site in hn_reg.sites.values() {
                    rows.push(vec![
                        truncate(&site.title, 28),
                        ProviderKind::HaruNeko.badge().to_string(),
                        "bundled".to_string(),
                        qualify_haruneko_id(&site.id),
                    ]);
                }
                let total = rows.len();
                rows.truncate(limit);
                print_table(&["Name", "Provider", "Version", "ID / Package"], &rows);
                println!(
                    "\nTotal active: {} ({} Keiyoushi, {} HaruNeko)",
                    total,
                    reg.extensions.len(),
                    hn_reg.sites.len()
                );
                return Ok(());
            }

            let spinner = Spinner::start("Loading extension catalogs...");
            let catalog = store.load_or_sync_catalog().await?;
            let hn_catalog = match discover_haruneko_catalog(store.paths().root()) {
                Some(path) => HaruNekoCatalog::load(&path).await.ok(),
                None => None,
            };
            spinner.finish();
            let search_lower = search.as_deref().map(str::to_ascii_lowercase);
            let lang_lower = lang.as_deref().map(str::to_ascii_lowercase);

            let mut all_rows: Vec<Vec<String>> = catalog
                .extension_list
                .extensions
                .iter()
                .filter(|ext| {
                    if let Some(ref l) = lang_lower {
                        let has_lang = ext
                            .sources
                            .iter()
                            .any(|s| s.language.eq_ignore_ascii_case(l));
                        if !has_lang {
                            return false;
                        }
                    }
                    if let Some(ref q) = search_lower {
                        let matches_name = ext.name.to_ascii_lowercase().contains(q);
                        let matches_pkg = ext.package_name.to_ascii_lowercase().contains(q);
                        if !matches_name && !matches_pkg {
                            return false;
                        }
                    }
                    true
                })
                .map(|ext| {
                    let status = match reg.extensions.get(&ext.package_name) {
                        Some(inst) if ext.version_code_num() > inst.version_code => "update",
                        Some(_) => "installed",
                        None => "available",
                    };
                    let langs = ext.languages().join(",");
                    vec![
                        truncate(&ext.name, 28),
                        ProviderKind::Keiyoushi.badge().to_string(),
                        truncate(&langs, 10),
                        status.to_string(),
                        ext.package_name.clone(),
                    ]
                })
                .collect();

            if let Some(ref hn) = hn_catalog {
                for site in &hn.websites {
                    let site_langs = site.languages();
                    if let Some(ref l) = lang_lower
                        && !site_langs.iter().any(|sl| sl.eq_ignore_ascii_case(l))
                    {
                        continue;
                    }
                    if let Some(ref q) = search_lower {
                        let qualified = qualify_haruneko_id(&site.id);
                        let matches_title = site.title.to_ascii_lowercase().contains(q);
                        let matches_id = site.id.to_ascii_lowercase().contains(q)
                            || qualified.to_ascii_lowercase().contains(q);
                        if !matches_title && !matches_id {
                            continue;
                        }
                    }
                    let status = if hn_reg.is_enabled(&site.id) {
                        "enabled"
                    } else {
                        "available"
                    };
                    all_rows.push(vec![
                        truncate(&site.title, 28),
                        ProviderKind::HaruNeko.badge().to_string(),
                        truncate(&site_langs.join(","), 10),
                        status.to_string(),
                        qualify_haruneko_id(&site.id),
                    ]);
                }
            }

            let total_matches = all_rows.len();
            all_rows.truncate(limit);
            print_table(
                &["Name", "Provider", "Langs", "Status", "ID / Package"],
                &all_rows,
            );
            println!(
                "\nShowing {} of {} matching extensions.",
                all_rows.len(),
                total_matches
            );
            Ok(())
        }

        ExtAction::Install { name } => {
            if strip_haruneko_prefix(&name).is_some() {
                return enable_haruneko_site(store, &name).await;
            }
            let spinner = Spinner::start_bar(format!("Installing extension '{name}'..."));
            match store.install(&name).await {
                Ok(ext) => {
                    spinner.finish();
                    println!(
                        "Installed {} [Keiyoushi] v{} ({}) -> {}",
                        ext.name,
                        ext.version_name,
                        ext.package_name,
                        ext.jar_path.display()
                    );
                    Ok(())
                }
                Err(keiyoushi_err) => {
                    spinner.finish();
                    if enable_haruneko_site(store, &name).await.is_ok() {
                        return Ok(());
                    }
                    Err(keiyoushi_err.into())
                }
            }
        }

        ExtAction::Update { name } => {
            let msg = match name.as_deref() {
                Some(target) => format!("Updating extension '{target}'..."),
                None => "Updating installed extensions...".to_string(),
            };
            let spinner = Spinner::start_bar(msg);
            let report = store.update(name.as_deref()).await?;
            spinner.finish();
            for ext in &report.updated {
                println!(
                    "Updated {} -> v{} ({})",
                    ext.name, ext.version_name, ext.package_name
                );
            }
            println!(
                "Update summary: {} updated, {} already up-to-date.",
                report.updated.len(),
                report.up_to_date
            );
            Ok(())
        }

        ExtAction::Remove { name } => {
            if strip_haruneko_prefix(&name).is_some() {
                return disable_haruneko_site(store, &name).await;
            }
            match store.remove(&name).await {
                Ok(removed) => {
                    println!(
                        "Removed {} [Keiyoushi] ({}).",
                        removed.name, removed.package_name
                    );
                    Ok(())
                }
                Err(keiyoushi_err) => {
                    if disable_haruneko_site(store, &name).await.is_ok() {
                        return Ok(());
                    }
                    Err(keiyoushi_err.into())
                }
            }
        }
    }
}

async fn enable_haruneko_site(store: &ExtensionStore, name: &str) -> Result<()> {
    let catalog_path = discover_haruneko_catalog(store.paths().root())
        .context("haruneko-catalog.json not found; build engines/haruneko first")?;
    let catalog = HaruNekoCatalog::load(&catalog_path).await?;
    let entry = catalog
        .find_by_id_or_name(name)
        .with_context(|| format!("HaruNeko site not found: '{name}'"))?;
    let reg_path = store.paths().haruneko_enabled_json();
    let mut reg = HaruNekoEnabledRegistry::load(&reg_path).await?;
    let enabled = reg.enable(entry);
    reg.save(&reg_path).await?;
    println!(
        "Enabled {} [HaruNeko] ({}) -> {}",
        enabled.title,
        qualify_haruneko_id(&enabled.id),
        enabled.url
    );
    Ok(())
}

async fn disable_haruneko_site(store: &ExtensionStore, name: &str) -> Result<()> {
    let reg_path = store.paths().haruneko_enabled_json();
    let mut reg = HaruNekoEnabledRegistry::load(&reg_path).await?;
    let removed = reg
        .disable(name)
        .with_context(|| format!("HaruNeko site is not enabled: '{name}'"))?;
    reg.save(&reg_path).await?;
    println!(
        "Disabled {} [HaruNeko] ({}).",
        removed.title,
        qualify_haruneko_id(&removed.id)
    );
    Ok(())
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}
