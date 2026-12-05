use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell, Gauge, List, ListItem, ListState, Paragraph, Row, Table, TableState,
    Tabs, Wrap,
};

use crate::model::MangaStatus;
use crate::tui::state::{
    ActiveTab, AppState, BrowseMode, BrowsePane, DetailView, InputMode, JobStatus,
};

/// Renders the entire Dmanga interactive TUI frame.
pub fn render(frame: &mut Frame, app: &AppState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Top header & tab bar
            Constraint::Min(10),   // Main workspace
            Constraint::Length(2), // Status line + keybindings
        ])
        .split(frame.area());

    render_header(frame, app, chunks[0]);

    match app.tab {
        ActiveTab::Browse => {
            if let Some(detail) = &app.detail {
                render_detail_view(frame, app, detail, chunks[1]);
            } else {
                render_browse_view(frame, app, chunks[1]);
            }
        }
        ActiveTab::Extensions => render_extensions_view(frame, app, chunks[1]),
        ActiveTab::Downloads => render_downloads_view(frame, app, chunks[1]),
    }

    render_footer(frame, app, chunks[2]);
}

fn render_header(frame: &mut Frame, app: &AppState, area: Rect) {
    let active_jobs = app.active_job_count();
    let dl_title = if active_jobs > 0 {
        format!("[3] Downloads ({active_jobs} active)")
    } else {
        format!("[3] Downloads ({})", app.jobs.len())
    };
    let titles = vec![
        Line::from("[1] Browse"),
        Line::from(format!("[2] Extensions ({})", app.installed.len())),
        Line::from(dl_title),
    ];
    let selected = match app.tab {
        ActiveTab::Browse => 0,
        ActiveTab::Extensions => 1,
        ActiveTab::Downloads => 2,
    };

    let busy_badge = if app.busy { " [WORKING]" } else { "" };
    let tabs = Tabs::new(titles)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" DMANGA v2{busy_badge} ")),
        )
        .select(selected)
        .style(Style::default().fg(Color::Gray))
        .highlight_style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
    frame.render_widget(tabs, area);
}

fn render_browse_view(frame: &mut Frame, app: &AppState, area: Rect) {
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(28), Constraint::Percentage(72)])
        .split(area);

    // Left pane: Installed sources
    let left_border = if app.browse_pane == BrowsePane::Sources {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    if app.installed.is_empty() {
        let empty = Paragraph::new(
            "No extensions installed yet.\n\nPress [2] to open Extensions,\nsearch and press Enter to install.",
        )
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(left_border)
                .title(" Installed Sources "),
        )
        .wrap(Wrap { trim: true });
        frame.render_widget(empty, panes[0]);
    } else {
        let items: Vec<ListItem> = app
            .installed
            .iter()
            .map(|ext| {
                let is_active = app.active_pkg.as_deref() == Some(ext.package_name.as_str());
                let marker = if is_active { "* " } else { "  " };
                ListItem::new(format!("{marker}{} (v{})", ext.name, ext.version_name))
            })
            .collect();

        let list = List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(left_border)
                    .title(" Installed Sources "),
            )
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("> ");
        let mut state = ListState::default().with_selected(Some(app.selected_installed_idx));
        frame.render_stateful_widget(list, panes[0], &mut state);
    }

    // Right pane: Search bar + Manga results
    let right_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(5)])
        .split(panes[1]);

    let search_border = if app.input_mode == InputMode::SearchManga {
        Style::default().fg(Color::Yellow)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let cursor = if app.input_mode == InputMode::SearchManga {
        "_"
    } else {
        ""
    };
    let search_box = Paragraph::new(format!("{}{cursor}", app.search_input)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(search_border)
            .title(" Search (press '/' to type, Enter to submit) "),
    );
    frame.render_widget(search_box, right_chunks[0]);

    let right_border = if app.browse_pane == BrowsePane::Results {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let mode_label = match app.browse_mode {
        BrowseMode::Popular => "Popular",
        BrowseMode::Latest => "Latest",
        BrowseMode::Search => "Search",
    };
    let src_label = app
        .active_source
        .as_ref()
        .map(|s| format!("{} ({})", s.name, s.lang))
        .unwrap_or_else(|| "None".to_string());
    let title = format!(
        " {mode_label} | {src_label} | Page {} {} ",
        app.browse_page,
        if app.browse_has_next { "[n: next]" } else { "" }
    );

    if app.browse_results.is_empty() {
        let placeholder = Paragraph::new(
            "Select an installed extension on the left and press Enter to load Popular manga.",
        )
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(right_border)
                .title(title),
        )
        .wrap(Wrap { trim: true });
        frame.render_widget(placeholder, right_chunks[1]);
    } else {
        let items: Vec<ListItem> = app
            .browse_results
            .iter()
            .enumerate()
            .map(|(i, m)| ListItem::new(format!("{:>2}. {}", i + 1, m.title)))
            .collect();
        let list = List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(right_border)
                    .title(title),
            )
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("> ");
        let mut state = ListState::default().with_selected(Some(app.selected_result_idx));
        frame.render_stateful_widget(list, right_chunks[1], &mut state);
    }
}

fn render_detail_view(frame: &mut Frame, app: &AppState, detail: &DetailView, area: Rect) {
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

    // Top metadata card
    let status_style = match detail.manga.status {
        MangaStatus::Ongoing => Style::default().fg(Color::Green).add_modifier(Modifier::BOLD),
        MangaStatus::Completed | MangaStatus::PublishingFinished => {
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
        }
        MangaStatus::OnHiatus => Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
        MangaStatus::Cancelled => Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        _ => Style::default().fg(Color::Gray),
    };

    let genres = if detail.manga.genres.is_empty() {
        "-".to_string()
    } else {
        detail
            .manga
            .genres
            .iter()
            .map(|g| format!("[{g}]"))
            .collect::<Vec<_>>()
            .join(" ")
    };

    let meta_lines = vec![
        Line::from(vec![
            Span::styled("Status : ", Style::default().fg(Color::DarkGray)),
            Span::styled(detail.manga.status.to_string(), status_style),
            Span::raw("   "),
            Span::styled("Source : ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!("{} ({})", detail.source.name, detail.source.lang)),
        ]),
        Line::from(vec![
            Span::styled("Author : ", Style::default().fg(Color::DarkGray)),
            Span::raw(detail.manga.author.as_deref().unwrap_or("-")),
            Span::raw("   "),
            Span::styled("Artist : ", Style::default().fg(Color::DarkGray)),
            Span::raw(detail.manga.artist.as_deref().unwrap_or("-")),
        ]),
        Line::from(vec![
            Span::styled("Genres : ", Style::default().fg(Color::DarkGray)),
            Span::styled(genres, Style::default().fg(Color::Yellow)),
        ]),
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

    let meta = Paragraph::new(meta_lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(format!(" < Esc | {} (J/K: scroll synopsis) ", detail.manga.title)),
        )
        .wrap(Wrap { trim: true })
        .scroll((detail.synopsis_scroll, 0));
    frame.render_widget(meta, chunks[0]);

    let chapters_area = if app.input_mode == InputMode::ChapterRange {
        let range_box = Paragraph::new(format!("{}_", app.range_input)).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Yellow))
                .title(" Chapter Range (e.g. '1-10', '1,5,10-15', 'latest 5' | Enter to apply, Esc to cancel) "),
        );
        frame.render_widget(range_box, chunks[1]);
        chunks[2]
    } else {
        chunks[1]
    };

    let ch_title = format!(
        " Chapters ({} total | {} selected) [Space: toggle | a: all | r: range | d: download] ",
        detail.chapters.len(),
        detail.checked_indices.len()
    );

    let items: Vec<ListItem> = detail
        .chapters
        .iter()
        .enumerate()
        .map(|(idx, ch)| {
            let mark = if detail.checked_indices.contains(&idx) {
                "[x]"
            } else {
                "[ ]"
            };
            let scan = ch.scanlator.as_deref().unwrap_or("-");
            ListItem::new(format!("{mark} {}  | {scan}", ch.name))
        })
        .collect();

    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL).title(ch_title))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(detail.selected_chapter_idx));
    frame.render_stateful_widget(list, chapters_area, &mut state);
}

fn render_extensions_view(frame: &mut Frame, app: &AppState, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(6)])
        .split(area);

    let filter_border = if app.input_mode == InputMode::FilterExtensions {
        Style::default().fg(Color::Yellow)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let cursor = if app.input_mode == InputMode::FilterExtensions {
        "_"
    } else {
        ""
    };
    let filter_bar = Paragraph::new(format!(
        "Filter: {}{cursor}   |   Lang [l]: {}   |   View [f]: {}",
        app.ext_filter_input,
        app.active_lang_filter(),
        app.ext_filter_mode.label()
    ))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(filter_border)
            .title(" Extensions Catalog [/ filter | Enter/i install | u update | U update all | x remove | R sync] "),
    );
    frame.render_widget(filter_bar, chunks[0]);

    let filtered = app.filtered_extensions();
    let rows: Vec<Row> = filtered
        .iter()
        .map(|ext| {
            let status_cell = match app.find_installed(&ext.package_name) {
                Some(inst) if ext.version_code_num() > inst.version_code => {
                    Cell::from("update").style(Style::default().fg(Color::Yellow))
                }
                Some(_) => Cell::from("installed").style(Style::default().fg(Color::Green)),
                None => Cell::from("available").style(Style::default().fg(Color::DarkGray)),
            };
            Row::new(vec![
                Cell::from(ext.name.clone()),
                Cell::from(ext.version_name.clone()),
                Cell::from(ext.languages().join(",")),
                status_cell,
                Cell::from(ext.package_name.clone()),
            ])
        })
        .collect();

    let header = Row::new(vec!["Name", "Version", "Langs", "Status", "Package"])
        .style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
        .bottom_margin(1);

    let table = Table::new(
        rows,
        [
            Constraint::Percentage(24),
            Constraint::Length(10),
            Constraint::Length(12),
            Constraint::Length(11),
            Constraint::Percentage(43),
        ],
    )
    .header(header)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!(" Matching Extensions: {} ", filtered.len())),
    )
    .row_highlight_style(
        Style::default()
            .bg(Color::DarkGray)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )
    .highlight_symbol("> ");

    let mut state = TableState::default().with_selected(if filtered.is_empty() {
        None
    } else {
        Some(app.selected_ext_idx.min(filtered.len() - 1))
    });
    frame.render_stateful_widget(table, chunks[1], &mut state);
}

fn render_downloads_view(frame: &mut Frame, app: &AppState, area: Rect) {
    if app.jobs.is_empty() {
        let empty = Paragraph::new(
            "Download queue is empty.\n\nGo to [1] Browse, open a manga, select chapters with Space/r, and press 'd' to download.",
        )
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Download Queue "),
        )
        .wrap(Wrap { trim: true });
        frame.render_widget(empty, area);
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(6), Constraint::Length(5)])
        .split(area);

    let items: Vec<ListItem> = app
        .jobs
        .iter()
        .map(|job| {
            let status_str = match &job.status {
                JobStatus::Queued => "QUEUED".to_string(),
                JobStatus::FetchingPages => "FETCHING PAGES".to_string(),
                JobStatus::Downloading => {
                    format!("DOWNLOADING {}/{}", job.done_pages, job.total_pages)
                }
                JobStatus::Done => format!(
                    "DONE ({}/{} ok, {} skipped, {} failed)",
                    job.done_pages, job.total_pages, job.skipped_pages, job.failed_pages
                ),
                JobStatus::Failed(err) => format!("FAILED: {err}"),
            };
            ListItem::new(format!(
                "[#{}] {} - {} | {}",
                job.id, job.manga_title, job.chapter_name, status_str
            ))
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" Download Queue ({} jobs) ", app.jobs.len())),
        )
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.selected_job_idx));
    frame.render_stateful_widget(list, chunks[0], &mut state);

    if let Some(selected) = app.jobs.get(app.selected_job_idx) {
        let ratio = if selected.total_pages > 0 {
            (selected.done_pages as f64 / selected.total_pages as f64).clamp(0.0, 1.0)
        } else if matches!(selected.status, JobStatus::Done) {
            1.0
        } else {
            0.0
        };
        let label = format!(
            "{}/{} pages -> {}",
            selected.done_pages,
            selected.total_pages,
            selected.output_dir.display()
        );
        let gauge = Gauge::default()
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(format!(" {} - {} ", selected.manga_title, selected.chapter_name)),
            )
            .gauge_style(Style::default().fg(Color::Cyan))
            .ratio(ratio)
            .label(label);
        frame.render_widget(gauge, chunks[1]);
    }
}

fn render_footer(frame: &mut Frame, app: &AppState, area: Rect) {
    let hint = match app.tab {
        ActiveTab::Browse if app.detail.is_some() => {
            "j/k: chapter | Space: select | a: all | r: range | d: download | J/K: synopsis | Esc: back | q: quit"
        }
        ActiveTab::Browse => {
            "1/2/3: tabs | Tab: switch pane | j/k: move | Enter: open | /: search | p: popular | L: latest | n/b: page | q: quit"
        }
        ActiveTab::Extensions => {
            "1/2/3: tabs | j/k: move | /: filter | l: lang | f: status | Enter/i: install | u/U: update | x: remove | R: sync | q: quit"
        }
        ActiveTab::Downloads => "1/2/3: tabs | j/k: select job | q: quit",
    };

    let lines = vec![
        Line::from(Span::styled(
            format!(" {}", app.status_line),
            Style::default().fg(Color::Yellow),
        )),
        Line::from(Span::styled(
            format!(" {hint}"),
            Style::default().fg(Color::DarkGray),
        )),
    ];
    frame.render_widget(Paragraph::new(lines), area);
}
