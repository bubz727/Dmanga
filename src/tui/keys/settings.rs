use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent};

use crate::repo::config::AppConfig;
use crate::tui::state::{AppState, InputMode, LANG_FILTERS};
use crate::tui::theme;
use crate::tui::worker::TuiWorker;

const SETTING_COUNT: usize = 10;

pub fn handle_settings_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => {
            app.selected_setting_idx = (app.selected_setting_idx + 1).min(SETTING_COUNT - 1);
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.selected_setting_idx = app.selected_setting_idx.saturating_sub(1);
        }
        KeyCode::Left | KeyCode::Char('h') => adjust_setting(app, worker, false),
        KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
            adjust_setting(app, worker, true);
        }
        KeyCode::Enter => match app.selected_setting_idx {
            1 => {
                app.output_dir_input = app.output_root.display().to_string();
                app.input_mode = InputMode::SettingsOutputDir;
            }
            4 => {
                app.page_prefix_input = app.config.page_prefix.clone();
                app.input_mode = InputMode::SettingsPagePrefix;
            }
            _ => adjust_setting(app, worker, true),
        },
        KeyCode::Char('r') | KeyCode::Char('R') => {
            let defaults = AppConfig::default();
            app.config = defaults.clone();
            app.output_root = defaults.output_dir.clone();
            app.theme_idx = theme::index_by_name(&defaults.theme);
            app.ext_lang_idx = 0;
            worker.set_max_concurrent_chapters(defaults.max_concurrent_chapters);
            worker.save_config(app.config.clone());
            app.status_line = "Settings reset to defaults.".to_string();
        }
        _ => {}
    }
}

pub fn handle_output_dir_input(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.input_mode = InputMode::Normal;
            app.output_dir_input.clear();
        }
        KeyCode::Backspace => {
            app.output_dir_input.pop();
        }
        KeyCode::Enter => {
            let trimmed = app.output_dir_input.trim();
            if !trimmed.is_empty() {
                let path = PathBuf::from(trimmed);
                app.output_root = path.clone();
                app.config.output_dir = path;
                worker.save_config(app.config.clone());
                app.status_line = format!("Download directory set to '{trimmed}'.");
            }
            app.input_mode = InputMode::Normal;
            app.output_dir_input.clear();
        }
        KeyCode::Char(c) => app.output_dir_input.push(c),
        _ => {}
    }
}

pub fn handle_page_prefix_input(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.input_mode = InputMode::Normal;
            app.page_prefix_input.clear();
        }
        KeyCode::Backspace => {
            app.page_prefix_input.pop();
        }
        KeyCode::Enter => {
            app.config.page_prefix = app.page_prefix_input.clone();
            worker.save_config(app.config.clone());
            let label = if app.config.page_prefix.is_empty() {
                "(none)".to_string()
            } else {
                format!("'{}'", app.config.page_prefix)
            };
            app.status_line = format!("Page prefix set to {label}.");
            app.input_mode = InputMode::Normal;
            app.page_prefix_input.clear();
        }
        KeyCode::Char(c) => app.page_prefix_input.push(c),
        _ => {}
    }
}

fn adjust_setting(app: &mut AppState, worker: &TuiWorker, forward: bool) {
    match app.selected_setting_idx {
        0 => {
            let next = if forward {
                theme::next_index(app.theme_idx)
            } else {
                theme::prev_index(app.theme_idx)
            };
            app.set_theme_idx(next);
            worker.save_config(app.config.clone());
        }
        1 => {
            app.output_dir_input = app.output_root.display().to_string();
            app.input_mode = InputMode::SettingsOutputDir;
        }
        2 => {
            app.config.output_format = app.config.output_format.step(forward);
            worker.save_config(app.config.clone());
            app.status_line = format!("Output format: {}", app.config.output_format.label());
        }
        3 => {
            app.config.image_format = app.config.image_format.step(forward);
            worker.save_config(app.config.clone());
            app.status_line = format!("Image format: {}", app.config.image_format.label());
        }
        4 => {
            app.page_prefix_input = app.config.page_prefix.clone();
            app.input_mode = InputMode::SettingsPagePrefix;
        }
        5 => {
            app.config.page_padding = if forward {
                (app.config.page_padding + 1).min(6)
            } else {
                app.config.page_padding.saturating_sub(1).max(1)
            };
            worker.save_config(app.config.clone());
            app.status_line = format!("Page zero-padding: {} digits", app.config.page_padding);
        }
        6 => {
            app.config.concurrency = if forward {
                (app.config.concurrency + 1).min(32)
            } else {
                app.config.concurrency.saturating_sub(1).max(1)
            };
            worker.save_config(app.config.clone());
            app.status_line = format!("Image workers per chapter: {}", app.config.concurrency);
        }
        7 => {
            app.config.max_concurrent_chapters = if forward {
                (app.config.max_concurrent_chapters + 1).min(8)
            } else {
                app.config.max_concurrent_chapters.saturating_sub(1).max(1)
            };
            worker.set_max_concurrent_chapters(app.config.max_concurrent_chapters);
            worker.save_config(app.config.clone());
            app.status_line = format!(
                "Max concurrent chapters: {}",
                app.config.max_concurrent_chapters
            );
        }
        8 => {
            app.config.force_redownload = !app.config.force_redownload;
            worker.save_config(app.config.clone());
            app.status_line = format!(
                "Force re-download: {}",
                if app.config.force_redownload {
                    "on"
                } else {
                    "off"
                }
            );
        }
        9 => {
            let cur = LANG_FILTERS
                .iter()
                .position(|l| l.eq_ignore_ascii_case(&app.config.default_lang))
                .unwrap_or(0);
            let next = if forward {
                (cur + 1) % LANG_FILTERS.len()
            } else if cur == 0 {
                LANG_FILTERS.len() - 1
            } else {
                cur - 1
            };
            app.config.default_lang = LANG_FILTERS[next].to_string();
            app.ext_lang_idx = next;
            worker.save_config(app.config.clone());
            app.status_line = format!("Default catalog language: {}", app.config.default_lang);
        }
        _ => {}
    }
}
