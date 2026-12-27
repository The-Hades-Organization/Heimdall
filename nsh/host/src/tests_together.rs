//! What may happen at the same time: the shortcuts, what the other phone sends, the screens
//! over the main one, and the works that change saves.

use std::time::Duration;

use heimdall_engine::Event;
use heimdall_types::{Arrival, Copied, Direction, Game, RestoreFailure, Restored, Status, Verdict};
use heimdall_view::closing::Closing;
use heimdall_view::outlook::{Phase, WAIT_FOR_COPY};
use heimdall_view::pairing::{Scan, Unpairing};
use tokio::time::sleep;

use crate::tests::keeper::{press, request, sure_plan, synced};
use crate::tests::{copied, is_planned, plan, session, until};
use crate::tests_screens::{BREAK, COPYING, Live, once, put, screens};
use crate::{Cover, Note, Reading};

/// Compared a while ago, with nothing to ask.
async fn at_rest() -> Live {
    let session = session([sure_plan("one"), sure_plan("two"), sure_plan("three")]);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    sleep(Duration::from_secs(10)).await;
    session
}

fn arrival() -> Arrival {
    let mut comparison = plan("any", 1).comparisons.remove(0);
    comparison.verdict = Verdict::Go(Direction::Receive);
    Arrival {
        from: None,
        comparison,
        fingerprint: "new".into(),
        expected: None,
    }
}

/// The other phone leaves a version here.
async fn leave_one(session: &Live) {
    *screens(session).arrivals.lock().unwrap() = vec![arrival()];
    session.on_event(Event::Arrival);
    once(session, |r| !r.screens.arrivals.list.is_empty()).await;
}

fn now(session: &Live) -> Reading {
    session.follow().borrow().clone()
}

fn restored(session: &Live) -> Vec<String> {
    session.work().keeps.restored.lock().unwrap().clone()
}

/// What opens it, and how to see that it is still there.
type Errand = (&'static str, fn(&Live), fn(&Reading) -> bool);

const ERRANDS: [Errand; 6] = [
    (
        "pairing",
        |s| s.open_pairing(),
        |r| r.screens.pairing.is_some(),
    ),
    ("setup", |s| s.open_setup(), |r| r.screens.setup.is_shown()),
    (
        "unpairing",
        |s| s.ask_unpair(),
        |r| r.screens.unpairing.is_some(),
    ),
    (
        "closing",
        |s| s.ask_close_game(Game::Terraria),
        |r| r.screens.closing.is_some(),
    ),
    (
        "restore",
        |s| s.ask_restore(request()),
        |r| r.shelf.dialog.is_some(),
    ),
    (
        "arrival",
        |s| s.answer_arrival(arrival(), true),
        |r| r.screens.arrivals.is_busy,
    ),
];

#[tokio::test(start_paused = true)]
async fn no_shortcut_and_no_news_interrupt_an_errand() {
    for (name, open, is_open) in ERRANDS {
        let session = at_rest().await;
        // Even if the interface does not say it.
        session.set_cover(Cover::Nothing);
        open(&session);
        once(&session, is_open).await;
        sleep(Duration::from_secs(1)).await;
        let compared = session.work().compared.lock().unwrap().len();
        press(&session).await;
        leave_one(&session).await;
        sleep(Duration::from_secs(10)).await;
        assert!(is_open(&now(&session)), "{name}");
        assert!(synced(&session).is_empty(), "{name}");
        let after = session.work().compared.lock().unwrap().len();
        assert_eq!(after, compared, "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_errand_begun_after_the_tap_ends_it() {
    for (name, open, _) in ERRANDS {
        let session = session([sure_plan("slow"), sure_plan("two")]);
        session.set_shown(true);
        *session.work().keeps.is_pressed.lock().unwrap() = true;
        session.on_event(Event::Shortcut);
        // The comparison takes longer than this.
        sleep(Duration::from_millis(20)).await;
        open(&session);
        sleep(Duration::from_millis(1)).await;
        // Given up before the comparison ends.
        session.leave_pairing();
        session.close_setup();
        session.close_unpair();
        session.cancel_close_game();
        session.dismiss_restore();
        sleep(Duration::from_secs(60)).await;
        assert!(synced(&session).is_empty(), "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_version_that_waits_leaves_the_tap_to_the_person() {
    let session = at_rest().await;
    leave_one(&session).await;
    let compared = session.work().compared.lock().unwrap().len();
    press(&session).await;
    sleep(Duration::from_secs(10)).await;
    assert_eq!(session.work().compared.lock().unwrap().len(), compared + 1);
    assert!(synced(&session).is_empty());
    // The button is the person, who sees both.
    session.sync();
    until(&session, |phase| matches!(phase, Phase::Syncing { .. })).await;
}

#[tokio::test(start_paused = true)]
async fn what_arrives_with_the_backups_open_waits_under_them() {
    let session = at_rest().await;
    let mut notes = session.notes();
    session.set_cover(Cover::Backups);
    session.ask_restore(request());
    leave_one(&session).await;
    sleep(Duration::from_secs(1)).await;
    let reading = now(&session);
    assert!(reading.shelf.dialog.is_some());
    assert!(!reading.screens.arrivals.is_busy);
    assert_eq!(screens(&session).count("use"), 0);
    // Nothing closes the backups, nor talks over them.
    assert!(notes.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn only_one_work_changes_saves_at_a_time() {
    let wait = Ok(Note::Notice(WAIT_FOR_COPY.into()));

    // The other phone copies.
    let session = at_rest().await;
    session.ask_restore(request());
    session.on_event(Event::Link(COPYING()));
    until(&session, |phase| *phase == Phase::Serving).await;
    let mut notes = session.notes();
    session.confirm_restore();
    session.undo_restore(request());
    session.answer_arrival(arrival(), true);
    for _ in 0..3 {
        assert_eq!(notes.recv().await, wait);
    }
    assert!(restored(&session).is_empty());
    assert_eq!(screens(&session).count("use"), 0);

    // A version from the waiting area takes its place.
    let session = at_rest().await;
    session.ask_restore(request());
    session.answer_arrival(arrival(), true);
    once(&session, |r| r.screens.arrivals.is_busy).await;
    let mut notes = session.notes();
    session.confirm_restore();
    session.undo_restore(request());
    session.sync();
    for _ in 0..3 {
        assert_eq!(notes.recv().await, wait);
    }
    sleep(Duration::from_secs(1)).await;
    assert!(restored(&session).is_empty());
    assert!(synced(&session).is_empty());

    // A backup takes its place.
    let session = at_rest().await;
    *session.work().keeps.answers.lock().unwrap() = vec![Ok(Restored::default())];
    session.ask_restore(request());
    session.confirm_restore();
    once(&session, |r| r.shelf.is_running()).await;
    let mut notes = session.notes();
    session.answer_arrival(arrival(), true);
    assert_eq!(notes.recv().await, wait);
    session.sync();
    sleep(Duration::from_secs(1)).await;
    assert_eq!(screens(&session).count("use"), 0);
    assert!(synced(&session).is_empty());
    assert_eq!(restored(&session), ["old"]);

    // And once it ends, the rest works again.
    session.work().keeps.may_restore.notify_one();
    once(&session, |r| r.shelf.dialog.is_none()).await;
    let used = Copied {
        failure: None,
        ..copied("farm")
    };
    put(&screens(&session).uses, Ok(used));
    session.answer_arrival(arrival(), true);
    once(&session, |r| r.screens.arrivals.is_busy).await;
    once(&session, |r| !r.screens.arrivals.is_busy).await;
    assert_eq!(screens(&session).count("use"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_restore_that_finds_the_game_open_can_close_it() {
    let session = at_rest().await;
    // Nothing to close yet.
    session.ask_restore(request());
    session.close_game_of_restore();
    assert!(now(&session).screens.closing.is_none());

    let open = RestoreFailure::GameOpen {
        game: Game::Terraria,
        reason: "Aberto.".into(),
    };
    *session.work().keeps.answers.lock().unwrap() = vec![Err(open)];
    session.confirm_restore();
    session.work().keeps.may_restore.notify_one();
    let failed = |r: &Reading| {
        let dialog = r.shelf.dialog.as_ref();
        dialog.is_some_and(|(_, stage)| stage.has_failed())
    };
    once(&session, failed).await;
    session.close_game_of_restore();
    let reading = now(&session);
    assert!(reading.shelf.dialog.is_none());
    // It says what may be lost, and waits for the answer.
    assert_eq!(
        reading.screens.closing,
        Some((Game::Terraria, Closing::Asking))
    );
    assert_eq!(screens(&session).count("close"), 0);
    put(&screens(&session).closings, Ok(()));
    session.go_on_closing();
    once(&session, |r| r.screens.closing.is_none()).await;
    assert_eq!(screens(&session).count("close"), 1);
    // The restore is not repeated by itself.
    sleep(Duration::from_secs(60)).await;
    assert_eq!(restored(&session), ["old"]);
}

#[tokio::test(start_paused = true)]
async fn the_setup_takes_the_place_of_a_question_about_a_backup() {
    let session = at_rest().await;
    session.ask_restore(request());
    *screens(&session).status.lock().unwrap() = Some(Status::default());
    session.reload(false);
    let reading = once(&session, |r| r.screens.setup.is_root).await;
    assert!(reading.shelf.dialog.is_none());
    session.confirm_restore();
    sleep(Duration::from_secs(1)).await;
    assert!(restored(&session).is_empty());
}

#[tokio::test(start_paused = true)]
async fn no_game_is_closed_during_a_copy() {
    let session = at_rest().await;
    // Asked before the copy, answered in the middle of it.
    session.ask_close_game(Game::Terraria);
    session.on_event(Event::Link(COPYING()));
    until(&session, |phase| *phase == Phase::Serving).await;
    let mut notes = session.notes();
    session.go_on_closing();
    assert_eq!(notes.recv().await, Ok(Note::Notice(WAIT_FOR_COPY.into())));
    sleep(Duration::from_secs(1)).await;
    assert_eq!(screens(&session).count("close"), 0);
    let closing = now(&session).screens.closing;
    assert_eq!(closing, Some((Game::Terraria, Closing::Asking)));
}

#[tokio::test(start_paused = true)]
async fn a_work_that_breaks_says_so_and_blocks_nothing() {
    let session = at_rest().await;
    let screens = screens(&session);
    put(&screens.uses, Err(BREAK.into()));
    session.answer_arrival(arrival(), true);
    let reading = once(&session, |r| r.screens.arrivals.failure.is_some()).await;
    assert!(!reading.screens.arrivals.is_busy);
    // Nobody knows how far it got.
    let reason = reading.screens.arrivals.failure.unwrap().reason;
    assert!(reason.contains("Confira"), "{reason}");

    put(&screens.closings, Err(BREAK.into()));
    session.ask_close_game(Game::Terraria);
    session.go_on_closing();
    let failed = |r: &Reading| matches!(r.screens.closing, Some((_, Closing::Failed(_))));
    once(&session, failed).await;
    session.cancel_close_game();

    put(&screens.codes, Err(BREAK.into()));
    session.pair_with_code();
    once(&session, |r| r.screens.setup.code.is_running()).await;
    once(&session, |r| !r.screens.setup.code.is_running()).await;

    put(&screens.forgets, Err(BREAK.into()));
    session.ask_unpair();
    session.unpair();
    let failed = |r: &Reading| matches!(r.screens.unpairing, Some(Unpairing::Failed(_)));
    once(&session, failed).await;
    session.close_unpair();

    session.open_pairing();
    put(&screens.scans, Err(BREAK.into()));
    session.scan();
    let failed = |r: &Reading| {
        let pairing = r.screens.pairing.as_ref();
        pairing.is_some_and(|pairing| matches!(pairing.scan, Scan::Failed(_)))
    };
    once(&session, failed).await;
}

#[tokio::test(start_paused = true)]
async fn a_tap_that_did_not_open_the_app_is_forgotten() {
    let session = session([sure_plan("one"), sure_plan("two")]);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    session.set_shown(false);
    press(&session).await;
    sleep(Duration::from_secs(3600)).await;
    session.set_shown(true);
    sleep(Duration::from_secs(60)).await;
    assert!(synced(&session).is_empty());
}
