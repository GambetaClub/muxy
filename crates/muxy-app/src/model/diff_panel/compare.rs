use imara_diff::{Algorithm, Diff, InternedInput};
use std::ops::Range;

const CONTEXT: u32 = 3;
const MIN_HIDDEN: u32 = 3;
const SIMILAR: usize = 350;
const ALIGN_CELLS: usize = 250_000;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Row {
    pub(crate) old: Option<u32>,
    pub(crate) new: Option<u32>,
    pub(crate) change: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Change {
    pub(crate) old: Range<u32>,
    pub(crate) new: Range<u32>,
    pub(crate) side_by_side: Range<u32>,
    pub(crate) inline: Range<u32>,
}

#[derive(Debug, Default)]
pub(crate) struct Comparison {
    pub(crate) old: Vec<String>,
    pub(crate) new: Vec<String>,
    pub(crate) old_marks: Vec<Vec<Range<usize>>>,
    pub(crate) new_marks: Vec<Vec<Range<usize>>>,
    pub(crate) side_by_side: Vec<Row>,
    pub(crate) inline: Vec<Row>,
    pub(crate) changes: Vec<Change>,
}

impl Comparison {
    pub(crate) fn new(old: &str, new: &str) -> Self {
        let input = InternedInput::new(old, new);
        let mut diff = Diff::compute(Algorithm::Myers, &input);
        diff.postprocess_lines(&input);
        let old: Vec<String> = old.lines().map(str::to_owned).collect();
        let new: Vec<String> = new.lines().map(str::to_owned).collect();
        let mut comparison = Self {
            old_marks: vec![Vec::new(); old.len()],
            new_marks: vec![Vec::new(); new.len()],
            old,
            new,
            ..Self::default()
        };
        let (mut old_line, mut new_line) = (0, 0);
        for hunk in diff.hunks() {
            comparison.unchanged(&mut old_line, &mut new_line, hunk.before.start);
            comparison.change(hunk.before, hunk.after);
            old_line = comparison.changes.last().map_or(0, |change| change.old.end);
            new_line = comparison.changes.last().map_or(0, |change| change.new.end);
        }
        let end = u32::try_from(comparison.old.len()).unwrap_or(u32::MAX);
        comparison.unchanged(&mut old_line, &mut new_line, end);
        comparison
    }

    fn unchanged(&mut self, old: &mut u32, new: &mut u32, until: u32) {
        while *old < until {
            let row = Row {
                old: Some(*old),
                new: Some(*new),
                change: None,
            };
            self.side_by_side.push(row);
            self.inline.push(row);
            *old += 1;
            *new += 1;
        }
    }

    fn change(&mut self, old: Range<u32>, new: Range<u32>) {
        let index = u32::try_from(self.changes.len()).ok();
        let side_by_side = self.side_by_side.len();
        let inline = self.inline.len();
        let pairs = align(
            &self.old[old.start as usize..old.end as usize],
            &self.new[new.start as usize..new.end as usize],
        );
        let (mut left, mut right) = (old.start, new.start);
        for (paired_left, paired_right) in pairs
            .into_iter()
            .map(|(left, right)| (old.start + left, new.start + right))
            .chain([(old.end, new.end)])
        {
            self.side_by_side
                .extend((left..paired_left).map(|line| Row {
                    old: Some(line),
                    new: None,
                    change: index,
                }));
            self.side_by_side
                .extend((right..paired_right).map(|line| Row {
                    old: None,
                    new: Some(line),
                    change: index,
                }));
            if paired_left == old.end {
                break;
            }
            let (old_marks, new_marks) = changed_ranges(
                &self.old[paired_left as usize],
                &self.new[paired_right as usize],
            );
            self.old_marks[paired_left as usize] = old_marks;
            self.new_marks[paired_right as usize] = new_marks;
            self.side_by_side.push(Row {
                old: Some(paired_left),
                new: Some(paired_right),
                change: index,
            });
            (left, right) = (paired_left + 1, paired_right + 1);
        }
        self.inline.extend(old.clone().map(|line| Row {
            old: Some(line),
            new: None,
            change: index,
        }));
        self.inline.extend(new.clone().map(|line| Row {
            old: None,
            new: Some(line),
            change: index,
        }));
        let span = |start: usize, end: usize| {
            u32::try_from(start).unwrap_or(u32::MAX)..u32::try_from(end).unwrap_or(u32::MAX)
        };
        self.changes.push(Change {
            old,
            new,
            side_by_side: span(side_by_side, self.side_by_side.len()),
            inline: span(inline, self.inline.len()),
        });
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Collapsing unchanged regions is the next view step"
    )
)]
pub(crate) fn hidden_regions(rows: &[Row]) -> Vec<Range<u32>> {
    let mut regions = Vec::new();
    let mut start = 0;
    let total = rows.len();
    while start < total {
        if rows[start].change.is_some() {
            start += 1;
            continue;
        }
        let end = rows[start..]
            .iter()
            .position(|row| row.change.is_some())
            .map_or(total, |length| start + length);
        let context = CONTEXT as usize;
        let from = if start == 0 { 0 } else { start + context };
        let to = if end == total {
            total
        } else {
            end.saturating_sub(context)
        };
        if to >= from && to - from >= MIN_HIDDEN as usize {
            regions.push(
                u32::try_from(from).unwrap_or(u32::MAX)..u32::try_from(to).unwrap_or(u32::MAX),
            );
        }
        start = end;
    }
    regions
}

fn bigrams(line: &str) -> Vec<(char, char)> {
    let characters: Vec<char> = line.trim().chars().collect();
    let mut bigrams: Vec<(char, char)> = characters
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .collect();
    bigrams.sort_unstable();
    bigrams
}

fn similarity(left: &[(char, char)], right: &[(char, char)]) -> usize {
    if left.is_empty() || right.is_empty() {
        return 0;
    }
    let (mut common, mut a, mut b) = (0, 0, 0);
    while a < left.len() && b < right.len() {
        match left[a].cmp(&right[b]) {
            std::cmp::Ordering::Less => a += 1,
            std::cmp::Ordering::Greater => b += 1,
            std::cmp::Ordering::Equal => {
                common += 1;
                a += 1;
                b += 1;
            }
        }
    }
    2000 * common / (left.len() + right.len())
}

fn align(old: &[String], new: &[String]) -> Vec<(u32, u32)> {
    let old: Vec<_> = old.iter().map(|line| bigrams(line)).collect();
    let new: Vec<_> = new.iter().map(|line| bigrams(line)).collect();
    let score = |left: usize, right: usize| {
        let score = similarity(&old[left], &new[right]);
        (score >= SIMILAR).then_some(score)
    };
    let index = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    if old.len().saturating_mul(new.len()) > ALIGN_CELLS {
        return (0..old.len().min(new.len()))
            .filter(|&line| score(line, line).is_some())
            .map(|line| (index(line), index(line)))
            .collect();
    }
    let width = new.len() + 1;
    let mut best = vec![0_usize; (old.len() + 1) * width];
    for left in (0..old.len()).rev() {
        for right in (0..new.len()).rev() {
            let paired =
                score(left, right).map_or(0, |score| score + best[(left + 1) * width + right + 1]);
            best[left * width + right] = paired
                .max(best[(left + 1) * width + right])
                .max(best[left * width + right + 1]);
        }
    }
    let (mut left, mut right, mut pairs) = (0, 0, Vec::new());
    while left < old.len() && right < new.len() {
        let here = best[left * width + right];
        if here == best[(left + 1) * width + right] {
            left += 1;
        } else if here == best[left * width + right + 1] {
            right += 1;
        } else {
            pairs.push((index(left), index(right)));
            left += 1;
            right += 1;
        }
    }
    pairs
}

fn words(line: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let class = |character: char| {
        if character.is_alphanumeric() || character == '_' {
            0
        } else if character.is_whitespace() {
            1
        } else {
            2
        }
    };
    let mut previous = None;
    for (index, character) in line.char_indices() {
        let kind = class(character);
        if index > start && (previous != Some(kind) || kind == 2) {
            tokens.push(&line[start..index]);
            start = index;
        }
        previous = Some(kind);
    }
    if start < line.len() {
        tokens.push(&line[start..]);
    }
    tokens
}

fn changed_ranges(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let (old_words, new_words) = (words(old), words(new));
    let mut input = InternedInput::default();
    input.update_before(old_words.iter().copied());
    input.update_after(new_words.iter().copied());
    let diff = Diff::compute(Algorithm::Histogram, &input);
    let offsets = |words: &[&str]| {
        let mut offsets = Vec::with_capacity(words.len() + 1);
        let mut offset = 0;
        offsets.push(0);
        for word in words {
            offset += word.len();
            offsets.push(offset);
        }
        offsets
    };
    let (old_offsets, new_offsets) = (offsets(&old_words), offsets(&new_words));
    let mut old_ranges = Vec::new();
    let mut new_ranges = Vec::new();
    for hunk in diff.hunks() {
        let mut left =
            old_offsets[hunk.before.start as usize]..old_offsets[hunk.before.end as usize];
        let mut right =
            new_offsets[hunk.after.start as usize]..new_offsets[hunk.after.end as usize];
        if !left.is_empty() && !right.is_empty() {
            let (old_part, new_part) = (&old[left.clone()], &new[right.clone()]);
            let prefix = common_prefix(old_part, new_part);
            let suffix = common_prefix_rev(&old_part[prefix..], &new_part[prefix..]);
            left = left.start + prefix..left.end - suffix;
            right = right.start + prefix..right.end - suffix;
        }
        if !left.is_empty() {
            old_ranges.push(left);
        }
        if !right.is_empty() {
            new_ranges.push(right);
        }
    }
    (old_ranges, new_ranges)
}

fn common_prefix(left: &str, right: &str) -> usize {
    left.char_indices()
        .zip(right.chars())
        .find(|((_, a), b)| a != b)
        .map_or_else(|| left.len().min(right.len()), |((index, _), _)| index)
}

fn common_prefix_rev(left: &str, right: &str) -> usize {
    left.chars()
        .rev()
        .zip(right.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum()
}

#[cfg(test)]
mod tests;
