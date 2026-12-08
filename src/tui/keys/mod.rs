mod browse;
mod detail;
mod settings;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::tui::keys::browse::{
    handle_browse_key, handle_filter_popup_key, handle_filter_text_input,
    handle_global_search_input, handle_search_input,
};
use crate::tui::keys::detail::{handle_detail_key, handle_range_input};
use crate::tui::keys::settings::{
    handle_output_dir_input, handle_page_prefix_input, handle_settings_key,
};
use crate::tui::state::{ActiveTab, AppState, InputMode, LANG_FILTERS};
use crate::tui::worker::TuiWorker;

/// Processes a single key press. Returns `true` when the application should exit.
pub fn handle_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) -> bool {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return true;
    }

    match app.input_mode {
        InputMode::SearchManga => {
            handle_search_input(app, worker, key);
            return false;
        }
        InputMode::GlobalSearch => {
            handle_global_search_input(app, worker, key);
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
        InputMode::SettingsOutputDir => {
            handle_output_dir_input(app, worker, key);
            return false;
        }
        InputMode::SettingsPagePrefix => {
            handle_page_prefix_input(app, worker, key);
            return false;
        }
        InputMode::Normal => {}
    }

    match key.code {
        KeyCode::Char('q') => return true,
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
        KeyCode::Char('4') => {
            app.tab = ActiveTab::Settings;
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
        ActiveTab::Downloads => handle_downloads_key(app, worker, key),
        ActiveTab::Settings => handle_settings_key(app, worker, key),
    }
    false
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
        KeyCode::Char('p') => {
            app.ext_provider_filter = app.ext_provider_filter.next();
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

fn handle_downloads_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => {
            if !app.jobs.is_empty() {
                app.selected_job_idx = (app.selected_job_idx + 1).min(app.jobs.len() - 1);
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.selected_job_idx = app.selected_job_idx.saturating_sub(1);
        }
        KeyCode::Char(' ') => {
            if let Some(job) = app.jobs.get(app.selected_job_idx) {
                let id = job.id;
                if !app.selected_job_ids.remove(&id) {
                    app.selected_job_ids.insert(id);
                }
            }
        }
        KeyCode::Char('a') => {
            if !app.jobs.is_empty() {
                let all_selected = app
                    .jobs
                    .iter()
                    .all(|j| app.selected_job_ids.contains(&j.id));
                if all_selected {
                    app.selected_job_ids.clear();
                } else {
                    app.selected_job_ids = app.jobs.iter().map(|j| j.id).collect();
                }
            }
        }
        KeyCode::Char('c') => {
            let target_ids: Vec<u64> = if app.selected_job_ids.is_empty() {
                app.jobs
                    .get(app.selected_job_idx)
                    .map(|j| vec![j.id])
                    .unwrap_or_default()
            } else {
                app.selected_job_ids.iter().copied().collect()
            };

            let mut to_cancel = Vec::new();
            for job in &mut app.jobs {
                if target_ids.contains(&job.id)
                    && matches!(
                        job.status,
                        crate::tui::state::JobStatus::Queued
                            | crate::tui::state::JobStatus::FetchingPages
                            | crate::tui::state::JobStatus::Downloading
                    )
                {
                    job.status = crate::tui::state::JobStatus::Cancelled;
                    to_cancel.push((job.id, job.chapter_dir.clone(), job.output_dir.clone()));
                }
            }

            if to_cancel.is_empty() {
                app.status_line = "No active or queued job selected to cancel.".to_string();
            } else {
                let count = to_cancel.len();
                for (id, _, _) in &to_cancel {
                    app.selected_job_ids.remove(id);
                }
                worker.cancel_downloads(to_cancel);
                app.status_line =
                    format!("Cancelled {count} download job(s) and cleaned up files.");
            }
        }
        KeyCode::Char('x') => {
            let target_ids: Vec<u64> = if app.selected_job_ids.is_empty() {
                app.jobs
                    .get(app.selected_job_idx)
                    .map(|j| vec![j.id])
                    .unwrap_or_default()
            } else {
                app.selected_job_ids.iter().copied().collect()
            };

            let mut to_cancel = Vec::new();
            let before = app.jobs.len();
            app.jobs.retain(|job| {
                if !target_ids.contains(&job.id) {
                    return true;
                }
                if matches!(
                    job.status,
                    crate::tui::state::JobStatus::Queued
                        | crate::tui::state::JobStatus::FetchingPages
                        | crate::tui::state::JobStatus::Downloading
                ) {
                    to_cancel.push((job.id, job.chapter_dir.clone(), job.output_dir.clone()));
                }
                false
            });
            let removed = before.saturating_sub(app.jobs.len());
            for id in &target_ids {
                app.selected_job_ids.remove(id);
            }
            if !to_cancel.is_empty() {
                worker.cancel_downloads(to_cancel);
            }
            app.clamp_selections();
            if removed > 0 {
                app.status_line = format!("Removed {removed} job(s) from queue.");
            }
        }
        _ => {}
    }
}
