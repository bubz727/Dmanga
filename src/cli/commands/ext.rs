use anyhow::Result;

use crate::cli::ExtAction;
use crate::cli::ui::spinner::Spinner;
use crate::cli::ui::table::print_table;
use crate::providers::keiyoushi::store::ExtensionStore;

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
            Ok(())
        }

        ExtAction::List {
            lang,
            search,
            installed,
            limit,
        } => {
            let reg = store.load_installed().await?;
            if installed {
                if reg.extensions.is_empty() {
                    println!("No extensions installed yet. Run 'dmanga ext install <name>'.");
                    return Ok(());
                }
                let rows: Vec<Vec<String>> = reg
                    .extensions
                    .values()
                    .take(limit)
                    .map(|ext| {
                        vec![
                            truncate(&ext.name, 28),
                            ext.version_name.clone(),
                            ext.extension_lib.clone(),
                            ext.package_name.clone(),
                        ]
                    })
                    .collect();
                print_table(&["Name", "Version", "Lib", "Package"], &rows);
                println!("\nTotal installed: {}", reg.extensions.len());
                return Ok(());
            }

            let spinner = Spinner::start("Loading extension catalog...");
            let catalog = store.load_or_sync_catalog().await?;
            spinner.finish();
            let search_lower = search.as_deref().map(str::to_ascii_lowercase);
            let lang_lower = lang.as_deref().map(str::to_ascii_lowercase);

            let filtered: Vec<_> = catalog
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
                .collect();

            let rows: Vec<Vec<String>> = filtered
                .iter()
                .take(limit)
                .map(|ext| {
                    let status = match reg.extensions.get(&ext.package_name) {
                        Some(inst) if ext.version_code_num() > inst.version_code => "update",
                        Some(_) => "installed",
                        None => "available",
                    };
                    let langs = ext.languages().join(",");
                    vec![
                        truncate(&ext.name, 28),
                        ext.version_name.clone(),
                        truncate(&langs, 12),
                        status.to_string(),
                        ext.package_name.clone(),
                    ]
                })
                .collect();
            print_table(&["Name", "Version", "Langs", "Status", "Package"], &rows);
            println!(
                "\nShowing {} of {} matching extensions.",
                filtered.len().min(limit),
                filtered.len()
            );
            Ok(())
        }

        ExtAction::Install { name } => {
            let spinner = Spinner::start_bar(format!("Installing extension '{name}'..."));
            let ext = store.install(&name).await?;
            spinner.finish();
            println!(
                "Installed {} v{} ({}) -> {}",
                ext.name,
                ext.version_name,
                ext.package_name,
                ext.jar_path.display()
            );
            Ok(())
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
            let removed = store.remove(&name).await?;
            println!("Removed {} ({}).", removed.name, removed.package_name);
            Ok(())
        }
    }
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
