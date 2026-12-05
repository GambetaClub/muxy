use super::*;

fn row(old: Option<u32>, new: Option<u32>, change: Option<u32>) -> Row {
    Row { old, new, change }
}

#[test]
fn a_changed_block_pairs_lines_side_by_side_and_stacks_them_inline() {
    let comparison = Comparison::new("keep\nold1\nold2\nkeep2\n", "keep\nnew1\nkeep2\n");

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
            vec![4..10, 14..15],
            vec![4..11, 15..16],
        ),
        ("x = OLD_0;", "x = NEW_0;", vec![4..7], vec![4..7]),
        (
            "\"version\": \"1.0.0\",",
            "\"version\": \"1.1.0\",",
            vec![14..15],
            vec![14..15],
        ),
        ("same(a);", "same(a, b);", vec![], vec![6..9]),
    ] {
        let comparison = Comparison::new(&format!("{old}\n"), &format!("{new}\n"));
        assert_eq!(comparison.old_marks[0], old_marks, "{old} -> {new}");
        assert_eq!(comparison.new_marks[0], new_marks, "{old} -> {new}");
    }
}

#[test]
fn long_unchanged_runs_hide_all_but_three_lines_of_context() {
    let lines = |prefix: &str| {
        (0..10)
            .flat_map(|n| [prefix.to_owned(), n.to_string(), "\n".to_owned()])
            .collect::<String>()
    };
    let comparison = Comparison::new(
        &format!("{}old\n{}", lines("a"), lines("b")),
        &format!("{}new\n{}", lines("a"), lines("b")),
    );
    assert_eq!(hidden_regions(&comparison.side_by_side), [0..7, 14..21]);

    let short = Comparison::new("x\na\nb\nc\nd\ny\n", "X\na\nb\nc\nd\nY\n");
    assert_eq!(hidden_regions(&short.side_by_side), []);
}
