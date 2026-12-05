use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap};

use crate::tui::state::AppState;
use crate::tui::theme::Theme;

const SPINNER: [&str; 10] = [
    "\u{280b}", "\u{2819}", "\u{2839}", "\u{2838}", "\u{283c}", "\u{2834}", "\u{2826}", "\u{2827}",
    "\u{2807}", "\u{280f}",
];
pub const SELECT_SYMBOL: &str = "\u{258c} ";

pub fn spinner(app: &AppState) -> &'static str {
    SPINNER[(app.anim_ms() / 80) as usize % SPINNER.len()]
}

/// Builds a one-line animated bar: a bright head sweeping across a dim rail.
pub fn shimmer_spans(t: &Theme, width: usize, ms: u128) -> Vec<Span<'static>> {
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

pub fn panel<'a>(t: &Theme, title: Line<'a>, focused: bool) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(t.border(focused))
        .title(title)
        .padding(Padding::horizontal(1))
        .style(t.base())
}

pub fn title_line<'a>(t: &Theme, text: impl Into<String>, focused: bool) -> Line<'a> {
    let style = if focused { t.heading() } else { t.dim() };
    Line::from(Span::styled(format!(" {} ", text.into()), style))
}

pub fn chip<'a>(t: &Theme, text: impl Into<String>, color: ratatui::style::Color) -> Span<'a> {
    Span::styled(
        format!(" {} ", text.into()),
        Style::default().fg(color).bg(t.surface),
    )
}

/// Centered loading indicator: spinner, message, and a sweeping bar.
pub fn render_loading(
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

pub fn render_empty(
    frame: &mut Frame,
    t: &Theme,
    area: Rect,
    title: Line<'_>,
    lines: Vec<Line<'_>>,
) {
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

pub fn centered_rect(area: Rect, percent_x: u16, percent_y: u16) -> Rect {
    let width = area.width * percent_x / 100;
    let height = area.height * percent_y / 100;
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}
