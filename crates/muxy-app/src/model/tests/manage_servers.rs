use super::preferences::settings_tab;
use super::servers::{connect_remote, entry, page, work};
use super::*;
use crate::views::settings::SettingsEvent;
use muxy_app_core::settings::{ServerEntry, Settings};

mod client_access;
mod groups;
mod pairing;
mod tab;

fn boot_with(servers: Vec<ServerEntry>) -> (Boot, std::sync::mpsc::Receiver<(u64, Work)>, Remotes) {
    let (boot, local, remotes) = remote_boot(AppState::bootstrap().expect("state"), servers);
    let path = boot.state_path.with_file_name("settings.toml");
    std::fs::create_dir_all(path.parent().expect("profile")).expect("profile");
    let mut file = Settings::default();
    for server in &boot.settings.servers {
        file.add_server(server.clone(), &path).expect("listed");
    }
    (boot, local, remotes)
}

fn listed(path: &std::path::Path) -> Vec<ServerEntry> {
    Settings::load(path).expect("settings").servers
}

fn connect_local(model: &mut AppModel, cx: &mut Context<AppModel>) {
    model.receive((ServerId::local(), 1, Update::Connected(vec![])), cx);
    acknowledge_catalog(model, cx);
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn the_status_bar_shows_and_stops_the_current_projects_server(cx: &mut TestAppContext) {
    let remote = ServerId::new();
    let (boot, local_work, remotes) = boot_with(vec![entry(remote, "box")]);
    let (view, cx) = cx.add_window_view(|window, cx| AppModel::new(boot, window, cx));
    view.update(cx, |model, cx| {
        connect_local(model, cx);
        let api = ProjectId::new();
        connect_remote(model, remote, vec![], &[(api, "api")], cx);
        model.receive(
            (
                remote,
                1,
                Update::ServerInfo(muxy_protocol::ServerInfo::current(), Vec::new()),
            ),
            cx,
        );
        assert_eq!(model.status_server(), ServerId::local());
        model.select_project(api, cx);
        assert_eq!(model.status_server(), remote);
        assert_eq!(model.server_status(), ServerStatus::Connected);
        assert_eq!(model.server_label(remote), "box");
        assert_eq!(
            model.server_version(remote),
            Some(env!("CARGO_PKG_VERSION"))
        );
    });
    let remote_work = remotes.borrow_mut().remove(&remote).expect("worker");
    work(&remote_work);
    work(&local_work);
    cx.simulate_resize(size(px(1000.0), px(700.0)));
    click(cx, "project-connection-status");
    assert!(cx.debug_bounds("server-popover-name").is_some());
    assert!(
        cx.debug_bounds("restart-project-server").is_none(),
        "a paired computer can't be restarted from here"
    );
    click(cx, "stop-project-server");
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Stop");
    cx.run_until_parked();
    assert!(
        work(&remote_work)
            .iter()
            .any(|work| matches!(work, Work::StopServer { restart: false }))
    );
    assert!(
        !work(&local_work)
            .iter()
            .any(|work| matches!(work, Work::StopServer { .. })),
        "this computer's server keeps running"
    );
    view.update(cx, |model, _| {
        assert_eq!(model.server_status(), ServerStatus::Stopping);
        assert!(!model.server_control_enabled());
    });
}

#[gpui::test]
fn settings_server_control_stays_on_this_computer_while_a_remote_project_is_open(
    cx: &mut TestAppContext,
) {
    let remote = ServerId::new();
    let (boot, local_work, remotes) = boot_with(vec![entry(remote, "box")]);
    cx.update(|cx| crate::views::workspace::bind_keys(&boot.settings.keymap, cx));
    let (view, cx) = settings_tab(boot, cx);
    view.update(cx, |model, cx| {
        connect_local(model, cx);
        let api = ProjectId::new();
        connect_remote(model, remote, vec![], &[(api, "api")], cx);
        let loaded = muxy_protocol::ServerSettingsDoc {
            default_shell: None,
            history_budget_bytes: 0,
            shell_integration: true,
            resume_programs: None,
            resume_allowlist: None,
        };
        model.receive_server_settings(Ok(loaded), cx);
        model.select_project(api, cx);
        assert_eq!(model.status_server(), remote);
    });
    let remote_work = remotes.borrow_mut().remove(&remote).expect("worker");
    work(&remote_work);
    work(&local_work);
    let settings = view.read_with(cx, |model, _| {
        model.settings_tab.as_ref().expect("settings").view.clone()
    });
    settings.update(cx, |_, cx| {
        cx.emit(SettingsEvent::ServerControl { restart: false });
    });
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Stop");
    cx.run_until_parked();
    assert!(
        work(&local_work)
            .iter()
            .any(|work| matches!(work, Work::StopServer { restart: false }))
    );
    assert!(
        !work(&remote_work)
            .iter()
            .any(|work| matches!(work, Work::StopServer { .. }))
    );
}
