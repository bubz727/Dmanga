use std::collections::BTreeSet;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};

use crate::tui::state::{AppState, InputMode};
use crate::tui::theme::Theme;
use crate::tui::ui::widgets::{SELECT_SYMBOL, chip, panel, title_line};
use crate::utils::naming::format_page_stem;

/// Typed identifier for each editable item in the Settings tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingId {
    Theme,
    OutputDir,
    OutputFormat,
    ImageFormat,
    PagePrefix,
    PagePadding,
    Concurrency,
    MaxConcurrentChapters,
    ForceRedownload,
    DefaultLang,
    AutoUpdateExtensions,
    AutoUpdateDmanga,
}

/// Flattened visible row inside the collapsible Settings dropdown list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingRow {
    Group(usize),
    Item(SettingId),
}

struct SettingGroupDef {
    title: &'static str,
    items: &'static [SettingId],
}

const SETTING_GROUPS: &[SettingGroupDef] = &[
    SettingGroupDef {
        title: "Appearance",
        items: &[SettingId::Theme],
    },
    SettingGroupDef {
        title: "Downloads & Export",
        items: &[
            SettingId::OutputDir,
            SettingId::OutputFormat,
            SettingId::ImageFormat,
            SettingId::PagePrefix,
            SettingId::PagePadding,
            SettingId::Concurrency,
            SettingId::MaxConcurrentChapters,
            SettingId::ForceRedownload,
        ],
    },
    SettingGroupDef {
        title: "Extensions & Updates",
        items: &[
            SettingId::DefaultLang,
            SettingId::AutoUpdateExtensions,
            SettingId::AutoUpdateDmanga,
        ],
    },
];

/// Returns the flattened list of visible group headers and child setting rows.
pub fn visible_setting_rows(expanded: &BTreeSet<usize>) -> Vec<SettingRow> {
    let mut rows = Vec::new();
    for (idx, group) in SETTING_GROUPS.iter().enumerate() {
        rows.push(SettingRow::Group(idx));
        if expanded.contains(&idx) {
            for &item in group.items {
                rows.push(SettingRow::Item(item));
            }
        }
    }
    rows
}

pub fn render_settings_view(frame: &mut Frame, app: &AppState, t: &Theme, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(12), Constraint::Length(6)])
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

    let editing_prefix = app.input_mode == InputMode::SettingsPagePrefix;
    let prefix_value = if editing_prefix {
        Line::from(vec![
            Span::styled(app.page_prefix_input.clone(), Style::default().fg(t.accent)),
            Span::styled("\u{2588}", Style::default().fg(t.accent_alt)),
        ])
    } else if app.config.page_prefix.is_empty() {
        Line::from(Span::styled("(none)", t.dim()))
    } else {
        Line::from(Span::styled(
            app.config.page_prefix.clone(),
            Style::default().fg(t.accent),
        ))
    };

    let force_badge = if app.config.force_redownload {
        chip(t, "on", t.warning)
    } else {
        chip(t, "off", t.muted)
    };
    let auto_ext_badge = if app.config.auto_update_extensions {
        chip(t, "on", t.success)
    } else {
        chip(t, "off", t.muted)
    };
    let auto_dmanga_badge = if app.config.auto_update_dmanga {
        chip(t, "on", t.success)
    } else {
        chip(t, "off", t.muted)
    };

    let preview_ext = app.config.image_format.extension().unwrap_or("jpg");
    let active_prefix = if editing_prefix {
        app.page_prefix_input.as_str()
    } else {
        app.config.page_prefix.as_str()
    };
    let preview_file = format!(
        "{}.{preview_ext}",
        format_page_stem(1, 25, active_prefix, app.config.page_padding)
    );
    let preview_container = match app.config.output_format.extension() {
        Some(ext) => format!("Ch 1.{ext}  ({preview_file}, ...)"),
        None => format!("Ch 1/{preview_file}"),
    };

    let visible = visible_setting_rows(&app.expanded_setting_groups);
    let rows: Vec<Row<'_>> = visible
        .iter()
        .map(|entry| match *entry {
            SettingRow::Group(g_idx) => {
                let g = &SETTING_GROUPS[g_idx];
                let expanded = app.expanded_setting_groups.contains(&g_idx);
                let marker = if expanded { "[-]" } else { "[+]" };
                Row::new(vec![
                    Cell::from(Line::from(vec![
                        Span::styled(format!("{marker} "), Style::default().fg(t.accent_alt)),
                        Span::styled(g.title, t.heading()),
                    ])),
                    Cell::from(Line::from(Span::styled(
                        format!("{} setting(s)", g.items.len()),
                        t.dim(),
                    ))),
                    Cell::from("Enter/Space: expand or collapse section").style(t.dim()),
                ])
            }
            SettingRow::Item(id) => match id {
                SettingId::Theme => Row::new(vec![
                    Cell::from("  Theme"),
                    Cell::from(Line::from(Span::styled(
                        format!("< {} >", app.theme().name),
                        Style::default().fg(t.accent_alt),
                    ))),
                    Cell::from("Color palette for TUI panels and badges").style(t.dim()),
                ]),
                SettingId::OutputDir => Row::new(vec![
                    Cell::from("  Download directory"),
                    Cell::from(output_value.clone()),
                    Cell::from("Press Enter to edit target folder").style(t.dim()),
                ]),
                SettingId::OutputFormat => Row::new(vec![
                    Cell::from("  Output format"),
                    Cell::from(Line::from(Span::styled(
                        format!("< {} >", app.config.output_format.label()),
                        Style::default().fg(t.accent_alt),
                    ))),
                    Cell::from("Folder, CBZ, ZIP, 7z, or PDF per chapter").style(t.dim()),
                ]),
                SettingId::ImageFormat => Row::new(vec![
                    Cell::from("  Image format"),
                    Cell::from(Line::from(Span::styled(
                        format!("< {} >", app.config.image_format.label()),
                        Style::default().fg(t.accent),
                    ))),
                    Cell::from("Original (site default), JPEG, PNG, or WebP").style(t.dim()),
                ]),
                SettingId::PagePrefix => Row::new(vec![
                    Cell::from("  Page prefix"),
                    Cell::from(prefix_value.clone()),
                    Cell::from("Text before page number (Enter to edit, e.g. page_)").style(t.dim()),
                ]),
                SettingId::PagePadding => Row::new(vec![
                    Cell::from("  Page zero-padding"),
                    Cell::from(Line::from(Span::styled(
                        format!("< {} digits >", app.config.page_padding),
                        Style::default().fg(t.accent),
                    ))),
                    Cell::from("Minimum zero-padded digits (1-6, e.g. 3 -> 001)").style(t.dim()),
                ]),
                SettingId::Concurrency => Row::new(vec![
                    Cell::from("  Image workers"),
                    Cell::from(Line::from(Span::styled(
                        format!("< {} >", app.config.concurrency),
                        Style::default().fg(t.accent),
                    ))),
                    Cell::from("Concurrent page downloads per chapter (1-32)").style(t.dim()),
                ]),
                SettingId::MaxConcurrentChapters => Row::new(vec![
                    Cell::from("  Concurrent chapters"),
                    Cell::from(Line::from(Span::styled(
                        format!("< {} >", app.config.max_concurrent_chapters),
                        Style::default().fg(t.accent),
                    ))),
                    Cell::from("Max simultaneous chapter jobs in queue (1-8)").style(t.dim()),
                ]),
                SettingId::ForceRedownload => Row::new(vec![
                    Cell::from("  Force re-download"),
                    Cell::from(Line::from(force_badge.clone())),
                    Cell::from("Overwrite existing chapter pages instead of skipping")
                        .style(t.dim()),
                ]),
                SettingId::DefaultLang => Row::new(vec![
                    Cell::from("  Default catalog lang"),
                    Cell::from(Line::from(Span::styled(
                        format!("< {} >", app.config.default_lang),
                        Style::default().fg(t.accent),
                    ))),
                    Cell::from("Initial language filter in Extensions tab").style(t.dim()),
                ]),
                SettingId::AutoUpdateExtensions => Row::new(vec![
                    Cell::from("  Auto-update extensions"),
                    Cell::from(Line::from(auto_ext_badge.clone())),
                    Cell::from("Automatically update installed extensions on startup")
                        .style(t.dim()),
                ]),
                SettingId::AutoUpdateDmanga => Row::new(vec![
                    Cell::from("  Auto-update Dmanga"),
                    Cell::from(Line::from(auto_dmanga_badge.clone())),
                    Cell::from("Automatically install newer Dmanga releases in background")
                        .style(t.dim()),
                ]),
            },
        })
        .collect();

    let header = Row::new(vec!["Setting", "Value", "Description"])
        .style(t.heading())
        .bottom_margin(1);

    let table = Table::new(
        rows,
        [
            Constraint::Length(26),
            Constraint::Percentage(28),
            Constraint::Min(20),
        ],
    )
    .header(header)
    .block(panel(t, title_line(t, "Settings", true), true))
    .row_highlight_style(t.selected())
    .highlight_symbol(SELECT_SYMBOL);

    let max_idx = visible.len().saturating_sub(1);
    let mut state = TableState::default().with_selected(Some(app.selected_setting_idx.min(max_idx)));
    frame.render_stateful_widget(table, chunks[0], &mut state);

    let info_lines = vec![
        Line::from(vec![
            Span::styled("Output preview  ", t.dim()),
            Span::styled(preview_container, Style::default().fg(t.accent_alt)),
        ]),
        Line::from(vec![
            Span::styled("Config file     ", t.dim()),
            Span::raw(app.config_path.display().to_string()),
        ]),
        Line::from(vec![
            Span::styled("Status          ", t.dim()),
            Span::styled(
                "Changes are saved automatically to config.json.",
                Style::default().fg(t.success),
            ),
        ]),
    ];
    let info = Paragraph::new(info_lines)
        .block(panel(t, title_line(t, "Preview & Storage", false), false))
        .style(t.base());
    frame.render_widget(info, chunks[1]);
}
