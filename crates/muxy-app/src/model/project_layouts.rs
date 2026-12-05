use std::collections::HashMap;
use std::path::PathBuf;

use gpui::{AnyElement, AppContext, Context, Entity, Focusable, IntoElement, Task, Window};
use muxy_app_core::project_layouts::{Config, DIRECTORY, Descriptor, discover, save};
use muxy_app_core::{PaneId, ProjectId, ProjectStatus, ServerId, TabId};
use muxy_client::Client;
use muxy_protocol::ServerPath;
use muxy_ui::icon::Icon;
use muxy_ui::l10n::tr_key;
use muxy_ui::picker::{
    Picker, PickerConfig, PickerEvent, PickerItem, PickerLeading, PickerRow, PickerStatus,
};
use muxy_ui::tr;
use serde_json::{Map, Value, json};

use super::{AppModel, ConnectionState, Quitting};
use crate::boot::Work;
use crate::views::overlays::{Mark, Overlay, OverlayView};

#[derive(Default)]
pub(crate) struct ProjectLayouts {
    active: Option<(ProjectId, PathBuf)>,
    next: u64,
    listings: HashMap<ProjectId, Listing>,
}

struct Listing {
    request: u64,
    entries: Vec<Descriptor>,
    pending: bool,
    error: Option<String>,
}

pub(crate) struct LayoutPicker {
    pub(crate) picker: Entity<Picker>,
    project: ProjectId,
    directory: PathBuf,
    request: u64,
    loading: bool,
}

impl OverlayView for LayoutPicker {
    fn render(
        &self,
        _: Option<Mark>,
        _: &AppModel,
        _: &Window,
        _: &mut Context<AppModel>,
    ) -> AnyElement {
        self.picker.clone().into_any_element()
    }
}

impl AppModel {
    pub(crate) fn has_project_layouts(&self) -> bool {
        self.project_layouts
            .listings
            .get(&self.state.current_project().id)
            .is_some_and(|listing| !listing.entries.is_empty())
    }

    pub(super) fn sync_project_layouts(&mut self, cx: &mut Context<Self>) {
        let server = self.state.current_project().server_id;
        if !self.ready(server)
            || !self.state.project_intents(server).is_empty()
            || self
                .servers
                .get(server)
                .is_none_or(|runtime| runtime.catalog.restore.is_some())
        {
            return;
        }
        self.project_layouts
            .listings
            .retain(|id, _| self.state.project(*id).is_some());
        let project = self.state.current_project();
        let active = (project.id, project.directory.clone());
        if project.status() != ProjectStatus::Available
            || self.project_layouts.active.as_ref() == Some(&active)
        {
            return;
        }
        self.project_layouts.active = Some(active.clone());
        if !matches!(&self.overlay, Some(Overlay::Layouts(picker)) if picker.project == active.0) {
            self.request_project_layouts(active.0, cx);
        }
    }

    fn request_project_layouts(&mut self, project: ProjectId, cx: &mut Context<Self>) -> u64 {
        self.project_layouts.next = self.project_layouts.next.wrapping_add(1);
        let request = self.project_layouts.next;
        let server = self
            .state
            .project_server(project)
            .unwrap_or_else(ServerId::local);
        let sent = self.send(server, Work::ProjectLayouts { project, request }, cx);
        self.project_layouts.listings.insert(
            project,
            Listing {
                request,
                entries: Vec::new(),
                pending: sent,
                error: (!sent).then(|| tr!("Reconnect to load project layouts").to_string()),
            },
        );
        request
    }

    pub(crate) fn open_layout_picker(
        &mut self,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialogs.is_open() || self.close_request.is_some() || self.quitting != Quitting::Idle
        {
            return;
        }
        let Some(target) = self
            .state
            .project(project)
            .filter(|project| project.status() == ProjectStatus::Available)
        else {
            return;
        };
        let directory = target.directory.clone();
        self.dismiss_overlay(cx);
        let request = self.request_project_layouts(project, cx);
        let picker = cx.new(|cx| {
            Picker::new(
                PickerConfig::new("project-layouts", tr!("Filter layouts…")),
                self.theme.clone(),
                self.metrics,
                cx,
            )
        });
        picker.focus_handle(cx).focus(window);
        self.overlay_subscription =
            Some(cx.subscribe(&picker, |model, _, event, cx| match event {
                PickerEvent::Confirmed(selection) => {
                    model.choose_project_layout(selection.id.as_ref(), cx);
                }
                PickerEvent::Dismissed => model.dismiss_overlay(cx),
                PickerEvent::QueryChanged { .. } => model.update_layout_picker(cx),
                _ => {}
            }));
        self.open_overlay(
            Overlay::Layouts(LayoutPicker {
                picker,
                project,
                directory,
                request,
                loading: false,
            }),
            cx,
        );
        self.update_layout_picker(cx);
        cx.notify();
    }

    pub(super) fn receive_project_layouts(
        &mut self,
        project: ProjectId,
        request: u64,
        result: Result<Vec<Descriptor>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(listing) = self
            .project_layouts
            .listings
            .get_mut(&project)
            .filter(|listing| listing.request == request)
        else {
            return;
        };
        listing.pending = false;
        match result {
            Ok(entries) => {
                listing.entries = entries;
                listing.error = None;
            }
            Err(error) => {
                listing.entries.clear();
                listing.error = Some(error);
            }
        }
        self.update_layout_picker(cx);
        cx.notify();
    }

    fn update_layout_picker(&self, cx: &mut Context<Self>) {
        let Some(Overlay::Layouts(overlay)) = &self.overlay else {
            return;
        };
        let Some(listing) = self.project_layouts.listings.get(&overlay.project) else {
            return;
        };
        let query = overlay.picker.read(cx).query().to_lowercase();
        let items: Vec<_> = listing
            .entries
            .iter()
            .enumerate()
            .filter(|(_, layout)| layout.name.to_lowercase().contains(&query))
            .map(|(index, layout)| {
                let mut row = PickerRow::new(index.to_string(), layout.name.clone());
                row.leading = Some(PickerLeading::Icon(Icon::LayoutSplit));
                row.detail = Some(String::from_utf8_lossy(&layout.path.0).into_owned().into());
                PickerItem::Row(row)
            })
            .collect();
        let status = if overlay.loading {
            PickerStatus::Loading(tr!("Loading layout…"))
        } else if listing.pending {
            PickerStatus::Loading(tr!("Loading layouts…"))
        } else if let Some(error) = &listing.error {
            PickerStatus::Error(tr!("Could not load .muxy/layouts: %@", error))
        } else if items.is_empty() {
            PickerStatus::Empty(tr!("No layouts found in .muxy/layouts"))
        } else {
            PickerStatus::Ready
        };
        overlay.picker.update(cx, |picker, cx| {
            picker.set_items(items, cx);
            picker.set_status(status, cx);
        });
    }

    pub(super) fn choose_project_layout(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(Overlay::Layouts(overlay)) = &mut self.overlay else {
            return;
        };
        if overlay.loading {
            return;
        }
        let Some(layout) = id
            .parse::<usize>()
            .ok()
            .and_then(|index| {
                self.project_layouts
                    .listings
                    .get(&overlay.project)?
                    .entries
                    .get(index)
            })
            .cloned()
        else {
            return;
        };
        let project = overlay.project;
        let request = overlay.request;
        overlay.loading = true;
        let server = self
            .state
            .project_server(project)
            .unwrap_or_else(ServerId::local);
        self.send(
            server,
            Work::LoadProjectLayout {
                project,
                request,
                layout,
            },
            cx,
        );
        self.update_layout_picker(cx);
    }

    pub(super) fn receive_project_layout(
        &mut self,
        project: ProjectId,
        request: u64,
        layout: &Descriptor,
        result: Result<Config, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(Overlay::Layouts(overlay)) = &mut self.overlay else {
            return;
        };
        if overlay.project != project || overlay.request != request || !overlay.loading {
            return;
        }
        overlay.loading = false;
        let directory = overlay.directory.clone();
        let config = match result {
            Ok(config) => config,
            Err(error) => {
                self.fail(
                    tr!("Could not load layout “%@”: %@", &layout.name, &error).to_string(),
                    cx,
                );
                self.update_layout_picker(cx);
                return;
            }
        };
        self.confirm_project_layout(project, directory, &layout.name, config, cx);
    }

    pub(crate) fn confirm_project_layout(
        &mut self,
        project: ProjectId,
        directory: PathBuf,
        name: &str,
        config: Config,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.state.project(project) else {
            return;
        };
        let panes: Vec<_> = target
            .tabs
            .iter()
            .flat_map(|tab| tab.panes.iter().map(|pane| (tab.id, pane.id)))
            .collect();
        let message = tr!(
            "Apply “%@” to “%@”? This replaces all of this project's tabs, including pinned tabs, and runs the layout's commands. Terminals no longer shown by any app will end. Only apply layouts you trust.",
            name,
            &target.name
        )
        .to_string();
        self.confirm(
            tr_key!("Apply Layout?"),
            message,
            tr_key!("Apply Layout"),
            cx,
            move |model, cx| {
                model.apply_project_layout(project, &directory, &panes, &config, cx);
            },
        );
    }

    fn apply_project_layout(
        &mut self,
        project: ProjectId,
        directory: &std::path::Path,
        panes: &[(TabId, PaneId)],
        config: &Config,
        cx: &mut Context<Self>,
    ) {
        if self.quitting != Quitting::Idle || self.close_request.is_some() {
            return;
        }
        let Some(target) = self.state.project(project) else {
            return;
        };
        if target.directory != directory
            || !target
                .tabs
                .iter()
                .flat_map(|tab| tab.panes.iter().map(|pane| (tab.id, pane.id)))
                .eq(panes.iter().copied())
        {
            self.fail(
                tr!("The project's tabs changed. Choose the layout again to confirm replacement.")
                    .to_string(),
                cx,
            );
            return;
        }
        let mut panes = Vec::new();
        if !self.edit_tab(
            |state| {
                panes = state.apply_project_layout(project, config)?;
                Ok(())
            },
            cx,
        ) {
            return;
        }
        let server = self
            .state
            .project_server(project)
            .unwrap_or_else(ServerId::local);
        self.cancel_titlebar_drag(cx);
        self.changed(cx);
        self.discard_pending(server, cx);
        self.focus_owner.request_active_pane();
        match self.connection(server) {
            ConnectionState::Ready => {
                for pane in panes {
                    self.start_attach(pane, muxy_protocol::Size { cols: 80, rows: 24 }, cx);
                }
            }
            ConnectionState::Disconnected => self.connect_server(server, cx),
            ConnectionState::Connecting => {}
        }
    }

    pub(super) fn forget_server_layouts(&mut self, server: ServerId, cx: &mut Context<Self>) {
        let on_server =
            |model: &Self, project: ProjectId| model.state.project_server(project) == Some(server);
        let listed: Vec<_> = self
            .project_layouts
            .listings
            .keys()
            .copied()
            .filter(|project| on_server(self, *project))
            .collect();
        for project in listed {
            self.project_layouts.listings.remove(&project);
        }
        if self
            .project_layouts
            .active
            .as_ref()
            .is_some_and(|(project, _)| on_server(self, *project))
        {
            self.project_layouts.active = None;
        }
        if matches!(&self.overlay, Some(Overlay::Layouts(picker)) if on_server(self, picker.project))
        {
            self.dismiss_overlay(cx);
        }
    }

    pub(crate) fn layout_cli_call(
        &mut self,
        verb: &str,
        args: &Map<String, Value>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Value, String>> {
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
            return Task::ready(Err("give a layout name without slashes".into()));
        }
        let target = self.state.current_project();
        if target.status() != ProjectStatus::Available {
            return Task::ready(Err("the current project is not available".into()));
        }
        let (project, server, directory) = (target.id, target.server_id, target.directory.clone());
        let text = if verb == "layout.save" {
            let selected = self.state.window().selected_tab.get(&project);
            match target.tabs.iter().find(|tab| Some(&tab.id) == selected) {
                Some(tab) => Some(save(tab)),
                None => return Task::ready(Err("the current project has no tab".into())),
            }
        } else {
            None
        };
        let (sender, receiver) = async_channel::bounded(1);
        if !self.send(server, Work::ExtensionClient(sender), cx) {
            return Task::ready(Err("server is disconnected".into()));
        }
        let task = cx.background_executor().spawn(async move {
            let Ok(Some(client)) = receiver.recv().await else {
                return Err("server is disconnected".to_owned());
            };
            if let Some(text) = text {
                return save_layout(&client, project, &name, text)
                    .await
                    .map(CliLayout::Saved);
            }
            let (_, chosen) = read_layouts(&client, project, Some(&name)).await?;
            chosen
                .map(|(_, config)| CliLayout::Loaded(config))
                .ok_or_else(|| format!("layout not found {name}"))
        });
        cx.spawn(async move |model, cx| {
            let outcome = task.await?;
            model
                .update(cx, |model, cx| match outcome {
                    CliLayout::Saved(path) => {
                        model.request_project_layouts(project, cx);
                        json!({ "path": path })
                    }
                    CliLayout::Loaded(config) => {
                        let panes: Vec<_> = model
                            .state
                            .project(project)
                            .into_iter()
                            .flat_map(|target| &target.tabs)
                            .flat_map(|tab| tab.panes.iter().map(|pane| (tab.id, pane.id)))
                            .collect();
                        model.apply_project_layout(project, &directory, &panes, &config, cx);
                        json!({ "applied": true })
                    }
                })
                .map_err(|_| "Gambeterm is closing".to_owned())
        })
    }
}

enum CliLayout {
    Saved(String),
    Loaded(Config),
}

pub(crate) async fn read_layouts(
    client: &Client,
    project: ProjectId,
    name: Option<&str>,
) -> Result<(Vec<Descriptor>, Option<(String, Config)>), String> {
    let layouts = client
        .list_directory_async(project, ServerPath::from(DIRECTORY))
        .await
        .map(discover)
        .map_err(|error| error.to_string())?;
    let Some(name) = name else {
        return Ok((layouts, None));
    };
    let layout = layouts
        .iter()
        .find(|layout| layout.name == name)
        .cloned()
        .ok_or_else(|| format!("layout not found {name}"))?;
    let file = client
        .read_file_async(project, layout.path.clone())
        .await
        .map_err(|error| error.to_string())?;
    let config = Config::parse(&file.content)?;
    Ok((layouts, Some((layout.name, config))))
}

async fn save_layout(
    client: &Client,
    project: ProjectId,
    name: &str,
    text: String,
) -> Result<String, String> {
    let existing = if let Ok((layouts, _)) = read_layouts(client, project, None).await {
        layouts.into_iter().find(|layout| layout.name == name)
    } else {
        for folder in [".muxy", DIRECTORY] {
            if client
                .file_info_async(project, ServerPath::from(folder))
                .await
                .is_err()
            {
                client
                    .create_directory_async(project, ServerPath::from(folder))
                    .await
                    .map_err(|error| error.to_string())?;
            }
        }
        None
    };
    let path = existing.map_or_else(
        || ServerPath::from(format!("{DIRECTORY}/{name}.json").as_str()),
        |layout| layout.path,
    );
    client
        .write_file_async(project, path, text)
        .await
        .map(|path| String::from_utf8_lossy(&path.0).into_owned())
        .map_err(|error| error.to_string())
}
