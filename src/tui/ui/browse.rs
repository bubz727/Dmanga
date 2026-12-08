use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, List, ListItem, ListState, Paragraph};

use crate::model::FilterItem;
use crate::providers::{ProviderKind, provider_kind_for_id};
use crate::tui::filters::{flatten_filters, get_filter};
use crate::tui::state::{AppState, BrowseMode, BrowsePane, GlobalRow, InputMode};
use crate::tui::theme::Theme;
use crate::tui::ui::widgets::{
    SELECT_SYMBOL, centered_rect, chip, panel, render_empty, render_loading, title_line,
};

pub fn render_browse_view(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    let right_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(5)])
        .split(area);

    let searching = matches!(
        app.input_mode,
        InputMode::SearchManga | InputMode::GlobalSearch
    );
    let is_global_input = app.input_mode == InputMode::GlobalSearch
        || (app.input_mode != InputMode::SearchManga
            && app.browse_mode == BrowseMode::GlobalSearch);
    let prompt_prefix = if is_global_input { "g " } else { "/ " };
    let search_title = if is_global_input {
        "Global Search (All Installed Extensions)"
    } else {
        "Search"
    };
    let search_content = if searching {
        Line::from(vec![
            Span::styled(prompt_prefix, Style::default().fg(t.accent)),
            Span::raw(app.search_input.clone()),
            Span::styled("\u{2588}", Style::default().fg(t.accent_alt)),
        ])
    } else if app.search_input.is_empty() {
        Line::from(vec![
            Span::styled("/ ", Style::default().fg(t.accent)),
            Span::styled(
                "search active source  |  g: search all installed extensions",
                t.dim(),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled(prompt_prefix, Style::default().fg(t.accent)),
            Span::raw(app.search_input.clone()),
        ])
    };
    let search_box = Paragraph::new(search_content).block(panel(
        t,
        title_line(t, search_title, searching),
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
    let mut title_spans = vec![
        Span::raw(" "),
        mode_pills(BrowseMode::Popular, "Popular"),
        mode_pills(BrowseMode::Latest, "Latest"),
        mode_pills(BrowseMode::Search, "Search"),
        mode_pills(BrowseMode::GlobalSearch, "Global"),
    ];
    if app.browse_mode == BrowseMode::GlobalSearch {
        title_spans.push(Span::styled(
            format!(
                "  {}/{} extensions  {} hits ",
                app.global_search_done,
                app.global_search_total,
                app.global_total_hits()
            ),
            t.dim(),
        ));
    } else {
        let src_label = app
            .active_source
            .as_ref()
            .map(|s| format!("{} ({})", s.name, s.lang))
            .unwrap_or_else(|| "no source".to_string());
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
    }
    let results_title = Line::from(title_spans);

    if app.browse_mode == BrowseMode::GlobalSearch {
        if app.global_groups.is_empty() && app.busy {
            render_loading(
                frame,
                app,
                t,
                right_chunks[1],
                results_title,
                &app.status_line,
            );
        } else if app.global_groups.is_empty() {
            render_empty(
                frame,
                t,
                right_chunks[1],
                results_title,
                vec![
                    Line::from(Span::styled("No matches found", t.heading())),
                    Line::from(""),
                    Line::from(Span::styled(
                        "Press g to try another global search across all installed extensions.",
                        t.dim(),
                    )),
                ],
            );
        } else {
            let rows = app.global_rows();
            let items: Vec<ListItem> = rows
                .iter()
                .map(|row| match *row {
                    GlobalRow::Header(g_idx) => {
                        let g = &app.global_groups[g_idx];
                        if let Some(err) = &g.error {
                            ListItem::new(Line::from(vec![
                                Span::styled(" x ", Style::default().fg(t.error)),
                                Span::styled(g.label.clone(), Style::default().fg(t.error)),
                                Span::styled(format!("  ({err})"), t.dim()),
                            ]))
                        } else if g.mangas.is_empty() {
                            ListItem::new(Line::from(vec![
                                Span::styled(" - ", t.dim()),
                                Span::styled(g.label.clone(), t.dim()),
                                Span::styled("  (0 results)", t.dim()),
                            ]))
                        } else {
                            let arrow = if g.expanded { "v" } else { ">" };
                            ListItem::new(Line::from(vec![
                                Span::styled(
                                    format!(" {arrow} "),
                                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                                ),
                                Span::styled(
                                    g.label.clone(),
                                    Style::default()
                                        .fg(t.accent_alt)
                                        .add_modifier(Modifier::BOLD),
                                ),
                                Span::styled(format!("  ({} results)", g.mangas.len()), t.dim()),
                            ]))
                        }
                    }
                    GlobalRow::Item(g_idx, m_idx) => {
                        let m = &app.global_groups[g_idx].mangas[m_idx];
                        ListItem::new(Line::from(vec![
                            Span::styled(format!("     {:>2}  ", m_idx + 1), t.dim()),
                            Span::raw(m.title.clone()),
                        ]))
                    }
                })
                .collect();
            let selected = app.selected_result_idx.min(rows.len().saturating_sub(1));
            let list = List::new(items)
                .block(panel(t, results_title, results_focused))
                .highlight_style(t.selected())
                .highlight_symbol(SELECT_SYMBOL);
            let mut state = ListState::default().with_selected(Some(selected));
            frame.render_stateful_widget(list, right_chunks[1], &mut state);
        }
    } else if app.busy && !app.installed.is_empty() {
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
                    "Pick a source from the list (Enter) or press g to search all installed extensions.",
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
                let kind = provider_kind_for_id(&ext.package_name);
                let badge_color = match kind {
                    ProviderKind::Keiyoushi => t.accent,
                    ProviderKind::HaruNeko => t.accent_alt,
                };
                ListItem::new(Line::from(vec![
                    marker,
                    Span::raw(ext.name.clone()),
                    Span::styled(
                        format!("  [{}]", kind.badge()),
                        Style::default().fg(badge_color),
                    ),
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
