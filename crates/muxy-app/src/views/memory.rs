use std::time::Instant;

use gpui::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, PathBuilder, Role, SharedString, StatefulInteractiveElement, Styled, Window,
    canvas, div, fill, point, px, relative, size,
};
use muxy_ui::components::ButtonInteraction;
use muxy_ui::controls::{self, Style};
use muxy_ui::popover;
use muxy_ui::tr;

use super::overlays::{Mark, OverlayView, Placement};
use crate::memory::{Pressure, System};
use crate::model::AppModel;
use crate::model::memory::Sessions;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const WINDOW_SECONDS: f32 = 300.0;

pub(crate) struct MemoryPopover;

impl OverlayView for MemoryPopover {
    fn render(
        &self,
        _: Option<Mark>,
        model: &AppModel,
        window: &Window,
        cx: &mut Context<AppModel>,
    ) -> AnyElement {
        render(model, window, cx)
    }

    fn placement(&self, model: &AppModel) -> Placement {
        Placement::above_while(
            model.appearance.status_bar_visible,
            model.memory.anchor.clone(),
        )
    }

    fn marks_bounds(&self, _: &AppModel) -> bool {
        true
    }

    fn on_close(&self, model: &mut AppModel, _: &mut Context<AppModel>) {
        model.memory.usage = None;
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Sizes are shown with one decimal"
)]
fn size_label(bytes: u64) -> String {
    let gib = bytes as f64 / GIB;
    if gib >= 1.0 {
        format!("{gib:.1} GB")
    } else {
        format!("{:.0} MB", gib * 1024.0)
    }
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "A fraction of the screen"
)]
fn fraction(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64).clamp(0.0, 1.0) as f32
    }
}

fn pressure_color(pressure: Pressure, model: &AppModel) -> Hsla {
    match pressure {
        Pressure::Normal => model.theme.accent,
        Pressure::Warning => model.theme.warning,
        Pressure::Critical => model.theme.danger,
    }
}

fn pressure_name(pressure: Pressure) -> SharedString {
    match pressure {
        Pressure::Normal => tr!("Memory pressure is normal"),
        Pressure::Warning => tr!("Memory pressure is high"),
        Pressure::Critical => tr!("Memory pressure is critical"),
    }
}

fn meter_text(system: &System) -> String {
    #[allow(clippy::cast_precision_loss, reason = "Shown with one decimal")]
    let (used, total) = (system.used as f64 / GIB, system.total as f64 / GIB);
    format!("{used:.1} / {total:.0} GB")
}

pub(crate) fn control(model: &AppModel, cx: &mut Context<AppModel>) -> Option<AnyElement> {
    let (_, system) = model.memory.history.back()?;
    let m = model.metrics;
    let theme = &model.theme;
    let color = pressure_color(system.pressure, model);
    let anchor = model.memory.anchor.clone();
    let text = meter_text(system);
    Some(
        div()
            .id("memory-status")
            .role(Role::Button)
            .accessibility_id("memory-status")
            .aria_label(tr!(
                "Memory: %@ used. %@.",
                &text,
                pressure_name(system.pressure).as_ref()
            ))
            .debug_selector(|| "memory-status".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .gap(m.scaled(6.0))
            .pl(m.scaled(8.0))
            .border_l_1()
            .border_color(theme.border)
            .text_color(theme.fg_muted)
            .cursor_pointer()
            .hover(|style| style.text_color(theme.fg))
            .focus(|style| style.bg(theme.hover))
            .button_interaction(
                cx.listener(|model, _, window, cx| model.toggle_memory_popover(window, cx)),
            )
            .child(
                canvas(
                    move |bounds, _, _| anchor.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(bar(
                fraction(system.used, system.total),
                color,
                m.scaled(36.0),
                m.scaled(6.0),
                model,
            ))
            .child(
                div()
                    .text_size(m.font_footnote())
                    .font_weight(FontWeight::MEDIUM)
                    .child(text),
            )
            .into_any_element(),
    )
}

fn bar(
    fraction: f32,
    color: Hsla,
    width: gpui::Pixels,
    height: gpui::Pixels,
    model: &AppModel,
) -> gpui::Div {
    div()
        .flex_none()
        .w(width)
        .h(height)
        .rounded_full()
        .bg(model.theme.border)
        .child(
            div()
                .h_full()
                .w(relative(fraction))
                .rounded_full()
                .bg(color),
        )
}

fn chart(model: &AppModel) -> AnyElement {
    let now = Instant::now();
    let samples: Vec<(f32, f32, f32, Pressure)> = model
        .memory
        .history
        .iter()
        .map(|(at, system)| {
            let age = now.duration_since(*at).as_secs_f32();
            (
                1.0 - (age / WINDOW_SECONDS).min(1.0),
                fraction(system.used, system.total),
                fraction(system.swap_used, system.total),
                system.pressure,
            )
        })
        .collect();
    let colors: Vec<Hsla> = samples
        .iter()
        .map(|sample| pressure_color(sample.3, model))
        .collect();
    let line = colors.last().copied().unwrap_or(model.theme.accent);
    let swap_color = model.theme.fg_muted;
    let grid = model.theme.border;
    let strip = model.metrics.scaled(3.0);
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let plot = bounds.size.height - strip - px(2.0);
            let at = |x: f32, y: f32| {
                point(
                    bounds.origin.x + bounds.size.width * x,
                    bounds.origin.y + plot * (1.0 - y),
                )
            };
            for level in [0.25, 0.5, 0.75] {
                window.paint_quad(fill(
                    gpui::Bounds::new(at(0.0, level), size(bounds.size.width, px(1.0))),
                    grid.opacity(0.5),
                ));
            }
            if let (Some(first), Some(last)) = (samples.first(), samples.last()) {
                let mut area = PathBuilder::fill();
                area.move_to(at(first.0, 0.0));
                let mut used = PathBuilder::stroke(px(1.5));
                let mut swap = PathBuilder::stroke(px(1.0));
                for (index, sample) in samples.iter().enumerate() {
                    area.line_to(at(sample.0, sample.1));
                    if index == 0 {
                        used.move_to(at(sample.0, sample.1));
                        swap.move_to(at(sample.0, sample.2));
                    } else {
                        used.line_to(at(sample.0, sample.1));
                        swap.line_to(at(sample.0, sample.2));
                    }
                }
                area.line_to(at(last.0, 0.0));
                area.close();
                if let Ok(path) = area.build() {
                    window.paint_path(path, line.opacity(0.2));
                }
                if samples.len() > 1 {
                    if let Ok(path) = swap.build() {
                        window.paint_path(path, swap_color);
                    }
                    if let Ok(path) = used.build() {
                        window.paint_path(path, line);
                    }
                }
            }
            for (index, sample) in samples.iter().enumerate() {
                let end = samples.get(index + 1).map_or(1.0, |next| next.0);
                let x = bounds.origin.x + bounds.size.width * sample.0;
                let width = (bounds.size.width * (end - sample.0)).max(px(1.0));
                window.paint_quad(fill(
                    gpui::Bounds::new(
                        point(x, bounds.origin.y + bounds.size.height - strip),
                        size(width, strip),
                    ),
                    colors[index],
                ));
            }
        },
    )
    .w_full()
    .h(model.metrics.scaled(84.0))
    .into_any_element()
}

struct Row {
    label: String,
    detail: Option<String>,
    bytes: u64,
}

fn section(title: SharedString, rows: &[Row], scale: u64, model: &AppModel) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    div()
        .flex()
        .flex_col()
        .gap(m.scaled(4.0))
        .child(
            div()
                .text_size(m.font_caption())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_muted)
                .child(title),
        )
        .children(rows.iter().map(|row| {
            div()
                .flex()
                .items_center()
                .gap(m.scaled(8.0))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(m.scaled(6.0))
                        .child(div().truncate().child(row.label.clone()))
                        .children(row.detail.clone().map(|detail| {
                            div()
                                .flex_none()
                                .text_color(theme.accent)
                                .text_size(m.font_caption())
                                .child(detail)
                        })),
                )
                .child(bar(
                    fraction(row.bytes, scale),
                    theme.accent,
                    m.scaled(110.0),
                    m.scaled(8.0),
                    model,
                ))
                .child(
                    div()
                        .flex_none()
                        .w(m.scaled(62.0))
                        .flex()
                        .justify_end()
                        .text_color(theme.fg_muted)
                        .child(size_label(row.bytes)),
                )
        }))
        .into_any_element()
}

fn guidance(system: &System, sessions: &[Row]) -> SharedString {
    let agents: Vec<&Row> = sessions.iter().filter(|row| row.detail.is_some()).collect();
    let pressure = pressure_name(system.pressure);
    if agents.is_empty() {
        return format!("{pressure}.").into();
    }
    let total = size_label(agents.iter().map(|row| row.bytes).sum());
    if agents.len() == 1 {
        tr!("%@: 1 agent uses %@.", pressure.as_ref(), &total)
    } else {
        tr!(
            "%@: %lld agents use %@.",
            pressure.as_ref(),
            agents.len(),
            &total
        )
    }
}

#[allow(clippy::too_many_lines, reason = "One panel, top to bottom")]
fn render(model: &AppModel, window: &Window, cx: &mut Context<AppModel>) -> AnyElement {
    let m = model.metrics;
    let theme = &model.theme;
    let system = model
        .memory
        .history
        .back()
        .map(|(_, system)| *system)
        .unwrap_or_default();
    let usage = model.memory.usage.as_ref();
    let mut sessions: Vec<Row> = Vec::new();
    let mut projects: Vec<(Option<muxy_app_core::ProjectId>, Row)> = Vec::new();
    let mut note = None;
    match usage.map(|usage| &usage.sessions) {
        Some(Sessions::Listed(list)) => {
            for (session, bytes) in list {
                let place = model.memory_session_place(*session);
                sessions.push(Row {
                    label: format!("{} · {}", place.project_name, place.title),
                    detail: place.agent.map(|agent| agent.name().to_owned()),
                    bytes: *bytes,
                });
                match projects.iter_mut().find(|(key, _)| *key == place.project) {
                    Some((_, row)) => row.bytes += bytes,
                    None => projects.push((
                        place.project,
                        Row {
                            label: place.project_name,
                            detail: None,
                            bytes: *bytes,
                        },
                    )),
                }
            }
            projects.sort_by_key(|(_, row)| std::cmp::Reverse(row.bytes));
        }
        Some(Sessions::NeedsRestart) => {
            note = Some(tr!("Restart the server to see memory per session."));
        }
        Some(Sessions::Waiting) | None => note = Some(tr!("Reading sessions…")),
    }
    let projects: Vec<Row> = projects.into_iter().map(|(_, row)| row).collect();
    let apps: Vec<Row> = usage.map_or_else(Vec::new, |usage| {
        usage
            .apps
            .iter()
            .map(|(name, bytes)| Row {
                label: name.clone(),
                detail: None,
                bytes: *bytes,
            })
            .collect()
    });
    let scale = sessions
        .iter()
        .chain(&projects)
        .chain(&apps)
        .map(|row| row.bytes)
        .max()
        .unwrap_or(0);
    let width = m
        .scaled(460.0)
        .min((window.viewport_size().width - px(16.0)).max(px(0.0)));
    let breakdown = tr!(
        "App %@ · Wired %@ · Compressed %@ · Swap %@",
        &size_label(system.app),
        &size_label(system.wired),
        &size_label(system.compressed),
        &size_label(system.swap_used)
    );
    let mut content = popover::body(m)
        .gap(m.scaled(10.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(m.scaled(2.0))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(tr!(
                    "%@ used of %@",
                    &size_label(system.used),
                    &size_label(system.total)
                )))
                .child(
                    div()
                        .text_size(m.font_caption())
                        .text_color(theme.fg_muted)
                        .child(breakdown),
                )
                .child(
                    div()
                        .text_color(pressure_color(system.pressure, model))
                        .child(guidance(&system, &sessions)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(m.scaled(2.0))
                .child(chart(model))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_size(m.font_caption())
                        .text_color(theme.fg_muted)
                        .child(tr!("5 min ago"))
                        .child(tr!("Line: used. Grey: swap. Strip: pressure."))
                        .child(tr!("Now")),
                ),
        );
    if !sessions.is_empty() {
        content = content
            .child(section(tr!("Sessions"), &sessions, scale, model))
            .child(section(tr!("Projects"), &projects, scale, model));
    }
    if let Some(note) = note {
        content = content.child(
            div()
                .text_size(m.font_caption())
                .text_color(theme.fg_muted)
                .child(note),
        );
    }
    if !apps.is_empty() {
        content = content.child(section(
            tr!("Other Apps, Grouped by App Bundle or Process Name"),
            &apps,
            scale,
            model,
        ));
    }
    if let Some(usage) = usage.filter(|usage| usage.unreadable > 0) {
        content = content.child(
            div()
                .text_size(m.font_caption())
                .text_color(theme.fg_muted)
                .child(tr!(
                    "%lld processes of other users could not be read and are not listed.",
                    usage.unreadable
                )),
        );
    }
    popover::surface(theme, m)
        .id("memory-popover")
        .role(Role::Dialog)
        .accessibility_id("memory-popover")
        .aria_label(tr!("Memory"))
        .debug_selector(|| "memory-popover".into())
        .key_context("Menu")
        .track_focus(&model.overlay_focus)
        .on_action(
            cx.listener(|model, _: &super::menu::DismissMenu, _, cx| model.dismiss_overlay(cx)),
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .w(width)
        .max_h((window.viewport_size().height - m.status_bar_height() - px(16.0)).max(px(0.0)))
        .overflow_y_scroll()
        .child(
            popover::header(theme, m)
                .justify_between()
                .child(tr!("Memory"))
                .child(controls::button(
                    Style { theme, metrics: &m },
                    "close-memory",
                    controls::Button::secondary(&tr!("Close")),
                    cx.listener(|model, _, _, cx| model.dismiss_overlay(cx)),
                )),
        )
        .child(content)
        .into_any_element()
}
