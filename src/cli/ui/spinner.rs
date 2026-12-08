use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::task::JoinHandle;

use crate::cli::ui::style::{paint, stderr_color};

/// Braille spinner frames matching the TUI (`src/tui/ui/widgets.rs`).
const SPINNER_FRAMES: [&str; 10] = [
    "\u{280b}", "\u{2819}", "\u{2839}", "\u{2838}", "\u{283c}", "\u{2834}", "\u{2826}", "\u{2827}",
    "\u{2807}", "\u{280f}",
];
const BAR_HEAVY: char = '\u{2501}';
const BAR_LIGHT: char = '\u{2500}';
const TICK_MS: u64 = 75;
const SHIMMER_WIDTH: usize = 16;

#[derive(Clone, Copy)]
enum SpinnerStyle {
    /// Braille dots (`⠋`) for non-download loading (checks, search, metadata, sync).
    Braille,
    /// Sweeping horizontal bar (`────━━━━━───────`) for download-like operations without page counts.
    Bar,
}

/// Interactive terminal loading indicator for CLI commands.
///
/// Visual standard:
/// - [`Spinner::start`]: Braille spinner (`⠋ <msg>`) for non-download loading.
/// - [`Spinner::start_bar`]: Sweeping bar (`────━━━━━─────── <msg>`) for indeterminate downloads.
/// - [`InlineProgress`]: Determinate bar (`━━━━━━────── 13/26 ( 50%) <status>`) for page downloads.
///
/// Invariants:
/// - Writes exclusively to `stderr` and only animates when `stderr` is an interactive TTY.
/// - Emits ANSI colors only on interactive TTYs when `NO_COLOR` is unset; zero emojis.
/// - Renders the initial frame immediately and always clears the line on finish or `Drop`.
pub struct Spinner {
    message: Arc<Mutex<String>>,
    running: Arc<AtomicBool>,
    last_cols: Arc<Mutex<usize>>,
    is_tty: bool,
    task: Option<JoinHandle<()>>,
}

impl Spinner {
    /// Starts a Braille spinner (`⠋ <message>`) for non-download loading.
    pub fn start(message: impl Into<String>) -> Self {
        Self::start_with_style(message, SpinnerStyle::Braille)
    }

    /// Starts a sweeping horizontal bar (`────━━━━━─────── <message>`) for indeterminate downloads.
    pub fn start_bar(message: impl Into<String>) -> Self {
        Self::start_with_style(message, SpinnerStyle::Bar)
    }

    fn start_with_style(message: impl Into<String>, style: SpinnerStyle) -> Self {
        let is_tty = std::io::stderr().is_terminal();
        let color = stderr_color();
        let initial_msg = message.into();
        let message = Arc::new(Mutex::new(initial_msg.clone()));
        let running = Arc::new(AtomicBool::new(true));
        let last_cols = Arc::new(Mutex::new(0usize));

        if is_tty {
            let (line, cols) = format_indicator_line(style, 0, &initial_msg, Duration::ZERO, color);
            let mut stderr = std::io::stderr().lock();
            let _ = write!(stderr, "\r{line}");
            let _ = stderr.flush();
            if let Ok(mut guard) = last_cols.lock() {
                *guard = cols;
            }
        }

        let task = if is_tty {
            let msg_clone = Arc::clone(&message);
            let run_clone = Arc::clone(&running);
            let cols_clone = Arc::clone(&last_cols);
            let started = Instant::now();

            Some(tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_millis(TICK_MS));
                // Skip the immediate first tick since frame 0 was already rendered synchronously.
                tick.tick().await;
                let mut frame_idx = 1usize;
                while run_clone.load(Ordering::Relaxed) {
                    tick.tick().await;
                    if !run_clone.load(Ordering::Relaxed) {
                        break;
                    }
                    let text = msg_clone
                        .lock()
                        .map(|g| g.clone())
                        .unwrap_or_else(|e| e.into_inner().clone());

                    let (line, cols) =
                        format_indicator_line(style, frame_idx, &text, started.elapsed(), color);
                    frame_idx = frame_idx.wrapping_add(1);
                    let prev_cols = cols_clone
                        .lock()
                        .map(|g| *g)
                        .unwrap_or_else(|e| *e.into_inner());
                    let pad = prev_cols.saturating_sub(cols);

                    let mut stderr = std::io::stderr().lock();
                    let _ = write!(stderr, "\r{line}{}", " ".repeat(pad));
                    let _ = stderr.flush();

                    if let Ok(mut guard) = cols_clone.lock() {
                        *guard = cols;
                    }
                }
            }))
        } else {
            None
        };

        Self {
            message,
            running,
            last_cols,
            is_tty,
            task,
        }
    }

    /// Updates the displayed status message while the indicator is running.
    pub fn set_message(&self, message: impl Into<String>) {
        if let Ok(mut guard) = self.message.lock() {
            *guard = message.into();
        }
    }

    /// Stops the indicator and clears its terminal line cleanly.
    pub fn finish(mut self) {
        self.stop_and_clear();
    }

    fn stop_and_clear(&mut self) {
        if !self.running.swap(false, Ordering::SeqCst) {
            return;
        }
        if let Some(handle) = self.task.take() {
            handle.abort();
        }
        if self.is_tty {
            let cols = self
                .last_cols
                .lock()
                .map(|g| *g)
                .unwrap_or_else(|e| *e.into_inner());
            if cols > 0 {
                let mut stderr = std::io::stderr().lock();
                let _ = write!(stderr, "\r{}\r", " ".repeat(cols));
                let _ = stderr.flush();
            }
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        self.stop_and_clear();
    }
}

/// In-place progress bar for chapter page downloads on an interactive TTY,
/// using the same `━` / `─` line style as the TUI.
pub struct InlineProgress {
    is_tty: bool,
    color: bool,
    last_cols: usize,
}

impl InlineProgress {
    pub fn new() -> Self {
        Self {
            is_tty: std::io::stderr().is_terminal(),
            color: stderr_color(),
            last_cols: 0,
        }
    }

    /// Updates the progress bar in-place on `stderr` when attached to a TTY.
    pub fn update(&mut self, done: usize, total: usize, status: &str) {
        if !self.is_tty {
            return;
        }
        let (line, cols) = format_progress_bar(done, total, status, 24, self.color);
        let pad = self.last_cols.saturating_sub(cols);
        let mut stderr = std::io::stderr().lock();
        let _ = write!(stderr, "\r{line}{}", " ".repeat(pad));
        let _ = stderr.flush();
        self.last_cols = cols;
    }

    /// Clears the in-place progress bar line.
    pub fn clear(&mut self) {
        if self.is_tty && self.last_cols > 0 {
            let mut stderr = std::io::stderr().lock();
            let _ = write!(stderr, "\r{}\r", " ".repeat(self.last_cols));
            let _ = stderr.flush();
            self.last_cols = 0;
        }
    }
}

impl Drop for InlineProgress {
    fn drop(&mut self) {
        self.clear();
    }
}

fn format_shimmer_bar(width: usize, tick: usize, color: bool) -> String {
    let span = width + 8;
    let head = (tick % span) as isize - 4;
    let mut out = String::with_capacity(width * 4);
    for i in 0..width {
        if (i as isize - head).abs() <= 2 {
            out.push_str(&paint(&BAR_HEAVY.to_string(), "36", color));
        } else {
            out.push_str(&paint(&BAR_LIGHT.to_string(), "2", color));
        }
    }
    out
}

fn format_indicator_line(
    style: SpinnerStyle,
    tick: usize,
    message: &str,
    elapsed: Duration,
    color: bool,
) -> (String, usize) {
    let (prefix, prefix_cols) = match style {
        SpinnerStyle::Braille => (
            paint(SPINNER_FRAMES[tick % SPINNER_FRAMES.len()], "36", color),
            1,
        ),
        SpinnerStyle::Bar => (
            format_shimmer_bar(SHIMMER_WIDTH, tick, color),
            SHIMMER_WIDTH,
        ),
    };
    let secs = elapsed.as_secs();
    if secs >= 1 {
        let timer = format!("({secs}s)");
        let visible_cols = prefix_cols + 1 + message.chars().count() + 1 + timer.len();
        (
            format!("{prefix} {message} {}", paint(&timer, "2", color)),
            visible_cols,
        )
    } else {
        let visible_cols = prefix_cols + 1 + message.chars().count();
        (format!("{prefix} {message}"), visible_cols)
    }
}

fn format_progress_bar(
    done: usize,
    total: usize,
    status: &str,
    width: usize,
    color: bool,
) -> (String, usize) {
    let clamped_total = total.max(1);
    let clamped_done = done.min(clamped_total);
    let filled = (clamped_done * width) / clamped_total;
    let empty = width.saturating_sub(filled);
    let pct = (clamped_done * 100) / clamped_total;

    let filled_str = BAR_HEAVY.to_string().repeat(filled);
    let empty_str = BAR_LIGHT.to_string().repeat(empty);
    let bar_code = if total > 0 && done >= total {
        "32"
    } else {
        "36"
    };
    let counter = format!("{done}/{total} ({pct:>3}%)");
    let visible_cols = 4 + width + 1 + counter.len() + 1 + status.chars().count();

    let rendered = format!(
        "    {}{} {} {}",
        paint(&filled_str, bar_code, color),
        paint(&empty_str, "2", color),
        paint(&counter, "1", color),
        paint(status, "2", color),
    );
    (rendered, visible_cols)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_braille_spinner_without_bar() {
        let (initial, _) = format_indicator_line(
            SpinnerStyle::Braille,
            0,
            "Loading...",
            Duration::from_millis(200),
            false,
        );
        assert_eq!(initial, format!("{} Loading...", SPINNER_FRAMES[0]));

        let (later, _) = format_indicator_line(
            SpinnerStyle::Braille,
            3,
            "Loading...",
            Duration::from_secs(2),
            false,
        );
        assert_eq!(later, format!("{} Loading... (2s)", SPINNER_FRAMES[3]));
    }

    #[test]
    fn formats_sweeping_bar_without_braille() {
        let (line, _) = format_indicator_line(
            SpinnerStyle::Bar,
            6,
            "Installing...",
            Duration::from_secs(1),
            false,
        );
        assert!(line.contains(BAR_HEAVY));
        assert!(line.contains(BAR_LIGHT));
        assert!(!SPINNER_FRAMES.iter().any(|f| line.contains(f)));
        assert!(line.ends_with("Installing... (1s)"));
    }

    #[test]
    fn formats_line_progress_bar() {
        let (half, _) = format_progress_bar(13, 26, "downloaded", 10, false);
        assert_eq!(
            half,
            format!(
                "    {}{} 13/26 ( 50%) downloaded",
                BAR_HEAVY.to_string().repeat(5),
                BAR_LIGHT.to_string().repeat(5)
            )
        );

        let (zero, _) = format_progress_bar(0, 0, "starting", 6, false);
        assert_eq!(
            zero,
            format!(
                "    {} 0/0 (  0%) starting",
                BAR_LIGHT.to_string().repeat(6)
            )
        );
    }

    #[tokio::test]
    async fn spinner_starts_updates_and_finishes_cleanly() {
        let spinner = Spinner::start("Working...");
        spinner.set_message("Almost done...");
        spinner.finish();

        let bar = Spinner::start_bar("Downloading...");
        bar.finish();
    }
}
