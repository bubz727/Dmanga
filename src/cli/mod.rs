pub(crate) mod commands;
mod ui;

use std::path::PathBuf;

use anyhow::Result;
use clap::builder::styling::{AnsiColor, Effects, Styles};
use clap::{ColorChoice, CommandFactory, FromArgMatches, Parser, Subcommand};

use crate::config::AppPaths;
use crate::providers::keiyoushi::store::ExtensionStore;

const ROOT_HELP_TEMPLATE: &str = "{all-args}{after-help}";
const SUBCOMMAND_HELP_TEMPLATE: &str = "{about-with-newline}\n{all-args}{after-help}";

const ROOT_AFTER_HELP: &str = "\
Examples:
  dmanga                                 Launch the interactive TUI
  dmanga ext sync                        Sync the Keiyoushi extension catalog
  dmanga ext install mangadex            Install an extension by name or package ID
  dmanga search \"one piece\"              Search across all installed extensions
  dmanga info <url>                      Show manga details and chapter preview
  dmanga download <url> --latest 5       Download the latest 5 chapters
  dmanga read <url> --chapter 1          Open chapter 1 in the built-in reader
  dmanga go \"one piece\" --chapter 101    Search by title and open directly in fullscreen
  dmanga config show                     Inspect saved configuration settings
  dmanga update --check                  Check for a newer Dmanga release
  dmanga doctor                          Check JRE, sidecar, catalog, and browser health

Run 'dmanga <command> --help' for more details on a specific command.";

const EXT_AFTER_HELP: &str = "\
Examples:
  dmanga ext sync
  dmanga ext list --installed
  dmanga ext list --lang en --search mangadex
  dmanga ext install mangadex
  dmanga ext install haruneko:shueishamangaplus
  dmanga ext update
  dmanga ext remove mangadex";

const BROWSE_AFTER_HELP: &str = "\
Examples:
  dmanga browse -e mangadex
  dmanga browse -e haruneko:shueishamangaplus
  dmanga browse -e mangadex --latest -l en -p 2";

const SEARCH_AFTER_HELP: &str = "\
Examples:
  dmanga search \"frieren\"
  dmanga search \"frieren\" -e mangadex -l en";

const INFO_AFTER_HELP: &str = "\
Examples:
  dmanga info https://mangadex.org/title/...
  dmanga info https://mangadex.org/title/... -l id
  dmanga info https://mangaplus.shueisha.co.jp/titles/100020 -e haruneko:shueishamangaplus";

const DOWNLOAD_AFTER_HELP: &str = "\
Examples:
  dmanga download <url> --range 1-10
  dmanga download <url> --range \"1-5,10,14.5\" -o ./library
  dmanga download <url> --latest 3 -c 8
  dmanga download <url> --latest 1 -e haruneko:comicdays
  dmanga download <url> --latest 1 --via-provider --force";

const READ_AFTER_HELP: &str = "\
Examples:
  dmanga read <url>
  dmanga read <url> --chapter 12 -l en
  dmanga read <url> --chapter 1 -e haruneko:shueishamangaplus
  dmanga read <url> --chapter 1 -o ./downloads";

const GO_AFTER_HELP: &str = "\
Examples:
  dmanga go \"one piece\" --chapter 101
  dmanga go \"frieren\" -c 1 -e mangadex -l en
  dmanga go \"chainsaw man\"

Tip: Restrict and prioritize searched extensions with:
  dmanga config set go-extensions mangadex,comix";

const AUTH_AFTER_HELP: &str = "\
Examples:
  dmanga auth https://example.com
  dmanga auth --list
  dmanga auth --clear example.com
  dmanga auth --clear all";

const CONFIG_AFTER_HELP: &str = "\
Examples:
  dmanga config show
  dmanga config get output-format
  dmanga config set output-format cbz
  dmanga config set theme mono
  dmanga config set go-extensions mangadex,komikcast
  dmanga config themes
  dmanga config new-theme \"My Theme\"
  dmanga config reset
  dmanga config path";

const UPDATE_AFTER_HELP: &str = "\
Examples:
  dmanga update --check
  dmanga update
  dmanga update --pre";

const UNINSTALL_AFTER_HELP: &str = "\
Examples:
  dmanga uninstall
  dmanga uninstall --purge
  dmanga uninstall --purge --yes";

/// Dmanga command-line interface.
#[derive(Debug, Parser)]
#[command(
    name = "dmanga",
    version,
    about = "",
    long_about = None,
    after_help = ROOT_AFTER_HELP,
    color = ColorChoice::Auto,
    styles = cli_styles(),
    propagate_version = false,
)]
pub struct Cli {
    /// Override path to dmanga-runner.jar
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        help_heading = "Global Options"
    )]
    pub runner_jar: Option<PathBuf>,

    /// Output directory override for the interactive TUI (defaults to saved config)
    #[arg(short = 'o', long, value_name = "DIR")]
    pub output: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Manage Keiyoushi & HaruNeko extensions (sync, list, install, update, remove)
    #[command(after_help = EXT_AFTER_HELP)]
    Ext {
        #[command(subcommand)]
        action: ExtAction,
    },

    /// Browse popular or latest manga from an extension
    #[command(after_help = BROWSE_AFTER_HELP)]
    Browse {
        /// Extension name or package ID (auto-installed if missing)
        #[arg(short = 'e', long = "ext", value_name = "EXT")]
        extension: String,

        /// Show latest updates instead of popular manga
        #[arg(long)]
        latest: bool,

        /// Preferred source language code (e.g. en, ja, id)
        #[arg(short = 'l', long, value_name = "LANG")]
        lang: Option<String>,

        /// Result page number (1-indexed)
        #[arg(short = 'p', long, default_value_t = 1, value_name = "N")]
        page: u32,
    },

    /// Search manga in one extension or across all installed extensions
    #[command(
        long_about = "Search manga using a specific extension (-e) or run a global search across all installed extensions when -e is omitted.",
        after_help = SEARCH_AFTER_HELP
    )]
    Search {
        /// Search query string
        #[arg(value_name = "QUERY")]
        query: String,

        /// Extension name or package ID (omit to search all installed extensions)
        #[arg(short = 'e', long = "ext", value_name = "EXT")]
        extension: Option<String>,

        /// Preferred source language code (e.g. en, ja, id)
        #[arg(short = 'l', long, value_name = "LANG")]
        lang: Option<String>,

        /// Result page number (1-indexed)
        #[arg(short = 'p', long, default_value_t = 1, value_name = "N")]
        page: u32,
    },

    /// Display manga metadata and chapter preview from a URL
    #[command(after_help = INFO_AFTER_HELP)]
    Info {
        /// Direct manga URL (extension is auto-detected from homeUrl)
        #[arg(value_name = "URL")]
        url: String,

        /// Explicit extension or backend override (e.g. mangadex, haruneko:comicdays)
        #[arg(short = 'e', long = "ext", value_name = "EXT")]
        extension: Option<String>,

        /// Preferred source language code when an extension exposes multiple languages
        #[arg(short = 'l', long, value_name = "LANG")]
        lang: Option<String>,
    },

    /// Download chapters from a manga URL
    #[command(
        long_about = "Download chapters from a manga URL with optional chapter range or latest-N filtering.",
        after_help = DOWNLOAD_AFTER_HELP
    )]
    Download {
        /// Direct manga URL (extension is auto-detected from homeUrl)
        #[arg(value_name = "URL")]
        url: String,

        /// Explicit extension or backend override (e.g. mangadex, haruneko:comicdays)
        #[arg(short = 'e', long = "ext", value_name = "EXT")]
        extension: Option<String>,

        /// Chapter range expression (e.g. "1-10,14.5,20-25")
        #[arg(short = 'r', long, value_name = "EXPR")]
        range: Option<String>,

        /// Download only the latest N chapters
        #[arg(long, value_name = "N")]
        latest: Option<usize>,

        /// Concurrent image download workers (1..=32)
        #[arg(short = 'c', long, default_value_t = 10, value_name = "N")]
        concurrency: usize,

        /// Output root directory
        #[arg(short = 'o', long, default_value = "downloads", value_name = "DIR")]
        output: PathBuf,

        /// Preferred source language code when an extension exposes multiple languages
        #[arg(short = 'l', long, value_name = "LANG")]
        lang: Option<String>,

        /// Re-download existing pages instead of resuming/skipping
        #[arg(long)]
        force: bool,

        /// Route all image requests through the extension provider (for descrambled images)
        #[arg(long)]
        via_provider: bool,
    },

    /// Open a manga chapter in the built-in standalone reader
    #[command(after_help = READ_AFTER_HELP)]
    Read {
        /// Direct manga URL (extension is auto-detected from homeUrl)
        #[arg(value_name = "URL")]
        url: String,

        /// Explicit extension or backend override (e.g. mangadex, haruneko:shueishamangaplus)
        #[arg(short = 'e', long = "ext", value_name = "EXT")]
        extension: Option<String>,

        /// Chapter number to open (defaults to the first/oldest chapter)
        #[arg(short = 'c', long, value_name = "NUM")]
        chapter: Option<f32>,

        /// Preferred source language code when an extension exposes multiple languages
        #[arg(short = 'l', long, value_name = "LANG")]
        lang: Option<String>,

        /// Local downloads directory to serve already-downloaded chapters from disk
        #[arg(short = 'o', long, value_name = "DIR")]
        output: Option<PathBuf>,
    },

    /// Quickly find a manga by title and open a chapter directly in fullscreen
    #[command(after_help = GO_AFTER_HELP)]
    Go {
        /// Manga title query (matches titles containing this exact phrase)
        #[arg(value_name = "QUERY")]
        query: String,

        /// Chapter number to open (defaults to the first chapter)
        #[arg(short = 'c', long, value_name = "NUM")]
        chapter: Option<f32>,

        /// Extension name or package ID (omit to use configured go-extensions or all installed)
        #[arg(short = 'e', long = "ext", value_name = "EXT")]
        extension: Option<String>,

        /// Preferred source language code (e.g. en, ja, id)
        #[arg(short = 'l', long, value_name = "LANG")]
        lang: Option<String>,

        /// Local downloads directory override (defaults to saved config)
        #[arg(short = 'o', long, value_name = "DIR")]
        output: Option<PathBuf>,
    },

    /// Log in to a site, verify Cloudflare, or manage saved session cookies
    #[command(after_help = AUTH_AFTER_HELP)]
    Auth {
        /// Target website URL to log in or verify (e.g. https://example.com)
        #[arg(value_name = "URL")]
        url: Option<String>,

        /// List saved domains and cookie names
        #[arg(long)]
        list: bool,

        /// Clear saved cookies for a domain (or "all" to clear everything)
        #[arg(long, value_name = "DOMAIN")]
        clear: Option<String>,
    },

    /// View or modify persistent Dmanga settings (config.json)
    #[command(after_help = CONFIG_AFTER_HELP)]
    Config {
        #[command(subcommand)]
        action: Option<ConfigAction>,
    },

    /// Check for or install the latest Dmanga release
    #[command(after_help = UPDATE_AFTER_HELP)]
    Update {
        /// Check for updates without downloading or installing
        #[arg(long)]
        check: bool,

        /// Include pre-release versions (e.g. alpha, beta, rc)
        #[arg(long)]
        pre: bool,

        /// Reinstall even if already on the latest version
        #[arg(long)]
        force: bool,
    },

    /// Uninstall Dmanga from this system
    #[command(after_help = UNINSTALL_AFTER_HELP)]
    Uninstall {
        /// Also remove cached extensions, config, preferences, and cookies
        #[arg(long)]
        purge: bool,

        /// Skip confirmation prompt
        #[arg(short = 'y', long)]
        yes: bool,
    },

    /// Diagnose JRE, JVM sidecar, catalog, browser, and data directory health
    Doctor,
}

#[derive(Debug, Subcommand)]
pub enum ExtAction {
    /// Synchronize the Keiyoushi extension catalog (index.json)
    Sync,

    /// List available or installed extensions
    List {
        /// Filter by language code (e.g. en, ja, id, all)
        #[arg(short = 'l', long, value_name = "LANG")]
        lang: Option<String>,

        /// Filter by case-insensitive substring in name or package ID
        #[arg(short = 's', long, value_name = "QUERY")]
        search: Option<String>,

        /// Show only locally installed extensions
        #[arg(long)]
        installed: bool,

        /// Maximum number of rows to display
        #[arg(long, default_value_t = 40, value_name = "N")]
        limit: usize,
    },

    /// Download and install an extension JAR by name or package ID
    Install {
        /// Extension display name or package ID (e.g. mangadex)
        #[arg(value_name = "NAME")]
        name: String,
    },

    /// Update one or all installed extensions to the latest catalog version
    Update {
        /// Extension name or package ID (omit to update all installed extensions)
        #[arg(value_name = "NAME")]
        name: Option<String>,
    },

    /// Remove an installed extension JAR
    Remove {
        /// Extension display name or package ID
        #[arg(value_name = "NAME")]
        name: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Display all current configuration settings
    Show,

    /// Print the value of a single configuration key
    Get {
        /// Setting key (e.g. output-format, image-format, theme, concurrency)
        #[arg(value_name = "KEY")]
        key: String,
    },

    /// Update a configuration key and save atomically to config.json
    Set {
        /// Setting key (e.g. output-format, image-format, theme, concurrency)
        #[arg(value_name = "KEY")]
        key: String,

        /// New value for the setting
        #[arg(value_name = "VALUE")]
        value: String,
    },

    /// Reset all configuration settings back to defaults
    Reset,

    /// Print the path to config.json
    Path,

    /// List built-in and custom user themes
    Themes,

    /// Generate a starter custom theme JSON file in <data_dir>/themes/
    NewTheme {
        /// Display name for the custom theme
        #[arg(value_name = "NAME")]
        name: String,
    },
}

fn cli_styles() -> Styles {
    Styles::styled()
        .header(AnsiColor::Yellow.on_default() | Effects::BOLD)
        .usage(AnsiColor::Yellow.on_default() | Effects::BOLD)
        .literal(AnsiColor::Cyan.on_default() | Effects::BOLD)
        .placeholder(AnsiColor::Cyan.on_default())
}

/// Colors `Examples:` / `Tip:` headings (bold yellow) and inline `'dmanga <command> --help'`
/// hints (bold cyan) while keeping example lines and descriptions plain white.
fn style_after_help(raw: &str) -> clap::builder::StyledStr {
    const BOLD_YELLOW: &str = "\x1b[1;33m";
    const BOLD_CYAN: &str = "\x1b[1;36m";
    const RESET: &str = "\x1b[0m";

    let mut out = String::with_capacity(raw.len() + 64);
    let mut in_tip = false;
    for (idx, line) in raw.lines().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if line == "Examples:" {
            in_tip = false;
            out.push_str(BOLD_YELLOW);
            out.push_str(line);
            out.push_str(RESET);
        } else if let Some(rest) = line.strip_prefix("Tip:") {
            in_tip = true;
            out.push_str(BOLD_YELLOW);
            out.push_str("Tip:");
            out.push_str(RESET);
            out.push_str(rest);
        } else if in_tip
            && let Some(cmd) = line.strip_prefix("  ")
            && !cmd.is_empty()
        {
            out.push_str("  ");
            out.push_str(BOLD_CYAN);
            out.push_str(cmd);
            out.push_str(RESET);
        } else if let Some((before, rest)) = line.split_once("'dmanga ")
            && let Some((cmd_body, after)) = rest.split_once('\'')
        {
            in_tip = false;
            out.push_str(before);
            out.push('\'');
            out.push_str(BOLD_CYAN);
            out.push_str("dmanga ");
            out.push_str(cmd_body);
            out.push_str(RESET);
            out.push('\'');
            out.push_str(after);
        } else {
            if line.is_empty() {
                in_tip = false;
            }
            out.push_str(line);
        }
    }
    clap::builder::StyledStr::from(out)
}

/// Applies consistent help styling and template across the root command and all nested subcommands.
fn configure_help(mut cmd: clap::Command) -> clap::Command {
    let template = if cmd.get_about().is_none_or(|a| a.to_string().is_empty()) {
        ROOT_HELP_TEMPLATE
    } else {
        SUBCOMMAND_HELP_TEMPLATE
    };
    if let Some(after) = cmd.get_after_help().map(|s| s.to_string()) {
        cmd = cmd.after_help(style_after_help(&after));
    }
    cmd.color(ColorChoice::Auto)
        .styles(cli_styles())
        .help_template(template)
        .mut_subcommands(configure_help)
}

fn parse_cli() -> Cli {
    let matches = configure_help(Cli::command()).get_matches();
    match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    }
}

/// Parses CLI arguments and executes the selected subcommand.
pub async fn run() -> Result<()> {
    commands::update::cleanup_stale_backup();
    let cli = parse_cli();
    let paths = AppPaths::resolve()?;
    let store = ExtensionStore::new(paths)?;

    match cli.command {
        None => crate::tui::run(store, cli.runner_jar.as_deref(), cli.output).await,
        Some(Command::Ext { action }) => commands::ext::handle(&store, action).await,
        Some(Command::Browse {
            extension,
            latest,
            lang,
            page,
        }) => {
            commands::manga::browse::handle_browse(
                &store,
                cli.runner_jar.as_deref(),
                &extension,
                latest,
                lang.as_deref(),
                page,
            )
            .await
        }
        Some(Command::Search {
            query,
            extension,
            lang,
            page,
        }) => {
            commands::manga::browse::handle_search(
                &store,
                cli.runner_jar.as_deref(),
                extension.as_deref(),
                &query,
                lang.as_deref(),
                page,
            )
            .await
        }
        Some(Command::Info {
            url,
            extension,
            lang,
        }) => {
            commands::manga::info::handle_info(
                &store,
                cli.runner_jar.as_deref(),
                &url,
                extension.as_deref(),
                lang.as_deref(),
            )
            .await
        }
        Some(Command::Download {
            url,
            extension,
            range,
            latest,
            concurrency,
            output,
            lang,
            force,
            via_provider,
        }) => {
            commands::manga::download::handle_download(
                &store,
                cli.runner_jar.as_deref(),
                &url,
                extension.as_deref(),
                range.as_deref(),
                latest,
                concurrency,
                &output,
                lang.as_deref(),
                force,
                via_provider,
            )
            .await
        }
        Some(Command::Read {
            url,
            extension,
            chapter,
            lang,
            output,
        }) => {
            commands::manga::read::handle_read(
                &store,
                cli.runner_jar.as_deref(),
                &url,
                extension.as_deref(),
                chapter,
                lang.as_deref(),
                output.as_deref(),
            )
            .await
        }
        Some(Command::Go {
            query,
            chapter,
            extension,
            lang,
            output,
        }) => {
            commands::manga::read::handle_go(
                &store,
                cli.runner_jar.as_deref(),
                &query,
                chapter,
                extension.as_deref(),
                lang.as_deref(),
                output.as_deref(),
            )
            .await
        }
        Some(Command::Auth { url, list, clear }) => {
            commands::auth::handle(&store, url.as_deref(), list, clear.as_deref()).await
        }
        Some(Command::Config { action }) => commands::config::handle(&store, action).await,
        Some(Command::Update { check, pre, force }) => {
            commands::update::handle(check, pre, force).await
        }
        Some(Command::Uninstall { purge, yes }) => {
            commands::uninstall::handle(store.paths(), purge, yes).await
        }
        Some(Command::Doctor) => commands::doctor::handle(&store, cli.runner_jar.as_deref()).await,
    }
}
