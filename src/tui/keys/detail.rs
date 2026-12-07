use crossterm::event::{KeyCode, KeyEvent};

use crate::downloader::DownloadConfig;
use crate::downloader::export::chapter_output_path;
use crate::reader::ReaderSessionConfig;
use crate::tui::state::{ActiveTab, AppState, DownloadJob, InputMode, JobStatus};
use crate::tui::worker::TuiWorker;
use crate::utils::filter::{effective_chapter_number, parse_ranges};
use crate::utils::naming::{format_chapter_folder, sanitize_path_component};

pub fn handle_range_input(app: &mut AppState, key: KeyEvent) {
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

    // Apply range/latest against the currently filtered chapters (newest-first order).
    let mut matching_indices = detail.visible_chapter_indices();
    if detail.chapters_asc {
        matching_indices.reverse();
    }

    let lower = spec.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("latest")
        && let Ok(n) = rest.trim().parse::<usize>()
    {
        detail.checked_indices.clear();
        for &idx in matching_indices.iter().take(n) {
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
            for &idx in &matching_indices {
                if let Some(ch) = detail.chapters.get(idx)
                    && let Some(num) = effective_chapter_number(ch)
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

pub fn handle_detail_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.detail = None;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            if let Some(d) = app.detail.as_mut() {
                let len = d.visible_chapter_indices().len();
                if len > 0 {
                    d.selected_chapter_idx = (d.selected_chapter_idx + 1).min(len - 1);
                }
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
                && let Some(idx) = d.chapter_index_at(d.selected_chapter_idx)
                && !d.checked_indices.remove(&idx)
            {
                d.checked_indices.insert(idx);
            }
        }
        KeyCode::Char('s') => {
            if let Some(d) = app.detail.as_mut() {
                d.chapters_asc = !d.chapters_asc;
                d.selected_chapter_idx = 0;
                app.status_line = format!(
                    "Chapter order: {}.",
                    if d.chapters_asc {
                        "Ascending (oldest first)"
                    } else {
                        "Descending (newest first)"
                    }
                );
            }
        }
        KeyCode::Char('f') => {
            if let Some(d) = app.detail.as_mut() {
                if d.scanlators.is_empty() {
                    app.status_line = "No scanlator groups available to filter.".to_string();
                } else {
                    d.selected_scanlator = match d.selected_scanlator {
                        None => Some(0),
                        Some(i) if i + 1 < d.scanlators.len() => Some(i + 1),
                        Some(_) => None,
                    };
                    d.selected_chapter_idx = 0;
                    let label = d.active_scanlator().unwrap_or("All");
                    let count = d.visible_chapter_indices().len();
                    app.status_line = format!("Chapter filter: {label} ({count} chapters).");
                }
            }
        }
        KeyCode::Char('a') => {
            if let Some(d) = app.detail.as_mut() {
                let visible = d.visible_chapter_indices();
                let all_checked = !visible.is_empty()
                    && visible.iter().all(|idx| d.checked_indices.contains(idx));
                if all_checked {
                    for idx in visible {
                        d.checked_indices.remove(&idx);
                    }
                } else {
                    for idx in visible {
                        d.checked_indices.insert(idx);
                    }
                }
            }
        }
        KeyCode::Char('r') => {
            app.range_input.clear();
            app.input_mode = InputMode::ChapterRange;
        }
        KeyCode::Enter | KeyCode::Char('v') => {
            open_selected_chapter_in_reader(app, worker);
        }
        KeyCode::Char('d') => {
            enqueue_checked_chapters(app, worker);
        }
        _ => {}
    }
}

fn open_selected_chapter_in_reader(app: &mut AppState, worker: &TuiWorker) {
    let Some(detail) = app.detail.as_ref() else {
        return;
    };
    if detail.chapters.is_empty() {
        app.status_line = "No chapters available to read.".to_string();
        return;
    }

    // Pass only the currently filtered chapters (in original newest-first order) to the reader
    // so Next/Prev chapter stays within the selected scanlator group.
    let mut filtered_indices = detail.visible_chapter_indices();
    if detail.chapters_asc {
        filtered_indices.reverse();
    }
    if filtered_indices.is_empty() {
        app.status_line = "No chapters available to read.".to_string();
        return;
    }
    let selected_real_idx = detail
        .chapter_index_at(detail.selected_chapter_idx)
        .unwrap_or(filtered_indices[0]);
    let initial_chapter_idx = filtered_indices
        .iter()
        .position(|&idx| idx == selected_real_idx)
        .unwrap_or(0);
    let chapters: Vec<_> = filtered_indices
        .into_iter()
        .filter_map(|idx| detail.chapters.get(idx).cloned())
        .collect();

    let manga_dir = app
        .output_root
        .join(sanitize_path_component(&detail.manga.title));
    let config = ReaderSessionConfig {
        source_id: detail.source.id.clone(),
        source_name: format!("{} ({})", detail.source.name, detail.source.lang),
        source_base_url: detail.source.base_url.clone(),
        manga: detail.manga.clone(),
        chapters,
        initial_chapter_idx,
        start_in_reader: true,
        local_manga_dir: Some(manga_dir),
    };
    worker.open_reader(config);
}

fn enqueue_checked_chapters(app: &mut AppState, worker: &TuiWorker) {
    let Some(detail) = app.detail.as_ref() else {
        return;
    };
    let mut indices: Vec<usize> = if detail.checked_indices.is_empty() {
        if let Some(idx) = detail.chapter_index_at(detail.selected_chapter_idx) {
            vec![idx]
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

    let download_config = DownloadConfig {
        concurrency: app.config.concurrency,
        force: app.config.force_redownload,
        via_provider: false,
        page_prefix: app.config.page_prefix.clone(),
        page_padding: app.config.page_padding,
        image_format: app.config.image_format,
        output_format: app.config.output_format,
    };

    let mut count = 0usize;
    for idx in indices {
        if let Some(ch) = detail.chapters.get(idx).cloned() {
            let job_id = app.next_job_id;
            app.next_job_id += 1;
            let chapter_dir = manga_dir.join(format_chapter_folder(&ch));
            let display_path = chapter_output_path(&chapter_dir, download_config.output_format);
            app.jobs.push(DownloadJob {
                id: job_id,
                manga_title: manga_title.clone(),
                chapter_name: ch.name.clone(),
                done_pages: 0,
                total_pages: 0,
                skipped_pages: 0,
                failed_pages: 0,
                status: JobStatus::Queued,
                chapter_dir: chapter_dir.clone(),
                output_dir: display_path,
            });
            worker.enqueue_download(
                job_id,
                source_id.clone(),
                ch,
                chapter_dir,
                download_config.clone(),
            );
            count += 1;
        }
    }

    if count > 0 {
        app.status_line = format!(
            "Enqueued {count} chapter(s) for '{}'.",
            crate::tui::ui::widgets::short_title(&manga_title)
        );
        app.tab = ActiveTab::Downloads;
    }
}
