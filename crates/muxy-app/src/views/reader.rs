use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, ClipboardItem, Context, FontFallbacks, FontStyle, FontWeight, HighlightStyle,
    InteractiveElement, InteractiveText, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, StrikethroughStyle, Styled, StyledText, TextStyle, UnderlineStyle,
    div, list, px, relative,
};
use muxy_app_core::Tab;
use muxy_ui::theme::{Metrics, Theme};
use muxy_ui::tr;

use crate::model::AppModel;
use crate::model::reader::{Block, Document, HISTORY_LIMIT, Kind};

pub(crate) fn wrap(
    tab: &Tab,
    content: AnyElement,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    if !tab.reader {
        return content;
    }
    let m = model.metrics;
    let theme = &model.theme;
    let fonts = model.terminal_fonts();
    let mono = fonts
        .first()
        .cloned()
        .unwrap_or_else(muxy_ui::font::monospace);
    let reader = model.readers.get(&tab.id);
    let shown = reader.and_then(|reader| Some((reader, reader.document.as_ref()?)));
    let body = match shown {
        Some((reader, document)) if !document.blocks.is_empty() => {
            let document = Rc::clone(document);
            let theme = theme.clone();
            let model = cx.weak_entity();
            let pane = reader.pane;
            list(reader.list.clone(), move |index, window, _| {
                let model = model.clone();
                let open = move |url: SharedString, cx: &mut gpui::App| {
                    if let Some(pane) = pane {
                        let _ =
                            model.update(cx, |model, cx| model.open_reader_link(pane, &url, cx));
                    }
                };
                let style = window.text_style();
                item(&document, index, &mono, &style, &theme, m, open)
            })
            .size_full()
            .into_any_element()
        }
        Some(_) => message(tr!("Nothing to read yet"), model),
        None => message(tr!("Loading the reader…"), model),
    };
    let mut overlay = div()
        .id("reader")
        .occlude()
        .absolute()
        .inset_0()
        .bg(theme.bg)
        .text_color(theme.fg)
        .text_size(m.font_headline())
        .line_height(relative(1.5));
    overlay
        .text_style()
        .get_or_insert_with(Default::default)
        .font_fallbacks = Some(FontFallbacks::from_fonts(
        fonts.iter().map(ToString::to_string).collect(),
    ));
    div()
        .relative()
        .size_full()
        .child(content)
        .child(overlay.child(body))
        .into_any_element()
}

fn message(text: SharedString, model: &AppModel) -> AnyElement {
    div()
        .p(model.metrics.spacing9())
        .text_color(model.theme.fg_muted)
        .child(text)
        .into_any_element()
}

fn item(
    document: &Document,
    index: usize,
    mono: &SharedString,
    style: &TextStyle,
    theme: &Theme,
    m: Metrics,
    open: impl Fn(SharedString, &mut gpui::App) + 'static,
) -> AnyElement {
    let frame = div().w_full().flex().justify_center().px(m.spacing9());
    let column = div().w_full().max_w(m.scaled(820.0)).min_w_0();
    let Some(block) = document.blocks.get(index) else {
        return frame.into_any_element();
    };
    let first = index == 0;
    let last = index + 1 == document.blocks.len();
    let note = (first && document.capped).then(|| {
        div()
            .pt(m.spacing6())
            .text_color(theme.fg_muted)
            .child(tr!("Showing the last %lld lines of history", HISTORY_LIMIT))
    });
    let step = m.scaled(20.0);
    let indent = match block.kind {
        Kind::Item(_) => block.depth.saturating_sub(1),
        _ => block.depth,
    };
    #[allow(clippy::cast_precision_loss)]
    let indent = step * indent as f32;
    let styled = || text(block, index, style, mono, theme, open);
    let body = body(document, index, block, step, theme, m, styled);
    frame
        .child(
            column
                .children(note)
                .child(
                    div()
                        .pl(indent)
                        .when(
                            matches!(block.kind, Kind::Code | Kind::Table | Kind::Plain),
                            |lines| lines.font_family(mono.clone()),
                        )
                        .when(block.quote, |quote| {
                            quote
                                .border_l_2()
                                .border_color(theme.border)
                                .pl(indent + m.spacing6())
                                .text_color(theme.fg_muted)
                        })
                        .child(body),
                )
                .when(last, |column| column.pb(m.spacing9())),
        )
        .into_any_element()
}

fn body(
    document: &Document,
    index: usize,
    block: &Block,
    step: gpui::Pixels,
    theme: &Theme,
    m: Metrics,
    text: impl FnOnce() -> AnyElement,
) -> gpui::Div {
    let previous = index
        .checked_sub(1)
        .and_then(|index| document.blocks.get(index));
    let next = document.blocks.get(index + 1);
    match &block.kind {
        Kind::Heading(level) => div()
            .pt(if *level <= 2 {
                m.spacing9()
            } else {
                m.spacing7()
            })
            .text_size(match level {
                1 => m.font_hero(),
                2 => m.font_display(),
                3 => m.font_title_large(),
                _ => m.font_headline(),
            })
            .child(text()),
        Kind::Text => div().pt(m.spacing6()).child(text()),
        Kind::Item(marker) => div()
            .pt(m.spacing2())
            .flex()
            .child(
                div()
                    .flex_none()
                    .w(step)
                    .text_color(theme.fg_muted)
                    .child(marker.clone()),
            )
            .child(div().flex_1().min_w_0().child(text())),
        Kind::Code => {
            let opens = previous.is_none_or(|block| block.kind != Kind::Code);
            let closes = next.is_none_or(|block| block.kind != Kind::Code);
            div()
                .when(opens, |code| {
                    let copied = document.code_at(index);
                    code.relative()
                        .mt(m.spacing6())
                        .pt(m.spacing4())
                        .rounded_t(m.radius_md())
                        .child(
                            div()
                                .id(("reader-copy-code", index))
                                .debug_selector(move || format!("reader-copy-code-{index}"))
                                .absolute()
                                .top(m.spacing2())
                                .right(m.spacing4())
                                .text_size(m.font_footnote())
                                .text_color(theme.fg_dim)
                                .cursor_pointer()
                                .hover(|copy| copy.text_color(theme.fg))
                                .child(tr!("Copy"))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copied.clone(),
                                    ));
                                }),
                        )
                })
                .when(closes, |code| {
                    code.pb(m.spacing4()).rounded_b(m.radius_md())
                })
                .px(m.spacing6())
                .bg(theme.surface)
                .text_size(m.font_emphasis())
                .child(block.text.clone())
        }
        Kind::Table | Kind::Plain => div()
            .when(
                previous.is_none_or(|previous| previous.kind != block.kind),
                |lines| lines.pt(m.spacing6()),
            )
            .text_size(m.font_emphasis())
            .text_color(if block.kind == Kind::Plain {
                theme.fg_muted
            } else {
                theme.fg
            })
            .child(block.text.clone()),
        Kind::Rule => div()
            .py(m.spacing7())
            .child(div().h(px(1.0)).bg(theme.border)),
    }
}

fn text(
    block: &Block,
    index: usize,
    style: &TextStyle,
    mono: &SharedString,
    theme: &Theme,
    open: impl Fn(SharedString, &mut gpui::App) + 'static,
) -> AnyElement {
    let mut base = style.clone();
    if matches!(block.kind, Kind::Heading(_)) {
        base.font_weight = FontWeight::BOLD;
    }
    if block.quote {
        base.color = theme.fg_muted;
    }
    let mut runs = Vec::new();
    let mut at = 0;
    for (range, mark) in &block.marks {
        if at < range.start {
            runs.push(base.to_run(range.start - at));
        }
        let accent = mark.code || mark.link;
        let mut run = base
            .clone()
            .highlight(HighlightStyle {
                font_weight: mark.bold.then_some(FontWeight::BOLD),
                font_style: mark.italic.then_some(FontStyle::Italic),
                color: accent.then_some(theme.accent),
                background_color: mark.code.then_some(theme.surface),
                strikethrough: mark.strike.then_some(StrikethroughStyle {
                    thickness: px(1.0),
                    color: None,
                }),
                underline: mark.link.then_some(UnderlineStyle {
                    thickness: px(1.0),
                    color: None,
                    wavy: false,
                }),
                ..HighlightStyle::default()
            })
            .to_run(range.len());
        if mark.code {
            run.font.family = mono.clone();
        }
        runs.push(run);
        at = range.end;
    }
    if at < block.text.len() {
        runs.push(base.to_run(block.text.len() - at));
    }
    let styled = StyledText::new(block.text.clone()).with_runs(runs);
    if block.links.is_empty() {
        return styled.into_any_element();
    }
    let urls: Vec<SharedString> = block.links.iter().map(|(_, url)| url.clone()).collect();
    InteractiveText::new(("reader-text", index), styled)
        .on_click(
            block.links.iter().map(|(range, _)| range.clone()).collect(),
            move |link, _, cx| {
                if let Some(url) = urls.get(link) {
                    open(url.clone(), cx);
                }
            },
        )
        .into_any_element()
}
