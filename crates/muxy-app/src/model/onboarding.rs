use std::path::Path;

use gpui::{AppContext as _, Context, Entity};
use muxy_app_core::{ProjectId, ServerId};
use muxy_ui::tr;

use super::AppModel;
use super::extensions::ActiveInstall;
use crate::extensions::io;
use crate::extensions::marketplace::{self, ExtensionDetails};
use crate::views::onboarding::art::ArtView;
use crate::views::overlays::Overlay;

const OFFERED: [&str; 2] = ["files", "git"];

type Fetch = fn(&str) -> Result<ExtensionDetails, String>;
type Download = fn(&ExtensionDetails, &Path) -> Result<tempfile::TempDir, String>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Step {
    Welcome,
    Server,
    Projects,
    Extensions,
    Agents,
    Composer,
    Remote,
    Shortcuts,
}

impl Step {
    pub(crate) const ALL: [Self; 8] = [
        Self::Welcome,
        Self::Server,
        Self::Projects,
        Self::Extensions,
        Self::Agents,
        Self::Composer,
        Self::Remote,
        Self::Shortcuts,
    ];

    pub(crate) fn index(self) -> usize {
        self as usize
    }

    pub(crate) fn next(self) -> Option<Self> {
        Self::ALL.get(self.index() + 1).copied()
    }

    pub(crate) fn previous(self) -> Option<Self> {
        Self::ALL.get(self.index().checked_sub(1)?).copied()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum OfferState {
    Loading,
    Unavailable(String),
    Ready,
    Queued,
    Installing,
    Enabling,
    Done,
    Failed(String),
}

impl OfferState {
    fn can_start(&self) -> bool {
        matches!(self, Self::Ready | Self::Done | Self::Failed(_))
    }
}

pub(crate) struct Offer {
    pub(crate) name: &'static str,
    pub(crate) selected: bool,
    pub(crate) details: Option<ExtensionDetails>,
    pub(crate) state: OfferState,
}

pub(crate) struct Tour {
    pub(crate) step: Step,
    pub(crate) art: Entity<ArtView>,
    known_projects: Option<Vec<ProjectId>>,
    known_servers: Option<Vec<ServerId>>,
    pub(crate) added_project: Option<String>,
    pub(crate) added_server: Option<String>,
}

pub(crate) struct Onboarding {
    pub(crate) tour: Option<Tour>,
    pub(crate) offers: Vec<Offer>,
    pub(super) fetch: Fetch,
    pub(super) download: Download,
}

impl Default for Onboarding {
    fn default() -> Self {
        Self {
            tour: None,
            offers: Vec::new(),
            fetch: marketplace::detail,
            download: marketplace::download,
        }
    }
}

impl Onboarding {
    pub(crate) fn installing(&self) -> bool {
        self.offers.iter().any(|offer| {
            matches!(
                offer.state,
                OfferState::Queued | OfferState::Installing | OfferState::Enabling
            )
        })
    }
}

impl AppModel {
    pub(crate) fn open_onboarding(&mut self, cx: &mut Context<Self>) {
        if self.onboarding.tour.is_none() {
            if !self.onboarding.installing() {
                self.onboarding.offers.clear();
            }
            let model = cx.weak_entity();
            let art = cx.new(|cx| ArtView::new(model, cx));
            self.onboarding.tour = Some(Tour {
                step: Step::Welcome,
                art,
                known_projects: None,
                known_servers: None,
                added_project: None,
                added_server: None,
            });
        }
        self.open_overlay(Overlay::Onboarding, cx);
        self.focus_owner.request(&self.overlay_focus);
        cx.notify();
    }

    fn project_ids(&self) -> Vec<ProjectId> {
        self.state
            .projects()
            .iter()
            .map(|project| project.id)
            .collect()
    }

    fn server_ids(&self) -> Vec<ServerId> {
        self.settings.servers.iter().map(|entry| entry.id).collect()
    }

    pub(crate) fn step_onboarding(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(tour) = &self.onboarding.tour else {
            return;
        };
        let target = if forward {
            tour.step.next()
        } else {
            tour.step.previous()
        };
        match target {
            Some(step) => self.show_onboarding_step(step, cx),
            None if forward => self.finish_onboarding(cx),
            None => {}
        }
    }

    pub(crate) fn show_onboarding_step(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(tour) = &mut self.onboarding.tour else {
            return;
        };
        if tour.step == step {
            return;
        }
        tour.step = step;
        let art = tour.art.clone();
        if step == Step::Extensions {
            self.load_offers(cx);
        }
        art.update(cx, |art, cx| art.show(step, cx));
        self.focus_owner.request(&self.overlay_focus);
        cx.notify();
    }

    pub(crate) fn finish_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding.tour = None;
        if matches!(self.overlay, Some(Overlay::Onboarding)) {
            self.close_overlay(cx);
        }
        if !self.appearance.onboarding_completed {
            self.appearance.onboarding_completed = true;
            self.save_appearance(cx);
        }
        cx.notify();
    }

    pub(crate) fn add_project_from_onboarding(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let known = self.project_ids();
        if let Some(tour) = &mut self.onboarding.tour {
            tour.known_projects = Some(known);
        }
        self.open_project_picker_on(ServerId::local(), window, cx);
    }

    pub(crate) fn add_server_from_onboarding(&mut self, cx: &mut Context<Self>) {
        let known = self.server_ids();
        if let Some(tour) = &mut self.onboarding.tour {
            tour.known_servers = Some(known);
        }
        self.open_server_form(None, cx);
    }

    pub(crate) fn sync_onboarding(&mut self, cx: &mut Context<Self>) {
        self.note_onboarding_additions();
        if self.overlay.is_some() || self.onboarding.tour.is_none() {
            return;
        }
        self.overlay = Some(Overlay::Onboarding);
        self.focus_owner.request(&self.overlay_focus);
        cx.notify();
    }

    fn note_onboarding_additions(&mut self) {
        let Some(tour) = &mut self.onboarding.tour else {
            return;
        };
        if let Some(known) = &tour.known_projects
            && let Some(project) = self
                .state
                .projects()
                .iter()
                .filter(|project| !project.home)
                .rfind(|project| !known.contains(&project.id))
        {
            tour.added_project = Some(project.name.clone());
            tour.known_projects = None;
        }
        if let Some(known) = &tour.known_servers
            && let Some(entry) = self
                .settings
                .servers
                .iter()
                .rfind(|entry| !known.contains(&entry.id))
        {
            tour.added_server = Some(entry.name.clone());
            tour.known_servers = None;
        }
    }

    pub(crate) fn hold_onboarding_focus(&self, window: &mut gpui::Window, cx: &gpui::App) {
        if matches!(self.overlay, Some(Overlay::Onboarding))
            && !self.dialogs.is_open()
            && !self.overlay_focus.contains_focused(window, cx)
        {
            self.overlay_focus.focus(window);
        }
    }

    fn load_offers(&mut self, cx: &mut Context<Self>) {
        if self.onboarding.offers.is_empty() {
            self.onboarding.offers = OFFERED
                .into_iter()
                .map(|name| Offer {
                    name,
                    selected: true,
                    details: None,
                    state: OfferState::Unavailable(String::new()),
                })
                .collect();
        }
        let fetch = self.onboarding.fetch;
        let registry = &self.extensions.registry;
        for offer in &mut self.onboarding.offers {
            if !matches!(offer.state, OfferState::Unavailable(_)) {
                continue;
            }
            if let Some(extension) = registry.extensions.get(offer.name) {
                offer.details = Some(ExtensionDetails::from(extension));
                offer.state = OfferState::Ready;
                continue;
            }
            offer.state = OfferState::Loading;
            let name = offer.name;
            cx.spawn(async move |model, cx| {
                let result = io::network(move || fetch(name)).await;
                let _ = model.update(cx, |model, cx| model.receive_offer(name, result, cx));
            })
            .detach();
        }
        cx.notify();
    }

    fn receive_offer(
        &mut self,
        name: &str,
        result: Result<ExtensionDetails, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(offer) = self
            .offer_mut(name)
            .filter(|offer| offer.state == OfferState::Loading)
        else {
            return;
        };
        match result {
            Ok(details) if details.name == name => {
                offer.details = Some(details);
                offer.state = OfferState::Ready;
            }
            Ok(_) => {
                offer.state = OfferState::Unavailable(
                    tr!("The marketplace answered with a different extension.").to_string(),
                );
            }
            Err(error) => offer.state = OfferState::Unavailable(error),
        }
        cx.notify();
    }

    fn offer_mut(&mut self, name: &str) -> Option<&mut Offer> {
        self.onboarding
            .offers
            .iter_mut()
            .find(|offer| offer.name == name)
    }

    pub(crate) fn retry_offers(&mut self, cx: &mut Context<Self>) {
        self.load_offers(cx);
    }

    pub(crate) fn toggle_offer(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(offer) = self.offer_mut(name) {
            offer.selected = !offer.selected;
            cx.notify();
        }
    }

    pub(crate) fn offers_to_install(&self) -> usize {
        if !self.extensions_loaded() || self.onboarding.installing() {
            return 0;
        }
        self.onboarding
            .offers
            .iter()
            .filter(|offer| {
                offer.selected
                    && offer.state.can_start()
                    && self.extensions.registry.enabled(offer.name).is_none()
            })
            .count()
    }

    pub(crate) fn install_offers(&mut self, cx: &mut Context<Self>) {
        if self.offers_to_install() == 0 {
            return;
        }
        let registry = &self.extensions.registry;
        for offer in &mut self.onboarding.offers {
            if offer.selected && offer.state.can_start() && registry.enabled(offer.name).is_none() {
                offer.state = OfferState::Queued;
            }
        }
        self.advance_offers(cx);
        self.focus_owner.request(&self.overlay_focus);
        cx.notify();
    }

    fn advance_offers(&mut self, cx: &mut Context<Self>) {
        loop {
            if self.extensions.installs.active.is_some()
                || self.onboarding.offers.iter().any(|offer| {
                    matches!(offer.state, OfferState::Installing | OfferState::Enabling)
                })
            {
                return;
            }
            let Some(offer) = self
                .onboarding
                .offers
                .iter()
                .find(|offer| offer.state == OfferState::Queued)
            else {
                return;
            };
            let name = offer.name;
            let details = offer.details.clone();
            let registry = &self.extensions.registry;
            let enabled = registry.enabled(name).is_some();
            let installed = registry.extensions.contains_key(name);
            if enabled {
                self.settle_offer(name, Ok(()), cx);
            } else if installed {
                self.enable_offer(name, cx);
                return;
            } else if let Some(details) = details {
                if let Some(offer) = self.offer_mut(name) {
                    offer.state = OfferState::Installing;
                }
                let download = self.onboarding.download;
                if self.install_marketplace_extension_with(details, download, cx) {
                    return;
                }
                let error = tr!("The extension could not be installed.").to_string();
                self.settle_offer(name, Err(error), cx);
            } else {
                let error = tr!("The extension could not be found.").to_string();
                self.settle_offer(name, Err(error), cx);
            }
        }
    }

    pub(super) fn onboarding_install_finished(&mut self, cx: &mut Context<Self>) {
        let installing = self
            .onboarding
            .offers
            .iter()
            .find(|offer| offer.state == OfferState::Installing)
            .map(|offer| offer.name);
        let Some(name) = installing else {
            if self.onboarding.installing() {
                self.surface_finished_job(cx);
            }
            self.advance_offers(cx);
            return;
        };
        let finished = self.extensions.installs.finished.as_ref();
        let ours = finished.is_some_and(|finished| {
            matches!(&finished.job, ActiveInstall::Install { name: job } | ActiveInstall::Update { name: job } if job == name)
        });
        if !ours {
            return;
        }
        let error = self
            .extensions
            .installs
            .finished
            .take()
            .and_then(|finished| finished.error);
        match error {
            Some(error) => {
                self.settle_offer(name, Err(error), cx);
                self.advance_offers(cx);
            }
            None => self.enable_offer(name, cx),
        }
    }

    fn surface_finished_job(&mut self, cx: &mut Context<Self>) {
        let Some(finished) = self.extensions.installs.finished.take() else {
            return;
        };
        if let Some(error) = finished.error {
            self.fail(error, cx);
        } else if let Some(status) = finished.status {
            self.show_notice(status, cx);
        }
    }

    fn enable_offer(&mut self, name: &'static str, cx: &mut Context<Self>) {
        if let Some(offer) = self.offer_mut(name) {
            offer.state = OfferState::Enabling;
        }
        let task = self.set_extension_enabled(name, true, cx);
        cx.spawn(async move |model, cx| {
            let result = task.await;
            let _ = model.update(cx, |model, cx| {
                model.settle_offer(name, result, cx);
                model.advance_offers(cx);
            });
        })
        .detach();
    }

    fn settle_offer(&mut self, name: &str, result: Result<(), String>, cx: &mut Context<Self>) {
        let failure = result.as_ref().err().cloned();
        if let Some(offer) = self.offer_mut(name) {
            offer.state = match result {
                Ok(()) => OfferState::Done,
                Err(error) => OfferState::Failed(error),
            };
        }
        if self.onboarding.tour.is_none() {
            if let Some(error) = failure {
                self.fail(tr!("Could not set up %@: %@", name, error).to_string(), cx);
            } else if !self.onboarding.installing()
                && !self
                    .onboarding
                    .offers
                    .iter()
                    .any(|offer| matches!(offer.state, OfferState::Failed(_)))
            {
                self.show_notice(tr!("Your extensions are ready.").to_string(), cx);
            }
        }
        cx.notify();
    }
}
