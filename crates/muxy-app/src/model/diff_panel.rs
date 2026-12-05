use super::{AppModel, Work};
use gpui::{Context, SharedString, UniformListScrollHandle};
use muxy_app_core::{Tab, TabId};
use muxy_protocol::{
    GitAction, GitPreviewFile, GitReply, GitRequest, GitTargetDiff, GitWorktree, ProjectId,
    ServerPath,
};
use std::collections::HashMap;
use std::rc::Rc;

pub(crate) const LINE_LIMIT: u32 = 20_000;
pub(crate) const FILE_LINE_LIMIT: usize = 1_000;

#[derive(Default)]
pub(crate) struct DiffPanel {
    pub(crate) pinned: Option<ServerPath>,
    source: Option<(ProjectId, ServerPath)>,
    pending: bool,
    stale: bool,
    pub(crate) content: DiffContent,
    pub(crate) scroll: UniformListScrollHandle,
}

#[derive(Clone, Default)]
pub(crate) enum DiffContent {
    #[default]
    Loading,
    NotRepository,
    Failed(String),
    Ready(Rc<DiffView>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RowKind {
    File(usize),
    Header,
    Hunk,
    Context,
    Added,
    Removed,
    Note,
}

pub(crate) struct Row {
    pub(crate) kind: RowKind,
    pub(crate) text: SharedString,
}

pub(crate) struct DiffView {
    pub(crate) worktree: ServerPath,
    pub(crate) branch: Option<String>,
    pub(crate) target: Option<String>,
    pub(crate) files: Vec<GitPreviewFile>,
    pub(crate) added: u64,
    pub(crate) removed: u64,
    pub(crate) rows: Vec<Row>,
    pub(crate) headers: Vec<Option<usize>>,
    pub(crate) widest: usize,
    pub(crate) worktrees: Vec<GitWorktree>,
}

impl DiffView {
    fn new(diff: GitTargetDiff) -> Self {
        let mut rows: Vec<Row> = (0..diff.files.len())
            .map(|index| Row {
                kind: RowKind::File(index),
                text: SharedString::default(),
            })
            .collect();
        let mut headers = vec![None; diff.files.len()];
        let mut file = None;
        let mut in_hunk = false;
        let mut shown = 0;
        let mut hidden = 0;
        let more = |rows: &mut Vec<Row>, hidden: &mut usize| {
            if *hidden > 0 {
                rows.push(Row {
                    kind: RowKind::Note,
                    text: muxy_ui::tr!("%lld more lines in this file", *hidden),
                });
                *hidden = 0;
            }
        };
        for line in diff.diff.diff.lines() {
            if line.starts_with("diff --git ") {
                more(&mut rows, &mut hidden);
                let index = file.map_or(0, |index: usize| index + 1);
                file = Some(index);
                in_hunk = false;
                shown = 0;
                if let Some(header) = headers.get_mut(index) {
                    *header = Some(rows.len());
                }
                rows.push(Row {
                    kind: RowKind::Header,
                    text: diff
                        .files
                        .get(index)
                        .map_or_else(
                            || line.trim_start_matches("diff --git ").to_owned(),
                            |file| String::from_utf8_lossy(&file.path.0).into_owned(),
                        )
                        .into(),
                });
                continue;
            }
            let kind = match line.as_bytes().first() {
                Some(b'@') if line.starts_with("@@ ") => {
                    in_hunk = true;
                    RowKind::Hunk
                }
                Some(b'+') if in_hunk => RowKind::Added,
                Some(b'-') if in_hunk => RowKind::Removed,
                Some(b' ') if in_hunk => RowKind::Context,
                Some(b'\\') if in_hunk => RowKind::Note,
                _ if line.starts_with("Binary files ") => RowKind::Note,
                _ => continue,
            };
            if shown >= FILE_LINE_LIMIT {
                hidden += 1;
                continue;
            }
            shown += 1;
            rows.push(Row {
                kind,
                text: line.to_owned().into(),
            });
        }
        more(&mut rows, &mut hidden);
        if diff.diff.truncated {
            rows.push(Row {
                kind: RowKind::Note,
                text: muxy_ui::tr!(
                    "The diff stops here: it is longer than %lld lines or 1 MiB",
                    LINE_LIMIT
                ),
            });
        }
        let widest = rows
            .iter()
            .enumerate()
            .max_by_key(|(_, row)| row.text.len())
            .map_or(0, |(index, _)| index);
        Self {
            added: diff.files.iter().filter_map(|file| file.added).sum(),
            removed: diff.files.iter().filter_map(|file| file.removed).sum(),
            worktree: diff.worktree,
            branch: diff.branch,
            target: diff.target,
            files: diff.files,
            rows,
            headers,
            widest,
            worktrees: diff.worktrees,
        }
    }
}

impl AppModel {
    pub(crate) fn toggle_diff_panel(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if self.edit_tab(|state| state.toggle_diff_panel(tab), cx) {
            self.sync_diff_panels(cx);
        }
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
            if let (Some((project, _)), DiffContent::Ready(view)) = (&panel.source, &panel.content)
            {
                let directories = wanted.entry(*project).or_default();
                if !directories.contains(&view.worktree) {
                    directories.push(view.worktree.clone());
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
                    action: GitAction::TargetDiff {
                        directory: Some(directory),
                        line_limit: Some(LINE_LIMIT),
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
        let GitAction::TargetDiff {
            directory: Some(directory),
            ..
        } = &request.action
        else {
            return;
        };
        let source = Some((request.project, directory.clone()));
        let content = match result {
            Ok(GitReply::TargetDiff(Some(diff))) => {
                DiffContent::Ready(Rc::new(DiffView::new(*diff)))
            }
            Ok(GitReply::TargetDiff(None)) => DiffContent::NotRepository,
            Ok(_) => DiffContent::Failed(muxy_ui::tr!("Unexpected reply").to_string()),
            Err(error) => DiffContent::Failed(error.to_string()),
        };
        let mut again = false;
        for panel in self
            .diff_panels
            .values_mut()
            .filter(|panel| panel.source == source)
        {
            panel.pending = false;
            again |= std::mem::take(&mut panel.stale);
            panel.content = content.clone();
        }
        if again && let Some(source) = source {
            self.request_diff(&source, cx);
        }
        cx.notify();
    }
}
