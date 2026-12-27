//! What is open over the main screen, or in place of it, and what each one asks of the
//! engine.

use std::future::Future;
use std::sync::Arc;

use heimdall_engine::{Engine, Host};
use heimdall_types::{Action, Arrival, Copied, Game, Invitation, Peer};
use heimdall_view::closing::Closing;
use heimdall_view::pairing::Unpairing;

use crate::arrivals::Arrivals;
use crate::drive::Drive;
use crate::pairing::Pairing;
use crate::setup::Setup;

/// The part of [`crate::Work`] that these screens need.
pub trait ScreenWork: Send + Sync + 'static {
    fn invite(&self) -> impl Future<Output = Result<Invitation, String>> + Send;
    fn wait_for_peer(&self) -> impl Future<Output = Result<Peer, String>> + Send;
    fn scan_invitation(&self) -> impl Future<Output = Result<Option<Peer>, String>> + Send;
    fn cancel_link(&self) -> impl Future<Output = Result<(), String>> + Send;
    fn forget_peer(&self) -> impl Future<Output = Result<(), String>> + Send;
    fn prepare_pairing(&self) -> impl Future<Output = Result<(), String>> + Send;
    fn pair(&self) -> impl Future<Output = Result<bool, String>> + Send;
    fn perform(&self, action: Action) -> impl Future<Output = Result<(), String>> + Send;
    fn close_game(&self, game: Game) -> impl Future<Output = Result<(), String>> + Send;
    fn arrivals(&self) -> impl Future<Output = Result<Vec<Arrival>, String>> + Send;
    fn use_arrival(&self, arrival: Arrival) -> impl Future<Output = Result<Copied, String>> + Send;
    fn drop_arrival(
        &self,
        save_id: String,
        fingerprint: String,
    ) -> impl Future<Output = Result<(), String>> + Send;
}

/// Each one is the method of the engine with the same name.
impl<H: Host> ScreenWork for Arc<Engine<H>> {
    async fn invite(&self) -> Result<Invitation, String> {
        Engine::invite(self).await
    }

    async fn wait_for_peer(&self) -> Result<Peer, String> {
        Engine::wait_for_peer(self).await
    }

    async fn scan_invitation(&self) -> Result<Option<Peer>, String> {
        Engine::scan_invitation(self).await
    }

    async fn cancel_link(&self) -> Result<(), String> {
        Engine::cancel_link(self).await
    }

    async fn forget_peer(&self) -> Result<(), String> {
        Engine::forget_peer(self).await
    }

    async fn prepare_pairing(&self) -> Result<(), String> {
        Engine::prepare_pairing(self).await
    }

    async fn pair(&self) -> Result<bool, String> {
        Engine::pair(self).await
    }

    async fn perform(&self, action: Action) -> Result<(), String> {
        Engine::perform(self, action).await
    }

    async fn close_game(&self, game: Game) -> Result<(), String> {
        Engine::close_game(self, game).await
    }

    async fn arrivals(&self) -> Result<Vec<Arrival>, String> {
        Engine::arrivals(self).await
    }

    async fn use_arrival(&self, arrival: Arrival) -> Result<Copied, String> {
        Engine::use_arrival(self, arrival).await
    }

    async fn drop_arrival(&self, save_id: String, fingerprint: String) -> Result<(), String> {
        Engine::drop_arrival(self, save_id, fingerprint).await
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screens {
    pub setup: Setup,
    /// `None` while the screen that pairs with the other phone is closed.
    pub pairing: Option<Pairing>,
    /// `None` while its dialog is closed, as with the next one.
    pub unpairing: Option<Unpairing>,
    pub closing: Option<(Game, Closing)>,
    pub arrivals: Arrivals,
    pub drive: Drive,
    /// Changing tabs or leaving makes an earlier answer about the pairing worthless.
    pub(crate) pairing_turn: u32,
    /// The pairing uses the connection, so nothing else may. A little longer than the
    /// screen is open.
    pub(crate) holds_link: bool,
}

impl Screens {
    /// Something that the person has to finish or leave first, or that is still going on.
    pub(crate) fn is_errand(&self) -> bool {
        self.setup.is_shown()
            || self.pairing.is_some()
            || self.holds_link
            || self.unpairing.is_some()
            || self.closing.is_some()
            || self.arrivals.is_busy
    }
}
