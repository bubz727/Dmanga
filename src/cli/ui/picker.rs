use std::io::{IsTerminal, Write};

use anyhow::Result;
use crossterm::cursor::{Hide, MoveToColumn, MoveUp, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{self, Clear, ClearType};

use crate::cli::ui::style::{bold_cyan, bold_yellow, cyan, dim};
use crate::model::{Manga, SourceInfo};

/// A collapsible group of search results belonging to a single extension source.
#[derive(Debug, Clone)]
pub struct SearchGroup {
    pub source: SourceInfo,
    pub mangas: Vec<Manga>,
    pub expanded: bool,
}

/// Action chosen by the user in the interactive search dropdown picker.
#[derive(Debug, Clone)]
pub enum PickerAction {
    View { source: SourceInfo, manga: Manga },
    Download { source: SourceInfo, manga: Manga },
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowKind {
    Group(usize),
    Manga(usize, usize),
}

struct RawModeGuard;

impl RawModeGuard {
    fn enter() -> Result<Self> {
        terminal::enable_raw_mode()?;
        let mut stdout = std::io::stdout();
        let _ = execute!(stdout, Hide);
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let mut stdout = std::io::stdout();
        let _ = execute!(stdout, Show);
        let _ = terminal::disable_raw_mode();
    }
}

/// Returns true when both `stdin` and `stdout` are attached to an interactive terminal.
pub fn is_interactive_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// Runs a plain (non-colored) inline collapsible dropdown picker for search results.
///
/// Keybindings:
/// - `Up`/`Down` or `k`/`j`: navigate rows
/// - `Enter`/`Space`/`Right`/`Left` on a group header: expand or collapse the extension dropdown
/// - `Enter` or `v` on a manga item: open in the built-in reader
/// - `d` on a manga item: download chapters
/// - `q` or `Esc` or `Ctrl+C`: exit
pub fn run_search_picker(query: &str, mut groups: Vec<SearchGroup>) -> Result<PickerAction> {
    if groups.is_empty() {
        return Ok(PickerAction::Quit);
    }

    let _guard = RawModeGuard::enter()?;
    let mut selected: usize = 0;
    let mut scroll_offset: usize = 0;
    let mut rendered_lines: u16 = 0;

    let total_matches: usize = groups.iter().map(|g| g.mangas.len()).sum();

    let action = loop {
        let rows = flatten_rows(&groups);
        if selected >= rows.len() {
            selected = rows.len().saturating_sub(1);
        }

        let (term_w, term_h) = terminal::size().unwrap_or((100, 30));
        let max_visible = (term_h as usize).saturating_sub(5).clamp(4, 18);
        if selected < scroll_offset {
            scroll_offset = selected;
        } else if selected >= scroll_offset + max_visible {
            scroll_offset = selected + 1 - max_visible;
        }

        rendered_lines = render_picker(
            query,
            total_matches,
            &groups,
            &rows,
            selected,
            scroll_offset,
            max_visible,
            term_w as usize,
            rendered_lines,
        )?;

        if let Event::Key(KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press,
            ..
        }) = event::read()?
        {
            if modifiers.contains(KeyModifiers::CONTROL) && matches!(code, KeyCode::Char('c')) {
                break PickerAction::Quit;
            }

            match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if selected + 1 < rows.len() {
                        selected += 1;
                    }
                }
                KeyCode::Right | KeyCode::Char('l') => {
                    if let Some(RowKind::Group(gi)) = rows.get(selected)
                        && !groups[*gi].mangas.is_empty()
                    {
                        groups[*gi].expanded = true;
                    }
                }
                KeyCode::Left | KeyCode::Char('h') => match rows.get(selected) {
                    Some(RowKind::Group(gi)) => {
                        groups[*gi].expanded = false;
                    }
                    Some(RowKind::Manga(gi, _)) => {
                        groups[*gi].expanded = false;
                        // Jump selection back to the parent group header.
                        if let Some(pos) = flatten_rows(&groups)
                            .iter()
                            .position(|r| *r == RowKind::Group(*gi))
                        {
                            selected = pos;
                        }
                    }
                    None => {}
                },
                KeyCode::Char(' ') => {
                    if let Some(RowKind::Group(gi)) = rows.get(selected)
                        && !groups[*gi].mangas.is_empty()
                    {
                        groups[*gi].expanded = !groups[*gi].expanded;
                    }
                }
                KeyCode::Enter => match rows.get(selected) {
                    Some(RowKind::Group(gi)) => {
                        if !groups[*gi].mangas.is_empty() {
                            groups[*gi].expanded = !groups[*gi].expanded;
                        }
                    }
                    Some(RowKind::Manga(gi, mi)) => {
                        break PickerAction::View {
                            source: groups[*gi].source.clone(),
                            manga: groups[*gi].mangas[*mi].clone(),
                        };
                    }
                    None => {}
                },
                KeyCode::Char('v') => match rows.get(selected) {
                    Some(RowKind::Manga(gi, mi)) => {
                        break PickerAction::View {
                            source: groups[*gi].source.clone(),
                            manga: groups[*gi].mangas[*mi].clone(),
                        };
                    }
                    Some(RowKind::Group(gi)) if !groups[*gi].mangas.is_empty() => {
                        groups[*gi].expanded = true;
                    }
                    _ => {}
                },
                KeyCode::Char('d') => {
                    if let Some(RowKind::Manga(gi, mi)) = rows.get(selected) {
                        break PickerAction::Download {
                            source: groups[*gi].source.clone(),
                            manga: groups[*gi].mangas[*mi].clone(),
                        };
                    }
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    break PickerAction::Quit;
                }
                _ => {}
            }
        }
    };

    clear_rendered(rendered_lines)?;
    drop(_guard);

    Ok(action)
}

fn flatten_rows(groups: &[SearchGroup]) -> Vec<RowKind> {
    let mut rows = Vec::new();
    for (gi, group) in groups.iter().enumerate() {
        rows.push(RowKind::Group(gi));
        if group.expanded {
            for mi in 0..group.mangas.len() {
                rows.push(RowKind::Manga(gi, mi));
            }
        }
    }
    rows
}

#[allow(clippy::too_many_arguments)]
fn render_picker(
    query: &str,
    total_matches: usize,
    groups: &[SearchGroup],
    rows: &[RowKind],
    selected: usize,
    scroll_offset: usize,
    max_visible: usize,
    term_width: usize,
    prev_lines: u16,
) -> Result<u16> {
    let mut stdout = std::io::stdout();
    if prev_lines > 0 {
        execute!(stdout, MoveUp(prev_lines))?;
    }
    execute!(stdout, MoveToColumn(0), Clear(ClearType::FromCursorDown))?;

    let max_cols = term_width.saturating_sub(1).max(20);
    let mut lines: Vec<String> = Vec::new();

    let header_summary = format!(
        "- {} result(s) across {} source(s)",
        total_matches,
        groups.len()
    );
    let header_plain_len = 9 + query.chars().count() + 1 + header_summary.chars().count();
    if header_plain_len <= max_cols {
        lines.push(format!(
            "{} {} {}",
            bold_yellow("Search"),
            bold_cyan(&format!("'{query}'")),
            dim(&header_summary)
        ));
    } else {
        lines.push(bold_yellow(&truncate_line(
            &format!("Search '{query}' {header_summary}"),
            max_cols,
        )));
    }
    lines.push(dim(&truncate_line(
        "Up/Down: move  Enter/Space: expand or view  v: view  d: download  q: quit",
        max_cols,
    )));
    lines.push(String::new());

    let name_width = groups
        .iter()
        .map(|g| {
            format!("{} ({})", g.source.name, g.source.lang)
                .chars()
                .count()
        })
        .max()
        .unwrap_or(16)
        .min(34);

    let end = (scroll_offset + max_visible).min(rows.len());
    for (idx, row) in rows[scroll_offset..end].iter().enumerate() {
        let abs_idx = scroll_offset + idx;
        let is_selected = abs_idx == selected;
        let rendered = match *row {
            RowKind::Group(gi) => {
                let g = &groups[gi];
                let toggle = if g.mangas.is_empty() {
                    "[ ]"
                } else if g.expanded {
                    "[-]"
                } else {
                    "[+]"
                };
                let label = format!("{} ({})", g.source.name, g.source.lang);
                let padded = pad_right(&truncate_line(&label, name_width), name_width);
                let count = format!("{} result(s)", g.mangas.len());
                let plain_len = 6 + padded.chars().count() + 2 + count.chars().count();
                let pointer_styled = if is_selected {
                    bold_cyan(">")
                } else {
                    " ".to_string()
                };
                let toggle_styled = if g.mangas.is_empty() {
                    dim(toggle)
                } else {
                    cyan(toggle)
                };
                if plain_len <= max_cols {
                    let name_styled = if is_selected {
                        bold_cyan(&padded)
                    } else {
                        bold_yellow(&padded)
                    };
                    format!(
                        "{pointer_styled} {toggle_styled} {name_styled}  {}",
                        dim(&count)
                    )
                } else {
                    let plain = format!(
                        "{} {toggle} {padded}  {count}",
                        if is_selected { ">" } else { " " }
                    );
                    let clipped = truncate_line(&plain, max_cols);
                    if is_selected {
                        bold_cyan(&clipped)
                    } else {
                        clipped
                    }
                }
            }
            RowKind::Manga(gi, mi) => {
                let m = &groups[gi].mangas[mi];
                let avail = max_cols.saturating_sub(6);
                let title = truncate_line(&m.title, avail);
                if is_selected {
                    format!("    {} {}", bold_cyan(">"), bold_cyan(&title))
                } else {
                    format!("      {title}")
                }
            }
        };
        lines.push(rendered);
    }

    if rows.len() > max_visible {
        lines.push(dim(&truncate_line(
            &format!("  showing {}-{} of {}", scroll_offset + 1, end, rows.len()),
            max_cols,
        )));
    }

    for (i, line) in lines.iter().enumerate() {
        write!(stdout, "{line}")?;
        if i + 1 < lines.len() {
            write!(stdout, "\r\n")?;
        }
    }
    stdout.flush()?;

    Ok(lines.len().saturating_sub(1) as u16)
}

fn clear_rendered(prev_lines: u16) -> Result<()> {
    let mut stdout = std::io::stdout();
    if prev_lines > 0 {
        execute!(stdout, MoveUp(prev_lines))?;
    }
    execute!(stdout, MoveToColumn(0), Clear(ClearType::FromCursorDown))?;
    stdout.flush()?;
    Ok(())
}

fn truncate_line(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else if max_chars <= 3 {
        s.chars().take(max_chars).collect()
    } else {
        let mut out: String = s.chars().take(max_chars - 3).collect();
        out.push_str("...");
        out
    }
}

fn pad_right(s: &str, width: usize) -> String {
    let len = s.chars().count();
    if len >= width {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(width - len))
    }
}

/// Parses an interactive chapter selection prompt into `(range, latest)`.
///
/// Supported inputs:
/// - `""` or `"all"` -> `(None, None)` (all chapters)
/// - `"latest 5"` or `"last 5"` -> `(None, Some(5))`
/// - `"1-10,14.5"` -> `(Some("1-10,14.5"), None)`
pub fn parse_chapter_prompt(input: &str) -> (Option<String>, Option<usize>) {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        return (None, None);
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("latest ")
        .or_else(|| lower.strip_prefix("last "))
        && let Ok(n) = rest.trim().parse::<usize>()
        && n > 0
    {
        return (None, Some(n));
    }
    (Some(trimmed.to_string()), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MangaStatus;

    fn sample_group(name: &str, count: usize, expanded: bool) -> SearchGroup {
        SearchGroup {
            source: SourceInfo {
                id: format!("id-{name}"),
                name: name.to_string(),
                lang: "en".to_string(),
                base_url: String::new(),
                supports_latest: true,
            },
            mangas: (0..count)
                .map(|i| Manga {
                    url: format!("/manga/{i}"),
                    title: format!("Title {i}"),
                    author: None,
                    artist: None,
                    description: None,
                    genres: vec![],
                    status: MangaStatus::Unknown,
                    thumbnail_url: None,
                    memo: serde_json::Value::Null,
                })
                .collect(),
            expanded,
        }
    }

    #[test]
    fn flatten_rows_respects_expanded_state() {
        let groups = vec![
            sample_group("MangaDex", 2, false),
            sample_group("Comix", 2, true),
        ];
        assert_eq!(
            flatten_rows(&groups),
            vec![
                RowKind::Group(0),
                RowKind::Group(1),
                RowKind::Manga(1, 0),
                RowKind::Manga(1, 1),
            ]
        );
    }

    #[test]
    fn parses_interactive_chapter_prompt() {
        assert_eq!(parse_chapter_prompt(""), (None, None));
        assert_eq!(parse_chapter_prompt("all"), (None, None));
        assert_eq!(parse_chapter_prompt("latest 5"), (None, Some(5)));
        assert_eq!(
            parse_chapter_prompt("1-10,14.5"),
            (Some("1-10,14.5".to_string()), None)
        );
    }
}
