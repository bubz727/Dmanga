use crate::error::{DmangaError, Result};
use crate::model::Chapter;

/// A single chapter range selector (`start..=end` inclusive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChapterRange {
    pub start: f32,
    pub end: f32,
}

impl ChapterRange {
    pub fn contains(&self, num: f32) -> bool {
        num + 1e-4 >= self.start && num - 1e-4 <= self.end
    }
}

/// Parses comma-separated chapter range expressions such as `"1-10,14.5,20-25"`.
pub fn parse_ranges(spec: &str) -> Result<Vec<ChapterRange>> {
    let mut ranges = Vec::new();
    for raw_part in spec.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((left, right)) = part.split_once('-') {
            let start: f32 = left.trim().parse().map_err(|_| {
                DmangaError::InvalidUrl(spec.to_string(), format!("invalid range start '{left}'"))
            })?;
            let end: f32 = right.trim().parse().map_err(|_| {
                DmangaError::InvalidUrl(spec.to_string(), format!("invalid range end '{right}'"))
            })?;
            let (lo, hi) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            ranges.push(ChapterRange { start: lo, end: hi });
        } else {
            let single: f32 = part.parse().map_err(|_| {
                DmangaError::InvalidUrl(
                    spec.to_string(),
                    format!("invalid chapter number '{part}'"),
                )
            })?;
            ranges.push(ChapterRange {
                start: single,
                end: single,
            });
        }
    }
    Ok(ranges)
}

/// Extracts an effective numeric chapter number from `chapter.number`, falling back to
/// parsing `Ch.<n>` / `Chapter <n>` from `chapter.name` when the extension reports `-1`.
pub fn effective_chapter_number(chapter: &Chapter) -> Option<f32> {
    if chapter.number >= 0.0 {
        return Some(chapter.number);
    }
    extract_number_from_name(&chapter.name)
}

/// Parses a chapter number from common prefixes (`Chapter 12`, `Ch. 4.5`, `#101`, `第3話`, etc.).
pub fn extract_number_from_name(name: &str) -> Option<f32> {
    let lower = name.to_ascii_lowercase();
    for prefix in [
        "chapter", "chap", "ch.", "ch ", "ep.", "ep ", "#", "＃", "第",
    ] {
        if let Some(pos) = lower.find(prefix) {
            let after = &lower[pos + prefix.len()..];
            let trimmed = after.trim_start_matches([' ', '.', ':', '-', '_']);
            let num_str: String = trimmed
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(val) = num_str.parse::<f32>() {
                return Some(val);
            }
        }
    }
    None
}

/// Filters a chapter list using optional `--range` and `--latest` selectors.
///
/// Extensions conventionally return chapters newest-first; `--latest N` takes the first `N`
/// chapters after range filtering, then reverses into ascending reading order for download.
pub fn select_chapters(
    chapters: &[Chapter],
    range_spec: Option<&str>,
    latest: Option<usize>,
) -> Result<Vec<Chapter>> {
    let mut selected: Vec<Chapter> = if let Some(spec) = range_spec {
        let ranges = parse_ranges(spec)?;
        chapters
            .iter()
            .filter(|ch| {
                effective_chapter_number(ch).is_some_and(|n| ranges.iter().any(|r| r.contains(n)))
            })
            .cloned()
            .collect()
    } else {
        chapters.to_vec()
    };

    if let Some(limit) = latest {
        selected.truncate(limit);
    }

    // Download in ascending chapter order (oldest selected first).
    selected.reverse();
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(name: &str, number: f32) -> Chapter {
        Chapter {
            url: format!("/ch/{name}"),
            name: name.to_string(),
            number,
            date_upload: 0,
            scanlator: None,
            memo: serde_json::json!({}),
        }
    }

    #[test]
    fn filters_ranges_decimals_and_fallback_name_numbers() {
        let list = vec![
            mk("Ch.15", 15.0),
            mk("Ch.14.5 - Extra", -1.0),
            mk("Ch.10", 10.0),
            mk("Ch.1", 1.0),
        ];

        let res = select_chapters(&list, Some("1,14.5-15"), None).unwrap();
        let names: Vec<_> = res.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Ch.1", "Ch.14.5 - Extra", "Ch.15"]);

        let latest = select_chapters(&list, None, Some(2)).unwrap();
        let latest_names: Vec<_> = latest.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(latest_names, vec!["Ch.14.5 - Extra", "Ch.15"]);
    }
}
