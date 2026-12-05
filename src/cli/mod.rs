mod doctor;
mod ext;
mod manga;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::repo::ExtensionStore;
use crate::repo::paths::AppPaths;

/// Dmanga v2 command-line interface.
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

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Manage Keiyoushi extensions (sync, list, install, update, remove).
    Ext {
        #[command(subcommand)]
        action: ExtAction,
    },

    /// Search manga using an extension by name or package ID.
    Search {
        /// Search query string.
        query: String,

        /// Extension name or package ID (auto-installed if not yet cached).
        #[arg(short = 'e', long = "ext")]
        extension: String,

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
        Command::Ext { action } => ext::handle(&store, action).await,
        Command::Search {
            query,
            extension,
            lang,
            page,
        } => {
            manga::handle_search(
                &store,
                cli.runner_jar.as_deref(),
                &extension,
                &query,
                lang.as_deref(),
                page,
            )
            .await
        }
        Command::Info { url, lang } => {
            manga::handle_info(&store, cli.runner_jar.as_deref(), &url, lang.as_deref()).await
        }
        Command::Doctor => doctor::handle(&store, cli.runner_jar.as_deref()).await,
    }
}
