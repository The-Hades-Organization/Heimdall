//! Pairing with the other phone and undoing it.

use std::sync::Arc;
use std::time::Duration;

use heimdall_types::Peer;
use heimdall_view::outlook::{Phase, peer_name};
use heimdall_view::pairing::{self as view, QrPicture, Scan, Tab, Unpairing, Waited};

use crate::session::{ANSWER, BROKE, Session, State, Work, caught, wall_clock, within};

/// This only sends word to what waits.
const QUICK: Duration = Duration::from_secs(15);
/// How long the engine may outlive the invitation before the screen gives up on it.
const INVITATION_GRACE: Duration = Duration::from_secs(10);
const NOT_DRAWN: &str =
    "O Heimdall não conseguiu desenhar o código. Atualize o app e tente de novo.";

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Code {
    #[default]
    Making,
    Ready(QrPicture),
    Expired,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pairing {
    pub tab: Tab,
    pub code: Code,
    pub scan: Scan,
    /// The name of the phone that would stop being paired.
    pub replaces: Option<String>,
}

impl State {
    fn next_turn(&mut self) -> u32 {
        self.screens.pairing_turn = self.screens.pairing_turn.wrapping_add(1);
        self.screens.pairing_turn
    }

    /// The pairing screen, if it still waits for the answer of this turn.
    fn pairing(&mut self, turn: u32) -> Option<&mut Pairing> {
        let is_current = self.screens.pairing_turn == turn;
        self.screens.pairing.as_mut().filter(|_| is_current)
    }

    fn change_peer(&mut self, peer: Option<Peer>) {
        self.screens.holds_link = false;
        self.next_attempt();
        self.forget_plan(Phase::Resting);
        self.know_peer(peer);
    }
}

impl<W: Work> Session<W> {
    /// Opens the screen, which starts by showing a code.
    pub fn open_pairing(self: &Arc<Self>) {
        if self.is_blocked_by_copy() {
            return;
        }
        self.change(|state| {
            state.next_attempt();
            state.give_up_comparison();
            state.screens.holds_link = true;
            state.screens.pairing = Some(Pairing {
                replaces: state.peer.as_ref().map(|peer| peer_name(&peer.name)),
                ..Pairing::default()
            });
        });
        self.show_code();
    }

    /// Without the person having paired.
    pub fn leave_pairing(self: &Arc<Self>) {
        let was_open = self.change(|state| {
            state.next_turn();
            state.screens.pairing.take().is_some()
        });
        if !was_open {
            return;
        }
        let session = self.clone();
        self.runtime.spawn(async move {
            session.cancel_link().await;
            // A pairing given up at the last moment may have worked.
            let peer = within(ANSWER, session.work.peer()).await;
            let is_over = session.change(|state| {
                // The screen may be open again.
                if state.screens.pairing.is_some() {
                    return false;
                }
                state.screens.holds_link = false;
                match peer {
                    Ok(Some(peer)) if state.peer.as_ref() != Some(&peer) => {
                        state.change_peer(Some(peer));
                    }
                    Ok(_) => {}
                    Err(reason) => state.peer_failure = Some(reason),
                }
                true
            });
            // The search for the phone already paired had stopped for this screen.
            if is_over {
                session.reload(false);
            }
        });
    }

    /// Best effort: whatever was under way also ends on its own.
    async fn cancel_link(&self) {
        if let Err(reason) = within(QUICK, self.work.cancel_link()).await {
            heimdall_core::log(&format!("cancel_link: {reason}"));
        }
    }

    pub fn show_code(self: &Arc<Self>) {
        let turn = self.change(|state| {
            let turn = state.next_turn();
            let pairing = state.pairing(turn)?;
            pairing.tab = Tab::Show;
            pairing.code = Code::Making;
            Some(turn)
        });
        if let Some(turn) = turn {
            let session = self.clone();
            self.runtime.spawn(async move {
                session.cancel_link().await;
                while session.is_current(turn) {
                    session.offer_code(turn).await;
                }
            });
        }
    }

    fn is_current(&self, turn: u32) -> bool {
        self.change(|state| state.pairing(turn).is_some())
    }

    fn set_code(&self, turn: u32, code: Code) {
        self.change(|state| {
            if let Some(pairing) = state.pairing(turn) {
                pairing.code = code;
            }
        });
    }

    /// Ends the turn unless another code has to follow.
    async fn offer_code(self: &Arc<Self>, turn: u32) {
        // Android may ask the person for permission first, so there is no limit.
        let invitation = caught(BROKE, self.work.invite()).await;
        let drawn = invitation.and_then(|invitation| {
            let picture = QrPicture::read(&invitation.qr_svg).ok_or(NOT_DRAWN)?;
            Ok((picture, invitation.expires_at))
        });
        let (picture, expires_at) = match drawn {
            Ok(drawn) => drawn,
            Err(reason) => return self.end_code(turn, Code::Failed(reason)),
        };
        self.set_code(turn, Code::Ready(picture));
        let valid_ms = expires_at.saturating_sub(wall_clock());
        let limit = Duration::from_millis(valid_ms) + INVITATION_GRACE;
        let answer = within(limit, self.work.wait_for_peer()).await;
        if !self.is_current(turn) {
            return;
        }
        let answer = self.confirm(answer.map(Some)).await;
        let has_expired = wall_clock() >= expires_at;
        let is_shown = self.change(|state| state.is_shown);
        match view::after_waiting(answer, has_expired, valid_ms, is_shown) {
            Waited::Paired(peer) => self.finish_pairing(turn, peer),
            Waited::Again => {}
            Waited::Expired => self.end_code(turn, Code::Expired),
            Waited::Failed(reason) => self.end_code(turn, Code::Failed(reason)),
        }
    }

    fn end_code(&self, turn: u32, code: Code) {
        self.set_code(turn, code);
        self.change(|state| {
            if state.screens.pairing_turn == turn {
                state.next_turn();
            }
        });
    }

    /// Opens the camera.
    pub fn scan(self: &Arc<Self>) {
        let turn = self.change(|state| {
            let is_running = state.screens.pairing.as_ref()?.scan == Scan::Running;
            if is_running {
                return None;
            }
            let turn = state.next_turn();
            let pairing = state.pairing(turn)?;
            pairing.tab = Tab::Scan;
            pairing.scan = Scan::Running;
            Some(turn)
        });
        let Some(turn) = turn else { return };
        let session = self.clone();
        self.runtime.spawn(async move {
            session.cancel_link().await;
            let answer = caught(BROKE, session.work.scan_invitation()).await;
            let next = match session.confirm(answer).await {
                Ok(Some(peer)) => return session.finish_pairing(turn, peer),
                Ok(None) => Scan::Idle,
                Err(reason) => Scan::Failed(reason),
            };
            session.change(|state| {
                if let Some(pairing) = state.pairing(turn) {
                    pairing.scan = next;
                }
            });
        });
    }

    /// The pairing may have worked even when its answer got lost.
    async fn confirm(&self, answer: Result<Option<Peer>, String>) -> Result<Option<Peer>, String> {
        let Err(reason) = answer else { return answer };
        let before = self.change(|state| state.peer.clone());
        match within(ANSWER, self.work.peer()).await {
            Ok(Some(peer)) if view::has_worked(before.as_ref(), &peer) => Ok(Some(peer)),
            Ok(_) | Err(_) => Err(reason),
        }
    }

    fn finish_pairing(self: &Arc<Self>, turn: u32, peer: Peer) {
        let name = peer_name(&peer.name);
        let is_current = self.change(|state| {
            let is_current = state.pairing(turn).is_some();
            if is_current {
                state.next_turn();
                state.screens.pairing = None;
                state.change_peer(Some(peer));
            }
            is_current
        });
        if is_current {
            self.notify(view::paired_with(&name));
            self.reload(false);
        }
    }

    // Undoing it.

    pub fn ask_unpair(&self) {
        if !self.is_blocked_by_copy() {
            self.change(|state| state.screens.unpairing = Some(Unpairing::Asking));
        }
    }

    /// What is under way goes on.
    pub fn close_unpair(&self) {
        self.change(|state| state.screens.unpairing = None);
    }

    pub fn unpair(self: &Arc<Self>) {
        if self.is_blocked_by_copy() {
            return;
        }
        let name = self.change(|state| {
            let stage = state.screens.unpairing.as_mut()?;
            if *stage == Unpairing::Running {
                return None;
            }
            *stage = Unpairing::Running;
            Some(peer_name(state.peer.as_ref().map_or("", |peer| &peer.name)))
        });
        let Some(name) = name else { return };
        let session = self.clone();
        self.runtime.spawn(async move {
            let mut result = within(ANSWER, session.work.forget_peer()).await;
            if result.is_err() && matches!(within(ANSWER, session.work.peer()).await, Ok(None)) {
                result = Ok(());
            }
            match result {
                Ok(()) => {
                    session.change(|state| {
                        state.change_peer(None);
                        state.screens.unpairing = None;
                    });
                    session.notify(view::unpaired(&name));
                }
                // The dialog may have been closed meanwhile.
                Err(reason) => session.change(|state| {
                    if let Some(stage) = &mut state.screens.unpairing {
                        *stage = Unpairing::Failed(reason);
                    }
                }),
            }
        });
    }
}
