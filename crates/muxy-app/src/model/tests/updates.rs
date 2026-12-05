use super::*;

fn ready(model: &mut AppModel) {
    model.servers.local.connection = ConnectionState::Ready;
    model.updates.server = Some(muxy_protocol::ServerInfo::current());
}

#[gpui::test]
fn only_update_notifications_reconnect_other_clients_and_queue_new_terminals(
    cx: &mut TestAppContext,
) {
    let mut state = AppState::bootstrap().expect("state");
    state.open_terminal_tab(state.home().id).expect("tab");
    let pane = state.home().tabs[0].panes[0].id;
    let (boot, requests) = stub_boot(state);
    let (view, cx) = cx.add_window_view(|window, cx| AppModel::new(boot, window, cx));
    view.update(cx, |model, cx| {
        ready(model);
        model.receive(
            (
                ServerId::local(),
                1,
                Update::Event(ClientEvent::Disconnected),
            ),
            cx,
        );
        assert!(model.servers.local.connection == ConnectionState::Disconnected);
    });
    assert!(
        !requests
            .try_iter()
            .any(|(_, work)| matches!(work, Work::Connect | Work::ReconnectAfterUpdate(_)))
    );
    view.update(cx, |model, cx| {
        model.servers.local.connection = ConnectionState::Ready;
        model.receive(
            (
                ServerId::local(),
                1,
                Update::Event(ClientEvent::ServerRestarting),
            ),
            cx,
        );
        model.start_attach(pane, Size { cols: 80, rows: 24 }, cx);
        assert!(model.updates.queued_attaches.contains_key(&pane));
        model.receive(
            (
                ServerId::local(),
                1,
                Update::Event(ClientEvent::Disconnected),
            ),
            cx,
        );
        assert!(model.servers.local.connection == ConnectionState::Connecting);
    });
    assert!(
        requests
            .try_iter()
            .any(|(generation, work)| generation == 2
                && matches!(work, Work::ReconnectAfterUpdate(_)))
    );
    view.update(cx, |model, cx| {
        model.receive(
            (
                ServerId::local(),
                2,
                Update::ConnectFailed("start failed".into(), None),
            ),
            cx,
        );
        assert!(model.servers.local.connection == ConnectionState::Disconnected);
        assert_eq!(
            model.update_details().expect("status").action,
            Some((UpdateAction::RetryServer, "Retry connection"))
        );
    });
    assert!(
        !requests
            .try_iter()
            .any(|(_, work)| matches!(work, Work::Connect | Work::ReconnectAfterUpdate(_)))
    );
}

#[gpui::test]
fn explicit_stop_does_not_reconnect_when_another_client_announces_an_update(
    cx: &mut TestAppContext,
) {
    let (boot, requests) = stub_boot(AppState::bootstrap().expect("state"));
    let (view, cx) = cx.add_window_view(|window, cx| AppModel::new(boot, window, cx));
    view.update(cx, |model, cx| {
        ready(model);
        model.server_preferences.control_busy = true;
        model.receive(
            (
                ServerId::local(),
                1,
                Update::Event(ClientEvent::ServerRestarting),
            ),
            cx,
        );
        model.receive(
            (
                ServerId::local(),
                1,
                Update::Event(ClientEvent::Disconnected),
            ),
            cx,
        );
        assert!(model.servers.local.connection == ConnectionState::Disconnected);
    });
    assert!(
        !requests
            .try_iter()
            .any(|(_, work)| matches!(work, Work::Connect | Work::ReconnectAfterUpdate(_)))
    );
}
