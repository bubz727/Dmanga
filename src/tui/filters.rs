use std::collections::BTreeSet;

use crate::model::FilterItem;

/// Identifies a filter item inside a two-level filter tree (top-level or inside a `Group`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterPath {
    Top(usize),
    Child { group: usize, child: usize },
}

/// Flattened row used to render and navigate the per-source filter popup.
#[derive(Debug, Clone)]
pub struct FilterRow {
    pub path: FilterPath,
    pub indent: usize,
    pub expanded: bool,
}

/// Flattens top-level filters and any expanded groups into a navigable row list.
pub fn flatten_filters(
    filters: &[FilterItem],
    expanded_groups: &BTreeSet<usize>,
) -> Vec<FilterRow> {
    let mut rows = Vec::new();
    for (idx, item) in filters.iter().enumerate() {
        match item {
            FilterItem::Group { items, .. } => {
                let expanded = expanded_groups.contains(&idx);
                rows.push(FilterRow {
                    path: FilterPath::Top(idx),
                    indent: 0,
                    expanded,
                });
                if expanded {
                    for child_idx in 0..items.len() {
                        rows.push(FilterRow {
                            path: FilterPath::Child {
                                group: idx,
                                child: child_idx,
                            },
                            indent: 1,
                            expanded: false,
                        });
                    }
                }
            }
            _ => {
                rows.push(FilterRow {
                    path: FilterPath::Top(idx),
                    indent: 0,
                    expanded: false,
                });
            }
        }
    }
    rows
}

/// Returns an immutable reference to the filter at `path`.
pub fn get_filter(filters: &[FilterItem], path: FilterPath) -> Option<&FilterItem> {
    match path {
        FilterPath::Top(i) => filters.get(i),
        FilterPath::Child { group, child } => match filters.get(group)? {
            FilterItem::Group { items, .. } => items.get(child),
            _ => None,
        },
    }
}

/// Returns a mutable reference to the filter at `path`.
pub fn get_filter_mut(filters: &mut [FilterItem], path: FilterPath) -> Option<&mut FilterItem> {
    match path {
        FilterPath::Top(i) => filters.get_mut(i),
        FilterPath::Child { group, child } => match filters.get_mut(group)? {
            FilterItem::Group { items, .. } => items.get_mut(child),
            _ => None,
        },
    }
}

/// Advances a filter's value on primary activation (`Space` / `Enter`).
/// Returns `true` when the item is a `Text` filter and the caller should enter inline text editing.
pub fn activate_filter(
    filters: &mut [FilterItem],
    expanded_groups: &mut BTreeSet<usize>,
    path: FilterPath,
) -> bool {
    if let FilterPath::Top(idx) = path
        && matches!(filters.get(idx), Some(FilterItem::Group { .. }))
    {
        if !expanded_groups.remove(&idx) {
            expanded_groups.insert(idx);
        }
        return false;
    }

    let Some(item) = get_filter_mut(filters, path) else {
        return false;
    };
    match item {
        FilterItem::Text { .. } => true,
        FilterItem::CheckBox { state, .. } => {
            *state = !*state;
            false
        }
        FilterItem::TriState { state, .. } => {
            *state = (*state + 1) % 3;
            false
        }
        FilterItem::Select { values, state, .. } => {
            if !values.is_empty() {
                *state = (*state + 1) % values.len();
            }
            false
        }
        FilterItem::Sort {
            values,
            index,
            ascending,
            ..
        } => {
            if !values.is_empty() {
                if index.is_none() {
                    *index = Some(0);
                    *ascending = false;
                } else {
                    *ascending = !*ascending;
                }
            }
            false
        }
        FilterItem::Header { .. } | FilterItem::Separator { .. } | FilterItem::Group { .. } => {
            false
        }
    }
}

/// Steps a `Select`, `Sort`, or `Group` filter left (`delta = -1`) or right (`delta = 1`).
pub fn step_filter(
    filters: &mut [FilterItem],
    expanded_groups: &mut BTreeSet<usize>,
    path: FilterPath,
    forward: bool,
) {
    if let FilterPath::Top(idx) = path
        && matches!(filters.get(idx), Some(FilterItem::Group { .. }))
    {
        if forward {
            expanded_groups.insert(idx);
        } else {
            expanded_groups.remove(&idx);
        }
        return;
    }

    let Some(item) = get_filter_mut(filters, path) else {
        return;
    };
    match item {
        FilterItem::Select { values, state, .. } => {
            if !values.is_empty() {
                *state = if forward {
                    (*state + 1) % values.len()
                } else if *state == 0 {
                    values.len() - 1
                } else {
                    *state - 1
                };
            }
        }
        FilterItem::Sort {
            values,
            index,
            ascending,
            ..
        } => {
            if !values.is_empty() {
                let cur = index.unwrap_or(0);
                let next = if forward {
                    (cur + 1) % values.len()
                } else if cur == 0 {
                    values.len() - 1
                } else {
                    cur - 1
                };
                *index = Some(next);
                if index.is_none() {
                    *ascending = false;
                }
            }
        }
        FilterItem::TriState { state, .. } => {
            *state = if forward {
                (*state + 1) % 3
            } else {
                (*state + 2) % 3
            };
        }
        FilterItem::CheckBox { state, .. } => {
            *state = !*state;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatten_and_mutate_group_child() {
        let mut filters = vec![FilterItem::Group {
            name: "Genres".to_string(),
            items: vec![FilterItem::TriState {
                name: "Action".to_string(),
                state: 0,
            }],
        }];
        let mut expanded = BTreeSet::new();
        assert_eq!(flatten_filters(&filters, &expanded).len(), 1);

        activate_filter(&mut filters, &mut expanded, FilterPath::Top(0));
        let rows = flatten_filters(&filters, &expanded);
        assert_eq!(rows.len(), 2);

        activate_filter(&mut filters, &mut expanded, rows[1].path);
        assert_eq!(
            get_filter(&filters, rows[1].path),
            Some(&FilterItem::TriState {
                name: "Action".to_string(),
                state: 1,
            })
        );
    }
}
