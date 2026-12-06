use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, px,
};
use muxy_app_core::ServerId;
use muxy_ui::accessibility;
use muxy_ui::command_palette::{Command, Registry};
use muxy_ui::components::{ButtonInteraction, IconButton, IconGlyph};
use muxy_ui::icon::Icon;
use muxy_ui::text_input::{InputStyle, TextInput};
use muxy_ui::tr;

use super::command_palette::Handler;
use super::overlays::{Mark, Overlay, OverlayView, Placement};
use crate::model::{AppModel, RemoteServer, ServerStatus};

pub(crate) fn status_color(server: &RemoteServer, model: &AppModel) -> Hsla {
    let theme = &model.theme;
    match server.status {
        ServerStatus::Connected => theme.accent,
        ServerStatus::Connecting | ServerStatus::Restarting | ServerStatus::Stopping => {
            theme.warning
        }
        ServerStatus::Disconnected if server.error.is_some() => theme.danger,
        ServerStatus::Disconnected => theme.fg_dim,
    }
}

pub(crate) fn status_label(server: &RemoteServer) -> SharedString {
    muxy_ui::l10n::translate(server.status.label())
}

pub(crate) fn dot(color: Hsla, model: &AppModel) -> gpui::Div {
    div()
        .size(model.metrics.scaled(6.0))
        .flex_none()
        .rounded_full()
        .bg(color)
}

fn attention(server: &RemoteServer) -> usize {
    match server.status {
        ServerStatus::Connected => 0,
        ServerStatus::Disconnected if server.error.is_none() => 0,
        ServerStatus::Connecting | ServerStatus::Restarting | ServerStatus::Stopping => 1,
        ServerStatus::Disconnected => 2,
    }
}

fn section_label(servers: &[RemoteServer]) -> String {
    let offline = servers
        .iter()
        .filter(|server| server.status == ServerStatus::Disconnected)
        .count();
    let connecting = servers
        .iter()
        .filter(|server| {
            matches!(
                server.status,
                ServerStatus::Connecting | ServerStatus::Restarting
            )
        })
        .count();
    let mut label = tr!("Servers").to_string();
    if offline > 0 {
        label = format!("{label} · {}", tr!("%lld offline", offline));
    }
    if connecting > 0 {
        label = format!("{label} · {}", tr!("%lld connecting", connecting));
    }
    label
}

pub(crate) fn section(model: &AppModel, cx: &mut Context<AppModel>) -> AnyElement {
    let theme = &model.theme;
    let anchor = model.remote_anchor.clone();
    let open = matches!(model.overlay, Some(Overlay::RemoteServers));
    let servers = model.remote_servers();
    let dot = servers
        .iter()
        .filter(|server| attention(server) > 0)
        .max_by_key(|server| attention(server))
        .map(|server| ("remote-servers-dot", status_color(server, model)));
    super::sidebar::footer_button("remote-servers-section", section_label(&servers), model)
        .aria_expanded(open)
        .when(open, |button| button.bg(theme.hover))
        .button_interaction(cx.listener(|model, _, window, cx| {
            model.toggle_remote_popover(window, cx);
        }))
        .child(
            canvas(
                move |bounds, _, _| anchor.set(Some(bounds)),
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(super::sidebar::footer_icon(
            "remote-servers-section",
            Icon::Network,
            if open { theme.fg } else { theme.fg_muted },
            dot,
            model,
        ))
        .into_any_element()
}

fn server_row(server: &RemoteServer, model: &AppModel, cx: &mut Context<AppModel>) -> gpui::Div {
    let m = model.metrics;
    let theme = &model.theme;
    let id = server.entry.id;
    let group = SharedString::from(format!("remote-server-{id}"));
    let error = server.error.clone();
    let name = server.entry.name.clone();
    let owner = cx.weak_entity();
    div()
        .flex()
        .flex_col()
        .child(
            muxy_ui::popover::row(theme, m, group.clone(), true, false)
                .group(group.clone())
                .role(Role::TreeItem)
                .aria_label(name.clone())
                .aria_description(status_label(server))
                .debug_selector(move || format!("remote-server-{id}"))
                .on_click(cx.listener(move |model, _, window, cx| {
                    model.open_remote_servers(id, window, cx);
                }))
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |model, event: &gpui::MouseDownEvent, window, cx| {
                        model.open_server_menu(id, false, event.position, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(dot(status_color(server, model), model))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .child(server.entry.name.clone()),
                )
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_end()
                        .min_w(m.control_small())
                        .child(
                            div()
                                .text_size(m.font_footnote())
                                .text_color(theme.fg_muted)
                                .group_hover(group.clone(), |style| style.opacity(0.0))
                                .child(status_label(server)),
                        )
                        .child(edit_button(id, &name, group, model, cx)),
                )
                .child(accessibility::hidden_button(
                    format!("remote-server-actions-{id}"),
                    tr!("Actions for %@", &name),
                    move |position, window, cx| {
                        let _ = owner.update(cx, |model, cx| {
                            model.open_server_menu(id, false, position, window, cx);
                        });
                    },
                )),
        )
        .children(error.map(|error| {
            accessibility::announced(
                div()
                    .id(SharedString::from(format!("remote-server-error-{id}")))
                    .debug_selector(move || format!("remote-server-error-{id}"))
                    .px(m.scaled(muxy_ui::popover::ROW_PADDING) + m.scaled(12.0))
                    .pb(m.spacing2())
                    .text_size(m.font_footnote())
                    .text_color(theme.danger),
                error.clone(),
                true,
            )
            .child(error)
        }))
}

fn edit_button(
    id: ServerId,
    name: &str,
    group: SharedString,
    model: &AppModel,
    cx: &mut Context<AppModel>,
) -> AnyElement {
    let theme = &model.theme;
    div()
        .debug_selector(move || format!("remote-server-edit-{id}"))
        .absolute()
        .top_0()
        .right_0()
        .h_full()
        .flex()
        .items_center()
        .opacity(0.0)
        .group_hover(group, |style| style.opacity(1.0))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            IconButton::new(
                SharedString::from(format!("remote-server-edit-{id}")),
                tr!("Edit…"),
                Icon::Pencil,
                model.metrics.icon_sm(),
                model.metrics.control_small(),
                theme.fg_muted,
                theme.fg,
            )
            .named(tr!("Edit %@", name))
            .tooltip(theme)
            .on_click(cx.listener(move |model, _, _, cx| {
                cx.stop_propagation();
                model.open_pair_form(Some(id), cx);
            })),
        )
        .into_any_element()
}

fn group_heading(group: Option<&str>, model: &AppModel, cx: &mut Context<AppModel>) -> AnyElement {
    let m = model.metrics;
    let name = group.map(str::to_owned);
    let hidden_name = name.clone();
    let key = group.unwrap_or_default();
    let selector = format!("remote-group-{key}");
    let title = group.map_or_else(|| tr!("Ungrouped"), |group| group.to_owned().into());
    let owner = cx.weak_entity();
    muxy_ui::popover::header(&model.theme, m)
        .debug_selector(move || selector.clone())
        .pt(m.spacing3())
        .on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |model, event: &gpui::MouseDownEvent, window, cx| {
                model.open_group_menu(name.as_deref(), event.position, window, cx);
                cx.stop_propagation();
            }),
        )
        .child(accessibility::label(
            SharedString::from(format!("remote-group-title-{key}")),
            title.clone(),
        ))
        .child(accessibility::hidden_button(
            format!("remote-group-actions-{key}"),
            tr!("Actions for %@", &title),
            move |position, window, cx| {
                let _ = owner.update(cx, |model, cx| {
                    model.open_group_menu(hidden_name.as_deref(), position, window, cx);
                });
            },
        ))
        .into_any_element()
}

pub(crate) struct RemotePopover;

impl OverlayView for RemotePopover {
    fn render(
        &self,
        _: Option<Mark>,
        model: &AppModel,
        window: &Window,
        cx: &mut Context<AppModel>,
    ) -> AnyElement {
        popover(model, window, cx)
    }

    fn placement(&self, model: &AppModel) -> Placement {
        Placement::Above(model.remote_anchor.clone())
    }

    fn marks_bounds(&self, _: &AppModel) -> bool {
        true
    }
}

fn popover(model: &AppModel, window: &Window, cx: &mut Context<AppModel>) -> AnyElement {
    list(model, window, cx)
        .key_context("Menu")
        .track_focus(&model.overlay_focus)
        .on_action(cx.listener(|model, _: &super::menu::DismissMenu, _, cx| {
            model.dismiss_overlay(cx);
        }))
        .into_any_element()
}

pub(crate) fn list(
    model: &AppModel,
    window: &Window,
    cx: &mut Context<AppModel>,
) -> gpui::Stateful<gpui::Div> {
    let m = model.metrics;
    let theme = &model.theme;
    let servers = model.remote_servers();
    let width = m
        .scaled(300.0)
        .min((window.viewport_size().width - px(16.0)).max(px(0.0)));
    let groups = crate::model::by_group(&servers, |server| &server.entry);
    let headed = groups.iter().any(|(group, _)| group.is_some());
    let mut rows = Vec::new();
    for (group, members) in groups {
        if headed {
            rows.push(group_heading(group, model, cx));
        }
        rows.extend(
            members
                .into_iter()
                .map(|server| server_row(server, model, cx).into_any_element()),
        );
    }
    let action = |id: &'static str, icon: Icon, label: SharedString| {
        muxy_ui::popover::row(theme, m, id, true, false)
            .role(Role::Button)
            .accessibility_id(id)
            .aria_label(label.clone())
            .debug_selector(move || id.into())
            .child(IconGlyph::new(icon, m.font_body(), theme.fg_muted))
            .child(label)
    };
    muxy_ui::popover::surface(theme, m)
        .id("remote-servers-popover")
        .role(Role::Group)
        .accessibility_id("remote-servers-popover")
        .aria_label(tr!("Servers"))
        .debug_selector(|| "remote-servers-popover".into())
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .w(width)
        .max_h((window.viewport_size().height - m.status_bar_height() - px(16.0)).max(px(0.0)))
        .overflow_y_scroll()
        .child(muxy_ui::popover::header(theme, m).child(tr!("Servers")))
        .when(servers.is_empty(), |list| {
            list.child(
                div()
                    .px(m.scaled(muxy_ui::popover::ROW_PADDING))
                    .pb(m.spacing2())
                    .text_color(theme.fg_muted)
                    .child(accessibility::label(
                        "remote-servers-empty",
                        tr!("No remote servers yet."),
                    )),
            )
        })
        .when(!rows.is_empty(), |list| {
            list.child(
                div()
                    .id("remote-servers-rows")
                    .role(Role::Tree)
                    .aria_label(tr!("Servers"))
                    .flex()
                    .flex_none()
                    .flex_col()
                    .gap(m.scaled(muxy_ui::popover::ROW_GAP))
                    .children(rows),
            )
        })
        .child(muxy_ui::popover::divider(theme, m))
        .child(
            action("remote-pair-server", Icon::Network, tr!("Pair with Link…"))
                .on_click(cx.listener(|model, _, _, cx| model.open_pair_form(None, cx))),
        )
        .child(
            action(
                "remote-copy-pair-link",
                Icon::Overlap,
                tr!("Copy My Pair Link"),
            )
            .on_click(cx.listener(|model, _, _, cx| model.copy_pairing_link(cx))),
        )
        .child(
            action(
                "remote-manage-servers",
                Icon::Settings,
                tr!("Manage Servers…"),
            )
            .on_click(cx.listener(|model, _, window, cx| {
                model.show_servers_settings(window, cx);
            })),
        )
}

pub(crate) fn command(model: &AppModel, cx: &Context<AppModel>) -> Command<Handler> {
    let _ = model;
    let model = cx.weak_entity();
    let title = super::workspace::commands::title(muxy_core::shortcuts::ShortcutId::ShowServers);
    Command::list(super::workspace::commands::SERVERS_PAGE, title, move |cx| {
        let mut servers = Registry::default();
        let pair: Handler = Rc::new(|model, _, cx| model.open_pair_form(None, cx));
        servers.register(
            Command::new("remote-pair-server", tr!("Pair with Link…"), pair)
                .keywords("Pair with Link Computer"),
        );
        let copy: Handler = Rc::new(|model, _, cx| model.copy_pairing_link(cx));
        servers.register(
            Command::new("remote-copy-pair-link", tr!("Copy My Pair Link"), copy)
                .keywords("Copy My Pair Link Pairing Code Computer Phone"),
        );
        let manage: Handler = Rc::new(AppModel::show_servers_settings);
        servers.register(
            Command::new("remote-manage-servers", tr!("Manage Servers…"), manage)
                .keywords("Manage Servers Clients Pairing"),
        );
        let Some(model) = model.upgrade() else {
            return servers;
        };
        for server in model.read(cx).remote_servers() {
            servers.register(server_command(&server, model.downgrade()));
        }
        servers
    })
    .keywords(super::workspace::commands::search_words(
        muxy_core::shortcuts::ShortcutId::ShowServers,
    ))
}

#[allow(
    clippy::too_many_lines,
    reason = "One palette page of a server's actions"
)]
fn server_command(server: &RemoteServer, model: gpui::WeakEntity<AppModel>) -> Command<Handler> {
    let id = server.entry.id;
    let title = format!("{}  ·  {}", server.entry.name, status_label(server));
    Command::list(format!("remote-{id}"), title, move |cx| {
        let mut actions = Registry::default();
        let Some(server) = model.upgrade().and_then(|model| {
            model
                .read(cx)
                .remote_servers()
                .into_iter()
                .find(|server| server.entry.id == id)
        }) else {
            return actions;
        };
        let handler =
            |action: fn(&mut AppModel, ServerId, &mut Window, &mut Context<AppModel>)| -> Handler {
                Rc::new(move |model, window, cx| action(model, id, window, cx))
            };
        actions.register(
            Command::new(
                "new-tab",
                tr!("New Tab"),
                handler(|model, id, _, cx| model.new_remote_home_tab(id, cx)),
            )
            .keywords("New Tab"),
        );
        actions.register(
            Command::new(
                "add-project",
                tr!("Add Project…"),
                handler(|model, id, _, cx| model.open_remote_project_picker(id, cx)),
            )
            .keywords("Add Project"),
        );
        let connected = matches!(
            server.status,
            ServerStatus::Connected | ServerStatus::Connecting
        );
        actions.register(
            Command::new(
                "connect",
                if connected {
                    tr!("Reconnect")
                } else {
                    tr!("Connect")
                },
                handler(|model, id, _, cx| model.reconnect_remote_server(id, cx)),
            )
            .keywords(if connected { "Reconnect" } else { "Connect" }),
        );
        if connected {
            actions.register(
                Command::new(
                    "disconnect",
                    tr!("Disconnect"),
                    handler(|model, id, _, cx| model.disconnect_remote_servers(&[id], cx)),
                )
                .keywords("Disconnect"),
            );
        }
        actions.register(
            Command::new(
                "edit",
                tr!("Edit…"),
                handler(|model, id, _, cx| model.open_pair_form(Some(id), cx)),
            )
            .keywords("Edit"),
        );
        actions.register(
            Command::new(
                "remove",
                tr!("Remove…"),
                handler(|model, id, window, cx| {
                    model.confirm_forget_servers(vec![id], window.window_handle(), cx);
                }),
            )
            .keywords("Remove"),
        );
        actions
    })
    .keywords(
        [
            server.entry.destination(),
            server.entry.group.as_deref().unwrap_or_default(),
        ]
        .join(" "),
    )
}

pub(super) fn input(
    model: &AppModel,
    cx: &mut Context<AppModel>,
    label: &'static str,
    id: &str,
    placeholder: &'static str,
    text: &str,
) -> Entity<TextInput> {
    let style = InputStyle::field(&model.theme, &model.metrics);
    let text = text.to_owned();
    let id = format!("settings-field-{id}");
    cx.new(|cx| {
        TextInput::new(style, cx)
            .with_placeholder_key(placeholder)
            .with_accessible_label(label)
            .with_accessibility_id(id)
            .with_text(text)
    })
}

impl AppModel {
    pub(crate) fn toggle_remote_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.is_open() {
            return;
        }
        if matches!(self.overlay, Some(Overlay::RemoteServers)) {
            self.dismiss_overlay(cx);
            return;
        }
        self.dismiss_overlay(cx);
        self.open_overlay(Overlay::RemoteServers, cx);
        self.overlay_focus.focus(window);
        cx.notify();
    }

    pub(crate) fn open_remote_servers(
        &mut self,
        server: ServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(listed) = self
            .remote_servers()
            .into_iter()
            .find(|listed| listed.entry.id == server)
        else {
            return;
        };
        let mut registry = Registry::default();
        registry.register(command(self, cx));
        registry.register(server_command(&listed, cx.weak_entity()));
        self.show_palette(registry, Some(&format!("remote-{server}")), window, cx);
    }
}

pub(super) fn field(label: &str, input: AnyElement, model: &AppModel) -> gpui::Div {
    super::git::form_field(label, input, model)
}

pub(super) fn modal(
    model: &AppModel,
    window: &Window,
    id: &'static str,
    title: SharedString,
) -> gpui::Stateful<gpui::Div> {
    muxy_ui::popover::modal_card(
        &model.theme,
        model.metrics,
        window.viewport_size(),
        id,
        title,
        model.metrics.scaled(460.0),
    )
    .debug_selector(move || id.into())
}

pub(super) fn title(text: &str, model: &AppModel) -> gpui::Div {
    div()
        .text_size(model.metrics.font_headline())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.to_owned())
}
