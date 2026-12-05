use gpui::{Context, Window};
use muxy_app_core::ServerId;
use muxy_ui::l10n::tr_key;
use muxy_ui::tr;

use super::{AppModel, ConnectionState, Quitting, ServerUpdatePhase};
use crate::views::overlays::Overlay;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UpdateAction {
    RestartServer,
    RetryServer,
    Connect,
}

pub(crate) struct UpdateDetails {
    pub(crate) label: String,
    pub(crate) description: String,
    pub(crate) action: Option<(UpdateAction, &'static str)>,
    pub(crate) failed: bool,
}

impl UpdateDetails {
    fn new(label: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            description: description.into(),
            action: None,
            failed: false,
        }
    }

    fn action(mut self, action: UpdateAction, label: &'static str) -> Self {
        self.action = Some((action, label));
        self
    }

    fn failure(mut self) -> Self {
        self.failed = true;
        self
    }
}

impl AppModel {
    pub(crate) fn update_details(&self) -> Option<UpdateDetails> {
        let waiting_for_sessions = self.updates.phase == ServerUpdatePhase::Replacing
            && !self.server_preferences.control_busy
            && self.updates.sessions > 0;
        if self.updates.replacing() && !waiting_for_sessions {
            return Some(UpdateDetails::new(
                tr!("Restarting server…"),
                tr!("Starting the server and reconnecting to Gambeterm."),
            ));
        }
        if self.updates.phase == ServerUpdatePhase::Failed {
            let action = if self.connection(ServerId::local()) == ConnectionState::Disconnected {
                tr_key!("Retry connection")
            } else if self.server_update_pending() {
                tr_key!("Restart server…")
            } else {
                tr_key!("Retry server update")
            };
            return Some(
                UpdateDetails::new(
                    tr!("Server update paused"),
                    self.updates
                        .server_error
                        .clone()
                        .unwrap_or_else(|| tr!("The server update could not finish.").to_string()),
                )
                .action(UpdateAction::RetryServer, action)
                .failure(),
            );
        }
        if self.server_update_pending() {
            let detail = UpdateDetails::new(
                tr!("Server update pending"),
                tr!(
                    "The app is updated. Restart the server to apply it. Restarting ends all sessions, including idle and detached sessions."
                ),
            );
            return Some(
                if self.connection(ServerId::local()) == ConnectionState::Ready {
                    detail.action(UpdateAction::RestartServer, tr_key!("Restart server…"))
                } else {
                    detail.action(UpdateAction::Connect, tr_key!("Connect to server"))
                },
            );
        }
        None
    }

    pub(crate) fn update_versions(&self) -> (String, String) {
        let installed = env!("CARGO_PKG_VERSION");
        let app = installed.to_string();
        let server = self.updates.server.as_ref().map_or_else(
            || tr!("Not connected").to_string(),
            |server| {
                let version = version_transition(&server.build.version, installed);
                if self.connection(ServerId::local()) == ConnectionState::Ready {
                    version
                } else {
                    format!("{version} · {}", tr!("Disconnected"))
                }
            },
        );
        (
            app,
            if self.connection(ServerId::local()) == ConnectionState::Connecting {
                tr!("Connecting…").to_string()
            } else {
                server
            },
        )
    }

    pub(crate) fn toggle_update_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.is_open() {
            return;
        }
        if matches!(self.overlay, Some(Overlay::Updates)) {
            self.dismiss_overlay(cx);
            return;
        }
        self.dismiss_overlay(cx);
        self.open_overlay(Overlay::Updates, cx);
        self.overlay_focus.focus(window);
        cx.notify();
    }

    pub(crate) fn update_anchor(&self) -> muxy_ui::popover::PopoverAnchor {
        self.updates.anchor.clone()
    }

    pub(crate) fn server_update_action(&self) -> (UpdateAction, &'static str) {
        if self.connection(ServerId::local()) == ConnectionState::Ready {
            (UpdateAction::RestartServer, tr_key!("Restart server…"))
        } else {
            (UpdateAction::Connect, tr_key!("Connect to server"))
        }
    }

    pub(crate) fn update_action_enabled(&self) -> bool {
        self.quitting == Quitting::Idle
            && !self.updates.replacing()
            && !self.server_preferences.control_busy
            && !self.server_preferences.busy
            && self.connection(ServerId::local()) != ConnectionState::Connecting
    }

    pub(crate) fn perform_update_action(&mut self, action: UpdateAction, cx: &mut Context<Self>) {
        if !self.update_action_enabled() {
            return;
        }
        match action {
            UpdateAction::RestartServer => {
                self.confirm_server_control(ServerId::local(), true, self.window, cx);
            }
            UpdateAction::RetryServer => {
                self.updates.phase = ServerUpdatePhase::Idle;
                self.updates.server_error = None;
                if self.connection(ServerId::local()) == ConnectionState::Disconnected {
                    self.updates.phase = ServerUpdatePhase::Reconnecting;
                    self.connect_to_server(ServerId::local(), true, cx);
                } else if self.server_update_pending() {
                    self.confirm_server_control(ServerId::local(), true, self.window, cx);
                }
            }
            UpdateAction::Connect => self.connect(cx),
        }
        cx.notify();
    }
}

fn version_transition(current: &str, target: &str) -> String {
    if muxy_core::release::is_newer(target, current) {
        format!("{current} → {target}")
    } else {
        current.into()
    }
}
