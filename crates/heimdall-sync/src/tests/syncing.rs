use std::sync::Arc;

use heimdall_types::{Choice, Conflict, Direction, Game, LinkState, Obstacle, Verdict};
use tokio::sync::Semaphore;

use super::phone::{FARM, Handset, OTHER_SAVE, WORLD};
use super::{pair, synced_pair, verdict};
use crate::messages;

fn choose(direction: Direction) -> [Choice; 1] {
    [Choice {
        save_id: WORLD.into(),
        direction,
    }]
}

/// Compares and syncs without any choice. Returns the failures.
async fn sync(phone: &Handset) -> Vec<Option<String>> {
    let plan = phone.link.compare().await.unwrap();
    let report = phone.link.sync(&plan.id, &[]).await.unwrap();
    report.copied.into_iter().map(|c| c.failure).collect()
}

#[tokio::test]
async fn each_change_goes_to_the_other_phone() {
    let (ana, bia) = pair().await;
    ana.play(WORLD, "w1");
    bia.play(FARM, "f1");
    assert_eq!(sync(&ana).await, [None, None]);
    for phone in [&ana, &bia] {
        assert_eq!(phone.save(WORLD).as_deref(), Some("w1"));
        assert_eq!(phone.save(FARM).as_deref(), Some("f1"));
        assert!(phone.copied(Direction::Send) && phone.copied(Direction::Receive));
        assert!(phone.has_no_parcels());
    }

    // From the other side, and now replacing.
    ana.play(FARM, "f2");
    bia.play(WORLD, "w2");
    let plan = bia.link.compare().await.unwrap();
    let report = bia.link.sync(&plan.id, &[]).await.unwrap();
    for copied in &report.copied {
        let replaced = match copied.direction {
            Direction::Send => None,
            Direction::Receive => Some("backup-1"),
        };
        assert_eq!(copied.failure, None);
        assert_eq!(copied.replaced.as_deref(), replaced);
    }
    assert_eq!(report.copied.len(), 2);
    assert_eq!(ana.save(WORLD), bia.save(WORLD));
    assert_eq!(ana.save(FARM), bia.save(FARM));
    assert_eq!(ana.with(|a| a.backups.clone()), ["w1"]);
    assert_eq!(bia.with(|b| b.backups.clone()), ["f1"]);
    assert_eq!(sync(&ana).await, []);
}

#[tokio::test]
async fn a_conflict_waits_for_the_person() {
    for direction in [Direction::Send, Direction::Receive] {
        let (ana, bia) = synced_pair().await;
        ana.play(WORLD, "mine");
        bia.play(WORLD, "yours");
        let plan = ana.link.compare().await.unwrap();
        assert_eq!(verdict(&plan), Verdict::Ask(Conflict::BothChanged));
        let report = ana.link.sync(&plan.id, &[]).await.unwrap();
        assert!(report.copied.is_empty());
        assert_eq!(bia.save(WORLD).as_deref(), Some("yours"));

        let report = ana.link.sync(&plan.id, &choose(direction)).await.unwrap();
        assert_eq!(report.copied[0].failure, None);
        let winner = match direction {
            Direction::Send => "mine",
            Direction::Receive => "yours",
        };
        assert_eq!(ana.save(WORLD).as_deref(), Some(winner));
        assert_eq!(bia.save(WORLD).as_deref(), Some(winner));

        // Settled: the next change goes by itself.
        bia.play(WORLD, "next");
        let plan = ana.link.compare().await.unwrap();
        assert_eq!(verdict(&plan), Verdict::Go(Direction::Receive));
    }
}

#[tokio::test]
async fn a_deleted_save_neither_spreads_nor_comes_back_by_itself() {
    let (ana, bia) = synced_pair().await;
    ana.delete(WORLD);
    let plan = ana.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Ask(Conflict::DeletedHere));
    // There is nothing here to send.
    let report = ana.link.sync(&plan.id, &choose(Direction::Send)).await;
    assert_eq!(
        report.unwrap().copied[0].failure.as_deref(),
        Some(messages::NO_SOURCE)
    );
    assert_eq!(bia.save(WORLD).as_deref(), Some("one"));

    let plan = bia.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Ask(Conflict::DeletedThere));
    let report = bia.link.sync(&plan.id, &choose(Direction::Send)).await;
    assert_eq!(report.unwrap().copied[0].failure, None);
    assert_eq!(ana.save(WORLD).as_deref(), Some("one"));
}

#[tokio::test]
async fn a_save_deleted_on_both_is_new_if_it_is_made_again() {
    let (ana, bia) = synced_pair().await;
    ana.delete(WORLD);
    bia.delete(WORLD);
    assert!(ana.link.compare().await.unwrap().comparisons.is_empty());
    bia.play(WORLD, "again");
    let plan = ana.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Go(Direction::Receive));
}

#[tokio::test]
async fn a_failure_says_where_and_does_not_stop_the_others() {
    let (ana, bia) = pair().await;
    ana.play(WORLD, "w");
    bia.play(FARM, "f");
    ana.with(|a| a.stage_error = Some("Feche o Terraria.".into()));
    let failures = sync(&ana).await;
    assert_eq!(
        failures,
        [Some("Neste celular: Feche o Terraria.".into()), None]
    );
    assert_eq!(ana.save(FARM).as_deref(), Some("f"));

    // The same refusal, now reported by the phone that was not tapped.
    let failures = sync(&bia).await;
    let there = "No outro celular (Ana): Feche o Terraria.";
    assert_eq!(failures, [Some(there.into())]);

    ana.with(|a| a.stage_error = None);
    bia.with(|b| b.install_error = Some("Sem espaço.".into()));
    let there = "No outro celular (Bia): Sem espaço.";
    assert_eq!(sync(&ana).await, [Some(there.into())]);
    assert!(ana.has_no_parcels() && bia.has_no_parcels());
    bia.with(|b| b.install_error = None);
    assert_eq!(sync(&ana).await, [None]);
}

#[tokio::test]
async fn a_parcel_of_another_save_is_refused_in_both_directions() {
    let (ana, bia) = synced_pair().await;
    bia.play(FARM, "f");
    assert_eq!(sync(&ana).await, [None]);
    ana.play(WORLD, "two");
    ana.with(|a| a.stages_instead = Some(FARM.into()));
    let there = messages::there("Bia", OTHER_SAVE);
    assert_eq!(sync(&ana).await, [Some(there)]);
    assert_eq!(sync(&bia).await, [Some(messages::here(OTHER_SAVE))]);
    assert_eq!(bia.save(WORLD).as_deref(), Some("one"));
    assert_eq!(bia.save(FARM).as_deref(), Some("f"));
    assert!(ana.has_no_parcels() && bia.has_no_parcels());

    ana.with(|a| a.stages_instead = None);
    assert_eq!(sync(&ana).await, [None]);
}

#[tokio::test]
async fn a_copy_that_came_out_different_is_a_failure_and_is_not_recorded() {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, "two");
    bia.with(|b| b.mixes_files = true);
    let failures = sync(&ana).await;
    let there = messages::there("Bia", messages::DIFFERENT);
    assert_eq!(failures, [Some(there)]);

    // Received here, it also says which backup undoes it.
    let plan = bia.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Ask(Conflict::BothChanged));
    let report = bia.link.sync(&plan.id, &choose(Direction::Receive)).await;
    let copied = &report.unwrap().copied[0];
    let here = messages::here(messages::DIFFERENT);
    assert_eq!(copied.failure, Some(here));
    assert_eq!(copied.replaced.as_deref(), Some("backup-2"));
}

#[tokio::test]
async fn a_change_after_the_comparison_is_never_overwritten() {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, "two");
    let plan = ana.link.compare().await.unwrap();
    bia.play(WORLD, "late");
    let report = ana.link.sync(&plan.id, &[]).await.unwrap();
    assert_eq!(report.copied[0].failure.as_deref(), Some(messages::CHANGED));
    assert_eq!(bia.save(WORLD).as_deref(), Some("late"));
    // A plan serves for one sync.
    let stale = ana.link.sync(&plan.id, &[]).await;
    assert_eq!(stale, Err(messages::STALE_PLAN.into()));
}

#[tokio::test]
async fn choices_that_the_plan_did_not_ask_for_are_refused() {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, "two");
    let plan = ana.link.compare().await.unwrap();
    let refused = ana.link.sync(&plan.id, &choose(Direction::Receive)).await;
    assert_eq!(refused, Err(messages::STALE_PLAN.into()));
    assert_eq!(bia.save(WORLD).as_deref(), Some("one"));
}

#[tokio::test]
async fn a_missing_game_blocks_only_its_saves() {
    let (ana, bia) = pair().await;
    ana.play(WORLD, "w");
    ana.play(FARM, "f");
    bia.with(|b| b.missing = vec![Game::Terraria]);
    let plan = ana.link.compare().await.unwrap();
    let verdicts: Vec<_> = plan.comparisons.iter().map(|c| c.verdict).collect();
    let blocked = Verdict::Blocked(Obstacle::NoFolderThere);
    assert_eq!(verdicts, [Verdict::Go(Direction::Send), blocked]);
}

#[tokio::test]
async fn both_people_tapping_at_once_is_one_sync_after_the_other() {
    for round in 0..20 {
        let (ana, bia) = pair().await;
        ana.play(WORLD, "w");
        bia.play(FARM, "f");
        let (mine, yours) = tokio::join!(ana.link.compare(), bia.link.compare());
        let (mine, yours) = (mine.unwrap(), yours.unwrap());
        let (first, second) =
            tokio::join!(ana.link.sync(&mine.id, &[]), bia.link.sync(&yours.id, &[]));
        for report in [first.unwrap(), second.unwrap()] {
            assert_eq!(report.copied.len(), 2, "round {round}");
            assert!(
                report.copied.iter().all(|copied| copied.failure.is_none()),
                "round {round}: {report:?}"
            );
        }
        for phone in [&ana, &bia] {
            assert_eq!(phone.save(WORLD).as_deref(), Some("w"));
            assert_eq!(phone.save(FARM).as_deref(), Some("f"));
            assert!(phone.with(|android| android.backups.is_empty()));
        }
    }
}

/// What the app keeps alive while a copy runs depends on it.
#[tokio::test]
async fn giving_up_on_a_turn_does_not_end_the_copy_being_served() {
    let (ana, bia) = pair().await;
    let peer = ana.link.peer().unwrap();
    let inner = &ana.link.inner;
    let last = || ana.states.borrow().last().cloned();

    let _waiting = inner.turns.ask().await;
    inner.start_serving(peer.clone());
    let _ = inner.progress(WORLD, "Earth", Direction::Receive, 1);
    assert!(matches!(
        last(),
        Some(LinkState::Copying { leads: false, .. })
    ));
    inner.stop_leading();
    assert!(matches!(last(), Some(LinkState::Copying { .. })));
    inner.stop_serving();
    assert_eq!(last(), Some(LinkState::Idle));

    bia.play(WORLD, "w");
    drop(_waiting);
    sync(&bia).await;
    let led =
        |phone: &Handset, expected| {
            phone.states.borrow().iter().any(
                |state| matches!(state, LinkState::Copying { leads, .. } if *leads == expected),
            )
        };
    assert!(led(&bia, true) && !led(&bia, false));
}

#[tokio::test]
async fn pausing_waits_for_the_copy_under_way() {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, "two");
    let gate = Arc::new(Semaphore::new(0));
    bia.with(|b| b.gate = Some(gate.clone()));
    let plan = ana.link.compare().await.unwrap();
    let link = ana.link.clone();
    let syncing = tokio::spawn(async move { link.sync(&plan.id, &[]).await });
    let mut states = bia.states.clone();
    let is_copying = |states: &Vec<LinkState>| matches!(states.last(), Some(LinkState::Copying { done, total, .. }) if done == total);
    states.wait_for(is_copying).await.unwrap();

    let link = bia.link.clone();
    let mut pausing = tokio::spawn(async move { link.pause().await.await.unwrap() });
    tokio::select! {
        biased;
        _ = &mut pausing => panic!("paused in the middle of a copy"),
        () = tokio::task::yield_now() => {}
    }
    gate.add_permits(1);
    let report = syncing.await.unwrap().unwrap();
    assert_eq!(report.copied[0].failure, None);
    pausing.await.unwrap();
    assert_eq!(bia.save(WORLD).as_deref(), Some("two"));

    let gone = ana.link.compare().await;
    assert_eq!(gone, Err(messages::not_found("Bia")));
}

#[tokio::test]
async fn the_report_notices_what_changed_since_the_plan() {
    let (ana, bia) = pair().await;
    ana.play(WORLD, "w1");
    ana.play(FARM, "f1");
    sync(&ana).await;

    ana.play(FARM, "f2");
    let plan = ana.link.compare().await.unwrap();
    let report = ana.link.sync(&plan.id, &[]).await.unwrap();
    assert!(report.others_same);

    ana.play(FARM, "f3");
    let plan = ana.link.compare().await.unwrap();
    bia.play(WORLD, "w2");
    let report = ana.link.sync(&plan.id, &[]).await.unwrap();
    assert_eq!(report.copied.len(), 1);
    assert!(!report.others_same);
}
