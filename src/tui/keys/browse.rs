use crossterm::event::{KeyCode, KeyEvent};

use crate::model::FilterItem;
use crate::tui::filters::{activate_filter, flatten_filters, get_filter_mut, step_filter};
use crate::tui::state::{AppState, BrowseMode, BrowsePane, GlobalRow, InputMode};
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

pub fn handle_global_search_input(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => app.input_mode = InputMode::Normal,
        KeyCode::Backspace => {
            app.search_input.pop();
        }
        KeyCode::Enter => {
            app.input_mode = InputMode::Normal;
            let query = app.search_input.trim().to_string();
            if query.is_empty() {
                app.status_line = "Enter a manga title to search across installed extensions."
                    .to_string();
                return;
            }
            if app.installed.is_empty() {
                app.status_line =
                    "No extensions installed yet. Press 2 to install extensions first.".to_string();
                return;
            }
            app.global_search_id += 1;
            app.global_groups.clear();
            app.global_search_done = 0;
            app.global_search_total = app.installed.len();
            app.global_search_errors = 0;
            app.selected_result_idx = 0;
            app.browse_mode = BrowseMode::GlobalSearch;
            app.browse_has_next = false;
            app.browse_pane = BrowsePane::Results;
            app.busy = true;
            app.status_line = format!(
                "Global search '{query}': querying {} installed extension(s)...",
                app.installed.len()
            );
            worker.global_search(
                app.global_search_id,
                query,
                app.installed.clone(),
                app.config.default_lang.clone(),
            );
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
            KeyCode::Esc | KeyCode::Char('s')
                if app.active_source.is_some()
                    || app.browse_mode == BrowseMode::GlobalSearch =>
            {
                app.browse_pane = BrowsePane::Results;
            }
            KeyCode::Char('g') | KeyCode::Char('G') => {
                app.browse_pane = BrowsePane::Results;
                app.input_mode = InputMode::GlobalSearch;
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
            if app.browse_mode == BrowseMode::GlobalSearch && app.active_source.is_none() {
                app.input_mode = InputMode::GlobalSearch;
            } else {
                app.input_mode = InputMode::SearchManga;
            }
        }
        KeyCode::Char('g') | KeyCode::Char('G') => {
            app.input_mode = InputMode::GlobalSearch;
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
            let len = if app.browse_mode == BrowseMode::GlobalSearch {
                app.global_rows().len()
            } else {
                app.browse_results.len()
            };
            if len > 0 {
                app.selected_result_idx = (app.selected_result_idx + 1).min(len - 1);
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.selected_result_idx = app.selected_result_idx.saturating_sub(1);
        }
        KeyCode::Char(' ') if app.browse_mode == BrowseMode::GlobalSearch => {
            toggle_global_row(app, worker, false);
        }
        KeyCode::Enter => {
            if app.browse_mode == BrowseMode::GlobalSearch {
                toggle_global_row(app, worker, true);
            } else if let (Some(src), Some(manga)) = (
                app.active_source.clone(),
                app.browse_results.get(app.selected_result_idx).cloned(),
            ) {
                app.busy = true;
                worker.fetch_manga_detail(src, manga);
            }
        }
        KeyCode::Right | KeyCode::Char('l') if app.browse_mode == BrowseMode::GlobalSearch => {
            let rows = app.global_rows();
            if let Some(GlobalRow::Header(g_idx)) = rows.get(app.selected_result_idx)
                && let Some(group) = app.global_groups.get_mut(*g_idx)
                && !group.mangas.is_empty()
            {
                group.expanded = true;
            }
        }
        KeyCode::Left | KeyCode::Char('h') if app.browse_mode == BrowseMode::GlobalSearch => {
            let rows = app.global_rows();
            match rows.get(app.selected_result_idx).copied() {
                Some(GlobalRow::Header(g_idx)) => {
                    if let Some(group) = app.global_groups.get_mut(g_idx) {
                        group.expanded = false;
                    }
                }
                Some(GlobalRow::Item(g_idx, _)) => {
                    if let Some(group) = app.global_groups.get_mut(g_idx) {
                        group.expanded = false;
                    }
                    let new_rows = app.global_rows();
                    if let Some(pos) = new_rows
                        .iter()
                        .position(|r| *r == GlobalRow::Header(g_idx))
                    {
                        app.selected_result_idx = pos;
                    }
                }
                None => {}
            }
        }
        KeyCode::Char('e') if app.browse_mode == BrowseMode::GlobalSearch => {
            let any_collapsed = app
                .global_groups
                .iter()
                .any(|g| !g.mangas.is_empty() && !g.expanded);
            for g in &mut app.global_groups {
                if !g.mangas.is_empty() {
                    g.expanded = any_collapsed;
                }
            }
            let len = app.global_rows().len();
            if len > 0 {
                app.selected_result_idx = app.selected_result_idx.min(len - 1);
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

fn toggle_global_row(app: &mut AppState, worker: &TuiWorker, open_item: bool) {
    let rows = app.global_rows();
    match rows.get(app.selected_result_idx).copied() {
        Some(GlobalRow::Header(g_idx)) => {
            if let Some(group) = app.global_groups.get_mut(g_idx) {
                if let Some(err) = &group.error {
                    app.status_line = format!("{} error: {err}", group.label);
                } else if group.mangas.is_empty() {
                    app.status_line = format!("{} returned 0 results.", group.label);
                } else {
                    group.expanded = !group.expanded;
                }
            }
        }
        Some(GlobalRow::Item(g_idx, m_idx)) if open_item => {
            if let Some(group) = app.global_groups.get(g_idx)
                && let (Some(src), Some(manga)) =
                    (group.source.clone(), group.mangas.get(m_idx).cloned())
            {
                app.busy = true;
                worker.fetch_manga_detail(src, manga);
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
