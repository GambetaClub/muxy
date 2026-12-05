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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Options {
    pub(crate) case: bool,
    pub(crate) word: bool,
    pub(crate) regex: bool,
}

fn pattern(query: &str, options: Options) -> Option<regex::Regex> {
    let text = if options.regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    let text = if options.word {
        format!(r"\b(?:{text})\b")
    } else {
        text
    };
    regex::RegexBuilder::new(&text)
        .case_insensitive(!options.case)
        .build()
        .ok()
}

pub(crate) fn matches(
    comparison: &Comparison,
    rows: &[Row],
    inline: bool,
    query: &str,
    options: Options,
) -> Vec<Match> {
    let mut found = Vec::new();
    let Some(pattern) = pattern(query, options).filter(|_| !query.is_empty()) else {
        return found;
    };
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
                pattern
                    .find_iter(line)
                    .filter(|found| !found.is_empty())
                    .map(|found| Match {
                        row: index,
                        old,
                        both,
                        range: found.range(),
                    }),
            );
        }
    }
    found
}
