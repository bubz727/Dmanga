mod doctor;
mod ext;
mod manga;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::repo::ExtensionStore;
use crate::repo::paths::AppPaths;

/// Dmanga command-line interface.
#[derive(Debug, Parser)]
#[command(
    name = "dmanga",
    version,
    about = "Manga hub and downloader powered by Keiyoushi extensions"
)]
pub struct Cli {
    /// Override path to dmanga-runner.jar.
    #[arg(long, global = true)]
    pub runner_jar: Option<PathBuf>,

    /// Optional output directory override for the interactive TUI (defaults to saved config).
    #[arg(short = 'o', long)]
    pub output: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Manage Keiyoushi extensions (sync, list, install, update, remove).
    Ext {
        #[command(subcommand)]
        action: ExtAction,
    },

    /// Browse popular or latest manga from an extension.
    Browse {
        /// Extension name or package ID (auto-installed if not yet cached).
        #[arg(short = 'e', long = "ext")]
        extension: String,

        /// Browse latest updates instead of popular manga.
        #[arg(long)]
        latest: bool,

        /// Preferred source language code (e.g. en, ja, id).
        #[arg(short = 'l', long)]
        lang: Option<String>,

        /// Result page number (1-indexed).
        #[arg(short = 'p', long, default_value_t = 1)]
        page: u32,
    },

    /// Search manga using a specific extension (`-e`) or across all installed extensions when omitted.
    Search {
        /// Search query string.
        query: String,

        /// Optional extension name or package ID (omit to search all installed extensions).
        #[arg(short = 'e', long = "ext")]
        extension: Option<String>,

        /// Preferred source language code (e.g. en, ja, id).
        #[arg(short = 'l', long)]
        lang: Option<String>,

        /// Result page number (1-indexed).
        #[arg(short = 'p', long, default_value_t = 1)]
        page: u32,
    },

    /// Display rich manga metadata and chapter preview from a manga URL.
    Info {
        /// Direct manga URL (extension is auto-detected from homeUrl).
        url: String,

        /// Preferred source language code when an extension exposes multiple languages.
        #[arg(short = 'l', long)]
        lang: Option<String>,
    },

    /// Download chapters from a manga URL with optional range/latest filtering.
    Download {
        /// Direct manga URL (extension is auto-detected from homeUrl).
        url: String,

        /// Chapter range expression (e.g. "1-10,14.5,20-25").
        #[arg(short = 'r', long)]
        range: Option<String>,

        /// Download only the latest N chapters.
        #[arg(long)]
        latest: Option<usize>,

        /// Number of concurrent image workers (1..=32).
        #[arg(short = 'c', long, default_value_t = 10)]
        concurrency: usize,

        /// Output root directory.
        #[arg(short = 'o', long, default_value = "downloads")]
        output: PathBuf,

        /// Preferred source language code when an extension exposes multiple languages.
        #[arg(short = 'l', long)]
        lang: Option<String>,

        /// Re-download existing pages instead of resuming/skipping.
        #[arg(long)]
        force: bool,

        /// Force all image requests through the extension provider (needed for descrambling).
        #[arg(long)]
        via_provider: bool,
    },

    /// Open a manga chapter directly in the built-in standalone reader window.
    Read {
        /// Direct manga URL (extension is auto-detected from homeUrl).
        url: String,

        /// Chapter number to open (defaults to the first/oldest chapter).
        #[arg(short = 'c', long)]
        chapter: Option<f32>,

        /// Preferred source language code when an extension exposes multiple languages.
        #[arg(short = 'l', long)]
        lang: Option<String>,

        /// Optional local downloads directory to serve already-downloaded chapters from disk.
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
    },

    /// Open a visible browser window on a URL so the user can complete Cloudflare or site verification.
    Auth {
        /// Target website URL (e.g. https://mkissa.to).
        url: String,
    },

    /// Diagnose JRE, JVM sidecar, extension catalog, and data directory health.
    Doctor,
}

#[derive(Debug, Subcommand)]
pub enum ExtAction {
    /// Synchronize the Keiyoushi extension catalog (index.json).
    Sync,

    /// List available or installed extensions.
    List {
        /// Filter by language code (e.g. en, ja, id, all).
        #[arg(short = 'l', long)]
        lang: Option<String>,

        /// Filter by case-insensitive substring in name or package ID.
        #[arg(short = 's', long)]
        search: Option<String>,

        /// Show only locally installed extensions.
        #[arg(long)]
        installed: bool,

        /// Maximum number of rows to display.
        #[arg(long, default_value_t = 40)]
        limit: usize,
    },

    /// Download and install an extension JAR by name or package ID.
    Install {
        /// Extension display name or package ID (e.g. mangadex).
        name: String,
    },

    /// Update one or all installed extensions to the latest catalog version.
    Update {
        /// Optional extension name or package ID; omits to update all installed extensions.
        name: Option<String>,
    },

    /// Remove an installed extension JAR.
    Remove {
        /// Extension display name or package ID.
        name: String,
    },
}

/// Parses CLI arguments and executes the selected subcommand.
pub async fn run() -> Result<()> {
    let cli = Cli::parse();
    let paths = AppPaths::resolve()?;
    let store = ExtensionStore::new(paths)?;

    match cli.command {
        None => crate::tui::run(store, cli.runner_jar.as_deref(), cli.output).await,
        Some(Command::Ext { action }) => ext::handle(&store, action).await,
        Some(Command::Browse {
            extension,
            latest,
            lang,
            page,
        }) => {
            manga::handle_browse(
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
            manga::handle_search(
                &store,
                cli.runner_jar.as_deref(),
                extension.as_deref(),
                &query,
                lang.as_deref(),
                page,
            )
            .await
        }
        Some(Command::Info { url, lang }) => {
            manga::handle_info(&store, cli.runner_jar.as_deref(), &url, lang.as_deref()).await
        }
        Some(Command::Download {
            url,
            range,
            latest,
            concurrency,
            output,
            lang,
            force,
            via_provider,
        }) => {
            manga::handle_download(
                &store,
                cli.runner_jar.as_deref(),
                &url,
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
            chapter,
            lang,
            output,
        }) => {
            manga::handle_read(
                &store,
                cli.runner_jar.as_deref(),
                &url,
                chapter,
                lang.as_deref(),
                output.as_deref(),
            )
            .await
        }
        Some(Command::Auth { url }) => manga::handle_auth(&store, &url).await,
        Some(Command::Doctor) => doctor::handle(&store, cli.runner_jar.as_deref()).await,
    }
}
