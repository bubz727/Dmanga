use std::io::IsTerminal;

/// Returns `true` when ANSI color codes should be emitted on `stdout`.
pub fn stdout_color() -> bool {
    std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
}

/// Returns `true` when ANSI color codes should be emitted on `stderr`.
pub fn stderr_color() -> bool {
    std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none()
}

fn wrap(text: &str, code: &str, enabled: bool) -> String {
    if enabled {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

pub fn bold(text: &str) -> String {
    wrap(text, "1", stdout_color())
}

pub fn dim(text: &str) -> String {
    wrap(text, "2", stdout_color())
}

pub fn cyan(text: &str) -> String {
    wrap(text, "36", stdout_color())
}

pub fn bold_cyan(text: &str) -> String {
    wrap(text, "1;36", stdout_color())
}

pub fn bold_yellow(text: &str) -> String {
    wrap(text, "1;33", stdout_color())
}

pub fn green(text: &str) -> String {
    wrap(text, "32", stdout_color())
}

pub fn bold_green(text: &str) -> String {
    wrap(text, "1;32", stdout_color())
}

pub fn yellow(text: &str) -> String {
    wrap(text, "33", stdout_color())
}

pub fn red(text: &str) -> String {
    wrap(text, "31", stdout_color())
}

pub fn bold_red(text: &str) -> String {
    wrap(text, "1;31", stdout_color())
}

/// Applies an ANSI SGR code only when `enabled` is `true` (used by `stderr` indicators).
pub fn paint(text: &str, code: &str, enabled: bool) -> String {
    wrap(text, code, enabled)
}
