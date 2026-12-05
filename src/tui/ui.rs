use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, Clear, Gauge, List, ListItem, ListState, Padding, Paragraph,
    Row, Table, TableState, Wrap,
};

use crate::model::{FilterItem, MangaStatus};
use crate::tui::filters::{flatten_filters, get_filter};
use crate::tui::state::{
    ActiveTab, AppState, BrowseMode, BrowsePane, DetailView, DownloadJob, InputMode, JobStatus,
};
use crate::tui::theme::Theme;

const SPINNER: [&str; 10] = [
    "\u{280b}", "\u{2819}", "\u{2839}", "\u{2838}", "\u{283c}", "\u{2834}", "\u{2826}", "\u{2827}",
    "\u{2807}", "\u{280f}",
];
const SELECT_SYMBOL: &str = "\u{258c} ";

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
    }

    render_footer(frame, app, &t, chunks[2]);
}

fn spinner(app: &AppState) -> &'static str {
    SPINNER[(app.anim_ms() / 80) as usize % SPINNER.len()]
}

/// Builds a one-line animated bar: a bright head sweeping across a dim rail.
fn shimmer_spans(t: &Theme, width: usize, ms: u128) -> Vec<Span<'static>> {
    let span = width + 12;
    let head = ((ms / 40) as usize % span) as isize - 6;
    (0..width)
        .map(|i| {
            let d = (i as isize - head).abs();
            if d <= 1 {
                Span::styled("\u{2501}", Style::default().fg(t.accent_alt))
            } else if d <= 4 {
                Span::styled("\u{2501}", Style::default().fg(t.accent))
            } else {
                Span::styled("\u{2500}", Style::default().fg(t.surface))
            }
        })
        .collect()
}

fn panel<'a>(t: &Theme, title: Line<'a>, focused: bool) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(t.border(focused))
        .title(title)
        .padding(Padding::horizontal(1))
        .style(t.base())
}

fn title_line<'a>(t: &Theme, text: impl Into<String>, focused: bool) -> Line<'a> {
    let style = if focused { t.heading() } else { t.dim() };
    Line::from(Span::styled(format!(" {} ", text.into()), style))
}

fn chip<'a>(t: &Theme, text: impl Into<String>, color: ratatui::style::Color) -> Span<'a> {
    Span::styled(
        format!(" {} ", text.into()),
        Style::default().fg(color).bg(t.surface),
    )
}

/// Centered loading indicator: spinner, message, and a sweeping bar.
fn render_loading(
    frame: &mut Frame,
    app: &AppState,
    t: &Theme,
    area: Rect,
    title: Line<'_>,
    message: &str,
) {
    let block = panel(t, title, true);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height < 3 || inner.width < 12 {
        return;
    }
    let bar_width = (inner.width as usize).saturating_sub(8).clamp(8, 40);
    let top = inner.y + (inner.height - 3) / 2;
    let rect = Rect::new(inner.x, top, inner.width, 3);
    let lines = vec![
        Line::from(vec![
            Span::styled(spinner(app), Style::default().fg(t.accent_alt)),
            Span::raw("  "),
            Span::styled(message.to_string(), t.base()),
        ]),
        Line::from(""),
        Line::from(shimmer_spans(t, bar_width, app.anim_ms())),
    ];
    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), rect);
}

fn render_empty(frame: &mut Frame, t: &Theme, area: Rect, title: Line<'_>, lines: Vec<Line<'_>>) {
    let block = panel(t, title, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let height = (lines.len() as u16).min(inner.height);
    if height == 0 {
        return;
    }
    let top = inner.y + (inner.height - height) / 2;
    let rect = Rect::new(inner.x, top, inner.width, height);
    frame.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true }),
        rect,
    );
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
    let tabs: [(&str, Option<String>, ActiveTab); 3] = [
        ("Browse", None, ActiveTab::Browse),
        (
            "Extensions",
            Some(app.installed.len().to_string()),
            ActiveTab::Extensions,
        ),
        ("Downloads", download_badge, ActiveTab::Downloads),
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

    let mut right: Vec<Span> = Vec::new();
    if app.busy {
        right.push(Span::styled(
            format!("{} working", spinner(app)),
            Style::default().fg(t.accent_alt),
        ));
        right.push(Span::raw("   "));
    }
    right.push(Span::styled("t ", Style::default().fg(t.accent)));
    right.push(Span::styled(format!("{} ", t.name), t.dim()));
    frame.render_widget(
        Paragraph::new(Line::from(right)).alignment(Alignment::Right),
        rows[0],
    );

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
            } else {
                if let Some(src) = &app.active_source {
                    parts.push(format!("{} ({})", src.name, src.lang));
                }
                parts.push(match app.browse_mode {
                    BrowseMode::Popular => "Popular".to_string(),
                    BrowseMode::Latest => "Latest".to_string(),
                    BrowseMode::Search => format!("Search \"{}\"", app.search_input.trim()),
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

fn render_browse_view(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    let right_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(5)])
        .split(area);

    let searching = app.input_mode == InputMode::SearchManga;
    let search_content = if searching {
        Line::from(vec![
            Span::styled("/ ", Style::default().fg(t.accent)),
            Span::raw(app.search_input.clone()),
            Span::styled("\u{2588}", Style::default().fg(t.accent_alt)),
        ])
    } else if app.search_input.is_empty() {
        Line::from(vec![
            Span::styled("/ ", Style::default().fg(t.accent)),
            Span::styled("search the active source", t.dim()),
        ])
    } else {
        Line::from(vec![
            Span::styled("/ ", Style::default().fg(t.accent)),
            Span::raw(app.search_input.clone()),
        ])
    };
    let search_box = Paragraph::new(search_content).block(panel(
        t,
        title_line(t, "Search", searching),
        searching,
    ));
    frame.render_widget(search_box, right_chunks[0]);

    let results_focused = app.browse_pane == BrowsePane::Results;
    let mode_pills = |mode: BrowseMode, label: &'static str| -> Span<'static> {
        if app.browse_mode == mode {
            Span::styled(
                format!(" {label} "),
                Style::default()
                    .fg(t.bg)
                    .bg(t.accent)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(format!(" {label} "), t.dim())
        }
    };
    let src_label = app
        .active_source
        .as_ref()
        .map(|s| format!("{} ({})", s.name, s.lang))
        .unwrap_or_else(|| "no source".to_string());
    let mut title_spans = vec![
        Span::raw(" "),
        mode_pills(BrowseMode::Popular, "Popular"),
        mode_pills(BrowseMode::Latest, "Latest"),
        mode_pills(BrowseMode::Search, "Search"),
    ];
    if app.has_active_filters() {
        title_spans.push(Span::raw(" "));
        title_spans.push(chip(t, "filtered", t.accent_alt));
    }
    title_spans.push(Span::styled(
        format!("  {src_label}  page {}", app.browse_page),
        t.dim(),
    ));
    if app.browse_has_next {
        title_spans.push(Span::styled("  n: next ", Style::default().fg(t.accent)));
    } else {
        title_spans.push(Span::raw(" "));
    }
    let results_title = Line::from(title_spans);

    if app.busy && !app.installed.is_empty() {
        render_loading(
            frame,
            app,
            t,
            right_chunks[1],
            results_title,
            &app.status_line,
        );
    } else if app.browse_results.is_empty() {
        render_empty(
            frame,
            t,
            right_chunks[1],
            results_title,
            vec![
                Line::from(Span::styled("Nothing to show yet", t.heading())),
                Line::from(""),
                Line::from(Span::styled(
                    "Pick a source from the list and press Enter to load popular manga.",
                    t.dim(),
                )),
            ],
        );
    } else {
        let items: Vec<ListItem> = app
            .browse_results
            .iter()
            .enumerate()
            .map(|(i, m)| {
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{:>3}  ", i + 1), t.dim()),
                    Span::raw(m.title.clone()),
                ]))
            })
            .collect();
        let list = List::new(items)
            .block(panel(t, results_title, results_focused))
            .highlight_style(t.selected())
            .highlight_symbol(SELECT_SYMBOL);
        let mut state = ListState::default().with_selected(Some(app.selected_result_idx));
        frame.render_stateful_widget(list, right_chunks[1], &mut state);
    }

    if app.browse_pane == BrowsePane::Sources {
        render_source_picker(frame, app, t, area);
    } else if matches!(
        app.input_mode,
        InputMode::FilterPopup | InputMode::FilterText
    ) {
        render_filter_popup(frame, app, t, area);
    }
}

fn render_filter_popup(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    let popup = centered_rect(area, 68, 76);
    frame.render_widget(Clear, popup);

    let src_name = app
        .active_source
        .as_ref()
        .map(|s| s.name.as_str())
        .unwrap_or("Source");
    let editing_text = app.input_mode == InputMode::FilterText;
    let title = Line::from(vec![
        Span::styled(format!(" Filters: {src_name} "), t.heading()),
        Span::styled(
            if editing_text {
                "editing text  Enter: done "
            } else {
                "Space: toggle  h/l: change  a: apply  r: reset "
            },
            t.dim(),
        ),
    ]);

    let rows = flatten_filters(&app.source_filters, &app.expanded_filter_groups);
    if rows.is_empty() {
        render_empty(
            frame,
            t,
            popup,
            title,
            vec![Line::from(Span::styled(
                "This source does not expose any filters.",
                t.dim(),
            ))],
        );
        return;
    }

    let items: Vec<ListItem> = rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let indent = if row.indent > 0 { "  " } else { "" };
            let is_editing_row = editing_text && row_idx == app.filter_selected_idx;
            let line = match get_filter(&app.source_filters, row.path) {
                Some(FilterItem::Header { name }) => Line::from(vec![
                    Span::raw(indent),
                    Span::styled(name.clone(), t.heading()),
                ]),
                Some(FilterItem::Separator { .. }) => Line::from(vec![
                    Span::raw(indent),
                    Span::styled("\u{2500}".repeat(28), t.dim()),
                ]),
                Some(FilterItem::Text { name, state }) => {
                    let mut spans = vec![
                        Span::raw(indent),
                        Span::styled(format!("{name}: "), t.dim()),
                    ];
                    if is_editing_row {
                        spans.push(Span::styled(state.clone(), Style::default().fg(t.accent)));
                        spans.push(Span::styled("\u{2588}", Style::default().fg(t.accent_alt)));
                    } else if state.is_empty() {
                        spans.push(Span::styled("(empty)", t.dim()));
                    } else {
                        spans.push(Span::raw(state.clone()));
                    }
                    Line::from(spans)
                }
                Some(FilterItem::CheckBox { name, state }) => {
                    let mark = if *state {
                        Span::styled("[x] ", Style::default().fg(t.success))
                    } else {
                        Span::styled("[ ] ", t.dim())
                    };
                    Line::from(vec![Span::raw(indent), mark, Span::raw(name.clone())])
                }
                Some(FilterItem::TriState { name, state }) => {
                    let mark = match *state {
                        1 => Span::styled("[+] ", Style::default().fg(t.success)),
                        2 => Span::styled("[-] ", Style::default().fg(t.error)),
                        _ => Span::styled("[ ] ", t.dim()),
                    };
                    Line::from(vec![Span::raw(indent), mark, Span::raw(name.clone())])
                }
                Some(FilterItem::Select {
                    name,
                    values,
                    state,
                }) => {
                    let val = values.get(*state).map(String::as_str).unwrap_or("-");
                    Line::from(vec![
                        Span::raw(indent),
                        Span::styled(format!("{name}: "), t.dim()),
                        Span::styled(format!("< {val} >"), Style::default().fg(t.accent)),
                    ])
                }
                Some(FilterItem::Sort {
                    name,
                    values,
                    index,
                    ascending,
                }) => {
                    let val = index
                        .and_then(|i| values.get(i))
                        .map(String::as_str)
                        .unwrap_or("Default");
                    let arrow = if index.is_none() {
                        ""
                    } else if *ascending {
                        " \u{25b2}"
                    } else {
                        " \u{25bc}"
                    };
                    Line::from(vec![
                        Span::raw(indent),
                        Span::styled(format!("{name}: "), t.dim()),
                        Span::styled(
                            format!("< {val}{arrow} >"),
                            Style::default().fg(t.accent_alt),
                        ),
                    ])
                }
                Some(FilterItem::Group { name, items }) => {
                    let caret = if row.expanded {
                        "\u{25be} "
                    } else {
                        "\u{25b8} "
                    };
                    Line::from(vec![
                        Span::raw(indent),
                        Span::styled(caret, Style::default().fg(t.accent)),
                        Span::styled(name.clone(), t.base()),
                        Span::styled(format!("  ({})", items.len()), t.dim()),
                    ])
                }
                None => Line::from(""),
            };
            ListItem::new(line)
        })
        .collect();

    let list = List::new(items)
        .block(panel(t, title, true))
        .highlight_style(t.selected())
        .highlight_symbol(SELECT_SYMBOL);
    let selected = app.filter_selected_idx.min(rows.len() - 1);
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_stateful_widget(list, popup, &mut state);
}

/// Returns a rectangle centered in `area` covering the given percentages of its size.
fn centered_rect(area: Rect, percent_x: u16, percent_y: u16) -> Rect {
    let width = area.width * percent_x / 100;
    let height = area.height * percent_y / 100;
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

fn render_source_picker(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    let popup = centered_rect(area, 56, 60);
    frame.render_widget(Clear, popup);
    let sources_title = title_line(t, format!("Switch source ({})", app.installed.len()), true);

    if app.installed.is_empty() {
        if app.busy {
            render_loading(frame, app, t, popup, sources_title, "Loading catalog");
        } else {
            render_empty(
                frame,
                t,
                popup,
                sources_title,
                vec![
                    Line::from(Span::styled("No extensions installed", t.heading())),
                    Line::from(""),
                    Line::from(Span::styled(
                        "Press 2, pick an extension and press Enter to install it.",
                        t.dim(),
                    )),
                ],
            );
        }
    } else {
        let items: Vec<ListItem> = app
            .installed
            .iter()
            .map(|ext| {
                let is_active = app.active_pkg.as_deref() == Some(ext.package_name.as_str());
                let marker = if is_active {
                    Span::styled("\u{25cf} ", Style::default().fg(t.success))
                } else {
                    Span::styled("\u{25cb} ", t.dim())
                };
                ListItem::new(Line::from(vec![
                    marker,
                    Span::raw(ext.name.clone()),
                    Span::styled(format!("  v{}", ext.version_name), t.dim()),
                ]))
            })
            .collect();
        let list = List::new(items)
            .block(panel(t, sources_title, true))
            .highlight_style(t.selected())
            .highlight_symbol(SELECT_SYMBOL);
        let mut state = ListState::default().with_selected(Some(app.selected_installed_idx));
        frame.render_stateful_widget(list, popup, &mut state);
    }
}

fn status_color(t: &Theme, status: MangaStatus) -> ratatui::style::Color {
    match status {
        MangaStatus::Ongoing => t.success,
        MangaStatus::Completed | MangaStatus::PublishingFinished => t.accent,
        MangaStatus::OnHiatus => t.warning,
        MangaStatus::Cancelled => t.error,
        _ => t.muted,
    }
}

fn render_detail_view(
    frame: &mut Frame,
    app: &AppState,
    t: &Theme,
    detail: &DetailView,
    area: Rect,
) {
    let constraints = if app.input_mode == InputMode::ChapterRange {
        vec![
            Constraint::Length(10),
            Constraint::Length(3),
            Constraint::Min(6),
        ]
    } else {
        vec![Constraint::Length(10), Constraint::Min(6)]
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    let badge_color = status_color(t, detail.manga.status);
    let mut genre_spans: Vec<Span> = vec![Span::styled("Genres  ", t.dim())];
    if detail.manga.genres.is_empty() {
        genre_spans.push(Span::styled("-", t.dim()));
    } else {
        for g in &detail.manga.genres {
            genre_spans.push(chip(t, g.clone(), t.accent_alt));
            genre_spans.push(Span::raw(" "));
        }
    }

    let meta_lines = vec![
        Line::from(vec![
            Span::styled("Status  ", t.dim()),
            Span::styled(
                format!(" {} ", detail.manga.status),
                Style::default()
                    .fg(t.bg)
                    .bg(badge_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("   Source  ", t.dim()),
            Span::raw(format!("{} ({})", detail.source.name, detail.source.lang)),
        ]),
        Line::from(vec![
            Span::styled("Author  ", t.dim()),
            Span::raw(detail.manga.author.as_deref().unwrap_or("-").to_string()),
            Span::styled("   Artist  ", t.dim()),
            Span::raw(detail.manga.artist.as_deref().unwrap_or("-").to_string()),
        ]),
        Line::from(genre_spans),
        Line::from(""),
        Line::from(
            detail
                .manga
                .description
                .as_deref()
                .unwrap_or("No synopsis available.")
                .replace('\r', ""),
        ),
    ];

    let title = Line::from(vec![
        Span::styled(" esc ", Style::default().fg(t.accent).bg(t.surface)),
        Span::styled(format!(" {} ", detail.manga.title), t.heading()),
    ]);
    let meta = Paragraph::new(meta_lines)
        .block(panel(t, title, true))
        .wrap(Wrap { trim: true })
        .scroll((detail.synopsis_scroll, 0));
    frame.render_widget(meta, chunks[0]);

    let chapters_area = if app.input_mode == InputMode::ChapterRange {
        let range_box = Paragraph::new(Line::from(vec![
            Span::styled("range ", Style::default().fg(t.accent)),
            Span::raw(app.range_input.clone()),
            Span::styled("\u{2588}", Style::default().fg(t.accent_alt)),
        ]))
        .block(panel(
            t,
            title_line(t, "Range: 1-10, 1,5,10-15, latest 5", true),
            true,
        ));
        frame.render_widget(range_box, chunks[1]);
        chunks[2]
    } else {
        chunks[1]
    };

    let ch_title = Line::from(vec![
        Span::styled(" Chapters ", t.heading()),
        Span::styled(
            format!(
                "{} total  {} selected ",
                detail.chapters.len(),
                detail.checked_indices.len()
            ),
            t.dim(),
        ),
    ]);

    let items: Vec<ListItem> = detail
        .chapters
        .iter()
        .enumerate()
        .map(|(idx, ch)| {
            let checked = detail.checked_indices.contains(&idx);
            let mark = if checked {
                Span::styled("[x] ", Style::default().fg(t.success))
            } else {
                Span::styled("[ ] ", t.dim())
            };
            let mut spans = vec![mark, Span::raw(ch.name.clone())];
            if let Some(scan) = ch.scanlator.as_deref() {
                spans.push(Span::styled(format!("   {scan}"), t.dim()));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(items)
        .block(panel(
            t,
            ch_title,
            !matches!(app.input_mode, InputMode::ChapterRange),
        ))
        .highlight_style(t.selected())
        .highlight_symbol(SELECT_SYMBOL);
    let mut state = ListState::default().with_selected(Some(detail.selected_chapter_idx));
    frame.render_stateful_widget(list, chapters_area, &mut state);
}

fn render_extensions_view(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(6)])
        .split(area);

    let filtering = app.input_mode == InputMode::FilterExtensions;
    let mut filter_spans = vec![Span::styled("/ ", Style::default().fg(t.accent))];
    if filtering {
        filter_spans.push(Span::raw(app.ext_filter_input.clone()));
        filter_spans.push(Span::styled("\u{2588}", Style::default().fg(t.accent_alt)));
    } else if app.ext_filter_input.is_empty() {
        filter_spans.push(Span::styled("filter by name or package", t.dim()));
    } else {
        filter_spans.push(Span::raw(app.ext_filter_input.clone()));
    }
    filter_spans.push(Span::raw("   "));
    filter_spans.push(Span::styled("l ", Style::default().fg(t.accent)));
    filter_spans.push(chip(t, app.active_lang_filter(), t.fg));
    filter_spans.push(Span::raw("  "));
    filter_spans.push(Span::styled("f ", Style::default().fg(t.accent)));
    filter_spans.push(chip(t, app.ext_filter_mode.label(), t.fg));
    let filter_bar = Paragraph::new(Line::from(filter_spans)).block(panel(
        t,
        title_line(t, "Filter", filtering),
        filtering,
    ));
    frame.render_widget(filter_bar, chunks[0]);

    let filtered = app.filtered_extensions();
    let table_title = Line::from(vec![
        Span::styled(" Catalog ", t.heading()),
        Span::styled(format!("{} matching ", filtered.len()), t.dim()),
    ]);

    if app.catalog.is_empty() && app.busy {
        render_loading(frame, app, t, chunks[1], table_title, &app.status_line);
        return;
    }

    let rows: Vec<Row> = filtered
        .iter()
        .map(|ext| {
            let status_cell = match app.find_installed(&ext.package_name) {
                Some(inst) if ext.version_code_num() > inst.version_code => {
                    Cell::from("\u{25cf} update").style(Style::default().fg(t.warning))
                }
                Some(_) => Cell::from("\u{25cf} installed").style(Style::default().fg(t.success)),
                None => Cell::from("\u{25cb} available").style(t.dim()),
            };
            Row::new(vec![
                Cell::from(ext.name.clone()),
                Cell::from(ext.version_name.clone()).style(t.dim()),
                Cell::from(ext.languages().join(",")).style(Style::default().fg(t.accent_alt)),
                status_cell,
                Cell::from(ext.package_name.clone()).style(t.dim()),
            ])
        })
        .collect();

    let header = Row::new(vec!["Name", "Version", "Langs", "Status", "Package"])
        .style(t.heading())
        .bottom_margin(1);

    let table = Table::new(
        rows,
        [
            Constraint::Percentage(24),
            Constraint::Length(10),
            Constraint::Length(12),
            Constraint::Length(13),
            Constraint::Percentage(40),
        ],
    )
    .header(header)
    .block(panel(t, table_title, !filtering))
    .row_highlight_style(t.selected())
    .highlight_symbol(SELECT_SYMBOL);

    let mut state = TableState::default().with_selected(if filtered.is_empty() {
        None
    } else {
        Some(app.selected_ext_idx.min(filtered.len() - 1))
    });
    frame.render_stateful_widget(table, chunks[1], &mut state);
}

fn job_ratio(job: &DownloadJob) -> f64 {
    if job.total_pages > 0 {
        (job.done_pages as f64 / job.total_pages as f64).clamp(0.0, 1.0)
    } else if matches!(job.status, JobStatus::Done) {
        1.0
    } else {
        0.0
    }
}

fn job_color(t: &Theme, status: &JobStatus) -> ratatui::style::Color {
    match status {
        JobStatus::Queued => t.muted,
        JobStatus::FetchingPages => t.accent_alt,
        JobStatus::Downloading => t.accent,
        JobStatus::Done => t.success,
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

fn render_downloads_view(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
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
                JobStatus::Failed(err) => ("\u{25cf} failed".to_string(), err.clone()),
            };
            Row::new(vec![
                Cell::from(format!("#{}", job.id)).style(t.dim()),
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

    let table = Table::new(
        rows,
        [
            Constraint::Length(5),
            Constraint::Percentage(36),
            Constraint::Length(18),
            Constraint::Length(15),
            Constraint::Min(10),
        ],
    )
    .block(panel(
        t,
        Line::from(vec![
            Span::styled(" Download Queue ", t.heading()),
            Span::styled(
                format!(
                    "{} jobs, {} active ",
                    app.jobs.len(),
                    app.active_job_count()
                ),
                t.dim(),
            ),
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

/// Key hints shown as chips in the footer: `(key, description)`.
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
        return &[("j/k", "move"), ("Enter", "open source"), ("Esc", "close")];
    }
    match app.tab {
        ActiveTab::Browse if app.detail.is_some() => &[
            ("j/k", "move"),
            ("Space", "select"),
            ("a", "all"),
            ("r", "range"),
            ("d", "download"),
            ("J/K", "synopsis"),
            ("Esc", "back"),
            ("t", "theme"),
            ("q", "quit"),
        ],
        ActiveTab::Browse => &[
            ("1-3", "tabs"),
            ("s", "source"),
            ("j/k", "move"),
            ("Enter", "open"),
            ("/", "search"),
            ("f", "filters"),
            ("p", "popular"),
            ("L", "latest"),
            ("n/b", "page"),
            ("t", "theme"),
            ("q", "quit"),
        ],
        ActiveTab::Extensions => &[
            ("1-3", "tabs"),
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
            ("1-3", "tabs"),
            ("j/k", "select"),
            ("t", "theme"),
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
