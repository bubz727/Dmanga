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

/// Truncates long manga titles for status and loading messages to a few words (at most 5 words
/// and 36 characters) followed by `...`.
pub fn short_title(title: &str) -> String {
    const MAX_WORDS: usize = 5;
    const MAX_CHARS: usize = 36;

    let words: Vec<&str> = title.split_whitespace().collect();
    if words.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    let mut truncated = false;
    for (idx, word) in words.iter().enumerate() {
        if idx >= MAX_WORDS {
            truncated = true;
            break;
        }
        let next_len = if out.is_empty() {
            word.chars().count()
        } else {
            out.chars().count() + 1 + word.chars().count()
        };
        if next_len > MAX_CHARS {
            if out.is_empty() {
                let prefix: String = word.chars().take(MAX_CHARS.saturating_sub(3)).collect();
                out.push_str(&prefix);
            }
            truncated = true;
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }

    if truncated {
        let trimmed = out.trim_end_matches([',', ':', ';', '-', '/']);
        format!("{trimmed}...")
    } else {
        out
    }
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

/// Centered loading indicator: spinner and status message.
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
    if inner.height < 1 || inner.width < 12 {
        return;
    }
    let top = inner.y + inner.height / 2;
    let rect = Rect::new(inner.x, top, inner.width, 1);
    let line = Line::from(vec![
        Span::styled(spinner(app), Style::default().fg(t.accent_alt)),
        Span::raw("  "),
        Span::styled(message.to_string(), t.base()),
    ]);
    frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), rect);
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

#[cfg(test)]
mod tests {
    use super::short_title;

    #[test]
    fn truncates_long_titles_by_word_and_char_limits() {
        assert_eq!(short_title("Omniscient Reader"), "Omniscient Reader");
        assert_eq!(
            short_title("Got Dropped into a Ghost Story, Still Gotta Work"),
            "Got Dropped into a Ghost..."
        );
        assert_eq!(
            short_title("One: Two Three Four Five Six"),
            "One: Two Three Four Five..."
        );
        let single_long = short_title("SupercalifragilisticexpialidociousMangaTitle");
        assert!(single_long.ends_with("..."));
        assert!(single_long.chars().count() <= 36);
    }
}
