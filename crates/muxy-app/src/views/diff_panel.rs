use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, HighlightStyle, Hsla, InteractiveElement, IntoElement,
    ListHorizontalSizingBehavior, MouseButton, ParentElement, Pixels, Role as AriaRole,
    SharedString, StatefulInteractiveElement, Styled, StyledText, UniformListScrollHandle, Window,
    canvas, div, font, pattern_slash, px, svg, uniform_list,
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
    DiffContent, DiffPanel, FileContent, FileView, Role, Row, Spans, display_path, selected,
};

const INLINE_BELOW: f32 = 640.0;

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
        Some(DiffPanel {
            content: DiffContent::NotRepository,
            ..
        }) => message(tr!("This folder is not in a Git repository"), model),
        Some(DiffPanel {
            content: DiffContent::Failed(error),
            ..
        }) => failure(error.clone().into(), model),
        _ => message(tr!("Loading the diff…"), model),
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

fn message(text: SharedString, model: &AppModel) -> AnyElement {
    let m = model.metrics;
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .p(m.spacing7())
        .text_color(model.theme.fg_muted)
        .text_size(m.font_body())
        .child(div().max_w(px(420.0)).text_center().child(text))
        .into_any_element()
}

fn failure(text: SharedString, model: &AppModel) -> AnyElement {
    let m = model.metrics;
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(m.spacing3())
        .p(m.spacing7())
        .text_size(m.font_body())
        .child(
            svg()
                .path(Icon::TriangleAlert.path())
                .size(m.icon_md())
                .flex_none()
                .text_color(model.theme.danger),
        )
        .child(
            div()
                .max_w(px(420.0))
                .text_color(model.theme.fg_muted)
                .child(text),
        )
        .into_any_element()
}

fn bar(model: &AppModel) -> gpui::Div {
    let m = model.metrics;
    div()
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
    let heading = match &changes.target {
        Some(target) => tr!("%@ against %@", &branch, target),
        None => tr!("No develop, main or master branch to compare with"),
    };
    let worktrees = (changes.worktrees.len() > 1 || panel.pinned.is_some())
        .then(|| worktree_picker(id, panel, changes, model, cx));
    let header = bar(model)
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg)
                .child(heading),
        )
        .when(changes.target.is_some(), |header| {
            header
                .child(div().flex_none().text_color(theme.fg_muted).child(
                    if changes.files.len() == 1 {
                        tr!("1 file")
                    } else {
                        tr!("%lld files", changes.files.len())
                    },
                ))
                .child(counts(added, removed, theme))
        })
        .child(div().flex_1())
        .children(worktrees);
    let body = match &changes.target {
        None => div().flex_1().into_any_element(),
        Some(target) if changes.files.is_empty() => message(
            tr!("%@ has no changes compared to %@", &branch, target),
            model,
        ),
        Some(_) => match selected(changes, &tab.diff) {
            Some(file) => file_body(tab, panel, changes, file, model, cx),
            None => div().flex_1().into_any_element(),
        },
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(header)
        .child(body)
        .into_any_element()
}

fn counts(added: u64, removed: u64, theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .gap(px(6.0))
        .child(div().text_color(theme.diff_add).child(format!("+{added}")))
        .child(
            div()
                .text_color(theme.diff_remove)
                .child(format!("−{removed}")),
        )
}

fn worktree_picker(
    tab: TabId,
    panel: &DiffPanel,
    changes: &GitBranchChanges,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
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
        .child(if panel.pinned.is_some() {
            tr!("Pinned worktree")
        } else {
            tr!("Worktrees")
        })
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
        GitChangeStatus::Added | GitChangeStatus::Untracked => theme.diff_add,
        GitChangeStatus::Deleted => theme.diff_remove,
        GitChangeStatus::Renamed => theme.diff_hunk,
        _ => theme.warning,
    }
}

fn file_label(file: &GitChangedFile) -> String {
    match (&file.old_path, &file.new_path) {
        (Some(old), Some(new)) if old != new => format!(
            "{} → {}",
            String::from_utf8_lossy(&old.0),
            String::from_utf8_lossy(&new.0)
        ),
        _ => display_path(file),
    }
}

fn file_picker(
    tab: TabId,
    changes: &GitBranchChanges,
    file: &GitChangedFile,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    let items: Vec<Item> = changes
        .files
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let counts = if entry.binary {
                String::new()
            } else {
                format!("  +{} −{}", entry.added, entry.removed)
            };
            Item::action(
                format!(
                    "{}  {}{counts}",
                    status_letter(entry.status),
                    file_label(entry)
                ),
                Command::DiffFile(tab, index),
            )
            .checked_if(std::ptr::eq(entry, file))
        })
        .collect();
    div()
        .id("diff-panel-file")
        .debug_selector(|| "diff-panel-file".into())
        .flex()
        .min_w_0()
        .items_center()
        .gap(m.spacing3())
        .h(m.control_small())
        .px(m.spacing3())
        .ml(-m.spacing3())
        .rounded(m.radius_sm())
        .cursor_pointer()
        .hover(|button| button.bg(theme.hover))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(status_color(file.status, theme))
                .child(status_letter(file.status)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(theme.fg)
                .child(file_label(file)),
        )
        .child(
            svg()
                .path(Icon::ChevronDown.path())
                .size(m.icon_xs())
                .flex_none()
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

fn file_body(
    tab: &Tab,
    panel: &DiffPanel,
    changes: &GitBranchChanges,
    file: &GitChangedFile,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let id = tab.id;
    let measured = panel.width.get();
    let narrow = measured > 0.0 && measured < INLINE_BELOW;
    let inline = tab.diff.inline || narrow;
    let shown = match &panel.file {
        FileContent::Ready(view)
            if view.request.new_path == file.new_path && view.request.old_path == file.old_path =>
        {
            Some(view)
        }
        _ => None,
    };
    let toolbar = bar(model)
        .child(file_picker(id, changes, file, model, cx))
        .child(div().flex_1())
        .when(!file.binary, |toolbar| {
            toolbar.child(counts(file.added, file.removed, &model.theme))
        })
        .child(tool_button(
            "diff-panel-layout",
            if inline { Icon::Rows } else { Icon::Columns },
            if narrow {
                tr!("Inline view: the panel is too narrow for side by side")
            } else if inline {
                tr!("Show Side by Side")
            } else {
                tr!("Show Inline")
            },
            false,
            model,
            move |model, _, cx| {
                model.edit_diff_settings(id, |settings| settings.inline = !settings.inline, cx);
            },
            cx,
        ));
    let body = if file.binary {
        message(
            if file.image {
                tr!("This image changed. Images are not compared here yet.")
            } else {
                tr!("This is a binary file, so its changes are not shown.")
            },
            model,
        )
    } else if measured == 0.0 {
        div().flex_1().into_any_element()
    } else {
        match (&panel.file, shown) {
            (_, Some(view)) => compared(tab, view, &panel.scroll, inline, model),
            (FileContent::Failed(error), None) => failure(error.clone().into(), model),
            _ => div().flex_1().into_any_element(),
        }
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(toolbar)
        .child(body)
        .into_any_element()
}

#[derive(Clone, Copy)]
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
}

impl Style {
    fn char_width(&self, window: &Window) -> Pixels {
        let text = window.text_system();
        text.ch_width(text.resolve_font(&font(self.family.clone())), self.size)
            .unwrap_or(self.size * 0.6)
    }
}

fn compared(
    tab: &Tab,
    view: &FileView,
    scroll: &UniformListScrollHandle,
    inline: bool,
    model: &AppModel,
) -> AnyElement {
    let m = model.metrics;
    let style = Style {
        theme: model.theme.clone(),
        metrics: m,
        family: model
            .terminal_fonts()
            .first()
            .cloned()
            .unwrap_or_else(muxy_ui::font::monospace),
        size: m.font_body(),
        height: m.line_height_field(),
    };
    let comparison = &view.comparison;
    let digits = comparison
        .old
        .len()
        .max(comparison.new.len())
        .max(1)
        .ilog10() as usize
        + 1;
    if inline {
        return list(
            "diff-panel-inline",
            view,
            &comparison.inline,
            None,
            digits,
            style,
            scroll,
        );
    }
    let left = list(
        "diff-panel-old",
        view,
        &comparison.side_by_side,
        Some(Side::Old),
        digits,
        style.clone(),
        scroll,
    );
    let right = list(
        "diff-panel-new",
        view,
        &comparison.side_by_side,
        Some(Side::New),
        digits,
        style,
        scroll,
    );
    div()
        .flex_1()
        .min_h_0()
        .child(super::splits::split(
            SplitOwner::DiffSides(tab.id),
            Vec::new(),
            Axis::Horizontal,
            tab.diff.sides_ratio.unwrap_or(0.5),
            [left, right],
            model,
        ))
        .into_any_element()
}

fn list(
    id: &'static str,
    view: &FileView,
    rows: &[Row],
    side: Option<Side>,
    digits: usize,
    style: Style,
    scroll: &UniformListScrollHandle,
) -> AnyElement {
    let view = view.clone();
    let count = rows.len();
    let inline = side.is_none();
    let family = style.family.clone();
    uniform_list(id, count, move |range, window, _| {
        let char_width = style.char_width(window);
        let rows = if inline {
            &view.comparison.inline
        } else {
            &view.comparison.side_by_side
        };
        range
            .filter_map(|index| rows.get(index).copied())
            .map(|row| render_row(&view, row, side, digits, char_width, &style))
            .collect::<Vec<_>>()
    })
    .track_scroll(scroll.clone())
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .with_width_from_item(Some(0))
    .flex_1()
    .size_full()
    .font_family(family)
    .into_any_element()
}

fn render_row(
    view: &FileView,
    row: Row,
    side: Option<Side>,
    digits: usize,
    char_width: Pixels,
    style: &Style,
) -> AnyElement {
    let theme = &style.theme;
    let m = style.metrics;
    let comparison = &view.comparison;
    let columns = |count: usize| char_width * f32::from(u16::try_from(count).unwrap_or(u16::MAX));
    let number_width = columns(digits) + m.spacing5() * 2.0;
    let gutter = char_width * 2.0 + m.spacing2();
    let numbers = if side.is_some() { 1.0 } else { 2.0 };
    let content_width = number_width * numbers + gutter + columns(view.widest) + m.spacing7();
    let (old, new) = match side {
        Some(Side::Old) => (row.old, None),
        Some(Side::New) => (None, row.new),
        None => (row.old, row.new),
    };
    let changed = row.change.is_some();
    let kind = match (old, new, side) {
        (Some(_), None, None | Some(Side::Old)) if changed => Some(Side::Old),
        (None, Some(_), None | Some(Side::New)) if changed => Some(Side::New),
        _ => None,
    };
    let filler = old.is_none() && new.is_none();
    let (background, strong, mark, mark_color) = match kind {
        Some(Side::Old) => (
            Some(theme.diff_remove.opacity(0.13)),
            theme.diff_remove.opacity(0.32),
            "−",
            theme.diff_remove,
        ),
        Some(Side::New) => (
            Some(theme.diff_add.opacity(0.13)),
            theme.diff_add.opacity(0.32),
            "+",
            theme.diff_add,
        ),
        None => (None, theme.hover, "", theme.fg_dim),
    };
    let number = |line: Option<u32>| {
        div()
            .flex_none()
            .w(number_width)
            .px(m.spacing5())
            .flex()
            .justify_end()
            .text_color(theme.fg_dim)
            .children(line.map(|line| (line + 1).to_string()))
    };
    let text = match (kind, old, new) {
        (Some(Side::Old) | None, Some(line), _) => Some((Side::Old, line)),
        (_, _, Some(line)) => Some((Side::New, line)),
        _ => None,
    };
    let code = text.map(|(source, line)| {
        let (lines, marks) = match source {
            Side::Old => (&comparison.old, &comparison.old_marks),
            Side::New => (&comparison.new, &comparison.new_marks),
        };
        let spans = view.spans.as_ref().map(|spans| &spans[source as usize]);
        let index = line as usize;
        let marks: &[Range<usize>] = if kind.is_some() { &marks[index] } else { &[] };
        styled_line(
            &lines[index],
            marks,
            spans.and_then(|spans| spans.get(index)),
            strong,
            theme,
        )
    });
    div()
        .flex()
        .flex_none()
        .h(style.height)
        .min_w(content_width)
        .w_full()
        .items_center()
        .text_size(style.size)
        .whitespace_nowrap()
        .when_some(background, Styled::bg)
        .when(filler, |line| {
            line.bg(pattern_slash(theme.fg.opacity(0.12), 1.5, 5.0))
        })
        .when(!filler, |line| {
            line.child(number(if side.is_none() { old } else { old.or(new) }))
                .when(side.is_none(), |line| line.child(number(new)))
                .child(
                    div()
                        .flex_none()
                        .w(gutter)
                        .flex()
                        .justify_center()
                        .text_color(mark_color)
                        .child(mark),
                )
                .children(code)
        })
        .into_any_element()
}

fn role_color(role: Role, theme: &Theme) -> Hsla {
    let syntax = &theme.syntax;
    match role {
        Role::Comment => syntax.comment,
        Role::String => syntax.string,
        Role::Constant => syntax.constant,
        Role::Keyword => syntax.keyword,
        Role::Function => syntax.function,
        Role::Type => syntax.type_name,
        Role::Tag => syntax.tag,
        Role::Attribute => syntax.attribute,
    }
}

fn styled_line(
    text: &str,
    marks: &[Range<usize>],
    spans: Option<&Spans>,
    strong: Hsla,
    theme: &Theme,
) -> AnyElement {
    let shift = |range: &Range<usize>| {
        let tabs = |offset: usize| text[..offset.min(text.len())].matches('\t').count() * 3;
        range.start + tabs(range.start)..range.end + tabs(range.end)
    };
    let colors = spans.into_iter().flatten().map(|(range, role)| {
        (
            shift(range),
            HighlightStyle {
                color: Some(role_color(*role, theme)),
                ..HighlightStyle::default()
            },
        )
    });
    let backgrounds = marks.iter().map(|range| {
        (
            shift(range),
            HighlightStyle {
                background_color: Some(strong),
                ..HighlightStyle::default()
            },
        )
    });
    let highlights: Vec<_> = gpui::combine_highlights(colors, backgrounds).collect();
    div()
        .flex_none()
        .text_color(theme.fg)
        .child(StyledText::new(text.replace('\t', "    ")).with_highlights(highlights))
        .into_any_element()
}
