use super::*;

fn row(old: Option<u32>, new: Option<u32>, change: Option<u32>) -> Row {
    Row { old, new, change }
}

#[test]
fn a_changed_block_pairs_lines_side_by_side_and_stacks_them_inline() {
    let comparison = Comparison::new(
        "keep\nlet a = 1;\nlet b = 2;\nkeep2\n",
        "keep\nlet a = 10;\nkeep2\n",
        true,
    );

    assert_eq!(
        comparison.side_by_side,
        [
            row(Some(0), Some(0), None),
            row(Some(1), Some(1), Some(0)),
            row(Some(2), None, Some(0)),
            row(Some(3), Some(2), None),
        ]
    );
    assert_eq!(
        comparison.inline,
        [
            row(Some(0), Some(0), None),
            row(Some(1), None, Some(0)),
            row(Some(2), None, Some(0)),
            row(None, Some(1), Some(0)),
            row(Some(3), Some(2), None),
        ]
    );
    assert_eq!(
        comparison.changes,
        [Change {
            old: 1..3,
            new: 1..2,
            side_by_side: 1..3,
            inline: 1..4,
        }]
    );
}

#[test]
#[allow(
    clippy::single_range_in_vec_init,
    reason = "Each case lists the marked ranges"
)]
fn only_the_changed_part_of_a_paired_line_is_marked() {
    for (old, new, old_marks, new_marks) in [
        (
            "let retries = 3;",
            "let attempts = 5;",
            vec![4..11, 14..15],
            vec![4..12, 15..16],
        ),
        ("x = OLD_0;", "x = NEW_0;", vec![4..7], vec![4..7]),
        (
            "export const OLD_0 = 0;",
            "export const NEW_0 = 0;",
            vec![13..16],
            vec![13..16],
        ),
        (
            "\"version\": \"1.0.0\",",
            "\"version\": \"1.1.0\",",
            vec![14..15],
            vec![14..15],
        ),
        ("same(a);", "same(a, b);", vec![], vec![6..9]),
        (
            "fn with_retries(retries: u32)",
            "fn with_attempts(attempts: u32)",
            vec![8..15, 16..23],
            vec![8..16, 17..25],
        ),
        (
            "let value = wrapping_mul(x);",
            "let value = wrapping_mux(x);",
            vec![23..24],
            vec![23..24],
        ),
        ("    199  ", "    598", vec![4..7], vec![4..7]),
    ] {
        let comparison = Comparison::new(&format!("{old}\n"), &format!("{new}\n"), true);
        assert_eq!(comparison.old_marks[0], old_marks, "{old} -> {new}");
        assert_eq!(comparison.new_marks[0], new_marks, "{old} -> {new}");
    }
}

#[test]
#[allow(
    clippy::single_range_in_vec_init,
    reason = "Each case lists the hidden regions"
)]
fn long_unchanged_runs_hide_all_but_three_lines_of_context() {
    let lines = |prefix: &str| {
        (0..10)
            .flat_map(|n| [prefix.to_owned(), n.to_string(), "\n".to_owned()])
            .collect::<String>()
    };
    let comparison = Comparison::new(
        &format!("{}value = 1\n{}", lines("a"), lines("b")),
        &format!("{}value = 2\n{}", lines("a"), lines("b")),
        true,
    );
    assert_eq!(hidden_regions(&comparison.side_by_side), [0..7, 14..21]);

    let mut hidden = hidden_regions(&comparison.side_by_side);
    reveal(&mut hidden, 14, Reveal::Below);
    assert_eq!(hidden, [0..7]);
    let shown = super::lines(&comparison.side_by_side, &hidden);
    assert_eq!(shown[0], Line::Hidden(0..7));
    assert_eq!(shown[1], Line::Row(7, row(Some(7), Some(7), None)));
    assert_eq!(shown.len(), comparison.side_by_side.len() - 6);

    let mut inline = hidden_regions(&comparison.side_by_side);
    reveal(&mut inline, 0, Reveal::Above);
    assert_eq!(inline, [14..21]);
    let shown = super::lines(&comparison.inline, &inline);
    assert_eq!(shown[13], Line::Row(13, row(Some(12), Some(12), None)));
    assert_eq!(shown[15], Line::Hidden(14..21));
    assert_eq!(shown.len(), comparison.inline.len() - 6);

    let short = Comparison::new("x\na\nb\nc\nd\ny\n", "X\na\nb\nc\nd\nY\n", true);
    assert_eq!(hidden_regions(&short.side_by_side), []);
}

#[test]
fn change_navigation_starts_from_the_viewport_and_wraps_at_both_ends() {
    let comparison = Comparison::new(
        "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n",
        "A\nb\nc\nd\nE\nf\ng\nh\ni\nJ\n",
        true,
    );
    let shown = lines(&comparison.side_by_side, &[]);
    let count = comparison.changes.len();
    assert_eq!(count, 3);
    for (current, top, forward, next) in [
        (None, 0, true, 0),
        (None, 2, true, 1),
        (None, 6, false, 1),
        (None, 0, false, 2),
        (None, 9, true, 2),
        (None, 12, true, 0),
        (Some(0), 0, true, 1),
        (Some(2), 0, true, 0),
        (Some(0), 0, false, 2),
        (Some(7), 0, true, 0),
    ] {
        assert_eq!(
            step_change(&shown, count, current, top, forward),
            Some(next),
            "{current:?} from {top} forward {forward}"
        );
    }
    assert_eq!(step_change(&shown, 0, None, 0, true), None);
}

#[test]
fn a_changed_block_pairs_lines_by_position_when_counts_match_and_by_similarity_otherwise() {
    for (old, new, rows) in [
        (
            "fn parse() {\n    let (key, value) = line.split_once('=')?;\n    Some((key.trim().to_owned(), value.trim().to_owned()))\n}\n",
            "fn parse() {\n    let (key, value) = line.split_once(':')?;\n    let key = key.trim();\n    if key.is_empty() {\n        return None;\n    }\n    Some((key.to_owned(), value.trim().to_owned()))\n}\n",
            vec![
                (Some(1), Some(1)),
                (None, Some(2)),
                (None, Some(3)),
                (None, Some(4)),
                (None, Some(5)),
                (Some(2), Some(6)),
            ],
        ),
        (
            "{\n    pub retries: u32,\n    pub verbose: bool,\n}\n",
            "{\n    pub attempts: u32,\n}\n",
            vec![(Some(1), Some(1)), (Some(2), None)],
        ),
        (
            "{\n    self.retries = retries;\n}\n",
            "{\n    self.attempts = attempts;\n}\n",
            vec![(Some(1), Some(1))],
        ),
        (
            "{\n    total += 1;\n}\n",
            "{\n    render_everything(&window);\n}\n",
            vec![(Some(1), Some(1))],
        ),
        (
            "{\n    total += 1;\n    count -= 2;\n}\n",
            "{\n    render_everything(&window);\n    count -= 3;\n    done();\n}\n",
            vec![
                (Some(1), None),
                (None, Some(1)),
                (Some(2), Some(2)),
                (None, Some(3)),
            ],
        ),
    ] {
        let comparison = Comparison::new(old, new, true);
        let changed: Vec<_> = comparison
            .side_by_side
            .iter()
            .filter(|row| row.change.is_some())
            .map(|row| (row.old, row.new))
            .collect();
        assert_eq!(changed, rows, "{new}");
        if old.contains("total") && !old.contains("count") {
            assert_eq!(comparison.old_marks[1].first(), Some(&(4..15)));
            assert_eq!(comparison.new_marks[1].first(), Some(&(4..31)));
        } else if old.contains("total") {
            assert!(comparison.old_marks[1].is_empty() && comparison.new_marks[1].is_empty());
        }
        for row in &rows {
            match *row {
                (Some(line), None) => assert!(comparison.old_marks[line as usize].is_empty()),
                (None, Some(line)) => assert!(comparison.new_marks[line as usize].is_empty()),
                _ => {}
            }
        }
    }
}

#[test]
fn ignoring_whitespace_hides_indentation_and_trailing_space_changes() {
    let old = "def area(width, height):\n    return width * height\n\n\ndef label(name):\n    return name.title()\n\n\ndef scale(value, factor):\n    return value * factor\n";
    let new = "def area(width, height):\n\treturn width * height   \n\n\ndef label(name):\n        return name.title()\n\n\ndef scale(value, factor=2):\n    return value * factor\n";

    let ignored = Comparison::new(old, new, true);
    let shown = Comparison::new(old, new, false);

    assert_eq!(ignored.changes.len(), 1);
    assert_eq!(ignored.changes[0].old, 8..9);
    assert_eq!(shown.changes.len(), 3);
    let indented = Comparison::new("  value(a);\n", "    value(b);\n", true);
    assert_eq!(indented.new_marks[0], vec![10..11_usize]);
}

#[test]
fn ruler_marks_sit_beside_their_rows_in_short_long_and_wrapped_files() {
    let short = Comparison::new(
        "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n",
        "a\nb\nc\nd\nE\nf\ng\nh\ni\nj\n",
        true,
    );
    let shown = lines(&short.side_by_side, &[]);
    let offsets: Vec<u32> = (0..=10).collect();
    assert_eq!(
        ruler_marks(&shown, &[]),
        [(Mark::Removed, 4..5), (Mark::Added, 4..5)]
    );
    let wrapped = [0, 1, 4, 5];
    for (offsets, rows, viewport, share) in [
        (&offsets[..], ruler_offset(&offsets, 4), 40.0, 0.1),
        (&offsets[..], ruler_offset(&offsets, 4), 5.0, 0.4),
        (&wrapped[..], ruler_offset(&wrapped, 2), 2.0, 0.8),
    ] {
        assert!(
            (ruler_share(offsets, rows, viewport) - share).abs() < 1e-6,
            "{rows} in {viewport}"
        );
    }
    assert_eq!(ruler_scroll(&offsets, 0.05, 40.0), (0, 0.0));

    let long: Vec<u32> = (0..=2000).collect();
    assert_eq!(ruler_scroll(&long, 0.5, 50.0), (975, 0.0));
    assert_eq!(ruler_scroll(&long, 1.0, 50.0), (1950, 0.0));
    assert_eq!(ruler_scroll(&[0, 1, 4, 5, 6, 7, 8], 0.5, 2.0), (1, 2.0));
}

#[test]
fn the_hidden_lines_bar_names_the_symbols_around_its_first_line() {
    let text = |source: &str| source.lines().map(str::to_owned).collect::<Vec<_>>();
    let rust = text(
        "pub struct Config {\n    pub name: String,\n}\n\nimpl Config {\n    pub fn new(name: &str) -> Self {\n        let name = name.to_owned();\n        Self { name }\n    }\n\n    pub fn describe(&self) -> String {\n        if self.name.is_empty() {\n            String::new()\n        } else {\n            self.name.clone()\n        }\n    }\n}\n",
    );
    let typescript = text(
        "import { render } from './render';\n\nexport function main(): void {\n  const items = {\n    a: 1,\n  };\n  render(items);\n}\n",
    );
    let python = text(
        "class Shape:\n    def area(self, width, height):\n        total = width * height\n        return total\n\n\ndef label(name):\n    return name.title()\n",
    );

    assert_eq!(enclosing(&rust, 7), ["impl Config", "fn new"]);
    assert_eq!(enclosing(&rust, 14), ["impl Config", "fn describe"]);
    assert_eq!(enclosing(&rust, 3), Vec::<String>::new());
    assert_eq!(enclosing(&typescript, 4), ["function main"]);
    assert_eq!(enclosing(&typescript, 6), ["function main"]);
    assert_eq!(enclosing(&python, 3), ["class Shape", "def area"]);
    assert_eq!(enclosing(&python, 7), ["def label"]);
    assert_eq!(enclosing(&python, 6), Vec::<String>::new());
}

#[test]
fn find_counts_matches_in_row_order_once_per_unchanged_line() {
    use crate::model::diff_panel::find::{Options, matches};
    let comparison = Comparison::new(
        "let Value = 1;\nkeep value\nold value here\n",
        "let value = 2;\nkeep values\nnew value\n",
        true,
    );
    let found = |query: &str, options: Options| -> Vec<(u32, bool, Range<usize>)> {
        matches(&comparison, &comparison.side_by_side, false, query, options)
            .into_iter()
            .map(|found| (found.row, found.old, found.range))
            .collect()
    };
    let case = Options {
        case: true,
        ..Options::default()
    };
    let word = Options {
        word: true,
        ..Options::default()
    };
    let regex = Options {
        regex: true,
        ..Options::default()
    };

    assert_eq!(
        found("value", Options::default()),
        [
            (0, true, 4..9),
            (0, false, 4..9),
            (1, true, 5..10),
            (1, false, 5..10),
            (2, true, 4..9),
            (2, false, 4..9),
        ]
    );
    assert_eq!(found("Value", case), [(0, true, 4..9)]);
    assert_eq!(found("value", word).len(), 5);
    assert_eq!(found(r"v\w+e\b", regex).len(), 5);
    assert_eq!(found("(", regex), []);
}

#[test]
fn moved_blocks_of_three_lines_or_more_pair_line_for_line_with_shared_blank_edges() {
    let checksum = "fn checksum(bytes: &[u8]) -> u32 {\n    let mut sum = 0u32;\n    for byte in bytes {\n        sum = sum.wrapping_mul(31).wrapping_add(u32::from(*byte));\n    }\n    sum\n}\n";
    let middle = "pub struct Config {\n    pub name: String,\n}\n\npub fn total(values: &[u64]) -> u64 {\n    values.iter().sum()\n}\n";
    let short = "fn one() {}\nfn two() {}\n";
    let total = "pub fn total(values: &[u64]) -> u64 {\n    values.iter().sum()\n}\n";
    let cases = [
        (
            format!("{checksum}\n{middle}"),
            format!("{middle}\n{checksum}"),
            vec![(0..7, 8..15, false)],
        ),
        (
            format!("{checksum}\n{middle}"),
            format!("{middle}\n{}", checksum.replace("31", "37")),
            vec![(0..7, 8..15, true)],
        ),
        (
            format!("{short}\n{middle}"),
            format!("{middle}\n{short}"),
            vec![],
        ),
        (
            format!("{checksum}\n{middle}{total}"),
            format!(
                "{middle}{}\n{checksum}",
                total.replace("iter()", "iter().copied()")
            ),
            vec![(0..7, 11..18, false)],
        ),
        (
            format!("{checksum}\n{middle}"),
            format!("{middle}{checksum}"),
            vec![(0..7, 7..14, false)],
        ),
        (
            format!("{checksum}\n{middle}{total}"),
            format!("{middle}{total}\n{checksum}\n// end\n"),
            vec![(0..8, 11..19, false)],
        ),
        (
            format!("keep();\n\n{checksum}{middle}{total}"),
            format!("keep();\n{middle}{total}\n{checksum}"),
            vec![(1..9, 11..19, false)],
        ),
    ];
    for (old, new, expected) in cases {
        let comparison = Comparison::new(&old, &new, true);
        let found: Vec<(Range<u32>, Range<u32>, bool)> = comparison
            .moves
            .iter()
            .map(|moved| (moved.old.clone(), moved.new.clone(), moved.edited))
            .collect();
        assert_eq!(found, expected, "{new}");
        for moved in &comparison.moves {
            let old_label = comparison.label_line(moved, true) as usize;
            let new_label = comparison.label_line(moved, false) as usize;
            assert_eq!(
                comparison.old[old_label], comparison.new[new_label],
                "{new}"
            );
            assert!(!comparison.old[old_label].trim().is_empty(), "{new}");
        }
    }
}

#[test]
fn a_huge_uneven_block_reports_stopping_early_unless_computed_exactly() {
    let old = (0..600).fold(String::new(), |text, n| {
        text + &format!("let route{n} = {n};\n")
    });
    let new = (0..700).fold(String::new(), |text, n| {
        text + &format!("let path{n} = {};\n", n * 7)
    });

    let quick = Comparison::new(&old, &new, true);
    let exact = Comparison::exact(&old, &new, true, None).expect("no deadline");

    assert!(quick.stopped_early());
    assert!(!exact.stopped_early());
    assert_eq!(exact.side_by_side.len(), quick.side_by_side.len());
}
