use super::compare::{Comparison, Row};
use muxy_app_core::DiffSelection;
use std::ops::Range;

pub(crate) fn text(comparison: &Comparison, row: Row, old: bool, inline: bool) -> Option<&str> {
    let old_text = || row.old.map(|line| comparison.old[line as usize].as_str());
    let new_text = || row.new.map(|line| comparison.new[line as usize].as_str());
    match (inline, old) {
        (true, _) => new_text().or_else(old_text),
        (false, true) => old_text(),
        (false, false) => new_text(),
    }
}

pub(crate) fn ordered(selection: &DiffSelection) -> ([u32; 2], [u32; 2]) {
    if selection.anchor <= selection.head {
        (selection.anchor, selection.head)
    } else {
        (selection.head, selection.anchor)
    }
}

pub(crate) fn columns(selection: &DiffSelection, row: u32) -> Option<Range<usize>> {
    let (start, end) = ordered(selection);
    if row < start[0] || row > end[0] || start == end {
        return None;
    }
    let from = if row == start[0] {
        start[1] as usize
    } else {
        0
    };
    let to = if row == end[0] {
        end[1] as usize
    } else {
        usize::MAX
    };
    Some(from..to)
}

pub(crate) fn bytes(text: &str, columns: Range<usize>) -> Range<usize> {
    let offset = |column: usize| {
        text.char_indices()
            .nth(column)
            .map_or(text.len(), |(offset, _)| offset)
    };
    offset(columns.start)..offset(columns.end)
}

fn folded(row: Row, hidden: &[Range<u32>]) -> bool {
    row.change.is_none()
        && row
            .old
            .is_some_and(|old| hidden.iter().any(|region| region.contains(&old)))
}

pub(crate) fn copied(
    comparison: &Comparison,
    rows: &[Row],
    hidden: &[Range<u32>],
    selection: &DiffSelection,
    inline: bool,
) -> String {
    let (start, end) = ordered(selection);
    let last = (end[0] as usize).min(rows.len().saturating_sub(1));
    let mut lines = Vec::new();
    for (index, row) in (start[0]..).zip(rows.get(start[0] as usize..=last).unwrap_or_default()) {
        if folded(*row, hidden) {
            continue;
        }
        let (Some(line), Some(range)) = (
            text(comparison, *row, selection.old, inline),
            columns(selection, index),
        ) else {
            continue;
        };
        lines.push(&line[bytes(line, range)]);
    }
    lines.join("\n")
}

pub(crate) fn word(text: &str, column: usize) -> Range<u32> {
    let characters: Vec<char> = text.chars().collect();
    let class = |character: char| {
        if character.is_alphanumeric() || character == '_' {
            0
        } else if character.is_whitespace() {
            1
        } else {
            2
        }
    };
    let Some(&here) = characters.get(column.min(characters.len().saturating_sub(1))) else {
        return 0..0;
    };
    let column = column.min(characters.len() - 1);
    let kind = class(here);
    let start = characters[..column]
        .iter()
        .rposition(|character| class(*character) != kind)
        .map_or(0, |index| index + 1);
    let end = characters[column..]
        .iter()
        .position(|character| class(*character) != kind)
        .map_or(characters.len(), |length| column + length);
    let index = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    index(start)..index(end)
}

pub(crate) fn line_length(comparison: &Comparison, row: Row, old: bool, inline: bool) -> u32 {
    text(comparison, row, old, inline).map_or(0, |text| {
        u32::try_from(text.chars().count()).unwrap_or(u32::MAX)
    })
}
