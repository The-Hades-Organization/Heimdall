//! The last comparison, kept so that the widgets can show the saves of both phones with
//! the app closed.

use std::collections::{BTreeMap, BTreeSet};

use heimdall_types::{
    Comparison, Copied, Details, Direction, Game, GameSaves, GlanceGame, GlanceList, GlanceSave,
    GlanceSide, Peer, Plan, Report, Save, Snapshot, Verdict,
};
use serde::{Deserialize, Serialize};

use crate::outlook::{Decision, Queue, any_version, peer_name};
use crate::text;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    plan: Plan,
    /// In milliseconds since 1970.
    pub compared_at: u64,
    /// Saves touched since, so what was compared no longer holds.
    stale: BTreeSet<String>,
    /// Being copied by this phone. How it was before is still what to show.
    #[serde(skip)]
    copying: BTreeSet<String>,
    /// Received, and not read here yet: the next read tells how they look here.
    #[serde(skip)]
    received: BTreeSet<String>,
}

/// The seed is not worth keeping, and what was stored does not have it.
fn without_seed(mut save: Save) -> Save {
    if let Some(Details::World { seed, .. }) = &mut save.details {
        seed.clear();
    }
    save
}

impl Record {
    pub fn new(plan: &Plan, compared_at: u64) -> Self {
        let mut plan = plan.clone();
        for comparison in &mut plan.comparisons {
            comparison.here = comparison.here.take().map(without_seed);
            comparison.there = comparison.there.take().map(without_seed);
        }
        Self {
            plan,
            compared_at,
            stale: BTreeSet::new(),
            copying: BTreeSet::new(),
            received: BTreeSet::new(),
        }
    }

    pub fn peer_id(&self) -> &str {
        &self.plan.peer.id
    }

    pub fn peer_name(&self) -> &str {
        &self.plan.peer.name
    }

    /// What is safe to find when the app opens again, even if it dies right now.
    pub fn to_store(&self) -> Self {
        let unsure = [&self.stale, &self.copying, &self.received];
        Self {
            stale: unsure.into_iter().flatten().cloned().collect(),
            copying: BTreeSet::new(),
            received: BTreeSet::new(),
            ..self.clone()
        }
    }

    /// The save may be another one now, here or on the other phone.
    pub fn touch(&mut self, save_id: &str) {
        self.received.remove(save_id);
        self.stale.insert(save_id.into());
    }

    pub fn start_copy(&mut self, queue: &Queue) {
        self.copying = queue.iter().map(|(id, _)| id.clone()).collect();
    }

    /// The copy did not begin.
    pub fn cancel_copy(&mut self) {
        self.copying.clear();
    }

    /// The copy ended, and nobody knows what it did.
    pub fn lose_copy(&mut self) {
        self.stale.append(&mut self.copying);
    }

    pub fn finish_copy(&mut self, queue: &Queue, report: &Report) {
        self.copying.clear();
        for (id, _) in queue {
            let mut copied = report.copied.iter().filter(|c| c.save_id == *id);
            match copied.next() {
                Some(copied) if copied.failure.is_none() => self.settle(copied),
                Some(_) | None => self.touch(id),
            }
        }
    }

    fn settle(&mut self, copied: &Copied) {
        let id = &copied.save_id;
        let mut comparisons = self.plan.comparisons.iter_mut();
        let Some(comparison) = comparisons.find(|c| c.save_id == *id) else {
            return;
        };
        comparison.verdict = Verdict::Same;
        self.stale.remove(id);
        match copied.direction {
            Direction::Send => comparison.there.clone_from(&comparison.here),
            Direction::Receive => {
                comparison.here.clone_from(&comparison.there);
                self.received.insert(id.clone());
            }
        }
    }

    /// The saves of this phone were just read.
    pub fn read(&mut self, snapshot: &Snapshot) {
        for id in std::mem::take(&mut self.received) {
            let Some(now) = find(snapshot, &id) else {
                self.stale.insert(id);
                continue;
            };
            let mut comparisons = self.plan.comparisons.iter_mut();
            if let Some(comparison) = comparisons.find(|c| c.save_id == id) {
                comparison.here = Some(without_seed(now.clone()));
            }
        }
    }

    fn side(&self, comparison: &Comparison, decision: Option<Decision>) -> GlanceSide {
        if self.stale.contains(&comparison.save_id) {
            return GlanceSide::Unknown;
        }
        let ahead = |direction| match direction {
            Direction::Send => GlanceSide::Here,
            Direction::Receive => GlanceSide::There,
        };
        match (comparison.verdict, decision) {
            (Verdict::Same, _) => GlanceSide::Same,
            (Verdict::Go(direction), _) => ahead(direction),
            (Verdict::Ask(_), Some(Decision::Copy(direction))) => ahead(direction),
            (Verdict::Ask(_), Some(Decision::Leave) | None) => GlanceSide::Question,
            // It cannot be copied, and no side is to be suggested.
            (Verdict::Blocked(_), _) => GlanceSide::Unknown,
        }
    }
}

fn find<'a>(snapshot: &'a Snapshot, id: &str) -> Option<&'a Save> {
    let mut saves = snapshot.games.iter().flat_map(|game| &game.saves);
    saves.find(|save| save.id == id)
}

fn is_in_pieces(game: &GameSaves, id: &str) -> bool {
    game.interrupted
        && (game.interrupted_saves.is_empty() || game.interrupted_saves.iter().any(|i| i == id))
}

/// What could not be read well is no progress to show.
fn progress(save: Option<&Save>, other: Option<&Save>) -> Option<String> {
    let details = |save: Option<&Save>| {
        let save = save.filter(|save| save.warning.is_none())?;
        save.details.clone()
    };
    text::progress(&details(save)?, details(other).as_ref())
}

/// Every save of `game`: those of this phone as in the last read, then those that only the
/// other phone had.
fn saves_of(
    game: &GameSaves,
    record: Option<&Record>,
    decisions: &BTreeMap<String, Decision>,
) -> Vec<GlanceSave> {
    let compared: Vec<&Comparison> = record
        .iter()
        .flat_map(|record| &record.plan.comparisons)
        .filter(|c| any_version(c).is_some_and(|save| save.game == game.game))
        .collect();
    let row = |save: &Save, here: Option<&Save>, comparison: Option<&Comparison>| {
        let known = record.zip(comparison);
        let there = known
            .filter(|(record, _)| !record.stale.contains(&save.id))
            .and_then(|(_, comparison)| comparison.there.as_ref());
        let side = known
            .filter(|(record, comparison)| {
                let is_as_compared = comparison.here == here.cloned().map(without_seed)
                    || record.received.contains(&save.id);
                is_as_compared && !is_in_pieces(game, &save.id)
            })
            .map_or(GlanceSide::Unknown, |(record, comparison)| {
                record.side(comparison, decisions.get(&save.id).copied())
            });
        GlanceSave {
            id: save.id.clone(),
            name: save.name.clone(),
            kind: save.kind,
            side,
            here: progress(here, there),
            there: progress(there, here),
        }
    };
    let ours = game.saves.iter().map(|save| {
        let comparison = compared.iter().find(|c| c.save_id == save.id).copied();
        row(save, Some(save), comparison)
    });
    let is_ours = |id: &str| game.saves.iter().any(|save| save.id == id);
    let theirs = compared
        .iter()
        .filter(|c| !is_ours(&c.save_id))
        .filter_map(|c| Some(row(c.there.as_ref()?, None, Some(c))));
    ours.chain(theirs).collect()
}

/// The saves of both phones for the widgets, in the order of the app.
pub fn games(
    record: Option<&Record>,
    snapshot: &Snapshot,
    decisions: &BTreeMap<String, Decision>,
) -> Vec<GlanceGame> {
    let entry = |game: &GameSaves| GlanceGame {
        game: game.game,
        name: Game::name(game.game).into(),
        package: Game::package(game.game).into(),
        saves: saves_of(game, record, decisions),
    };
    snapshot.games.iter().map(entry).collect()
}

/// The saves of both phones, or only of this one while there is no other: without them,
/// every widget would look the same.
pub fn list(
    peer: Option<&Peer>,
    record: Option<&Record>,
    snapshot: Option<&Snapshot>,
    decisions: &BTreeMap<String, Decision>,
) -> GlanceList {
    let name = match (peer, record) {
        (Some(peer), _) => Some(&*peer.name),
        // Who the other phone is may not be known yet.
        (None, Some(record)) => Some(record.peer_name()),
        (None, None) => None,
    };
    GlanceList::new(
        name.map(peer_name),
        record.map(|record| record.compared_at),
        snapshot.map_or_else(Vec::new, |now| games(record, now, decisions)),
    )
}

/// What to keep of the last read: the screens never show a seed.
pub fn snapshot_to_store(snapshot: &Snapshot) -> Snapshot {
    let mut copy = snapshot.clone();
    for save in copy.games.iter_mut().flat_map(|game| &mut game.saves) {
        if let Some(Details::World { seed, .. }) = &mut save.details {
            seed.clear();
        }
    }
    copy
}

#[cfg(test)]
mod tests {
    use heimdall_types::{Conflict, FolderState, Obstacle, SaveKind, Warning};

    use super::*;

    const HOUR: u64 = 3_600_000;

    /// A character with this many hours of play.
    fn save(id: &str, hours: u64) -> Save {
        Save {
            id: id.into(),
            game: Game::Terraria,
            kind: SaveKind::Character,
            name: id.into(),
            saved_at: hours,
            size: 1,
            details: Some(Details::Character {
                difficulty: None,
                played_ms: hours * HOUR,
            }),
            warning: None,
        }
    }

    fn snapshot(saves: Vec<Save>) -> Snapshot {
        Snapshot {
            taken_at: 1,
            games: vec![GameSaves {
                game: Game::Terraria,
                folder: FolderState::Read,
                interrupted: false,
                interrupted_saves: vec![],
                saves,
                untouched: vec![],
            }],
        }
    }

    fn compared(here: Option<Save>, there: Option<Save>, verdict: Verdict) -> Comparison {
        Comparison {
            save_id: here.as_ref().or(there.as_ref()).unwrap().id.clone(),
            here,
            there,
            verdict,
        }
    }

    fn record(comparisons: Vec<Comparison>) -> Record {
        let plan = Plan {
            id: "plan".into(),
            peer: Peer {
                id: "p".into(),
                name: "Pixel 8".into(),
            },
            comparisons,
            unread_there: vec![],
        };
        Record::new(&plan, 7)
    }

    const SEND: Verdict = Verdict::Go(Direction::Send);
    const RECEIVE: Verdict = Verdict::Go(Direction::Receive);

    /// `a` is ahead here and `b` is ahead there.
    fn two() -> (Record, Snapshot) {
        let (a, b) = (save("a", 5), save("b", 2));
        let record = record(vec![
            compared(Some(a.clone()), Some(save("a", 3)), SEND),
            compared(Some(b.clone()), Some(save("b", 4)), RECEIVE),
        ]);
        (record, snapshot(vec![a, b]))
    }

    fn list(record: Option<&Record>, snapshot: &Snapshot) -> Vec<GlanceSave> {
        let games = games(record, snapshot, &BTreeMap::new());
        games.into_iter().flat_map(|game| game.saves).collect()
    }

    fn sides(record: &Record, snapshot: &Snapshot) -> Vec<GlanceSide> {
        let saves = list(Some(record), snapshot);
        saves.into_iter().map(|save| save.side).collect()
    }

    fn report(results: &[(&str, Direction, Option<&str>)]) -> Report {
        let copied = results.iter().map(|(id, direction, failure)| Copied {
            save_id: (*id).into(),
            direction: *direction,
            failure: failure.map(Into::into),
            replaced: None,
        });
        Report {
            copied: copied.collect(),
            others_same: false,
            open_here: None,
        }
    }

    fn queue() -> Queue {
        vec![
            ("a".into(), Direction::Send),
            ("b".into(), Direction::Receive),
        ]
    }

    #[test]
    fn each_save_shows_the_phone_where_it_is_ahead() {
        let (record, now) = two();
        let saves = list(Some(&record), &now);
        assert_eq!(saves[0].side, GlanceSide::Here);
        assert_eq!(saves[0].here.as_deref(), Some("5 h 00 min"));
        assert_eq!(saves[0].there.as_deref(), Some("3 h 00 min"));
        assert_eq!(saves[1].side, GlanceSide::There);
    }

    #[test]
    fn never_compared_is_unknown() {
        let (_, now) = two();
        let saves = list(None, &now);
        assert_eq!(saves.len(), 2);
        for save in saves {
            assert_eq!((save.side, save.there), (GlanceSide::Unknown, None));
            assert!(save.here.is_some());
        }
    }

    #[test]
    fn a_save_that_changed_here_is_unknown_and_the_others_stay() {
        let (record, mut now) = two();
        now.games[0].saves[0] = save("a", 6);
        assert_eq!(
            sides(&record, &now),
            [GlanceSide::Unknown, GlanceSide::There]
        );
        let changed = &list(Some(&record), &now)[0];
        assert_eq!(changed.here.as_deref(), Some("6 h 00 min"));
    }

    #[test]
    fn the_seed_alone_is_no_change() {
        let world = |seed: &str| Save {
            kind: SaveKind::World,
            details: Some(Details::World {
                seed: seed.into(),
                width: 1,
                height: 1,
                mode: None,
                times_saved: 2,
            }),
            ..save("w", 1)
        };
        let record = record(vec![compared(
            Some(world("secret")),
            Some(world("secret")),
            Verdict::Same,
        )]);
        assert!(!format!("{record:?}").contains("secret"));
        for read in [world("secret"), world("")] {
            assert_eq!(sides(&record, &snapshot(vec![read])), [GlanceSide::Same]);
        }
    }

    #[test]
    fn a_restore_makes_the_save_unknown_even_if_it_looks_the_same() {
        let (mut record, now) = two();
        record.touch("a");
        assert_eq!(
            sides(&record, &now),
            [GlanceSide::Unknown, GlanceSide::There]
        );
        assert_eq!(list(Some(&record), &now)[0].there, None);
    }

    #[test]
    fn after_a_sync_both_are_the_same_as_the_next_read_finds_them() {
        let (mut record, mut now) = two();
        record.start_copy(&queue());
        assert_eq!(sides(&record, &now), [GlanceSide::Here, GlanceSide::There]);
        let done = report(&[
            ("a", Direction::Send, None),
            ("b", Direction::Receive, None),
        ]);
        record.finish_copy(&queue(), &done);
        assert_eq!(sides(&record, &now), [GlanceSide::Same; 2]);
        // The date of a received save is of this phone.
        now.games[0].saves[1] = Save {
            saved_at: 99,
            ..save("b", 4)
        };
        record.read(&now);
        assert_eq!(sides(&record, &now), [GlanceSide::Same; 2]);
        let received = &list(Some(&record), &now)[1];
        assert_eq!(received.here, received.there);
        now.games[0].saves[1] = save("b", 5);
        assert_eq!(
            sides(&record, &now),
            [GlanceSide::Same, GlanceSide::Unknown]
        );
    }

    #[test]
    fn a_copy_that_failed_or_has_no_result_is_unknown() {
        let (record, now) = two();
        let failed = report(&[("a", Direction::Send, Some("Motivo."))]);
        let mut after = record.clone();
        after.start_copy(&queue());
        after.finish_copy(&queue(), &failed);
        assert_eq!(sides(&after, &now), [GlanceSide::Unknown; 2]);

        let mut lost = record.clone();
        lost.start_copy(&queue());
        lost.lose_copy();
        assert_eq!(sides(&lost, &now), [GlanceSide::Unknown; 2]);

        let mut canceled = record;
        canceled.start_copy(&queue());
        canceled.cancel_copy();
        assert_eq!(
            sides(&canceled.to_store(), &now),
            [GlanceSide::Here, GlanceSide::There]
        );
    }

    #[test]
    fn dying_in_the_middle_of_a_copy_leaves_no_promise() {
        let (mut record, now) = two();
        record.start_copy(&queue());
        assert_eq!(sides(&record.to_store(), &now), [GlanceSide::Unknown; 2]);
        let done = report(&[
            ("a", Direction::Send, None),
            ("b", Direction::Receive, None),
        ]);
        record.finish_copy(&queue(), &done);
        assert_eq!(
            sides(&record.to_store(), &now),
            [GlanceSide::Same, GlanceSide::Unknown]
        );
    }

    #[test]
    fn a_save_on_only_one_phone_is_ahead_there() {
        let record = record(vec![
            compared(Some(save("a", 1)), None, SEND),
            compared(None, Some(save("b", 1)), RECEIVE),
        ]);
        let saves = list(Some(&record), &snapshot(vec![save("a", 1)]));
        assert_eq!((saves[0].side, &saves[0].there), (GlanceSide::Here, &None));
        assert_eq!((saves[1].side, &saves[1].here), (GlanceSide::There, &None));
        assert!(saves[1].there.is_some());
    }

    #[test]
    fn a_save_deleted_here_since_is_unknown_and_gone_if_nobody_else_had_it() {
        let (first, _) = two();
        let saves = list(Some(&first), &snapshot(vec![save("b", 2)]));
        let a = saves.iter().find(|save| save.id == "a").unwrap();
        assert_eq!((a.side, &a.here), (GlanceSide::Unknown, &None));

        let alone = record(vec![compared(Some(save("a", 1)), None, SEND)]);
        assert!(list(Some(&alone), &snapshot(vec![])).is_empty());
    }

    #[test]
    fn without_the_game_no_side_is_suggested() {
        let missing = |here, there, obstacle| {
            let record = record(vec![compared(here, there, Verdict::Blocked(obstacle))]);
            let mut now = snapshot(record.plan.comparisons[0].here.iter().cloned().collect());
            now.games[0].folder = FolderState::Missing;
            sides(&record, &now)
        };
        let one = || Some(save("a", 1));
        for found in [
            missing(None, one(), Obstacle::NoFolderHere),
            missing(one(), None, Obstacle::NoFolderThere),
        ] {
            assert_eq!(found, [GlanceSide::Unknown]);
        }
    }

    #[test]
    fn a_damaged_save_shows_no_progress() {
        let damaged = Save {
            warning: Some(Warning::Incomplete),
            ..save("a", 5)
        };
        let record = record(vec![compared(
            Some(damaged.clone()),
            Some(save("a", 3)),
            Verdict::Blocked(Obstacle::UnreadableHere),
        )]);
        let saves = list(Some(&record), &snapshot(vec![damaged]));
        assert_eq!(
            (saves[0].side, &saves[0].here),
            (GlanceSide::Unknown, &None)
        );
        assert!(saves[0].there.is_some());
    }

    #[test]
    fn a_save_left_in_pieces_is_unknown() {
        let (record, mut now) = two();
        now.games[0].interrupted = true;
        assert_eq!(sides(&record, &now), [GlanceSide::Unknown; 2]);
        now.games[0].interrupted_saves = vec!["b".into()];
        assert_eq!(
            sides(&record, &now),
            [GlanceSide::Here, GlanceSide::Unknown]
        );
    }

    #[test]
    fn a_question_waits_for_the_person() {
        let record = record(vec![compared(
            Some(save("a", 1)),
            Some(save("a", 2)),
            Verdict::Ask(Conflict::BothChanged),
        )]);
        let now = snapshot(vec![save("a", 1)]);
        for (decision, side) in [
            (None, GlanceSide::Question),
            (Some(Decision::Leave), GlanceSide::Question),
            (Some(Decision::Copy(Direction::Receive)), GlanceSide::There),
        ] {
            let decisions = decision.into_iter().map(|d| ("a".into(), d)).collect();
            let games = games(Some(&record), &now, &decisions);
            assert_eq!(games[0].saves[0].side, side);
        }
    }

    #[test]
    fn a_long_name_arrives_whole() {
        let name = "Fazenda do Vale Encantado das Mangueiras Centenárias";
        let long = Save {
            name: name.into(),
            ..save("a", 1)
        };
        assert_eq!(list(None, &snapshot(vec![long]))[0].name, name);
    }

    #[test]
    fn a_game_without_saves_is_left_out_of_the_widgets() {
        let games = games(None, &snapshot(vec![]), &BTreeMap::new());
        assert!(GlanceList::new(None, None, games).games.is_empty());
    }
}
