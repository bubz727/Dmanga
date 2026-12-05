use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};

use crate::tui::state::{AppState, InputMode};
use crate::tui::theme::Theme;
use crate::tui::ui::widgets::{SELECT_SYMBOL, chip, panel, title_line};

pub const SETTING_COUNT: usize = 6;

pub fn render_settings_view(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(10), Constraint::Length(5)])
        .split(area);

    let editing_dir = app.input_mode == InputMode::SettingsOutputDir;
    let output_value = if editing_dir {
        Line::from(vec![
            Span::styled(app.output_dir_input.clone(), Style::default().fg(t.accent)),
            Span::styled("\u{2588}", Style::default().fg(t.accent_alt)),
        ])
    } else {
        Line::from(Span::styled(
            app.output_root.display().to_string(),
            Style::default().fg(t.accent),
        ))
    };

    let force_badge = if app.config.force_redownload {
        chip(t, "on", t.warning)
    } else {
        chip(t, "off", t.muted)
    };

    let rows = vec![
        Row::new(vec![
            Cell::from("Theme"),
            Cell::from(Line::from(Span::styled(
                format!("< {} >", app.theme().name),
                Style::default().fg(t.accent_alt),
            ))),
            Cell::from("Color palette for TUI panels and badges").style(t.dim()),
        ]),
        Row::new(vec![
            Cell::from("Download directory"),
            Cell::from(output_value),
            Cell::from("Press Enter to edit target folder").style(t.dim()),
        ]),
        Row::new(vec![
            Cell::from("Image workers"),
            Cell::from(Line::from(Span::styled(
                format!("< {} >", app.config.concurrency),
                Style::default().fg(t.accent),
            ))),
            Cell::from("Concurrent page downloads per chapter (1-32)").style(t.dim()),
        ]),
        Row::new(vec![
            Cell::from("Concurrent chapters"),
            Cell::from(Line::from(Span::styled(
                format!("< {} >", app.config.max_concurrent_chapters),
                Style::default().fg(t.accent),
            ))),
            Cell::from("Max simultaneous chapter jobs in queue (1-8)").style(t.dim()),
        ]),
        Row::new(vec![
            Cell::from("Force re-download"),
            Cell::from(Line::from(force_badge)),
            Cell::from("Overwrite existing chapter pages instead of skipping").style(t.dim()),
        ]),
        Row::new(vec![
            Cell::from("Default catalog lang"),
            Cell::from(Line::from(Span::styled(
                format!("< {} >", app.config.default_lang),
                Style::default().fg(t.accent),
            ))),
            Cell::from("Initial language filter in Extensions tab").style(t.dim()),
        ]),
    ];

    let header = Row::new(vec!["Setting", "Value", "Description"])
        .style(t.heading())
        .bottom_margin(1);

    let table = Table::new(
        rows,
        [
            Constraint::Length(22),
            Constraint::Percentage(34),
            Constraint::Min(20),
        ],
    )
    .header(header)
    .block(panel(t, title_line(t, "Settings", true), true))
    .row_highlight_style(t.selected())
    .highlight_symbol(SELECT_SYMBOL);

    let mut state =
        TableState::default().with_selected(Some(app.selected_setting_idx.min(SETTING_COUNT - 1)));
    frame.render_stateful_widget(table, chunks[0], &mut state);

    let info_lines = vec![
        Line::from(vec![
            Span::styled("Config file  ", t.dim()),
            Span::raw(app.config_path.display().to_string()),
        ]),
        Line::from(vec![
            Span::styled("Status       ", t.dim()),
            Span::styled(
                "Changes are saved automatically to config.json.",
                Style::default().fg(t.success),
            ),
        ]),
    ];
    let info = Paragraph::new(info_lines)
        .block(panel(t, title_line(t, "Storage", false), false))
        .style(t.base());
    frame.render_widget(info, chunks[1]);
}
