use anyhow::Result;

use crate::cli::ExtAction;
use crate::repo::ExtensionStore;

pub async fn handle(store: &ExtensionStore, action: ExtAction) -> Result<()> {
    match action {
        ExtAction::Sync => {
            let report = store.sync().await?;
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
                println!("{:<24} {:<10} {:<6} PACKAGE", "NAME", "VERSION", "LIB");
                for ext in reg.extensions.values().take(limit) {
                    println!(
                        "{:<24} {:<10} {:<6} {}",
                        truncate(&ext.name, 23),
                        ext.version_name,
                        ext.extension_lib,
                        ext.package_name
                    );
                }
                println!("\nTotal installed: {}", reg.extensions.len());
                return Ok(());
            }

            let catalog = store.load_or_sync_catalog().await?;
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

            println!(
                "{:<24} {:<10} {:<10} {:<10} PACKAGE",
                "NAME", "VERSION", "LANGS", "STATUS"
            );
            for ext in filtered.iter().take(limit) {
                let status = match reg.extensions.get(&ext.package_name) {
                    Some(inst) if ext.version_code_num() > inst.version_code => "update",
                    Some(_) => "installed",
                    None => "available",
                };
                let langs = ext.languages().join(",");
                println!(
                    "{:<24} {:<10} {:<10} {:<10} {}",
                    truncate(&ext.name, 23),
                    ext.version_name,
                    truncate(&langs, 9),
                    status,
                    ext.package_name
                );
            }
            println!(
                "\nShowing {} of {} matching extensions.",
                filtered.len().min(limit),
                filtered.len()
            );
            Ok(())
        }

        ExtAction::Install { name } => {
            let ext = store.install(&name).await?;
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
            let report = store.update(name.as_deref()).await?;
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
            println!(
                "Removed {} ({}).",
                removed.name, removed.package_name
            );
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
