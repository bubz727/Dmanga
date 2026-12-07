use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Wrap};

use crate::model::MangaStatus;
use crate::tui::state::{AppState, DetailView, InputMode};
use crate::tui::theme::Theme;
use crate::tui::ui::widgets::{SELECT_SYMBOL, chip, panel, title_line};

fn status_color(t: &Theme, status: MangaStatus) -> Color {
    match status {
        MangaStatus::Ongoing => t.success,
        MangaStatus::Completed | MangaStatus::PublishingFinished => t.accent,
        MangaStatus::OnHiatus => t.warning,
        MangaStatus::Cancelled => t.error,
        _ => t.muted,
    }
}

pub fn render_detail_view(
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

    const MAX_VISIBLE_GENRES: usize = 12;

    let badge_color = status_color(t, detail.manga.status);
    let mut genre_spans: Vec<Span> = vec![Span::styled("Genres  ", t.dim())];
    if detail.manga.genres.is_empty() {
        genre_spans.push(Span::styled("-", t.dim()));
    } else {
        for g in detail.manga.genres.iter().take(MAX_VISIBLE_GENRES) {
            genre_spans.push(chip(t, g.clone(), t.accent_alt));
            genre_spans.push(Span::raw(" "));
        }
        let remaining = detail.manga.genres.len().saturating_sub(MAX_VISIBLE_GENRES);
        if remaining > 0 {
            genre_spans.push(Span::styled(format!("and +{remaining} more"), t.dim()));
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

    let visible_indices = detail.visible_chapter_indices();
    let sort_label = if detail.chapters_asc { "Asc" } else { "Desc" };
    let count_label = if detail.active_scanlator().is_some() {
        format!(
            "{}/{} shown  {} selected ",
            visible_indices.len(),
            detail.chapters.len(),
            detail.checked_indices.len()
        )
    } else {
        format!(
            "{} total  {} selected ",
            detail.chapters.len(),
            detail.checked_indices.len()
        )
    };
    let mut title_spans = vec![
        Span::styled(" Chapters ", t.heading()),
        Span::styled(count_label, t.dim()),
        chip(t, sort_label, t.accent_alt),
    ];
    if !detail.scanlators.is_empty() {
        let (filter_label, filter_color) = match detail.active_scanlator() {
            Some(name) => (name, t.accent),
            None => ("All", t.muted),
        };
        title_spans.push(Span::raw(" "));
        title_spans.push(chip(t, filter_label, filter_color));
    }
    title_spans.push(Span::raw(" "));
    let ch_title = Line::from(title_spans);

    let items: Vec<ListItem> = visible_indices
        .iter()
        .filter_map(|&real_idx| {
            let ch = detail.chapters.get(real_idx)?;
            let checked = detail.checked_indices.contains(&real_idx);
            let mark = if checked {
                Span::styled("[x] ", Style::default().fg(t.success))
            } else {
                Span::styled("[ ] ", t.dim())
            };
            let mut spans = vec![mark, Span::raw(ch.name.clone())];
            if let Some(scan) = ch.scanlator.as_deref() {
                spans.push(Span::styled(format!("   {scan}"), t.dim()));
            }
            Some(ListItem::new(Line::from(spans)))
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
    let selected = if visible_indices.is_empty() {
        None
    } else {
        Some(detail.selected_chapter_idx.min(visible_indices.len() - 1))
    };
    let mut state = ListState::default().with_selected(selected);
    frame.render_stateful_widget(list, chapters_area, &mut state);
}
