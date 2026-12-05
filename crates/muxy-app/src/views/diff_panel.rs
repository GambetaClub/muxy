use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ListHorizontalSizingBehavior,
    ParentElement, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, div, relative, uniform_list,
};
use muxy_app_core::{Tab, TabId};
use muxy_ui::theme::{Metrics, Theme};
use muxy_ui::tr;

use crate::model::AppModel;
use crate::model::diff_panel::{DiffContent, DiffPanel, DiffView, RowKind};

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
                content: DiffContent::Ready(view),
                ..
            },
        ) => ready(tab.id, panel, view, model, cx),
        Some(DiffPanel {
            content: DiffContent::NotRepository,
            ..
        }) => message(tr!("Not a Git repository"), model),
        Some(DiffPanel {
            content: DiffContent::Failed(error),
            ..
        }) => message(error.clone().into(), model),
        _ => message(tr!("Loading the diff…"), model),
    };
    div()
        .flex()
        .size_full()
        .child(div().flex_1().min_w_0().h_full().child(content))
        .child(
            div()
                .debug_selector(|| "diff-panel".into())
                .flex()
                .flex_col()
                .flex_none()
                .w(relative(0.4))
                .min_w(m.scaled(260.0))
                .h_full()
                .overflow_hidden()
                .border_l_1()
                .border_color(theme.border)
                .bg(theme.bg)
                .text_size(m.font_footnote())
                .child(body),
        )
        .into_any_element()
}

fn message(text: SharedString, model: &AppModel) -> AnyElement {
    let m = model.metrics;
    div()
        .p(m.spacing5())
        .text_color(model.theme.fg_muted)
        .truncate()
        .child(text)
        .into_any_element()
}

fn ready(
    tab: TabId,
    panel: &DiffPanel,
    view: &Rc<DiffView>,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    let branch: SharedString = view
        .branch
        .clone()
        .unwrap_or_else(|| tr!("Detached HEAD").to_string())
        .into();
    let heading = match &view.target {
        Some(target) => tr!("%@ against %@", &branch, target),
        None => tr!("No develop, main or master branch to compare with"),
    };
    let header = div()
        .flex()
        .flex_col()
        .gap(m.spacing1())
        .px(m.spacing5())
        .py(m.spacing4())
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg)
                .child(heading),
        )
        .when(view.target.is_some(), |header| {
            header.child(
                div()
                    .flex()
                    .gap(m.spacing3())
                    .text_color(theme.fg_muted)
                    .child(tr!("%lld files", view.files.len()))
                    .child(
                        div()
                            .text_color(theme.diff_add)
                            .child(format!("+{}", view.added)),
                    )
                    .child(
                        div()
                            .text_color(theme.diff_remove)
                            .child(format!("−{}", view.removed)),
                    ),
            )
        })
        .when_some(panel.pinned.as_ref(), |header, _| {
            header.child(
                div()
                    .id("diff-panel-follow")
                    .text_color(theme.accent)
                    .cursor_pointer()
                    .child(tr!("Follow the terminal's folder"))
                    .on_click(cx.listener(move |model, _, _, cx| {
                        model.pin_diff_panel(tab, None, cx);
                    })),
            )
        });
    let worktrees = (view.worktrees.len() > 1).then(|| worktree_list(tab, view, model, cx));
    let body = match &view.target {
        Some(target) if view.files.is_empty() => message(
            tr!("%@ has no changes compared to %@", &branch, target),
            model,
        ),
        Some(_) => rows(view, &panel.scroll, theme, m),
        None => div().into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(header)
        .children(worktrees)
        .child(body)
        .into_any_element()
}

fn worktree_list(
    tab: TabId,
    view: &DiffView,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> gpui::Div {
    let m = model.metrics;
    let theme = &model.theme;
    div()
        .flex()
        .flex_col()
        .py(m.spacing2())
        .border_b_1()
        .border_color(theme.border)
        .children(view.worktrees.iter().enumerate().map(|(index, worktree)| {
            let current = worktree.directory == view.worktree;
            let directory = worktree.directory.clone();
            div()
                .id(("diff-panel-worktree", index))
                .flex()
                .gap(m.spacing3())
                .px(m.spacing5())
                .cursor_pointer()
                .hover(|row| row.bg(theme.hover))
                .when(current, |row| row.bg(theme.accent_soft))
                .child(
                    div()
                        .flex_none()
                        .text_color(if current { theme.accent } else { theme.fg })
                        .child(
                            worktree
                                .branch
                                .clone()
                                .unwrap_or_else(|| tr!("Detached HEAD").to_string()),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.fg_dim)
                        .child(String::from_utf8_lossy(&worktree.directory.0).into_owned()),
                )
                .on_click(cx.listener(move |model, _, _, cx| {
                    model.pin_diff_panel(tab, Some(directory.clone()), cx);
                }))
        }))
}

fn rows(
    view: &Rc<DiffView>,
    scroll: &UniformListScrollHandle,
    theme: &Theme,
    m: Metrics,
) -> AnyElement {
    let list = Rc::clone(view);
    let theme = theme.clone();
    let jump = scroll.clone();
    uniform_list("diff-panel-rows", view.rows.len(), move |range, _, _| {
        range
            .map(|index| row(&list, index, &theme, m, &jump))
            .collect::<Vec<_>>()
    })
    .track_scroll(scroll.clone())
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .with_width_from_item(Some(view.widest))
    .flex_1()
    .min_h_0()
    .font_family(muxy_ui::font::monospace())
    .into_any_element()
}

fn row(
    view: &DiffView,
    index: usize,
    theme: &Theme,
    m: Metrics,
    scroll: &UniformListScrollHandle,
) -> AnyElement {
    let line = div()
        .px(m.spacing4())
        .whitespace_nowrap()
        .line_height(m.line_height_compact());
    let Some(row) = view.rows.get(index) else {
        return line.into_any_element();
    };
    match row.kind {
        RowKind::File(file) => {
            let entry = &view.files[file];
            let header = view.headers.get(file).copied().flatten();
            let scroll = scroll.clone();
            line.id(("diff-panel-file", index))
                .flex()
                .gap(m.spacing3())
                .cursor_pointer()
                .hover(|row| row.bg(theme.hover))
                .child(
                    div()
                        .text_color(theme.diff_add)
                        .child(entry.added.map_or("+?".into(), |added| format!("+{added}"))),
                )
                .child(
                    div().text_color(theme.diff_remove).child(
                        entry
                            .removed
                            .map_or("−?".into(), |removed| format!("−{removed}")),
                    ),
                )
                .child(
                    div()
                        .text_color(theme.fg)
                        .child(String::from_utf8_lossy(&entry.path.0).into_owned()),
                )
                .on_click(move |_, _, _| {
                    if let Some(header) = header {
                        scroll.scroll_to_item(header, ScrollStrategy::Top);
                    }
                })
                .into_any_element()
        }
        RowKind::Header => line
            .bg(theme.surface)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.fg)
            .child(row.text.clone())
            .into_any_element(),
        kind => {
            let (color, background) = match kind {
                RowKind::Added => (theme.diff_add, Some(theme.diff_add.opacity(0.12))),
                RowKind::Removed => (theme.diff_remove, Some(theme.diff_remove.opacity(0.12))),
                RowKind::Hunk => (theme.diff_hunk, None),
                RowKind::Note => (theme.fg_dim, None),
                _ => (theme.fg_muted, None),
            };
            line.text_color(color)
                .when_some(background, Styled::bg)
                .child(row.text.clone())
                .into_any_element()
        }
    }
}
