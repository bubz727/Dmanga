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

pub fn handle_detail_key(app: &mut AppState, worker: &TuiWorker, key: KeyEvent) {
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

    let manga_dir = app
        .output_root
        .join(sanitize_path_component(&detail.manga.title));
    let config = ReaderSessionConfig {
        source_id: detail.source.id.clone(),
        source_name: format!("{} ({})", detail.source.name, detail.source.lang),
        source_base_url: detail.source.base_url.clone(),
        manga: detail.manga.clone(),
        chapters: detail.chapters.clone(),
        initial_chapter_idx: detail.selected_chapter_idx,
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
