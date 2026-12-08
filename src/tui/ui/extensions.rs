use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};

use crate::providers::{ProviderKind, provider_kind_for_id};
use crate::tui::state::{AppState, InputMode};
use crate::tui::theme::Theme;
use crate::tui::ui::widgets::{SELECT_SYMBOL, chip, panel, render_loading, title_line};

pub fn render_extensions_view(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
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
    filter_spans.push(Span::raw("  "));
    filter_spans.push(Span::styled("p ", Style::default().fg(t.accent)));
    filter_spans.push(chip(t, app.ext_provider_filter.label(), t.fg));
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
            let kind = provider_kind_for_id(&ext.package_name);
            let provider_cell = match kind {
                ProviderKind::Keiyoushi => {
                    Cell::from(kind.badge()).style(Style::default().fg(t.accent))
                }
                ProviderKind::HaruNeko => {
                    Cell::from(kind.badge()).style(Style::default().fg(t.accent_alt))
                }
            };
            let status_cell = match app.find_installed(&ext.package_name) {
                Some(inst)
                    if kind == ProviderKind::Keiyoushi
                        && ext.version_code_num() > inst.version_code =>
                {
                    Cell::from("\u{25cf} update").style(Style::default().fg(t.warning))
                }
                Some(_) if kind == ProviderKind::HaruNeko => {
                    Cell::from("\u{25cf} enabled").style(Style::default().fg(t.success))
                }
                Some(_) => Cell::from("\u{25cf} installed").style(Style::default().fg(t.success)),
                None => Cell::from("\u{25cb} available").style(t.dim()),
            };
            Row::new(vec![
                Cell::from(ext.name.clone()),
                provider_cell,
                Cell::from(ext.languages().join(",")).style(Style::default().fg(t.accent_alt)),
                status_cell,
                Cell::from(ext.package_name.clone()).style(t.dim()),
            ])
        })
        .collect();

    let header = Row::new(vec!["Name", "Provider", "Langs", "Status", "ID / Package"])
        .style(t.heading())
        .bottom_margin(1);

    let table = Table::new(
        rows,
        [
            Constraint::Percentage(24),
            Constraint::Length(11),
            Constraint::Length(10),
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
