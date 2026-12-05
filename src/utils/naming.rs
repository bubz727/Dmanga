use crate::model::Chapter;

const MAX_COMPONENT_LEN: usize = 120;

const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Sanitizes a single directory or file name component for safe use on Windows, Linux, and macOS.
///
/// Replaces illegal path characters (`\ / : * ? " < > |` and ASCII control chars), collapses
/// whitespace, strips trailing dots/spaces, avoids Windows reserved device names, and caps length.
pub fn sanitize_path_component(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        if matches!(
            ch,
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'..='\x1f'
        ) {
            cleaned.push('-');
        } else {
            cleaned.push(ch);
        }
    }

    // Collapse repeated whitespace into single spaces.
    let collapsed: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c.is_whitespace());

    let truncated: String = trimmed.chars().take(MAX_COMPONENT_LEN).collect();
    let final_name = truncated
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string();

    if final_name.is_empty() {
        return "untitled".to_string();
    }

    let upper_stem = final_name
        .split('.')
        .next()
        .unwrap_or(&final_name)
        .to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&upper_stem.as_str()) {
        format!("_{final_name}")
    } else {
        final_name
    }
}

/// Formats a clean, Windows-safe folder name for a chapter.
pub fn format_chapter_folder(chapter: &Chapter) -> String {
    let sanitized_name = sanitize_path_component(&chapter.name);
    if chapter.number >= 0.0 {
        let num_str = format_chapter_number(chapter.number);
        let lower = sanitized_name.to_ascii_lowercase();
        if lower.contains(&format!("ch {num_str}"))
            || lower.contains(&format!("ch.{num_str}"))
            || lower.contains(&format!("ch. {num_str}"))
            || lower.contains(&format!("chapter {num_str}"))
        {
            sanitized_name
        } else {
            sanitize_path_component(&format!("Ch {num_str} - {sanitized_name}"))
        }
    } else {
        sanitized_name
    }
}

/// Formats a chapter float without unnecessary trailing `.0` (e.g. `12.0` -> `"12"`, `14.5` -> `"14.5"`).
pub fn format_chapter_number(num: f32) -> String {
    if (num - num.round()).abs() < 1e-4 {
        format!("{}", num.round() as i64)
    } else {
        let s = format!("{num:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Formats a 1-based image index with at least `min_padding` zero-padded digits (`1..=6`),
/// prefixed with an optional Windows-safe prefix (e.g. `"page_"` -> `"page_001"`).
pub fn format_page_stem(
    one_based_index: usize,
    total_pages: usize,
    prefix: &str,
    min_padding: usize,
) -> String {
    let mut digits = min_padding.clamp(1, 6);
    let mut threshold = 10usize.saturating_pow(digits as u32);
    while total_pages >= threshold && digits < 9 {
        digits += 1;
        threshold = threshold.saturating_mul(10);
    }
    let clean_prefix: String = prefix
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'..='\x1f'
            )
        })
        .collect();
    format!("{clean_prefix}{one_based_index:0digits$}")
}

/// Formats a 1-based image index with at least 3 zero-padded digits (`001`, `002`, ..., `1000`).
pub fn format_page_index(one_based_index: usize, total_pages: usize) -> String {
    format_page_stem(one_based_index, total_pages, "", 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_windows_illegal_and_reserved_names() {
        assert_eq!(
            sanitize_path_component("Solo: Leveling? / Vol. 1."),
            "Solo- Leveling- - Vol. 1"
        );
        assert_eq!(sanitize_path_component("CON"), "_CON");
        assert_eq!(sanitize_path_component("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_path_component("   ...  "), "untitled");
    }

    #[test]
    fn formats_page_indices_and_chapter_numbers() {
        assert_eq!(format_page_index(1, 26), "001");
        assert_eq!(format_page_index(42, 1200), "0042");
        assert_eq!(format_chapter_number(12.0), "12");
        assert_eq!(format_chapter_number(14.5), "14.5");
    }
}
