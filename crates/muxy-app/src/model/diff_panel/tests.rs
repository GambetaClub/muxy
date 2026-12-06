use super::*;
use crate::model::ConnectionState;
use crate::model::tests::stub_boot;
use gpui::{
    Entity, Modifiers, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext, point,
    size,
};
use muxy_app_core::AppState;
use muxy_protocol::{GitChangeStatus, GitFileVersions};

fn path(text: &str) -> ServerPath {
    ServerPath(text.as_bytes().to_vec())
}

fn opened<'a>(
    cx: &'a mut TestAppContext,
    old: &str,
    new: &str,
    settings: DiffSettings,
) -> (Entity<AppModel>, TabId, &'a mut VisualTestContext) {
    listing(cx, &["notes.txt", "docs/guide.txt"], old, new, settings)
}

fn listing<'a>(
    cx: &'a mut TestAppContext,
    names: &[&str],
    old: &str,
    new: &str,
    settings: DiffSettings,
) -> (Entity<AppModel>, TabId, &'a mut VisualTestContext) {
    let mut state = AppState::bootstrap().expect("state");
    let tab = state.open_terminal_tab(state.home().id).expect("tab");
    state.toggle_diff_panel(tab).expect("diff panel");
    state.set_diff_settings(tab, settings).expect("settings");
    let (boot, requests) = stub_boot(state);
    std::mem::forget(requests);
    let (view, cx) = cx.add_window_view(|window, cx| AppModel::new(boot, window, cx));
    cx.simulate_resize(size(px(2000.0), px(800.0)));
    let (old, new) = (old.to_owned(), new.to_owned());
    let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    view.update(cx, |model, cx| {
        model.servers.local.connection = ConnectionState::Ready;
        model.sync_diff_panels(cx);
        let (project, directory) = model.diff_panels[&tab].source.clone().expect("source");
        let changes = GitBranchChanges {
            worktree: directory.clone(),
            branch: Some("feature".into()),
            target: Some("develop".into()),
            base: Some("base".into()),
            tree: "tree".into(),
            files: names
                .iter()
                .map(|name| GitChangedFile {
                    old_path: Some(path(name)),
                    new_path: Some(path(name)),
                    status: GitChangeStatus::Modified,
                    binary: false,
                    image: false,
                    added: 1,
                    removed: 1,
                })
                .collect(),
            worktrees: Vec::new(),
        };
        model.receive_diff(
            &GitRequest {
                project,
                action: GitAction::BranchChanges {
                    directory: Some(directory),
                },
            },
            Ok(GitReply::BranchChanges(Some(Box::new(changes)))),
            cx,
        );
        let request = model.diff_panels[&tab]
            .requested
            .clone()
            .expect("requested");
        model.receive_file_versions(
            &GitRequest {
                project,
                action: GitAction::FileVersions(request),
            },
            Ok(GitReply::FileVersions(Box::new(GitFileVersions {
                old: Some(old),
                new: Some(new),
                ..GitFileVersions::default()
            }))),
            cx,
        );
    });
    settle(cx);
    (view, tab, cx)
}

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

fn shown(cx: &mut VisualTestContext, selector: &str) -> Option<gpui::Bounds<Pixels>> {
    cx.debug_bounds(selector.to_owned().leak())
}

fn wheel(cx: &mut VisualTestContext, delta: gpui::Point<Pixels>) {
    let position = shown(cx, "diff-panel-lines").expect("lines").center();
    cx.simulate_event(ScrollWheelEvent {
        position,
        delta: ScrollDelta::Pixels(delta),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
    });
    settle(cx);
}

#[gpui::test]
fn both_sides_scroll_together_vertically_and_horizontally(cx: &mut TestAppContext) {
    let long = "x".repeat(400);
    let old = (0..200)
        .map(|line| format!("line {line} {long}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 100 ", "line 100 changed ");
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (_, _, cx) = opened(cx, &old, &new, settings);
    let code = |cx: &mut VisualTestContext| {
        [
            shown(cx, "diff-row-20-old-code").expect("left code").origin,
            shown(cx, "diff-row-20-new-code")
                .expect("right code")
                .origin,
        ]
    };
    let before = code(cx);

    wheel(cx, point(px(0.0), px(-200.0)));
    wheel(cx, point(px(-300.0), px(0.0)));

    let after = code(cx);
    assert_eq!(after[0].y, after[1].y);
    assert!(
        before[0].y - after[0].y > px(150.0),
        "{before:?} -> {after:?}"
    );
    assert!(
        before[0].x - after[0].x > px(200.0),
        "{before:?} -> {after:?}"
    );
    assert_eq!(before[0] - after[0], before[1] - after[1]);
}

#[gpui::test]
fn keys_scroll_the_focused_diff_by_line_page_and_to_either_end(cx: &mut TestAppContext) {
    let old = (0..300)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 150\n", "line one fifty\n");
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (view, tab, cx) = opened(cx, &old, &new, settings);
    let top = |cx: &mut VisualTestContext| {
        view.read_with(cx, |model, _| {
            let top = model.diff_panels[&tab].list.logical_scroll_top();
            (top.item_ix, top.offset_in_item > px(0.0))
        })
    };
    let code = shown(cx, "diff-row-2-old-code").expect("code");
    cx.simulate_click(code.center(), Modifiers::none());
    settle(cx);
    let press = |keys: &str, cx: &mut VisualTestContext| {
        cx.simulate_keystrokes(keys);
        settle(cx);
        top(cx)
    };

    let down = press("down", cx);
    let page = press("pagedown", cx);
    let end = press("cmd-down", cx);
    let top = press("cmd-up", cx);
    let last = press("end", cx);
    let home = press("home", cx);

    assert!(down == (1, false) || down == (0, true), "{down:?}");
    assert!(page.0 > 20, "{page:?}");
    assert!(end.0 > 250, "{end:?}");
    assert_eq!(top, (0, false));
    assert!(last.0 > 250, "{last:?}");
    assert_eq!(home, (0, false));
}

#[gpui::test]
fn the_layout_button_switches_to_inline_with_one_number_per_changed_line(cx: &mut TestAppContext) {
    let (view, tab, cx) = opened(
        cx,
        "keep\nlet a = 1;\nkeep2\n",
        "keep\nlet a = 10;\nkeep2\nadded();\n",
        DiffSettings::default(),
    );
    for (row, old, new) in [(1, true, true), (3, false, true)] {
        assert_eq!(
            shown(cx, &format!("diff-side-row-{row}-old")).is_some(),
            old,
            "{row}"
        );
        assert_eq!(
            shown(cx, &format!("diff-side-row-{row}-new")).is_some(),
            new,
            "{row}"
        );
    }

    let button = shown(cx, "diff-panel-layout")
        .expect("layout button")
        .center();
    cx.simulate_click(button, Modifiers::none());
    settle(cx);

    view.read_with(cx, |model, _| {
        assert!(model.tab(tab).is_some_and(|tab| tab.diff.inline));
    });
    for (row, old, new) in [
        (0, true, true),
        (1, true, false),
        (2, false, true),
        (3, true, true),
        (4, false, true),
    ] {
        assert_eq!(
            shown(cx, &format!("diff-inline-row-{row}-old")).is_some(),
            old,
            "{row}"
        );
        assert_eq!(
            shown(cx, &format!("diff-inline-row-{row}-new")).is_some(),
            new,
            "{row}"
        );
    }
}

#[gpui::test]
fn clicking_a_file_in_the_list_shows_it_and_the_arrows_walk_the_files(cx: &mut TestAppContext) {
    let (view, tab, cx) = opened(cx, "a\n", "b\n", DiffSettings::default());
    let requested = |cx: &mut VisualTestContext| {
        view.read_with(cx, |model, _| {
            let panel = &model.diff_panels[&tab];
            (
                model.tab(tab).and_then(|tab| tab.diff.file.clone()),
                panel
                    .requested
                    .as_ref()
                    .and_then(|request| request.new_path.clone()),
            )
        })
    };

    let file = shown(cx, "diff-file-docs/guide.txt")
        .expect("file row")
        .center();
    cx.simulate_click(file, Modifiers::none());
    settle(cx);
    assert_eq!(
        requested(cx),
        (Some("docs/guide.txt".into()), Some(path("docs/guide.txt")))
    );

    let next = shown(cx, "diff-files-next").expect("next file").center();
    cx.simulate_click(next, Modifiers::none());
    settle(cx);
    assert_eq!(
        requested(cx),
        (Some("notes.txt".into()), Some(path("notes.txt")))
    );
}

#[gpui::test]
fn the_change_arrows_step_through_changes_and_wrap(cx: &mut TestAppContext) {
    let old = "line a\nline b\nline c\nline d\nline e\nline f\n";
    let new = "line A\nline b\nline C\nline d\nline e\nline F\n";
    let (view, tab, cx) = opened(cx, old, new, DiffSettings::default());
    let mut click = |selector: &str| {
        let button = shown(cx, selector).expect("change button").center();
        cx.simulate_click(button, Modifiers::none());
        settle(cx);
        view.read_with(cx, |model, _| {
            model.tab(tab).and_then(|tab| tab.diff.change)
        })
    };

    assert_eq!(click("diff-panel-next-change"), Some(0));
    assert_eq!(click("diff-panel-next-change"), Some(1));
    assert_eq!(click("diff-panel-previous-change"), Some(0));
    assert_eq!(click("diff-panel-previous-change"), Some(2));
    assert_eq!(click("diff-panel-next-change"), Some(0));
    assert!(shown(cx, "diff-panel-counter: 1 of 3").is_some());

    let code = shown(cx, "diff-row-1-new-code").expect("code");
    cx.simulate_click(code.center(), Modifiers::none());
    let press = |cx: &mut VisualTestContext, keys: &str| {
        cx.simulate_keystrokes(keys);
        settle(cx);
        view.read_with(cx, |model, _| {
            model.tab(tab).and_then(|tab| tab.diff.change)
        })
    };
    assert_eq!(press(cx, "alt-f5"), Some(1));
    assert!(shown(cx, "diff-panel-counter: 2 of 3").is_some());
    assert_eq!(press(cx, "shift-alt-f5"), Some(0));
    assert_eq!(press(cx, "shift-alt-f5"), Some(2));
    assert!(shown(cx, "diff-panel-counter: 3 of 3").is_some());
    assert_eq!(press(cx, "ctrl-alt-down"), Some(0));
    assert_eq!(press(cx, "ctrl-alt-up"), Some(2));
    assert_eq!(press(cx, "f7"), Some(0));
    assert_eq!(press(cx, "shift-f7"), Some(2));
}

#[gpui::test]
fn clicking_and_dragging_the_ruler_scrolls_through_the_whole_file(cx: &mut TestAppContext) {
    let old = (0..2000)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 5\n", "line five\n");
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (view, tab, cx) = opened(cx, &old, &new, settings);
    let ruler = shown(cx, "diff-panel-ruler").expect("ruler");
    let at = |share: f32| point(ruler.center().x, ruler.top() + ruler.size.height * share);
    let centre = |cx: &mut VisualTestContext| {
        view.read_with(cx, |model, _| {
            let panel = &model.diff_panels[&tab];
            let shown = panel.shown.borrow();
            let lines = &shown.as_ref().expect("shown").lines;
            let top = panel.list.logical_scroll_top().item_ix;
            let bottom = panel.list.viewport_bounds().bottom();
            let last = (top..lines.len())
                .take_while(|index| {
                    panel
                        .list
                        .bounds_for_item(*index)
                        .is_some_and(|bounds| bounds.top() < bottom)
                })
                .last()
                .unwrap_or(top);
            compare::file_line(lines, usize::midpoint(top, last))
        })
    };

    cx.simulate_click(at(0.5), Modifiers::none());
    settle(cx);
    let clicked = centre(cx);
    cx.simulate_mouse_down(at(0.5), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(0.8), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at(0.8), gpui::MouseButton::Left, Modifiers::none());
    settle(cx);
    let dragged = centre(cx);

    assert!((950..1050).contains(&clicked), "{clicked}");
    assert!((1550..1650).contains(&dragged), "{dragged}");
}

fn selection_fixture(cx: &mut TestAppContext) -> (Entity<AppModel>, TabId, &mut VisualTestContext) {
    let old = "alpha beta\ngamma delta\nepsilon zeta\neta theta\n";
    let new = "alpha beta\ngamma delta\nepsilon zeta\neta iota\n";
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    opened(cx, old, new, settings)
}

fn column(cx: &mut VisualTestContext, row: usize, side: &str, column: f32) -> gpui::Point<Pixels> {
    let code = shown(cx, &format!("diff-row-{row}-{side}-code")).expect("code");
    let number = shown(cx, &format!("diff-side-row-{row}-{side}")).expect("number");
    let metrics = muxy_ui::theme::Metrics::new(1.0);
    let char_width = number.size.width - metrics.spacing2() - metrics.spacing3();
    point(code.left() + char_width * column, code.center().y)
}

#[gpui::test]
fn dragging_across_three_lines_copies_only_that_side(cx: &mut TestAppContext) {
    let (_, _, cx) = selection_fixture(cx);
    let start = column(cx, 1, "old", 0.0);
    let end = column(cx, 3, "old", 3.0);

    cx.simulate_mouse_down(start, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, Modifiers::none());
    settle(cx);
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-shift-c"
    });

    let copied = cx.read(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("gamma delta\nepsilon zeta\neta"));
}

#[gpui::test]
fn the_right_click_menu_selects_all_and_copies(cx: &mut TestAppContext) {
    let (view, _, cx) = selection_fixture(cx);
    let menu = |cx: &mut VisualTestContext| {
        let at = column(cx, 2, "old", 1.0);
        cx.simulate_mouse_down(at, gpui::MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, gpui::MouseButton::Right, Modifiers::none());
        settle(cx);
        assert!(view.read_with(cx, |model, _| matches!(
            model.overlay,
            Some(crate::model::Overlay::Menu(_))
        )));
    };

    menu(cx);
    let all = cx.debug_bounds("menu-item-1").expect("Select All");
    cx.simulate_click(all.center(), Modifiers::none());
    settle(cx);
    menu(cx);
    let copy = cx.debug_bounds("menu-item-0").expect("Copy");
    cx.simulate_click(copy.center(), Modifiers::none());
    settle(cx);

    let copied = cx.read(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert!(copied.is_some_and(|text| text.lines().count() > 3));
}

#[gpui::test]
fn double_clicking_selects_the_word_under_the_pointer(cx: &mut TestAppContext) {
    let (view, tab, cx) = selection_fixture(cx);
    let position = column(cx, 2, "new", 10.0);

    for count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position,
            modifiers: Modifiers::none(),
            click_count: count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position,
            modifiers: Modifiers::none(),
            click_count: count,
        });
    }
    settle(cx);

    let selected = view.read_with(cx, |model, _| model.diff_selection_text(tab));
    assert_eq!(selected.as_deref(), Some("zeta"));
}

#[gpui::test]
fn find_in_the_diff_counts_matches_and_reveals_one_in_a_folded_region(cx: &mut TestAppContext) {
    let old = (0..100)
        .map(|line| {
            if line == 50 {
                "the needle\n".to_owned()
            } else {
                format!("line {line}\n")
            }
        })
        .collect::<Vec<_>>()
        .concat();
    let new = old
        .replace("line 0\n", "line zero\n")
        .replace("line 99\n", "line ninety-nine\n");
    let (view, tab, cx) = opened(cx, &old, &new, DiffSettings::default());
    let folded = |cx: &mut VisualTestContext| {
        view.read_with(cx, |model, _| {
            model.diff_panels[&tab]
                .hidden
                .iter()
                .any(|region| region.contains(&50))
        })
    };
    assert!(folded(cx));
    let code = shown(cx, "diff-row-0-new-code").expect("code");
    cx.simulate_click(code.center(), Modifiers::none());
    settle(cx);

    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("needle");
    settle(cx);

    assert!(shown(cx, "diff-find").is_some());
    assert!(!folded(cx));
    view.read_with(cx, |model, _| {
        assert_eq!(model.diff_matches(tab).map(|found| found.len()), Some(1));
        assert_eq!(model.tab(tab).and_then(|tab| tab.diff.find_match), Some(0));
    });
    view.update(cx, |model, cx| {
        model.toggle_diff_find(tab, crate::views::terminal::find::FindOption::Regex, cx);
    });
    settle(cx);
    view.read_with(cx, |model, _| {
        let settings = &model.tab(tab).expect("tab").diff;
        assert!(settings.find_regex);
        assert_eq!(settings.find_match, Some(0));
    });
    cx.simulate_keystrokes("escape");
    settle(cx);
    view.update_in(cx, |model, window, cx| {
        assert_eq!(model.tab(tab).and_then(|tab| tab.diff.find.clone()), None);
        assert_eq!(model.focused_diff(window, cx), Some(tab));
    });
}

#[gpui::test]
fn the_open_file_button_and_a_line_number_open_the_working_file_in_the_editor(
    cx: &mut TestAppContext,
) {
    let old = "one\ntwo\nthree\nfour\n";
    let new = "one\ntwo\nTHREE\nfour\n";
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (view, tab, cx) = opened(cx, old, new, settings);
    let (sender, launches) = std::sync::mpsc::channel();
    let directory = view.update(cx, |model, cx| {
        model.project_apps.listed = Some(vec![crate::model::project_apps::Listed {
            app: crate::opener::ProjectApp {
                id: "dev.zed.Zed".into(),
                name: "Zed".into(),
                path: "/Applications/Zed.app".into(),
            },
            icon: None,
        }]);
        model.project_apps.open = std::sync::Arc::new(move |directory, target, app| {
            let _ = sender.send((directory.to_owned(), target.clone(), app.to_owned()));
            Ok(())
        });
        cx.notify();
        let DiffContent::Ready(changes) = &model.diff_panels[&tab].content else {
            panic!("changes");
        };
        changes.worktree.to_path_buf().expect("directory")
    });
    settle(cx);
    let next_launch = || {
        launches
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("opened")
    };

    let button = shown(cx, "diff-panel-open-file").expect("open file");
    cx.simulate_click(button.center(), Modifiers::none());
    let first = next_launch();
    settle(cx);
    let number = shown(cx, "diff-side-row-2-new").expect("line number");
    cx.simulate_click(number.center(), Modifiers::command());
    let second = next_launch();

    let file = directory.join("notes.txt");
    assert_eq!(
        (
            first.0.clone(),
            first.1.path.clone(),
            first.1.line,
            first.2.as_str()
        ),
        (directory.clone(), file.clone(), Some(1), "dev.zed.Zed")
    );
    assert_eq!((second.1.path, second.1.line), (file, Some(3)));
}

#[gpui::test]
fn a_refresh_that_leaves_the_shown_file_unchanged_keeps_its_comparison(cx: &mut TestAppContext) {
    let (view, tab, cx) = opened(cx, "one\ntwo\n", "one\nTWO\n", DiffSettings::default());
    let comparison = |cx: &mut VisualTestContext| {
        view.read_with(cx, |model, _| match &model.diff_panels[&tab].file {
            FileContent::Ready(view) => (Rc::clone(&view.comparison), view.request.tree.clone()),
            _ => panic!("ready"),
        })
    };
    let refresh = |cx: &mut VisualTestContext, tree: &str, new: &str| {
        let (tree, new) = (tree.to_owned(), new.to_owned());
        view.update(cx, |model, cx| {
            let (project, directory) = model.diff_panels[&tab].source.clone().expect("source");
            let DiffContent::Ready(changes) = &model.diff_panels[&tab].content else {
                panic!("changes");
            };
            let changes = GitBranchChanges {
                tree,
                ..(**changes).clone()
            };
            model.receive_diff(
                &GitRequest {
                    project,
                    action: GitAction::BranchChanges {
                        directory: Some(directory),
                    },
                },
                Ok(GitReply::BranchChanges(Some(Box::new(changes)))),
                cx,
            );
            let request = model.diff_panels[&tab]
                .requested
                .clone()
                .expect("requested");
            model.receive_file_versions(
                &GitRequest {
                    project,
                    action: GitAction::FileVersions(request),
                },
                Ok(GitReply::FileVersions(Box::new(GitFileVersions {
                    old: Some("one\ntwo\n".into()),
                    new: Some(new),
                    ..GitFileVersions::default()
                }))),
                cx,
            );
        });
        settle(cx);
    };
    let (first, _) = comparison(cx);

    refresh(cx, "tree2", "one\nTWO\n");
    let (kept, tree) = comparison(cx);
    refresh(cx, "tree3", "one\nTHREE\n");
    let (changed, _) = comparison(cx);

    assert!(Rc::ptr_eq(&first, &kept));
    assert_eq!(tree, "tree2");
    assert_eq!(changed.new, ["one", "THREE"]);
}

#[gpui::test]
fn clicking_the_end_of_a_horizontal_scrollbar_scrolls_long_lines_into_view(
    cx: &mut TestAppContext,
) {
    let long = "x".repeat(400);
    let old = (0..20)
        .map(|line| format!("line {line} {long}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 10 ", "line 10 changed ");
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (view, tab, cx) = opened(cx, &old, &new, settings);
    let lines = shown(cx, "diff-panel-lines").expect("lines");

    let left_end = point(lines.center().x - px(30.0), lines.bottom() - px(5.0));
    cx.simulate_click(left_end, Modifiers::none());
    settle(cx);

    let scrolled = view.read_with(cx, |model, _| model.diff_panels[&tab].scroll_x.get());
    assert!(scrolled > px(1000.0), "{scrolled:?}");
}

fn advance(cx: &mut VisualTestContext, key: &str, characters: f32) -> Pixels {
    shown(cx, &format!("{key}-text")).expect("text").size.width / characters
}

#[gpui::test]
fn scrolling_right_as_far_as_it_goes_shows_the_last_character_of_the_longest_line(
    cx: &mut TestAppContext,
) {
    let old = (0..20)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 10\n", &format!("{}\n", "x".repeat(400)));
    let settings = DiffSettings {
        expanded: true,
        inline: true,
        ..DiffSettings::default()
    };
    let (_, _, cx) = opened(cx, &old, &new, settings);

    wheel(cx, point(px(-100_000.0), px(0.0)));

    let text = shown(cx, "diff-row-11-inline-text").expect("long line");
    let lines = shown(cx, "diff-panel-lines").expect("lines");
    assert!(
        (text.right() - lines.right()).abs() < px(1.0),
        "{text:?} ends at {lines:?}"
    );
}

#[gpui::test]
fn clicking_in_a_line_puts_the_caret_at_the_column_under_the_pointer(cx: &mut TestAppContext) {
    let (view, tab, cx) = selection_fixture(cx);
    let text = shown(cx, "diff-row-2-new-text").expect("text");
    let width = advance(cx, "diff-row-2-new", 12.0);

    cx.simulate_click(
        point(text.left() + width * 8.3, text.center().y),
        Modifiers::none(),
    );
    settle(cx);

    let head = view.read_with(cx, |model, _| {
        model
            .tab(tab)
            .and_then(|tab| tab.diff.selection)
            .map(|selection| selection.head)
    });
    assert_eq!(head, Some([2, 8]));
}

#[gpui::test]
fn indent_guides_sit_on_the_indent_columns(cx: &mut TestAppContext) {
    let old = "a\n    b\n        c\n";
    let new = "a\n    b\n        c\nd\n";
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (_, _, cx) = opened(cx, old, new, settings);
    let text = shown(cx, "diff-row-2-old-text").expect("text");
    let width = advance(cx, "diff-row-2-old", 9.0);

    let guide = shown(cx, "diff-row-2-old-guide-1").expect("second guide");

    assert!(
        (guide.left() - (text.left() + width * 4.0)).abs() < px(0.5),
        "{guide:?} vs {text:?} at {width:?} per column"
    );
}

fn thirty_files(
    cx: &mut TestAppContext,
    file: &str,
) -> (gpui::Bounds<Pixels>, gpui::Bounds<Pixels>) {
    let names: Vec<String> = (0..30).map(|index| format!("f{index:02}.txt")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let settings = DiffSettings {
        file: Some(file.into()),
        ..DiffSettings::default()
    };
    let (_, _, cx) = listing(cx, &names, "a\n", "b\n", settings);
    (
        shown(cx, "diff-files").expect("list"),
        shown(cx, &format!("diff-file-{file}")).expect("selected file"),
    )
}

#[gpui::test]
fn the_files_list_opens_at_its_first_row_when_the_selected_file_is_near_it(
    cx: &mut TestAppContext,
) {
    let (list, third) = thirty_files(cx, "f02.txt");

    let above = third.top() - list.top() - third.size.height * 2.0;
    assert!(above.abs() < px(2.0), "{third:?} in {list:?}");
}

#[gpui::test]
fn the_files_list_shows_the_selected_file_row_whole(cx: &mut TestAppContext) {
    let (list, row) = thirty_files(cx, "f20.txt");

    assert!(
        row.top() >= list.top() && row.bottom() <= list.bottom(),
        "{row:?} in {list:?}"
    );
}

#[gpui::test]
fn find_next_change_and_the_moved_label_scroll_their_target_into_view_sideways(
    cx: &mut TestAppContext,
) {
    let indent = " ".repeat(300);
    let block = (0..4)
        .map(|line| format!("{indent}moved_{line}();\n"))
        .collect::<Vec<_>>()
        .concat();
    let lines_with = |five: &str| -> String {
        (0..30)
            .map(|line| match line {
                5 => format!("{}{five}\n", "x".repeat(300)),
                _ => format!("line {line}\n"),
            })
            .collect::<Vec<_>>()
            .concat()
    };
    let old = lines_with(" alpha").replace("line 15\n", &format!("line 15\n{block}"));
    let new = lines_with(" omega needle") + &block;
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (view, tab, cx) = opened(cx, &old, &new, settings);
    let reset = |cx: &mut VisualTestContext| {
        view.update(cx, |model, _| {
            let panel = &model.diff_panels[&tab];
            panel.scroll_x.set(px(0.0));
            panel.list.scroll_to(gpui::ListOffset::default());
        });
        settle(cx);
    };
    let shows_column = |cx: &mut VisualTestContext, column: f32| {
        let text = shown(cx, "diff-row-5-new-text").expect("long line");
        let x = text.left() + advance(cx, "diff-row-5-new", 313.0) * column;
        let lines = shown(cx, "diff-panel-lines").expect("lines");
        x > lines.left() && x < lines.right()
    };
    let code = shown(cx, "diff-row-0-new-code").expect("code");
    cx.simulate_click(code.center(), Modifiers::none());
    settle(cx);

    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("needle");
    settle(cx);
    let found = (shows_column(cx, 307.0), shows_column(cx, 313.0));
    reset(cx);
    let next = shown(cx, "diff-panel-next-change").expect("next change");
    cx.simulate_click(next.center(), Modifiers::none());
    settle(cx);
    let change = view.read_with(cx, |model, _| {
        model.tab(tab).and_then(|tab| tab.diff.change)
    });
    let stepped = shows_column(cx, 301.0);
    reset(cx);
    let label = shown(cx, "diff-move-label-0-old").expect("moved label");
    cx.simulate_click(label.center(), Modifiers::none());
    settle(cx);
    let target = view.read_with(cx, |model, _| {
        let FileContent::Ready(file) = &model.diff_panels[&tab].file else {
            panic!("diff not ready");
        };
        file.comparison
            .side_by_side
            .iter()
            .position(|row| row.new == Some(30))
            .expect("moved row")
    });
    let pane = shown(cx, &format!("diff-half-{target}-new")).expect("moved row");
    let text = shown(cx, &format!("diff-row-{target}-new-text")).expect("moved text");
    let landed = text.left() + advance(cx, &format!("diff-row-{target}-new"), 309.0) * 300.0;

    assert_eq!(found, (true, true));
    assert_eq!(change, Some(0));
    assert!(stepped);
    assert!(
        landed > pane.left() && landed < pane.right(),
        "moved code at {landed:?}, pane {pane:?}"
    );
}

#[gpui::test]
fn extending_the_selection_with_shift_and_arrows_keeps_its_head_in_view(cx: &mut TestAppContext) {
    let old = (0..300)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let old = old.replace("line 60\n", &format!("line 60 {}\n", "x".repeat(400)));
    let new = old.replace("line 150\n", "line one fifty\n");
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (view, tab, cx) = opened(cx, &old, &new, settings);
    let code = shown(cx, "diff-row-0-old-text").expect("code");
    cx.simulate_click(
        point(code.left() + px(1.0), code.center().y),
        Modifiers::none(),
    );
    settle(cx);

    cx.simulate_keystrokes(&["shift-down"; 60].join(" "));
    settle(cx);
    let lines = shown(cx, "diff-panel-lines").expect("lines");
    let head = shown(cx, "diff-side-row-60-old").expect("head row drawn");
    assert!(
        head.top() >= lines.top() && head.bottom() <= lines.bottom(),
        "{head:?} in {lines:?}"
    );

    cx.simulate_keystrokes(&["shift-right"; 300].join(" "));
    settle(cx);
    let text = shown(cx, "diff-row-60-old-text").expect("long line");
    let caret = text.left() + advance(cx, "diff-row-60-old", 408.0) * 300.0;
    let lines = shown(cx, "diff-panel-lines").expect("lines");
    let head = view.read_with(cx, |model, _| {
        model
            .tab(tab)
            .and_then(|tab| tab.diff.selection)
            .map(|selection| selection.head)
    });
    assert_eq!(head, Some([60, 300]));
    assert!(
        caret > lines.left() && caret < lines.center().x,
        "{caret:?} in {lines:?}"
    );
}

#[gpui::test]
fn dragging_the_divider_between_the_sides_resizes_both_and_saves_the_ratio(
    cx: &mut TestAppContext,
) {
    let (view, tab, cx) = opened(cx, "a\nb\n", "a\nc\n", DiffSettings::default());
    let widths = |cx: &mut VisualTestContext| {
        let old = shown(cx, "diff-half-1-old").expect("old side");
        let new = shown(cx, "diff-half-1-new").expect("new side");
        (old.size.width, new.size.width)
    };
    let (old_before, new_before) = widths(cx);
    let start = shown(cx, "diff-sides-divider").expect("divider").center();
    let end = point(start.x + px(150.0), start.y);

    cx.simulate_mouse_down(start, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, Modifiers::none());
    settle(cx);

    let (old_after, new_after) = widths(cx);
    assert!(
        (old_after - old_before - px(150.0)).abs() < px(2.0),
        "{old_before:?} -> {old_after:?}"
    );
    assert!(
        (new_before - new_after - px(150.0)).abs() < px(2.0),
        "{new_before:?} -> {new_after:?}"
    );
    view.read_with(cx, |model, _| {
        let ratio = model
            .tab(tab)
            .and_then(|tab| tab.diff.sides_ratio)
            .expect("ratio");
        let share = f32::from(old_after) / f32::from(old_after + new_after);
        assert!((ratio - share).abs() < 0.01, "{ratio} vs {share}");
        let saved = muxy_app_core::store::load(&model.path).expect("saved");
        assert_eq!(saved, model.state);
    });
}

#[gpui::test]
fn a_narrow_panel_shows_inline_and_a_wide_one_side_by_side_without_changing_the_setting(
    cx: &mut TestAppContext,
) {
    let (view, tab, cx) = opened(cx, "a\nb\n", "a\nc\n", DiffSettings::default());
    let layout = |cx: &mut VisualTestContext| {
        view.read_with(cx, |model, _| {
            let drawn = model.diff_panels[&tab]
                .shown
                .borrow()
                .as_ref()
                .map(|shown| shown.inline);
            let saved = model.tab(tab).is_some_and(|tab| tab.diff.inline);
            (drawn, saved)
        })
    };
    let wide = layout(cx);

    cx.simulate_resize(size(px(900.0), px(800.0)));
    settle(cx);
    let width = shown(cx, "diff-panel").expect("panel").size.width;
    let narrow = layout(cx);

    cx.simulate_resize(size(px(2000.0), px(800.0)));
    settle(cx);
    let wide_again = layout(cx);

    assert!(width < px(640.0), "{width:?}");
    assert_eq!(wide, (Some(false), false));
    assert_eq!(narrow, (Some(true), false));
    assert_eq!(wide_again, (Some(false), false));
}

#[gpui::test]
fn hovering_or_scrolling_the_code_reveals_the_horizontal_scrollbars(cx: &mut TestAppContext) {
    let long = "x".repeat(400);
    let old = (0..20)
        .map(|line| format!("line {line} {long}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 10 ", "line 10 changed ");
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (view, tab, cx) = opened(cx, &old, &new, settings);
    let state = |cx: &mut VisualTestContext| {
        view.read_with(cx, |model, _| {
            let panel = &model.diff_panels[&tab];
            let revealed = panel
                .scrollbars_until
                .get()
                .is_some_and(|until| std::time::Instant::now() < until);
            (panel.scrollbars_hovered.get(), revealed)
        })
    };
    let lines = shown(cx, "diff-panel-lines").expect("lines");
    let idle = state(cx);

    cx.simulate_mouse_move(lines.center(), None, Modifiers::none());
    settle(cx);
    let hovered = state(cx);
    cx.simulate_mouse_move(point(px(1.0), px(1.0)), None, Modifiers::none());
    settle(cx);
    let left = state(cx);
    wheel(cx, point(px(-200.0), px(0.0)));
    let scrolled = state(cx);

    assert_eq!(idle, (false, false));
    assert_eq!(hovered, (true, false));
    assert_eq!(left, (false, false));
    assert!(scrolled.1, "{scrolled:?}");
}

#[gpui::test]
fn the_files_list_opens_with_a_row_per_file_up_to_twelve(cx: &mut TestAppContext) {
    let (list, row) = thirty_files(cx, "f00.txt");

    let rows = ((list.size.height - px(2.0)) / row.size.height).round();
    assert!((rows - 12.0).abs() < 0.01, "{list:?} with rows of {row:?}");
}

#[gpui::test]
fn the_files_list_of_two_files_opens_two_rows_tall(cx: &mut TestAppContext) {
    let (_, _, cx) = opened(cx, "a\n", "b\n", DiffSettings::default());
    let list = shown(cx, "diff-files").expect("list");
    let row = shown(cx, "diff-file-notes.txt").expect("row");

    let rows = ((list.size.height - px(2.0)) / row.size.height).round();
    assert!((rows - 2.0).abs() < 0.01, "{list:?} with rows of {row:?}");
}

#[gpui::test]
fn stepping_to_a_change_on_the_last_line_scrolls_it_past_the_bottom(cx: &mut TestAppContext) {
    let old = (0..300)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 299\n", "line last\n");
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (_, _, cx) = opened(cx, &old, &new, settings);
    let next = shown(cx, "diff-panel-next-change").expect("next change");

    cx.simulate_click(next.center(), Modifiers::none());
    settle(cx);

    let lines = shown(cx, "diff-panel-lines").expect("lines");
    let row = shown(cx, "diff-half-299-new").expect("changed row");
    assert!(row.bottom() < lines.center().y, "{row:?} in {lines:?}");
}

#[gpui::test]
fn stepping_to_a_change_already_in_view_does_not_scroll(cx: &mut TestAppContext) {
    let old = (0..300)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old
        .replace("line 10\n", "line ten\n")
        .replace("line 14\n", "line fourteen\n");
    let settings = DiffSettings {
        expanded: true,
        ..DiffSettings::default()
    };
    let (view, tab, cx) = opened(cx, &old, &new, settings);
    let next = shown(cx, "diff-panel-next-change").expect("next change");

    cx.simulate_click(next.center(), Modifiers::none());
    settle(cx);
    cx.simulate_click(next.center(), Modifiers::none());
    settle(cx);

    let top = view.read_with(cx, |model, _| {
        let top = model.diff_panels[&tab].list.logical_scroll_top();
        (top.item_ix, top.offset_in_item)
    });
    assert_eq!(top, (0, px(0.0)));
}

#[gpui::test]
fn a_restored_find_shows_its_current_match(cx: &mut TestAppContext) {
    let old = (0..20)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 5\n", &format!("{}needle\n", "x".repeat(300)));
    let settings = DiffSettings {
        expanded: true,
        find: Some("needle".into()),
        find_match: Some(0),
        ..DiffSettings::default()
    };
    let (_, _, cx) = opened(cx, &old, &new, settings);

    let text = shown(cx, "diff-row-5-new-text").expect("long line");
    let start = text.left() + advance(cx, "diff-row-5-new", 306.0) * 300.0;
    let lines = shown(cx, "diff-panel-lines").expect("lines");
    assert!(
        start > lines.center().x && start < lines.right(),
        "needle at {start:?}, pane {lines:?}"
    );
}

fn find_space_at_the_top_scrolls_away_with_the_rows(
    cx: &mut TestAppContext,
    find_match: Option<u32>,
) {
    let old = (0..300)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 0\n", "line needle\n");
    let settings = DiffSettings {
        expanded: true,
        find: Some("needle".into()),
        find_match,
        ..DiffSettings::default()
    };
    let (_, _, cx) = opened(cx, &old, &new, settings);

    let find = shown(cx, "diff-find").expect("find widget");
    let first = shown(cx, "diff-half-0-new").expect("first row");
    assert!(first.top() >= find.bottom(), "{first:?} under {find:?}");

    wheel(cx, point(px(0.0), px(-30.0)));
    let moved = shown(cx, "diff-half-0-new").expect("first row");
    assert_eq!(first.top() - moved.top(), px(30.0));

    wheel(cx, point(px(0.0), px(-800.0)));
    let lines = shown(cx, "diff-panel-lines").expect("lines");
    let top = (0..300)
        .filter_map(|row| shown(cx, &format!("diff-half-{row}-new")))
        .map(|half| half.top())
        .fold(lines.bottom(), Pixels::min);
    assert!(top <= lines.top(), "first row at {top:?} in {lines:?}");
}

#[gpui::test]
fn find_open_at_the_top_keeps_the_first_rows_below_the_widget_until_scrolled(
    cx: &mut TestAppContext,
) {
    find_space_at_the_top_scrolls_away_with_the_rows(cx, None);
}

#[gpui::test]
fn find_space_above_a_current_match_on_the_first_row_scrolls_away_with_it(cx: &mut TestAppContext) {
    find_space_at_the_top_scrolls_away_with_the_rows(cx, Some(0));
}

#[gpui::test]
fn find_steps_scroll_only_to_a_match_hidden_or_under_the_widget(cx: &mut TestAppContext) {
    let old = (0..300)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old
        .replace("line 100\n", "needle 100\n")
        .replace("line 102\n", "needle 102\n");
    let settings = DiffSettings {
        expanded: true,
        find: Some("needle".into()),
        ..DiffSettings::default()
    };
    let (view, tab, cx) = opened(cx, &old, &new, settings);
    let scrolled = |cx: &mut VisualTestContext| {
        view.read_with(cx, |model, _| {
            let top = model.diff_panels[&tab].list.logical_scroll_top();
            (top.item_ix, top.offset_in_item)
        })
    };
    let step = |cx: &mut VisualTestContext, previous: bool| {
        view.update(cx, |model, cx| model.step_diff_find(tab, previous, cx));
        settle(cx);
        scrolled(cx)
    };
    let clear = |cx: &mut VisualTestContext, row: usize| {
        let find = shown(cx, "diff-find").expect("find widget");
        let lines = shown(cx, "diff-panel-lines").expect("lines");
        let half = shown(cx, &format!("diff-half-{row}-new")).expect("match row");
        half.top() >= find.bottom() && half.bottom() <= lines.bottom()
    };

    let revealed = scrolled(cx);
    assert!(clear(cx, 100));
    assert_eq!(step(cx, false), revealed);
    assert!(clear(cx, 102));

    let find = shown(cx, "diff-find").expect("find widget");
    let half = shown(cx, "diff-half-100-new").expect("match row");
    wheel(cx, point(px(0.0), find.top() - half.top()));
    assert!(!clear(cx, 100));
    step(cx, true);
    assert!(clear(cx, 100));
}

#[gpui::test]
fn a_restored_change_on_the_last_line_shows_above_the_bottom(cx: &mut TestAppContext) {
    let old = (0..300)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old.replace("line 299\n", "line last\n");
    let settings = DiffSettings {
        expanded: true,
        change: Some(0),
        ..DiffSettings::default()
    };
    let (_, _, cx) = opened(cx, &old, &new, settings);

    let lines = shown(cx, "diff-panel-lines").expect("lines");
    let row = shown(cx, "diff-half-299-new").expect("changed row");
    assert!(row.bottom() < lines.center().y, "{row:?} in {lines:?}");
}

#[gpui::test]
fn clicking_the_hidden_lines_controls_reveals_lines_above_below_and_all(cx: &mut TestAppContext) {
    let old = (0..100)
        .map(|line| format!("line {line}\n"))
        .collect::<Vec<_>>()
        .concat();
    let new = old
        .replace("line 0\n", "line zero\n")
        .replace("line 99\n", "line ninety-nine\n");
    let (view, tab, cx) = opened(cx, &old, &new, DiffSettings::default());
    let hidden = |cx: &mut VisualTestContext| {
        view.read_with(cx, |model, _| {
            let panel = &model.diff_panels[&tab];
            let regions: Vec<_> = panel
                .hidden
                .iter()
                .map(|region| (region.start, region.end))
                .collect();
            (regions, panel.list.item_count())
        })
    };
    let click = |cx: &mut VisualTestContext, selector: &str| {
        let control = shown(cx, selector).expect(selector).center();
        cx.simulate_click(control, Modifiers::none());
        settle(cx);
    };
    let below = |cx: &mut VisualTestContext, bar: &str, rows_above: usize| {
        let bar = shown(cx, bar).expect("hidden lines bar");
        let above = shown(cx, &format!("diff-half-{}-new", rows_above - 1)).expect("row above");
        above.bottom() <= bar.top()
    };
    assert_eq!(hidden(cx), (vec![(4, 96)], 9));
    assert!(below(cx, "diff-reveal-all-4", 4));

    click(cx, "diff-reveal-below-4");
    assert_eq!(hidden(cx), (vec![(4, 76)], 29));
    assert!(below(cx, "diff-reveal-all-4", 4));

    click(cx, "diff-reveal-above-4");
    assert_eq!(hidden(cx), (vec![(24, 76)], 49));
    assert!(below(cx, "diff-reveal-all-24", 24));

    click(cx, "diff-reveal-all-24");
    assert_eq!(hidden(cx), (vec![], 100));
}
