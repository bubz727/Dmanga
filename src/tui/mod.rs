mod filters;
mod keys;
mod state;
pub mod theme;
mod ui;
mod worker;

use std::io::{self, Stdout};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use crate::cdp::CdpController;
use crate::cdp::cookies::CookieStore;
use crate::config::AppConfig;
use crate::downloader::Downloader;
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::providers::{CompositeConfig, CompositeProvider};
use crate::tui::state::AppState;
use crate::tui::worker::TuiWorker;

/// RAII guard ensuring raw mode and alternate screen are always restored on exit or early return.
struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    fn init() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        Ok(Self { terminal })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

/// Launches the interactive `ratatui` TUI with a warm persistent JVM sidecar.
pub async fn run(
    store: ExtensionStore,
    runner_override: Option<&Path>,
    output_override: Option<PathBuf>,
) -> Result<()> {
    store.paths().ensure_dirs().await?;
    let config_path = store.paths().config_json();
    let config = AppConfig::load(&config_path).await;
    let cookies = Arc::new(CookieStore::load(&store.paths().cookies_dir()).await?);
    let cdp = Arc::new(CdpController::new(
        store.paths().root().join("browser-profile"),
        Arc::clone(&cookies),
    ));

    let mut composite_cfg = CompositeConfig::new(store.paths().clone());
    composite_cfg.runner_jar_override = runner_override.map(Path::to_path_buf);
    composite_cfg.quiet_stderr = true;
    let provider = Arc::new(CompositeProvider::new(composite_cfg, cdp));
    let downloader = Arc::new(Downloader::new(cookies)?);
    let themes = theme::load_all_themes(&store.paths().themes_dir());
    let store = Arc::new(store);

    let (tx, mut rx) = mpsc::unbounded_channel();
    let worker = TuiWorker::new(
        store,
        Arc::clone(&provider),
        downloader,
        tx,
        config.max_concurrent_chapters,
    );
    worker.load_initial_catalog(false);
    if config.auto_update_extensions {
        worker.auto_update_outdated_extensions();
    }
    if config.auto_update_dmanga {
        worker.auto_update_dmanga();
    }

    let mut app = AppState::new(config, config_path, themes, output_override);
    let mut guard = TerminalGuard::init()?;

    loop {
        while let Ok(ev) = rx.try_recv() {
            app.apply_event(ev);
        }

        guard.terminal.draw(|f| ui::render(f, &app))?;

        if event::poll(Duration::from_millis(50))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
            && keys::handle_key(&mut app, &worker, key)
        {
            break;
        }
    }

    drop(guard);
    provider.shutdown().await;
    Ok(())
}
