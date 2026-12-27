//! What Heimdall shows and takes outside its screen: the tile, the widgets, their button
//! and the work with the app closed. The same as `shortcuts.rs` of today's interface.

use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use heimdall_engine::{Engine, Host};
use heimdall_types::{
    Ahead, Backups, Glance, GlanceList, Peer, RestoreFailure, Restored, Shortcuts, Snapshot,
};
use heimdall_view::outlook::{Outlook, Phase};
use heimdall_view::record::{self, Record};
use heimdall_view::shortcuts::{Shortcut, TAP_LIFE_MS, is_tap_fresh};
use heimdall_view::{glance, panel};
use tokio::time::Instant;

use super::{ANSWER, Note, Session, State, TOOK_TOO_LONG, Work, wall_clock, within};
use crate::drive::WithDrive;
use crate::store::Closed;

/// Coming back to the app and learning that a shortcut did it take less than this.
const RETURN: Duration = Duration::from_secs(5);

/// What the backups and everything outside the screen ask of the engine.
pub trait Keeper: Send + Sync + 'static {
    /// Where only this app gets. `None` when there is none, and then nothing is remembered.
    fn folder(&self) -> Option<PathBuf>;
    fn backups(&self) -> impl Future<Output = Result<Backups, String>> + Send;
    fn restore(&self, id: String) -> impl Future<Output = Result<Restored, RestoreFailure>> + Send;
    fn accept(&self, id: String) -> impl Future<Output = Result<(), RestoreFailure>> + Send;
    fn show_glance(&self, glance: Glance) -> impl Future<Output = Result<(), String>> + Send;
    fn keep_list(&self, list: GlanceList);
    fn works_ahead(&self) -> impl Future<Output = Result<Ahead, String>> + Send;
    fn set_works_ahead(
        &self,
        on: bool,
        sends: bool,
    ) -> impl Future<Output = Result<(), String>> + Send;
    fn shortcuts(&self) -> impl Future<Output = Result<Shortcuts, String>> + Send;
    fn add_shortcut(&self, shortcut: Shortcut)
    -> impl Future<Output = Result<bool, String>> + Send;
}

/// Each one is the method of the engine with the same name.
impl<H: Host> Keeper for WithDrive<H> {
    fn folder(&self) -> Option<PathBuf> {
        Engine::private_folder(self).ok()
    }

    async fn backups(&self) -> Result<Backups, String> {
        Engine::backups(self).await
    }

    async fn restore(&self, id: String) -> Result<Restored, RestoreFailure> {
        Engine::restore(self, id).await
    }

    async fn accept(&self, id: String) -> Result<(), RestoreFailure> {
        Engine::accept(self, id).await
    }

    async fn show_glance(&self, glance: Glance) -> Result<(), String> {
        Engine::show_glance(self, glance).await
    }

    fn keep_list(&self, list: GlanceList) {
        Engine::keep_list(self, list);
    }

    async fn works_ahead(&self) -> Result<Ahead, String> {
        Engine::works_ahead(self).await
    }

    async fn set_works_ahead(&self, on: bool, sends: bool) -> Result<(), String> {
        Engine::set_works_ahead(self, on, sends).await
    }

    async fn shortcuts(&self) -> Result<Shortcuts, String> {
        Engine::shortcuts(self).await
    }

    async fn add_shortcut(&self, shortcut: Shortcut) -> Result<bool, String> {
        match shortcut {
            Shortcut::Tile => Engine::add_tile(self).await,
            Shortcut::Widget(kind) => Engine::add_widget(self, kind).await,
        }
    }
}

/// What is over the main screen, as only the interface knows. The later ones come on top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cover {
    #[default]
    Nothing,
    Backups,
    /// Something to read, which a shortcut may close.
    Sheet,
    /// Something that a shortcut must not interrupt, such as a question or the setup. The
    /// session knows these by itself, whatever the interface says.
    Errand,
}

/// The tap on the button of a shortcut. It is worth one comparison.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tap {
    #[default]
    None,
    /// It came before the app was back on the screen.
    Waiting(Tapped),
    /// The comparison under way belongs to it.
    Comparing,
}

/// When, by both clocks: one stops while the phone sleeps, and the other may be set back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tapped(Instant, u64);

impl Tapped {
    fn now() -> Self {
        Self(Instant::now(), wall_clock())
    }

    pub(super) fn is_fresh(self) -> bool {
        self.0.elapsed().as_millis() < u128::from(TAP_LIFE_MS) && is_tap_fresh(self.1, wall_clock())
    }
}

pub(super) struct Outside {
    /// The last comparison, for the widgets.
    pub(super) record: Option<Record>,
    pub(super) cover: Cover,
    pub(super) tap: Tap,
    /// When the status was read, by the clock of the phone.
    pub(super) seen_at: u64,
    pub(super) returned_at: Option<Instant>,
    /// The read under way, or the last one, leads to a comparison.
    pub(super) leads_to_comparison: bool,
    /// The connection is at rest, as far as the last state says.
    pub(super) is_link_idle: bool,
}

impl Outside {
    pub(super) fn new(record: Option<Record>) -> Self {
        Self {
            record,
            cover: Cover::Nothing,
            tap: Tap::None,
            seen_at: 0,
            returned_at: None,
            leads_to_comparison: false,
            is_link_idle: true,
        }
    }

    /// What was compared with another phone says nothing about this one.
    pub(super) fn know_peer(&mut self, peer: Option<&Peer>) {
        let is_of_this = |record: &Record| peer.is_some_and(|peer| peer.id == record.peer_id());
        self.record = self.record.take().filter(is_of_this);
    }

    pub(super) fn read(&mut self, snapshot: &Snapshot) {
        if let Some(record) = &mut self.record {
            record.read(snapshot);
        }
    }
}

impl State {
    /// What covers the main screen, of the interface or of the session.
    pub(super) fn cover(&self) -> Cover {
        if self.shelf.dialog.is_some() || self.screens.is_errand() {
            Cover::Errand
        } else {
            self.outside.cover
        }
    }

    pub(super) fn is_looking(&self) -> bool {
        self.is_reading || self.phase == Phase::Searching
    }

    /// The other phone is done, but the screen still waits to see whether it starts again.
    fn has_served(&self) -> bool {
        self.outside.is_link_idle && self.phase == Phase::Serving
    }

    fn is_comparing_on_return(&self) -> bool {
        let returned = self.outside.returned_at;
        returned.is_some_and(|at| at.elapsed() < RETURN)
            && self.outside.leads_to_comparison
            && self.is_looking()
    }

    /// Something that a shortcut must not interrupt, or nothing to compare with.
    fn is_busy_elsewhere(&self) -> bool {
        (self.is_copying() && !self.has_served())
            || (self.is_peer_known && self.peer.is_none())
            || self.cover() == Cover::Errand
    }

    /// Nobody may be looking, so all of it has to be beyond doubt.
    fn can_copy_unattended(&self) -> bool {
        self.is_shown
            && self.cover() == Cover::Nothing
            // It may be about the same save, and only the person answers it.
            && self.screens.arrivals.list.is_empty()
            && self.reading().is_readable()
            && self.snapshot.as_ref().is_some_and(panel::is_sound)
            && self
                .outlook()
                .as_ref()
                .is_some_and(Outlook::can_copy_unattended)
    }

    fn list(&self) -> GlanceList {
        record::list(
            self.peer.as_ref(),
            self.outside.record.as_ref(),
            self.snapshot.as_ref(),
            &self.decisions,
        )
    }

    /// What the phones have in common is about to be known.
    fn is_undecided(&self) -> bool {
        if self.peer.is_some() {
            matches!(self.phase, Phase::Resting | Phase::Searching)
        } else {
            !self.is_peer_known && self.peer_failure.is_none()
        }
    }

    /// `None` while the panel is about to change on its own.
    fn glance(&self) -> Option<Glance> {
        if self.is_looking() || self.is_copying() {
            return None;
        }
        let reading = self.reading();
        let is_known = self.status.is_some() || self.failure.is_some();
        // Without the saves of this phone, the other one does not matter.
        if !is_known || (reading.is_readable() && self.is_undecided()) {
            return None;
        }
        glance::of_panel(&reading.panel(), self.outside.seen_at)
    }

    pub(super) fn outward(&self) -> Outward {
        let list = self.list();
        Outward {
            glance: self.glance().map(|glance| glance.with_list(list.clone())),
            record: self.outside.record.clone(),
            list,
        }
    }
}

/// What the rest of the phone has to know.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Outward {
    glance: Option<Glance>,
    list: GlanceList,
    record: Option<Record>,
}

impl<W: Work> Session<W> {
    /// Tells the tile, the widgets and the notifications at each change, for as long as the
    /// process lives.
    pub(super) async fn show_outside(self: Arc<Self>) {
        let mut news = self.outward.subscribe();
        let mut shown = None;
        loop {
            let glance = news.borrow_and_update().glance.clone();
            // Also when the sentence does not change: a copy led by the other phone needs it.
            self.keep_now();
            if glance.is_some() && glance != shown {
                let showing = glance.clone().map(|glance| self.work.show_glance(glance));
                if let Some(showing) = showing {
                    // One that failed is tried again at the next change.
                    shown = within(ANSWER, showing)
                        .await
                        .is_ok()
                        .then_some(glance)
                        .flatten();
                }
            }
            if news.changed().await.is_err() {
                return;
            }
        }
    }

    /// Before a copy or a restore begins, so that dying in the middle leaves no promise.
    pub(super) fn keep_now(&self) {
        // Held to the end, so that an older list never comes after a newer one.
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let (list, record) = self.change(|state| (state.list(), state.outside.record.clone()));
        self.work.keep_list(list);
        if *kept != record {
            self.store.keep_record(record.as_ref());
            *kept = record;
        }
    }

    /// The interface says it at each change.
    pub fn set_cover(&self, cover: Cover) {
        self.change(|state| state.outside.cover = cover);
    }

    pub(super) async fn follow_shortcut(self: Arc<Self>) {
        enum Next {
            Nothing,
            Wait,
            Compare,
        }
        if self.work.take_shortcut().await != Ok(true) {
            return;
        }
        let next = self.change(|state| {
            if state.is_busy_elsewhere() {
                return Next::Nothing;
            }
            if state.has_served() {
                // A tap does not wait for the other phone to maybe start again.
                state.forget_plan(Phase::Served);
            }
            if !state.is_shown {
                state.outside.tap = Tap::Waiting(Tapped::now());
                Next::Wait
            } else if state.is_comparing_on_return() {
                // Opening the app already started the comparison that the tap asks for.
                state.outside.tap = Tap::Comparing;
                Next::Wait
            } else {
                Next::Compare
            }
        });
        match next {
            Next::Nothing => {}
            Next::Wait => self.tell(Note::GoHome),
            Next::Compare => {
                self.tell(Note::GoHome);
                self.compare_for_shortcut();
            }
        }
    }

    pub(super) fn compare_for_shortcut(self: &Arc<Self>) {
        self.reload(false);
        self.change(|state| state.outside.tap = Tap::Comparing);
    }

    /// The comparison of a tap ended, well or not, and no later one belongs to it.
    pub(super) fn end_shortcut(self: &Arc<Self>) {
        let may_copy = self.change(|state| {
            let tap = std::mem::take(&mut state.outside.tap);
            tap == Tap::Comparing && state.can_copy_unattended()
        });
        if may_copy {
            self.sync();
        }
    }

    pub fn closed(&self) -> Closed {
        self.store.closed()
    }

    pub fn keep_closed(&self, closed: &Closed) {
        self.store.keep_closed(closed);
    }

    /// Whether the person lets Heimdall work with the app closed.
    pub async fn works_ahead(self: &Arc<Self>) -> Result<Ahead, String> {
        let session = self.clone();
        self.answer(async move { within(ANSWER, session.work.works_ahead()).await })
            .await
    }

    pub async fn set_works_ahead(self: &Arc<Self>, ahead: Ahead) -> Result<(), String> {
        let session = self.clone();
        self.answer(async move {
            within(ANSWER, session.work.set_works_ahead(ahead.on, ahead.sends)).await
        })
        .await
    }

    /// Where Heimdall already is, outside the app. `None` when nobody could say.
    pub async fn shortcuts(self: &Arc<Self>) -> Option<Shortcuts> {
        let session = self.clone();
        self.answer(async move { within(ANSWER, session.work.shortcuts()).await })
            .await
            .ok()
    }

    /// `false` when it was not added, or Android did not even ask. No limit: the person
    /// answers it.
    pub async fn add_shortcut(self: &Arc<Self>, shortcut: Shortcut) -> Result<bool, String> {
        let session = self.clone();
        self.answer(async move { session.work.add_shortcut(shortcut).await })
            .await
    }

    /// For the interface, whose tasks are not of this runtime.
    async fn answer<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, String>> + Send + 'static,
    ) -> Result<T, String> {
        let answer = self.runtime.spawn(work).await;
        answer.unwrap_or_else(|_| Err(TOOK_TOO_LONG.into()))
    }
}
