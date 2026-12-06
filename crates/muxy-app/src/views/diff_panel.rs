use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnimationExt as _, AnyElement, Context, FontWeight, HighlightStyle, Hsla, InteractiveElement,
    IntoElement, ListOffset, MouseButton, ParentElement, Pixels, Role as AriaRole,
    ScrollWheelEvent, SharedString, StatefulInteractiveElement, Styled, StyledText, Window, canvas,
    div, list, pattern_slash, px, svg,
};
use muxy_app_core::{Axis, Tab, TabId};
use muxy_protocol::{GitBranchChanges, GitChangeStatus, GitChangedFile};
use muxy_ui::icon::Icon;
use muxy_ui::theme::{Metrics, Theme};
use muxy_ui::tr;

use super::menu::{Command, Item};
use super::splits::SplitOwner;
use crate::model::AppModel;
use crate::model::diff_panel::{
    DiffContent, DiffPanel, Entry, FileContent, FileView, Line, Reveal, Role, Row, Shown, Spans,
    display_path, selected,
};
use crate::model::diff_panel::{
    DiffToggle, change_start, compare, item_bounds, lead, lines as compare_lines, selection,
};
use muxy_app_core::DiffSelection;

const INLINE_BELOW: f32 = 640.0;
const MORE_BELOW: f32 = 420.0;
const COUNTER_BELOW: f32 = 360.0;
const TINY_BELOW: f32 = 280.0;
const RULER: f32 = 14.0;

pub(crate) fn wrap(
    tab: &Tab,
    content: AnyElement,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    if !tab.diff_panel {
        return content;
    }
    let m = model.metrics;
    let theme = &model.theme;
    let body = match model.diff_panels.get(&tab.id) {
        Some(
            panel @ DiffPanel {
                content: DiffContent::Ready(changes),
                ..
            },
        ) => ready(tab, panel, changes, model, cx),
        Some(
            panel @ DiffPanel {
                content: DiffContent::NotRepository,
                ..
            },
        ) => headed(
            Some(panel),
            state(
                Icon::Folder,
                tr!("This folder is not in a Git repository"),
                None,
                None,
                model,
                cx,
            ),
            model,
        ),
        Some(
            panel @ DiffPanel {
                content: DiffContent::Failed(error),
                ..
            },
        ) => headed(
            Some(panel),
            state(
                Icon::TriangleAlert,
                tr!("The changes could not be loaded"),
                Some(error.clone().into()),
                Some(tab.id),
                model,
                cx,
            ),
            model,
        ),
        panel => headed(
            panel,
            state(
                Icon::GitCompare,
                tr!("Loading the diff…"),
                None,
                None,
                model,
                cx,
            ),
            model,
        ),
    };
    let width = model
        .diff_panels
        .get(&tab.id)
        .map(|panel| Rc::clone(&panel.width));
    let panel = div()
        .debug_selector(|| "diff-panel".into())
        .relative()
        .flex()
        .flex_col()
        .size_full()
        .overflow_hidden()
        .bg(theme.bg)
        .text_size(m.font_footnote())
        .child(body)
        .when_some(width, |panel, width| {
            panel.child(
                canvas(
                    move |bounds, window, _| {
                        let measured = f32::from(bounds.size.width);
                        if (measured < INLINE_BELOW) != (width.get() < INLINE_BELOW)
                            || width.get() == 0.0
                        {
                            window.refresh();
                        }
                        width.set(measured);
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
        })
        .into_any_element();
    super::splits::split(
        SplitOwner::DiffPanel(tab.id),
        Vec::new(),
        Axis::Horizontal,
        tab.diff_panel_ratio.unwrap_or(0.6),
        [content, panel],
        model,
    )
}

fn headed(panel: Option<&DiffPanel>, body: AnyElement, model: &AppModel) -> AnyElement {
    let folder = panel.and_then(DiffPanel::folder);
    let loading = panel.is_none_or(DiffPanel::loading);
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            bar(model)
                .when(loading, |header| {
                    header.child(div().flex_none().size(model.metrics.control_small()))
                })
                .children(folder.map(|folder| {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(model.theme.fg)
                        .child(folder)
                }))
                .when(loading, |header| header.child(busy(model))),
        )
        .child(body)
        .into_any_element()
}

fn busy(model: &AppModel) -> AnyElement {
    div()
        .debug_selector(|| "diff-panel-busy".into())
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(2.0))
        .overflow_hidden()
        .bg(model.theme.accent.opacity(0.4))
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(gpui::relative(0.3))
                .bg(model.theme.accent)
                .with_animation(
                    "diff-panel-busy",
                    gpui::Animation::new(std::time::Duration::from_millis(1400)).repeat(),
                    |bar, delta| bar.left(gpui::relative((delta + 0.5).fract() * 1.3 - 0.3)),
                ),
        )
        .into_any_element()
}

fn plain(error: &str) -> String {
    let line = error
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or(error);
    let line = line.strip_prefix("BadRequest: ").unwrap_or(line);
    let line = ["error: ", "fatal: "]
        .iter()
        .find_map(|prefix| line.strip_prefix(prefix))
        .unwrap_or(line);
    line.to_owned()
}

fn state(
    icon: Icon,
    title: SharedString,
    detail: Option<SharedString>,
    retry: Option<TabId>,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    let failed = retry.is_some();
    div()
        .debug_selector(|| "diff-panel-state".into())
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(m.spacing3())
        .p(m.spacing7())
        .child(
            svg()
                .path(icon.path())
                .size(m.icon_xl())
                .flex_none()
                .text_color(if failed { theme.danger } else { theme.fg_muted }),
        )
        .child(
            div()
                .max_w(px(420.0))
                .text_center()
                .text_size(m.font_body())
                .text_color(theme.fg)
                .child(title),
        )
        .children(detail.clone().map(|detail| {
            let shown: SharedString = if failed {
                plain(&detail).into()
            } else {
                detail.clone()
            };
            div()
                .id("diff-panel-error")
                .debug_selector(|| "diff-panel-error".into())
                .max_w(px(420.0))
                .truncate()
                .text_size(m.font_footnote())
                .text_color(theme.fg_muted)
                .when(failed, |row| {
                    row.tooltip(muxy_ui::components::tooltip(detail, theme))
                })
                .child(shown)
        }))
        .children(retry.map(|tab| {
            let entity = cx.entity().downgrade();
            let style = || muxy_ui::controls::Style {
                theme,
                metrics: &model.metrics,
            };
            let detail = detail.unwrap_or_default();
            div()
                .flex()
                .gap(m.spacing3())
                .child(
                    muxy_ui::controls::button(
                        style(),
                        "diff-panel-retry",
                        muxy_ui::controls::Button::secondary(&tr!("Retry")),
                        move |_, _, cx| {
                            let _ = entity.update(cx, |model, cx| model.retry_diff(tab, cx));
                        },
                    )
                    .debug_selector(|| "diff-panel-retry".into()),
                )
                .child(muxy_ui::controls::button(
                    style(),
                    "diff-panel-copy-error",
                    muxy_ui::controls::Button::secondary(&tr!("Copy Details")),
                    move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(detail.to_string()));
                    },
                ))
        }))
        .into_any_element()
}

fn bar(model: &AppModel) -> gpui::Div {
    let m = model.metrics;
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(m.spacing3())
        .h(m.control_large())
        .px(m.spacing5())
        .border_b_1()
        .border_color(model.theme.border)
}

fn tool_button(
    id: impl Into<SharedString>,
    icon: Icon,
    label: SharedString,
    active: bool,
    model: &AppModel,
    on_click: impl Fn(&mut AppModel, &mut Window, &mut Context<AppModel>) + 'static,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    let id = id.into();
    super::titlebar::with_tooltip(
        div()
            .id(id.clone())
            .debug_selector(move || id.to_string())
            .role(AriaRole::Button)
            .aria_label(label.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(m.control_small())
            .rounded(m.radius_sm())
            .cursor_pointer()
            .when(active, |button| button.bg(theme.accent_soft))
            .hover(|button| button.bg(theme.hover))
            .on_click(cx.listener(move |model, _, window, cx| on_click(model, window, cx)))
            .child(
                svg()
                    .path(icon.path())
                    .size(m.icon_md())
                    .text_color(if active { theme.accent } else { theme.fg_muted }),
            ),
        label,
        model,
    )
    .into_any_element()
}

fn ready(
    tab: &Tab,
    panel: &DiffPanel,
    changes: &Rc<GitBranchChanges>,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let theme = &model.theme;
    let id = tab.id;
    let branch: SharedString = changes
        .branch
        .clone()
        .unwrap_or_else(|| tr!("Detached HEAD").to_string())
        .into();
    let added: u64 = changes.files.iter().map(|file| file.added).sum();
    let removed: u64 = changes.files.iter().map(|file| file.removed).sum();
    let against = changes
        .target
        .as_ref()
        .map(|target| tr!("against %@", target));
    let measured = panel.width.get();
    let listed = changes.target.is_some() && !changes.files.is_empty();
    let folded = measured > 0.0 && measured < COUNTER_BELOW;
    let (worktrees, worktree_menu) = worktree_controls(id, panel, changes, listed, model, cx);
    let (toggle, buttons) = files_controls(tab, folded, worktree_menu, model, cx);
    let header = bar(model)
        .when(listed, |header| header.child(toggle))
        .child(
            div()
                .flex()
                .min_w(model.metrics.control_large() * 2.0)
                .overflow_hidden()
                .gap(model.metrics.spacing2())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg)
                .child(div().min_w_0().truncate().child(branch.clone()))
                .children(against.map(|against| {
                    div()
                        .min_w_0()
                        .truncate()
                        .map(|mut against| {
                            against.style().flex_shrink = Some(100.0);
                            against
                        })
                        .child(against)
                })),
        )
        .when(listed, |header| {
            header.child(totals(changes.files.len(), added, removed, model))
        })
        .child(div().flex_1())
        .when(panel.loading() && !listed, |header| {
            header.child(busy(model))
        })
        .when(listed, |header| header.child(buttons))
        .children(worktrees);
    let body = match &changes.target {
        None => state(
            Icon::GitBranch,
            tr!("No develop, main or master branch to compare with"),
            Some(tr!(
                "Create one of those branches to see what %@ changes.",
                &branch
            )),
            None,
            model,
            cx,
        ),
        Some(target) if changes.files.is_empty() => state(
            Icon::CircleCheck,
            tr!("%@ has no changes compared to %@", &branch, target),
            None,
            None,
            model,
            cx,
        ),
        Some(_) => match selected(changes, &tab.diff) {
            Some(file) => file_body(tab, panel, file, model, cx),
            None => div().flex_1().into_any_element(),
        },
    };
    let below = if !listed || tab.diff.files_closed {
        body
    } else {
        files_split(tab, panel, changes, body, model, cx)
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(header)
        .child(below)
        .into_any_element()
}

fn totals(files: usize, added: u64, removed: u64, model: &AppModel) -> gpui::Div {
    let theme = &model.theme;
    let line = model.metrics.control_small();
    div()
        .debug_selector(|| "diff-panel-totals".into())
        .flex()
        .flex_wrap()
        .content_start()
        .min_w_0()
        .h(line)
        .overflow_hidden()
        .map(|mut totals| {
            totals.style().flex_shrink = Some(1000.0);
            totals
        })
        .child(div().w(px(0.0)).h(line))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(line)
                .gap(model.metrics.spacing3())
                .child(div().text_color(theme.fg_muted).child(if files == 1 {
                    tr!("1 file")
                } else {
                    tr!("%lld files", files)
                }))
                .child(counts(added, removed, theme)),
        )
}

fn counts(added: u64, removed: u64, theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .gap(px(6.0))
        .when(added > 0, |counts| {
            counts.child(
                div()
                    .text_color(theme.diff.added)
                    .child(format!("+{added}")),
            )
        })
        .when(removed > 0, |counts| {
            counts.child(
                div()
                    .text_color(theme.diff.removed)
                    .child(format!("−{removed}")),
            )
        })
}

fn worktree_controls(
    id: TabId,
    panel: &DiffPanel,
    changes: &GitBranchChanges,
    listed: bool,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> (Option<AnyElement>, Option<Vec<Item>>) {
    let measured = panel.width.get();
    let tiny = measured > 0.0 && measured < TINY_BELOW;
    let worktree_items = (changes.worktrees.len() > 1 || panel.pinned.is_some())
        .then(|| worktree_items(id, panel, changes));
    match worktree_items {
        Some(items) if tiny && listed => (None, Some(items)),
        Some(items) => {
            let compact = measured > 0.0 && measured < MORE_BELOW;
            let label = if panel.pinned.is_some() {
                tr!("Pinned worktree")
            } else {
                tr!("Worktrees")
            };
            (
                Some(worktree_picker(items, label, compact, model, cx)),
                None,
            )
        }
        None => (None, None),
    }
}

fn worktree_items(tab: TabId, panel: &DiffPanel, changes: &GitBranchChanges) -> Vec<Item> {
    let mut items: Vec<Item> = changes
        .worktrees
        .iter()
        .enumerate()
        .map(|(index, worktree)| {
            let name = worktree
                .branch
                .clone()
                .unwrap_or_else(|| tr!("Detached HEAD").to_string());
            let directory = String::from_utf8_lossy(&worktree.directory.0).into_owned();
            Item::action(
                format!("{name}  {directory}"),
                Command::DiffWorktree(tab, Some(index)),
            )
            .checked_if(worktree.directory == changes.worktree)
        })
        .collect();
    if panel.pinned.is_some() {
        items.push(
            Item::action(
                tr!("Follow the terminal's folder"),
                Command::DiffWorktree(tab, None),
            )
            .separated(),
        );
    }
    items
}

fn worktree_picker(
    items: Vec<Item>,
    label: SharedString,
    compact: bool,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    div()
        .id("diff-panel-worktrees")
        .debug_selector(|| "diff-panel-worktrees".into())
        .flex()
        .flex_none()
        .items_center()
        .gap(m.spacing2())
        .h(m.control_small())
        .px(m.spacing3())
        .rounded(m.radius_sm())
        .cursor_pointer()
        .text_color(theme.fg_muted)
        .hover(|button| button.bg(theme.hover))
        .child(
            svg()
                .path(Icon::GitBranch.path())
                .size(m.icon_sm())
                .text_color(theme.fg_muted),
        )
        .when(!compact, |button| button.child(label))
        .child(
            svg()
                .path(Icon::ChevronDown.path())
                .size(m.icon_xs())
                .text_color(theme.fg_dim),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |model, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                model.open_menu(items.clone(), event.position, window, cx);
            }),
        )
        .into_any_element()
}

fn status_letter(status: GitChangeStatus) -> &'static str {
    match status {
        GitChangeStatus::Modified => "M",
        GitChangeStatus::Added => "A",
        GitChangeStatus::Deleted => "D",
        GitChangeStatus::Renamed => "R",
        GitChangeStatus::Untracked => "U",
        GitChangeStatus::TypeChanged => "T",
        GitChangeStatus::Unrecognized(_) => "?",
    }
}

fn status_color(status: GitChangeStatus, theme: &Theme) -> Hsla {
    match status {
        GitChangeStatus::Added | GitChangeStatus::Untracked => theme.diff.added,
        GitChangeStatus::Deleted => theme.diff.removed,
        GitChangeStatus::Renamed => theme.diff.renamed,
        _ => theme.diff.modified,
    }
}

fn files_split(
    tab: &Tab,
    panel: &DiffPanel,
    changes: &GitBranchChanges,
    body: AnyElement,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let total = panel.height.get();
    let row = f32::from(m.control_small());
    let rows = share_total(model.diff_entries(tab).len().min(12));
    let available = (total - 1.0).max(1.0);
    let ratio = tab
        .diff
        .files_ratio
        .unwrap_or_else(|| ((row * rows + 2.0) / available).min(0.4));
    let fit = ((available * ratio).round() - 2.0).max(0.0);
    let list = px((fit / row).floor() * row + 2.0);
    let height = Rc::clone(&panel.height);
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            canvas(
                move |bounds, window, _| {
                    let measured = f32::from(bounds.size.height);
                    if (measured - height.get()).abs() > 0.5 {
                        height.set(measured);
                        window.refresh();
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .child(super::splits::split(
            SplitOwner::DiffFiles(tab.id),
            Vec::new(),
            Axis::Vertical,
            ratio,
            [
                files_section(tab, panel, changes, list, model, cx),
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .child(body)
                    .into_any_element(),
            ],
            model,
        ))
        .into_any_element()
}

#[allow(
    clippy::too_many_lines,
    reason = "The section header and its rows read together"
)]
fn files_controls(
    tab: &Tab,
    folded: bool,
    worktrees: Option<Vec<Item>>,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> (impl IntoElement, AnyElement) {
    let id = tab.id;
    let open = !tab.diff.files_closed;
    let toggle = tool_button(
        "diff-files-toggle",
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        if open {
            tr!("Hide Changed Files")
        } else {
            tr!("Show Changed Files")
        },
        false,
        model,
        move |model, _, cx| {
            model.edit_diff_settings(
                id,
                |settings| settings.files_closed = !settings.files_closed,
                cx,
            );
        },
        cx,
    );
    let tree_label = if tab.diff.tree {
        tr!("View as List")
    } else {
        tr!("View as Tree")
    };
    if folded {
        let items = vec![
            Item::action(tr!("Previous File"), Command::DiffFile(id, false)),
            Item::action(tr!("Next File"), Command::DiffFile(id, true)),
            Item::action(tree_label, Command::DiffToggle(id, DiffToggle::Tree)).separated(),
        ]
        .into_iter()
        .chain(worktrees.map(|items| Item::submenu(tr!("Worktrees"), items).separated()))
        .collect();
        return (toggle, more_button("diff-files-more", items, model, cx));
    }
    let buttons = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(model.metrics.spacing1())
        .child(tool_button(
            "diff-files-previous",
            Icon::ChevronUp,
            tr!("Previous File"),
            false,
            model,
            move |model, _, cx| model.step_diff_file(id, false, cx),
            cx,
        ))
        .child(tool_button(
            "diff-files-next",
            Icon::ChevronDown,
            tr!("Next File"),
            false,
            model,
            move |model, _, cx| model.step_diff_file(id, true, cx),
            cx,
        ))
        .child(tool_button(
            "diff-files-tree",
            if tab.diff.tree {
                Icon::Checklist
            } else {
                Icon::Folder
            },
            tree_label,
            false,
            model,
            move |model, _, cx| model.toggle_diff_setting(id, DiffToggle::Tree, cx),
            cx,
        ))
        .into_any_element();
    (toggle, buttons)
}

fn files_section(
    tab: &Tab,
    panel: &DiffPanel,
    changes: &GitBranchChanges,
    list_height: Pixels,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    let id = tab.id;
    let current = selected(changes, &tab.diff).map(display_path);
    let entries = model.diff_entries(tab);
    let count = entries.len();
    let row_height = m.control_small();
    let key = current.clone().map(|path| (path, list_height));
    if list_height - px(2.0) >= row_height && key.is_some() && *panel.revealed.borrow() != key {
        let row = entries.iter().position(|entry| {
            matches!(entry, Entry::File { index, .. } if changes.files.get(*index).map(display_path) == current)
        });
        if let Some(row) = row {
            reveal_file_row(
                &panel.files_scroll,
                row,
                count,
                row_height,
                list_height - px(2.0),
            );
            panel.revealed.replace(key);
        }
    }
    let focus = panel.focus.clone();
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            div()
                .id("diff-files")
                .debug_selector(|| "diff-files".into())
                .relative()
                .when_some(focus, |list, focus| list.track_focus(&focus))
                .flex_none()
                .h(list_height)
                .border_1()
                .border_color(gpui::transparent_black())
                .on_key_down(
                    cx.listener(move |model, event: &gpui::KeyDownEvent, _, cx| {
                        let forward = match event.keystroke.key.as_str() {
                            "down" => true,
                            "up" => false,
                            _ => return,
                        };
                        cx.stop_propagation();
                        model.step_diff_file(id, forward, cx);
                    }),
                )
                .child(
                    gpui::uniform_list(
                        "diff-files-rows",
                        count,
                        cx.processor(move |model, range: Range<usize>, window, cx| {
                            let Some(tab) = model.tab(id) else {
                                return Vec::new();
                            };
                            let Some(panel) = model.diff_panels.get(&id) else {
                                return Vec::new();
                            };
                            let DiffContent::Ready(changes) = &panel.content else {
                                return Vec::new();
                            };
                            let current = selected(changes, &tab.diff).map(display_path);
                            let focused = panel
                                .focus
                                .as_ref()
                                .is_some_and(|focus| focus.is_focused(window));
                            model
                                .diff_entries(tab)
                                .into_iter()
                                .skip(range.start)
                                .take(range.len())
                                .map(|entry| {
                                    file_row(
                                        id,
                                        entry,
                                        changes,
                                        (current.as_deref(), focused),
                                        panel,
                                        model,
                                        cx,
                                    )
                                })
                                .collect()
                        }),
                    )
                    .track_scroll(panel.files_scroll.clone())
                    .size_full(),
                )
                .child(files_scrollbar(
                    panel.files_scroll.clone(),
                    m.control_small() * u16::try_from(count).map_or(f32::MAX, f32::from),
                    theme.fg.opacity(0.3),
                )),
        )
        .into_any_element()
}

fn reveal_file_row(
    handle: &gpui::UniformListScrollHandle,
    row: usize,
    count: usize,
    row_height: Pixels,
    shown: Pixels,
) {
    let rows = |count: usize| row_height * u16::try_from(count).map_or(f32::MAX, f32::from);
    let scroll = handle.0.borrow().base_handle.clone();
    let fits = (shown / row_height).floor().max(1.0);
    let top = -scroll.offset().y;
    let first = rows(row.saturating_sub(1));
    let last = rows(row + 2).min(rows(count));
    let wanted = if first < top {
        first
    } else if last > top + shown {
        last - row_height * fits
    } else {
        top
    };
    let wanted = (wanted / row_height).round() * row_height;
    let wanted = wanted.min(rows(count) - row_height * fits).max(px(0.0));
    scroll.set_offset(gpui::point(px(0.0), -wanted));
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "Thumb positions are a few hundred pixels"
)]
fn files_scrollbar(
    handle: gpui::UniformListScrollHandle,
    content: Pixels,
    color: Hsla,
) -> impl IntoElement {
    let thumb = move |handle: &gpui::UniformListScrollHandle, track: gpui::Bounds<Pixels>| {
        let scroll = handle.0.borrow().base_handle.clone();
        let visible = f64::from(f32::from(track.size.height));
        let total = f64::from(f32::from(content));
        muxy_ui::scrollbar::ThumbGeometry::from_lengths(
            total,
            visible,
            f64::from(-f32::from(scroll.offset().y)),
            visible,
            muxy_ui::scrollbar::MINIMUM_THUMB_LENGTH,
        )
        .map(|thumb| (scroll, thumb, total - visible))
    };
    let held = Rc::new(std::cell::Cell::new(None::<Pixels>));
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let width = px(muxy_ui::scrollbar::WIDTH);
            let track = gpui::Bounds::new(
                gpui::point(bounds.right() - width, bounds.top()),
                gpui::size(width, bounds.size.height),
            );
            let Some((_, geometry, _)) = thumb(&handle, track) else {
                return;
            };
            window.paint_quad(
                gpui::fill(
                    gpui::Bounds::new(
                        gpui::point(
                            track.left() + px(1.0),
                            track.top() + px(geometry.origin as f32),
                        ),
                        gpui::size(width - px(2.0), px(geometry.length as f32)),
                    ),
                    color,
                )
                .corner_radii(width / 2.0),
            );
            let (down_handle, down_held) = (handle.clone(), Rc::clone(&held));
            window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Bubble
                    && event.button == MouseButton::Left
                    && track.contains(&event.position)
                    && let Some((_, geometry, _)) = thumb(&down_handle, track)
                {
                    cx.stop_propagation();
                    let grab = event.position.y - track.top() - px(geometry.origin as f32);
                    let grab = if grab < px(0.0) || grab > px(geometry.length as f32) {
                        px(geometry.length as f32) / 2.0
                    } else {
                        grab
                    };
                    down_held.set(Some(grab));
                }
            });
            let (move_handle, move_held) = (handle.clone(), Rc::clone(&held));
            let drag = move |y: Pixels, grab: Pixels, window: &mut Window| {
                if let Some((scroll, geometry, range)) = thumb(&move_handle, track) {
                    let room = (f64::from(f32::from(track.size.height)) - geometry.length).max(1.0);
                    let share =
                        (f64::from(f32::from(y - track.top() - grab)) / room).clamp(0.0, 1.0);
                    scroll.set_offset(gpui::point(px(0.0), px(-(share * range) as f32)));
                    window.refresh();
                }
            };
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, _| {
                if phase == gpui::DispatchPhase::Bubble
                    && event.pressed_button == Some(MouseButton::Left)
                    && let Some(grab) = move_held.get()
                {
                    drag(event.position.y, grab, window);
                }
            });
            let up_held = Rc::clone(&held);
            window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, _| up_held.set(None));
        },
    )
    .absolute()
    .inset_0()
}

#[allow(
    clippy::too_many_lines,
    reason = "Folder and file rows share one layout"
)]
fn file_row(
    id: TabId,
    entry: Entry,
    changes: &GitBranchChanges,
    (current, focused): (Option<&str>, bool),
    panel: &DiffPanel,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    let depth = match &entry {
        Entry::Folder { depth, .. } | Entry::File { depth, .. } => *depth,
    };
    let indent = m.spacing3() + m.spacing5() * f32::from(u16::try_from(depth).unwrap_or(0));
    let row = |key: String| {
        div()
            .id(SharedString::from(key.clone()))
            .debug_selector(move || key)
            .flex()
            .items_center()
            .gap(m.spacing2())
            .h(m.control_small())
            .w_full()
            .pl(indent)
            .pr(m.spacing4())
            .cursor_pointer()
            .hover(|row| row.bg(theme.hover))
    };
    match entry {
        Entry::Folder {
            path, name, open, ..
        } => row(format!("diff-folder-{path}"))
            .on_click(cx.listener(move |model, _, _, cx| {
                model.toggle_diff_folder(id, &path, cx);
            }))
            .child(
                svg()
                    .path(
                        if open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        }
                        .path(),
                    )
                    .size(m.icon_xs())
                    .flex_none()
                    .text_color(theme.fg_dim),
            )
            .child(
                svg()
                    .path(if open { Icon::FolderOpen } else { Icon::Folder }.path())
                    .size(m.icon_sm())
                    .flex_none()
                    .text_color(theme.fg_muted),
            )
            .child(div().min_w_0().truncate().text_color(theme.fg).child(name))
            .into_any_element(),
        Entry::File {
            index,
            name,
            folder,
            ..
        } => {
            let file = &changes.files[index];
            let path = display_path(file);
            let chosen = current == Some(path.as_str());
            let color = status_color(file.status, theme);
            let detail = match (&file.old_path, &file.new_path) {
                (Some(old), Some(new)) if old != new => {
                    format!("← {}", String::from_utf8_lossy(&old.0))
                }
                _ if model.tab(id).is_some_and(|tab| tab.diff.tree) => String::new(),
                _ => folder,
            };
            let focus = panel.focus.clone();
            let tiny = panel.width.get() > 0.0 && panel.width.get() < TINY_BELOW;
            let (added, removed) = match &panel.file {
                FileContent::Ready(view)
                    if view.request.old_path == file.old_path
                        && view.request.new_path == file.new_path =>
                {
                    view.comparison.line_counts()
                }
                _ => (file.added, file.removed),
            };
            let widest = changes
                .files
                .iter()
                .map(|file| file.added.max(file.removed))
                .max()
                .unwrap_or(0);
            let count_width = m.font_caption()
                * (0.62 * f32::from(u8::try_from(widest.to_string().len() + 1).unwrap_or(u8::MAX)));
            row(format!("diff-file-{path}"))
                .when(chosen, |row| {
                    row.relative().bg(theme.list_selected).when(focused, |row| {
                        row.child(
                            div()
                                .absolute()
                                .inset_0()
                                .border_1()
                                .border_color(theme.accent),
                        )
                    })
                })
                .on_click(cx.listener(move |model, _, window, cx| {
                    if let Some(focus) = &focus {
                        window.focus(focus);
                    }
                    model.select_diff_file(id, index, cx);
                }))
                .child(div().flex_none().w(m.icon_xs()))
                .child(
                    svg()
                        .path(Icon::File.path())
                        .size(m.icon_sm())
                        .flex_none()
                        .text_color(theme.fg_muted),
                )
                .child(
                    div()
                        .min_w_0()
                        .max_w(gpui::relative(0.6))
                        .truncate()
                        .text_color(color)
                        .when(file.status == GitChangeStatus::Deleted, |name| {
                            name.line_through()
                        })
                        .child(name),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(m.font_caption())
                        .text_color(theme.fg_dim)
                        .child(detail),
                )
                .children(
                    [
                        (added, '+', theme.diff.added, None),
                        (removed, '−', theme.diff.removed, Some(tr!("bin"))),
                    ]
                    .into_iter()
                    .filter(|_| !tiny)
                    .map(|(count, sign, color, binary)| {
                        let text = if file.binary {
                            binary.map(String::from)
                        } else {
                            (count > 0).then(|| format!("{sign}{count}"))
                        };
                        div()
                            .flex_none()
                            .w(count_width)
                            .flex()
                            .justify_end()
                            .text_size(m.font_caption())
                            .text_color(if file.binary { theme.fg_muted } else { color })
                            .children(text)
                    }),
                )
                .child(
                    div()
                        .flex_none()
                        .w(m.spacing5())
                        .mr(px(muxy_ui::scrollbar::WIDTH))
                        .flex()
                        .justify_end()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(status_letter(file.status)),
                )
                .into_any_element()
        }
    }
}

fn file_title(file: &GitChangedFile, compact: bool, model: &AppModel) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    let path = display_path(file);
    let (folder, name) = path
        .rsplit_once('/')
        .map_or((None, path.as_str()), |(folder, name)| {
            ((!compact).then(|| folder.to_owned()), name)
        });
    let renamed = match (&file.old_path, &file.new_path) {
        (Some(old), Some(new)) if old != new && !compact => {
            Some(String::from_utf8_lossy(&old.0).into_owned())
        }
        _ => None,
    };
    let badge = if file.new_path.is_none() {
        Some(tr!("Deleted"))
    } else if renamed.is_some() && file.added == 0 && file.removed == 0 && !file.binary {
        Some(tr!("Renamed without changes"))
    } else {
        match file.status {
            GitChangeStatus::Added => Some(tr!("Added")),
            GitChangeStatus::Untracked => Some(tr!("Untracked")),
            _ => None,
        }
    };
    div()
        .id("diff-panel-file-title")
        .debug_selector(|| "diff-panel-file-title".into())
        .flex()
        .min_w_0()
        .items_center()
        .gap(m.spacing3())
        .tooltip(muxy_ui::components::tooltip(path.clone(), theme))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(status_color(file.status, theme))
                .child(status_letter(file.status)),
        )
        .child(
            div()
                .flex()
                .min_w_0()
                .when_some(folder, |path, folder| {
                    path.child(
                        div()
                            .min_w_0()
                            .flex_shrink()
                            .truncate()
                            .text_color(theme.fg_muted)
                            .child(format!("{folder}/")),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .max_w_full()
                        .truncate()
                        .text_color(theme.fg)
                        .child(name.to_owned()),
                ),
        )
        .when_some(renamed, |title, old| {
            title.child(
                div()
                    .min_w_0()
                    .flex_shrink()
                    .truncate()
                    .text_color(theme.fg_dim)
                    .child(format!("← {old}")),
            )
        })
        .children(badge.filter(|_| !compact).map(|text| {
            div()
                .flex_none()
                .px(m.spacing2())
                .rounded(m.radius_sm())
                .border_1()
                .border_color(status_color(file.status, theme).opacity(0.6))
                .text_size(m.font_caption())
                .text_color(status_color(file.status, theme))
                .child(text)
        }))
        .into_any_element()
}

#[allow(
    clippy::too_many_lines,
    reason = "The toolbar and the body of one file"
)]
fn file_body(
    tab: &Tab,
    panel: &DiffPanel,
    file: &GitChangedFile,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let id = tab.id;
    let measured = panel.width.get();
    let narrow = measured > 0.0 && measured < INLINE_BELOW;
    let one_sided = file.old_path.is_none() || file.new_path.is_none();
    let inline = tab.diff.inline || narrow || one_sided;
    let shown = match &panel.file {
        FileContent::Ready(view)
            if view.request.new_path == file.new_path && view.request.old_path == file.old_path =>
        {
            Some(view)
        }
        _ => None,
    };
    let moves_capped = shown.is_some_and(|view| view.comparison.moves_capped);
    let image = match &panel.file {
        FileContent::Binary(view) if file.binary => image_zoom(view, image_room(panel, model)),
        _ => None,
    };
    let compact = measured > 0.0 && measured < MORE_BELOW;
    let counter_fits = !(measured > 0.0 && measured < COUNTER_BELOW);
    let tiny = measured > 0.0 && measured < TINY_BELOW;
    let count = shown.map(|view| view.comparison.changes.len());
    let counter =
        count.map(
            |count| match tab.diff.change.filter(|change| (*change as usize) < count) {
                Some(change) => tr!("%lld of %lld", change + 1, count),
                None if count == 0 => tr!("No changes"),
                None if count == 1 => tr!("1 change"),
                None => tr!("%lld changes", count),
            },
        );
    let toolbar = bar(model)
        .child(file_title(file, compact, model))
        .child(div().flex_1())
        .when(!file.binary && !compact, |toolbar| {
            let (added, removed) = shown.map_or((file.added, file.removed), |view| {
                view.comparison.line_counts()
            });
            toolbar.child(counts(added, removed, &model.theme))
        })
        .when_some(
            counter.clone().filter(|_| counter_fits),
            |toolbar, counter| {
                toolbar.child(
                    div()
                        .debug_selector(|| format!("diff-panel-counter: {counter}"))
                        .flex_none()
                        .ml(model.metrics.spacing3())
                        .min_w(counter_width(count.unwrap_or(0), model.metrics))
                        .text_right()
                        .map(|mut counter| {
                            counter
                                .text_style()
                                .get_or_insert_with(Default::default)
                                .font_features = Some(gpui::FontFeatures(std::sync::Arc::new(
                                vec![("tnum".into(), 1)],
                            )));
                            counter
                        })
                        .text_color(model.theme.fg_muted)
                        .child(counter),
                )
            },
        )
        .when_some(count.filter(|_| !tiny), |toolbar, count| {
            toolbar.child(
                div()
                    .flex()
                    .when(count == 0, |arrows| arrows.opacity(0.4))
                    .child(tool_button(
                        "diff-panel-previous-change",
                        Icon::ChevronUp,
                        muxy_ui::shortcuts::tooltip_text(
                            tr!("Previous Change"),
                            &super::workspace::PreviousDiffChange,
                            cx,
                        ),
                        false,
                        model,
                        move |model, _, cx| model.step_diff_change(id, false, cx),
                        cx,
                    ))
                    .child(tool_button(
                        "diff-panel-next-change",
                        Icon::ChevronDown,
                        muxy_ui::shortcuts::tooltip_text(
                            tr!("Next Change"),
                            &super::workspace::NextDiffChange,
                            cx,
                        ),
                        false,
                        model,
                        move |model, _, cx| model.step_diff_change(id, true, cx),
                        cx,
                    )),
            )
        })
        .when(!file.binary, |toolbar| {
            let toggles = [
                (
                    DiffToggle::Wrap,
                    "diff-panel-wrap",
                    Icon::WrapText,
                    tr!("Word Wrap"),
                    tab.diff.wrap,
                ),
                (
                    DiffToggle::Whitespace,
                    "diff-panel-whitespace",
                    Icon::Pilcrow,
                    tr!("Show Leading/Trailing Whitespace Differences"),
                    tab.diff.whitespace,
                ),
                (
                    DiffToggle::Unchanged,
                    "diff-panel-unchanged",
                    Icon::FoldVertical,
                    tr!("Collapse Unchanged Regions"),
                    !tab.diff.expanded,
                ),
                (
                    DiffToggle::Moves,
                    "diff-panel-moves",
                    Icon::ArrowRightLeft,
                    if moves_capped {
                        tr!("Moves were not searched: this diff has too many changed blocks")
                    } else {
                        tr!("Show Moved Code")
                    },
                    !tab.diff.hide_moves,
                ),
                (
                    DiffToggle::Inline,
                    "diff-panel-layout",
                    if inline { Icon::Rows } else { Icon::Columns },
                    if one_sided {
                        tr!("Inline view: the file exists on one side only")
                    } else if narrow {
                        tr!("Inline view: the panel is too narrow for side by side")
                    } else if inline {
                        tr!("Show Side by Side")
                    } else {
                        tr!("Show Inline")
                    },
                    false,
                ),
            ];
            if compact {
                let mut items = vec![Item::heading(display_path(file))];
                if !counter_fits {
                    items.extend(counter.clone().map(Item::heading));
                }
                if tiny && count.is_some() {
                    items.push(
                        Item::action(tr!("Previous Change"), Command::DiffChange(id, false))
                            .separated(),
                    );
                    items.push(Item::action(
                        tr!("Next Change"),
                        Command::DiffChange(id, true),
                    ));
                }
                items.extend(toggles.iter().cloned().enumerate().map(
                    |(index, (toggle, _, _, label, active))| {
                        let item =
                            Item::action(label, Command::DiffToggle(id, toggle)).checked_if(active);
                        let item = if index == 0 { item.separated() } else { item };
                        if one_sided && toggle == DiffToggle::Inline {
                            item.disabled()
                        } else {
                            item
                        }
                    },
                ));
                if tiny {
                    let item =
                        Item::action(tr!("Open File"), Command::DiffOpenFile(id)).separated();
                    items.push(if open_file_reason(id, file, model).is_some() {
                        item.disabled()
                    } else {
                        item
                    });
                }
                return toolbar.child(separator(model)).child(more_button(
                    "diff-panel-more",
                    items,
                    model,
                    cx,
                ));
            }
            let mut buttons = toggles
                .iter()
                .cloned()
                .map(|(toggle, name, icon, label, active)| {
                    tool_button(
                        name,
                        icon,
                        label,
                        active,
                        model,
                        move |model, _, cx| model.toggle_diff_setting(id, toggle, cx),
                        cx,
                    )
                })
                .collect::<Vec<_>>();
            let layout = buttons.pop();
            let layout = if one_sided {
                let (_, name, icon, label, _) = toggles[toggles.len() - 1].clone();
                Some(disabled_button(name, icon, label, model))
            } else {
                layout
            };
            toolbar
                .child(separator(model))
                .children(buttons)
                .when_some(layout, |toolbar, layout| {
                    toolbar.child(separator(model)).child(layout)
                })
        })
        .when_some(image, |toolbar, (zoom, fits)| {
            let button = if zoom > 1 || !fits {
                tool_button(
                    "diff-panel-image-size",
                    Icon::Maximize,
                    if zoom > 1 {
                        tr!("Zoom to Fit")
                    } else {
                        tr!("Actual Size")
                    },
                    tab.diff.image_zoomed,
                    model,
                    move |model, _, cx| model.toggle_diff_setting(id, DiffToggle::ImageSize, cx),
                    cx,
                )
            } else {
                disabled_button(
                    "diff-panel-image-size",
                    Icon::Maximize,
                    tr!("Actual Size: the image already fits"),
                    model,
                )
            };
            toolbar.child(separator(model)).child(button)
        })
        .when(!tiny || file.binary, |toolbar| {
            toolbar
                .child(separator(model))
                .child(open_file_button(id, file, model, cx))
        })
        .when(panel.loading() || panel.file_loading(), |toolbar| {
            toolbar.child(busy(model))
        });
    let body = if file.binary {
        binary_body(tab, panel, file, model, cx)
    } else if measured == 0.0 {
        div().flex_1().into_any_element()
    } else {
        match (&panel.file, shown) {
            (_, Some(view)) => compared(tab, panel, view, inline, model, cx),
            (FileContent::Failed(error), None) => state(
                Icon::TriangleAlert,
                tr!("This file could not be read"),
                Some(error.clone().into()),
                Some(id),
                model,
                cx,
            ),
            _ => state(
                Icon::GitCompare,
                tr!("Loading the diff…"),
                None,
                None,
                model,
                cx,
            ),
        }
    };
    let finder = find_bar(tab, panel, model, cx);
    let notice = shown
        .filter(|view| view.comparison.stopped_early() && !view.computing)
        .map(|_| stopped_early(id, model, cx));
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(toolbar)
        .children(notice)
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(body)
                .children(finder.map(|finder| {
                    div()
                        .absolute()
                        .top(model.metrics.spacing2())
                        .right(px(RULER) + model.metrics.spacing5())
                        .w(px(440.0))
                        .max_w(gpui::relative(0.9))
                        .child(finder)
                })),
        )
        .into_any_element()
}

fn find_bar(
    tab: &Tab,
    panel: &DiffPanel,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> Option<AnyElement> {
    let input = panel.find_input.as_ref()?;
    tab.diff.find.as_ref()?;
    let id = tab.id;
    let total = model.diff_matches(id).map_or(0, |found| found.len());
    let current = tab
        .diff
        .find_match
        .filter(|current| (*current as usize) < total)
        .map(|current| current as usize + 1);
    if total > 0 && current.is_none() {
        let entity = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = entity.update(cx, |model, cx| model.step_diff_find(id, false, cx));
        });
    }
    let counter = match current {
        _ if total == 0 => tr!("No results"),
        Some(current) => tr!("%lld of %lld", current, total),
        None => tr!("? of %lld", total),
    };
    let bar = super::terminal::find::find_bar(
        super::terminal::find::FindBar {
            id: "diff-find",
            label: tr!("Find in Diff"),
            input,
            counter: counter.to_string(),
            ignore_case: !tab.diff.find_case,
            whole_word: Some(tab.diff.find_word),
            regex: Some(tab.diff.find_regex),
            floating: true,
            steppable: total > 0,
            no_results: total == 0
                && tab
                    .diff
                    .find
                    .as_ref()
                    .is_some_and(|query| !query.is_empty()),
            theme: &model.theme,
            metrics: model.metrics,
        },
        move |model: &mut AppModel, previous, _, cx| model.step_diff_find(id, previous, cx),
        move |model, option, cx| model.toggle_diff_find(id, option, cx),
        move |model, _, cx| model.close_diff_find(id, cx),
        cx,
    );
    Some(
        div()
            .capture_key_down(
                cx.listener(move |model, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "enter" && event.keystroke.modifiers.shift {
                        cx.stop_propagation();
                        model.step_diff_find(id, true, cx);
                    }
                }),
            )
            .child(bar)
            .into_any_element(),
    )
}

fn byte_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes;
    let mut tenths = 0;
    let mut unit = 0;
    while value >= 1024 && unit + 1 < UNITS.len() {
        tenths = (value % 1024) * 10 / 1024;
        value /= 1024;
        unit += 1;
    }
    if unit == 0 {
        format!("{value} B")
    } else {
        format!("{value}.{tenths} {}", UNITS[unit])
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "The image and the plain binary layouts of one file"
)]
fn binary_body(
    tab: &Tab,
    panel: &DiffPanel,
    file: &GitChangedFile,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let id = tab.id;
    let m = model.metrics;
    let theme = &model.theme;
    let view = match &panel.file {
        FileContent::Binary(view)
            if view.request.new_path == file.new_path && view.request.old_path == file.old_path =>
        {
            view
        }
        FileContent::Failed(error) => {
            return state(
                Icon::TriangleAlert,
                tr!("This file could not be read"),
                Some(error.clone().into()),
                Some(id),
                model,
                cx,
            );
        }
        _ => return div().flex_1().into_any_element(),
    };
    let sides = [(tr!("Before"), &view.old), (tr!("After"), &view.new)];
    if let Some((zoom, _)) = image_zoom(view, image_room(panel, model)) {
        return div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(m.spacing5())
            .p(m.spacing5())
            .children(sides.into_iter().zip([None, view.old.as_ref()]).filter_map(
                |((label, side), before)| {
                    Some(image_pane(
                        &label,
                        side.as_ref()?,
                        before,
                        tab.diff.image_zoomed.then_some(zoom),
                        panel,
                        model,
                    ))
                },
            ))
            .into_any_element();
    }
    let old = view.old.as_ref().and_then(|side| side.size);
    let new = view.new.as_ref().and_then(|side| side.size);
    let summary = match (old, new) {
        (Some(old), Some(new)) if old == new => {
            Some(tr!("Content changed, still %@", byte_size(new)).to_string())
        }
        (Some(old), Some(new)) => Some(format!(
            "{} → {} ({})",
            byte_size(old),
            byte_size(new),
            size_delta(old, new)
        )),
        (None, Some(new)) => Some(tr!("Added, %@", byte_size(new)).to_string()),
        (Some(old), None) => Some(tr!("Deleted, %@", byte_size(old)).to_string()),
        (None, None) => None,
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(m.spacing3())
        .child(
            svg()
                .path(Icon::File.path())
                .size(m.icon_xl())
                .text_color(theme.fg_muted),
        )
        .child(
            div()
                .text_size(m.font_body())
                .text_color(theme.fg)
                .child(tr!("Binary file")),
        )
        .children(summary.map(|summary| {
            div()
                .font_family(".SystemUIFont")
                .text_size(m.font_caption())
                .text_color(theme.fg_muted)
                .child(summary)
        }))
        .when(
            file.new_path.is_some() && model.diff_file_location(id).is_some(),
            |body| {
                let entity = cx.entity().downgrade();
                body.child(muxy_ui::controls::button(
                    muxy_ui::controls::Style {
                        theme,
                        metrics: &model.metrics,
                    },
                    "diff-panel-binary-open",
                    muxy_ui::controls::Button::secondary(&tr!("Open File")),
                    move |_, _, cx| {
                        let _ = entity.update(cx, |model, cx| model.open_diff_file(id, None, cx));
                    },
                ))
            },
        )
        .into_any_element()
}

fn size_delta(old: u64, new: u64) -> String {
    if new >= old {
        format!("+{}", byte_size(new - old))
    } else {
        format!("−{}", byte_size(old - new))
    }
}

fn image_room(panel: &DiffPanel, model: &AppModel) -> gpui::Size<Pixels> {
    let area = panel.image_area.get();
    let inset = model.metrics.spacing5() * 2.0;
    gpui::size(
        (area.width - inset).max(px(1.0)),
        (area.height - inset).max(px(1.0)),
    )
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Image sides are far below f32's exact integer range"
)]
fn fit_scale(room: gpui::Size<Pixels>, (width, height): (u32, u32)) -> f32 {
    (f32::from(room.width) / width as f32).min(f32::from(room.height) / height as f32)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "Zoom factors are small positive whole numbers"
)]
fn image_zoom(
    view: &crate::model::diff_panel::BinaryView,
    room: gpui::Size<Pixels>,
) -> Option<(u32, bool)> {
    let images: Vec<_> = view
        .old
        .iter()
        .chain(&view.new)
        .filter_map(|side| side.image.as_ref())
        .collect();
    let scale = images
        .iter()
        .map(|(_, size)| fit_scale(room, *size))
        .reduce(f32::min)?;
    let still = images
        .iter()
        .all(|(image, _)| image.format() != gpui::ImageFormat::Gif);
    let zoom = if still {
        scale.floor().max(1.0) as u32
    } else {
        1
    };
    Some((zoom, scale >= 1.0))
}

fn image_caption(
    version: &crate::model::diff_panel::Version,
    before: Option<&crate::model::diff_panel::Version>,
) -> String {
    let mut caption = match (&version.image, version.size) {
        (Some((_, (width, height))), Some(size)) => {
            format!("{width} × {height} · {}", byte_size(size))
        }
        (None, Some(size)) => byte_size(size),
        _ => String::new(),
    };
    if let Some(before) = before {
        let mut changes = Vec::new();
        if let (Some((_, (old_width, old_height))), Some((_, (width, height)))) =
            (&before.image, &version.image)
            && (old_width, old_height) != (width, height)
        {
            changes.push(format!(
                "{:+} × {:+}",
                i64::from(*width) - i64::from(*old_width),
                i64::from(*height) - i64::from(*old_height)
            ));
        }
        if let (Some(old), Some(new)) = (before.size, version.size)
            && old != new
        {
            changes.push(size_delta(old, new));
        }
        if !changes.is_empty() {
            caption = format!("{caption} ({})", changes.join(", "));
        }
    }
    caption
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Image sides are far below f32's exact integer range"
)]
fn image_pane(
    label: &SharedString,
    version: &crate::model::diff_panel::Version,
    before: Option<&crate::model::diff_panel::Version>,
    zoom: Option<u32>,
    panel: &DiffPanel,
    model: &AppModel,
) -> gpui::Div {
    let m = model.metrics;
    let theme = &model.theme;
    let mut caption = image_caption(version, before);
    let room = image_room(panel, model);
    let picture = version.image.as_ref().map(|(image, (width, height))| {
        let zoomed = zoom
            .filter(|zoom| *zoom > 1)
            .and_then(|zoom| Some((zoom, version.zoomed(zoom * 2)?)));
        let (scale, source) = match zoomed {
            Some((zoom, zoomed)) => (zoom as f32, gpui::ImageSource::from(zoomed)),
            None if zoom.is_some() => (1.0, gpui::ImageSource::from(image.clone())),
            None => (
                fit_scale(room, (*width, *height)).min(1.0),
                gpui::ImageSource::from(image.clone()),
            ),
        };
        let size = gpui::size(px(*width as f32 * scale), px(*height as f32 * scale));
        let fits = size.width <= room.width && size.height <= room.height;
        (source, size, fits, scale)
    });
    if let Some((_, _, _, scale)) = &picture
        && (scale - 1.0).abs() > f32::EPSILON
    {
        caption = format!("{caption} · {}%", (scale * 100.0).round());
    }
    let fits = picture.as_ref().is_none_or(|(_, _, fits, _)| *fits);
    let measured = Rc::clone(&panel.image_area);
    let (light, dark) = (theme.bg, theme.fg.opacity(0.1));
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(m.spacing3())
        .child(
            div()
                .text_size(m.font_caption())
                .text_color(theme.fg_muted)
                .child(label.clone()),
        )
        .child(
            div()
                .id(SharedString::from(format!("diff-image-{label}")))
                .relative()
                .flex()
                .flex_1()
                .min_h_0()
                .when(fits, |frame| frame.items_center().justify_center())
                .p(m.spacing5())
                .rounded(m.radius_sm())
                .border_1()
                .border_color(theme.border)
                .overflow_scroll()
                .child(checkerboard(measured, light, dark))
                .child(match picture {
                    Some((image, size, _, _)) => div()
                        .flex_none()
                        .border_1()
                        .border_color(theme.fg.opacity(0.45))
                        .child(gpui::img(image).w(size.width).h(size.height))
                        .into_any_element(),
                    None => div()
                        .text_color(theme.fg_muted)
                        .child(tr!("Larger than 4 MiB, not shown"))
                        .into_any_element(),
                }),
        )
        .child(
            div()
                .font_family(".SystemUIFont")
                .text_size(m.font_caption())
                .text_color(theme.fg_muted)
                .child(caption),
        )
}

fn checkerboard(
    measured: Rc<std::cell::Cell<gpui::Size<Pixels>>>,
    light: Hsla,
    dark: Hsla,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            if measured.get() != bounds.size {
                measured.set(bounds.size);
                window.refresh();
            }
        },
        move |bounds, (), window, _| {
            let cell = px(8.0);
            window.paint_quad(gpui::fill(bounds, light));
            let mut y = bounds.top();
            let mut odd = false;
            while y < bounds.bottom() {
                let mut x = bounds.left() + if odd { cell } else { px(0.0) };
                while x < bounds.right() {
                    window.paint_quad(gpui::fill(
                        gpui::Bounds::new(
                            gpui::point(x, y),
                            gpui::size(cell.min(bounds.right() - x), cell.min(bounds.bottom() - y)),
                        ),
                        dark,
                    ));
                    x += cell * 2.0;
                }
                y += cell;
                odd = !odd;
            }
        },
    )
    .absolute()
    .inset_0()
}

fn stopped_early(id: TabId, model: &AppModel, cx: &mut Context<AppModel>) -> gpui::Div {
    let m = model.metrics;
    let theme = &model.theme;
    let entity = cx.entity().downgrade();
    div()
        .debug_selector(|| "diff-panel-stopped-early".into())
        .flex()
        .flex_none()
        .items_center()
        .gap(m.spacing3())
        .px(m.spacing5())
        .py(m.spacing2())
        .bg(theme.warning.opacity(0.12))
        .border_b_1()
        .border_color(theme.border)
        .text_size(m.font_footnote())
        .child(
            svg()
                .path(Icon::TriangleAlert.path())
                .size(m.icon_sm())
                .flex_none()
                .text_color(theme.warning),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(theme.fg)
                .child(tr!(
                    "This diff is large, so line pairing and moved code were approximated."
                )),
        )
        .child(
            muxy_ui::controls::button(
                muxy_ui::controls::Style {
                    theme,
                    metrics: &model.metrics,
                },
                "diff-panel-compute-anyway",
                muxy_ui::controls::Button::secondary(&tr!("Compute Exactly")),
                move |_, _, cx| {
                    let _ = entity.update(cx, |model, cx| model.compute_diff_exactly(id, None, cx));
                },
            )
            .debug_selector(|| "diff-panel-compute-anyway".into()),
        )
}

fn separator(model: &AppModel) -> gpui::Div {
    div()
        .flex_none()
        .w(px(1.0))
        .h(model.metrics.icon_lg())
        .mx(model.metrics.spacing1())
        .bg(model.theme.border)
}

fn counter_width(count: usize, m: Metrics) -> Pixels {
    let longest = tr!("%lld of %lld", count, count)
        .len()
        .max(tr!("%lld changes", count).len());
    #[allow(
        clippy::cast_precision_loss,
        reason = "A label is a few dozen characters"
    )]
    let characters = longest as f32;
    m.font_body() * 0.55 * characters
}

fn more_button(
    id: &'static str,
    items: Vec<Item>,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let label = tr!("More Actions");
    super::titlebar::with_tooltip(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(AriaRole::Button)
            .aria_label(label.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(m.control_small())
            .rounded(m.radius_sm())
            .cursor_pointer()
            .hover(|button| button.bg(model.theme.hover))
            .child(
                svg()
                    .path(Icon::Ellipsis.path())
                    .size(m.icon_md())
                    .text_color(model.theme.fg_muted),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |model, event: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    model.open_menu(items.clone(), event.position, window, cx);
                }),
            ),
        label,
        model,
    )
    .into_any_element()
}

fn open_file_reason(id: TabId, file: &GitChangedFile, model: &AppModel) -> Option<SharedString> {
    if file.new_path.is_none() {
        Some(tr!("Open File: the file was deleted on this branch"))
    } else if model.diff_file_location(id).is_none() {
        Some(tr!("Open File: the file is on another computer"))
    } else if model.default_project_app().is_none() {
        Some(tr!("Open File: no editor found"))
    } else {
        None
    }
}

fn open_file_button(
    id: TabId,
    file: &GitChangedFile,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let Some(reason) = open_file_reason(id, file, model) else {
        return tool_button(
            "diff-panel-open-file",
            Icon::ExternalLink,
            tr!("Open File"),
            false,
            model,
            move |model, _, cx| {
                let line = model.diff_reading_line(id);
                model.open_diff_file(id, line, cx);
            },
            cx,
        );
    };
    disabled_button("diff-panel-open-file", Icon::ExternalLink, reason, model)
}

fn disabled_button(
    id: &'static str,
    icon: Icon,
    reason: SharedString,
    model: &AppModel,
) -> AnyElement {
    let m = model.metrics;
    super::titlebar::with_tooltip(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(AriaRole::Button)
            .aria_label(reason.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(m.control_small())
            .child(
                svg()
                    .path(icon.path())
                    .size(m.icon_md())
                    .text_color(model.theme.fg_dim.opacity(0.5)),
            ),
        reason,
        model,
    )
    .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Old,
    New,
}

#[derive(Clone)]
struct Style {
    theme: Theme,
    metrics: Metrics,
    family: SharedString,
    size: Pixels,
    height: Pixels,
    digits: usize,
    widest: usize,
    flash: Option<u32>,
    change: Option<u32>,
    wrap: bool,
    selection: Option<DiffSelection>,
    found: Option<(Rc<[crate::model::diff_panel::find::Match]>, Option<usize>)>,
    moves: bool,
    indent: usize,
    advance: Rc<std::cell::Cell<Option<Pixels>>>,
    only: Option<Side>,
}

impl Style {
    fn char_width(&self, window: &Window) -> Pixels {
        if let Some(advance) = self.advance.get() {
            return advance;
        }
        let mut font = window.text_style().font();
        font.family = self.family.clone();
        let run = gpui::TextRun {
            len: 64,
            font,
            color: self.theme.fg,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line("0".repeat(64).into(), self.size, &[run], None);
        let advance = line.width / 64.0;
        self.advance.set(Some(advance));
        advance
    }

    fn glyphs(&self) -> Pixels {
        if self.moves {
            self.metrics.icon_sm() + self.metrics.spacing3()
        } else {
            px(0.0)
        }
    }

    fn number_width(&self, char_width: Pixels) -> Pixels {
        columns(char_width, self.digits) + self.metrics.spacing2() + self.metrics.spacing3()
    }

    fn numbers(&self, char_width: Pixels, inline: bool) -> Pixels {
        let columns = if inline && self.only.is_none() {
            2.0
        } else {
            1.0
        };
        self.glyphs() + self.number_width(char_width) * columns
    }

    fn code_gap(&self, inline: bool, old: bool) -> Pixels {
        if !inline && old {
            self.metrics.spacing3()
        } else {
            px(0.0)
        }
    }

    fn code_extent(&self, side: Pixels, inline: bool, old: bool, char_width: Pixels) -> Pixels {
        side - self.numbers(char_width, inline) - gutter(char_width) - self.code_gap(inline, old)
    }

    fn banner(&self, view: &FileView, row: Row, inline: bool) -> bool {
        let sides: &[Option<Side>] = if inline {
            &[None]
        } else {
            &[Some(Side::Old), Some(Side::New)]
        };
        self.moves
            && sides
                .iter()
                .any(|side| move_end(view, row, *side).is_some())
    }

    fn scroll_limit(&self, width: f32, ratio: f32, inline: bool, window: &Window) -> Pixels {
        let char_width = self.char_width(window);
        let visible = if inline {
            self.code_extent(px(width), true, false, char_width)
        } else {
            let left = left_width(width, ratio, window.scale_factor());
            self.code_extent(left, false, true, char_width)
                .min(self.code_extent(px(width - 1.0) - left, false, false, char_width))
        };
        (columns(char_width, self.widest) - visible).max(px(0.0))
    }
}

fn gutter(char_width: Pixels) -> Pixels {
    char_width * 3.0
}

fn columns(char_width: Pixels, count: usize) -> Pixels {
    char_width * f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

fn rows(view: &FileView, inline: bool) -> &[Row] {
    if inline {
        &view.comparison.inline
    } else {
        &view.comparison.side_by_side
    }
}

fn left_width(width: f32, ratio: f32, scale: f32) -> Pixels {
    px(((width - 1.0).max(0.0) * ratio * scale).round() / scale)
}

fn anchor(line: &Line) -> (Option<u32>, Option<u32>) {
    match line {
        Line::Row(_, row) => (row.old, row.new),
        Line::Hidden(region) => (Some(region.start), None),
    }
}

fn perf_probe(
    view: &FileView,
    list: &gpui::ListState,
    window: gpui::AnyWindowHandle,
    cx: &mut Context<AppModel>,
) {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    thread_local! {
        static STAGE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    }
    if !*ENABLED.get_or_init(|| {
        std::env::var("MUXY_DIFF_PERF").is_ok_and(|value| value == "1")
            && std::env::var_os("MUXY_DIR").is_some()
    }) {
        return;
    }
    let stage = STAGE.get();
    if stage == 0 {
        perf_mark("painted");
        STAGE.set(1);
    }
    if stage <= 1 && view.spans.is_some() {
        perf_mark("highlighted");
        STAGE.set(2);
        let list = list.clone();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| perf_scroll(list, 600, window));
        });
    }
}

fn perf_scroll(list: gpui::ListState, frames: u32, window: &mut Window) {
    if frames == 600 {
        perf_mark("scrolling");
    }
    if frames == 0 {
        perf_mark("scrolled");
        return;
    }
    perf_mark("frame");
    list.scroll_by(px(120.0));
    window.refresh();
    window.on_next_frame(move |window, _| perf_scroll(list, frames - 1, window));
}

fn perf_mark(stage: &str) {
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros();
    let _ = std::io::Write::write_fmt(
        &mut std::io::stderr(),
        format_args!("diff-perf {stage} {at}\n"),
    );
}

fn sync_list(
    panel: &DiffPanel,
    view: &FileView,
    inline: bool,
    lines: &Rc<[Line]>,
    change: Option<u32>,
) {
    let mut shown = panel.shown.borrow_mut();
    let same = shown
        .as_ref()
        .is_some_and(|shown| std::ptr::eq(shown.comparison.as_ptr(), Rc::as_ptr(&view.comparison)));
    let unchanged = same && shown.as_ref().is_some_and(|shown| shown.inline == inline);
    if !unchanged || panel.list.item_count() != lines.len() {
        let top = shown
            .as_ref()
            .and_then(|shown| shown.lines.get(panel.list.logical_scroll_top().item_ix))
            .map(anchor)
            .and_then(|(old, new)| {
                lines.iter().position(|line| {
                    let (line_old, line_new) = anchor(line);
                    (old.is_some() && line_old >= old) || (old.is_none() && line_new >= new)
                })
            })
            .or_else(|| {
                change
                    .filter(|_| shown.is_none())
                    .and_then(|change| change_start(lines, change))
                    .map(|start| start.saturating_sub(compare::CONTEXT))
            })
            .unwrap_or(0);
        panel.list.reset(lines.len());
        panel.list.scroll_to(ListOffset {
            item_ix: top,
            offset_in_item: px(0.0),
        });
    }
    *shown = Some(Shown {
        inline,
        comparison: Rc::downgrade(&view.comparison),
        lines: Rc::clone(lines),
    });
}

fn hidden_bar(
    tab: TabId,
    region: Range<u32>,
    symbols: &[String],
    entity: &gpui::WeakEntity<AppModel>,
    style: &Style,
) -> gpui::Stateful<gpui::Div> {
    let theme = &style.theme;
    let m = style.metrics;
    let start = region.start;
    let action = |name: &str, icon: Option<Icon>, label: SharedString, how: Reveal| {
        let entity = entity.clone();
        let id = format!("diff-reveal-{name}-{start}");
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id)
            .role(AriaRole::Button)
            .aria_label(label.clone())
            .flex()
            .items_center()
            .gap(m.spacing2())
            .h_full()
            .px(m.spacing3())
            .rounded(m.radius_sm())
            .cursor_pointer()
            .text_color(theme.fg_muted)
            .hover(|button| button.bg(theme.hover).text_color(theme.fg))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = entity.update(cx, |model, cx| model.reveal_diff_lines(tab, start, how, cx));
            })
            .tooltip(muxy_ui::components::tooltip(label.clone(), theme))
            .when_some(icon, |button, icon| {
                button.child(
                    svg()
                        .path(icon.path())
                        .size(m.icon_sm())
                        .text_color(theme.fg_muted),
                )
            })
            .when(icon.is_none(), |button| {
                button.text_size(m.font_caption()).child(label)
            })
    };
    let count = region.end - region.start;
    let reveal_all = entity.clone();
    div()
        .id(SharedString::from(format!("diff-hidden-{start}")))
        .flex()
        .items_center()
        .w_full()
        .h(style.height)
        .justify_center()
        .px(m.spacing3())
        .gap(m.spacing1())
        .cursor_pointer()
        .bg(theme.raised())
        .hover(|bar| bar.bg(theme.bg.blend(theme.fg.opacity(0.12))))
        .on_click(move |_, _, cx| {
            let _ = reveal_all.update(cx, |model, cx| {
                model.reveal_diff_lines(tab, start, Reveal::All, cx);
            });
        })
        .border_y_1()
        .border_color(theme.border)
        .font_family(".SystemUIFont")
        .text_size(m.font_footnote())
        .when(start > 0, |bar| {
            bar.child(action(
                "above",
                Some(Icon::ChevronUp),
                tr!("Show 20 More Lines Above"),
                Reveal::Above,
            ))
        })
        .child(action(
            "below",
            Some(Icon::ChevronDown),
            tr!("Show 20 More Lines Below"),
            Reveal::Below,
        ))
        .child(action(
            "all",
            None,
            if count == 1 {
                tr!("1 hidden line")
            } else {
                tr!("%lld hidden lines", count)
            },
            Reveal::All,
        ))
        .when(!symbols.is_empty(), |bar| {
            bar.child(
                div()
                    .min_w_0()
                    .truncate()
                    .px(m.spacing3())
                    .text_color(theme.fg_dim)
                    .child(symbols.join(" › ")),
            )
        })
}

fn code_style(
    tab: &Tab,
    panel: &DiffPanel,
    view: &FileView,
    inline: bool,
    model: &AppModel,
) -> Style {
    let comparison = &view.comparison;
    Style {
        theme: model.theme.clone(),
        metrics: model.metrics,
        family: model
            .terminal_fonts()
            .first()
            .cloned()
            .unwrap_or_else(muxy_ui::font::monospace),
        size: px(model.terminal_font_size()),
        height: px((model.terminal_font_size() * 1.4).round()),
        digits: comparison
            .old
            .len()
            .max(comparison.new.len())
            .max(1)
            .ilog10() as usize
            + 1,
        widest: view.widest,
        flash: panel.flash,
        change: tab.diff.change,
        wrap: tab.diff.wrap,
        selection: tab
            .diff
            .selection
            .filter(|selection| selection.inline == inline),
        found: model
            .diff_matches(tab.id)
            .map(|found| (found, tab.diff.find_match.map(|current| current as usize))),
        moves: !tab.diff.hide_moves && !comparison.moves.is_empty(),
        only: if comparison.old.is_empty() {
            Some(Side::New)
        } else if comparison.new.is_empty() {
            Some(Side::Old)
        } else {
            None
        },
        indent: indent_unit(if comparison.new.is_empty() {
            &comparison.old
        } else {
            &comparison.new
        }),
        advance: Rc::default(),
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "The list and its scroll wiring read together"
)]
fn compared(
    tab: &Tab,
    panel: &DiffPanel,
    view: &FileView,
    inline: bool,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let style = code_style(tab, panel, view, inline, model);
    let spacer = model.diff_find_space(tab.id);
    let finding = spacer > px(0.0);
    let lines: Rc<[Line]> = compare_lines(rows(view, inline), &panel.hidden).into();
    let lines_for_ruler = Rc::clone(&lines);
    let first = panel.shown.borrow().is_none();
    sync_list(panel, view, inline, &lines, tab.diff.change);
    if first && finding {
        let (entity, id) = (cx.entity().downgrade(), tab.id);
        cx.defer(move |cx| {
            let _ = entity.update(cx, |model, cx| model.reveal_diff_match(id, cx));
        });
    } else if first
        && let Some(start) = tab
            .diff
            .change
            .and_then(|change| change_start(&lines, change))
    {
        let (entity, list) = (cx.entity().downgrade(), panel.list.clone());
        cx.defer(move |cx| {
            list.scroll_to(ListOffset {
                item_ix: start.saturating_sub(compare::CONTEXT),
                offset_in_item: px(0.0),
            });
            let _ = entity.update(cx, |_, cx| cx.notify());
        });
    }
    perf_probe(view, &panel.list, model.window, cx);
    let beyond_last_line = panel.list.viewport_bounds().size.height / 2.0;
    let entity = cx.entity().downgrade();
    let id = tab.id;
    let ratio = tab.diff.sides_ratio.unwrap_or(0.5);
    let width = Rc::clone(&panel.width);
    let scroll_x = panel.scroll_x.get();
    let item_view = view.clone();
    let item_style = style.clone();
    let render = move |index: usize, window: &mut Window| {
        let row = match lines.get(index) {
            Some(Line::Row(row_index, row)) => (*row_index, row.to_owned()),
            Some(Line::Hidden(region)) => {
                let symbols = compare::enclosing(&item_view.comparison.old, region.start);
                return hidden_bar(id, region.clone(), &symbols, &entity, &item_style)
                    .into_any_element();
            }
            None => return div().into_any_element(),
        };
        let char_width = item_style.char_width(window);
        let half = |side| {
            half(
                &item_view,
                index,
                row,
                side,
                char_width,
                scroll_x,
                &item_style,
            )
            .when_some(
                moved_arrow(id, &item_view, row.1, side, &entity, &item_style),
                |half, arrow| half.relative().child(arrow),
            )
        };
        let banner = |side| {
            moved_banner(
                id,
                &item_view,
                row.1,
                side,
                char_width,
                &entity,
                &item_style,
            )
        };
        let left = left_width(width.get() - RULER, ratio, window.scale_factor());
        let divider = || div().flex_none().w(px(1.0)).bg(item_style.theme.border);
        let line = if inline {
            half(None).w_full()
        } else {
            div()
                .flex()
                .w_full()
                .child(half(Some(Side::Old)).flex_none().w(left))
                .child(divider())
                .child(half(Some(Side::New)).flex_1())
        };
        if !item_style.banner(&item_view, row.1, inline) {
            return line.into_any_element();
        }
        let through = row.1.change.is_some()
            && row.1.change == item_style.change
            && index
                .checked_sub(1)
                .and_then(|above| lines.get(above))
                .is_some_and(
                    |above| matches!(above, Line::Row(_, above) if above.change == row.1.change),
                );
        let current = |half: gpui::Div| {
            half.relative().when(through, |half| {
                half.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(2.0))
                        .bg(item_style.theme.accent),
                )
            })
        };
        let labelled = |side, filler: bool| {
            let label = banner(Some(side));
            current(div())
                .when(label.is_none() && filler, |half| {
                    half.bg(pattern_slash(item_style.theme.diff.hatch, 1.5, 5.0))
                })
                .children(label)
        };
        let banners = if inline {
            current(div().flex().w_full()).children(banner(None))
        } else {
            div()
                .flex()
                .w_full()
                .child(labelled(Side::Old, row.1.old.is_none()).flex_none().w(left))
                .child(divider())
                .child(labelled(Side::New, row.1.new.is_none()).flex_1())
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(banners)
            .child(line)
            .into_any_element()
    };
    let lines = list(panel.list.clone(), move |index, window, _| {
        let item = render(index, window);
        if lead(index, spacer) > px(0.0) {
            div().w_full().pt(spacer).child(item).into_any_element()
        } else {
            item
        }
    })
    .size_full()
    .pb(beyond_last_line
        + if style.wrap {
            px(0.0)
        } else {
            px(muxy_ui::scrollbar::WIDTH) + m.spacing2()
        });
    let wheel_width = Rc::clone(&panel.width);
    let hit = Hit {
        view: view.clone(),
        lines: Rc::clone(&lines_for_ruler),
        list: panel.list.clone(),
        bounds: Rc::clone(&panel.lines_bounds),
        width: Rc::clone(&panel.width),
        style: style.clone(),
        inline,
        ratio,
        scroll_x,
        spacer,
    };
    let ruler_strip = ruler(&hit, tab.diff.change, cx);
    let bars = scrollbars(&hit, panel, cx);
    let key_hit = hit.clone();
    let focus = panel.code_focus.clone();
    let down_hit = hit.clone();
    let menu_hit = hit.clone();
    let dragging = Rc::clone(&panel.dragging);
    let drag_entity = cx.entity().downgrade();
    let container = div()
        .id("diff-panel-lines")
        .debug_selector(|| "diff-panel-lines".into())
        .relative()
        .flex_1()
        .min_h_0()
        .when_some(focus.clone(), |container, focus| {
            container.track_focus(&focus)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |model, event: &gpui::MouseDownEvent, window, cx| {
                if let Some(focus) = &focus {
                    window.focus(focus);
                }
                if (event.modifiers.platform || event.click_count == 2)
                    && let Some(line) = down_hit.line_number_at(event.position, window)
                {
                    model.open_diff_file(id, Some(line), cx);
                    return;
                }
                if let Some(at) = down_hit.at(event.position, None, window) {
                    if let Some(panel) = model.diff_panels.get(&id) {
                        panel.dragging.set(true);
                    }
                    model.select_diff(id, at, event.click_count, event.modifiers.shift, cx);
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |model, event: &gpui::MouseDownEvent, window, cx| {
                let line = menu_hit.line_at(event.position);
                let copy = Item::action(tr!("Copy"), Command::DiffCopy(id));
                let open = line.map(|line| {
                    let item = Item::action(
                        tr!("Open File at This Line"),
                        Command::DiffOpenLine(id, line),
                    )
                    .separated();
                    if model.diff_file_location(id).is_some() {
                        item
                    } else {
                        item.disabled()
                    }
                });
                let items = std::iter::once(if model.diff_selection_text(id).is_some() {
                    copy
                } else {
                    copy.disabled()
                })
                .chain([Item::action(tr!("Select All"), Command::DiffSelectAll(id))])
                .chain(open)
                .collect();
                model.open_menu(items, event.position, window, cx);
                cx.stop_propagation();
            }),
        )
        .on_action(
            cx.listener(move |model, _: &muxy_ui::text_input::Copy, _, cx| {
                match model.diff_selection_text(id) {
                    Some(text) => cx.write_to_clipboard(gpui::ClipboardItem::new_string(text)),
                    None => cx.propagate(),
                }
            }),
        )
        .on_action(
            cx.listener(move |model, _: &muxy_ui::text_input::SelectAll, _, cx| {
                model.select_all_diff(id, cx);
            }),
        )
        .when(!inline, |container| {
            container.child(div().absolute().inset_0().child(super::splits::split(
                SplitOwner::DiffSides(id),
                Vec::new(),
                Axis::Horizontal,
                ratio,
                [div().into_any_element(), div().into_any_element()],
                model,
            )))
        })
        .child(lines)
        .child(
            canvas(
                {
                    let bounds = Rc::clone(&panel.lines_bounds);
                    move |area, _, _| bounds.set(area)
                },
                move |_, (), window, _| {
                    let hit = hit.clone();
                    let entity = drag_entity.clone();
                    let held = Rc::clone(&dragging);
                    window.on_mouse_event(
                        move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble
                                || !held.get()
                                || event.pressed_button != Some(MouseButton::Left)
                            {
                                return;
                            }
                            let bounds = hit.bounds.get();
                            let top = hit.list.logical_scroll_top().item_ix;
                            if event.position.y < bounds.top() {
                                hit.list.scroll_to(ListOffset {
                                    item_ix: top.saturating_sub(1),
                                    offset_in_item: px(0.0),
                                });
                            } else if event.position.y > bounds.bottom() {
                                hit.list.scroll_by(hit.style.height);
                            }
                            let side = entity
                                .upgrade()
                                .and_then(|model| model.read(cx).tab(id)?.diff.selection)
                                .map(|selection| selection.old);
                            let position = gpui::point(
                                event.position.x,
                                event
                                    .position
                                    .y
                                    .clamp(bounds.top(), bounds.bottom() - px(1.0)),
                            );
                            if let Some((_, row, column)) = hit.at(position, side, window) {
                                let _ = entity.update(cx, |model, cx| {
                                    model.drag_diff_selection(id, row, column, cx);
                                });
                            }
                        },
                    );
                    let held = Rc::clone(&dragging);
                    window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, _| held.set(false));
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(bars)
        .on_action({
            let list = panel.list.clone();
            cx.listener(move |_, _: &super::workspace::PreviousPrompt, _, cx| {
                list.scroll_to(ListOffset::default());
                cx.notify();
            })
        })
        .on_action({
            let list = panel.list.clone();
            let bottom = lines_for_ruler.len().saturating_sub(1);
            cx.listener(move |_, _: &super::workspace::NextPrompt, _, cx| {
                list.scroll_to(ListOffset {
                    item_ix: bottom,
                    offset_in_item: px(0.0),
                });
                cx.notify();
            })
        })
        .on_key_down(
            cx.listener(move |model, event: &gpui::KeyDownEvent, window, cx| {
                if model.scroll_diff_by_key(id, &event.keystroke, &key_hit, window, cx) {
                    cx.stop_propagation();
                }
            }),
        )
        .on_scroll_wheel(
            cx.listener(move |model, event: &ScrollWheelEvent, window, cx| {
                let delta = event.delta.pixel_delta(style.height).x;
                if style.wrap {
                    return;
                }
                let Some(panel) = model.diff_panels.get(&id) else {
                    return;
                };
                if delta == px(0.0) {
                    return;
                }
                let limit = style.scroll_limit(wheel_width.get() - RULER, ratio, inline, window);
                panel
                    .scroll_x
                    .set((panel.scroll_x.get() - delta).clamp(px(0.0), limit));
                model.reveal_diff_scrollbars(id, cx);
                cx.notify();
            }),
        );
    div()
        .flex()
        .flex_1()
        .min_h_0()
        .child(container)
        .child(ruler_strip)
        .into_any_element()
}

#[allow(
    clippy::too_many_lines,
    reason = "The thumbs, their hover and their drag share one canvas"
)]
fn scrollbars(hit: &Hit, panel: &DiffPanel, cx: &mut Context<AppModel>) -> AnyElement {
    let hit = hit.clone();
    let entity = cx.entity().downgrade();
    let scroll_x = Rc::clone(&panel.scroll_x);
    let held = Rc::clone(&panel.scrolling_x);
    let hovered = Rc::clone(&panel.scrollbars_hovered);
    let shown = held.get().is_some()
        || hovered.get()
        || panel
            .scrollbars_until
            .get()
            .is_some_and(|until| std::time::Instant::now() < until);
    let hover_entity = entity.clone();
    canvas(
        {
            let hit = hit.clone();
            move |area, window, _| hit.tracks(area, window)
        },
        move |area, tracks, window, _| {
            let style = &hit.style;
            let content = columns(style.char_width(window), style.widest);
            let limit = style.scroll_limit(hit.width.get() - RULER, hit.ratio, hit.inline, window);
            if style.wrap || limit <= px(0.0) {
                return;
            }
            let (hover, hover_entity) = (Rc::clone(&hovered), hover_entity.clone());
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                let inside = area.contains(&event.position);
                if phase == gpui::DispatchPhase::Capture && inside != hover.get() {
                    hover.set(inside);
                    let _ = hover_entity.update(cx, |_, cx| cx.notify());
                }
            });
            let shown_x = Rc::clone(&scroll_x);
            let thumb = move |track: &gpui::Bounds<Pixels>| {
                let width =
                    (track.size.width * (track.size.width / content).min(1.0)).max(px(24.0));
                let left = track.left() + (track.size.width - width) * (shown_x.get() / limit);
                gpui::Bounds::new(
                    gpui::point(left, track.top()),
                    gpui::size(width, track.size.height),
                )
            };
            for track in tracks.iter().filter(|_| shown) {
                if track.size.width <= px(0.0) || track.size.width >= content {
                    continue;
                }
                window.paint_quad(
                    gpui::fill(thumb(track), style.theme.fg.opacity(0.25))
                        .corner_radii(track.size.height / 2.0),
                );
            }
            let set = {
                let scroll_x = Rc::clone(&scroll_x);
                let entity = entity.clone();
                let thumb = thumb.clone();
                move |x: Pixels, track: &gpui::Bounds<Pixels>, cx: &mut gpui::App| {
                    let width = thumb(track).size.width;
                    let share =
                        (x - track.left() - width / 2.0) / (track.size.width - width).max(px(1.0));
                    scroll_x.set((limit * share).clamp(px(0.0), limit));
                    let _ = entity.update(cx, |_, cx| cx.notify());
                }
            };
            let down = set.clone();
            let down_held = Rc::clone(&held);
            let pressed = tracks;
            window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, _, cx| {
                if phase != gpui::DispatchPhase::Bubble || event.button != MouseButton::Left {
                    return;
                }
                if let Some(index) = pressed.iter().position(|track| {
                    let mut target = *track;
                    target.origin.y -= px(4.0);
                    target.size.height += px(4.0);
                    track.size.width > px(0.0) && target.contains(&event.position)
                }) {
                    cx.stop_propagation();
                    down_held.set(Some(index));
                    down(event.position.x, &pressed[index], cx);
                }
            });
            let move_held = Rc::clone(&held);
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Bubble
                    && event.pressed_button == Some(MouseButton::Left)
                    && let Some(index) = move_held.get()
                {
                    set(event.position.x, &tracks[index], cx);
                }
            });
            let up_held = Rc::clone(&held);
            window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, _| up_held.set(None));
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

impl AppModel {
    fn scroll_diff_by_key(
        &mut self,
        tab: TabId,
        keystroke: &gpui::Keystroke,
        hit: &Hit,
        window: &Window,
        cx: &mut Context<AppModel>,
    ) -> bool {
        let modifiers = keystroke.modifiers;
        if keystroke.key == "f7" && !(modifiers.control || modifiers.alt || modifiers.platform) {
            self.step_diff_change(tab, !modifiers.shift, cx);
            return true;
        }
        let list = &hit.list;
        let row = hit.style.height;
        let page = (list.viewport_bounds().size.height - row).max(row);
        let bottom = hit.lines.len().saturating_sub(1);
        let to = |item_ix| {
            list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: px(0.0),
            });
        };
        if modifiers.shift
            && let Some(selection) = self.tab(tab).and_then(|tab| tab.diff.selection)
        {
            let [row_index, column] = selection.head;
            let head = match keystroke.key.as_str() {
                "up" => [row_index.saturating_sub(1), column],
                "down" => [row_index + 1, column],
                "left" => [row_index, column.saturating_sub(1)],
                "right" => [row_index, column + 1],
                _ => return false,
            };
            self.drag_diff_selection(tab, head[0], head[1], cx);
            if let Some(index) = hit
                .lines
                .iter()
                .position(|line| matches!(line, Line::Row(row, _) if *row == head[0]))
            {
                list.scroll_to_reveal_item(index);
            }
            let rows = rows(&hit.view, hit.inline);
            if let Some(row) = rows.get(head[0] as usize) {
                let text = selection::text(&hit.view.comparison, *row, selection.old, hit.inline)
                    .unwrap_or_default();
                let at = head[1] as usize;
                let bytes = selection::bytes(text, at..at);
                self.scroll_diff_to_columns(tab, (head[0], selection.old, bytes), window, cx);
            }
            return true;
        }
        let step = hit.style.char_width(window) * 4.0;
        match (keystroke.key.as_str(), modifiers.platform) {
            ("up", false) => list.scroll_by(-row),
            ("down", false) => list.scroll_by(row),
            ("pageup", _) => list.scroll_by(-page),
            ("pagedown", _) => list.scroll_by(page),
            ("home", _) => to(0),
            ("end", _) => to(bottom),
            ("left" | "right", false) if !hit.style.wrap => {
                let Some(panel) = self.diff_panels.get(&tab) else {
                    return false;
                };
                let limit =
                    hit.style
                        .scroll_limit(hit.width.get() - RULER, hit.ratio, hit.inline, window);
                let delta = if keystroke.key == "left" { -step } else { step };
                panel
                    .scroll_x
                    .set((panel.scroll_x.get() + delta).clamp(px(0.0), limit));
                self.reveal_diff_scrollbars(tab, cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(crate) fn scroll_diff_to_columns(
        &mut self,
        tab: TabId,
        (row, old, bytes): (u32, bool, Range<usize>),
        window: &Window,
        cx: &mut Context<AppModel>,
    ) {
        let (Some(settings), Some(panel)) = (self.tab(tab), self.diff_panels.get(&tab)) else {
            return;
        };
        let FileContent::Ready(view) = &panel.file else {
            return;
        };
        let Some(inline) = panel.shown.borrow().as_ref().map(|shown| shown.inline) else {
            return;
        };
        let Some(line) = rows(view, inline).get(row as usize) else {
            return;
        };
        if settings.diff.wrap {
            return;
        }
        let style = code_style(settings, panel, view, inline, self);
        let char_width = style.char_width(window);
        let text = selection::text(&view.comparison, *line, old, inline).unwrap_or_default();
        let x = |byte: usize| {
            let shown: usize = text[..byte.min(text.len())]
                .chars()
                .map(|character| if character == '\t' { 4 } else { 1 })
                .sum();
            columns(char_width, shown)
        };
        let (start, end) = (x(bytes.start), x(bytes.end));
        let ratio = settings.diff.sides_ratio.unwrap_or(0.5);
        let width = panel.width.get() - RULER;
        let left = left_width(width, ratio, window.scale_factor());
        let side = if inline {
            px(width)
        } else if old {
            left
        } else {
            px(width - 1.0) - left
        };
        let extent = style.code_extent(side, inline, old, char_width);
        let margin = char_width * 4.0;
        let current = panel.scroll_x.get();
        let wanted = if start < current {
            start - margin
        } else if end > current + extent {
            (end - extent + margin).min(start - margin)
        } else {
            return;
        };
        let limit = style.scroll_limit(width, ratio, inline, window);
        panel.scroll_x.set(wanted.clamp(px(0.0), limit));
        self.reveal_diff_scrollbars(tab, cx);
        cx.notify();
    }

    fn reveal_diff_scrollbars(&mut self, tab: TabId, cx: &mut Context<AppModel>) {
        let Some(panel) = self.diff_panels.get(&tab) else {
            return;
        };
        let duration = muxy_ui::scrollbar::REVEAL_DURATION;
        panel
            .scrollbars_until
            .set(Some(std::time::Instant::now() + duration));
        cx.spawn(async move |model, cx| {
            cx.background_executor().timer(duration).await;
            let _ = model.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
}

#[derive(Clone)]
struct Hit {
    view: FileView,
    lines: Rc<[Line]>,
    list: gpui::ListState,
    bounds: Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    width: Rc<std::cell::Cell<f32>>,
    style: Style,
    inline: bool,
    ratio: f32,
    scroll_x: Pixels,
    spacer: Pixels,
}

impl Hit {
    fn tracks(&self, area: gpui::Bounds<Pixels>, window: &Window) -> [gpui::Bounds<Pixels>; 2] {
        let style = &self.style;
        let char_width = style.char_width(window);
        let height = px(6.0);
        let track = |left: Pixels, side: Pixels, old: bool| {
            let extent = style.code_extent(side, self.inline, old, char_width);
            let start = left + side - style.code_gap(self.inline, old) - extent;
            gpui::Bounds::new(
                gpui::point(start, area.bottom() - height - px(2.0)),
                gpui::size(extent.max(px(0.0)), height),
            )
        };
        if self.inline {
            return [
                track(area.left(), area.size.width, false),
                gpui::Bounds::default(),
            ];
        }
        let left = left_width(self.width.get() - RULER, self.ratio, window.scale_factor());
        [
            track(area.left(), left, true),
            track(
                area.left() + left + px(1.0),
                area.size.width - left - px(1.0),
                false,
            ),
        ]
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "A count of characters that fit on one wrapped line"
    )]
    fn offsets(&self, window: &Window) -> Vec<u32> {
        let style = &self.style;
        let char_width = style.char_width(window);
        let full = px(self.width.get() - RULER);
        let left = left_width(self.width.get() - RULER, self.ratio, window.scale_factor());
        let fits = |side: Pixels, old: bool| {
            (f32::from(style.code_extent(side, self.inline, old, char_width))
                / f32::from(char_width))
            .floor()
            .max(1.0) as usize
        };
        let (old_fits, new_fits) = if self.inline {
            (fits(full, false), fits(full, false))
        } else {
            (fits(left, true), fits(full - left - px(1.0), false))
        };
        let comparison = &self.view.comparison;
        let rows = |row: Row, old: bool, fits: usize| {
            let old = old || (self.inline && row.new.is_none());
            selection::text(comparison, row, old, self.inline).map_or(1, |text| {
                let length: usize = text
                    .chars()
                    .map(|character| if character == '\t' { 4 } else { 1 })
                    .sum();
                u32::try_from(length.div_ceil(fits).max(1)).unwrap_or(u32::MAX)
            })
        };
        let mut offsets = Vec::with_capacity(self.lines.len() + 1);
        let mut total = 0_u32;
        offsets.push(total);
        for line in self.lines.iter() {
            total += match line {
                Line::Row(_, row) if style.wrap && self.inline => rows(*row, false, old_fits),
                Line::Row(_, row) if style.wrap => {
                    rows(*row, true, old_fits).max(rows(*row, false, new_fits))
                }
                _ => 1,
            };
            if let Line::Row(_, row) = line {
                total += u32::from(style.banner(&self.view, *row, self.inline));
            }
            offsets.push(total);
        }
        offsets
    }

    fn item(&self, y: Pixels) -> Option<(usize, gpui::Bounds<Pixels>)> {
        let top = self.list.logical_scroll_top().item_ix;
        let mut found = None;
        for index in top..self.lines.len() {
            let Some(item) = item_bounds(&self.list, self.spacer, index) else {
                break;
            };
            found = Some((index, item));
            if y < item.bottom() {
                break;
            }
        }
        found
    }

    fn line_at(&self, position: gpui::Point<Pixels>) -> Option<u32> {
        let (index, _) = self.item(position.y)?;
        Some(compare::file_line(&self.lines, index))
    }

    fn line_number_at(&self, position: gpui::Point<Pixels>, window: &Window) -> Option<u32> {
        let bounds = self.bounds.get();
        let char_width = self.style.char_width(window);
        let numbers = self.style.numbers(char_width, self.inline);
        let left = left_width(self.width.get() - RULER, self.ratio, window.scale_factor());
        let x = position.x - bounds.left();
        let in_numbers = if self.inline {
            x < numbers
        } else {
            x < numbers || (x > left && x < left + px(1.0) + numbers)
        };
        in_numbers.then(|| self.line_at(position)).flatten()
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "A pointer position turned into a column of a line"
    )]
    fn at(
        &self,
        position: gpui::Point<Pixels>,
        side: Option<bool>,
        window: &Window,
    ) -> Option<(bool, u32, u32)> {
        let bounds = self.bounds.get();
        let (index, item) = self.item(position.y)?;
        let Line::Row(row_index, row) = self.lines[index] else {
            return None;
        };
        let style = &self.style;
        let char_width = style.char_width(window);
        let left = left_width(self.width.get() - RULER, self.ratio, window.scale_factor());
        let old = side.unwrap_or(!self.inline && position.x < bounds.left() + left);
        let (origin, extent) = if self.inline {
            (bounds.left(), bounds.size.width)
        } else if old {
            (bounds.left(), left)
        } else {
            (
                bounds.left() + left + px(1.0),
                bounds.size.width - left - px(1.0),
            )
        };
        let code = origin + style.numbers(char_width, self.inline) + gutter(char_width);
        let banner = if style.banner(&self.view, row, self.inline) {
            style.height
        } else {
            px(0.0)
        };
        if position.y < item.top() + banner {
            return None;
        }
        let along = if style.wrap {
            let per_line = (f32::from(style.code_extent(extent, self.inline, old, char_width))
                / f32::from(char_width))
            .floor()
            .max(1.0);
            let visual = (f32::from(position.y - item.top() - banner) / f32::from(style.height))
                .floor()
                .max(0.0);
            visual * per_line + f32::from(position.x - code) / f32::from(char_width)
        } else {
            f32::from(position.x - code + self.scroll_x) / f32::from(char_width)
        };
        let length = selection::line_length(&self.view.comparison, row, old, self.inline);
        let column = (along.round().max(0.0) as u32).min(length);
        Some((old, row_index, column))
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "A position on a ruler a few hundred pixels tall"
)]
fn share_total(total: usize) -> f32 {
    total.max(1) as f32
}

#[allow(
    clippy::too_many_lines,
    reason = "The ruler's marks, slider and pointer handling share one canvas"
)]
fn ruler(hit: &Hit, change: Option<u32>, cx: &mut Context<AppModel>) -> AnyElement {
    let theme = &hit.style.theme;
    let lines = &hit.lines;
    let shown_moves: &[compare::Move] = if hit.style.moves {
        &hit.view.comparison.moves
    } else {
        &[]
    };
    let mut marks: Vec<(Lane, Range<usize>)> = compare::ruler_marks(lines, shown_moves)
        .into_iter()
        .map(|(mark, span)| {
            let lane = match mark {
                compare::Mark::Removed => Lane::Removed,
                compare::Mark::Added => Lane::Added,
                compare::Mark::Moved => Lane::Moved,
            };
            (lane, span)
        })
        .collect();
    let mut first_rows = Vec::with_capacity(lines.len());
    let mut next_row = 0;
    for line in lines.iter() {
        if let Line::Row(row, _) = line {
            next_row = *row;
        }
        first_rows.push(next_row);
        next_row += 1;
    }
    let item_of = |row: u32| {
        first_rows
            .partition_point(|first| *first <= row)
            .saturating_sub(1)
    };
    if let Some((found, _)) = &hit.style.found {
        for found in found.iter() {
            let item = item_of(found.row);
            if marks
                .last()
                .is_none_or(|(lane, span)| *lane != Lane::Found || span.end < item)
            {
                marks.push((Lane::Found, item..item + 1));
            }
        }
    }
    if let Some(selection) = hit
        .style
        .selection
        .filter(|selection| selection.anchor != selection.head)
    {
        let (start, end) = selection::ordered(&selection);
        marks.push((Lane::Selection, item_of(start[0])..item_of(end[0]) + 1));
    }
    if let Some(change) = change {
        let items: Vec<usize> = (0..lines.len())
            .filter(
                |index| matches!(&lines[*index], Line::Row(_, row) if row.change == Some(change)),
            )
            .collect();
        if let (Some(first), Some(last)) = (items.first(), items.last()) {
            marks.push((Lane::Current, *first..last + 1));
        }
    }
    let viewport_rows = {
        let list = hit.list.clone();
        let row_height = hit.style.height;
        move || f32::from(list.viewport_bounds().size.height) / f32::from(row_height)
    };
    let top = hit.list.logical_scroll_top();
    let (remove, add, moved, found, chosen, current) = (
        theme.diff_remove,
        theme.diff_add,
        theme.accent,
        theme.find_current,
        theme.accent.opacity(0.6),
        theme.fg,
    );
    let ruler_bg = theme.bg;
    let (slider, outline) = (theme.fg.opacity(0.12), theme.fg.opacity(0.35));
    let bounds = Rc::new(std::cell::Cell::new(gpui::Bounds::<Pixels>::default()));
    let measured = Rc::clone(&bounds);
    let paint_hit = hit.clone();
    let paint_viewport = viewport_rows.clone();
    let scroll_hit = hit.clone();
    let scroll = move |y: Pixels, window: &Window| {
        let area = bounds.get();
        let share = f32::from(y - area.origin.y) / f32::from(area.size.height).max(1.0);
        let offsets = scroll_hit.offsets(window);
        let (item_ix, rows) = compare::ruler_scroll(&offsets, share, viewport_rows());
        let skipped = if rows > 0.0 {
            lead(item_ix, scroll_hit.spacer)
        } else {
            px(0.0)
        };
        scroll_hit.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: scroll_hit.style.height * rows + skipped,
        });
    };
    let scroll = Rc::new(scroll);
    let on_down = Rc::clone(&scroll);
    div()
        .id("diff-panel-ruler")
        .debug_selector(|| "diff-panel-ruler".into())
        .flex_none()
        .w(px(RULER))
        .h_full()
        .border_l_1()
        .border_color(theme.border)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |_, event: &gpui::MouseDownEvent, window, cx| {
                on_down(event.position.y, window);
                cx.notify();
            }),
        )
        .on_mouse_move(
            cx.listener(move |_, event: &gpui::MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    scroll(event.position.y, window);
                    cx.notify();
                }
            }),
        )
        .child(
            canvas(
                move |area, _, _| measured.set(area),
                move |area, (), window, _| {
                    let offsets = paint_hit.offsets(window);
                    let viewport = paint_viewport();
                    let height = f32::from(area.size.height);
                    let width = area.size.width;
                    let y = |rows: f32| {
                        area.origin.y + px(compare::ruler_share(&offsets, rows, viewport) * height)
                    };
                    let span_y = |span: &Range<usize>| {
                        let top = y(compare::ruler_offset(&offsets, span.start));
                        let bottom = y(compare::ruler_offset(&offsets, span.end));
                        (top, (bottom - top).max(px(2.0)))
                    };
                    for (lane, span) in &marks {
                        let (x, lane_width, color) = match lane {
                            Lane::Removed => (px(0.0), width / 2.0, remove),
                            Lane::Added => (width / 2.0, width / 2.0, add),
                            Lane::Moved => (width / 2.0 - px(1.0), px(2.0), moved),
                            Lane::Found => (px(1.0), width - px(2.0), found),
                            Lane::Selection => (width - px(3.0), px(3.0), chosen),
                            Lane::Current => (px(0.0), px(2.0), current),
                        };
                        let (top, extent) = span_y(span);
                        let found = *lane == Lane::Found;
                        let extent = if found { px(4.0) } else { extent };
                        window.paint_quad(
                            gpui::fill(
                                gpui::Bounds::new(
                                    gpui::point(area.origin.x + x, top),
                                    gpui::size(lane_width, extent),
                                ),
                                color,
                            )
                            .border_widths(px(if found { 1.0 } else { 0.0 }))
                            .border_color(ruler_bg),
                        );
                    }
                    if compare::ruler_offset(&offsets, offsets.len()) <= viewport {
                        return;
                    }
                    let rows = compare::ruler_offset(&offsets, top.item_ix)
                        + f32::from(
                            (top.offset_in_item - lead(top.item_ix, paint_hit.spacer)).max(px(0.0)),
                        ) / f32::from(paint_hit.style.height);
                    let start = y(rows);
                    let extent = (y(rows + viewport) - start).max(px(8.0));
                    window.paint_quad(
                        gpui::fill(
                            gpui::Bounds::new(
                                gpui::point(area.origin.x, start),
                                gpui::size(width, extent),
                            ),
                            slider,
                        )
                        .border_widths(px(1.0))
                        .border_color(outline),
                    );
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lane {
    Removed,
    Added,
    Moved,
    Found,
    Selection,
    Current,
}

fn move_end(view: &FileView, row: Row, side: Option<Side>) -> Option<(usize, bool)> {
    row.change?;
    let all = &view.comparison.moves;
    match (side, row.old, row.new) {
        (Some(Side::Old) | None, Some(old), None) | (Some(Side::Old), Some(old), _) => all
            .iter()
            .position(|found| view.comparison.label_line(found, true) == old)
            .map(|index| (index, true)),
        (Some(Side::New) | None, _, Some(new)) => all
            .iter()
            .position(|found| view.comparison.label_line(found, false) == new)
            .map(|index| (index, false)),
        _ => None,
    }
}

fn move_text(view: &FileView, index: usize, to_new: bool) -> SharedString {
    let moved = &view.comparison.moves[index];
    let lines = if to_new { &moved.new } else { &moved.old };
    let (first, last) = (lines.start + 1, lines.end);
    match (to_new, moved.edited) {
        (true, false) => tr!("Code moved to lines %lld–%lld", first, last),
        (true, true) => tr!("Code moved with changes to lines %lld–%lld", first, last),
        (false, false) => tr!("Code moved from lines %lld–%lld", first, last),
        (false, true) => tr!("Code moved with changes from lines %lld–%lld", first, last),
    }
}

fn moved_arrow(
    tab: TabId,
    view: &FileView,
    row: Row,
    side: Option<Side>,
    entity: &gpui::WeakEntity<AppModel>,
    style: &Style,
) -> Option<AnyElement> {
    if !style.moves {
        return None;
    }
    let (index, to_new) = move_end(view, row, side)?;
    let name = if to_new { "old" } else { "new" };
    let text = move_text(view, index, to_new);
    let entity = entity.clone();
    let theme = &style.theme;
    Some(
        div()
            .id(SharedString::from(format!("diff-move-{index}-{name}")))
            .debug_selector(move || format!("diff-move-{index}-{name}"))
            .absolute()
            .left_0()
            .top_0()
            .w(style.glyphs())
            .h(style.height)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .role(AriaRole::Button)
            .aria_label(text.clone())
            .tooltip(muxy_ui::components::tooltip(text, theme))
            .child(
                svg()
                    .path(Icon::CornerDownRight.path())
                    .size(style.metrics.icon_sm())
                    .text_color(theme.accent),
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = entity.update(cx, |model, cx| model.jump_to_move(tab, index, to_new, cx));
            })
            .into_any_element(),
    )
}

fn moved_banner(
    tab: TabId,
    view: &FileView,
    row: Row,
    side: Option<Side>,
    char_width: Pixels,
    entity: &gpui::WeakEntity<AppModel>,
    style: &Style,
) -> Option<AnyElement> {
    if !style.moves {
        return None;
    }
    let (index, to_new) = move_end(view, row, side)?;
    let name = if to_new { "old" } else { "new" };
    let entity = entity.clone();
    let theme = &style.theme;
    let m = style.metrics;
    Some(
        div()
            .id(SharedString::from(format!(
                "diff-move-label-{index}-{name}"
            )))
            .debug_selector(move || format!("diff-move-label-{index}-{name}"))
            .flex()
            .items_center()
            .gap(m.spacing2())
            .h(style.height)
            .pl(style.numbers(char_width, side.is_none()) + gutter(char_width))
            .pr(m.spacing5())
            .overflow_hidden()
            .whitespace_nowrap()
            .font_family(".SystemUIFont")
            .text_size(m.font_caption())
            .text_color(theme.fg_muted)
            .cursor_pointer()
            .hover(|label| label.text_color(theme.fg))
            .role(AriaRole::Button)
            .child(
                svg()
                    .path(Icon::ArrowRightLeft.path())
                    .size(m.icon_xs())
                    .flex_none()
                    .text_color(theme.accent),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(move_text(view, index, to_new)),
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let _ = entity.update(cx, |model, cx| model.jump_to_move(tab, index, to_new, cx));
            })
            .into_any_element(),
    )
}

fn tone(kind: Option<Side>, theme: &Theme) -> (Option<Hsla>, Hsla, &'static str, Hsla) {
    match kind {
        Some(Side::Old) => (
            Some(theme.diff.removed_line),
            theme.diff.removed_word,
            "−",
            theme.diff.removed,
        ),
        Some(Side::New) => (
            Some(theme.diff.added_line),
            theme.diff.added_word,
            "+",
            theme.diff.added,
        ),
        None => (None, theme.hover, "", theme.fg_dim),
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "One side of one row, from colours to columns"
)]
fn half(
    view: &FileView,
    index: usize,
    (row_index, row): (u32, Row),
    side: Option<Side>,
    char_width: Pixels,
    scroll_x: Pixels,
    style: &Style,
) -> gpui::Div {
    let theme = &style.theme;
    let m = style.metrics;
    let comparison = &view.comparison;
    let (old, new) = match side {
        Some(Side::Old) => (row.old, None),
        Some(Side::New) => (None, row.new),
        None => (row.old, row.new),
    };
    let kind = row.change.and(match (old, new) {
        (Some(_), None) => Some(Side::Old),
        (None, Some(_)) => Some(Side::New),
        _ => None,
    });
    let (background, strong, mark, mark_color) = tone(kind, theme);
    let current = row.change.is_some() && row.change == style.change;
    let background = if row.change.is_some() && row.change == style.flash {
        Some(theme.accent.opacity(0.25))
    } else {
        background
    };
    let number_width = style.number_width(char_width);
    let number = |column: Side, line: Option<u32>| {
        div()
            .flex_none()
            .w(number_width)
            .pl(m.spacing3())
            .pr(m.spacing2())
            .flex()
            .justify_end()
            .text_color(if current { theme.fg } else { theme.fg_dim })
            .when_some(line, |cell, line| {
                let name = if column == Side::Old { "old" } else { "new" };
                let layout = if side.is_some() { "side" } else { "inline" };
                cell.debug_selector(move || format!("diff-{layout}-row-{index}-{name}"))
                    .child((line + 1).to_string())
            })
    };
    let text = old
        .map(|line| (Side::Old, line))
        .or(new.map(|line| (Side::New, line)));
    let row_number = index;
    let code = text.map(|(source, line)| {
        let (lines, marks) = match source {
            Side::Old => (&comparison.old, &comparison.old_marks),
            Side::New => (&comparison.new, &comparison.new_marks),
        };
        let spans = view.spans.as_ref().map(|spans| &spans[source as usize]);
        let index = line as usize;
        let marks: &[Range<usize>] = if kind.is_some() { &marks[index] } else { &[] };
        let background = |color: Hsla| HighlightStyle {
            background_color: Some(color),
            ..HighlightStyle::default()
        };
        let selected = style
            .selection
            .filter(|selection| side.is_none() || selection.old == (source == Side::Old))
            .and_then(|selection| selection::columns(&selection, row_index));
        let past_end = selected
            .as_ref()
            .is_some_and(|columns| columns.end == usize::MAX);
        let mut overlays: Vec<(Range<usize>, HighlightStyle)> = selected
            .map(|columns| {
                (
                    selection::bytes(&lines[index], columns),
                    background(theme.accent.opacity(0.35)),
                )
            })
            .into_iter()
            .collect();
        let mut outlines = Vec::new();
        if let Some((found, current)) = &style.found {
            let first = found.partition_point(|found| found.row < row_index);
            for (number, found) in found[first..]
                .iter()
                .enumerate()
                .take_while(|(_, found)| found.row == row_index)
            {
                if side.is_none() || found.both || found.old == (source == Side::Old) {
                    let chosen = *current == Some(first + number);
                    let (fill, text) = if chosen {
                        (theme.find_current, theme.find_current_text)
                    } else {
                        (theme.find_match, theme.find_match_text)
                    };
                    let highlight = HighlightStyle {
                        color: Some(text),
                        ..background(fill)
                    };
                    overlays.push((found.range.clone(), highlight));
                    if chosen || kind.is_some() || fill.a == 0.0 {
                        outlines.push(found.range.clone());
                    }
                }
            }
        }
        styled_line(
            &lines[index],
            marks,
            spans.and_then(|spans| spans.get(index)),
            overlays,
            (outlines, past_end),
            strong,
            style,
            char_width,
            &format!("diff-row-{row_number}-{}", side_name(side)),
        )
    });
    let base = div()
        .debug_selector(move || format!("diff-half-{index}-{}", side_name(side)))
        .relative()
        .flex()
        .min_w_0()
        .min_h(style.height)
        .overflow_hidden()
        .font_family(style.family.clone())
        .line_height(style.height)
        .text_size(style.size)
        .when(!style.wrap, Styled::whitespace_nowrap)
        .when_some(background, Styled::bg)
        .when(current, |half| {
            half.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(2.0))
                    .bg(theme.accent),
            )
        });
    if text.is_none() {
        return base.bg(pattern_slash(theme.diff.hatch, 1.5, 5.0));
    }
    let columns = match side {
        Some(Side::Old) => vec![(Side::Old, old)],
        Some(Side::New) => vec![(Side::New, new)],
        None => match style.only {
            Some(Side::Old) => vec![(Side::Old, old)],
            Some(Side::New) => vec![(Side::New, new)],
            None => vec![(Side::Old, old), (Side::New, new)],
        },
    };
    base.child(div().flex_none().w(style.glyphs()))
        .children(
            columns
                .into_iter()
                .map(|(column, line)| number(column, line)),
        )
        .child(
            div()
                .flex_none()
                .w(gutter(char_width))
                .flex()
                .justify_center()
                .text_color(mark_color)
                .child(mark),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .mr(style.code_gap(side.is_none(), side == Some(Side::Old)))
                .overflow_hidden()
                .child(
                    div()
                        .debug_selector(move || {
                            format!("diff-row-{index}-{}-code", side_name(side))
                        })
                        .when(style.wrap, Styled::w_full)
                        .when(!style.wrap, |code| code.flex().ml(-scroll_x))
                        .children(code),
                )
                .relative()
                .when(scroll_x > px(0.0) && !style.wrap, |code| {
                    code.child(edge_fade(background.unwrap_or(theme.bg), true))
                })
                .when(side == Some(Side::Old) && !style.wrap, |code| {
                    code.child(edge_fade(background.unwrap_or(theme.bg), false))
                }),
        )
}

fn edge_fade(edge: Hsla, left: bool) -> gpui::Div {
    let (from, to) = if left {
        (
            gpui::linear_color_stop(edge, 0.34),
            gpui::linear_color_stop(edge.opacity(0.0), 1.0),
        )
    } else {
        (
            gpui::linear_color_stop(edge.opacity(0.0), 0.0),
            gpui::linear_color_stop(edge, 0.66),
        )
    };
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(3.0))
        .map(|fade| if left { fade.left_0() } else { fade.right_0() })
        .bg(gpui::linear_gradient(90.0, from, to))
}

fn side_name(side: Option<Side>) -> &'static str {
    match side {
        Some(Side::Old) => "old",
        Some(Side::New) => "new",
        None => "inline",
    }
}

fn role_color(role: Role, theme: &Theme) -> Hsla {
    let syntax = &theme.syntax;
    match role {
        Role::Comment => syntax.comment,
        Role::String => syntax.string,
        Role::Constant => syntax.constant,
        Role::Keyword => syntax.keyword,
        Role::Function | Role::Markup => syntax.function,
        Role::Type => syntax.type_name,
        Role::Tag => syntax.tag,
        Role::Attribute => syntax.attribute,
        Role::Variable => syntax.variable,
        Role::Plain => theme.fg,
    }
}

fn indent_unit(lines: &[String]) -> usize {
    lines
        .iter()
        .map(|line| line.len() - line.trim_start_matches(' ').len())
        .filter(|spaces| *spaces > 0)
        .min()
        .map_or(4, |spaces| spaces.clamp(2, 8))
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Each layer of one line's highlighting"
)]
fn styled_line(
    text: &str,
    marks: &[Range<usize>],
    spans: Option<&Spans>,
    overlays: Vec<(Range<usize>, HighlightStyle)>,
    (outlines, past_end): (Vec<Range<usize>>, bool),
    strong: Hsla,
    style: &Style,
    char_width: Pixels,
    key: &str,
) -> AnyElement {
    let theme = &style.theme;
    let leading: usize = text
        .chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum();
    let levels = if text.trim().is_empty() {
        0
    } else {
        leading / style.indent
    };
    let shift = |range: &Range<usize>| {
        let tabs = |offset: usize| text[..offset.min(text.len())].matches('\t').count() * 3;
        range.start + tabs(range.start)..range.end + tabs(range.end)
    };
    let layers: Vec<(Range<usize>, HighlightStyle)> = spans
        .into_iter()
        .flatten()
        .map(|(range, role)| {
            (
                range.clone(),
                HighlightStyle::color(role_color(*role, theme)),
            )
        })
        .chain(marks.iter().map(|range| {
            (
                range.clone(),
                HighlightStyle {
                    background_color: Some(strong),
                    ..HighlightStyle::default()
                },
            )
        }))
        .chain(overlays)
        .map(|(range, style)| (shift(&range), style))
        .collect();
    let mut edges: Vec<usize> = layers
        .iter()
        .flat_map(|(range, _)| [range.start, range.end])
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let highlights: Vec<(Range<usize>, HighlightStyle)> = edges
        .windows(2)
        .filter_map(|edge| {
            let piece = edge[0]..edge[1];
            layers
                .iter()
                .filter(|(range, _)| range.start <= piece.start && piece.end <= range.end)
                .map(|(_, style)| *style)
                .reduce(HighlightStyle::highlight)
                .map(|style| (piece, style))
        })
        .collect();
    let at = |byte: usize| {
        let columns: usize = text[..byte.min(text.len())]
            .chars()
            .map(|character| if character == '\t' { 4 } else { 1 })
            .sum();
        char_width * u16::try_from(columns).map_or(f32::MAX, f32::from)
    };
    let text_key = format!("{key}-text");
    div()
        .debug_selector(move || text_key)
        .relative()
        .when(!style.wrap, Styled::flex_none)
        .text_color(theme.fg)
        .children((0..levels).map(|level| {
            let key = format!("{key}-guide-{level}");
            div()
                .debug_selector(move || key)
                .absolute()
                .top_0()
                .bottom_0()
                .left(char_width * u16::try_from(level * style.indent).map_or(f32::MAX, f32::from))
                .w(px(1.0))
                .bg(theme.fg.opacity(0.14))
        }))
        .child(StyledText::new(text.replace('\t', "    ")).with_highlights(highlights))
        .when(past_end && !style.wrap, |line| {
            line.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(at(text.len()))
                    .w(char_width / 2.0)
                    .bg(theme.accent.opacity(0.35)),
            )
        })
        .children(outlines.into_iter().filter(|_| !style.wrap).map(|range| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(at(range.start))
                .w(at(range.end) - at(range.start))
                .border_1()
                .border_color(theme.find_border)
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::diff_panel::Comparison;
    use muxy_protocol::{GitFileVersionsRequest, ServerPath};
    use muxy_ui::theme::ColorScheme;

    #[test]
    fn code_rows_are_drawn_in_the_terminal_font() {
        let style = Style {
            theme: Theme::from_scheme(&ColorScheme::default()),
            metrics: Metrics::new(1.0),
            family: "Terminal Mono".into(),
            size: px(13.0),
            height: px(18.0),
            digits: 1,
            widest: 10,
            flash: None,
            change: None,
            wrap: false,
            selection: None,
            found: None,
            moves: true,
            indent: 4,
            advance: Rc::default(),
            only: None,
        };
        let view = FileView {
            request: GitFileVersionsRequest {
                directory: ServerPath(Vec::new()),
                base: None,
                tree: String::new(),
                old_path: None,
                new_path: None,
            },
            comparison: Rc::new(Comparison::new("a\nb\n", "a\nc\n", true)),
            spans: None,
            widest: 10,
            computing: false,
        };
        for (index, row) in view.comparison.side_by_side.iter().enumerate() {
            for side in [Some(Side::Old), Some(Side::New), None] {
                let mut cell = half(&view, index, (0, *row), side, px(8.0), px(0.0), &style);
                let text = cell.style().text.clone().unwrap_or_default();
                assert_eq!(text.font_family, Some("Terminal Mono".into()));
                assert_eq!(text.font_size, Some(px(13.0).into()));
            }
        }
    }
}
