use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Gauge, Row, Table, TableState};

use crate::tui::state::{AppState, DownloadJob, JobStatus};
use crate::tui::theme::Theme;
use crate::tui::ui::widgets::{SELECT_SYMBOL, panel, render_empty, spinner, title_line};

fn job_ratio(job: &DownloadJob) -> f64 {
    if job.total_pages > 0 {
        (job.done_pages as f64 / job.total_pages as f64).clamp(0.0, 1.0)
    } else if matches!(job.status, JobStatus::Done) {
        1.0
    } else {
        0.0
    }
}

fn job_color(t: &Theme, status: &JobStatus) -> Color {
    match status {
        JobStatus::Queued => t.muted,
        JobStatus::FetchingPages => t.accent_alt,
        JobStatus::Downloading => t.accent,
        JobStatus::Done => t.success,
        JobStatus::Cancelled => t.warning,
        JobStatus::Failed(_) => t.error,
    }
}

fn mini_bar(t: &Theme, job: &DownloadJob, width: usize) -> Line<'static> {
    let filled = (job_ratio(job) * width as f64).round() as usize;
    Line::from(vec![
        Span::styled(
            "\u{2588}".repeat(filled.min(width)),
            Style::default().fg(job_color(t, &job.status)),
        ),
        Span::styled(
            "\u{2591}".repeat(width.saturating_sub(filled)),
            Style::default().fg(t.surface),
        ),
    ])
}

pub fn render_downloads_view(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    if app.jobs.is_empty() {
        render_empty(
            frame,
            t,
            area,
            title_line(t, "Download Queue", false),
            vec![
                Line::from(Span::styled("Queue is empty", t.heading())),
                Line::from(""),
                Line::from(Span::styled(
                    "Open a manga in Browse, select chapters with Space or r, then press d.",
                    t.dim(),
                )),
            ],
        );
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(6), Constraint::Length(3)])
        .split(area);

    let rows: Vec<Row> = app
        .jobs
        .iter()
        .map(|job| {
            let color = job_color(t, &job.status);
            let (label, detail) = match &job.status {
                JobStatus::Queued => (format!("{} queued", "\u{25cb}"), String::new()),
                JobStatus::FetchingPages => (format!("{} fetching", spinner(app)), String::new()),
                JobStatus::Downloading => (
                    format!("{} downloading", spinner(app)),
                    format!("{}/{}", job.done_pages, job.total_pages),
                ),
                JobStatus::Done => (
                    "\u{25cf} done".to_string(),
                    format!(
                        "{} ok, {} skipped, {} failed",
                        job.done_pages.saturating_sub(job.skipped_pages),
                        job.skipped_pages,
                        job.failed_pages
                    ),
                ),
                JobStatus::Cancelled => (
                    "\u{25cf} cancelled".to_string(),
                    "cleaned up".to_string(),
                ),
                JobStatus::Failed(err) => ("\u{25cf} failed".to_string(), err.clone()),
            };
            let checked = app.selected_job_ids.contains(&job.id);
            let mark = if checked {
                Span::styled("[x] ", Style::default().fg(t.success))
            } else {
                Span::styled("[ ] ", t.dim())
            };
            Row::new(vec![
                Cell::from(Line::from(vec![
                    mark,
                    Span::styled(format!("#{}", job.id), t.dim()),
                ])),
                Cell::from(Line::from(vec![
                    Span::raw(job.manga_title.clone()),
                    Span::styled(format!("  {}", job.chapter_name), t.dim()),
                ])),
                Cell::from(mini_bar(t, job, 16)),
                Cell::from(label).style(Style::default().fg(color)),
                Cell::from(detail).style(t.dim()),
            ])
        })
        .collect();

    let selected_count = app.selected_job_ids.len();
    let subtitle = if selected_count > 0 {
        format!(
            "{} jobs, {} active, {} selected ",
            app.jobs.len(),
            app.active_job_count(),
            selected_count
        )
    } else {
        format!(
            "{} jobs, {} active ",
            app.jobs.len(),
            app.active_job_count()
        )
    };
    let table = Table::new(
        rows,
        [
            Constraint::Length(9),
            Constraint::Percentage(35),
            Constraint::Length(18),
            Constraint::Length(15),
            Constraint::Min(10),
        ],
    )
    .block(panel(
        t,
        Line::from(vec![
            Span::styled(" Download Queue ", t.heading()),
            Span::styled(subtitle, t.dim()),
        ]),
        true,
    ))
    .row_highlight_style(t.selected())
    .highlight_symbol(SELECT_SYMBOL);
    let mut state = TableState::default().with_selected(Some(app.selected_job_idx));
    frame.render_stateful_widget(table, chunks[0], &mut state);

    if let Some(selected) = app.jobs.get(app.selected_job_idx) {
        let color = job_color(t, &selected.status);
        let label = format!(
            "{}/{} pages  {}",
            selected.done_pages,
            selected.total_pages,
            selected.output_dir.display()
        );
        let gauge = Gauge::default()
            .block(panel(
                t,
                Line::from(Span::styled(
                    format!(" {} - {} ", selected.manga_title, selected.chapter_name),
                    Style::default().fg(color),
                )),
                false,
            ))
            .gauge_style(Style::default().fg(color).bg(t.surface))
            .use_unicode(true)
            .ratio(job_ratio(selected))
            .label(Span::styled(label, Style::default().fg(t.fg)));
        frame.render_widget(gauge, chunks[1]);
    }
}
