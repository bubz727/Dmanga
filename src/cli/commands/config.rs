use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::cli::ConfigAction;
use crate::cli::ui::table::print_table;
use crate::config::AppConfig;
use crate::downloader::export::{ImageFormat, OutputFormat};
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::tui::theme::{Theme, builtin_themes, load_all_themes, starter_theme_template};
use crate::utils::fs::write_atomic;
use crate::utils::naming::sanitize_path_component;

/// Manages persistent Dmanga settings stored in `<data_dir>/config.json`.
pub async fn handle(store: &ExtensionStore, action: Option<ConfigAction>) -> Result<()> {
    let config_path = store.paths().config_json();
    let themes_dir = store.paths().themes_dir();

    match action.unwrap_or(ConfigAction::Show) {
        ConfigAction::Show => {
            let cfg = AppConfig::load(&config_path).await;
            let rows = config_rows(&cfg);
            print_table(&["Key", "Value"], &rows);
            Ok(())
        }
        ConfigAction::Get { key } => {
            let cfg = AppConfig::load(&config_path).await;
            let val = get_value(&cfg, &key)?;
            println!("{val}");
            Ok(())
        }
        ConfigAction::Set { key, value } => {
            let mut cfg = AppConfig::load(&config_path).await;
            let themes = load_all_themes(&themes_dir);
            let (canonical_key, normalized_val) = set_value(&mut cfg, &themes, &key, &value)?;
            cfg.save(&config_path).await?;
            println!("{canonical_key} = {normalized_val}");
            Ok(())
        }
        ConfigAction::Reset => {
            let cfg = AppConfig::default();
            cfg.save(&config_path).await?;
            println!(
                "Configuration reset to defaults ({}).",
                config_path.display()
            );
            Ok(())
        }
        ConfigAction::Path => {
            println!("{}", config_path.display());
            Ok(())
        }
        ConfigAction::Themes => {
            let cfg = AppConfig::load(&config_path).await;
            let builtins = builtin_themes();
            let all = load_all_themes(&themes_dir);
            let rows: Vec<Vec<String>> = all
                .iter()
                .map(|t| {
                    let kind = if builtins
                        .iter()
                        .any(|b| b.name.eq_ignore_ascii_case(&t.name))
                    {
                        "built-in"
                    } else {
                        "custom"
                    };
                    let active = if t.name.eq_ignore_ascii_case(&cfg.theme) {
                        "active"
                    } else {
                        ""
                    };
                    vec![t.name.clone(), kind.to_string(), active.to_string()]
                })
                .collect();
            print_table(&["Theme", "Source", "Status"], &rows);
            println!("\nCustom themes folder: {}", themes_dir.display());
            Ok(())
        }
        ConfigAction::NewTheme { name } => {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                bail!("theme name cannot be empty");
            }
            tokio::fs::create_dir_all(&themes_dir).await?;
            let slug = sanitize_path_component(trimmed)
                .to_ascii_lowercase()
                .replace(' ', "-");
            let file_path = themes_dir.join(format!("{slug}.json"));
            let template = starter_theme_template(trimmed);
            let bytes = serde_json::to_vec_pretty(&template)?;
            write_atomic(&file_path, &bytes).await?;
            println!("Created custom theme template: {}", file_path.display());
            println!("Edit the hex colors, then activate it with:");
            println!("  dmanga config set theme \"{trimmed}\"");
            Ok(())
        }
    }
}

fn config_rows(cfg: &AppConfig) -> Vec<Vec<String>> {
    vec![
        row("theme", cfg.theme.clone()),
        row("output-dir", cfg.output_dir.display().to_string()),
        row(
            "output-format",
            output_format_str(cfg.output_format).to_string(),
        ),
        row(
            "image-format",
            image_format_str(cfg.image_format).to_string(),
        ),
        row("page-prefix", cfg.page_prefix.clone()),
        row("page-padding", cfg.page_padding.to_string()),
        row("concurrency", cfg.concurrency.to_string()),
        row(
            "max-concurrent-chapters",
            cfg.max_concurrent_chapters.to_string(),
        ),
        row("force-redownload", cfg.force_redownload.to_string()),
        row("default-lang", cfg.default_lang.clone()),
        row(
            "auto-update-extensions",
            cfg.auto_update_extensions.to_string(),
        ),
        row("auto-update-dmanga", cfg.auto_update_dmanga.to_string()),
        row("go-extensions", format_go_extensions(&cfg.go_extensions)),
    ]
}

fn row(key: &str, value: String) -> Vec<String> {
    vec![key.to_string(), value]
}

fn normalize_key(key: &str) -> String {
    key.trim().to_ascii_lowercase().replace(['-', '_'], "")
}

fn get_value(cfg: &AppConfig, key: &str) -> Result<String> {
    match normalize_key(key).as_str() {
        "theme" => Ok(cfg.theme.clone()),
        "outputdir" => Ok(cfg.output_dir.display().to_string()),
        "outputformat" => Ok(output_format_str(cfg.output_format).to_string()),
        "imageformat" => Ok(image_format_str(cfg.image_format).to_string()),
        "pageprefix" => Ok(cfg.page_prefix.clone()),
        "pagepadding" => Ok(cfg.page_padding.to_string()),
        "concurrency" => Ok(cfg.concurrency.to_string()),
        "maxconcurrentchapters" => Ok(cfg.max_concurrent_chapters.to_string()),
        "forceredownload" => Ok(cfg.force_redownload.to_string()),
        "defaultlang" => Ok(cfg.default_lang.clone()),
        "autoupdateextensions" => Ok(cfg.auto_update_extensions.to_string()),
        "autoupdatedmanga" => Ok(cfg.auto_update_dmanga.to_string()),
        "goextensions" => Ok(format_go_extensions(&cfg.go_extensions)),
        _ => bail!("unknown config key '{key}'; run 'dmanga config show' to list valid keys"),
    }
}

fn set_value(
    cfg: &mut AppConfig,
    themes: &[Theme],
    key: &str,
    raw_value: &str,
) -> Result<(&'static str, String)> {
    let val = raw_value.trim();
    match normalize_key(key).as_str() {
        "theme" => {
            let matched = themes
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(val))
                .map(|t| t.name.clone());
            let Some(canonical) = matched else {
                let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
                bail!("unknown theme '{val}'; valid themes: {}", names.join(", "));
            };
            cfg.theme = canonical;
            Ok(("theme", cfg.theme.clone()))
        }
        "outputdir" => {
            if val.is_empty() {
                bail!("output-dir cannot be empty");
            }
            cfg.output_dir = PathBuf::from(val);
            Ok(("output-dir", cfg.output_dir.display().to_string()))
        }
        "outputformat" => {
            let parsed = match val.to_ascii_lowercase().as_str() {
                "folder" | "dir" => OutputFormat::Folder,
                "cbz" => OutputFormat::Cbz,
                "zip" => OutputFormat::Zip,
                "7z" | "sevenz" => OutputFormat::SevenZ,
                "pdf" => OutputFormat::Pdf,
                _ => {
                    bail!("invalid output-format '{val}'; valid values: folder, cbz, zip, 7z, pdf")
                }
            };
            cfg.output_format = parsed;
            Ok(("output-format", output_format_str(parsed).to_string()))
        }
        "imageformat" => {
            let parsed = match val.to_ascii_lowercase().as_str() {
                "original" | "orig" => ImageFormat::Original,
                "jpeg" | "jpg" => ImageFormat::Jpeg,
                "png" => ImageFormat::Png,
                "webp" => ImageFormat::Webp,
                _ => bail!("invalid image-format '{val}'; valid values: original, jpeg, png, webp"),
            };
            cfg.image_format = parsed;
            Ok(("image-format", image_format_str(parsed).to_string()))
        }
        "pageprefix" => {
            cfg.page_prefix = raw_value.to_string();
            Ok(("page-prefix", cfg.page_prefix.clone()))
        }
        "pagepadding" => {
            let n: usize = val.parse().map_err(|_| {
                anyhow::anyhow!("invalid page-padding '{val}'; expected integer 1..=6")
            })?;
            if !(1..=6).contains(&n) {
                bail!("page-padding must be between 1 and 6");
            }
            cfg.page_padding = n;
            Ok(("page-padding", n.to_string()))
        }
        "concurrency" => {
            let n: usize = val.parse().map_err(|_| {
                anyhow::anyhow!("invalid concurrency '{val}'; expected integer 1..=32")
            })?;
            if !(1..=32).contains(&n) {
                bail!("concurrency must be between 1 and 32");
            }
            cfg.concurrency = n;
            Ok(("concurrency", n.to_string()))
        }
        "maxconcurrentchapters" => {
            let n: usize = val.parse().map_err(|_| {
                anyhow::anyhow!("invalid max-concurrent-chapters '{val}'; expected integer 1..=8")
            })?;
            if !(1..=8).contains(&n) {
                bail!("max-concurrent-chapters must be between 1 and 8");
            }
            cfg.max_concurrent_chapters = n;
            Ok(("max-concurrent-chapters", n.to_string()))
        }
        "forceredownload" => {
            let b = parse_bool("force-redownload", val)?;
            cfg.force_redownload = b;
            Ok(("force-redownload", b.to_string()))
        }
        "defaultlang" => {
            if val.is_empty() {
                bail!("default-lang cannot be empty (e.g. all, en, ja, id)");
            }
            cfg.default_lang = val.to_ascii_lowercase();
            Ok(("default-lang", cfg.default_lang.clone()))
        }
        "autoupdateextensions" => {
            let b = parse_bool("auto-update-extensions", val)?;
            cfg.auto_update_extensions = b;
            Ok(("auto-update-extensions", b.to_string()))
        }
        "autoupdatedmanga" => {
            let b = parse_bool("auto-update-dmanga", val)?;
            cfg.auto_update_dmanga = b;
            Ok(("auto-update-dmanga", b.to_string()))
        }
        "goextensions" => {
            if val.is_empty() || val.eq_ignore_ascii_case("all") || val.eq_ignore_ascii_case("none")
            {
                cfg.go_extensions.clear();
            } else {
                cfg.go_extensions = val
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
                cfg.normalize();
            }
            Ok(("go-extensions", format_go_extensions(&cfg.go_extensions)))
        }
        _ => bail!("unknown config key '{key}'; run 'dmanga config show' to list valid keys"),
    }
}

fn format_go_extensions(list: &[String]) -> String {
    if list.is_empty() {
        "all".to_string()
    } else {
        list.join(", ")
    }
}

fn parse_bool(key: &str, val: &str) -> Result<bool> {
    match val.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => bail!("invalid {key} '{val}'; expected true or false"),
    }
}

fn output_format_str(fmt: OutputFormat) -> &'static str {
    match fmt {
        OutputFormat::Folder => "folder",
        OutputFormat::Cbz => "cbz",
        OutputFormat::Zip => "zip",
        OutputFormat::SevenZ => "7z",
        OutputFormat::Pdf => "pdf",
    }
}

fn image_format_str(fmt: ImageFormat) -> &'static str {
    match fmt {
        ImageFormat::Original => "original",
        ImageFormat::Jpeg => "jpeg",
        ImageFormat::Png => "png",
        ImageFormat::Webp => "webp",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_and_gets_values_with_flexible_key_casing() {
        let mut cfg = AppConfig::default();
        let themes = builtin_themes();

        let (k, v) = set_value(&mut cfg, &themes, "outputFormat", "cbz").expect("outputFormat");
        assert_eq!((k, v.as_str()), ("output-format", "cbz"));
        assert_eq!(get_value(&cfg, "output-format").expect("get"), "cbz");

        let (k, v) = set_value(&mut cfg, &themes, "image_format", "jpg").expect("image_format");
        assert_eq!((k, v.as_str()), ("image-format", "jpeg"));

        let (k, v) = set_value(&mut cfg, &themes, "theme", "mono").expect("theme");
        assert_eq!((k, v.as_str()), ("theme", "Mono"));

        let (k, v) =
            set_value(&mut cfg, &themes, "auto-update-extensions", "true").expect("auto ext");
        assert_eq!((k, v.as_str()), ("auto-update-extensions", "true"));
        assert!(cfg.auto_update_extensions);

        let (k, v) = set_value(&mut cfg, &themes, "autoUpdateDmanga", "on").expect("auto dmanga");
        assert_eq!((k, v.as_str()), ("auto-update-dmanga", "true"));
        assert!(cfg.auto_update_dmanga);

        assert!(set_value(&mut cfg, &themes, "concurrency", "99").is_err());
        assert!(set_value(&mut cfg, &themes, "unknown-key", "x").is_err());
    }
}
