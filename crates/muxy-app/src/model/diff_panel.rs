use super::{AppModel, Work};
use gpui::{AppContext as _, Context, ListAlignment, ListState, Pixels, px};
use muxy_app_core::{DiffSelection, DiffSettings, Tab, TabId};
use muxy_protocol::{
    ErrorCode, GitAction, GitBranchChanges, GitChangedFile, GitFileVersionsRequest, GitReply,
    GitRequest, ProjectId, ServerPath,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub(crate) use compare::{Comparison, Line, Reveal, Row, change_start, lines};
pub(crate) use files::Entry;
pub(crate) use highlight::{Role, Spans};

pub(crate) mod compare;
mod files;
pub(crate) mod find;
mod highlight;
pub(crate) mod selection;
#[cfg(test)]
mod tests;

pub(crate) struct DiffPanel {
    pub(crate) pinned: Option<ServerPath>,
    source: Option<(ProjectId, ServerPath)>,
    pending: bool,
    stale: bool,
    pub(crate) content: DiffContent,
    pub(crate) file: FileContent,
    requested: Option<GitFileVersionsRequest>,
    pub(crate) list: ListState,
    pub(crate) shown: std::cell::RefCell<Option<Shown>>,
    pub(crate) scroll_x: Rc<std::cell::Cell<Pixels>>,
    pub(crate) width: Rc<std::cell::Cell<f32>>,
    pub(crate) closed: HashSet<String>,
    pub(crate) hidden: Vec<std::ops::Range<u32>>,
    pub(crate) flash: Option<u32>,
    pub(crate) focus: Option<gpui::FocusHandle>,
    pub(crate) files_scroll: gpui::UniformListScrollHandle,
    pub(crate) height: Rc<std::cell::Cell<f32>>,
    pub(crate) code_focus: Option<gpui::FocusHandle>,
    pub(crate) lines_bounds: Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    pub(crate) dragging: Rc<std::cell::Cell<bool>>,
    pub(crate) scrolling_x: Rc<std::cell::Cell<Option<usize>>>,
    pub(crate) scrollbars_hovered: Rc<std::cell::Cell<bool>>,
    pub(crate) scrollbars_until: Rc<std::cell::Cell<Option<std::time::Instant>>>,
    pub(crate) image_area: Rc<std::cell::Cell<gpui::Size<Pixels>>>,
    pub(crate) revealed: std::cell::RefCell<Option<(String, Pixels)>>,
    pub(crate) find_input: Option<gpui::Entity<muxy_ui::text_input::TextInput>>,
    find_subscription: Option<gpui::Subscription>,
    found: std::cell::RefCell<Option<(FoundKey, Rc<[find::Match]>)>>,
}

type FoundKey = (*const Comparison, bool, String, find::Options);

const EXACT_BUDGET: std::time::Duration = std::time::Duration::from_secs(1);

pub(crate) struct Shown {
    pub(crate) inline: bool,
    pub(crate) comparison: std::rc::Weak<Comparison>,
    pub(crate) lines: Rc<[Line]>,
}

impl DiffPanel {
    pub(crate) fn loading(&self) -> bool {
        self.pending
    }

    pub(crate) fn file_loading(&self) -> bool {
        self.requested.is_some() || matches!(&self.file, FileContent::Ready(view) if view.computing)
    }

    pub(crate) fn folder(&self) -> Option<String> {
        let path = self
            .pinned
            .as_ref()
            .or(self.source.as_ref().map(|(_, path)| path))?;
        let path = String::from_utf8_lossy(&path.0);
        let path = path.trim_end_matches('/');
        Some(path.rsplit('/').next().unwrap_or(path).to_owned())
    }

    fn collapse(&mut self, expanded: bool) {
        self.hidden = match &self.file {
            FileContent::Ready(view) if !expanded && !view.comparison.changes.is_empty() => {
                compare::hidden_regions(&view.comparison.side_by_side)
            }
            _ => Vec::new(),
        };
    }
}

impl Default for DiffPanel {
    fn default() -> Self {
        Self {
            pinned: None,
            source: None,
            pending: false,
            stale: false,
            content: DiffContent::default(),
            file: FileContent::default(),
            requested: None,
            list: ListState::new(0, ListAlignment::Top, px(200.0)),
            shown: std::cell::RefCell::default(),
            scroll_x: Rc::default(),
            image_area: Rc::default(),
            width: Rc::default(),
            closed: HashSet::new(),
            hidden: Vec::new(),
            flash: None,
            focus: None,
            files_scroll: gpui::UniformListScrollHandle::new(),
            height: Rc::default(),
            code_focus: None,
            lines_bounds: Rc::default(),
            dragging: Rc::default(),
            scrolling_x: Rc::default(),
            scrollbars_hovered: Rc::default(),
            scrollbars_until: Rc::default(),
            find_input: None,
            find_subscription: None,
            found: std::cell::RefCell::default(),
            revealed: std::cell::RefCell::default(),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) enum DiffContent {
    #[default]
    Loading,
    NotRepository,
    Failed(String),
    Ready(Rc<GitBranchChanges>),
}

#[derive(Clone, Default)]
pub(crate) enum FileContent {
    #[default]
    Loading,
    Failed(String),
    Ready(FileView),
    Binary(BinaryView),
}

#[derive(Clone)]
pub(crate) struct BinaryView {
    pub(crate) request: GitFileVersionsRequest,
    pub(crate) old: Option<Version>,
    pub(crate) new: Option<Version>,
}

type Zoomed = (u32, std::sync::Arc<gpui::RenderImage>);

#[derive(Clone)]
pub(crate) struct Version {
    pub(crate) size: Option<u64>,
    pub(crate) image: Option<(std::sync::Arc<gpui::Image>, (u32, u32))>,
    zoomed: std::sync::Arc<std::sync::Mutex<Option<Zoomed>>>,
}

impl Version {
    pub(crate) fn zoomed(&self, factor: u32) -> Option<std::sync::Arc<gpui::RenderImage>> {
        let mut cache = self.zoomed.lock().ok()?;
        if let Some((cached, zoomed)) = &*cache
            && *cached == factor
        {
            return Some(std::sync::Arc::clone(zoomed));
        }
        let (source, (width, height)) = self.image.as_ref()?;
        let mut pixels = image::imageops::resize(
            &image::load_from_memory(source.bytes()).ok()?.into_rgba8(),
            width * factor,
            height * factor,
            image::imageops::FilterType::Nearest,
        );
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let zoomed = std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)]));
        *cache = Some((factor, std::sync::Arc::clone(&zoomed)));
        Some(zoomed)
    }
}

fn version(text: Option<&String>, bytes: Option<Vec<u8>>, size: Option<u64>) -> Option<Version> {
    if text.is_none() && size.is_none() {
        return None;
    }
    let image = bytes.and_then(|bytes| {
        let format = match image::guess_format(&bytes).ok()? {
            image::ImageFormat::Png => gpui::ImageFormat::Png,
            image::ImageFormat::Jpeg => gpui::ImageFormat::Jpeg,
            image::ImageFormat::Gif => gpui::ImageFormat::Gif,
            image::ImageFormat::WebP => gpui::ImageFormat::Webp,
            _ => return None,
        };
        let size = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()?;
        Some((
            std::sync::Arc::new(gpui::Image::from_bytes(format, bytes)),
            size,
        ))
    });
    Some(Version {
        size,
        image,
        zoomed: std::sync::Arc::default(),
    })
}

#[derive(Clone)]
pub(crate) struct FileView {
    pub(crate) request: GitFileVersionsRequest,
    pub(crate) comparison: Rc<Comparison>,
    pub(crate) spans: Option<Rc<[Vec<Spans>; 2]>>,
    pub(crate) widest: usize,
    pub(crate) computing: bool,
}

pub(crate) fn display_path(file: &GitChangedFile) -> String {
    file.new_path
        .as_ref()
        .or(file.old_path.as_ref())
        .map(|path| String::from_utf8_lossy(&path.0).into_owned())
        .unwrap_or_default()
}

pub(crate) fn selected<'a>(
    changes: &'a GitBranchChanges,
    settings: &DiffSettings,
) -> Option<&'a GitChangedFile> {
    settings
        .file
        .as_ref()
        .and_then(|path| {
            changes
                .files
                .iter()
                .find(|file| display_path(file) == *path)
        })
        .or_else(|| changes.files.first())
}

fn versions_request(changes: &GitBranchChanges, file: &GitChangedFile) -> GitFileVersionsRequest {
    GitFileVersionsRequest {
        directory: changes.worktree.clone(),
        base: changes.base.clone(),
        tree: changes.tree.clone(),
        old_path: file.old_path.clone(),
        new_path: file.new_path.clone(),
    }
}

fn outdated(error: &muxy_client::ClientError) -> bool {
    matches!(error, muxy_client::ClientError::Server(error) if error.code == ErrorCode::Unsupported)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DiffToggle {
    Wrap,
    Moves,
    Whitespace,
    Unchanged,
    Inline,
    ImageSize,
    Tree,
}

impl AppModel {
    pub(crate) fn toggle_diff_setting(
        &mut self,
        tab: TabId,
        toggle: DiffToggle,
        cx: &mut Context<Self>,
    ) {
        self.edit_diff_settings(
            tab,
            |settings| match toggle {
                DiffToggle::Wrap => settings.wrap = !settings.wrap,
                DiffToggle::Moves => settings.hide_moves = !settings.hide_moves,
                DiffToggle::Whitespace => settings.whitespace = !settings.whitespace,
                DiffToggle::Unchanged => settings.expanded = !settings.expanded,
                DiffToggle::Inline => settings.inline = !settings.inline,
                DiffToggle::ImageSize => settings.image_zoomed = !settings.image_zoomed,
                DiffToggle::Tree => settings.tree = !settings.tree,
            },
            cx,
        );
    }

    pub(crate) fn toggle_diff_panel(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if self.edit_tab(|state| state.toggle_diff_panel(tab), cx) {
            self.sync_diff_panels(cx);
        }
    }

    pub(crate) fn edit_diff_settings(
        &mut self,
        tab: TabId,
        edit: impl FnOnce(&mut DiffSettings),
        cx: &mut Context<Self>,
    ) {
        let Some(mut settings) = self.tab(tab).map(|tab| tab.diff.clone()) else {
            return;
        };
        let expanded = settings.expanded;
        let layout = (settings.inline, settings.whitespace, settings.file.clone());
        edit(&mut settings);
        if layout != (settings.inline, settings.whitespace, settings.file.clone()) {
            settings.selection = None;
        }
        if expanded != settings.expanded
            && let Some(panel) = self.diff_panels.get_mut(&tab)
        {
            panel.collapse(settings.expanded);
        }
        if self.edit_tab(|state| state.set_diff_settings(tab, settings), cx) {
            self.sync_diff_file(tab, cx);
            cx.notify();
        }
    }

    pub(crate) fn select_diff_file(&mut self, tab: TabId, index: usize, cx: &mut Context<Self>) {
        let Some(DiffContent::Ready(changes)) =
            self.diff_panels.get(&tab).map(|panel| &panel.content)
        else {
            return;
        };
        let Some(path) = changes.files.get(index).map(display_path) else {
            return;
        };
        if let Some(panel) = self.diff_panels.get(&tab) {
            panel.shown.replace(None);
        }
        self.edit_diff_settings(
            tab,
            |settings| {
                settings.file = Some(path);
                settings.change = None;
            },
            cx,
        );
    }

    fn shown_diff(&self, tab: TabId) -> Option<(Rc<Comparison>, bool)> {
        let panel = self.diff_panels.get(&tab)?;
        let FileContent::Ready(view) = &panel.file else {
            return None;
        };
        let inline = panel.shown.borrow().as_ref()?.inline;
        Some((Rc::clone(&view.comparison), inline))
    }

    pub(crate) fn select_diff(
        &mut self,
        tab: TabId,
        (old, row, column): (bool, u32, u32),
        clicks: usize,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((comparison, inline)) = self.shown_diff(tab) else {
            return;
        };
        let rows = if inline {
            &comparison.inline
        } else {
            &comparison.side_by_side
        };
        let Some(line) = rows.get(row as usize).copied() else {
            return;
        };
        let current = self
            .tab(tab)
            .and_then(|tab| tab.diff.selection)
            .filter(|selection| selection.inline == inline && selection.old == old);
        let at = [row, column];
        let selection = match (clicks, current) {
            (1, Some(current)) if extend => DiffSelection {
                head: at,
                ..current
            },
            (2, _) => {
                let text = selection::text(&comparison, line, old, inline).unwrap_or_default();
                let word = selection::word(text, column as usize);
                DiffSelection {
                    old,
                    inline,
                    anchor: [row, word.start],
                    head: [row, word.end],
                }
            }
            (3.., _) => DiffSelection {
                old,
                inline,
                anchor: [row, 0],
                head: [row + 1, 0],
            },
            _ => DiffSelection {
                old,
                inline,
                anchor: at,
                head: at,
            },
        };
        self.edit_diff_settings(tab, |settings| settings.selection = Some(selection), cx);
    }

    pub(crate) fn drag_diff_selection(
        &mut self,
        tab: TabId,
        row: u32,
        column: u32,
        cx: &mut Context<Self>,
    ) {
        let Some(mut selection) = self.tab(tab).and_then(|tab| tab.diff.selection) else {
            return;
        };
        if selection.head != [row, column] {
            selection.head = [row, column];
            self.edit_diff_settings(tab, |settings| settings.selection = Some(selection), cx);
        }
    }

    pub(crate) fn select_all_diff(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some((comparison, inline)) = self.shown_diff(tab) else {
            return;
        };
        let old = self
            .tab(tab)
            .and_then(|tab| tab.diff.selection)
            .is_some_and(|selection| selection.old);
        let rows = if inline {
            comparison.inline.len()
        } else {
            comparison.side_by_side.len()
        };
        let last = u32::try_from(rows.saturating_sub(1)).unwrap_or(u32::MAX);
        let selection = DiffSelection {
            old,
            inline,
            anchor: [0, 0],
            head: [last, u32::MAX],
        };
        self.edit_diff_settings(tab, |settings| settings.selection = Some(selection), cx);
    }

    pub(crate) fn diff_selection_text(&self, tab: TabId) -> Option<String> {
        let (comparison, inline) = self.shown_diff(tab)?;
        let selection =
            self.tab(tab)?.diff.selection.filter(|selection| {
                selection.inline == inline && selection.anchor != selection.head
            })?;
        let rows = if inline {
            &comparison.inline
        } else {
            &comparison.side_by_side
        };
        let hidden = &self.diff_panels.get(&tab)?.hidden;
        Some(selection::copied(
            &comparison,
            rows,
            hidden,
            &selection,
            inline,
        ))
    }

    fn create_diff_find(&mut self, tab: TabId, query: &str, cx: &mut Context<Self>) {
        let style = muxy_ui::text_input::InputStyle::compact(&self.theme, &self.metrics);
        let query = query.to_owned();
        let input = cx.new(|cx| {
            muxy_ui::text_input::TextInput::new(style, cx)
                .with_placeholder_key(muxy_ui::l10n::tr_key!("Find in diff…"))
                .with_accessible_label(muxy_ui::l10n::tr_key!("Find in diff…"))
                .with_key_context(muxy_ui::text_input::SEARCH_CONTEXT)
                .with_text(query)
        });
        let subscription = cx.subscribe(&input, move |model, input, event, cx| match event {
            muxy_ui::text_input::InputEvent::Changed => {
                let query = input.read(cx).text().to_owned();
                model.edit_diff_settings(
                    tab,
                    |settings| {
                        settings.find = Some(query);
                        settings.find_match = None;
                    },
                    cx,
                );
                model.step_diff_find(tab, false, cx);
            }
            muxy_ui::text_input::InputEvent::Submitted => model.step_diff_find(tab, false, cx),
            muxy_ui::text_input::InputEvent::Cancelled => model.close_diff_find(tab, cx),
        });
        if let Some(panel) = self.diff_panels.get_mut(&tab) {
            panel.find_input = Some(input);
            panel.find_subscription = Some(subscription);
        }
    }

    pub(crate) fn focused_diff(&self, window: &gpui::Window, cx: &gpui::App) -> Option<TabId> {
        self.diff_panels.iter().find_map(|(tab, panel)| {
            let focused = |focus: Option<&gpui::FocusHandle>| {
                focus.is_some_and(|focus| focus.contains_focused(window, cx))
            };
            (focused(panel.focus.as_ref())
                || focused(panel.code_focus.as_ref())
                || panel.find_input.as_ref().is_some_and(|input| {
                    gpui::Focusable::focus_handle(input.read(cx), cx).contains_focused(window, cx)
                }))
            .then_some(*tab)
        })
    }

    pub(crate) fn open_diff_find(
        &mut self,
        tab: TabId,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let query = self
            .diff_selection_text(tab)
            .filter(|text| !text.contains('\n'))
            .or_else(|| self.tab(tab).and_then(|tab| tab.diff.find.clone()))
            .unwrap_or_default();
        if self
            .diff_panels
            .get(&tab)
            .is_some_and(|panel| panel.find_input.is_none())
        {
            self.create_diff_find(tab, &query, cx);
        }
        let Some(input) = self
            .diff_panels
            .get(&tab)
            .and_then(|panel| panel.find_input.clone())
        else {
            return;
        };
        input.update(cx, |input, cx| {
            if input.text() != query && !query.is_empty() {
                input.set_text(query.clone(), cx);
            }
            input.select_all_text(cx);
        });
        gpui::Focusable::focus_handle(input.read(cx), cx).focus(window);
        self.edit_diff_settings(tab, |settings| settings.find = Some(query), cx);
    }

    pub(crate) fn close_diff_find(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(panel) = self.diff_panels.get_mut(&tab) else {
            return;
        };
        panel.find_input = None;
        panel.find_subscription = None;
        let code = panel.code_focus.clone();
        let window = self.window;
        cx.defer(move |cx| {
            if let Some(code) = code {
                let _ = window.update(cx, |_, window, _| window.focus(&code));
            }
        });
        self.edit_diff_settings(
            tab,
            |settings| {
                settings.find = None;
                settings.find_match = None;
            },
            cx,
        );
    }

    pub(crate) fn toggle_diff_find(
        &mut self,
        tab: TabId,
        option: crate::views::terminal::find::FindOption,
        cx: &mut Context<Self>,
    ) {
        use crate::views::terminal::find::FindOption;
        self.edit_diff_settings(
            tab,
            |settings| {
                match option {
                    FindOption::Case => settings.find_case = !settings.find_case,
                    FindOption::Word => settings.find_word = !settings.find_word,
                    FindOption::Regex => settings.find_regex = !settings.find_regex,
                }
                settings.find_match = None;
            },
            cx,
        );
    }

    pub(crate) fn diff_matches(&self, tab: TabId) -> Option<Rc<[find::Match]>> {
        let settings = &self.tab(tab)?.diff;
        let query = settings.find.clone().filter(|query| !query.is_empty())?;
        let (comparison, inline) = self.shown_diff(tab)?;
        let panel = self.diff_panels.get(&tab)?;
        let options = find::Options {
            case: settings.find_case,
            word: settings.find_word,
            regex: settings.find_regex,
        };
        let key = (Rc::as_ptr(&comparison), inline, query.clone(), options);
        if let Some((cached, found)) = &*panel.found.borrow()
            && *cached == key
        {
            return Some(Rc::clone(found));
        }
        let rows = if inline {
            &comparison.inline
        } else {
            &comparison.side_by_side
        };
        let found: Rc<[find::Match]> =
            find::matches(&comparison, rows, inline, &query, options).into();
        panel.found.replace(Some((key, Rc::clone(&found))));
        Some(found)
    }

    pub(crate) fn step_diff_find(&mut self, tab: TabId, previous: bool, cx: &mut Context<Self>) {
        let Some(found) = self.diff_matches(tab) else {
            cx.notify();
            return;
        };
        let Some(count) = u32::try_from(found.len()).ok().filter(|count| *count > 0) else {
            cx.notify();
            return;
        };
        let current = self.tab(tab).and_then(|tab| tab.diff.find_match);
        let next = match current.filter(|current| *current < count) {
            Some(current) if previous => (current + count - 1) % count,
            Some(current) => (current + 1) % count,
            None => {
                let top = self.diff_panels.get(&tab).and_then(|panel| {
                    let shown = panel.shown.borrow();
                    match shown
                        .as_ref()?
                        .lines
                        .get(panel.list.logical_scroll_top().item_ix)?
                    {
                        Line::Row(row, _) => Some(*row),
                        Line::Hidden(_) => None,
                    }
                });
                found
                    .iter()
                    .position(|found| top.is_none_or(|top| found.row >= top))
                    .and_then(|index| u32::try_from(index).ok())
                    .unwrap_or(0)
            }
        };
        self.edit_diff_settings(tab, |settings| settings.find_match = Some(next), cx);
        self.reveal_diff_match(tab, cx);
    }

    pub(crate) fn reveal_diff_match(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let current = self.tab(tab).and_then(|tab| tab.diff.find_match);
        let Some(found) =
            current.and_then(|current| self.diff_matches(tab)?.get(current as usize).cloned())
        else {
            return;
        };
        self.reveal_diff_row(tab, found.row, cx);
        self.reveal_diff_columns(tab, found.row, found.old, found.range, cx);
    }

    fn reveal_diff_columns(
        &mut self,
        tab: TabId,
        row: u32,
        old: bool,
        bytes: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let (window, model) = (self.window, cx.entity().downgrade());
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                model.update(cx, |model, cx| {
                    model.scroll_diff_to_columns(tab, (row, old, bytes), window, cx);
                })
            });
        });
    }

    pub(crate) fn diff_find_space(&self, tab: TabId) -> Pixels {
        let finding = self.tab(tab).is_some_and(|tab| tab.diff.find.is_some())
            && self
                .diff_panels
                .get(&tab)
                .is_some_and(|panel| panel.find_input.is_some());
        let m = self.metrics;
        if finding {
            m.control_medium() + m.spacing2() * 3.0 + px(4.0)
        } else {
            px(0.0)
        }
    }

    pub(crate) fn reveal_diff_row(&mut self, tab: TabId, row: u32, cx: &mut Context<Self>) {
        let Some((comparison, inline)) = self.shown_diff(tab) else {
            return;
        };
        let rows = if inline {
            &comparison.inline
        } else {
            &comparison.side_by_side
        };
        let Some(line) = rows.get(row as usize).copied() else {
            return;
        };
        let folded = self.diff_panels.get(&tab).and_then(|panel| {
            let old = line.old.filter(|_| line.change.is_none())?;
            panel
                .hidden
                .iter()
                .find(|region| region.contains(&old))
                .map(|region| region.start)
        });
        if let Some(start) = folded {
            self.reveal_diff_lines(tab, start, Reveal::All, cx);
        }
        let row_height = (self.terminal_font_size() * 1.4).round().max(1.0);
        let spacer = self.diff_find_space(tab);
        let Some(panel) = self.diff_panels.get(&tab) else {
            return;
        };
        let lines = lines(rows, &panel.hidden);
        if let Some(index) = lines
            .iter()
            .position(|line| matches!(line, Line::Row(index, _) if *index == row))
            .filter(|index| {
                folded.is_some() || !fully_shown(&panel.list, spacer, *index..*index + 1)
            })
        {
            let shown = panel.list.viewport_bounds().size.height;
            let fits = (f32::from(shown) / row_height / 2.0).max(1.0);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "Half a viewport of rows"
            )]
            let above = fits as usize;
            panel.list.scroll_to(gpui::ListOffset {
                item_ix: index.saturating_sub(above),
                offset_in_item: px(0.0),
            });
        }
        cx.notify();
    }

    pub(crate) fn jump_to_move(
        &mut self,
        tab: TabId,
        index: usize,
        to_new: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((comparison, inline)) = self.shown_diff(tab) else {
            return;
        };
        let Some(moved) = comparison.moves.get(index) else {
            return;
        };
        let rows = if inline {
            &comparison.inline
        } else {
            &comparison.side_by_side
        };
        let line = comparison.label_line(moved, !to_new);
        let target = rows.iter().position(|row| {
            row.change.is_some()
                && if to_new {
                    row.new == Some(line)
                } else {
                    row.old == Some(line)
                }
        });
        let Some(row) = target.and_then(|row| u32::try_from(row).ok()) else {
            return;
        };
        let text = selection::text(&comparison, rows[row as usize], !to_new, inline);
        let lead = text.map_or(0, |text| text.len() - text.trim_start().len());
        self.reveal_diff_row(tab, row, cx);
        self.reveal_diff_columns(tab, row, !to_new, lead..lead, cx);
    }

    pub(crate) fn diff_file_location(&self, tab: TabId) -> Option<std::path::PathBuf> {
        let panel = self.diff_panels.get(&tab)?;
        let (project, _) = panel.source.as_ref()?;
        if !self.project_server_or_local(*project).is_local() {
            return None;
        }
        let DiffContent::Ready(changes) = &panel.content else {
            return None;
        };
        let settings = &self.tab(tab)?.diff;
        let path = selected(changes, settings)?.new_path.as_ref()?;
        let directory = changes.worktree.to_path_buf().ok()?;
        Some(directory.join(path.to_path_buf().ok()?))
    }

    pub(crate) fn retry_diff(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(panel) = self.diff_panels.get_mut(&tab) else {
            return;
        };
        if matches!(panel.content, DiffContent::Ready(_)) {
            panel.requested = None;
            panel.file = FileContent::Loading;
            self.sync_diff_file(tab, cx);
        } else {
            panel.source = None;
            panel.content = DiffContent::Loading;
            self.sync_diff_panels(cx);
        }
        cx.notify();
    }

    pub(crate) fn compute_diff_exactly(
        &mut self,
        tab: TabId,
        budget: Option<std::time::Duration>,
        cx: &mut Context<Self>,
    ) {
        let Some(FileContent::Ready(view)) =
            self.diff_panels.get_mut(&tab).map(|panel| &mut panel.file)
        else {
            return;
        };
        view.computing = true;
        let request = view.request.clone();
        let comparison = Rc::clone(&view.comparison);
        let (old, new, ignore_whitespace) = (
            comparison.old.join("\n"),
            comparison.new.join("\n"),
            comparison.ignore_whitespace,
        );
        let computed = cx.background_spawn(async move {
            let deadline = budget.map(|budget| std::time::Instant::now() + budget);
            Comparison::exact(&old, &new, ignore_whitespace, deadline)
        });
        cx.spawn(async move |model, cx| {
            let full = computed.await.map(Rc::new);
            let _ = model.update(cx, |model, cx| {
                let expanded = model.tab(tab).is_some_and(|tab| tab.diff.expanded);
                if let Some(panel) = model.diff_panels.get_mut(&tab)
                    && let FileContent::Ready(view) = &mut panel.file
                    && view.request == request
                    && Rc::ptr_eq(&view.comparison, &comparison)
                {
                    view.computing = false;
                    if let Some(full) = full {
                        view.comparison = full;
                        panel.shown.replace(None);
                        panel.collapse(expanded);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn diff_reading_line(&self, tab: TabId) -> Option<u32> {
        let panel = self.diff_panels.get(&tab)?;
        let shown = panel.shown.borrow();
        let lines = &shown.as_ref()?.lines;
        let selected = self.tab(tab)?.diff.selection.and_then(|selection| {
            lines
                .iter()
                .position(|line| matches!(line, Line::Row(row, _) if *row == selection.head[0]))
        });
        let index = selected.unwrap_or_else(|| panel.list.logical_scroll_top().item_ix);
        Some(compare::file_line(lines, index)).filter(|line| *line != u32::MAX)
    }

    pub(crate) fn open_diff_file(&mut self, tab: TabId, line: Option<u32>, cx: &mut Context<Self>) {
        let Some(path) = self.diff_file_location(tab) else {
            return;
        };
        let Some(app) = self
            .default_project_app()
            .map(|listed| listed.app.id.clone())
        else {
            return;
        };
        let Some(DiffContent::Ready(changes)) =
            self.diff_panels.get(&tab).map(|panel| &panel.content)
        else {
            return;
        };
        let Ok(directory) = changes.worktree.to_path_buf() else {
            return;
        };
        let target = muxy_app_core::opener::FileLocation {
            path,
            line: line.map(|line| line + 1),
            column: None,
        };
        self.open_location_with(directory, target, app, cx);
    }

    pub(crate) fn step_diff_file(&mut self, tab: TabId, forward: bool, cx: &mut Context<Self>) {
        let Some(settings) = self.tab(tab).map(|tab| tab.diff.clone()) else {
            return;
        };
        let Some(DiffContent::Ready(changes)) =
            self.diff_panels.get(&tab).map(|panel| &panel.content)
        else {
            return;
        };
        let paths: Vec<String> = changes.files.iter().map(display_path).collect();
        let order = files::order(&paths, settings.tree);
        let current = selected(changes, &settings)
            .map(display_path)
            .and_then(|path| order.iter().position(|index| paths[*index] == path));
        let Some(last) = order.len().checked_sub(1) else {
            return;
        };
        let next = match (current, forward) {
            (None, _) => 0,
            (Some(current), true) => (current + 1).min(last),
            (Some(current), false) => current.saturating_sub(1),
        };
        self.select_diff_file(tab, order[next], cx);
    }

    pub(crate) fn step_active_diff_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            self.step_diff_change(tab, forward, cx);
        }
    }

    pub(crate) fn step_diff_change(&mut self, tab: TabId, forward: bool, cx: &mut Context<Self>) {
        let Some(current) = self.tab(tab).map(|tab| tab.diff.change) else {
            return;
        };
        let spacer = self.diff_find_space(tab);
        let Some(panel) = self.diff_panels.get_mut(&tab) else {
            return;
        };
        let next = {
            let shown = panel.shown.borrow();
            let (FileContent::Ready(view), Some(shown)) = (&panel.file, &*shown) else {
                return;
            };
            let top = panel.list.logical_scroll_top().item_ix;
            let count = view.comparison.changes.len();
            let Some(next) = compare::step_change(&shown.lines, count, current, top, forward)
            else {
                return;
            };
            if let Some(start) = change_start(&shown.lines, next) {
                let end = start
                    + shown.lines[start..]
                        .iter()
                        .take_while(
                            |line| matches!(line, Line::Row(_, row) if row.change == Some(next)),
                        )
                        .count();
                if !fully_shown(&panel.list, spacer, start..end) {
                    panel.list.scroll_to(gpui::ListOffset {
                        item_ix: start.saturating_sub(compare::CONTEXT),
                        offset_in_item: px(0.0),
                    });
                }
            }
            next
        };
        panel.flash = Some(next);
        if let Some((row, old, bytes)) = self.first_changed_word(tab, next) {
            self.reveal_diff_columns(tab, row, old, bytes, cx);
        }
        self.edit_diff_settings(tab, |settings| settings.change = Some(next), cx);
        cx.spawn(async move |model, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(700))
                .await;
            let _ = model.update(cx, |model, cx| {
                if let Some(panel) = model.diff_panels.get_mut(&tab)
                    && panel.flash == Some(next)
                {
                    panel.flash = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn first_changed_word(
        &self,
        tab: TabId,
        change: u32,
    ) -> Option<(u32, bool, std::ops::Range<usize>)> {
        let (comparison, inline) = self.shown_diff(tab)?;
        let rows = if inline {
            &comparison.inline
        } else {
            &comparison.side_by_side
        };
        let mut changed = (0_u32..)
            .zip(rows)
            .filter(|(_, row)| row.change == Some(change));
        let (first, first_row) = changed.clone().next()?;
        let word = changed.find_map(|(index, row)| {
            let old = row
                .old
                .and_then(|line| comparison.old_marks[line as usize].first());
            let new = row
                .new
                .and_then(|line| comparison.new_marks[line as usize].first());
            old.map(|range| (index, true, range.clone()))
                .or_else(|| new.map(|range| (index, false, range.clone())))
        });
        Some(word.unwrap_or((first, first_row.new.is_none(), 0..0)))
    }

    pub(crate) fn reveal_diff_lines(
        &mut self,
        tab: TabId,
        start: u32,
        how: Reveal,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.diff_panels.get_mut(&tab) else {
            return;
        };
        let FileContent::Ready(view) = &panel.file else {
            return;
        };
        let inline = panel
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|shown| shown.inline);
        let rows = if inline {
            &view.comparison.inline
        } else {
            &view.comparison.side_by_side
        };
        let before = lines(rows, &panel.hidden);
        let Some(index) = before
            .iter()
            .position(|line| matches!(line, Line::Hidden(region) if region.start == start))
        else {
            return;
        };
        compare::reveal(&mut panel.hidden, start, how);
        let after = lines(rows, &panel.hidden);
        panel
            .list
            .splice(index..index + 1, after.len() + 1 - before.len());
        cx.notify();
    }

    pub(crate) fn toggle_diff_folder(&mut self, tab: TabId, path: &str, cx: &mut Context<Self>) {
        if let Some(panel) = self.diff_panels.get_mut(&tab) {
            if !panel.closed.remove(path) {
                panel.closed.insert(path.to_owned());
            }
            cx.notify();
        }
    }

    pub(crate) fn diff_entries(&self, tab: &Tab) -> Vec<Entry> {
        match self.diff_panels.get(&tab.id) {
            Some(DiffPanel {
                content: DiffContent::Ready(changes),
                closed,
                ..
            }) => {
                let paths: Vec<String> = changes.files.iter().map(display_path).collect();
                files::entries(&paths, tab.diff.tree, closed)
            }
            _ => Vec::new(),
        }
    }

    pub(crate) fn select_diff_worktree(
        &mut self,
        tab: TabId,
        index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let directory = match (
            index,
            self.diff_panels.get(&tab).map(|panel| &panel.content),
        ) {
            (None, _) => None,
            (Some(index), Some(DiffContent::Ready(changes))) => {
                let Some(worktree) = changes.worktrees.get(index) else {
                    return;
                };
                Some(worktree.directory.clone())
            }
            _ => return,
        };
        self.pin_diff_panel(tab, directory, cx);
    }

    pub(crate) fn pin_diff_panel(
        &mut self,
        tab: TabId,
        directory: Option<ServerPath>,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.diff_panels.get_mut(&tab) {
            panel.pinned = directory;
            self.sync_diff_panels(cx);
            cx.notify();
        }
    }

    pub(super) fn shown_pane<'a>(&self, tab: &'a Tab) -> Option<&'a muxy_app_core::Pane> {
        let active = self
            .active_pane()
            .filter(|pane| tab.panes.iter().any(|candidate| candidate.id == *pane))
            .or_else(|| {
                tab.window
                    .as_ref()
                    .and_then(muxy_app_core::TabWindow::active_pane)
            });
        tab.displayed_pane(active)
    }

    fn diff_directory(&self, tab: &Tab, project: &std::path::Path, cx: &gpui::App) -> ServerPath {
        self.shown_pane(tab)
            .and_then(|pane| self.terminal(&pane.id))
            .and_then(|pane| pane.view.read(cx).directory())
            .and_then(|directory| ServerPath::from_path(&directory).ok())
            .or_else(|| ServerPath::from_path(project).ok())
            .unwrap_or(ServerPath(Vec::new()))
    }

    pub(crate) fn sync_diff_panels(&mut self, cx: &mut Context<Self>) {
        let open: Vec<(TabId, ProjectId, ServerPath)> = self
            .state
            .projects()
            .iter()
            .flat_map(|project| {
                project
                    .tabs
                    .iter()
                    .filter(|tab| tab.diff_panel)
                    .map(move |tab| (project, tab))
            })
            .map(|(project, tab)| {
                (
                    tab.id,
                    project.id,
                    self.diff_directory(tab, &project.directory, cx),
                )
            })
            .collect();
        self.diff_panels
            .retain(|tab, _| open.iter().any(|(open, _, _)| open == tab));
        for (tab, project, directory) in open {
            let query = self.tab(tab).and_then(|tab| tab.diff.find.clone());
            let panel = self.diff_panels.entry(tab).or_default();
            if panel.focus.is_none() {
                panel.focus = Some(cx.focus_handle());
                panel.code_focus = Some(cx.focus_handle());
            }
            if panel.find_input.is_none()
                && let Some(query) = query
            {
                self.create_diff_find(tab, &query, cx);
            }
            let panel = self.diff_panels.entry(tab).or_default();
            let source = (project, panel.pinned.clone().unwrap_or(directory));
            if panel.source.as_ref() != Some(&source) {
                panel.source = Some(source.clone());
                panel.content = DiffContent::Loading;
                self.request_diff(&source, cx);
            }
        }
        self.sync_diff_watches(cx);
    }

    fn sync_diff_watches(&mut self, cx: &mut Context<Self>) {
        let mut wanted: HashMap<ProjectId, Vec<ServerPath>> = HashMap::new();
        for panel in self.diff_panels.values() {
            if let (Some((project, _)), DiffContent::Ready(changes)) =
                (&panel.source, &panel.content)
            {
                let directories = wanted.entry(*project).or_default();
                if !directories.contains(&changes.worktree) {
                    directories.push(changes.worktree.clone());
                }
            }
        }
        let mut projects: Vec<ProjectId> = wanted
            .keys()
            .chain(self.diff_watches.keys())
            .copied()
            .collect();
        projects.sort_unstable();
        projects.dedup();
        for project in projects {
            let mut directories = wanted.remove(&project).unwrap_or_default();
            directories.sort_by(|left, right| left.0.cmp(&right.0));
            if self
                .diff_watches
                .get(&project)
                .map_or(directories.is_empty(), |watched| *watched == directories)
            {
                continue;
            }
            let server = self.project_server_or_local(project);
            if !self.ready(server)
                || !self.send(
                    server,
                    Work::Git(GitRequest {
                        project,
                        action: GitAction::WatchWorktrees(directories.clone()),
                    }),
                    cx,
                )
            {
                continue;
            }
            if directories.is_empty() {
                self.diff_watches.remove(&project);
            } else {
                self.diff_watches.insert(project, directories);
            }
        }
    }

    pub(super) fn forget_diff_panels(&mut self, server: muxy_app_core::ServerId) {
        let state = &self.state;
        self.diff_watches
            .retain(|project, _| state.project_server(*project) != Some(server));
        for panel in self.diff_panels.values_mut() {
            if panel
                .source
                .as_ref()
                .is_some_and(|(project, _)| state.project_server(*project) == Some(server))
            {
                panel.source = None;
                panel.pending = false;
                panel.stale = false;
            }
        }
    }

    pub(super) fn refresh_diff_panels(&mut self, project: ProjectId, cx: &mut Context<Self>) {
        let sources: Vec<_> = self
            .diff_panels
            .values()
            .filter_map(|panel| panel.source.clone())
            .filter(|(owner, _)| *owner == project)
            .collect();
        for source in sources {
            self.request_diff(&source, cx);
        }
    }

    fn request_diff(&mut self, source: &(ProjectId, ServerPath), cx: &mut Context<Self>) {
        let busy = self
            .diff_panels
            .values()
            .any(|panel| panel.pending && panel.source.as_ref() == Some(source));
        let (project, directory) = source.clone();
        let server = self.project_server_or_local(project);
        let sent = !busy
            && self.ready(server)
            && self.send(
                server,
                Work::Git(GitRequest {
                    project,
                    action: GitAction::BranchChanges {
                        directory: Some(directory),
                    },
                }),
                cx,
            );
        for panel in self
            .diff_panels
            .values_mut()
            .filter(|panel| panel.source.as_ref() == Some(source))
        {
            if busy {
                panel.pending = true;
                panel.stale = true;
            } else if sent {
                panel.pending = true;
            } else {
                panel.source = None;
            }
        }
    }

    pub(super) fn receive_diff(
        &mut self,
        request: &GitRequest,
        result: Result<GitReply, muxy_client::ClientError>,
        cx: &mut Context<Self>,
    ) {
        let GitAction::BranchChanges {
            directory: Some(directory),
        } = &request.action
        else {
            return;
        };
        let source = Some((request.project, directory.clone()));
        let content = match result {
            Ok(GitReply::BranchChanges(Some(changes))) => DiffContent::Ready(Rc::from(changes)),
            Ok(GitReply::BranchChanges(None)) => DiffContent::NotRepository,
            Ok(_) => DiffContent::Failed(muxy_ui::tr!("Unexpected reply").to_string()),
            Err(error) if outdated(&error) => DiffContent::Failed(
                muxy_ui::tr!(
                    "This server is older than the app. Restart the server to see the diff."
                )
                .to_string(),
            ),
            Err(error) => DiffContent::Failed(error.to_string()),
        };
        let mut again = false;
        let mut tabs = Vec::new();
        for (tab, panel) in self
            .diff_panels
            .iter_mut()
            .filter(|(_, panel)| panel.source == source)
        {
            panel.pending = false;
            again |= std::mem::take(&mut panel.stale);
            panel.content = content.clone();
            tabs.push(*tab);
        }
        for tab in tabs {
            self.sync_diff_file(tab, cx);
        }
        if again && let Some(source) = source {
            self.request_diff(&source, cx);
        }
        cx.notify();
    }

    fn sync_diff_file(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(settings) = self.tab(tab).map(|tab| tab.diff.clone()) else {
            return;
        };
        let Some(panel) = self.diff_panels.get_mut(&tab) else {
            return;
        };
        let DiffContent::Ready(changes) = &panel.content else {
            return;
        };
        let Some(file) = selected(changes, &settings) else {
            panel.requested = None;
            return;
        };
        let request = versions_request(changes, file);
        let shown = match &panel.file {
            FileContent::Ready(view) => {
                view.request == request && view.comparison.ignore_whitespace != settings.whitespace
            }
            FileContent::Binary(view) => view.request == request,
            _ => false,
        };
        if shown || panel.requested.as_ref() == Some(&request) {
            return;
        }
        if !matches!(&panel.file, FileContent::Ready(view) if view.request.new_path == request.new_path && view.request.old_path == request.old_path)
        {
            panel.file = FileContent::Loading;
        }
        panel.requested = Some(request.clone());
        let Some((project, _)) = panel.source.clone() else {
            return;
        };
        let server = self.project_server_or_local(project);
        let sent = self.ready(server)
            && self.send(
                server,
                Work::Git(GitRequest {
                    project,
                    action: GitAction::FileVersions(request),
                }),
                cx,
            );
        if !sent && let Some(panel) = self.diff_panels.get_mut(&tab) {
            panel.requested = None;
        }
    }

    pub(super) fn receive_file_versions(
        &mut self,
        request: &GitRequest,
        result: Result<GitReply, muxy_client::ClientError>,
        cx: &mut Context<Self>,
    ) {
        let GitAction::FileVersions(versions) = &request.action else {
            return;
        };
        let versions = versions.clone();
        let ignore_whitespace = self
            .diff_panels
            .iter()
            .find(|(_, panel)| panel.requested.as_ref() == Some(&versions))
            .and_then(|(tab, _)| self.tab(*tab))
            .is_none_or(|tab| !tab.diff.whitespace);
        let binary = self.diff_panels.values().any(|panel| {
            panel.requested.as_ref() == Some(&versions)
                && matches!(&panel.content, DiffContent::Ready(changes) if changes.files.iter().any(|file| {
                    file.binary && file.old_path == versions.old_path && file.new_path == versions.new_path
                }))
        });
        let failed = match result {
            Ok(GitReply::FileVersions(contents)) if binary => {
                let contents = *contents;
                let decoded = cx.background_spawn(async move {
                    BinaryView {
                        old: version(contents.old.as_ref(), contents.old_bytes, contents.old_size),
                        new: version(contents.new.as_ref(), contents.new_bytes, contents.new_size),
                        request: versions,
                    }
                });
                cx.spawn(async move |model, cx| {
                    let view = decoded.await;
                    let _ = model.update(cx, |model, cx| {
                        for panel in model.diff_panels.values_mut() {
                            if panel.requested.as_ref() == Some(&view.request) {
                                panel.requested = None;
                                panel.file = FileContent::Binary(view.clone());
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
                return;
            }
            Ok(GitReply::FileVersions(contents)) => {
                if self.keep_unchanged_file(&versions, &contents, ignore_whitespace, cx) {
                    return;
                }
                let path = versions
                    .new_path
                    .as_ref()
                    .or(versions.old_path.as_ref())
                    .map(|path| String::from_utf8_lossy(&path.0).into_owned())
                    .unwrap_or_default();
                let compared = cx.background_spawn(async move {
                    let old = contents.old.unwrap_or_default();
                    let new = contents.new.unwrap_or_default();
                    Comparison::new(&old, &new, ignore_whitespace)
                });
                cx.spawn(async move |model, cx| {
                    let comparison = Rc::new(compared.await);
                    let (old, new) = (comparison.old.clone(), comparison.new.clone());
                    let _ = model.update(cx, |model, cx| {
                        model.show_diff_file(&versions, &comparison, cx);
                    });
                    let old_path = path.clone();
                    let old =
                        cx.background_spawn(async move { highlight::highlight(&old_path, &old) });
                    let new = cx.background_spawn(async move { highlight::highlight(&path, &new) });
                    let (old, new) = (old.await, new.await);
                    let spans = old.zip(new).map(|(old, new)| [old, new]);
                    let _ = model.update(cx, |model, cx| {
                        model.highlight_diff_file(&versions, spans.map(Rc::new).as_ref(), cx);
                    });
                })
                .detach();
                return;
            }
            Ok(_) => muxy_ui::tr!("Unexpected reply").to_string(),
            Err(error) if outdated(&error) => muxy_ui::tr!(
                "This server is older than the app. Restart the server to see the diff."
            )
            .to_string(),
            Err(error) => error.to_string(),
        };
        for panel in self.diff_panels.values_mut() {
            if panel.requested.as_ref() == Some(&versions) {
                panel.requested = None;
                panel.file = FileContent::Failed(failed.clone());
            }
        }
        cx.notify();
    }

    fn keep_unchanged_file(
        &mut self,
        versions: &GitFileVersionsRequest,
        contents: &muxy_protocol::GitFileVersions,
        ignore_whitespace: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let same = |lines: &[String], text: Option<&String>| {
            let text = text.map_or("", String::as_str);
            lines.len() == text.lines().count() && lines.iter().map(String::as_str).eq(text.lines())
        };
        let Some(view) = self
            .diff_panels
            .values()
            .find_map(|panel| match &panel.file {
                FileContent::Ready(view)
                    if view.request.old_path == versions.old_path
                        && view.request.new_path == versions.new_path
                        && view.comparison.ignore_whitespace == ignore_whitespace
                        && same(&view.comparison.old, contents.old.as_ref())
                        && same(&view.comparison.new, contents.new.as_ref()) =>
                {
                    Some(view.clone())
                }
                _ => None,
            })
        else {
            return false;
        };
        for panel in self.diff_panels.values_mut() {
            if panel.requested.as_ref() == Some(versions) {
                panel.requested = None;
                panel.file = FileContent::Ready(FileView {
                    request: versions.clone(),
                    ..view.clone()
                });
            }
        }
        cx.notify();
        true
    }

    fn show_diff_file(
        &mut self,
        request: &GitFileVersionsRequest,
        comparison: &Rc<Comparison>,
        cx: &mut Context<Self>,
    ) {
        let widest = comparison
            .old
            .iter()
            .chain(&comparison.new)
            .map(|line| {
                line.chars()
                    .map(|character| if character == '\t' { 4 } else { 1 })
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        let expanded: Vec<TabId> = self
            .state
            .projects()
            .iter()
            .flat_map(|project| &project.tabs)
            .filter(|tab| tab.diff.expanded)
            .map(|tab| tab.id)
            .collect();
        let mut shown = Vec::new();
        for (tab, panel) in &mut self.diff_panels {
            if panel.requested.as_ref() == Some(request) {
                shown.push(*tab);
                panel.requested = None;
                panel.file = FileContent::Ready(FileView {
                    request: request.clone(),
                    comparison: Rc::clone(comparison),
                    spans: None,
                    widest,
                    computing: false,
                });
                panel.collapse(expanded.contains(tab));
            }
        }
        if comparison.stopped_early() {
            for tab in shown {
                self.compute_diff_exactly(tab, Some(EXACT_BUDGET), cx);
            }
        }
        cx.notify();
    }

    fn highlight_diff_file(
        &mut self,
        request: &GitFileVersionsRequest,
        spans: Option<&Rc<[Vec<Spans>; 2]>>,
        cx: &mut Context<Self>,
    ) {
        for panel in self.diff_panels.values_mut() {
            if let FileContent::Ready(view) = &mut panel.file
                && view.request == *request
            {
                view.spans = spans.cloned();
            }
        }
        cx.notify();
    }
}

pub(crate) fn lead(index: usize, spacer: Pixels) -> Pixels {
    if index == 0 { spacer } else { px(0.0) }
}

pub(crate) fn item_bounds(
    list: &ListState,
    spacer: Pixels,
    index: usize,
) -> Option<gpui::Bounds<Pixels>> {
    let mut bounds = list.bounds_for_item(index)?;
    bounds.origin.y += lead(index, spacer);
    bounds.size.height -= lead(index, spacer);
    Some(bounds)
}

fn fully_shown(list: &ListState, spacer: Pixels, items: std::ops::Range<usize>) -> bool {
    let viewport = list.viewport_bounds();
    let top = item_bounds(list, spacer, items.start);
    let bottom = items
        .end
        .checked_sub(1)
        .and_then(|end| item_bounds(list, spacer, end));
    top.zip(bottom).is_some_and(|(top, bottom)| {
        top.top() >= viewport.top() + spacer && bottom.bottom() <= viewport.bottom()
    })
}
