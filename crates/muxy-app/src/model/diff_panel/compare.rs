use imara_diff::{Algorithm, Diff, InternedInput};
use std::ops::Range;

pub(crate) const CONTEXT: usize = 3;
const REVEAL: u32 = 20;
const MIN_HIDDEN: u32 = 3;
const SIMILAR: usize = 300;
const ALIGN_CELLS: usize = 250_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Line {
    Row(u32, Row),
    Hidden(Range<u32>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Reveal {
    Above,
    Below,
    All,
}

pub(crate) fn lines(rows: &[Row], hidden: &[Range<u32>]) -> Vec<Line> {
    let mut lines = Vec::with_capacity(rows.len());
    let mut regions = hidden.iter().peekable();
    for (index, row) in (0_u32..).zip(rows) {
        let old = row.old.filter(|_| row.change.is_none());
        while regions
            .next_if(|region| old.is_some_and(|old| old >= region.end))
            .is_some()
        {}
        match (old, regions.peek()) {
            (Some(old), Some(region)) if region.contains(&old) => {
                if old == region.start {
                    lines.push(Line::Hidden((*region).clone()));
                }
            }
            _ => lines.push(Line::Row(index, *row)),
        }
    }
    lines
}

pub(crate) fn change_start(lines: &[Line], change: u32) -> Option<usize> {
    lines
        .iter()
        .position(|line| matches!(line, Line::Row(_, row) if row.change == Some(change)))
}

pub(crate) fn step_change(
    lines: &[Line],
    count: usize,
    current: Option<u32>,
    top: usize,
    forward: bool,
) -> Option<u32> {
    let count = u32::try_from(count).ok().filter(|count| *count > 0)?;
    Some(match current.filter(|current| *current < count) {
        Some(current) if forward => (current + 1) % count,
        Some(current) => (current + count - 1) % count,
        None => {
            let starts = (0..count).map(|change| (change, change_start(lines, change)));
            if forward {
                starts
                    .filter(|(_, start)| start.is_some_and(|start| start >= top))
                    .map(|(change, _)| change)
                    .next()
                    .unwrap_or(0)
            } else {
                starts
                    .filter(|(_, start)| start.is_some_and(|start| start < top))
                    .map(|(change, _)| change)
                    .next_back()
                    .unwrap_or(count - 1)
            }
        }
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mark {
    Removed,
    Added,
    Moved,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Move {
    pub(crate) old: Range<u32>,
    pub(crate) new: Range<u32>,
    pub(crate) edited: bool,
}

const MIN_MOVE: usize = 3;
const MOVE_PAIRS: usize = 20_000;

fn unchanged_pairs(left: &[&str], right: &[&str]) -> Vec<(usize, usize)> {
    let mut input = InternedInput::default();
    input.update_before(left.iter().copied());
    input.update_after(right.iter().copied());
    let diff = Diff::compute(Algorithm::Histogram, &input);
    let (mut a, mut b, mut pairs) = (0, 0, Vec::new());
    for hunk in diff.hunks() {
        while a < hunk.before.start as usize {
            pairs.push((a, b));
            a += 1;
            b += 1;
        }
        a = hunk.before.end as usize;
        b = hunk.after.end as usize;
    }
    while a < left.len() && b < right.len() {
        pairs.push((a, b));
        a += 1;
        b += 1;
    }
    pairs
}

type Hunk = (Range<u32>, Range<u32>);

#[derive(Clone, Copy)]
enum Budget {
    Capped,
    Until(std::time::Instant),
    Unbounded,
}

impl Budget {
    fn capped(self) -> bool {
        matches!(self, Self::Capped)
    }

    fn late(self) -> bool {
        matches!(self, Self::Until(deadline) if std::time::Instant::now() > deadline)
    }
}

fn moves(old: &[String], new: &[String], hunks: &[Hunk], budget: Budget) -> Option<Vec<Move>> {
    let removals: Vec<usize> = (0..hunks.len())
        .filter(|index| hunks[*index].0.len() >= MIN_MOVE)
        .collect();
    let additions: Vec<usize> = (0..hunks.len())
        .filter(|index| hunks[*index].1.len() >= MIN_MOVE)
        .collect();
    if budget.capped() && removals.len().saturating_mul(additions.len()) > MOVE_PAIRS {
        return None;
    }
    let text = |lines: &[String], range: &Range<u32>| -> Vec<String> {
        lines[range.start as usize..range.end as usize]
            .iter()
            .map(|line| line.trim().to_owned())
            .collect()
    };
    let mut candidates = Vec::new();
    for &removal in &removals {
        if budget.late() {
            return None;
        }
        let left = text(old, &hunks[removal].0);
        let left: Vec<&str> = left.iter().map(String::as_str).collect();
        for &addition in additions.iter().filter(|addition| **addition != removal) {
            let right = text(new, &hunks[addition].1);
            let right: Vec<&str> = right.iter().map(String::as_str).collect();
            let pairs: Vec<(usize, usize)> = unchanged_pairs(&left, &right)
                .into_iter()
                .filter(|(a, _)| !left[*a].is_empty())
                .collect();
            let (Some(first), Some(last)) = (pairs.first(), pairs.last()) else {
                continue;
            };
            let span = (last.0 - first.0 + 1).max(last.1 - first.1 + 1);
            if pairs.len() < MIN_MOVE || pairs.len() * 10 < span * 6 {
                continue;
            }
            let index = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
            let old_start = hunks[removal].0.start;
            let new_start = hunks[addition].1.start;
            let moved = Move {
                old: old_start + index(first.0)..old_start + index(last.0 + 1),
                new: new_start + index(first.1)..new_start + index(last.1 + 1),
                edited: left[first.0..=last.0] != right[first.1..=last.1],
            };
            candidates.push((pairs.len(), removal, addition, moved));
        }
    }
    candidates.sort_by(|left, right| right.0.cmp(&left.0));
    let (mut sources, mut targets, mut found) = (Vec::new(), Vec::new(), Vec::new());
    for (_, removal, addition, moved) in candidates {
        if !sources.contains(&removal) && !targets.contains(&addition) {
            sources.push(removal);
            targets.push(addition);
            found.push(moved);
        }
    }
    found.sort_by_key(|moved| moved.new.start);
    Some(found)
}

fn slide(
    hunks: &mut Vec<Hunk>,
    old: &[String],
    new: &[String],
    moved: &Move,
    on_old: bool,
) -> bool {
    let flip = |(before, after): Hunk| {
        if on_old {
            (after, before)
        } else {
            (before, after)
        }
    };
    let (moved_other, moved_here) = flip((moved.old.clone(), moved.new.clone()));
    let (other, here) = if on_old { (new, old) } else { (old, new) };
    let Some(at) = hunks
        .iter()
        .position(|hunk| flip(hunk.clone()).1.end == moved_here.end)
    else {
        return false;
    };
    let (before, after) = flip(hunks[at].clone());
    let (end, partner) = (after.end as usize, before.end);
    let next_free = hunks
        .get(at + 1)
        .is_none_or(|hunk| flip(hunk.clone()).0.start > partner);
    let continues = hunks
        .iter()
        .any(|hunk| flip(hunk.clone()).0.contains(&moved_other.end))
        && other.get(moved_other.end as usize) == here.get(end);
    let Some(split) = (after.start..moved_here.start)
        .rev()
        .find(|line| here.get(*line as usize) == other.get(partner as usize))
    else {
        return false;
    };
    if !next_free || !continues || here.get(end) != other.get(partner as usize) {
        return false;
    }
    let first = flip((before.clone(), after.start..split));
    let second = flip((partner + 1..partner + 1, split + 1..after.end + 1));
    let keep_first = !(first.0.is_empty() && first.1.is_empty());
    hunks.splice(
        at..=at,
        keep_first.then_some(first).into_iter().chain([second]),
    );
    true
}

pub(crate) fn ruler_marks(lines: &[Line], moves: &[Move]) -> Vec<(Mark, Range<usize>)> {
    let mut marks: Vec<(Mark, Range<usize>)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let Line::Row(_, row) = line else {
            continue;
        };
        if row.change.is_none() {
            continue;
        }
        let shifted = moves.iter().any(|found| {
            row.old.is_some_and(|old| found.old.contains(&old))
                || row.new.is_some_and(|new| found.new.contains(&new))
        });
        for (mark, on) in [
            (Mark::Removed, row.old.is_some()),
            (Mark::Added, row.new.is_some()),
            (Mark::Moved, shifted),
        ] {
            if !on {
                continue;
            }
            match marks.iter_mut().rev().find(|(kind, _)| *kind == mark) {
                Some((_, span)) if span.end == index => span.end = index + 1,
                _ => marks.push((mark, index..index + 1)),
            }
        }
    }
    marks
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Row counts on a ruler a few hundred pixels tall"
)]
fn ruler_total(offsets: &[u32], viewport: f32) -> f32 {
    (offsets.last().copied().unwrap_or(0) as f32)
        .max(viewport)
        .max(1.0)
}

pub(crate) fn ruler_share(offsets: &[u32], rows: f32, viewport: f32) -> f32 {
    rows / ruler_total(offsets, viewport)
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Row counts on a ruler a few hundred pixels tall"
)]
pub(crate) fn ruler_offset(offsets: &[u32], index: usize) -> f32 {
    offsets[index.min(offsets.len().saturating_sub(1))] as f32
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Row counts on a ruler a few hundred pixels tall"
)]
pub(crate) fn ruler_scroll(offsets: &[u32], share: f32, viewport: f32) -> (usize, f32) {
    let content = offsets.last().copied().unwrap_or(0) as f32;
    let top = (share.clamp(0.0, 1.0) * ruler_total(offsets, viewport) - viewport / 2.0)
        .clamp(0.0, (content - viewport).max(0.0));
    let index = offsets
        .partition_point(|offset| *offset as f32 <= top)
        .saturating_sub(1)
        .min(offsets.len().saturating_sub(2));
    (index, top - ruler_offset(offsets, index))
}

pub(crate) fn file_line(lines: &[Line], index: usize) -> u32 {
    match lines.get(index) {
        Some(Line::Row(_, Row { new: Some(new), .. })) => *new,
        Some(Line::Row(..)) => lines[index..]
            .iter()
            .find_map(|line| match line {
                Line::Row(_, Row { new: Some(new), .. }) => Some(*new),
                _ => None,
            })
            .unwrap_or(u32::MAX),
        Some(Line::Hidden(region)) => lines[..index]
            .iter()
            .rev()
            .find_map(|line| match line {
                Line::Row(
                    _,
                    Row {
                        old: Some(old),
                        new: Some(new),
                        change: None,
                    },
                ) => Some(new + (region.start - old)),
                _ => None,
            })
            .unwrap_or(region.start),
        None => u32::MAX,
    }
}

const SYMBOLS: [&str; 11] = [
    "fn",
    "impl",
    "trait",
    "struct",
    "enum",
    "mod",
    "class",
    "def",
    "function",
    "interface",
    "namespace",
];

fn indent(line: &str) -> Option<usize> {
    let rest = line.trim_start();
    (!rest.is_empty()).then(|| {
        line[..line.len() - rest.len()]
            .chars()
            .map(|character| if character == '\t' { 4 } else { 1 })
            .sum()
    })
}

fn symbol(line: &str) -> Option<String> {
    let words: Vec<&str> = line
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .filter(|word| !word.is_empty())
        .collect();
    let at = words.iter().position(|word| SYMBOLS.contains(word))?;
    let name = words.get(at + 1).filter(|name| !SYMBOLS.contains(name))?;
    Some(format!("{} {name}", words[at]))
}

pub(crate) fn enclosing(lines: &[String], line: u32) -> Vec<String> {
    let Some(mut depth) = lines[line as usize..].iter().find_map(|line| indent(line)) else {
        return Vec::new();
    };
    let mut chain = Vec::new();
    for text in lines[..line as usize].iter().rev() {
        if depth == 0 {
            break;
        }
        let Some(level) = indent(text).filter(|level| *level < depth) else {
            continue;
        };
        depth = level;
        if let Some(name) = symbol(text) {
            chain.push(name);
        }
    }
    chain.reverse();
    chain
}

pub(crate) fn reveal(hidden: &mut Vec<Range<u32>>, start: u32, how: Reveal) {
    let Some(index) = hidden.iter().position(|region| region.start == start) else {
        return;
    };
    let region = &mut hidden[index];
    match how {
        Reveal::Above => region.start = (region.start + REVEAL).min(region.end),
        Reveal::Below => region.end = region.end.saturating_sub(REVEAL).max(region.start),
        Reveal::All => region.end = region.start,
    }
    if hidden[index].is_empty() {
        hidden.remove(index);
    }
}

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
    pub(crate) moves: Vec<Move>,
    pub(crate) moves_capped: bool,
    pub(crate) align_capped: bool,
    pub(crate) ignore_whitespace: bool,
}

impl Comparison {
    pub(crate) fn new(old: &str, new: &str, ignore_whitespace: bool) -> Self {
        Self::compute(old, new, ignore_whitespace, Budget::Capped).unwrap_or_default()
    }

    pub(crate) fn exact(
        old: &str,
        new: &str,
        ignore_whitespace: bool,
        deadline: Option<std::time::Instant>,
    ) -> Option<Self> {
        let budget = deadline.map_or(Budget::Unbounded, Budget::Until);
        Self::compute(old, new, ignore_whitespace, budget)
    }

    pub(crate) fn line_counts(&self) -> (u64, u64) {
        self.changes
            .iter()
            .fold((0, 0), |(added, removed), change| {
                (
                    added + u64::from(change.new.end - change.new.start),
                    removed + u64::from(change.old.end - change.old.start),
                )
            })
    }

    pub(crate) fn stopped_early(&self) -> bool {
        self.moves_capped || self.align_capped
    }

    fn compute(old: &str, new: &str, ignore_whitespace: bool, budget: Budget) -> Option<Self> {
        let mut input = InternedInput::default();
        input.update_before(old.lines().map(|line| line_key(line, ignore_whitespace)));
        input.update_after(new.lines().map(|line| line_key(line, ignore_whitespace)));
        let mut diff = Diff::compute(Algorithm::Myers, &input);
        diff.postprocess_lines(&input);
        let old: Vec<String> = old.lines().map(str::to_owned).collect();
        let new: Vec<String> = new.lines().map(str::to_owned).collect();
        let mut comparison = Self {
            old_marks: vec![Vec::new(); old.len()],
            new_marks: vec![Vec::new(); new.len()],
            old,
            new,
            ignore_whitespace,
            ..Self::default()
        };
        let mut hunks: Vec<Hunk> = diff.hunks().map(|hunk| (hunk.before, hunk.after)).collect();
        let key = |line: &String| line_key(line, ignore_whitespace).to_owned();
        let found = moves(&comparison.old, &comparison.new, &hunks, budget).map(|found| {
            let old: Vec<String> = comparison.old.iter().map(key).collect();
            let new: Vec<String> = comparison.new.iter().map(key).collect();
            let slid = found.iter().fold(false, |slid, moved| {
                slide(&mut hunks, &old, &new, moved, false)
                    | slide(&mut hunks, &old, &new, moved, true)
                    | slid
            });
            if slid {
                moves(&comparison.old, &comparison.new, &hunks, budget).unwrap_or(found)
            } else {
                found
            }
        });
        let (mut old_line, mut new_line) = (0, 0);
        for (before, after) in hunks {
            if budget.late() {
                return None;
            }
            comparison.unchanged(&mut old_line, &mut new_line, before.start);
            comparison.change(before, after, budget);
            old_line = comparison.changes.last().map_or(0, |change| change.old.end);
            new_line = comparison.changes.last().map_or(0, |change| change.new.end);
        }
        let end = u32::try_from(comparison.old.len()).unwrap_or(u32::MAX);
        comparison.unchanged(&mut old_line, &mut new_line, end);
        match found {
            Some(found) => comparison.moves = comparison.widened(found),
            None => comparison.moves_capped = true,
        }
        (!budget.late()).then_some(comparison)
    }

    pub(crate) fn label_line(&self, moved: &Move, old: bool) -> u32 {
        let (range, lines) = if old {
            (&moved.old, &self.old)
        } else {
            (&moved.new, &self.new)
        };
        range
            .clone()
            .find(|line| !lines[*line as usize].trim().is_empty())
            .unwrap_or(range.start)
    }

    fn widened(&self, mut moves: Vec<Move>) -> Vec<Move> {
        let hunk = |old: bool, line: u32| {
            self.changes.iter().find_map(|change| {
                let hunk = if old { &change.old } else { &change.new };
                hunk.contains(&line).then(|| hunk.clone())
            })
        };
        for index in 0..moves.len() {
            let (Some(old_hunk), Some(new_hunk)) = (
                hunk(true, moves[index].old.start),
                hunk(false, moves[index].new.start),
            ) else {
                continue;
            };
            let free = |old: bool, line: u32| {
                let (hunk, lines) = if old {
                    (&old_hunk, &self.old)
                } else {
                    (&new_hunk, &self.new)
                };
                hunk.contains(&line)
                    && lines[line as usize].trim().is_empty()
                    && !moves.iter().enumerate().any(|(other, moved)| {
                        other != index && if old { &moved.old } else { &moved.new }.contains(&line)
                    })
            };
            let mut grown = moves[index].clone();
            while grown.old.start > 0
                && grown.new.start > 0
                && free(true, grown.old.start - 1)
                && free(false, grown.new.start - 1)
            {
                grown.old.start -= 1;
                grown.new.start -= 1;
            }
            while free(true, grown.old.end) && free(false, grown.new.end) {
                grown.old.end += 1;
                grown.new.end += 1;
            }
            moves[index] = grown;
        }
        moves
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

    fn change(&mut self, old: Range<u32>, new: Range<u32>, budget: Budget) {
        let index = u32::try_from(self.changes.len()).ok();
        let side_by_side = self.side_by_side.len();
        let inline = self.inline.len();
        let (pairs, capped) = align(
            &self.old[old.start as usize..old.end as usize],
            &self.new[new.start as usize..new.end as usize],
            budget,
        );
        self.align_capped |= capped;
        let (mut left, mut right) = (old.start, new.start);
        for (paired_left, paired_right, similar) in pairs
            .into_iter()
            .map(|(left, right, similar)| (old.start + left, new.start + right, similar))
            .chain([(old.end, new.end, false)])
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
            if similar {
                let (old_marks, new_marks) = changed_ranges(
                    &self.old[paired_left as usize],
                    &self.new[paired_right as usize],
                    self.ignore_whitespace,
                );
                self.old_marks[paired_left as usize] = old_marks;
                self.new_marks[paired_right as usize] = new_marks;
            } else if old.len() == 1 && new.len() == 1 {
                let content = |line: &str| {
                    let start = line.len() - line.trim_start().len();
                    (start < line.trim_end().len())
                        .then(|| start..line.trim_end().len())
                        .into_iter()
                        .collect()
                };
                self.old_marks[paired_left as usize] = content(&self.old[paired_left as usize]);
                self.new_marks[paired_right as usize] = content(&self.new[paired_right as usize]);
            }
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
        let context = CONTEXT;
        let from = if start == 0 { 0 } else { start + context };
        let to = if end == total {
            total
        } else {
            end.saturating_sub(context)
        };
        if to >= from
            && to - from >= MIN_HIDDEN as usize
            && let (Some(first), Some(last)) = (rows[from].old, rows[to - 1].old)
        {
            regions.push(first..last + 1);
        }
        start = end;
    }
    regions
}

fn line_key(line: &str, ignore_whitespace: bool) -> &str {
    if ignore_whitespace { line.trim() } else { line }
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

fn align(old: &[String], new: &[String], budget: Budget) -> (Vec<(u32, u32, bool)>, bool) {
    let old: Vec<_> = old.iter().map(|line| bigrams(line)).collect();
    let new: Vec<_> = new.iter().map(|line| bigrams(line)).collect();
    let score = |left: usize, right: usize| {
        let score = similarity(&old[left], &new[right]);
        (score >= SIMILAR).then_some(score)
    };
    let index = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    let capped = budget.capped() && old.len().saturating_mul(new.len()) > ALIGN_CELLS;
    if old.len() == new.len() || capped {
        let pairs = (0..old.len().min(new.len()))
            .filter_map(|line| {
                let similar = score(line, line).is_some();
                (similar || old.len() == new.len()).then(|| (index(line), index(line), similar))
            })
            .collect();
        return (pairs, capped && old.len() != new.len());
    }
    let width = new.len() + 1;
    let mut best = vec![0_usize; (old.len() + 1) * width];
    for left in (0..old.len()).rev() {
        if budget.late() {
            return (Vec::new(), false);
        }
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
            pairs.push((index(left), index(right), true));
            left += 1;
            right += 1;
        }
    }
    (pairs, false)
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

fn changed_ranges(
    old: &str,
    new: &str,
    ignore_whitespace: bool,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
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
            if let (Some(old_word), Some(new_word)) =
                (word_around(old, &left), word_around(new, &right))
                && (old_word.len() - left.len() + new_word.len() - right.len()) * 3
                    < (old_word.len() + new_word.len()) * 2
            {
                (left, right) = (old_word, new_word);
            }
        }
        if !left.is_empty() {
            old_ranges.push(left);
        }
        if !right.is_empty() {
            new_ranges.push(right);
        }
    }
    if ignore_whitespace {
        let visible = |text: &str, range: &Range<usize>| !text[range.clone()].trim().is_empty();
        old_ranges.retain(|range| visible(old, range));
        new_ranges.retain(|range| visible(new, range));
    }
    (old_ranges, new_ranges)
}

fn word_around(line: &str, range: &Range<usize>) -> Option<Range<usize>> {
    let inside = |character: char| character.is_alphanumeric();
    if range.is_empty() || !line[range.clone()].chars().all(inside) {
        return None;
    }
    let start = line[..range.start]
        .char_indices()
        .rev()
        .take_while(|(_, character)| inside(*character))
        .last()
        .map_or(range.start, |(index, _)| index);
    let end = range.end
        + line[range.end..]
            .chars()
            .take_while(|character| inside(*character))
            .map(char::len_utf8)
            .sum::<usize>();
    Some(start..end)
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
