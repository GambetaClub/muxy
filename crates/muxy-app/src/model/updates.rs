mod status;

use gpui::Context;

use super::{AppModel, ConnectionState, Quitting};
use muxy_app_core::ServerId;
use muxy_ui::tr;

pub(crate) use status::UpdateAction;

#[derive(Default)]
pub(super) struct Updater {
    server_error: Option<String>,
    pub(crate) anchor: muxy_ui::popover::PopoverAnchor,
    pub(super) server: Option<muxy_protocol::ServerInfo>,
    pub(super) sessions: usize,
    pub(super) queued_attaches:
        std::collections::BTreeMap<muxy_app_core::PaneId, muxy_protocol::Size>,
    phase: ServerUpdatePhase,
}

#[derive(Default, Eq, PartialEq)]
enum ServerUpdatePhase {
    #[default]
    Idle,
    Replacing,
    Notified,
    Reconnecting,
    Failed,
}

impl Updater {
    pub(super) fn replacing(&self) -> bool {
        matches!(
            self.phase,
            ServerUpdatePhase::Replacing
                | ServerUpdatePhase::Notified
                | ServerUpdatePhase::Reconnecting
        )
    }
}

impl AppModel {
    pub(super) fn expect_server_restart(&mut self) {
        if self.quitting == Quitting::Idle && !self.server_preferences.control_busy {
            self.updates.phase = ServerUpdatePhase::Notified;
        }
    }

    pub(super) fn receive_disconnect(&mut self, cx: &mut Context<Self>) {
        let notified = self.updates.phase == ServerUpdatePhase::Notified;
        let reconnect =
            notified && !self.server_preferences.control_busy && self.quitting == Quitting::Idle;
        if notified {
            self.updates.phase = ServerUpdatePhase::Idle;
        }
        self.disconnect(ServerId::local(), cx);
        if reconnect {
            self.updates.phase = ServerUpdatePhase::Reconnecting;
            self.connect_to_server(ServerId::local(), true, cx);
        }
    }

    pub(super) fn update_connect_failed(&mut self) {
        if self.updates.replacing() {
            self.updates.phase = ServerUpdatePhase::Failed;
            self.updates.server_error =
                Some(tr!("Could not reconnect to the updated server.").to_string());
        }
    }

    pub(super) fn server_update_control_started(&mut self, restart: bool) {
        if restart {
            self.updates.phase = ServerUpdatePhase::Replacing;
            self.updates.server_error = None;
        }
    }

    pub(super) fn server_update_control_finished(
        &mut self,
        result: &Result<(), muxy_client::ClientError>,
        cx: &mut Context<Self>,
    ) {
        if !self.updates.replacing() {
            return;
        }
        match result {
            Ok(()) => self.updates.phase = ServerUpdatePhase::Reconnecting,
            Err(error) => {
                self.updates.phase = ServerUpdatePhase::Failed;
                let message =
                    tr!("Could not restart the server: %@", error.to_string()).to_string();
                self.updates.server_error = Some(message.clone());
                self.fail(message, cx);
            }
        }
    }

    pub(super) fn resume_update_attaches(&mut self, cx: &mut Context<Self>) {
        if !self.ready(ServerId::local()) || self.updates.replacing() {
            return;
        }
        for (pane, size) in std::mem::take(&mut self.updates.queued_attaches) {
            if !self.pending.contains_key(&pane) && self.state.pane_session(pane).is_none() {
                self.start_attach(pane, size, cx);
            }
        }
    }

    pub(crate) fn server_update_pending(&self) -> bool {
        self.updates
            .server
            .as_ref()
            .is_some_and(|server| crate::server::newer_build(&server.build.version))
    }

    pub(super) fn server_update_description(&self) -> Option<String> {
        if !self.ready(ServerId::local()) {
            return None;
        }
        self.updates.server.as_ref().map(|server| {
            if self.server_update_pending() {
                tr!("Server %@ · Update %@ pending. Restart Server applies it and ends running sessions.", &server.build.version, env!("CARGO_PKG_VERSION")).to_string()
            } else { tr!("Server %@", &server.build.version).to_string() }
        })
    }

    pub(super) fn receive_server_info(
        &mut self,
        server: muxy_protocol::ServerInfo,
        cx: &mut Context<Self>,
    ) {
        self.updates.server = Some(server);
        self.updates.phase = ServerUpdatePhase::Idle;
        self.updates.server_error = None;
        self.sync_preferences(cx);
    }
}
