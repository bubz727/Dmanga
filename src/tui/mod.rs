mod filters;
mod state;
mod theme;
mod ui;
mod worker;

use std::io::{self, Stdout};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use crate::bridge::provider::KeiyoushiJvmProvider;
use crate::bridge::{JvmSidecar, discover_runner_jar};
use crate::cdp::CdpController;
use crate::cdp::cookies::CookieStore;
use crate::downloader::Downloader;
use crate::model::FilterItem;
use crate::repo::ExtensionStore;
use crate::tui::filters::{activate_filter, flatten_filters, get_filter_mut, step_filter};
use crate::tui::state::{
    ActiveTab, AppState, BrowseMode, BrowsePane, DownloadJob, InputMode, JobStatus, LANG_FILTERS,
};
use crate::tui::worker::TuiWorker;
use crate::utils::filter::{effective_chapter_number, parse_ranges};
use crate::utils::naming::{format_chapter_folder, sanitize_path_component};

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
    output_root: PathBuf,
) -> Result<()> {
    store.paths().ensure_dirs().await?;
    let cookies = Arc::new(CookieStore::load(&store.paths().cookies_dir()).await?);
    let cdp = Arc::new(CdpController::new(
        store.paths().root().join("browser-profile"),
        Arc::clone(&cookies),
    ));

    let runner_jar = runner_override
        .map(Path::to_path_buf)
        .or_else(discover_runner_jar)
        .context("dmanga-runner.jar not found; run 'dmanga doctor' for diagnostics")?;
    let sidecar = Arc::new(JvmSidecar::spawn_quiet(
        &runner_jar,
        Some(&store.paths().prefs_dir()),
        Some(cdp),
    )?);
    let provider = Arc::new(KeiyoushiJvmProvider::new(Arc::clone(&sidecar)));
    let downloader = Arc::new(Downloader::new(cookies)?);
    let store = Arc::new(store);

    let (tx, mut rx) = mpsc::unbounded_channel();
    let worker = TuiWorker::new(store, provider, downloader, tx);
    worker.load_initial_catalog(false);

    let mut app = AppState::new(output_root);
    let mut guard = TerminalGuard::init()?;

    loop {
        while let Ok(ev) = rx.try_recv() {
            app.apply_event(ev);
        }

        guard.terminal.draw(|f| ui::render(f, &app))?;

        if event::poll(Duration::from_millis(50))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
            && handle_key(&mut app, &worker, key)
        {
            break;
        }
    }

    drop(guard);
    sidecar.shutdown().await;
    Ok(())
}

/// Processes a single key press. Returns `true` when the application should exit.
fn handle_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) -> bool {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return true;
    }

    match app.input_mode {
        InputMode::SearchManga => {
            handle_search_input(app, worker, key);
            return false;
        }
        InputMode::FilterExtensions => {
            handle_ext_filter_input(app, key);
            return false;
        }
        InputMode::ChapterRange => {
            handle_range_input(app, key);
            return false;
        }
        InputMode::FilterPopup => {
            handle_filter_popup_key(app, worker, key);
            return false;
        }
        InputMode::FilterText => {
            handle_filter_text_input(app, key);
            return false;
        }
        InputMode::Normal => {}
    }

    match key.code {
        KeyCode::Char('q') => return true,
        KeyCode::Char('t') => {
            app.cycle_theme();
            return false;
        }
        KeyCode::Char('1') => {
            app.tab = ActiveTab::Browse;
            return false;
        }
        KeyCode::Char('2') => {
            app.tab = ActiveTab::Extensions;
            app.clamp_selections();
            return false;
        }
        KeyCode::Char('3') => {
            app.tab = ActiveTab::Downloads;
            app.clamp_selections();
            return false;
        }
        _ => {}
    }

    match app.tab {
        ActiveTab::Browse => {
            if app.detail.is_some() {
                handle_detail_key(app, worker, key);
            } else {
                handle_browse_key(app, worker, key);
            }
        }
        ActiveTab::Extensions => handle_extensions_key(app, worker, key),
        ActiveTab::Downloads => handle_downloads_key(app, key),
    }
    false
}

fn handle_search_input(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => app.input_mode = InputMode::Normal,
        KeyCode::Backspace => {
            app.search_input.pop();
        }
        KeyCode::Enter => {
            app.input_mode = InputMode::Normal;
            if let Some(src) = app.active_source.clone() {
                let query = app.search_input.trim().to_string();
                if !query.is_empty() || app.has_active_filters() {
                    app.busy = true;
                    worker.fetch_browse_page(
                        src.id,
                        BrowseMode::Search,
                        query,
                        1,
                        app.source_filters.clone(),
                    );
                }
            } else {
                app.status_line = "Select an installed source first before searching.".to_string();
            }
        }
        KeyCode::Char(c) => app.search_input.push(c),
        _ => {}
    }
}

fn handle_ext_filter_input(app: &mut AppState, key: KeyEvent) {
    match key.code {
        KeyCode::Esc | KeyCode::Enter => {
            app.input_mode = InputMode::Normal;
            app.clamp_selections();
        }
        KeyCode::Backspace => {
            app.ext_filter_input.pop();
            app.selected_ext_idx = 0;
        }
        KeyCode::Char(c) => {
            app.ext_filter_input.push(c);
            app.selected_ext_idx = 0;
        }
        _ => {}
    }
}

fn handle_range_input(app: &mut AppState, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.input_mode = InputMode::Normal;
            app.range_input.clear();
        }
        KeyCode::Backspace => {
            app.range_input.pop();
        }
        KeyCode::Enter => {
            let spec = app.range_input.trim().to_string();
            app.input_mode = InputMode::Normal;
            app.range_input.clear();
            apply_chapter_range_selection(app, &spec);
        }
        KeyCode::Char(c) => app.range_input.push(c),
        _ => {}
    }
}

fn apply_chapter_range_selection(app: &mut AppState, spec: &str) {
    let Some(detail) = app.detail.as_mut() else {
        return;
    };
    if spec.is_empty() {
        return;
    }

    let lower = spec.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("latest")
        && let Ok(n) = rest.trim().parse::<usize>()
    {
        detail.checked_indices.clear();
        for idx in 0..n.min(detail.chapters.len()) {
            detail.checked_indices.insert(idx);
        }
        app.status_line = format!(
            "Selected latest {} chapter(s).",
            detail.checked_indices.len()
        );
        return;
    }

    match parse_ranges(spec) {
        Ok(ranges) => {
            detail.checked_indices.clear();
            for (idx, ch) in detail.chapters.iter().enumerate() {
                if let Some(num) = effective_chapter_number(ch)
                    && ranges.iter().any(|r| r.contains(num))
                {
                    detail.checked_indices.insert(idx);
                }
            }
            app.status_line = format!(
                "Selected {} chapter(s) matching '{spec}'.",
                detail.checked_indices.len()
            );
        }
        Err(e) => {
            app.status_line = format!("Invalid range '{spec}': {e}");
        }
    }
}

/// Browse is a staged flow: the source picker (`BrowsePane::Sources`) is a popup over the
/// results list (`BrowsePane::Results`); `s` or `Esc` reopens it, `Esc` closes it again.
fn handle_browse_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    if app.browse_pane == BrowsePane::Sources {
        match key.code {
            KeyCode::Esc | KeyCode::Char('s') if app.active_source.is_some() => {
                app.browse_pane = BrowsePane::Results;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if !app.installed.is_empty() {
                    app.selected_installed_idx =
                        (app.selected_installed_idx + 1).min(app.installed.len() - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                app.selected_installed_idx = app.selected_installed_idx.saturating_sub(1);
            }
            KeyCode::Enter => {
                if let Some(ext) = app.installed.get(app.selected_installed_idx).cloned() {
                    app.busy = true;
                    worker.load_and_browse_popular(ext.package_name, ext.jar_path);
                }
            }
            _ => {}
        }
        return;
    }

    match key.code {
        KeyCode::Esc | KeyCode::Char('s') => app.browse_pane = BrowsePane::Sources,
        KeyCode::Char('/') => {
            app.input_mode = InputMode::SearchManga;
        }
        KeyCode::Char('f') | KeyCode::Char('F') => {
            if app.active_source.is_none() {
                app.status_line = "Select an installed source first.".to_string();
            } else if app.source_filters.is_empty() {
                app.status_line = "This source does not expose filters.".to_string();
            } else {
                app.input_mode = InputMode::FilterPopup;
            }
        }
        KeyCode::Char('j') | KeyCode::Down => {
            if !app.browse_results.is_empty() {
                app.selected_result_idx =
                    (app.selected_result_idx + 1).min(app.browse_results.len() - 1);
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.selected_result_idx = app.selected_result_idx.saturating_sub(1);
        }
        KeyCode::Enter => {
            if let (Some(src), Some(manga)) = (
                app.active_source.clone(),
                app.browse_results.get(app.selected_result_idx).cloned(),
            ) {
                app.busy = true;
                worker.fetch_manga_detail(src, manga);
            }
        }
        KeyCode::Char('p') => {
            if let Some(src) = app.active_source.clone() {
                app.busy = true;
                worker.fetch_browse_page(src.id, BrowseMode::Popular, String::new(), 1, Vec::new());
            }
        }
        KeyCode::Char('L') => {
            if let Some(src) = app.active_source.clone() {
                app.busy = true;
                worker.fetch_browse_page(src.id, BrowseMode::Latest, String::new(), 1, Vec::new());
            }
        }
        KeyCode::Char('n') => {
            if app.browse_has_next
                && let Some(src) = app.active_source.clone()
            {
                app.busy = true;
                worker.fetch_browse_page(
                    src.id,
                    app.browse_mode,
                    app.search_input.clone(),
                    app.browse_page + 1,
                    app.source_filters.clone(),
                );
            }
        }
        KeyCode::Char('b') => {
            if app.browse_page > 1
                && let Some(src) = app.active_source.clone()
            {
                app.busy = true;
                worker.fetch_browse_page(
                    src.id,
                    app.browse_mode,
                    app.search_input.clone(),
                    app.browse_page - 1,
                    app.source_filters.clone(),
                );
            }
        }
        _ => {}
    }
}

fn handle_detail_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.detail = None;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            if let Some(d) = app.detail.as_mut()
                && !d.chapters.is_empty()
            {
                d.selected_chapter_idx = (d.selected_chapter_idx + 1).min(d.chapters.len() - 1);
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            if let Some(d) = app.detail.as_mut() {
                d.selected_chapter_idx = d.selected_chapter_idx.saturating_sub(1);
            }
        }
        KeyCode::Char('J') | KeyCode::PageDown => {
            if let Some(d) = app.detail.as_mut() {
                d.synopsis_scroll = d.synopsis_scroll.saturating_add(2);
            }
        }
        KeyCode::Char('K') | KeyCode::PageUp => {
            if let Some(d) = app.detail.as_mut() {
                d.synopsis_scroll = d.synopsis_scroll.saturating_sub(2);
            }
        }
        KeyCode::Char(' ') => {
            if let Some(d) = app.detail.as_mut()
                && d.selected_chapter_idx < d.chapters.len()
            {
                let idx = d.selected_chapter_idx;
                if !d.checked_indices.remove(&idx) {
                    d.checked_indices.insert(idx);
                }
            }
        }
        KeyCode::Char('a') => {
            if let Some(d) = app.detail.as_mut() {
                if d.checked_indices.len() == d.chapters.len() {
                    d.checked_indices.clear();
                } else {
                    d.checked_indices = (0..d.chapters.len()).collect();
                }
            }
        }
        KeyCode::Char('r') => {
            app.range_input.clear();
            app.input_mode = InputMode::ChapterRange;
        }
        KeyCode::Char('d') => {
            enqueue_checked_chapters(app, worker);
        }
        _ => {}
    }
}

fn enqueue_checked_chapters(app: &mut AppState, worker: &TuiWorker) {
    let Some(detail) = app.detail.as_ref() else {
        return;
    };
    let mut indices: Vec<usize> = if detail.checked_indices.is_empty() {
        if detail.selected_chapter_idx < detail.chapters.len() {
            vec![detail.selected_chapter_idx]
        } else {
            return;
        }
    } else {
        detail.checked_indices.iter().copied().collect()
    };

    // Enqueue oldest selected chapter first (extensions list chapters newest-first).
    indices.sort_unstable_by(|a, b| b.cmp(a));

    let manga_title = detail.manga.title.clone();
    let manga_dir = app.output_root.join(sanitize_path_component(&manga_title));
    let source_id = detail.source.id.clone();

    let mut count = 0usize;
    for idx in indices {
        if let Some(ch) = detail.chapters.get(idx).cloned() {
            let job_id = app.next_job_id;
            app.next_job_id += 1;
            let chapter_dir = manga_dir.join(format_chapter_folder(&ch));
            app.jobs.push(DownloadJob {
                id: job_id,
                manga_title: manga_title.clone(),
                chapter_name: ch.name.clone(),
                done_pages: 0,
                total_pages: 0,
                skipped_pages: 0,
                failed_pages: 0,
                status: JobStatus::Queued,
                output_dir: chapter_dir.clone(),
            });
            worker.enqueue_download(job_id, source_id.clone(), ch, chapter_dir);
            count += 1;
        }
    }

    if count > 0 {
        app.status_line = format!("Enqueued {count} chapter(s) for '{manga_title}'.");
        app.tab = ActiveTab::Downloads;
    }
}

fn handle_extensions_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    match key.code {
        KeyCode::Char('/') => {
            app.input_mode = InputMode::FilterExtensions;
        }
        KeyCode::Char('l') => {
            app.ext_lang_idx = (app.ext_lang_idx + 1) % LANG_FILTERS.len();
            app.selected_ext_idx = 0;
        }
        KeyCode::Char('f') => {
            app.ext_filter_mode = app.ext_filter_mode.next();
            app.selected_ext_idx = 0;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            let len = app.filtered_extensions().len();
            if len > 0 {
                app.selected_ext_idx = (app.selected_ext_idx + 1).min(len - 1);
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.selected_ext_idx = app.selected_ext_idx.saturating_sub(1);
        }
        KeyCode::Enter | KeyCode::Char('i') => {
            if let Some(ext) = app.filtered_extensions().get(app.selected_ext_idx) {
                let pkg = ext.package_name.clone();
                app.busy = true;
                worker.install_extension(pkg);
            }
        }
        KeyCode::Char('u') => {
            if let Some(ext) = app.filtered_extensions().get(app.selected_ext_idx) {
                let pkg = ext.package_name.clone();
                app.busy = true;
                worker.update_extensions(Some(pkg));
            }
        }
        KeyCode::Char('U') => {
            app.busy = true;
            worker.update_extensions(None);
        }
        KeyCode::Char('x') => {
            if let Some(ext) = app.filtered_extensions().get(app.selected_ext_idx) {
                let pkg = ext.package_name.clone();
                app.busy = true;
                worker.remove_extension(pkg);
            }
        }
        KeyCode::Char('R') => {
            app.busy = true;
            worker.load_initial_catalog(true);
        }
        _ => {}
    }
}

fn handle_downloads_key(app: &mut AppState, key: KeyEvent) {
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => {
            if !app.jobs.is_empty() {
                app.selected_job_idx = (app.selected_job_idx + 1).min(app.jobs.len() - 1);
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.selected_job_idx = app.selected_job_idx.saturating_sub(1);
        }
        _ => {}
    }
}

fn handle_filter_popup_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    let rows = flatten_filters(&app.source_filters, &app.expanded_filter_groups);
    if !rows.is_empty() {
        app.filter_selected_idx = app.filter_selected_idx.min(rows.len() - 1);
    } else {
        app.filter_selected_idx = 0;
    }

    match key.code {
        KeyCode::Esc | KeyCode::Char('f') | KeyCode::Char('F') => {
            app.input_mode = InputMode::Normal;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            if !rows.is_empty() {
                app.filter_selected_idx = (app.filter_selected_idx + 1).min(rows.len() - 1);
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.filter_selected_idx = app.filter_selected_idx.saturating_sub(1);
        }
        KeyCode::Char(' ') | KeyCode::Enter => {
            if let Some(row) = rows.get(app.filter_selected_idx)
                && activate_filter(
                    &mut app.source_filters,
                    &mut app.expanded_filter_groups,
                    row.path,
                )
            {
                app.input_mode = InputMode::FilterText;
            }
        }
        KeyCode::Left | KeyCode::Char('h') => {
            if let Some(row) = rows.get(app.filter_selected_idx) {
                step_filter(
                    &mut app.source_filters,
                    &mut app.expanded_filter_groups,
                    row.path,
                    false,
                );
            }
        }
        KeyCode::Right | KeyCode::Char('l') => {
            if let Some(row) = rows.get(app.filter_selected_idx) {
                step_filter(
                    &mut app.source_filters,
                    &mut app.expanded_filter_groups,
                    row.path,
                    true,
                );
            }
        }
        KeyCode::Char('r') | KeyCode::Char('R') => {
            app.source_filters = app.source_filters_default.clone();
            if let Some(src) = app.active_source.clone() {
                worker.fetch_filters(src.id);
                app.status_line = "Resetting & reloading source filters...".to_string();
            } else {
                app.status_line = "Filters reset to defaults.".to_string();
            }
        }
        KeyCode::Char('a') | KeyCode::Char('A') => {
            app.input_mode = InputMode::Normal;
            if let Some(src) = app.active_source.clone() {
                app.busy = true;
                worker.fetch_browse_page(
                    src.id,
                    BrowseMode::Search,
                    app.search_input.trim().to_string(),
                    1,
                    app.source_filters.clone(),
                );
            }
        }
        _ => {}
    }
}

fn handle_filter_text_input(app: &mut AppState, key: KeyEvent) {
    let rows = flatten_filters(&app.source_filters, &app.expanded_filter_groups);
    let Some(row) = rows.get(app.filter_selected_idx) else {
        app.input_mode = InputMode::FilterPopup;
        return;
    };
    let Some(FilterItem::Text { state, .. }) = get_filter_mut(&mut app.source_filters, row.path)
    else {
        app.input_mode = InputMode::FilterPopup;
        return;
    };

    match key.code {
        KeyCode::Esc | KeyCode::Enter => {
            app.input_mode = InputMode::FilterPopup;
        }
        KeyCode::Backspace => {
            state.pop();
        }
        KeyCode::Char(c) => {
            state.push(c);
        }
        _ => {}
    }
}
