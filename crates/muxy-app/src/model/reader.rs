use super::AppModel;
use crate::views::terminal::scroll::HistoryRequest;
use gpui::{
    AppContext, ClipboardItem, Context, ListAlignment, ListState, SharedString, Window, px,
};
use muxy_app_core::opener::Target;
use muxy_app_core::{PaneId, ServerId, TabId};
use muxy_client::ClientError;
use muxy_protocol::{ChannelId, HistoryCursor, HistoryPage, Row, Run};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

pub(crate) const HISTORY_LIMIT: usize = 20_000;
const PAGE_ROWS: u16 = 500;
const REFRESH_DELAY: Duration = Duration::from_millis(250);

pub(crate) struct Reader {
    pub(crate) pane: Option<PaneId>,
    request: Option<HistoryRequest>,
    pages: Vec<Vec<Line>>,
    screen: Option<(u16, Vec<Line>)>,
    busy: bool,
    stale: bool,
    scheduled: bool,
    pub(crate) document: Option<Rc<Document>>,
    pub(crate) list: ListState,
}

impl Default for Reader {
    fn default() -> Self {
        Self {
            pane: None,
            request: None,
            pages: Vec::new(),
            screen: None,
            busy: false,
            stale: false,
            scheduled: false,
            document: None,
            list: ListState::new(0, ListAlignment::Bottom, px(600.0)),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Document {
    pub(crate) capped: bool,
    pub(crate) blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Kind {
    Heading(u8),
    Text,
    Item(SharedString),
    Code,
    Table,
    Plain,
    Rule,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Mark {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) code: bool,
    pub(crate) strike: bool,
    pub(crate) link: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Block {
    pub(crate) kind: Kind,
    pub(crate) depth: usize,
    pub(crate) quote: bool,
    pub(crate) text: SharedString,
    pub(crate) marks: Vec<(Range<usize>, Mark)>,
    pub(crate) links: Vec<(Range<usize>, SharedString)>,
}

pub(crate) type Line = (Vec<Run>, bool);

impl Document {
    pub(crate) fn plain_text(&self) -> String {
        let mut text = String::new();
        let mut previous: Option<&Kind> = None;
        for block in &self.blocks {
            if let Some(previous) = previous {
                let joined = matches!((previous, &block.kind), (Kind::Item(_), Kind::Item(_)))
                    || (*previous == block.kind
                        && matches!(block.kind, Kind::Code | Kind::Table | Kind::Plain));
                text.push_str(if joined { "\n" } else { "\n\n" });
            }
            if block.quote {
                text.push_str("> ");
            }
            if let Kind::Item(marker) = &block.kind {
                text.push_str(&"  ".repeat(block.depth.saturating_sub(1)));
                text.push_str(marker);
                text.push(' ');
            }
            text.push_str(if block.kind == Kind::Rule {
                "---"
            } else {
                &block.text
            });
            previous = Some(&block.kind);
        }
        text
    }

    pub(crate) fn code_at(&self, index: usize) -> String {
        self.blocks[index..]
            .iter()
            .take_while(|block| block.kind == Kind::Code)
            .map(|block| block.text.as_ref())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn lines(rows: Vec<Row>, continued: Option<&[u16]>, offset: usize) -> Vec<Line> {
    rows.into_iter()
        .enumerate()
        .map(|(index, row)| {
            let index = u16::try_from(index + offset).unwrap_or(u16::MAX);
            let joined = continued.is_some_and(|rows| rows.contains(&index));
            (row.runs, joined)
        })
        .collect()
}

pub(crate) fn document(rows: &[Line], cols: u16, capped: bool) -> Document {
    let mut joined: Vec<String> = Vec::new();
    let mut width = 0;
    for (runs, continued) in rows {
        let text: String = runs.iter().map(|run| run.text.as_str()).collect();
        match joined.last_mut() {
            Some(last) if *continued => {
                last.extend(std::iter::repeat_n(
                    ' ',
                    usize::from(cols).saturating_sub(width),
                ));
                last.push_str(&text);
            }
            _ => joined.push(text),
        }
        width = runs.iter().map(|run| usize::from(run.width)).sum();
    }
    let mut lines: Vec<String> = joined
        .iter()
        .map(|line| {
            let line = line.trim_end();
            line.strip_prefix("⏺ ").unwrap_or(line).to_owned()
        })
        .collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let mut builder = Builder::default();
    let mut markdown = String::new();
    let mut fenced = false;
    for line in &lines {
        let start = line.trim_start();
        if start.starts_with("```") || start.starts_with("~~~") {
            fenced = !fenced;
        }
        if !fenced && line.chars().any(|c| ('\u{2500}'..='\u{259f}').contains(&c)) {
            builder.parse(&markdown);
            markdown.clear();
            builder.line(Kind::Plain, line);
        } else if fenced || line.starts_with("    ") {
            markdown.push_str(line);
            markdown.push('\n');
        } else {
            markdown.push_str(&literal_emphasis(line));
            markdown.push('\n');
        }
    }
    builder.parse(&markdown);
    Document {
        capped,
        blocks: builder.blocks,
    }
}

fn literal_emphasis(line: &str) -> Cow<'_, str> {
    let trimmed = line.trim();
    if !line.contains(['*', '_'])
        || (trimmed.len() >= 3 && trimmed.chars().all(|c| matches!(c, '*' | '-' | '_' | ' ')))
    {
        return Cow::Borrowed(line);
    }
    let chars: Vec<char> = line.chars().collect();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut code = false;
    let mut at = 0;
    while at < chars.len() {
        match chars[at] {
            '`' => code = !code,
            '\\' => at += 1,
            c @ ('*' | '_') if !code => {
                let start = at;
                while chars.get(at + 1) == Some(&c) {
                    at += 1;
                }
                runs.push((start, at + 1 - start));
            }
            _ => {}
        }
        at += 1;
    }
    let before = |at: usize| at.checked_sub(1).map(|at| chars[at]);
    let after = |at: usize| chars.get(at).copied();
    let opens = |(start, length): (usize, usize)| {
        after(start + length).is_some_and(|c| !c.is_whitespace() && !")/.,".contains(c))
            && before(start).is_none_or(|c| !c.is_alphanumeric() && !"/\\".contains(c))
    };
    let closes = |(start, length): (usize, usize)| {
        before(start).is_some_and(|c| !c.is_whitespace() && !"(/".contains(c))
            && after(start + length).is_none_or(|c| !c.is_alphanumeric())
    };
    let first = chars.iter().position(|c| !c.is_whitespace());
    let mut keep: Vec<bool> = runs
        .iter()
        .map(|&(start, length)| {
            Some(start) == first && length == 1 && after(1 + start) == Some(' ')
        })
        .collect();
    for opener in 0..runs.len() {
        if keep[opener] || !opens(runs[opener]) {
            continue;
        }
        let (start, length) = runs[opener];
        if let Some(closer) = (opener + 1..runs.len()).find(|&closer| {
            !keep[closer]
                && runs[closer].1 == length
                && chars[runs[closer].0] == chars[start]
                && closes(runs[closer])
        }) {
            keep[opener] = true;
            keep[closer] = true;
        }
    }
    let mut escaped = String::with_capacity(line.len() + runs.len());
    let mut run = runs.iter().zip(&keep).peekable();
    for (at, c) in chars.iter().enumerate() {
        while run
            .next_if(|((start, length), _)| start + length <= at)
            .is_some()
        {}
        if run
            .peek()
            .is_some_and(|((start, _), kept)| *start <= at && !**kept)
        {
            escaped.push('\\');
        }
        escaped.push(*c);
    }
    Cow::Owned(escaped)
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    text: String,
    marks: Vec<(Range<usize>, Mark)>,
    links: Vec<(Range<usize>, SharedString)>,
    bold: usize,
    italic: usize,
    strike: usize,
    link: Option<(usize, SharedString)>,
    lists: Vec<Option<u64>>,
    marker: Option<SharedString>,
    quote: usize,
    raw: Option<Kind>,
    table: Option<Vec<Vec<String>>>,
}

impl Builder {
    fn parse(&mut self, markdown: &str) {
        if markdown.is_empty() {
            return;
        }
        let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
        for event in Parser::new_ext(markdown, options) {
            self.event(event);
        }
        self.flush(Kind::Text);
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                self.push(&text, false);
            }
            Event::Code(text) => self.push(&text, true),
            Event::SoftBreak => self.push(" ", false),
            Event::HardBreak => self.push("\n", false),
            Event::Rule => {
                self.flush(Kind::Text);
                self.line(Kind::Rule, "");
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph | Tag::Heading { .. } => self.flush(Kind::Text),
            Tag::BlockQuote(_) => {
                self.flush(Kind::Text);
                self.quote += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush(Kind::Text);
                self.raw = Some(match kind {
                    CodeBlockKind::Fenced(_) | CodeBlockKind::Indented => Kind::Code,
                });
            }
            Tag::HtmlBlock => {
                self.flush(Kind::Text);
                self.raw = Some(Kind::Plain);
            }
            Tag::List(start) => {
                self.flush(Kind::Text);
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush(Kind::Text);
                self.marker = Some(match self.lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}.", *number - 1).into()
                    }
                    _ => "•".into(),
                });
            }
            Tag::Table(_) => {
                self.flush(Kind::Text);
                self.table = Some(Vec::new());
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.push(Vec::new());
                }
            }
            Tag::TableCell => {
                if let Some(row) = self.table.as_mut().and_then(|table| table.last_mut()) {
                    row.push(String::new());
                }
            }
            Tag::Strong => self.bold += 1,
            Tag::Emphasis => self.italic += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => {
                self.link = Some((self.text.len(), dest_url.to_string().into()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Item => self.flush(Kind::Text),
            TagEnd::Heading(level) => self.flush(Kind::Heading(level as u8)),
            TagEnd::BlockQuote(_) => {
                self.flush(Kind::Text);
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock | TagEnd::HtmlBlock => {
                let kind = self.raw.take().unwrap_or(Kind::Code);
                let text = std::mem::take(&mut self.text);
                for line in text.strip_suffix('\n').unwrap_or(&text).split('\n') {
                    self.line(kind.clone(), line);
                }
            }
            TagEnd::List(_) => {
                self.flush(Kind::Text);
                self.lists.pop();
            }
            TagEnd::Table => self.table(),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                if let Some((start, url)) = self.link.take() {
                    self.links.push((start..self.text.len(), url));
                }
            }
            _ => {}
        }
    }

    fn push(&mut self, text: &str, code: bool) {
        if let Some(cell) = self
            .table
            .as_mut()
            .and_then(|table| table.last_mut())
            .and_then(|row| row.last_mut())
        {
            cell.push_str(text);
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let mark = Mark {
            bold: self.bold > 0,
            italic: self.italic > 0,
            code,
            strike: self.strike > 0,
            link: self.link.is_some(),
        };
        if self.raw.is_none() && mark != Mark::default() {
            self.marks.push((start..self.text.len(), mark));
        }
    }

    fn flush(&mut self, kind: Kind) {
        let marker = self.marker.take();
        if self.text.trim().is_empty() {
            self.text.clear();
            self.marks.clear();
            self.links.clear();
            if marker.is_some() {
                self.marker = marker;
            }
            return;
        }
        let kind = match (marker, kind) {
            (Some(marker), Kind::Text) => Kind::Item(marker),
            (_, kind) => kind,
        };
        self.blocks.push(Block {
            kind,
            depth: self.lists.len(),
            quote: self.quote > 0,
            text: std::mem::take(&mut self.text).into(),
            marks: std::mem::take(&mut self.marks),
            links: std::mem::take(&mut self.links),
        });
    }

    fn line(&mut self, kind: Kind, text: &str) {
        self.blocks.push(Block {
            kind,
            depth: self.lists.len(),
            quote: self.quote > 0,
            text: text.to_owned().into(),
            marks: Vec::new(),
            links: Vec::new(),
        });
    }

    fn table(&mut self) {
        let Some(rows) = self.table.take() else {
            return;
        };
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<usize> = (0..columns)
            .map(|column| {
                rows.iter()
                    .filter_map(|row| row.get(column))
                    .map(|cell| cell.chars().count())
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let cell = |row: &[String], column: usize| {
            let text = row.get(column).map_or("", String::as_str);
            format!(
                "{text}{}",
                " ".repeat(widths[column] - text.chars().count())
            )
        };
        for (index, row) in rows.iter().enumerate() {
            let line: Vec<String> = (0..columns).map(|column| cell(row, column)).collect();
            self.line(Kind::Table, &line.join(" │ "));
            if index == 0 {
                let rule: Vec<String> = widths.iter().map(|width| "─".repeat(*width)).collect();
                self.line(Kind::Table, &rule.join("─┼─"));
            }
        }
    }
}

impl AppModel {
    pub(crate) fn toggle_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if self.edit_tab(|state| state.toggle_reader(tab), cx) {
            self.sync_readers(cx);
            self.focus_active(window, cx);
        }
    }

    pub(crate) fn copy_reader_text(&self, cx: &mut Context<Self>) -> bool {
        let Some(document) = self
            .active_tab()
            .and_then(|tab| self.readers.get(&tab)?.document.as_ref())
        else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(document.plain_text()));
        true
    }

    pub(crate) fn sync_readers(&mut self, cx: &mut Context<Self>) {
        let open: Vec<(TabId, Option<PaneId>)> = self
            .state
            .projects()
            .iter()
            .flat_map(|project| project.tabs.iter().filter(|tab| tab.reader))
            .map(|tab| (tab.id, self.shown_pane(tab).map(|pane| pane.id)))
            .collect();
        self.readers
            .retain(|tab, _| open.iter().any(|(open, _)| open == tab));
        for (tab, pane) in open {
            let reader = self.readers.entry(tab).or_default();
            if reader.pane != pane {
                *reader = Reader {
                    pane,
                    ..Reader::default()
                };
            }
            if reader.document.is_none() && !reader.busy {
                self.load_reader(tab, None, cx);
            }
        }
    }

    fn load_reader(&mut self, tab: TabId, before: Option<HistoryCursor>, cx: &mut Context<Self>) {
        let Some(reader) = self.readers.get_mut(&tab) else {
            return;
        };
        let Some(pane) = reader
            .pane
            .filter(|pane| self.state.pane_session(*pane).is_some())
        else {
            reader.document = Some(Rc::default());
            return;
        };
        if before.is_none() {
            reader.pages.clear();
            reader.screen = None;
        }
        let request = HistoryRequest {
            before: before.unwrap_or(HistoryCursor(0)),
            max_rows: PAGE_ROWS,
            ..HistoryRequest::recent()
        };
        reader.request = Some(request);
        reader.busy = true;
        if self.fetch_history(pane, request, cx) {
            return;
        }
        if before.is_some() {
            self.finish_reader(tab, false, cx);
        } else if let Some(reader) = self.readers.get_mut(&tab) {
            reader.request = None;
            reader.busy = false;
        }
    }

    pub(super) fn reader_awaits(&self, request: HistoryRequest) -> bool {
        self.readers
            .values()
            .any(|reader| reader.request == Some(request))
    }

    pub(super) fn receive_reader_page(
        &mut self,
        request: HistoryRequest,
        result: Result<HistoryPage, ClientError>,
        cx: &mut Context<Self>,
    ) {
        let Some((&tab, reader)) = self
            .readers
            .iter_mut()
            .find(|(_, reader)| reader.request == Some(request))
        else {
            return;
        };
        reader.request = None;
        match result {
            Ok(page) => {
                let continued = page.continued.as_deref();
                let above = page.rows.len();
                if let Some(screen) = page.screen {
                    let rows = screen.rows;
                    reader.screen = Some((screen.size.cols, lines(rows, continued, above)));
                }
                reader.pages.push(lines(page.rows, continued, 0));
                let collected: usize = reader.pages.iter().map(Vec::len).sum();
                match page.next {
                    Some(next) if collected < HISTORY_LIMIT => {
                        self.load_reader(tab, Some(next), cx);
                    }
                    next => self.finish_reader(tab, next.is_some(), cx),
                }
            }
            Err(ClientError::Server(error))
                if error.code == muxy_protocol::ErrorCode::StaleHistoryCursor =>
            {
                self.load_reader(tab, None, cx);
            }
            Err(_) => self.finish_reader(tab, false, cx),
        }
    }

    fn finish_reader(&mut self, tab: TabId, capped: bool, cx: &mut Context<Self>) {
        let Some(reader) = self.readers.get_mut(&tab) else {
            return;
        };
        let pane = reader.pane;
        let mut rows: Vec<Line> = reader.pages.drain(..).rev().flatten().collect();
        let screen = reader.screen.take().or_else(|| {
            let view = self.grids.get(&pane?)?.view.read(cx);
            let grid = view.grid.as_ref()?;
            let rows = grid.rows.iter().map(|runs| (runs.clone(), false)).collect();
            Some((grid.size.cols, rows))
        });
        let cols = screen.as_ref().map_or(0, |(cols, _)| *cols);
        rows.extend(screen.into_iter().flat_map(|(_, rows)| rows));
        let parsed = cx.background_spawn(async move { document(&rows, cols, capped) });
        cx.spawn(async move |model, cx| {
            let parsed = parsed.await;
            let _ = model.update(cx, |model, cx| model.show_reader(tab, pane, parsed, cx));
        })
        .detach();
    }

    fn show_reader(
        &mut self,
        tab: TabId,
        pane: Option<PaneId>,
        parsed: Document,
        cx: &mut Context<Self>,
    ) {
        let Some(reader) = self
            .readers
            .get_mut(&tab)
            .filter(|reader| reader.pane == pane)
        else {
            return;
        };
        let top = reader.list.logical_scroll_top();
        let bottom = top.item_ix >= reader.list.item_count();
        reader.list.reset(parsed.blocks.len());
        if !bottom {
            reader.list.scroll_to(top);
        }
        reader.document = Some(Rc::new(parsed));
        reader.busy = false;
        if std::mem::take(&mut reader.stale) {
            self.schedule_reader(tab, cx);
        }
        cx.notify();
    }

    pub(super) fn reader_output(
        &mut self,
        server: ServerId,
        channel: ChannelId,
        cx: &mut Context<Self>,
    ) {
        let tabs: Vec<TabId> = self
            .readers
            .iter()
            .filter(|(_, reader)| {
                reader
                    .pane
                    .is_some_and(|pane| self.attachment(pane, cx) == Some((server, channel)))
            })
            .map(|(tab, _)| *tab)
            .collect();
        for tab in tabs {
            self.schedule_reader(tab, cx);
        }
    }

    fn schedule_reader(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(reader) = self.readers.get_mut(&tab) else {
            return;
        };
        if reader.busy {
            reader.stale = true;
            return;
        }
        if std::mem::replace(&mut reader.scheduled, true) {
            return;
        }
        cx.spawn(async move |model, cx| {
            cx.background_executor().timer(REFRESH_DELAY).await;
            let _ = model.update(cx, |model, cx| {
                if let Some(reader) = model.readers.get_mut(&tab) {
                    reader.scheduled = false;
                    model.load_reader(tab, None, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn terminal_fonts(&self) -> Vec<SharedString> {
        self.terminal
            .font_families
            .iter()
            .map(|family| muxy_ui::font::family(family))
            .collect()
    }

    pub(crate) fn terminal_font_size(&self) -> f32 {
        self.terminal.font_size
    }

    pub(crate) fn open_reader_link(&mut self, pane: PaneId, url: &str, cx: &mut Context<Self>) {
        self.open_terminal_link(pane, Target::Url(url.to_owned()), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use muxy_protocol::{Color, Style};

    fn row(index: u16, text: &str) -> Row {
        Row {
            index,
            runs: vec![Run {
                text: text.to_owned(),
                width: u16::try_from(text.chars().count()).unwrap_or(u16::MAX),
                style: Style::default(),
            }],
        }
    }

    #[test]
    fn a_history_page_renders_as_markdown_blocks() {
        let lines = [
            "## Result",
            "This paragraph was w",
            "rapped by the termin",
            "al, then a new line.",
            "",
            "Wrapped near a spot",
            "here.",
            "",
            "- first",
            "  - nested",
            "- second",
            "",
            "```rust",
            "fn main() {}",
            "```",
            "╭────╮",
            "Rule \"Glob(*)\" adds nothing; \"Glob\" alone allows every path, *.rs too.",
        ];
        let mut rows: Vec<Row> = lines
            .iter()
            .zip(0..)
            .map(|(line, index)| row(index, line))
            .collect();
        rows.push(Row {
            index: 17,
            runs: vec![
                Run {
                    text: "error".into(),
                    width: 5,
                    style: Style {
                        fg: Color::Indexed(1),
                        bold: true,
                        ..Style::default()
                    },
                },
                Run {
                    text: ": **failed** and *again*".into(),
                    width: 24,
                    style: Style::default(),
                },
            ],
        });
        let page = HistoryPage {
            continued: Some(vec![2, 3, 6]),
            prompts: Vec::new(),
            rows,
            next: None,
            total_rows: 18,
            screen: None,
            links: None,
            graphics: None,
        };

        let rows = lines_of(page);
        let parsed = document(&rows, 20, false);

        let shown: Vec<(Kind, usize, &str)> = parsed
            .blocks
            .iter()
            .map(|block| (block.kind.clone(), block.depth, block.text.as_ref()))
            .collect();
        assert_eq!(
            shown,
            [
                (Kind::Heading(2), 0, "Result"),
                (
                    Kind::Text,
                    0,
                    "This paragraph was wrapped by the terminal, then a new line."
                ),
                (Kind::Text, 0, "Wrapped near a spot here."),
                (Kind::Item("•".into()), 1, "first"),
                (Kind::Item("•".into()), 2, "nested"),
                (Kind::Item("•".into()), 1, "second"),
                (Kind::Code, 0, "fn main() {}"),
                (Kind::Plain, 0, "╭────╮"),
                (
                    Kind::Text,
                    0,
                    "Rule \"Glob(*)\" adds nothing; \"Glob\" alone allows every path, *.rs too. error: failed and again"
                ),
            ]
        );
        let marked: Vec<_> = parsed.blocks[8]
            .marks
            .iter()
            .map(|(_, mark)| *mark)
            .collect();
        assert_eq!(
            marked,
            [
                Mark {
                    bold: true,
                    ..Mark::default()
                },
                Mark {
                    italic: true,
                    ..Mark::default()
                },
            ]
        );
    }

    #[test]
    fn copying_the_reading_view_gives_its_text_without_markup() {
        let lines: Vec<Line> = [
            "# Title",
            "Some **bold** and `code`.",
            "",
            "- one",
            "  - two",
            "",
            "> quoted",
            "",
            "```",
            "a",
            "b",
            "```",
        ]
        .iter()
        .zip(0..)
        .map(|(line, index)| (row(index, line).runs, false))
        .collect();

        let parsed = document(&lines, 80, false);

        assert_eq!(
            parsed.plain_text(),
            "Title\n\nSome bold and code.\n\n• one\n  • two\n\n> quoted\n\na\nb"
        );
        let code = parsed
            .blocks
            .iter()
            .position(|block| block.kind == Kind::Code)
            .expect("code");
        assert_eq!(parsed.code_at(code), "a\nb");
    }

    fn lines_of(page: HistoryPage) -> Vec<Line> {
        lines(page.rows, page.continued.as_deref(), 0)
    }
}
