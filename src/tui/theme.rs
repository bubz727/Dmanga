use ratatui::style::{Color, Modifier, Style};

/// Semantic color palette for the TUI. All widgets pull colors from here so a theme switch
/// (key `t`) restyles the whole interface without touching layout code.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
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

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

/// Built-in themes, cycled in order by [`next_index`].
pub const THEMES: &[Theme] = &[
    Theme {
        name: "Tokyo Night",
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
        name: "Catppuccin Mocha",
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
        name: "Gruvbox",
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
        name: "Nord",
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
        name: "Dracula",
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
        name: "Rose Pine",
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
];

/// Returns the index of the theme following `idx`, wrapping around.
pub fn next_index(idx: usize) -> usize {
    (idx + 1) % THEMES.len()
}

/// Returns the index of the theme preceding `idx`, wrapping around.
pub fn prev_index(idx: usize) -> usize {
    if idx == 0 { THEMES.len() - 1 } else { idx - 1 }
}

/// Finds a built-in theme index by name (case-insensitive), falling back to `0`.
pub fn index_by_name(name: &str) -> usize {
    THEMES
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
