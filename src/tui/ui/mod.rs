mod browse;
mod detail;
mod downloads;
mod extensions;
pub(crate) mod settings;
mod widgets;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

use crate::tui::state::{ActiveTab, AppState, BrowseMode, BrowsePane, InputMode};
use crate::tui::theme::Theme;
use crate::tui::ui::browse::render_browse_view;
use crate::tui::ui::detail::render_detail_view;
use crate::tui::ui::downloads::render_downloads_view;
use crate::tui::ui::extensions::render_extensions_view;
use crate::tui::ui::settings::render_settings_view;
use crate::tui::ui::widgets::{shimmer_spans, spinner};

/// Renders the entire interactive TUI frame. All colors come from the active [`Theme`].
pub fn render(frame: &mut Frame, app: &AppState) {
    let t = app.theme();
    frame.render_widget(Clear, frame.area());
    frame.render_widget(Block::default().style(t.base()), frame.area());

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Tab bar + underline + breadcrumb
            Constraint::Min(10),   // Main workspace
            Constraint::Length(2), // Status line + key chips
        ])
        .split(frame.area());

    render_header(frame, app, &t, chunks[0]);

    match app.tab {
        ActiveTab::Browse => {
            if let Some(detail) = &app.detail {
                render_detail_view(frame, app, &t, detail, chunks[1]);
            } else {
                render_browse_view(frame, app, &t, chunks[1]);
            }
        }
        ActiveTab::Extensions => render_extensions_view(frame, app, &t, chunks[1]),
        ActiveTab::Downloads => render_downloads_view(frame, app, &t, chunks[1]),
        ActiveTab::Settings => render_settings_view(frame, app, &t, chunks[1]),
    }

    render_footer(frame, app, &t, chunks[2]);
}

fn render_header(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);

    let active_jobs = app.active_job_count();
    let download_badge = if active_jobs > 0 {
        Some(format!("{active_jobs} active"))
    } else if !app.jobs.is_empty() {
        Some(app.jobs.len().to_string())
    } else {
        None
    };
    let tabs: [(&str, Option<String>, ActiveTab); 4] = [
        ("Browse", None, ActiveTab::Browse),
        (
            "Extensions",
            Some(app.installed.len().to_string()),
            ActiveTab::Extensions,
        ),
        ("Downloads", download_badge, ActiveTab::Downloads),
        ("Settings", None, ActiveTab::Settings),
    ];

    let mut spans: Vec<Span> = vec![Span::raw(" ")];
    // Underline cells mirror the tab text widths so the active tab gets a heavy rule.
    let mut rule: Vec<(usize, bool)> = vec![(1, false)];
    for (i, (label, badge, tab)) in tabs.iter().enumerate() {
        let active = *tab == app.tab;
        let label_style = if active {
            t.heading()
        } else {
            Style::default().fg(t.fg)
        };
        let num_style = if active { t.heading() } else { t.dim() };
        let mut width = 0usize;
        let mut push = |s: Span<'static>| {
            width += s.content.chars().count();
            spans.push(s);
        };
        push(Span::raw(" "));
        push(Span::styled(format!("{}", i + 1), num_style));
        push(Span::raw(" "));
        push(Span::styled((*label).to_string(), label_style));
        if let Some(b) = badge {
            push(Span::styled(
                format!(" ({b})"),
                Style::default().fg(if active_jobs > 0 && *tab == ActiveTab::Downloads {
                    t.accent_alt
                } else {
                    t.muted
                }),
            ));
        }
        push(Span::raw(" "));
        rule.push((width, active));
        spans.push(Span::raw(" "));
        rule.push((1, false));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)).style(t.base()), rows[0]);

    if app.busy {
        let right = Line::from(vec![Span::styled(
            format!("{} working ", spinner(app)),
            Style::default().fg(t.accent_alt),
        )]);
        frame.render_widget(Paragraph::new(right).alignment(Alignment::Right), rows[0]);
    }

    let width = area.width as usize;
    let mut cells: Vec<Span> = Vec::with_capacity(width);
    for (len, active) in &rule {
        for _ in 0..*len {
            cells.push(if *active {
                Span::styled("\u{2501}", Style::default().fg(t.accent))
            } else {
                Span::styled("\u{2500}", Style::default().fg(t.surface))
            });
        }
    }
    cells.resize(
        width,
        Span::styled("\u{2500}", Style::default().fg(t.surface)),
    );
    cells.truncate(width);
    if app.busy {
        let sweep = shimmer_spans(t, width, app.anim_ms());
        for (cell, sweep_cell) in cells.iter_mut().zip(sweep) {
            if sweep_cell.style.fg != Some(t.surface) {
                *cell = sweep_cell;
            }
        }
    }
    frame.render_widget(Paragraph::new(Line::from(cells)).style(t.base()), rows[1]);
    frame.render_widget(Paragraph::new(breadcrumb(app, t)).style(t.base()), rows[2]);
}

/// Location trail under the tab bar, e.g. `Browse > MangaDex (en) > Popular > Title`.
/// The last segment is the current screen and is highlighted.
fn breadcrumb(app: &AppState, t: &Theme) -> Line<'static> {
    let mut parts: Vec<String> = Vec::new();
    match app.tab {
        ActiveTab::Browse => {
            parts.push("Browse".to_string());
            if app.browse_pane == BrowsePane::Sources && app.detail.is_none() {
                parts.push("Choose source".to_string());
            } else if app.browse_mode == BrowseMode::GlobalSearch {
                parts.push(format!("Global \"{}\"", app.search_input.trim()));
                if let Some(detail) = &app.detail {
                    parts.push(format!("{} ({})", detail.source.name, detail.source.lang));
                    parts.push(detail.manga.title.clone());
                }
            } else {
                if let Some(src) = &app.active_source {
                    parts.push(format!("{} ({})", src.name, src.lang));
                }
                parts.push(match app.browse_mode {
                    BrowseMode::Popular => "Popular".to_string(),
                    BrowseMode::Latest => "Latest".to_string(),
                    BrowseMode::Search => format!("Search \"{}\"", app.search_input.trim()),
                    BrowseMode::GlobalSearch => format!("Global \"{}\"", app.search_input.trim()),
                });
                if let Some(detail) = &app.detail {
                    parts.push(detail.manga.title.clone());
                }
            }
        }
        ActiveTab::Extensions => {
            parts.push("Extensions".to_string());
            parts.push(format!(
                "{} / {}",
                app.active_lang_filter(),
                app.ext_filter_mode.label()
            ));
        }
        ActiveTab::Downloads => {
            parts.push("Downloads".to_string());
            if let Some(job) = app.jobs.get(app.selected_job_idx) {
                parts.push(job.manga_title.clone());
            }
        }
        ActiveTab::Settings => {
            parts.push("Settings".to_string());
            parts.push(app.theme().name.to_string());
        }
    }
    let last = parts.len().saturating_sub(1);
    let mut spans = vec![Span::raw(" ")];
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" > ", Style::default().fg(t.surface)));
        }
        let style = if i == last { t.heading() } else { t.dim() };
        spans.push(Span::styled(part, style));
    }
    Line::from(spans)
}

fn key_hints(app: &AppState) -> &'static [(&'static str, &'static str)] {
    if app.input_mode == InputMode::FilterPopup {
        return &[
            ("j/k", "move"),
            ("Space", "toggle"),
            ("h/l", "change"),
            ("a", "apply"),
            ("r", "reset"),
            ("Esc", "close"),
        ];
    }
    if app.input_mode == InputMode::FilterText {
        return &[("Enter", "done"), ("Esc", "done")];
    }
    if app.input_mode != InputMode::Normal {
        return &[("Enter", "apply"), ("Esc", "cancel")];
    }
    if app.tab == ActiveTab::Browse
        && app.detail.is_none()
        && app.browse_pane == BrowsePane::Sources
    {
        return &[
            ("j/k", "move"),
            ("Enter", "open source"),
            ("g", "global search"),
            ("Esc", "close"),
        ];
    }
    match app.tab {
        ActiveTab::Browse if app.detail.is_some() => &[
            ("j/k", "move"),
            ("Enter", "read"),
            ("Space", "select"),
            ("a", "all"),
            ("r", "range"),
            ("d", "download"),
            ("J/K", "synopsis"),
            ("Esc", "back"),
            ("t", "theme"),
            ("q", "quit"),
        ],
        ActiveTab::Browse if app.browse_mode == BrowseMode::GlobalSearch => &[
            ("1-4", "tabs"),
            ("j/k", "move"),
            ("Enter", "expand/open"),
            ("h/l", "fold"),
            ("e", "all"),
            ("g", "search"),
            ("s", "source"),
            ("t", "theme"),
            ("q", "quit"),
        ],
        ActiveTab::Browse => &[
            ("1-4", "tabs"),
            ("s", "source"),
            ("j/k", "move"),
            ("Enter", "open"),
            ("/", "search"),
            ("g", "global"),
            ("f", "filters"),
            ("p", "popular"),
            ("L", "latest"),
            ("n/b", "page"),
            ("t", "theme"),
            ("q", "quit"),
        ],
        ActiveTab::Extensions => &[
            ("1-4", "tabs"),
            ("j/k", "move"),
            ("/", "filter"),
            ("l", "lang"),
            ("f", "view"),
            ("Enter", "install"),
            ("u/U", "update"),
            ("x", "remove"),
            ("R", "sync"),
            ("t", "theme"),
            ("q", "quit"),
        ],
        ActiveTab::Downloads => &[
            ("1-4", "tabs"),
            ("j/k", "select"),
            ("t", "theme"),
            ("q", "quit"),
        ],
        ActiveTab::Settings => &[
            ("1-4", "tabs"),
            ("j/k", "move"),
            ("h/l", "adjust"),
            ("Enter", "edit"),
            ("r", "reset"),
            ("q", "quit"),
        ],
    }
}

fn render_footer(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    let is_error = app.status_line.starts_with("Error");
    let (dot, dot_color, text_style) = if is_error {
        (
            "\u{25cf}".to_string(),
            t.error,
            Style::default().fg(t.error),
        )
    } else if app.busy {
        (spinner(app).to_string(), t.accent_alt, t.base())
    } else {
        ("\u{25cf}".to_string(), t.success, t.base())
    };

    let mut chips: Vec<Span> = vec![Span::raw(" ")];
    for (key, desc) in key_hints(app) {
        chips.push(Span::styled(
            format!(" {key} "),
            Style::default()
                .fg(t.accent)
                .bg(t.surface)
                .add_modifier(Modifier::BOLD),
        ));
        chips.push(Span::styled(format!(" {desc}  "), t.dim()));
    }

    let lines = vec![
        Line::from(vec![
            Span::raw(" "),
            Span::styled(dot, Style::default().fg(dot_color)),
            Span::raw(" "),
            Span::styled(app.status_line.clone(), text_style),
        ]),
        Line::from(chips),
    ];
    frame.render_widget(Paragraph::new(lines).style(t.base()), area);
}
