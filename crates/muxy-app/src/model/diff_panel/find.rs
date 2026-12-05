use super::compare::{Comparison, Row};
use super::selection::text;
use std::ops::Range;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Match {
    pub(crate) row: u32,
    pub(crate) old: bool,
    pub(crate) both: bool,
    pub(crate) range: Range<usize>,
}

fn occurrences(text: &str, query: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    let same = |left: char, right: char| {
        left == right || (!case_sensitive && left.to_lowercase().eq(right.to_lowercase()))
    };
    let mut from = 0;
    for (start, _) in text.char_indices() {
        if start < from {
            continue;
        }
        let mut haystack = text[start..].char_indices();
        let mut end = None;
        for wanted in query.chars() {
            match haystack.next() {
                Some((offset, character)) if same(character, wanted) => {
                    end = Some(start + offset + character.len_utf8());
                }
                _ => {
                    end = None;
                    break;
                }
            }
        }
        if let Some(end) = end {
            found.push(start..end);
            from = end;
        }
    }
    found
}

pub(crate) fn matches(
    comparison: &Comparison,
    rows: &[Row],
    inline: bool,
    query: &str,
    case_sensitive: bool,
) -> Vec<Match> {
    let mut found = Vec::new();
    for (index, row) in (0_u32..).zip(rows) {
        let sides: &[(bool, bool)] = if inline {
            &[(false, false)]
        } else if row.change.is_none() {
            &[(false, true)]
        } else {
            &[(true, false), (false, false)]
        };
        for &(old, both) in sides {
            let old = old || (inline && row.new.is_none());
            let Some(line) = text(comparison, *row, old, inline) else {
                continue;
            };
            found.extend(
                occurrences(line, query, case_sensitive)
                    .into_iter()
                    .map(|range| Match {
                        row: index,
                        old,
                        both,
                        range,
                    }),
            );
        }
    }
    found
}
