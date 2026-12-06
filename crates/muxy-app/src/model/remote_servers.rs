use gpui::{AnyWindowHandle, Context};
use muxy_app_core::ServerId;
use muxy_app_core::settings::ServerEntry;
use muxy_ui::l10n::tr_key;
use muxy_ui::tr;

use super::{AppModel, ConnectionState, Quitting, ServerStatus};

#[derive(Clone, Debug)]
pub(crate) struct RemoteServer {
    pub(crate) entry: ServerEntry,
    pub(crate) status: ServerStatus,
    pub(crate) error: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PendingRemote {
    pub(crate) server: ServerId,
    pub(crate) intent: RemoteIntent,
    pub(crate) asked: std::time::Instant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RemoteIntent {
    Folders(crate::views::project_picker::Purpose),
    HomeTab,
}

impl PendingRemote {
    pub(crate) fn new(server: ServerId, intent: RemoteIntent) -> Self {
        Self {
            server,
            intent,
            asked: std::time::Instant::now(),
        }
    }
}

fn incompatible_guidance(name: &str) -> String {
    tr!(
        "Gambeterm on %@ is another version; this app needs a version that speaks protocol V%lld, like %@. Update Gambeterm there.",
        name,
        muxy_protocol::CURRENT.0,
        env!("CARGO_PKG_VERSION")
    )
    .to_string()
}

pub(crate) fn by_group<'a, T>(
    servers: &'a [T],
    entry: impl Fn(&'a T) -> &'a ServerEntry,
) -> Vec<(Option<&'a str>, Vec<&'a T>)> {
    let mut groups: Vec<(Option<&str>, Vec<&T>)> = Vec::new();
    for server in servers {
        let group = entry(server).group.as_deref();
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, members)) => members.push(server),
            None => groups.push((group, vec![server])),
        }
    }
    groups.sort_by_key(|(group, _)| group.is_none());
    groups
}

fn group_name(typed: &str) -> Option<String> {
    Some(typed.trim().to_owned()).filter(|group| !group.is_empty())
}

impl AppModel {
    pub(crate) fn remote_servers(&self) -> Vec<RemoteServer> {
        self.settings
            .servers
            .iter()
            .map(|entry| {
                let runtime = self.servers.get(entry.id);
                RemoteServer {
                    entry: entry.clone(),
                    status: self.status_of(entry.id),
                    error: runtime.and_then(|runtime| runtime.error.clone()),
                }
            })
            .collect()
    }

    pub(super) fn sync_servers(&mut self, cx: &mut Context<Self>) {
        let listed = self.settings.servers.clone();
        let unlisted: Vec<_> = self
            .servers
            .ids()
            .into_iter()
            .filter(|server| !server.is_local() && self.settings.server(*server).is_none())
            .collect();
        let hidden = !unlisted.is_empty();
        for server in unlisted {
            self.disconnect(server, cx);
            self.servers.remove(server);
        }
        if hidden {
            self.sync_visible(cx);
        }
        for entry in listed {
            let target = self.servers.target(&entry).ok();
            let Some(runtime) = self.servers.get(entry.id) else {
                self.servers.restart(&entry);
                continue;
            };
            if runtime.target == target {
                continue;
            }
            let connected = runtime.connection != ConnectionState::Disconnected;
            self.disconnect(entry.id, cx);
            self.servers.restart(&entry);
            if connected {
                self.connect_server(entry.id, cx);
            }
        }
        self.sync_preferences(cx);
        cx.notify();
    }

    pub(crate) fn connect_remote_server(&mut self, server: ServerId, cx: &mut Context<Self>) {
        if server.is_local() {
            return;
        }
        if self.servers.get(server).is_none() {
            self.sync_servers(cx);
        }
        self.connect_server(server, cx);
    }

    pub(crate) fn confirm_forget_servers(
        &mut self,
        servers: Vec<ServerId>,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        let servers: Vec<_> = servers
            .into_iter()
            .filter(|server| self.server_name(*server).is_some())
            .collect();
        let name = match servers.as_slice() {
            [] => return,
            [server] => self.server_name(*server).map(str::to_owned),
            _ => None,
        };
        if self.quitting != Quitting::Idle {
            return;
        }
        let count = servers.len();
        self.ask_once(
            super::dialogs::Question::ForgetServers(servers.clone()),
            window,
            async move |parent, cx| match name {
                Some(name) => crate::views::confirm::prompt_forget_server(parent, &name, cx).await,
                None => crate::views::confirm::prompt_forget_servers(parent, count, cx).await,
            },
            move |model, response, cx| {
                let result = match response {
                    Ok(true) => model.forget_remote_servers(&servers, cx),
                    Ok(false) => Ok(()),
                    Err(error) => Err(error),
                };
                if let Err(error) = result {
                    model.fail(error, cx);
                }
            },
            cx,
        );
    }

    pub(crate) fn forget_remote_servers(
        &mut self,
        servers: &[ServerId],
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.quitting != Quitting::Idle {
            return Err(tr!("Gambeterm is quitting").to_string());
        }
        let taken = self.take_pairings(servers)?;
        let path = self.path.with_file_name("settings.toml");
        if let Err(error) = self.settings.remove_servers(servers, &path) {
            self.restore_pairings(&taken);
            return Err(error.to_string());
        }
        self.remote_selection
            .retain(|selected| !servers.contains(selected));
        self.sync_servers(cx);
        let forgotten = self.edit_project(
            |state| {
                servers
                    .iter()
                    .try_for_each(|server| state.forget_server(*server))
            },
            cx,
        );
        if forgotten {
            self.select_listed_project(cx);
        }
        Ok(())
    }

    pub(crate) fn move_remote_servers(
        &mut self,
        servers: &[ServerId],
        group: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.quitting != Quitting::Idle {
            return Err(tr!("Gambeterm is quitting").to_string());
        }
        let group = group.and_then(group_name);
        let listed = &self.settings.servers;
        let before = listed
            .iter()
            .rposition(|entry| entry.group == group && !servers.contains(&entry.id))
            .and_then(|last| {
                listed[last + 1..]
                    .iter()
                    .find(|entry| !servers.contains(&entry.id))
            })
            .map(|entry| entry.id);
        let path = self.path.with_file_name("settings.toml");
        self.settings
            .place_servers(servers, group.as_deref(), before, &path)
            .map_err(|error| error.to_string())?;
        self.sync_servers(cx);
        Ok(())
    }

    pub(crate) fn regroup_remote_servers(
        &mut self,
        servers: &[ServerId],
        group: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.quitting != Quitting::Idle {
            return Err(tr!("Gambeterm is quitting").to_string());
        }
        let group = group.and_then(group_name);
        let path = self.path.with_file_name("settings.toml");
        self.settings
            .set_servers_group(servers, group.as_deref(), &path)
            .map_err(|error| error.to_string())?;
        self.sync_servers(cx);
        Ok(())
    }

    pub(crate) fn confirm_delete_server_group(
        &mut self,
        servers: Vec<ServerId>,
        group: &str,
        cx: &mut Context<Self>,
    ) {
        let message = tr!("Delete “%@”? Its servers will not be removed.", group).to_string();
        self.confirm(
            tr_key!("Delete Group?"),
            message,
            tr_key!("Delete"),
            cx,
            move |model, cx| {
                if let Err(error) = model.regroup_remote_servers(&servers, None, cx) {
                    model.fail(error, cx);
                }
            },
        );
    }

    pub(crate) fn disconnect_remote_servers(
        &mut self,
        servers: &[ServerId],
        cx: &mut Context<Self>,
    ) {
        for &server in servers {
            if server.is_local() || self.connection(server) == ConnectionState::Disconnected {
                continue;
            }
            let Some(runtime) = self
                .servers
                .get_mut(server)
                .filter(|runtime| !runtime.stopping)
            else {
                continue;
            };
            let Some(generation) = runtime.generation.checked_add(1) else {
                continue;
            };
            runtime.generation = generation;
            runtime.retry.hold();
            runtime.error = None;
            runtime.failure = None;
            if let Some(worker) = &runtime.work {
                let _ = worker.send((generation, super::Work::Disconnect));
            }
            if self
                .pending_remote
                .is_some_and(|pending| pending.server == server)
            {
                self.pending_remote = None;
            }
            self.disconnect(server, cx);
        }
        self.sync_preferences(cx);
        cx.notify();
    }

    pub(super) fn explain_incompatible(&mut self, server: ServerId) {
        let name = self.server_label(server);
        if let Some(runtime) = self.servers.get_mut(server) {
            runtime.error = Some(incompatible_guidance(&name));
        }
    }

    pub(crate) fn reconnect_remote_server(&mut self, server: ServerId, cx: &mut Context<Self>) {
        if self.connection(server) != ConnectionState::Disconnected {
            self.disconnect(server, cx);
        }
        self.connect_remote_server(server, cx);
    }

    pub(crate) fn reconnect_remote_servers(
        &mut self,
        servers: &[ServerId],
        cx: &mut Context<Self>,
    ) {
        for &server in servers {
            if self.server_name(server).is_some() {
                self.reconnect_remote_server(server, cx);
            }
        }
    }

    pub(crate) fn new_remote_home_tab(&mut self, server: ServerId, cx: &mut Context<Self>) {
        if self.server_name(server).is_none() {
            return;
        }
        self.reveal_server(server, cx);
        if let Some(home) = self.state.server_home(server).map(|home| home.id) {
            self.pending_remote = None;
            self.new_tab_in(home, cx);
            return;
        }
        self.pending_remote = Some(PendingRemote::new(server, RemoteIntent::HomeTab));
        self.connect_remote_server(server, cx);
        cx.notify();
    }

    pub(crate) fn resume_remote(&mut self, server: ServerId, cx: &mut Context<Self>) {
        const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);
        let Some(pending) = self
            .pending_remote
            .filter(|pending| pending.server == server)
        else {
            return;
        };
        let elsewhere = self
            .overlay
            .as_ref()
            .is_some_and(|overlay| !matches!(overlay, crate::views::overlays::Overlay::Onboarding));
        if elsewhere || pending.asked.elapsed() > PATIENCE {
            self.pending_remote = None;
            return;
        }
        match pending.intent {
            RemoteIntent::Folders(purpose) => self.open_remote_folders(server, purpose, cx),
            RemoteIntent::HomeTab if self.state.server_home(server).is_some() => {
                self.new_remote_home_tab(server, cx);
            }
            RemoteIntent::HomeTab => {}
        }
    }

    pub(crate) fn status_of(&self, server: ServerId) -> ServerStatus {
        if server.is_local() {
            if self.updates.replacing() {
                return ServerStatus::Restarting;
            }
            if self.server_preferences.control_busy {
                return ServerStatus::Stopping;
            }
        } else if self
            .servers
            .get(server)
            .is_some_and(|runtime| runtime.stopping)
        {
            return ServerStatus::Stopping;
        }
        match self.connection(server) {
            ConnectionState::Ready => ServerStatus::Connected,
            ConnectionState::Connecting => ServerStatus::Connecting,
            ConnectionState::Disconnected => ServerStatus::Disconnected,
        }
    }
}
