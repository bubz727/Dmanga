use crossterm::event::{KeyCode, KeyEvent};

use crate::model::FilterItem;
use crate::tui::filters::{activate_filter, flatten_filters, get_filter_mut, step_filter};
use crate::tui::state::{AppState, BrowseMode, BrowsePane, InputMode};
use crate::tui::worker::TuiWorker;

pub fn handle_search_input(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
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

/// Browse is a staged flow: the source picker (`BrowsePane::Sources`) is a popup over the
/// results list (`BrowsePane::Results`); `s` or `Esc` reopens it, `Esc` closes it again.
pub fn handle_browse_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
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

pub fn handle_filter_popup_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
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

pub fn handle_filter_text_input(app: &mut AppState, key: KeyEvent) {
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
