use std::path::Path;

use ratatui::style::{Color, Modifier, Style};
use serde::{Deserialize, Serialize};

/// Semantic color palette for the TUI. All widgets pull colors from here so a theme switch
/// (key `t`) restyles the whole interface without touching layout code.
#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    /// Dark foreground used on top of accent-colored pills.
    pub bg: Color,
    /// Slightly lifted background for selected rows and key chips.
    pub surface: Color,
    /// Primary text.
    pub fg: Color,
    /// Secondary text, unfocused borders, hints.
    pub muted: Color,
    /// Focused borders, active tab, headings.
    pub accent: Color,
    /// Secondary highlight (loading shimmer, tags).
    pub accent_alt: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
}

/// JSON schema for user-defined custom themes stored in `<data_dir>/themes/*.json`.
///
/// Any omitted color field falls back to the `Mono` default palette.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomThemeFile {
    pub name: String,
    #[serde(default)]
    pub bg: Option<String>,
    #[serde(default)]
    pub surface: Option<String>,
    #[serde(default)]
    pub fg: Option<String>,
    #[serde(default)]
    pub muted: Option<String>,
    #[serde(default)]
    pub accent: Option<String>,
    #[serde(default)]
    pub accent_alt: Option<String>,
    #[serde(default)]
    pub success: Option<String>,
    #[serde(default)]
    pub warning: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

/// Returns the default `Mono` monochrome theme.
pub fn mono_theme() -> Theme {
    Theme {
        name: "Mono".to_string(),
        bg: rgb(18, 18, 18),
        surface: rgb(42, 42, 42),
        fg: rgb(232, 232, 232),
        muted: rgb(120, 120, 120),
        accent: rgb(255, 255, 255),
        accent_alt: rgb(196, 196, 196),
        success: rgb(212, 212, 212),
        warning: rgb(180, 180, 180),
        error: rgb(235, 235, 235),
    }
}

/// Returns all built-in themes (`Mono` first as the default).
pub fn builtin_themes() -> Vec<Theme> {
    vec![
        mono_theme(),
        Theme {
            name: "Tokyo Night".to_string(),
            bg: rgb(26, 27, 38),
            surface: rgb(41, 46, 66),
            fg: rgb(192, 202, 245),
            muted: rgb(86, 95, 137),
            accent: rgb(122, 162, 247),
            accent_alt: rgb(187, 154, 247),
            success: rgb(158, 206, 106),
            warning: rgb(224, 175, 104),
            error: rgb(247, 118, 142),
        },
        Theme {
            name: "Catppuccin Mocha".to_string(),
            bg: rgb(30, 30, 46),
            surface: rgb(49, 50, 68),
            fg: rgb(205, 214, 244),
            muted: rgb(108, 112, 134),
            accent: rgb(203, 166, 247),
            accent_alt: rgb(245, 194, 231),
            success: rgb(166, 227, 161),
            warning: rgb(249, 226, 175),
            error: rgb(243, 139, 168),
        },
        Theme {
            name: "Gruvbox".to_string(),
            bg: rgb(40, 40, 40),
            surface: rgb(60, 56, 54),
            fg: rgb(235, 219, 178),
            muted: rgb(146, 131, 116),
            accent: rgb(250, 189, 47),
            accent_alt: rgb(254, 128, 25),
            success: rgb(184, 187, 38),
            warning: rgb(250, 189, 47),
            error: rgb(251, 73, 52),
        },
        Theme {
            name: "Nord".to_string(),
            bg: rgb(46, 52, 64),
            surface: rgb(59, 66, 82),
            fg: rgb(216, 222, 233),
            muted: rgb(103, 114, 135),
            accent: rgb(136, 192, 208),
            accent_alt: rgb(129, 161, 193),
            success: rgb(163, 190, 140),
            warning: rgb(235, 203, 139),
            error: rgb(191, 97, 106),
        },
        Theme {
            name: "Dracula".to_string(),
            bg: rgb(40, 42, 54),
            surface: rgb(68, 71, 90),
            fg: rgb(248, 248, 242),
            muted: rgb(98, 114, 164),
            accent: rgb(189, 147, 249),
            accent_alt: rgb(255, 121, 198),
            success: rgb(80, 250, 123),
            warning: rgb(241, 250, 140),
            error: rgb(255, 85, 85),
        },
        Theme {
            name: "Rose Pine".to_string(),
            bg: rgb(25, 23, 36),
            surface: rgb(38, 35, 58),
            fg: rgb(224, 222, 244),
            muted: rgb(110, 106, 134),
            accent: rgb(235, 188, 186),
            accent_alt: rgb(196, 167, 231),
            success: rgb(156, 207, 216),
            warning: rgb(246, 193, 119),
            error: rgb(235, 111, 146),
        },
    ]
}

/// Loads all built-in themes plus any valid user-defined `*.json` themes in `themes_dir`.
///
/// If a custom theme has the same name (case-insensitive) as an existing theme, it replaces it.
pub fn load_all_themes(themes_dir: &Path) -> Vec<Theme> {
    let mut themes = builtin_themes();
    let Ok(entries) = std::fs::read_dir(themes_dir) else {
        return themes;
    };

    let mut files: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();

    for path in files {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(file_theme) = serde_json::from_str::<CustomThemeFile>(&raw) else {
            continue;
        };
        let Some(parsed) = theme_from_file(file_theme) else {
            continue;
        };
        if let Some(existing) = themes
            .iter_mut()
            .find(|t| t.name.eq_ignore_ascii_case(&parsed.name))
        {
            *existing = parsed;
        } else {
            themes.push(parsed);
        }
    }

    themes
}

/// Builds a starter JSON template for `dmanga config new-theme <name>`.
pub fn starter_theme_template(name: &str) -> CustomThemeFile {
    CustomThemeFile {
        name: name.trim().to_string(),
        bg: Some("#121212".to_string()),
        surface: Some("#2a2a2a".to_string()),
        fg: Some("#e8e8e8".to_string()),
        muted: Some("#787878".to_string()),
        accent: Some("#ffffff".to_string()),
        accent_alt: Some("#c4c4c4".to_string()),
        success: Some("#d4d4d4".to_string()),
        warning: Some("#b4b4b4".to_string()),
        error: Some("#ebebeb".to_string()),
    }
}

fn theme_from_file(f: CustomThemeFile) -> Option<Theme> {
    let name = f.name.trim();
    if name.is_empty() {
        return None;
    }
    let base = mono_theme();
    Some(Theme {
        name: name.to_string(),
        bg: parse_opt_hex(f.bg.as_deref()).unwrap_or(base.bg),
        surface: parse_opt_hex(f.surface.as_deref()).unwrap_or(base.surface),
        fg: parse_opt_hex(f.fg.as_deref()).unwrap_or(base.fg),
        muted: parse_opt_hex(f.muted.as_deref()).unwrap_or(base.muted),
        accent: parse_opt_hex(f.accent.as_deref()).unwrap_or(base.accent),
        accent_alt: parse_opt_hex(f.accent_alt.as_deref()).unwrap_or(base.accent_alt),
        success: parse_opt_hex(f.success.as_deref()).unwrap_or(base.success),
        warning: parse_opt_hex(f.warning.as_deref()).unwrap_or(base.warning),
        error: parse_opt_hex(f.error.as_deref()).unwrap_or(base.error),
    })
}

/// Parses `#RRGGBB`, `RRGGBB`, or `#RGB` hex color strings into `Color::Rgb`.
pub fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().trim_start_matches('#');
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Color::Rgb(r, g, b))
        }
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(Color::Rgb(r, g, b))
        }
        _ => None,
    }
}

fn parse_opt_hex(raw: Option<&str>) -> Option<Color> {
    raw.and_then(parse_hex_color)
}

/// Returns the index of the theme following `idx`, wrapping around `len`.
pub fn next_index(idx: usize, len: usize) -> usize {
    if len == 0 { 0 } else { (idx + 1) % len }
}

/// Returns the index of the theme preceding `idx`, wrapping around `len`.
pub fn prev_index(idx: usize, len: usize) -> usize {
    if len == 0 {
        0
    } else if idx == 0 {
        len - 1
    } else {
        idx - 1
    }
}

/// Finds a theme index by name (case-insensitive), falling back to `0` (`Mono`).
pub fn index_by_name(themes: &[Theme], name: &str) -> usize {
    themes
        .iter()
        .position(|t| t.name.eq_ignore_ascii_case(name.trim()))
        .unwrap_or(0)
}

impl Theme {
    /// Base text style. Intentionally has no background so the terminal's own background shows through.
    pub fn base(&self) -> Style {
        Style::default().fg(self.fg)
    }

    pub fn dim(&self) -> Style {
        Style::default().fg(self.muted)
    }

    pub fn heading(&self) -> Style {
        Style::default()
            .fg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    /// Style for the selected row in lists and tables.
    pub fn selected(&self) -> Style {
        Style::default()
            .bg(self.surface)
            .fg(self.fg)
            .add_modifier(Modifier::BOLD)
    }

    /// Border style depending on whether the pane has focus.
    pub fn border(&self, focused: bool) -> Style {
        Style::default().fg(if focused { self.accent } else { self.muted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_6_and_3_digit_hex_colors() {
        assert_eq!(parse_hex_color("#ff8800"), Some(Color::Rgb(255, 136, 0)));
        assert_eq!(parse_hex_color("0a1b2c"), Some(Color::Rgb(10, 27, 44)));
        assert_eq!(parse_hex_color("#f0a"), Some(Color::Rgb(255, 0, 170)));
        assert_eq!(parse_hex_color("invalid"), None);
    }

    #[test]
    fn loads_custom_theme_json_alongside_builtins() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let custom_json = r##"{
            "name": "Cyber Green",
            "accent": "#00ff88",
            "fg": "#e0ffe0"
        }"##;
        std::fs::write(tmp.path().join("cyber.json"), custom_json).expect("write theme");
        std::fs::write(tmp.path().join("broken.json"), "{not-json").expect("write broken");

        let themes = load_all_themes(tmp.path());
        assert_eq!(themes[0].name, "Mono");
        let cyber = themes
            .iter()
            .find(|t| t.name == "Cyber Green")
            .expect("cyber theme");
        assert_eq!(cyber.accent, Color::Rgb(0, 255, 136));
        assert_eq!(cyber.fg, Color::Rgb(224, 255, 224));
        // Omitted fields fall back to Mono defaults.
        assert_eq!(cyber.bg, mono_theme().bg);
    }
}
