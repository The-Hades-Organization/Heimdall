//! What the app does with the other phone: find it, compare, sync and answer its sync.

use std::collections::BTreeMap;
use std::time::Duration;

use heimdall_types::{Choice, Direction, LinkState, Peer, Plan, Report, Verdict};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::{App, Layer, Sheet, instant};
use crate::bridge::link::{self as bridge, SyncFailure};
use crate::outlook::{CopyStep, Copying, Decision, Outlook, Phase, Queue, peer_name};
use crate::record::Record;
use crate::shortcuts::Tap;
use crate::{clock, storage, text};

/// Longer than any single step of a copy, on either phone, so silence means nobody will answer.
const SILENCE_MS: f64 = 600_000.0;
const SILENCE_CHECK: Duration = Duration::from_secs(20);
/// The other phone may start again right after ending.
const SERVED_AFTER: Duration = Duration::from_secs(4);
/// An event of this phone's own sync may arrive after its report.
const ECHO_MS: f64 = 2_000.0;
pub const COPY_CONTINUES: &str = "A cópia continua. Deixe o Heimdall aberto nos dois celulares.";
pub const WAIT_FOR_COPY: &str = "Espere a cópia terminar.";

#[derive(Clone, Copy)]
pub struct Link {
    pub peer: RwSignal<Option<Peer>>,
    /// Why it is not known whether there is a paired phone.
    pub peer_failure: RwSignal<Option<String>>,
    peer_known: RwSignal<bool>,
    pub phase: RwSignal<Phase>,
    pub decisions: RwSignal<BTreeMap<String, Decision>>,
    copying: RwSignal<Copying>,
    reached: StoredValue<bool>,
    /// Of a comparison or a sync; an older answer changes nothing.
    attempt: StoredValue<u32>,
    last_sign: StoredValue<f64>,
    /// The connection is at rest, as far as the last state says.
    is_idle: StoredValue<bool>,
    synced_at: StoredValue<f64>,
    /// The pairing screen uses the connection, so nothing else may.
    pairing: StoredValue<bool>,
    /// The last comparison, for the widgets.
    pub record: RwSignal<Option<Record>>,
    /// The last comparison answered, for the answers that still hold in the next one.
    answered: StoredValue<Option<(Plan, BTreeMap<String, Decision>)>>,
    /// A copy may already be running when the screen appears, so comparing waits to know.
    state_known: StoredValue<bool>,
    compare_when_known: StoredValue<bool>,
}

impl Link {
    pub fn new() -> Self {
        Self {
            peer: RwSignal::new(None),
            peer_failure: RwSignal::new(None),
            peer_known: RwSignal::new(false),
            phase: RwSignal::new(Phase::default()),
            decisions: RwSignal::new(BTreeMap::new()),
            copying: RwSignal::new(Copying::default()),
            reached: StoredValue::new(false),
            attempt: StoredValue::new(0),
            last_sign: StoredValue::new(0.0),
            is_idle: StoredValue::new(true),
            synced_at: StoredValue::new(f64::MIN),
            pairing: StoredValue::new(false),
            record: RwSignal::new(storage::record()),
            answered: StoredValue::new(None),
            state_known: StoredValue::new(false),
            compare_when_known: StoredValue::new(false),
        }
    }

    /// `None` when there is no paired phone, or it is not known yet.
    pub fn outlook(self) -> Option<Outlook> {
        let peer = self.peer.get()?;
        Some(Outlook {
            peer: peer_name(&peer.name),
            phase: self.phase.get(),
            decisions: self.decisions.get(),
            copying: self.copying.get(),
        })
    }

    /// It is certain that no phone is paired.
    pub fn is_unpaired(self) -> bool {
        self.peer_known.get() && self.peer.with(Option::is_none)
    }

    /// What the phones have in common is about to be known.
    pub fn is_undecided(self) -> bool {
        if self.peer.with(Option::is_some) {
            self.phase
                .with(|phase| matches!(phase, Phase::Resting | Phase::Searching))
        } else {
            !self.peer_known.get() && self.peer_failure.with(Option::is_none)
        }
    }

    pub fn is_copying(self) -> bool {
        self.phase
            .with(|phase| matches!(phase, Phase::Syncing { .. } | Phase::Serving))
    }

    fn next_attempt(self) -> u32 {
        self.attempt.update_value(|n| *n = n.wrapping_add(1));
        self.attempt.get_value()
    }

    fn is_latest(self, attempt: u32) -> bool {
        self.attempt.get_value() == attempt
    }

    fn know_peer(self, peer: Option<Peer>) {
        self.peer_failure.set(None);
        let is_of_another = self.record.with_untracked(|record| {
            let compared = record.as_ref().map(Record::peer_id);
            compared.is_some() && compared != peer.as_ref().map(|peer| peer.id.as_str())
        });
        if is_of_another {
            self.record.set(None);
        }
        if self.peer.with_untracked(|p| *p != peer) {
            self.peer.set(peer);
        }
        self.peer_known.set(true);
    }

    pub fn update_record(self, change: impl FnOnce(&mut Record)) {
        if self.record.with_untracked(Option::is_some) {
            self.record.update(|record| {
                if let Some(record) = record {
                    change(record);
                }
            });
        }
    }

    /// Asks again only while the answer is unknown.
    async fn load_peer(self) {
        if self.peer_known.get_untracked() {
            return;
        }
        match bridge::peer().await {
            // A pairing may have finished in the meantime.
            Ok(_) if self.peer_known.get_untracked() => {}
            Ok(peer) => self.know_peer(peer),
            Err(reason) => self.peer_failure.set(Some(reason)),
        }
    }

    /// The saves of this phone are being read again, so the last comparison no longer holds.
    pub fn expect_comparison(self) {
        if self.can_compare() {
            self.next_attempt();
            self.forget_plan(Phase::Searching);
        }
    }

    fn can_compare(self) -> bool {
        self.peer.with_untracked(Option::is_some)
            && !untrack(|| self.is_copying())
            && !self.pairing.get_value()
    }

    /// The other phone is done, but the screen still waits to see whether it starts again.
    pub fn has_served(self) -> bool {
        self.is_idle.get_value() && self.phase.with(|phase| *phase == Phase::Serving)
    }

    /// A tap does not wait for that.
    pub fn leave_served_copy(self) {
        if untrack(|| self.has_served()) {
            self.forget_plan(Phase::Served);
        }
    }

    fn forget_plan(self, phase: Phase) {
        let decisions = self.decisions.get_untracked();
        if let Phase::Planned(plan) = self.phase.get_untracked()
            && !decisions.is_empty()
        {
            self.answered.set_value(Some((plan, decisions)));
        }
        self.decisions.set(BTreeMap::new());
        self.copying.set(Copying::default());
        self.phase.set(phase);
    }

    /// Without the saves of this phone there is nothing to compare.
    pub fn give_up_comparison(self) {
        if self
            .phase
            .with_untracked(|phase| *phase == Phase::Searching)
        {
            self.phase.set(Phase::Resting);
        }
    }

    /// `by_user` allows interrupting the person with a permission request.
    ///
    /// Returns false when another call is the one that ends the comparison.
    async fn compare(self, by_user: bool) -> bool {
        if !self.state_known.get_value() {
            self.compare_when_known.set_value(true);
            return false;
        }
        self.load_peer().await;
        if !self.can_compare() {
            return true;
        }
        let attempt = self.next_attempt();
        self.reached.set_value(false);
        if self.phase.with_untracked(|p| *p != Phase::Searching) {
            self.forget_plan(Phase::Searching);
        }
        let plan = bridge::compare(by_user).await;
        if !self.is_latest(attempt) {
            return false;
        }
        self.phase.set(match plan {
            Ok(plan) => {
                self.know_peer(Some(plan.peer.clone()));
                if let Some((before, decisions)) =
                    self.answered.try_update_value(Option::take).flatten()
                {
                    self.decisions.set(still_valid(&before, decisions, &plan));
                }
                self.record.set(Some(Record::new(&plan, clock::now())));
                Phase::Planned(plan)
            }
            Err(reason) => Phase::NotCompared {
                reason,
                reached: self.reached.get_value(),
            },
        });
        true
    }

    pub fn decide(self, save_id: String, decision: Decision) {
        self.decisions.update(|decisions| {
            decisions.insert(save_id, decision);
        });
    }

    fn choices(self, plan: &Plan) -> Vec<Choice> {
        self.decisions.with_untracked(|decisions| {
            plan.comparisons
                .iter()
                .filter(|c| matches!(c.verdict, Verdict::Ask(_)))
                .filter_map(|c| match decisions.get(&c.save_id)? {
                    Decision::Copy(direction) => Some(Choice {
                        save_id: c.save_id.clone(),
                        direction: *direction,
                    }),
                    Decision::Leave => None,
                })
                .collect()
        })
    }

    /// The pairing screen opened or closed.
    pub fn set_pairing(self, pairing: bool) {
        self.pairing.set_value(pairing);
        if pairing {
            self.next_attempt();
            self.give_up_comparison();
        }
    }

    pub fn paired_with(self, peer: Peer) {
        self.pairing.set_value(false);
        self.next_attempt();
        self.forget_plan(Phase::Resting);
        self.know_peer(Some(peer));
    }

    /// A pairing given up at the last moment may have worked.
    pub async fn check_peer(self) {
        match bridge::peer().await {
            Ok(Some(peer)) if self.peer.with_untracked(|p| p.as_ref() != Some(&peer)) => {
                self.paired_with(peer);
            }
            Ok(_) => {}
            Err(reason) => self.peer_failure.set(Some(reason)),
        }
    }

    pub fn unpaired(self) {
        self.next_attempt();
        self.forget_plan(Phase::Resting);
        self.know_peer(None);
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

impl App {
    pub fn watch_link(self) {
        let link = self.link;
        spawn_local(link.load_peer());
        spawn_local(async move {
            bridge::watch(move |state| self.on_link_state(state)).await;
            link.state_known.set_value(true);
            if link.compare_when_known.get_value() {
                self.compare(false).await;
            }
        });
    }

    pub async fn compare(self, by_user: bool) {
        if self.link.compare(by_user).await {
            self.end_shortcut();
        }
    }

    pub fn sync(self) {
        let link = self.link;
        let Phase::Planned(plan) = link.phase.get_untracked() else {
            return;
        };
        let queue = untrack(|| link.outlook()).map_or_else(Queue::new, |o| o.queue());
        if queue.is_empty() {
            return;
        }
        let attempt = link.next_attempt();
        let choices = link.choices(&plan);
        let plan_id = plan.id.clone();
        link.answered.set_value(None);
        link.copying.set(Copying::default());
        link.phase.set(Phase::Syncing {
            plan: plan.clone(),
            queue: queue.clone(),
        });
        link.update_record(|record| record.start_copy(&queue));
        self.guard_copy();
        self.watch_silence(attempt);
        let kept = self.keep_list_now();
        spawn_local(async move {
            kept.await;
            let result = bridge::sync(plan_id, choices).await;
            // A late report still beats not knowing.
            if link.is_latest(attempt) {
                link.synced_at.set_value(instant());
                self.finish_sync(plan, queue, result);
            }
        });
    }

    fn finish_sync(self, plan: Plan, queue: Queue, result: Result<Report, SyncFailure>) {
        let link = self.link;
        let count = queue.len();
        link.update_record(|record| match &result {
            Ok(report) => record.finish_copy(&queue, report),
            Err(SyncFailure::Said(_)) => record.cancel_copy(),
            Err(SyncFailure::Unknown) => record.lose_copy(),
        });
        link.phase.set(match result {
            Ok(report) => Phase::Finished {
                plan,
                queue,
                report,
            },
            Err(SyncFailure::Said(reason)) => Phase::Stopped {
                plan,
                queue,
                reason: Some(reason),
            },
            Err(SyncFailure::Unknown) => Phase::Stopped {
                plan,
                queue,
                reason: None,
            },
        });
        let questions_left = untrack(|| link.outlook())
            .is_some_and(|o| o.all_arrived() && !o.questions().is_empty());
        if questions_left {
            // The plan was used, and only a new one takes the missing answers.
            self.notify(if count == 1 {
                "1 save sincronizado".into()
            } else {
                format!("{} sincronizados", text::saves(count))
            });
            self.reload(false);
        } else {
            self.reload_without_comparing();
        }
    }

    fn on_link_state(self, state: LinkState) {
        let link = self.link;
        link.last_sign.set_value(instant());
        if matches!(
            state,
            LinkState::Connected { .. } | LinkState::Copying { .. }
        ) {
            link.reached.set_value(true);
        }
        let is_idle = matches!(state, LinkState::Idle | LinkState::Searching);
        link.is_idle.set_value(is_idle);
        let serving = link.phase.with_untracked(|phase| *phase == Phase::Serving);
        let LinkState::Copying {
            leads,
            save_id,
            name,
            direction,
            done,
            total,
        } = state
        else {
            // Connected, it may still be preparing the next save.
            if serving && is_idle {
                self.end_serving_soon();
            } else if is_idle && link.copying.with_untracked(|c| c.theirs.is_some()) {
                link.copying.update(|copying| copying.theirs = None);
            }
            return;
        };
        let (ours, unanswered) = link.phase.with_untracked(|phase| {
            (
                matches!(phase, Phase::Syncing { .. }),
                matches!(phase, Phase::Stopped { reason: None, .. }),
            )
        });
        // A sync of this phone that went silent may still be running.
        if unanswered {
            return;
        }
        if !ours && !serving {
            if leads && instant() - link.synced_at.get_value() < ECHO_MS {
                return;
            }
            let attempt = link.next_attempt();
            self.tap.set_value(Tap::None);
            link.forget_plan(Phase::Serving);
            self.guard_copy();
            self.watch_silence(attempt);
        }
        if !ours || !leads {
            let is_new = link.copying.with_untracked(|copying| {
                let step = if ours {
                    &copying.theirs
                } else {
                    &copying.current
                };
                step.as_ref().is_none_or(|step| step.save_id != save_id)
            });
            if is_new {
                link.update_record(|record| record.touch(&save_id));
            }
        }
        link.copying.update(|copying| {
            let step = CopyStep {
                save_id,
                name,
                direction,
                done,
                total,
            };
            if ours && !leads {
                copying.serve(step);
            } else {
                copying.advance(step);
            }
        });
    }

    fn end_serving_soon(self) {
        let link = self.link;
        let seen = link.last_sign.get_value();
        set_timeout(
            move || {
                if link.last_sign.get_value() == seen
                    && link.phase.with_untracked(|phase| *phase == Phase::Serving)
                {
                    self.end_serving();
                }
            },
            SERVED_AFTER,
        );
    }

    /// Comparing now would compete with the phone that started the sync.
    fn end_serving(self) {
        self.link.forget_plan(Phase::Served);
        self.reload_without_comparing();
    }

    /// Ends the wait when neither the events nor the answer come.
    fn watch_silence(self, attempt: u32) {
        self.link.last_sign.set_value(instant());
        set_timeout(move || self.check_silence(attempt), SILENCE_CHECK);
    }

    fn check_silence(self, attempt: u32) {
        let link = self.link;
        if !link.is_latest(attempt) || !untrack(|| link.is_copying()) {
            return;
        }
        if instant() - link.last_sign.get_value() < SILENCE_MS {
            set_timeout(move || self.check_silence(attempt), SILENCE_CHECK);
            return;
        }
        if let Phase::Syncing { plan, queue } = link.phase.get_untracked() {
            link.phase.set(Phase::Stopped {
                plan,
                queue,
                reason: None,
            });
            link.update_record(Record::lose_copy);
            self.reload_without_comparing();
        } else {
            self.end_serving();
        }
    }

    /// Opens the first save that waits for an answer.
    pub fn open_question(self) {
        let first = untrack(|| self.link.outlook())
            .and_then(|o| Some(o.questions().first()?.0.save_id.clone()));
        if let Some(id) = first {
            self.open(Layer::Sheet(Sheet::Save(id)));
        }
    }

    /// Closes the sheet of a save that was just decided.
    pub fn decide(self, save_id: String, decision: Decision) {
        self.link.decide(save_id, decision);
        self.announcement.set(match decision {
            Decision::Copy(Direction::Send) => "Vai ser enviado quando você sincronizar",
            Decision::Copy(Direction::Receive) => "Vai ser recebido quando você sincronizar",
            Decision::Leave => "Fica como está",
        });
        self.close();
    }

    /// Whether something that needs the connection, or the saves, has to wait.
    pub fn blocked_by_copy(self) -> bool {
        let copying = untrack(|| self.link.is_copying());
        if copying {
            self.notify(WAIT_FOR_COPY);
        }
        copying
    }

    pub fn open_pairing(self, over_menu: bool) {
        if self.blocked_by_copy() {
            return;
        }
        self.link.set_pairing(true);
        if over_menu {
            self.replace_top(Layer::Pair);
        } else {
            self.open(Layer::Pair);
        }
    }
}
