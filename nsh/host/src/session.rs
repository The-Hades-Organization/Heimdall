//! What goes on behind the main screen, the same as `app.rs` and `link.rs` of today's
//! interface: when to read again, which answer still counts, and what a sync that went
//! silent leaves behind.
//!
//! It only asks. Every check that protects a save is in the engine and in the program with
//! the shell uid: a plan that is no longer the last one is refused there.

mod outside;
mod shelf;

use std::collections::BTreeMap;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use heimdall_engine::{Engine, Event, Host};
use heimdall_types::{
    Choice, Colors, Comparison, FolderState, Game, LinkState, Peer, Plan, Report, Snapshot, Status,
    Verdict,
};
use heimdall_view::outlook::{
    COPY_CONTINUES, CopyStep, Copying, Decision, Outlook, Phase, Queue, WAIT_FOR_COPY, peer_name,
};
use heimdall_view::panel::{self, Failure};
use heimdall_view::record::Record;
use heimdall_view::restore::Request;
use heimdall_view::text;
use tokio::runtime::Handle;
use tokio::sync::{broadcast, watch};
use tokio::time::{Instant, sleep, timeout};

use crate::Reading;
use crate::drive::{Drive, DriveWork, WithDrive};
use crate::screens::{ScreenWork, Screens};
use crate::store::Store;
pub use outside::{Cover, Keeper};
use outside::{Outside, Outward, Tap};
pub use shelf::Shelf;
pub(crate) use shelf::UNKNOWN;

/// Longer than the limits of the engine (120 s for the program, plus connecting), so its own
/// message arrives first.
pub(crate) const ANSWER: Duration = Duration::from_secs(150);
/// A comparison reads the saves of both phones.
const COMPARISON: Duration = Duration::from_secs(300);
const TOOK_TOO_LONG: &str = "A resposta demorou demais.";
pub(crate) const BROKE: &str = "O Heimdall encontrou um erro inesperado. Tente de novo.";
/// Before this, an automatic reload changes nothing on screen.
const SLOW_READ: Duration = Duration::from_millis(400);
/// Longer than any single step of a copy, on either phone, so silence means nobody will
/// answer.
const SILENCE: Duration = Duration::from_secs(600);
const SILENCE_CHECK: Duration = Duration::from_secs(20);
/// The other phone may start again right after ending.
const SERVED_AFTER: Duration = Duration::from_secs(4);
/// An event of this phone's own sync may arrive after its report.
const ECHO: Duration = Duration::from_secs(2);
/// How long the good result of a copy that ended off screen waits for the person before it
/// needs a new comparison.
const UNSEEN_RESULT_MS: u64 = 60_000;

/// What the session asks of the engine.
pub trait Work: Keeper + ScreenWork + DriveWork {
    fn status(&self) -> impl Future<Output = Result<Status, String>> + Send;
    fn read_saves(&self) -> impl Future<Output = Result<Snapshot, String>> + Send;
    fn peer(&self) -> impl Future<Output = Result<Option<Peer>, String>> + Send;
    fn compare(&self, may_ask: bool) -> impl Future<Output = Result<Plan, String>> + Send;
    fn sync(
        &self,
        plan_id: String,
        choices: Vec<Choice>,
    ) -> impl Future<Output = Result<Report, String>> + Send;
    fn link_state(&self) -> LinkState;
    fn colors(&self) -> impl Future<Output = Result<Colors, String>> + Send;
    fn take_shortcut(&self) -> impl Future<Output = Result<bool, String>> + Send;
    fn set_on_screen(&self, on_screen: bool);
}

/// Each one is the method of the engine with the same name.
impl<H: Host> Work for WithDrive<H> {
    async fn status(&self) -> Result<Status, String> {
        Engine::status(self).await
    }

    async fn read_saves(&self) -> Result<Snapshot, String> {
        Engine::read_saves(self).await
    }

    async fn peer(&self) -> Result<Option<Peer>, String> {
        Engine::peer(self).await
    }

    async fn compare(&self, may_ask: bool) -> Result<Plan, String> {
        Engine::compare(self, may_ask).await
    }

    async fn sync(&self, plan_id: String, choices: Vec<Choice>) -> Result<Report, String> {
        Engine::sync(self, plan_id, choices).await
    }

    fn link_state(&self) -> LinkState {
        Engine::link_state(self)
    }

    async fn colors(&self) -> Result<Colors, String> {
        Engine::colors(self).await
    }

    async fn take_shortcut(&self) -> Result<bool, String> {
        Engine::take_shortcut(self).await
    }

    fn set_on_screen(&self, on_screen: bool) {
        Engine::set_on_screen(self, on_screen);
    }
}

/// News for whoever is looking at the screen now. Nobody asks for it later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// To show for a while.
    Notice(String),
    /// Only for a screen reader.
    Spoken(&'static str),
    /// A restore ended well, and may be undone.
    Done { text: String, undo: Option<Request> },
    /// A shortcut asks for the main screen, without what covers it.
    GoHome,
}

pub(crate) struct State {
    pub(crate) screens: Screens,
    status: Option<Status>,
    snapshot: Option<Snapshot>,
    failure: Option<Failure>,
    is_busy: bool,
    is_reading: bool,
    /// Only the latest read changes the screen.
    request: u32,

    pub(crate) peer: Option<Peer>,
    is_peer_known: bool,
    pub(crate) peer_failure: Option<String>,
    phase: Phase,
    decisions: BTreeMap<String, Decision>,
    copying: Copying,
    /// The comparison under way got to the other phone.
    has_reached: bool,
    /// Of a comparison or a sync; an older answer changes nothing.
    attempt: u32,
    last_sign: Instant,
    synced_at: Option<Instant>,
    /// The last comparison answered, for the answers that still hold in the next one.
    answered: Option<(Plan, BTreeMap<String, Decision>)>,

    pub(crate) is_shown: bool,
    has_left: bool,
    /// When a copy ended with nobody looking, by the clock that also counts a phone asleep.
    unseen_result: Option<u64>,

    shelf: Shelf,
    outside: Outside,
}

impl State {
    fn new(store: &Store) -> Self {
        Self {
            screens: Screens {
                drive: Drive::after(store.was_sending()),
                ..Screens::default()
            },
            status: None,
            snapshot: store.snapshot(),
            failure: None,
            is_busy: false,
            is_reading: false,
            request: 0,
            peer: None,
            is_peer_known: false,
            peer_failure: None,
            phase: Phase::default(),
            decisions: BTreeMap::new(),
            copying: Copying::default(),
            has_reached: false,
            attempt: 0,
            last_sign: Instant::now(),
            synced_at: None,
            answered: None,
            is_shown: false,
            has_left: false,
            unseen_result: None,
            shelf: Shelf::default(),
            outside: Outside::new(store.record()),
        }
    }

    fn outlook(&self) -> Option<Outlook> {
        Some(Outlook {
            peer: peer_name(&self.peer.as_ref()?.name),
            phase: self.phase.clone(),
            decisions: self.decisions.clone(),
            copying: self.copying.clone(),
        })
    }

    fn reading(&self) -> Reading {
        Reading {
            status: self.status.clone(),
            snapshot: self.snapshot.clone(),
            failure: self.failure.clone(),
            outlook: self.outlook(),
            is_unpaired: self.is_peer_known && self.peer.is_none(),
            peer_failure: self.peer_failure.clone(),
            is_busy: self.is_busy,
            shelf: self.shelf.clone(),
            screens: self.screens.clone(),
        }
    }

    pub(crate) fn save_ids(&self) -> Vec<String> {
        let games = self.snapshot.iter().flat_map(|snapshot| &snapshot.games);
        let saves = games.flat_map(|game| &game.saves);
        saves.map(|save| save.id.clone()).collect()
    }

    pub(crate) fn unread_games(&self) -> Vec<Game> {
        let games = self.snapshot.iter().flat_map(|snapshot| &snapshot.games);
        let unread = games.filter(|game| game.folder == FolderState::Failed);
        unread.map(|game| game.game).collect()
    }

    fn is_copying(&self) -> bool {
        matches!(self.phase, Phase::Syncing { .. } | Phase::Serving)
    }

    /// A copy, a restore or a version that arrived is changing saves: one at a time.
    pub(crate) fn is_moving_saves(&self) -> bool {
        self.is_copying()
            || self.shelf.is_running()
            || self.screens.arrivals.is_busy
            || self.screens.drive.is_moving()
    }

    fn can_compare(&self) -> bool {
        self.peer.is_some() && !self.is_copying() && !self.screens.holds_link
    }

    pub(crate) fn next_attempt(&mut self) -> u32 {
        self.attempt = self.attempt.wrapping_add(1);
        self.attempt
    }

    pub(crate) fn know_peer(&mut self, peer: Option<Peer>) {
        self.peer_failure = None;
        self.outside.know_peer(peer.as_ref());
        self.peer = peer;
        self.is_peer_known = true;
    }

    pub(crate) fn forget_plan(&mut self, phase: Phase) {
        let decisions = std::mem::take(&mut self.decisions);
        self.copying = Copying::default();
        if let Phase::Planned(plan) = std::mem::replace(&mut self.phase, phase)
            && !decisions.is_empty()
        {
            self.answered = Some((plan, decisions));
        }
    }

    /// Without the saves of this phone there is nothing to compare.
    pub(crate) fn give_up_comparison(&mut self) {
        if self.phase == Phase::Searching {
            self.phase = Phase::Resting;
        }
    }

    fn receive_plan(&mut self, plan: Result<Plan, String>) {
        self.phase = match plan {
            Ok(plan) => {
                self.know_peer(Some(plan.peer.clone()));
                if let Some((before, decisions)) = self.answered.take() {
                    self.decisions = still_valid(&before, decisions, &plan);
                }
                self.outside.record = Some(Record::new(&plan, wall_clock()));
                Phase::Planned(plan)
            }
            Err(reason) => Phase::NotCompared {
                reason,
                reached: self.has_reached,
            },
        };
    }

    fn choices(&self, plan: &Plan) -> Vec<Choice> {
        let asked = plan
            .comparisons
            .iter()
            .filter(|c| matches!(c.verdict, Verdict::Ask(_)));
        asked
            .filter_map(|c| match self.decisions.get(&c.save_id)? {
                Decision::Copy(direction) => Some(Choice {
                    save_id: c.save_id.clone(),
                    direction: *direction,
                }),
                Decision::Leave => None,
            })
            .collect()
    }
}

/// The answers about saves that did not change on either phone.
fn still_valid(
    before: &Plan,
    mut decisions: BTreeMap<String, Decision>,
    now: &Plan,
) -> BTreeMap<String, Decision> {
    decisions.retain(|save_id, _| {
        let of = |plan: &Plan| {
            let mut comparisons = plan.comparisons.iter();
            comparisons.find(|c| c.save_id == *save_id).cloned()
        };
        before.peer.id == now.peer.id && of(now).is_some_and(|now| of(before) == Some(now))
    });
    decisions
}

pub(crate) fn wall_clock() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

/// With the clock set back there is no telling, so it is not.
fn is_recent(ended: u64, now: u64) -> bool {
    now.checked_sub(ended)
        .is_some_and(|age| age < UNSEEN_RESULT_MS)
}

/// A panic is a failure like any other: whoever waits must hear of it, or the turn of the work
/// would never end.
pub(crate) async fn caught<T>(
    failure: &str,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let mut work = pin!(work);
    poll_fn(|context| {
        let polled = catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(context)));
        polled.unwrap_or_else(|_| Poll::Ready(Err(failure.into())))
    })
    .await
}

/// Never for a sync: it may still be copying.
pub(crate) async fn within<T>(
    limit: Duration,
    answer: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let answer = timeout(limit, caught(BROKE, answer)).await;
    answer.unwrap_or_else(|_| Err(TOOK_TOO_LONG.into()))
}

/// One per process. A screen that comes later finds what is going on.
pub struct Session<W> {
    pub(crate) work: W,
    pub(crate) runtime: Handle,
    state: Mutex<State>,
    shown: watch::Sender<Reading>,
    notes: broadcast::Sender<Note>,
    outward: watch::Sender<Outward>,
    pub(crate) store: Store,
    /// The comparison that the store has.
    kept: Mutex<Option<Record>>,
}

impl<W: Work> Session<W> {
    pub fn new(work: W, runtime: Handle) -> Arc<Self> {
        let store = Store::new(work.folder());
        let state = State::new(&store);
        let session = Arc::new(Self {
            work,
            runtime,
            shown: watch::Sender::new(state.reading()),
            notes: broadcast::Sender::new(16),
            outward: watch::Sender::new(state.outward()),
            kept: Mutex::new(state.outside.record.clone()),
            state: Mutex::new(state),
            store,
        });
        session.runtime.spawn(session.clone().show_outside());
        session
    }

    pub fn work(&self) -> &W {
        &self.work
    }

    pub fn follow(&self) -> watch::Receiver<Reading> {
        self.shown.subscribe()
    }

    pub fn notes(&self) -> broadcast::Receiver<Note> {
        self.notes.subscribe()
    }

    /// The only way to the state, so the screen never misses a change.
    pub(crate) fn change<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let cover = state.cover();
        let result = change(&mut state);
        // Closing one thing may show another, which was already there.
        if state.cover() > cover {
            // The person went on to something else.
            state.outside.tap = Tap::None;
        }
        let reading = state.reading();
        self.shown.send_if_modified(|shown| {
            let is_new = *shown != reading;
            *shown = reading;
            is_new
        });
        let outward = state.outward();
        self.outward.send_if_modified(|told| {
            let is_new = *told != outward;
            *told = outward;
            is_new
        });
        result
    }

    pub(crate) fn tell(&self, note: Note) {
        // With no screen there is nobody to tell.
        self.notes.send(note).ok();
    }

    pub(crate) fn notify(&self, text: impl Into<String>) {
        self.tell(Note::Notice(text.into()));
    }

    pub(crate) fn after(
        self: &Arc<Self>,
        wait: Duration,
        then: impl FnOnce(&Arc<Self>) + Send + 'static,
    ) {
        let session = self.clone();
        self.runtime.spawn(async move {
            sleep(wait).await;
            then(&session);
        });
    }

    /// Whether something that needs the connection, or the saves, has to wait.
    pub(crate) fn is_blocked_by_copy(&self) -> bool {
        let is_blocked = self.change(|state| state.is_moving_saves());
        if is_blocked {
            self.notify(WAIT_FOR_COPY);
        }
        is_blocked
    }

    /// Whether going back may close the app. Tells why not.
    pub fn may_leave(&self) -> bool {
        let is_copying = self.change(|state| state.is_copying());
        if is_copying {
            self.notify(COPY_CONTINUES);
        }
        !is_copying
    }

    // Reading and comparing.

    /// Reads the saves again and compares with the other phone, whose last comparison stops
    /// counting right away. `by_user` allows asking the person for a permission.
    pub fn reload(self: &Arc<Self>, by_user: bool) {
        self.change(|state| {
            state.outside.tap = Tap::None;
            state.unseen_result = None;
            if state.can_compare() {
                state.next_attempt();
                state.forget_plan(Phase::Searching);
            }
        });
        self.read(by_user, true);
    }

    /// Keeps the result of a sync on screen.
    fn reload_without_comparing(self: &Arc<Self>) {
        self.change(|state| state.unseen_result = (!state.is_shown).then(wall_clock));
        self.read(false, false);
    }

    fn read(self: &Arc<Self>, by_user: bool, compare: bool) {
        let request = self.change(|state| {
            state.request = state.request.wrapping_add(1);
            state.is_reading = true;
            state.is_busy |= by_user;
            state.shelf.is_busy |= by_user;
            state.outside.leads_to_comparison = compare;
            state.request
        });
        if !by_user {
            self.after(SLOW_READ, move |session| {
                session.change(|state| {
                    state.is_busy |= state.request == request && state.is_reading;
                });
            });
        }
        let session = self.clone();
        self.runtime
            .spawn(async move { session.read_now(request, by_user, compare).await });
    }

    async fn read_now(self: Arc<Self>, request: u32, by_user: bool, compare: bool) {
        let status = within(ANSWER, self.work.status()).await;
        let Some(is_ready) =
            self.change(|state| (state.request == request).then(|| receive_status(state, status)))
        else {
            return;
        };
        if self.change(|state| state.screens.setup.is_root && !is_ready) {
            self.leave_pairing();
        }
        if is_ready {
            let snapshot = within(ANSWER, self.work.read_saves()).await;
            let mut is_other = false;
            let is_latest = self.change(|state| {
                let is_latest = state.request == request;
                if is_latest {
                    match snapshot {
                        Ok(snapshot) => {
                            let before = state.snapshot.as_ref();
                            is_other = before.is_none_or(|before| before.games != snapshot.games);
                            self.store.keep_snapshot(&snapshot);
                            state.outside.read(&snapshot);
                            state.snapshot = Some(snapshot);
                            state.failure = None;
                        }
                        Err(reason) => state.failure = Some(Failure::Read(reason)),
                    }
                }
                is_latest
            });
            if !is_latest {
                return;
            }
            if is_other {
                self.renew_drive();
            }
            self.runtime
                .spawn(self.clone().read_backups(request, by_user));
        }
        let is_read = self.change(|state| {
            state.is_reading = false;
            state.is_busy = false;
            state.shelf.is_busy &= is_ready;
            let is_read = is_ready && state.failure.is_none();
            if compare && !is_read {
                state.give_up_comparison();
            }
            is_read
        });
        if is_read {
            // What is here may have changed.
            self.load_arrivals();
        }
        let is_in_backups = self.change(|state| state.outside.cover == Cover::Backups);
        if is_read && by_user && !is_in_backups {
            self.tell(Note::Spoken("Lista atualizada"));
        }
        if compare && (!is_read || self.compare(by_user).await) {
            self.end_shortcut();
        }
    }

    /// Asks again only while the answer is unknown.
    async fn load_peer(&self) {
        if self.change(|state| state.is_peer_known) {
            return;
        }
        let peer = within(ANSWER, self.work.peer()).await;
        self.change(|state| match peer {
            Ok(_) if state.is_peer_known => {}
            Ok(peer) => state.know_peer(peer),
            Err(reason) => state.peer_failure = Some(reason),
        });
    }

    /// Returns false when another call is the one that ends the comparison.
    async fn compare(&self, may_ask: bool) -> bool {
        self.load_peer().await;
        let Some(attempt) = self.change(|state| {
            if !state.can_compare() {
                return None;
            }
            state.has_reached = false;
            if state.phase != Phase::Searching {
                state.forget_plan(Phase::Searching);
            }
            Some(state.next_attempt())
        }) else {
            return true;
        };
        let plan = within(COMPARISON, self.work.compare(may_ask)).await;
        self.change(|state| {
            let is_latest = state.attempt == attempt;
            if is_latest {
                state.receive_plan(plan);
            }
            is_latest
        })
    }

    // Copying.

    /// `about` is what the person was looking at. False when it is not the last comparison
    /// any more: an answer about other versions says nothing about these.
    pub fn decide(&self, about: &Comparison, decision: Decision) -> bool {
        self.change(|state| {
            let Phase::Planned(plan) = &state.phase else {
                return false;
            };
            let is_current = plan.comparisons.contains(about);
            if is_current {
                state.decisions.insert(about.save_id.clone(), decision);
            }
            is_current
        })
    }

    /// The tap on the button, which accepts the plan on the screen and no other.
    pub fn sync_seen(self: &Arc<Self>, plan_id: &str) {
        let is_last =
            self.change(|state| matches!(&state.phase, Phase::Planned(plan) if plan.id == plan_id));
        if is_last {
            self.sync();
        }
    }

    /// Only with a plan on the screen, and once for each.
    pub fn sync(self: &Arc<Self>) {
        if self.change(|state| state.screens.arrivals.is_busy) {
            return self.notify(WAIT_FOR_COPY);
        }
        let begun = self.change(|state| {
            let Phase::Planned(plan) = &state.phase else {
                return None;
            };
            let plan = plan.clone();
            let queue = state.outlook()?.queue();
            if queue.is_empty() || state.screens.holds_link || state.is_moving_saves() {
                return None;
            }
            let choices = state.choices(&plan);
            let attempt = state.next_attempt();
            state.answered = None;
            if let Some(record) = &mut state.outside.record {
                record.start_copy(&queue);
            }
            state.copying = Copying::default();
            state.last_sign = Instant::now();
            state.phase = Phase::Syncing {
                plan: plan.clone(),
                queue: queue.clone(),
            };
            Some((plan, queue, choices, attempt))
        });
        let Some((plan, queue, choices, attempt)) = begun else {
            return;
        };
        self.keep_now();
        self.watch_silence(attempt);
        let session = self.clone();
        let working = self.runtime.spawn({
            let (session, id) = (self.clone(), plan.id.clone());
            async move { session.work.sync(id, choices).await }
        });
        self.runtime.spawn(async move {
            // Without an answer, any save may have been copied.
            let result = working.await.ok();
            session.finish_sync(attempt, plan, queue, result);
        });
    }

    fn finish_sync(
        self: &Arc<Self>,
        attempt: u32,
        plan: Plan,
        queue: Queue,
        result: Option<Result<Report, String>>,
    ) {
        let count = queue.len();
        let has_questions_left = self.change(|state| {
            // A late report still beats not knowing.
            if state.attempt != attempt {
                return None;
            }
            state.synced_at = Some(Instant::now());
            if let Some(record) = &mut state.outside.record {
                match &result {
                    Some(Ok(report)) => record.finish_copy(&queue, report),
                    Some(Err(_)) => record.cancel_copy(),
                    None => record.lose_copy(),
                }
            }
            state.phase = match result {
                Some(Ok(report)) => Phase::Finished {
                    plan,
                    queue,
                    report,
                },
                Some(Err(reason)) => Phase::Stopped {
                    plan,
                    queue,
                    reason: Some(reason),
                },
                None => Phase::Stopped {
                    plan,
                    queue,
                    reason: None,
                },
            };
            let outlook = state.outlook()?;
            Some(outlook.all_arrived() && !outlook.questions().is_empty())
        });
        match has_questions_left {
            // The plan was used, and only a new one takes the missing answers.
            Some(true) => {
                self.notify(if count == 1 {
                    "1 save sincronizado".into()
                } else {
                    format!("{} sincronizados", text::saves(count))
                });
                self.reload(false);
            }
            Some(false) => self.reload_without_comparing(),
            None => {}
        }
    }

    /// Ends the wait when neither the events nor the answer come.
    fn watch_silence(self: &Arc<Self>, attempt: u32) {
        self.after(SILENCE_CHECK, move |session| session.check_silence(attempt));
    }

    fn check_silence(self: &Arc<Self>, attempt: u32) {
        enum Next {
            Nothing,
            Wait,
            Reload,
        }
        let next = self.change(|state| {
            if state.attempt != attempt || !state.is_copying() {
                return Next::Nothing;
            }
            if state.last_sign.elapsed() < SILENCE {
                return Next::Wait;
            }
            if let Phase::Syncing { plan, queue } = state.phase.clone() {
                if let Some(record) = &mut state.outside.record {
                    record.lose_copy();
                }
                state.phase = Phase::Stopped {
                    plan,
                    queue,
                    reason: None,
                };
            } else {
                state.forget_plan(Phase::Served);
            }
            Next::Reload
        });
        match next {
            Next::Nothing => {}
            Next::Wait => self.watch_silence(attempt),
            Next::Reload => self.reload_without_comparing(),
        }
    }

    fn on_link_state(self: &Arc<Self>, now: LinkState) {
        enum Next {
            Nothing,
            Watch(u32),
            EndServing(Instant),
        }
        let next = self.change(|state| {
            state.last_sign = Instant::now();
            state.has_reached |=
                matches!(now, LinkState::Connected { .. } | LinkState::Copying { .. });
            let is_idle = matches!(now, LinkState::Idle | LinkState::Searching);
            state.outside.is_link_idle = is_idle;
            let is_serving = state.phase == Phase::Serving;
            let LinkState::Copying {
                leads,
                save_id,
                name,
                direction,
                done,
                total,
            } = now
            else {
                // Connected, it may still be preparing the next save.
                if is_serving && is_idle {
                    return Next::EndServing(state.last_sign);
                }
                if is_idle {
                    state.copying.theirs = None;
                }
                return Next::Nothing;
            };
            let is_ours = matches!(state.phase, Phase::Syncing { .. });
            // A sync of this phone that went silent may still be running.
            if matches!(state.phase, Phase::Stopped { reason: None, .. }) {
                return Next::Nothing;
            }
            let mut next = Next::Nothing;
            if !is_ours && !is_serving {
                if leads && state.synced_at.is_some_and(|at| at.elapsed() < ECHO) {
                    return Next::Nothing;
                }
                next = Next::Watch(state.next_attempt());
                state.outside.tap = Tap::None;
                state.forget_plan(Phase::Serving);
            }
            if !(is_ours && leads) {
                let before = if is_ours {
                    &state.copying.theirs
                } else {
                    &state.copying.current
                };
                let is_new = before.as_ref().is_none_or(|step| step.save_id != save_id);
                if let (true, Some(record)) = (is_new, &mut state.outside.record) {
                    record.touch(&save_id);
                }
            }
            let step = CopyStep {
                save_id,
                name,
                direction,
                done,
                total,
            };
            if is_ours && !leads {
                state.copying.serve(step);
            } else {
                state.copying.advance(step);
            }
            next
        });
        match next {
            Next::Nothing => {}
            Next::Watch(attempt) => self.watch_silence(attempt),
            Next::EndServing(seen) => self.after(SERVED_AFTER, move |session| {
                let has_ended = session.change(|state| {
                    let has_ended = state.last_sign == seen && state.phase == Phase::Serving;
                    if has_ended {
                        state.forget_plan(Phase::Served);
                    }
                    has_ended
                });
                // Comparing now would compete with the phone that started the sync.
                if has_ended {
                    session.reload_without_comparing();
                }
            }),
        }
    }

    /// Those of the wallpaper. Without them the screen keeps the ones it has.
    pub async fn colors(self: &Arc<Self>) -> Option<Colors> {
        let session = self.clone();
        let colors = self
            .runtime
            .spawn(async move { session.work.colors().await });
        colors.await.ok()?.ok()
    }

    // What the phone tells.

    pub fn on_event(self: &Arc<Self>, event: Event) {
        match event {
            Event::Link(state) => self.on_link_state(state),
            Event::Arrival => self.load_arrivals(),
            Event::Shortcut => {
                self.runtime.spawn(self.clone().follow_shortcut());
            }
        }
    }

    /// The app is in use, and nothing covers it.
    pub fn set_on_screen(&self, on_screen: bool) {
        self.work.set_on_screen(on_screen);
    }

    /// The app can be seen. The first time, it starts.
    pub fn set_shown(self: &Arc<Self>, is_shown: bool) {
        enum Look {
            Nothing,
            Refresh,
            Compare,
            CompareForTap,
        }
        if is_shown && self.change(|state| state.has_left) {
            // The person may have played.
            self.renew_drive();
        }
        let look = self.change(|state| {
            state.is_shown = is_shown;
            if !is_shown {
                state.has_left = true;
                if state.outside.tap == Tap::Comparing {
                    state.outside.tap = Tap::None;
                }
                return Look::Nothing;
            }
            let is_first = state.request == 0;
            let had_left = std::mem::take(&mut state.has_left);
            // A copy and a restore read everything again when they end.
            if state.is_copying() || state.shelf.is_running() {
                return Look::Nothing;
            }
            if let Tap::Waiting(tapped) = state.outside.tap {
                if tapped.is_fresh() {
                    return Look::CompareForTap;
                }
                state.outside.tap = Tap::None;
            }
            if !(had_left || is_first) {
                return Look::Nothing;
            }
            state.outside.returned_at = Some(Instant::now());
            let ended = state.unseen_result.take();
            if state.outlook().as_ref().is_some_and(Outlook::is_unresolved) {
                // Under the same result, which may be hours old.
                Look::Refresh
            } else if ended.is_some_and(|ended| is_recent(ended, wall_clock())) {
                Look::Nothing
            } else {
                Look::Compare
            }
        });
        match look {
            Look::Nothing => {}
            Look::Refresh => self.reload_without_comparing(),
            Look::CompareForTap => self.compare_for_shortcut(),
            Look::Compare => {
                // A copy may already be going on.
                self.on_link_state(self.work.link_state());
                self.reload(false);
            }
        }
    }
}

/// Returns whether the saves can be read.
fn receive_status(state: &mut State, status: Result<Status, String>) -> bool {
    state.screens.status_answered();
    match status {
        Ok(status) => {
            let before = state.status.as_ref();
            state.screens.receive_status(before, &status);
            if panel::needs_setup(&status) {
                // The setup becomes the only screen. A restore under way still has to end.
                state.shelf.dismiss();
            }
            if matches!(state.failure, Some(Failure::Status(_))) {
                state.failure = None;
            }
            let is_ready = status.is_ready();
            state.outside.seen_at = wall_clock();
            state.status = Some(status);
            is_ready
        }
        Err(reason) => {
            state.outside.seen_at = wall_clock();
            state.failure = Some(Failure::Status(reason));
            false
        }
    }
}
