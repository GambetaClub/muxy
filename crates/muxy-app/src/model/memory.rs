use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use muxy_app_core::{PaneContent, ProjectId, ServerId};
use muxy_protocol::{AgentProvider, ErrorCode, SessionId};

use super::AppModel;
use crate::memory::{self, Processes, System};
use crate::views::overlays::Overlay;

const HISTORY: Duration = Duration::from_secs(300);
const OPEN_INTERVAL: Duration = Duration::from_millis(900);
const CLOSED_INTERVAL: Duration = Duration::from_millis(4900);
const TOP_APPS: usize = 10;

#[derive(Debug, Default)]
pub(crate) struct Memory {
    pub(crate) anchor: muxy_ui::popover::PopoverAnchor,
    pub(crate) history: VecDeque<(Instant, System)>,
    pub(crate) usage: Option<Usage>,
    last: Option<Instant>,
}

#[derive(Debug)]
pub(crate) enum Sessions {
    Waiting,
    Listed(Vec<(SessionId, u64)>),
    NeedsRestart,
}

#[derive(Debug)]
pub(crate) struct Usage {
    pub(crate) sessions: Sessions,
    pub(crate) apps: Vec<(String, u64)>,
    pub(crate) unreadable: usize,
}

pub(crate) struct SessionPlace {
    pub(crate) project: Option<ProjectId>,
    pub(crate) project_name: String,
    pub(crate) title: String,
    pub(crate) agent: Option<AgentProvider>,
}

struct Sample {
    system: Option<System>,
    usage: Option<Usage>,
}

fn measure(details: bool, client: Option<muxy_client::Client>) -> Sample {
    let system = memory::system();
    let usage = details.then(|| {
        let sessions = match client.map(|client| client.session_processes()) {
            Some(Ok(list)) => Ok(list),
            Some(Err(muxy_client::ClientError::Server(error)))
                if error.code == ErrorCode::Unsupported =>
            {
                Err(Sessions::NeedsRestart)
            }
            _ => Err(Sessions::Waiting),
        };
        usage(&memory::processes(), sessions)
    });
    Sample { system, usage }
}

fn usage(
    processes: &Processes,
    sessions: Result<Vec<muxy_protocol::SessionProcess>, Sessions>,
) -> Usage {
    let list = &processes.list;
    let mut members = HashSet::new();
    let sessions = sessions.map_or_else(
        |sessions| sessions,
        |roots| {
            let mut totals: Vec<(SessionId, u64)> = roots
                .iter()
                .map(|root| {
                    let tree = memory::tree(list, root.pid);
                    let total = tree.iter().map(|index| list[*index].footprint).sum();
                    members.extend(tree);
                    (root.session, total)
                })
                .collect();
            totals.sort_by_key(|(_, total)| std::cmp::Reverse(*total));
            Sessions::Listed(totals)
        },
    );
    let mut apps: HashMap<&str, u64> = HashMap::new();
    for (index, process) in list.iter().enumerate() {
        if !members.contains(&index) {
            *apps.entry(process.group.as_str()).or_default() += process.footprint;
        }
    }
    let mut apps: Vec<(String, u64)> = apps
        .into_iter()
        .map(|(name, total)| (name.to_owned(), total))
        .collect();
    apps.sort_by_key(|(_, total)| std::cmp::Reverse(*total));
    apps.truncate(TOP_APPS);
    Usage {
        sessions,
        apps,
        unreadable: processes.unreadable,
    }
}

impl AppModel {
    pub(super) fn start_memory(cx: &mut Context<Self>) {
        if cfg!(test) || memory::system().is_none() {
            return;
        }
        cx.spawn(async move |model, cx| {
            loop {
                let Ok(due) = model.update(cx, Self::memory_due) else {
                    break;
                };
                if let Some((details, client)) = due {
                    let sample = cx
                        .background_executor()
                        .spawn(async move { measure(details, client) })
                        .await;
                    if model
                        .update(cx, |model, cx| model.take_memory(sample, cx))
                        .is_err()
                    {
                        break;
                    }
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
    }

    pub(crate) fn memory_panel_open(&self) -> bool {
        matches!(self.overlay, Some(Overlay::Memory))
    }

    fn memory_due(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(bool, Option<muxy_client::Client>)> {
        let open = self.memory_panel_open();
        let interval = if open { OPEN_INTERVAL } else { CLOSED_INTERVAL };
        if self
            .memory
            .last
            .is_some_and(|last| last.elapsed() < interval)
        {
            return None;
        }
        self.memory.last = Some(Instant::now());
        let local = ServerId::local();
        let client = if open && self.ready(local) {
            let client = self.extensions.client(local);
            if client.is_none() {
                self.extension_client(local, cx);
            }
            client
        } else {
            None
        };
        Some((open, client))
    }

    fn take_memory(&mut self, sample: Sample, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.memory.history.is_empty()
            && self.overlay.is_none()
            && cfg!(debug_assertions)
            && std::env::var("MUXY_MEMORY_PANEL").is_ok_and(|value| value == "1")
            && std::env::var_os("MUXY_DIR").is_some()
        {
            self.open_overlay(Overlay::Memory, cx);
            self.memory.last = None;
        }
        if let Some(system) = sample.system {
            self.memory.history.push_back((now, system));
        }
        while self
            .memory
            .history
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > HISTORY)
        {
            self.memory.history.pop_front();
        }
        if self.memory_panel_open() {
            self.memory.usage = sample.usage.or(self.memory.usage.take());
        }
        cx.notify();
    }

    pub(crate) fn toggle_memory_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.is_open() {
            return;
        }
        if self.memory_panel_open() {
            self.dismiss_overlay(cx);
            return;
        }
        self.dismiss_overlay(cx);
        self.open_overlay(Overlay::Memory, cx);
        self.memory.last = None;
        self.overlay_focus.focus(window);
        cx.notify();
    }

    pub(crate) fn memory_session_place(&self, session: SessionId) -> SessionPlace {
        let local = ServerId::local();
        let agent = self.activity(local).and_then(|activity| {
            activity
                .snapshot
                .agents
                .iter()
                .find(|agent| agent.session == session)
                .map(|agent| agent.provider)
        });
        for project in self.state.projects() {
            if project.server_id != local {
                continue;
            }
            for tab in &project.tabs {
                let Some(pane) = tab.panes.iter().find(|pane| {
                    matches!(pane.content, PaneContent::Terminal { session: Some(id) } if id == session)
                }) else {
                    continue;
                };
                let title = tab
                    .custom_title
                    .clone()
                    .filter(|title| !title.trim().is_empty())
                    .unwrap_or_else(|| tab.title(Some(pane.id)).to_owned());
                return SessionPlace {
                    project: Some(project.id),
                    project_name: self.project_title(project),
                    title,
                    agent,
                };
            }
        }
        SessionPlace {
            project: None,
            project_name: muxy_ui::tr!("No Tab").to_string(),
            title: muxy_ui::tr!("Session").to_string(),
            agent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Process;

    #[test]
    fn a_session_counts_its_shell_and_every_descendant_and_other_apps_keep_the_rest() {
        let process = |pid, parent, footprint, group: &str| Process {
            pid,
            parent,
            footprint,
            group: group.to_owned(),
        };
        let processes = Processes {
            list: vec![
                process(1, 0, 1_000, "launchd"),
                process(10, 1, 5, "zsh"),
                process(11, 10, 70, "claude"),
                process(12, 11, 300, "node"),
                process(13, 10, 2, "cargo"),
                process(20, 1, 9_000, "Safari"),
                process(21, 20, 4_000, "Safari"),
                process(30, 1, 50, "node"),
            ],
            unreadable: 3,
        };
        let session = SessionId::from(std::num::NonZeroU64::MIN);
        let usage = usage(
            &processes,
            Ok(vec![muxy_protocol::SessionProcess { session, pid: 10 }]),
        );
        let Sessions::Listed(sessions) = usage.sessions else {
            panic!("sessions were not listed");
        };
        assert_eq!(sessions, vec![(session, 5 + 70 + 300 + 2)]);
        assert_eq!(
            usage.apps,
            vec![
                ("Safari".to_owned(), 13_000),
                ("launchd".to_owned(), 1_000),
                ("node".to_owned(), 50),
            ]
        );
        assert_eq!(usage.unreadable, 3);
    }
}
