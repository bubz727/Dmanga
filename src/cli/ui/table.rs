use crate::cli::ui::style::{bold_yellow, dim};

/// Prints a PowerShell-style table with styled column headers and underlines.
///
/// Example output:
/// ```text
/// Name      Version  Status
/// ----      -------  ------
/// MangaDex  1.4.2    installed
/// ```
pub fn print_table(headers: &[&str], rows: &[Vec<String>]) {
    let col_count = headers.len();
    if col_count == 0 {
        return;
    }

    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate().take(col_count) {
            let len = cell.chars().count();
            if len > widths[i] {
                widths[i] = len;
            }
        }
    }

    println!("{}", bold_yellow(&format_row(headers, &widths)));
    let underlines: Vec<String> = headers
        .iter()
        .map(|h| "-".repeat(h.chars().count()))
        .collect();
    let underline_refs: Vec<&str> = underlines.iter().map(String::as_str).collect();
    println!("{}", dim(&format_row(&underline_refs, &widths)));

    for row in rows {
        let cells: Vec<&str> = (0..col_count)
            .map(|i| row.get(i).map(String::as_str).unwrap_or(""))
            .collect();
        println!("{}", format_row(&cells, &widths));
    }
}

fn format_row(cells: &[&str], widths: &[usize]) -> String {
    let last_idx = cells.len().saturating_sub(1);
    let mut out = String::new();
    for (i, cell) in cells.iter().enumerate() {
        if i > 0 {
            out.push_str("  ");
        }
        out.push_str(cell);
        if i < last_idx {
            let pad = widths[i].saturating_sub(cell.chars().count());
            for _ in 0..pad {
                out.push(' ');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_aligned_rows_without_trailing_spaces() {
        let widths = vec![8, 7, 9];
        assert_eq!(
            format_row(&["Name", "Version", "Status"], &widths),
            "Name      Version  Status"
        );
        assert_eq!(
            format_row(&["----", "-------", "------"], &widths),
            "----      -------  ------"
        );
        assert_eq!(
            format_row(&["MangaDex", "1.4.2", "installed"], &widths),
            "MangaDex  1.4.2    installed"
        );
    }
}
