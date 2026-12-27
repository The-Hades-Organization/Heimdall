//! The screens over the main one, with the engine of `tests.rs`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use heimdall_engine::Event;
use heimdall_types::{
    Action, Arrival, Copied, Direction, Game, Invitation, LinkState, Peer, Status, Verdict,
};
use heimdall_view::closing::Closing;
use heimdall_view::outlook::{COPY_CONTINUES, Phase, WAIT_FOR_COPY};
use heimdall_view::pairing::{Scan, Tab, Unpairing};
use heimdall_view::setup::{CodePairing, PAIRING_STEP};
use tokio::time::sleep;

use crate::session::wall_clock;
use crate::tests::{FakeWork, copied, is_planned, plan, ready, session, until};
use crate::{Code, Note, Reading, ScreenWork, Session};

pub type Answers<T> = Mutex<VecDeque<Result<T, String>>>;

#[derive(Default)]
pub struct FakeScreens {
    pub status: Mutex<Option<Status>>,
    /// `None` is the phone of the plans.
    pub peer: Mutex<Option<Option<Peer>>>,
    invitations: Answers<Invitation>,
    guests: Answers<Peer>,
    pub scans: Answers<Option<Peer>>,
    pub codes: Answers<bool>,
    pub closings: Answers<()>,
    pub forgets: Answers<()>,
    pub uses: Answers<Copied>,
    pub arrivals: Mutex<Vec<Arrival>>,
    calls: Mutex<Vec<String>>,
}

impl FakeScreens {
    fn note(&self, call: impl Into<String>) {
        self.calls.lock().unwrap().push(call.into());
    }

    pub fn count(&self, call: &str) -> usize {
        let calls = self.calls.lock().unwrap();
        calls.iter().filter(|name| *name == call).count()
    }
}

/// The answer that makes the work panic.
pub const BREAK: &str = "break";

/// Waits until the test gives the answer.
async fn next<T>(answers: &Answers<T>) -> Result<T, String> {
    loop {
        sleep(Duration::from_millis(10)).await;
        let answer = answers.lock().unwrap().pop_front();
        if let Some(answer) = answer {
            assert_ne!(answer.as_ref().err().map(String::as_str), Some(BREAK));
            return answer;
        }
    }
}

impl ScreenWork for FakeWork {
    async fn invite(&self) -> Result<Invitation, String> {
        self.screens.note("invite");
        next(&self.screens.invitations).await
    }

    async fn wait_for_peer(&self) -> Result<Peer, String> {
        next(&self.screens.guests).await
    }

    async fn scan_invitation(&self) -> Result<Option<Peer>, String> {
        self.screens.note("scan");
        next(&self.screens.scans).await
    }

    async fn cancel_link(&self) -> Result<(), String> {
        self.screens.note("cancel");
        Ok(())
    }

    async fn forget_peer(&self) -> Result<(), String> {
        next(&self.screens.forgets).await
    }

    async fn prepare_pairing(&self) -> Result<(), String> {
        self.screens.note("prepare");
        sleep(Duration::from_millis(10)).await;
        Ok(())
    }

    async fn pair(&self) -> Result<bool, String> {
        next(&self.screens.codes).await
    }

    async fn perform(&self, action: Action) -> Result<(), String> {
        self.screens.note(format!("{action:?}"));
        Ok(())
    }

    async fn close_game(&self, _game: Game) -> Result<(), String> {
        self.screens.note("close");
        next(&self.screens.closings).await
    }

    async fn arrivals(&self) -> Result<Vec<Arrival>, String> {
        Ok(self.screens.arrivals.lock().unwrap().clone())
    }

    async fn use_arrival(&self, _arrival: Arrival) -> Result<Copied, String> {
        self.screens.note("use");
        next(&self.screens.uses).await
    }

    async fn drop_arrival(&self, _save_id: String, _fingerprint: String) -> Result<(), String> {
        self.screens.arrivals.lock().unwrap().clear();
        Ok(())
    }
}

pub type Live = Arc<Session<FakeWork>>;

pub fn screens(session: &Live) -> &FakeScreens {
    &session.work().screens
}

pub async fn once(session: &Live, is_it: impl Fn(&Reading) -> bool) -> Reading {
    let mut reading = session.follow();
    let reading = tokio::time::timeout(
        Duration::from_secs(3600),
        reading.wait_for(|reading| is_it(reading)),
    );
    reading.await.expect("it never got there").unwrap().clone()
}

pub fn put<T>(answers: &Answers<T>, answer: Result<T, String>) {
    answers.lock().unwrap().push_back(answer);
}

/// Good for `valid_ms`. The clock of the invitation does not stop with that of the test.
fn invitation(valid_ms: u64) -> Result<Invitation, String> {
    Ok(Invitation {
        qr_svg: "<svg viewBox=\"0 0 9 9\"><path fill=\"#000\" d=\"M4 4h1v1h-1z\"/></svg>".into(),
        expires_at: wall_clock() + valid_ms,
    })
}

fn new_phone() -> Peer {
    Peer {
        id: "new".into(),
        name: "Galaxy".into(),
    }
}

fn code(reading: &Reading) -> Option<&Code> {
    Some(&reading.screens.pairing.as_ref()?.code)
}

async fn compared() -> Live {
    let session = session([plan("one", 1), plan("two", 1), plan("three", 1)]);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    session
}

pub const COPYING: fn() -> LinkState = || LinkState::Copying {
    leads: false,
    save_id: "farm".into(),
    name: "farm".into(),
    direction: Direction::Receive,
    done: 1,
    total: 2,
};

#[tokio::test(start_paused = true)]
async fn a_phone_that_is_not_ready_opens_the_setup_and_the_steps_follow_the_status() {
    let session = session([plan("one", 1)]);
    let mut new = Status {
        on_wifi: true,
        ..Status::default()
    };
    *screens(&session).status.lock().unwrap() = Some(new.clone());
    session.set_shown(true);
    let reading = once(&session, |reading| reading.screens.setup.is_root).await;
    let current = |r: &Reading| r.screens.setup.current(r.status.as_ref());
    assert_eq!(current(&reading), Some(0));

    // A screen of Android that hides the app: the return reads again.
    session.perform(Action::OpenAboutPhone);
    once(&session, |reading| reading.screens.setup.is_away).await;
    session.set_shown(false);
    new.developer_options = true;
    *screens(&session).status.lock().unwrap() = Some(new.clone());
    session.set_shown(true);
    let reading = once(&session, |reading| current(reading) == Some(1)).await;
    assert!(!reading.screens.setup.is_away);

    // Turned off by hand.
    new.developer_options = false;
    *screens(&session).status.lock().unwrap() = Some(new);
    session.reload(false);
    let reading = once(&session, |reading| reading.screens.setup.undone.is_some()).await;
    assert_eq!(reading.screens.setup.undone, Some(0));

    // Ready, it waits for the person.
    *screens(&session).status.lock().unwrap() = Some(ready());
    session.reload(false);
    let reading = once(&session, |reading| current(reading).is_none()).await;
    assert!(reading.screens.setup.is_root);
    assert_eq!(reading.screens.setup.undone, None);
    session.show_saves();
    assert!(!session.follow().borrow().screens.setup.is_shown());
}

#[tokio::test(start_paused = true)]
async fn the_code_of_android_is_asked_once_and_checked() {
    let session = compared().await;
    let mut lost = ready();
    lost.access.connected = false;
    *screens(&session).status.lock().unwrap() = Some(lost.clone());
    session.reload(false);
    let setup = |r: &Reading| r.screens.setup.clone();
    once(&session, |r| r.status.as_ref() == Some(&lost)).await;
    session.pair_this_phone();
    session.pair_this_phone();
    let reading = once(&session, |r| setup(r).code == CodePairing::Waiting).await;
    assert!(setup(&reading).is_open);
    assert_eq!(screens(&session).count("prepare"), 1);
    // Reading again halfway keeps the instructions.
    session.reload(false);
    sleep(Duration::from_secs(1)).await;
    let reading = session.follow().borrow().clone();
    let current = setup(&reading).current(reading.status.as_ref());
    assert_eq!(current, Some(PAIRING_STEP));

    put(&screens(&session).codes, Err("Código errado.".into()));
    once(&session, |r| {
        setup(r).code == CodePairing::Failed("Código errado.".into())
    })
    .await;
    session.pair_with_code();
    put(&screens(&session).codes, Ok(true));
    *screens(&session).status.lock().unwrap() = Some(ready());
    // The access is back, so the steps leave the list.
    let reading = once(&session, |r| !setup(r).is_open).await;
    assert_eq!(setup(&reading).code, CodePairing::Idle);
}

#[tokio::test(start_paused = true)]
async fn a_code_that_the_other_phone_reads_pairs_them() {
    let session = compared().await;
    put(&screens(&session).invitations, invitation(60_000));
    session.open_pairing();
    let reading = once(&session, |r| matches!(code(r), Some(Code::Ready(_)))).await;
    let pairing = reading.screens.pairing.unwrap();
    assert_eq!(pairing.replaces.as_deref(), Some("Moto"));
    // The connection is busy: nothing compares now.
    let before = session.work().compared.lock().unwrap().len();
    session.reload(true);
    sleep(Duration::from_secs(1)).await;
    assert_eq!(session.work().compared.lock().unwrap().len(), before);

    let mut notes = session.notes();
    put(&screens(&session).guests, Ok(new_phone()));
    once(&session, |r| r.screens.pairing.is_none()).await;
    until(&session, is_planned("two")).await;
    let told = std::iter::from_fn(|| notes.try_recv().ok());
    let told: Vec<_> = told.collect();
    assert!(
        told.contains(&Note::Notice("Pareado com o Galaxy".into())),
        "{told:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_expired_code_is_renewed_only_for_someone_looking() {
    let session = compared().await;
    put(&screens(&session).invitations, invitation(0));
    put(&screens(&session).guests, Err("Expirou.".into()));
    session.open_pairing();
    // A validity too short is a mistake, and would never end.
    once(&session, |r| code(r) == Some(&Code::Expired)).await;
    sleep(Duration::from_secs(60)).await;
    assert_eq!(screens(&session).count("invite"), 1);

    put(&screens(&session).invitations, invitation(60_000));
    put(&screens(&session).guests, Err("Sem rede.".into()));
    session.show_code();
    let failed = Code::Failed("Sem rede.".into());
    once(&session, |r| code(r) == Some(&failed)).await;
    sleep(Duration::from_secs(60)).await;
    assert_eq!(screens(&session).count("invite"), 2);
}

#[tokio::test(start_paused = true)]
async fn the_camera_can_be_closed_and_a_lost_answer_still_counts() {
    let session = compared().await;
    session.open_pairing();
    put(&screens(&session).scans, Ok(None));
    session.scan();
    session.scan();
    let scan = |r: &Reading| r.screens.pairing.as_ref().map(|p| (p.tab, p.scan.clone()));
    once(&session, |r| scan(r) == Some((Tab::Scan, Scan::Running))).await;
    once(&session, |r| scan(r) == Some((Tab::Scan, Scan::Idle))).await;
    assert_eq!(screens(&session).count("scan"), 1);

    let lost = || Err("Sem resposta.".to_owned());
    put(&screens(&session).scans, lost());
    session.scan();
    let failed = Some((Tab::Scan, Scan::Failed("Sem resposta.".into())));
    once(&session, |r| scan(r) == failed).await;

    put(&screens(&session).scans, lost());
    *screens(&session).peer.lock().unwrap() = Some(Some(new_phone()));
    session.scan();
    once(&session, |r| r.screens.pairing.is_none()).await;
}

#[tokio::test(start_paused = true)]
async fn leaving_the_pairing_cancels_it_and_compares_again() {
    let session = compared().await;
    put(&screens(&session).invitations, invitation(60_000));
    session.open_pairing();
    once(&session, |r| matches!(code(r), Some(Code::Ready(_)))).await;
    let before = screens(&session).count("cancel");
    session.leave_pairing();
    session.leave_pairing();
    until(&session, is_planned("two")).await;
    assert_eq!(screens(&session).count("cancel"), before + 1);
    // An answer that comes after that opens nothing.
    assert_eq!(session.follow().borrow().screens.pairing, None);
}

#[tokio::test(start_paused = true)]
async fn unpairing_asks_says_why_it_failed_and_forgets_the_comparison() {
    let session = compared().await;
    session.unpair();
    assert_eq!(session.follow().borrow().screens.unpairing, None);
    session.ask_unpair();
    put(&screens(&session).forgets, Err("Não deu.".into()));
    session.unpair();
    session.unpair();
    let failed = Some(Unpairing::Failed("Não deu.".into()));
    let reading = once(&session, |r| r.screens.unpairing == failed).await;
    assert!(reading.outlook.is_some());
    put(&screens(&session).forgets, Ok(()));
    session.unpair();
    let reading = once(&session, |r| r.screens.unpairing.is_none()).await;
    assert!(reading.is_unpaired);
    assert!(reading.outlook.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_game_closes_only_after_the_answer() {
    let session = compared().await;
    let stage = |r: &Reading| r.screens.closing.clone().map(|(_, stage)| stage);
    session.go_on_closing();
    session.ask_close_game(Game::Terraria);
    sleep(Duration::from_secs(1)).await;
    assert_eq!(screens(&session).count("close"), 0);
    session.cancel_close_game();
    session.go_on_closing();
    sleep(Duration::from_secs(1)).await;
    assert_eq!(screens(&session).count("close"), 0);

    session.ask_close_game(Game::Terraria);
    put(&screens(&session).closings, Err("Continua aberto.".into()));
    session.go_on_closing();
    session.go_on_closing();
    let failed = Some(Closing::Failed("Continua aberto.".into()));
    once(&session, |r| stage(r) == failed).await;
    assert_eq!(screens(&session).count("close"), 1);
    // What is left is the settings of Android, not another try.
    session.go_on_closing();
    sleep(Duration::from_secs(1)).await;
    assert_eq!(screens(&session).count("close"), 1);
    assert_eq!(screens(&session).count("OpenGameInfo(Terraria)"), 1);

    let mut notes = session.notes();
    session.ask_close_game(Game::Terraria);
    put(&screens(&session).closings, Ok(()));
    session.go_on_closing();
    once(&session, |r| stage(r) == Some(Closing::Running)).await;
    once(&session, |r| stage(r).is_none()).await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(
        notes.recv().await,
        Ok(Note::Notice("Terraria fechado".into()))
    );
}

#[tokio::test(start_paused = true)]
async fn during_a_copy_everything_else_waits() {
    let session = compared().await;
    session.on_event(Event::Link(COPYING()));
    until(&session, |phase| *phase == Phase::Serving).await;
    let mut notes = session.notes();
    session.ask_close_game(Game::Terraria);
    session.ask_unpair();
    session.open_pairing();
    for _ in 0..3 {
        let note = notes.recv().await;
        assert_eq!(note, Ok(Note::Notice(WAIT_FOR_COPY.into())));
    }
    assert!(!session.may_leave());
    assert_eq!(notes.recv().await, Ok(Note::Notice(COPY_CONTINUES.into())));
    let reading = session.follow().borrow().clone();
    assert_eq!(reading.screens.closing, None);
    assert_eq!(reading.screens.unpairing, None);
    assert_eq!(reading.screens.pairing, None);
}

#[tokio::test(start_paused = true)]
async fn what_arrived_waits_for_the_person() {
    let session = compared().await;
    assert!(session.may_leave());
    let mut arrival = Arrival {
        from: None,
        comparison: plan("any", 1).comparisons.remove(0),
        fingerprint: "new".into(),
        expected: None,
    };
    arrival.comparison.verdict = Verdict::Go(Direction::Receive);
    *screens(&session).arrivals.lock().unwrap() = vec![arrival.clone()];
    session.on_event(Event::Arrival);
    once(&session, |r| !r.screens.arrivals.list.is_empty()).await;
    assert_eq!(screens(&session).count("use"), 0);

    // The connection worked and the save did not.
    let refused = Copied {
        failure: Some("O jogo está aberto.".into()),
        ..copied("farm")
    };
    put(&screens(&session).uses, Ok(refused));
    session.answer_arrival(arrival.clone(), true);
    session.answer_arrival(arrival.clone(), true);
    let reading = once(&session, |r| r.screens.arrivals.failure.is_some()).await;
    assert!(!reading.screens.arrivals.is_busy);
    let failure = reading.screens.arrivals.failure.unwrap();
    assert!(failure.is_about(&arrival));
    assert_eq!(failure.reason, "O jogo está aberto.");
    assert_eq!(screens(&session).count("use"), 1);

    session.answer_arrival(arrival, false);
    let reading = once(&session, |r| r.screens.arrivals.list.is_empty()).await;
    assert_eq!(reading.screens.arrivals.failure, None);
}
