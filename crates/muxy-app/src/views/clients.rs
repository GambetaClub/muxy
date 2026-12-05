use std::time::{SystemTime, UNIX_EPOCH};

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use muxy_protocol::{
    DeviceKind, ListenerStatus, PairedDevice, PairingOffer, RemoteAccessState,
};
use muxy_ui::accessibility;
use muxy_ui::controls;
use muxy_ui::tr;

use super::servers_page::{card, style};
use crate::model::AppModel;

#[derive(Clone)]
pub(crate) struct Pairing {
    link: String,
}

impl Pairing {
    pub(crate) fn new(offer: &PairingOffer) -> Self {
        Self {
            link: offer.invite.to_link(),
        }
    }

    pub(crate) fn link(&self) -> &str {
        &self.link
    }
}

pub(crate) fn this_computer(model: &AppModel, cx: &Context<AppModel>) -> AnyElement {
    let m = model.servers_page.metrics;
    let access = model.client_access();
    let body = if !model.client_access_available() {
        note(
            &tr!("Connect to this computer's server to manage its clients."),
            false,
            model,
        )
    } else if let Some(state) = &access.state {
        card(model)
            .child(row(
                "clients-access",
                tr!("Allow clients"),
                Some(tr!(
                    "Let paired phones and computers reach this computer's server over the local network or a VPN. A paired phone gets full terminal access; a paired computer can also run commands and change or stop this server."
                )),
                controls::toggle(
                    style(model),
                    "clients-access",
                    &tr!("Allow clients"),
                    state.settings.enabled,
                    cx.listener({
                        let enabled = state.settings.enabled;
                        move |model, _, _, cx| model.set_client_access(!enabled, cx)
                    }),
                ).into_any_element(),
                true,
                model,
            ))
            .when(state.settings.enabled, |card| card.child(row(
                "clients-port",
                tr!("Port"),
                Some(tr!("From 1024 to 65535. Press Return to save.")),
                model.servers_page.port_input().map_or_else(
                    || div().into_any_element(),
                    |input| controls::text_field(style(model), "clients-port", input, Some(96.0)),
                ),
                false,
                model,
            )))
            .when(state.settings.enabled, |card| card.child(row(
                "clients-status",
                tr!("Status"),
                None,
                status(state, model),
                false,
                model,
            )))
            .when(state.settings.enabled, |card| card.child(stacked(
                "clients-pair",
                tr!("Pair a client"),
                tr!("Show a one-time link to paste on another computer."),
                pairing(state, model, cx),
                model,
            )))
            .when(state.settings.enabled || !state.devices.is_empty(), |card| card.child(stacked(
                "clients-paired",
                tr!("Clients"),
                tr!("Phones and other computers paired with this server. Revoking one disconnects it immediately."),
                clients(state, model, cx),
                model,
            )))
            .into_any_element()
    } else {
        note(&tr!("Loading clients…"), false, model)
    };
    div()
        .debug_selector(|| "clients-this-computer".into())
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(m.spacing4())
        .child(muxy_ui::form::section_heading(
            style(model),
            "clients-this-computer-heading",
            &tr!("Clients"),
        ))
        .children(
            access
                .error
                .as_deref()
                .map(|error| note(error, true, model)),
        )
        .child(body)
        .into_any_element()
}

fn note(text: &str, error: bool, model: &AppModel) -> AnyElement {
    let note = muxy_ui::form::note(style(model), text, error);
    if error {
        accessibility::announced(note.id("clients-error"), text.to_owned(), true).into_any_element()
    } else {
        note.id("clients-note")
            .role(Role::Label)
            .aria_value(text.to_owned())
            .into_any_element()
    }
}

fn row(
    id: &'static str,
    label: SharedString,
    description: Option<SharedString>,
    control: AnyElement,
    first: bool,
    model: &AppModel,
) -> AnyElement {
    let m = model.servers_page.metrics;
    let theme = &model.theme;
    div()
        .debug_selector(move || format!("{id}-row"))
        .min_w(px(0.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(m.spacing6())
        .px(m.spacing6())
        .py(m.spacing5())
        .when(!first, |row| row.border_t_1().border_color(theme.border))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .gap(m.spacing1())
                .child(label)
                .children(description.map(|description| {
                    div()
                        .text_size(m.font_footnote())
                        .text_color(theme.fg_muted)
                        .child(description)
                })),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn stacked(
    id: &'static str,
    label: SharedString,
    description: SharedString,
    content: AnyElement,
    model: &AppModel,
) -> AnyElement {
    let m = model.servers_page.metrics;
    let theme = &model.theme;
    div()
        .debug_selector(move || format!("{id}-row"))
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(m.spacing4())
        .px(m.spacing6())
        .py(m.spacing5())
        .border_t_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(m.spacing1())
                .child(label)
                .child(
                    div()
                        .text_size(m.font_footnote())
                        .text_color(theme.fg_muted)
                        .child(description),
                ),
        )
        .child(div().min_w(px(0.0)).child(content))
        .into_any_element()
}

fn status(state: &RemoteAccessState, model: &AppModel) -> AnyElement {
    let (text, failed) = match (&state.status, state.settings.enabled) {
        (ListenerStatus::Listening, _) => {
            (tr!("Listening on port %lld", state.settings.port), false)
        }
        (ListenerStatus::Failed(message), _) => (tr!("Not listening: %@", message), true),
        (ListenerStatus::Disabled, true) => (tr!("Starting"), false),
        (ListenerStatus::Disabled, false) => (tr!("Off"), false),
        (ListenerStatus::Unrecognized(_), _) => (tr!("Update Gambeterm to see this status"), false),
    };
    accessibility::announced(
        div()
            .id("clients-status")
            .accessibility_id("clients-status")
            .debug_selector(|| "clients-status".into())
            .text_color(if failed {
                model.theme.danger
            } else {
                model.theme.fg_muted
            }),
        text.clone(),
        failed,
    )
    .child(text)
    .into_any_element()
}

fn pairing(state: &RemoteAccessState, model: &AppModel, cx: &Context<AppModel>) -> AnyElement {
    let access = model.client_access();
    if access.pairing.is_none() {
        return div()
            .flex()
            .child(controls::button(
                style(model),
                "clients-show-code",
                controls::Button::secondary(&tr!("Show Pairing Code"))
                    .enabled(state.status == ListenerStatus::Listening && !access.busy),
                cx.listener(|model, _, _, cx| model.show_pairing_code(cx)),
            ))
            .into_any_element();
    }
    div()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(model.servers_page.metrics.scaled(10.0))
        .child(div().min_w(px(0.0)).text_color(model.theme.fg_muted).child(accessibility::label(
            "clients-code-hint",
            tr!(
                "On another computer, choose Pair with Link… in Settings → Servers and paste the link. It works once and expires in 5 minutes."
            ),
        )))
        .child(
            div()
                .flex()
                .gap(model.servers_page.metrics.scaled(8.0))
                .child(controls::button(
                    style(model),
                    "clients-copy-link",
                    controls::Button::secondary(&tr!("Copy Link")),
                    cx.listener(|model, _, _, cx| model.copy_pairing_link(cx)),
                ))
                .child(controls::button(
                    style(model),
                    "clients-cancel-code",
                    controls::Button::secondary(&tr!("Cancel")),
                    cx.listener(|model, _, _, cx| model.cancel_pairing(cx)),
                )),
        )
        .into_any_element()
}

fn clients(state: &RemoteAccessState, model: &AppModel, cx: &Context<AppModel>) -> AnyElement {
    if state.devices.is_empty() {
        return div()
            .text_color(model.theme.fg_muted)
            .child(accessibility::label(
                "clients-none",
                tr!("No clients paired yet."),
            ))
            .into_any_element();
    }
    let now = now();
    let busy = model.client_access().busy;
    div()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(model.servers_page.metrics.scaled(8.0))
        .children(state.devices.iter().map(|device| {
            let id = device.id;
            div()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(model.servers_page.metrics.scaled(12.0))
                .debug_selector(move || format!("clients-paired-{id}"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(div().truncate().child(accessibility::label(
                            SharedString::from(format!("clients-paired-name-{id}")),
                            device.name.clone(),
                        )))
                        .child(div().truncate().text_color(model.theme.fg_muted).child(
                            accessibility::label(
                                SharedString::from(format!("clients-paired-state-{id}")),
                                format!("{} · {}", kind(device.kind), presence(device, now)),
                            ),
                        )),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .gap(model.servers_page.metrics.scaled(8.0))
                        .child(controls::button(
                            style(model),
                            &format!("clients-revoke-{id}"),
                            controls::Button::secondary(&tr!("Revoke"))
                                .named(&tr!("Revoke %@", device.name.as_str()))
                                .enabled(!busy),
                            cx.listener(move |model, _, window, cx| {
                                model.confirm_revoke(id, window.window_handle(), cx);
                            }),
                        )),
                )
        }))
        .into_any_element()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn kind(kind: DeviceKind) -> SharedString {
    match kind {
        DeviceKind::Computer => tr!("Desktop"),
        DeviceKind::Phone | DeviceKind::Unrecognized(_) => tr!("Phone"),
    }
}

fn presence(device: &PairedDevice, now: u64) -> SharedString {
    if device.connected {
        return tr!("Connected");
    }
    let Some(seen) = device.last_seen else {
        return tr!("Never connected");
    };
    match now.saturating_sub(seen) {
        0..60 => tr!("Last seen just now"),
        seconds @ 60..3_600 => tr!("Last seen %lld min ago", seconds / 60),
        seconds @ 3_600..86_400 => tr!("Last seen %lld h ago", seconds / 3_600),
        seconds => tr!("Last seen %lld d ago", seconds / 86_400),
    }
}
