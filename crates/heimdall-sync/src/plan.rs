//! Decides, save by save, what a sync would do.

use heimdall_types::games::kind_of;
use heimdall_types::{
    Comparison, Conflict, Details, Direction, Obstacle, Save, SaveKind, Verdict, Version,
};

use crate::ledger::Records;
use crate::view::View;

/// `synced` is what both had in common the last time, by save.
///
/// A save gone from both phones needs no decision and is left out, as is one that nobody
/// touched.
pub fn compare(here: &View, there: &View, synced: &Records) -> Vec<Comparison> {
    let mine = here.catalog().versions.iter();
    let theirs = there.catalog().versions.iter();
    let only_theirs = theirs.filter(|version| {
        let save_id = &version.save.id;
        here.version(save_id).is_none() || here.is_untouched(save_id)
    });
    mine.chain(only_theirs)
        .map(|Version { save, .. }| {
            let base = synced
                .get(&save.id)
                .map(|record| record.fingerprint.as_str());
            let save_on = |view: &View| -> Option<Save> {
                view.version(&save.id).map(|version| version.save.clone())
            };
            Comparison {
                save_id: save.id.clone(),
                here: save_on(here),
                there: save_on(there),
                verdict: decide(&save.id, (here, there), base),
            }
        })
        .collect()
}

fn decide(save_id: &str, (here, there): (&View, &View), base: Option<&str>) -> Verdict {
    match (here.version(save_id), there.version(save_id)) {
        (Some(mine), Some(theirs)) => decide_between(mine, theirs, (here, there), base),
        (Some(mine), None) => decide_alone(mine, Direction::Send, there, base),
        (None, Some(theirs)) => decide_alone(theirs, Direction::Receive, here, base),
        (None, None) => Verdict::Same,
    }
}

fn decide_between(
    mine: &Version,
    theirs: &Version,
    (here, there): (&View, &View),
    base: Option<&str>,
) -> Verdict {
    let Some(my_print) = mine.fingerprint.as_deref() else {
        return Verdict::Blocked(Obstacle::UnreadableHere);
    };
    let Some(their_print) = theirs.fingerprint.as_deref() else {
        return Verdict::Blocked(Obstacle::UnreadableThere);
    };
    if my_print == their_print {
        return Verdict::Same;
    }
    if here.is_untouched(&mine.save.id) || there.is_untouched(&mine.save.id) {
        // Even if there is nothing to lose, the file of the same name was never the same.
        return Verdict::Ask(Conflict::NeverSynced);
    }
    let game = mine.save.game;
    let changed = match base {
        Some(base) if base == my_print => Some((theirs, mine)),
        Some(base) if base == their_print => Some((mine, theirs)),
        _ => None,
    };
    let has_progress = kind_of(&mine.save.id).is_some_and(SaveKind::has_progress);
    if changed.is_some() && !has_progress {
        return Verdict::Ask(Conflict::NoProgress);
    }
    if let Some(conflict) = changed.and_then(|(new, old)| doubt(&new.save, &old.save)) {
        return Verdict::Ask(conflict);
    }
    match base {
        Some(base) if base == my_print && here.is_complete(game) => Verdict::Go(Direction::Receive),
        Some(base) if base == my_print => Verdict::Blocked(Obstacle::UnreadableHere),
        Some(base) if base == their_print && there.is_complete(game) => {
            Verdict::Go(Direction::Send)
        }
        Some(base) if base == their_print => Verdict::Blocked(Obstacle::UnreadableThere),
        Some(_) => Verdict::Ask(Conflict::BothChanged),
        None => Verdict::Ask(Conflict::NeverSynced),
    }
}

/// Why the version that changed should not replace the other without asking.
fn doubt(new: &Save, old: &Save) -> Option<Conflict> {
    // A damaged file can pass for a newer format. Once both phones have that
    // format, neither stands out and nothing is asked.
    if new.warning.is_some() && old.warning.is_none() {
        Some(Conflict::Unrecognized)
    } else if went_back(new.details.as_ref()?, old.details.as_ref()?) {
        Some(Conflict::WentBack)
    } else {
        None
    }
}

/// A save restored, or made again with the same name, has less progress.
fn went_back(new: &Details, old: &Details) -> bool {
    use Details::{Character, Farm, Region, World};
    match (new, old) {
        (Farm { played_ms: new, .. }, Farm { played_ms: old, .. })
        | (Character { played_ms: new, .. }, Character { played_ms: old, .. }) => new < old,
        // Terraria keeps no play time of a world.
        (
            World {
                seed: new_seed,
                times_saved: new,
                ..
            },
            World {
                seed: old_seed,
                times_saved: old,
                ..
            },
        ) => new_seed != old_seed || new < old,
        (
            Region {
                region: new_region,
                cities: new,
            },
            Region {
                region: old_region,
                cities: old,
            },
        ) => {
            new_region != old_region
                || old.iter().any(|(file, old)| {
                    new.get(file).is_none_or(|new| {
                        new.times_saved < old.times_saved || new.played < old.played
                    })
                })
        }
        // The id settles the kind, so both are of the same.
        _ => false,
    }
}

/// `direction` is the only one possible: from the phone that has the save.
fn decide_alone(
    version: &Version,
    direction: Direction,
    destination: &View,
    base: Option<&str>,
) -> Verdict {
    let game = version.save.game;
    let (unreadable_source, unreadable, no_folder, deleted) = match direction {
        Direction::Send => (
            Obstacle::UnreadableHere,
            Obstacle::UnreadableThere,
            Obstacle::NoFolderThere,
            Conflict::DeletedThere,
        ),
        Direction::Receive => (
            Obstacle::UnreadableThere,
            Obstacle::UnreadableHere,
            Obstacle::NoFolderHere,
            Conflict::DeletedHere,
        ),
    };
    if version.fingerprint.is_none() {
        Verdict::Blocked(unreadable_source)
    } else if !destination.is_complete(game) {
        // It may be there without having been listed.
        let is_there = destination.has_any_of(game) || destination.is_unread(game);
        Verdict::Blocked(if is_there { unreadable } else { no_folder })
    } else if base.is_some() {
        Verdict::Ask(deleted)
    } else {
        Verdict::Go(direction)
    }
}

#[cfg(test)]
mod tests {
    use heimdall_types::{Catalog, City, Game, Warning};

    use super::*;
    use crate::ledger::Record;

    const ID: &str = "terraria/Players/ada.plr";

    /// `None` is absent, `Some("?")` is a save that could not be read.
    type Side<'a> = Option<&'a str>;

    fn version(id: &str, print: &str) -> Version {
        Version {
            save: Save {
                id: id.into(),
                game: Game::of_save(id).unwrap(),
                kind: SaveKind::Character,
                name: "Ada".into(),
                saved_at: 1,
                size: 1,
                details: None,
                warning: None,
            },
            fingerprint: (print != "?").then(|| print.into()),
        }
    }

    fn catalog(print: Side, complete: bool) -> View {
        View::new(Catalog {
            versions: print.map(|print| version(ID, print)).into_iter().collect(),
            complete: complete.then_some(Game::Terraria).into_iter().collect(),
            unread: vec![],
            untouched: vec![],
        })
    }

    fn synced(base: Option<&str>) -> Records {
        let record = |base: &str| Record {
            fingerprint: base.into(),
            round: 1,
        };
        base.map(|base| (ID.into(), record(base)))
            .into_iter()
            .collect()
    }

    fn swap(verdict: Verdict) -> Verdict {
        use {Conflict as C, Direction as D, Obstacle as O, Verdict as V};
        match verdict {
            V::Same => V::Same,
            V::Go(D::Send) => V::Go(D::Receive),
            V::Go(D::Receive) => V::Go(D::Send),
            V::Ask(C::DeletedHere) => V::Ask(C::DeletedThere),
            V::Ask(C::DeletedThere) => V::Ask(C::DeletedHere),
            V::Ask(
                same @ (C::BothChanged
                | C::NeverSynced
                | C::Unrecognized
                | C::WentBack
                | C::NoProgress),
            ) => V::Ask(same),
            V::Blocked(O::OutdatedThere) => unreachable!("not for the plan to say"),
            V::Blocked(O::UnreadableHere) => V::Blocked(O::UnreadableThere),
            V::Blocked(O::UnreadableThere) => V::Blocked(O::UnreadableHere),
            V::Blocked(O::NoFolderHere) => V::Blocked(O::NoFolderThere),
            V::Blocked(O::NoFolderThere) => V::Blocked(O::NoFolderHere),
        }
    }

    #[test]
    fn verdicts_seen_from_both_phones() {
        use {Conflict as C, Direction as D, Obstacle as O, Verdict as V};
        let (all, part) = (true, false);
        type Row<'a> = ((Side<'a>, bool), (Side<'a>, bool), Option<&'a str>, Verdict);
        let table: &[Row] = &[
            // On both.
            ((Some("a"), all), (Some("a"), all), None, V::Same),
            ((Some("a"), all), (Some("a"), all), Some("a"), V::Same),
            ((Some("a"), all), (Some("a"), all), Some("old"), V::Same),
            ((Some("a"), part), (Some("a"), part), None, V::Same),
            (
                (Some("b"), all),
                (Some("a"), all),
                Some("a"),
                V::Go(D::Send),
            ),
            (
                (Some("b"), part),
                (Some("a"), all),
                Some("a"),
                V::Go(D::Send),
            ),
            (
                (Some("b"), all),
                (Some("a"), part),
                Some("a"),
                V::Blocked(O::UnreadableThere),
            ),
            (
                (Some("b"), all),
                (Some("c"), all),
                Some("a"),
                V::Ask(C::BothChanged),
            ),
            (
                (Some("b"), all),
                (Some("c"), all),
                None,
                V::Ask(C::NeverSynced),
            ),
            (
                (Some("?"), all),
                (Some("a"), all),
                Some("a"),
                V::Blocked(O::UnreadableHere),
            ),
            // On one.
            ((Some("a"), all), (None, all), None, V::Go(D::Send)),
            ((Some("a"), part), (None, all), None, V::Go(D::Send)),
            (
                (Some("a"), all),
                (None, all),
                Some("a"),
                V::Ask(C::DeletedThere),
            ),
            (
                (Some("b"), all),
                (None, all),
                Some("a"),
                V::Ask(C::DeletedThere),
            ),
            (
                (Some("a"), all),
                (None, part),
                None,
                V::Blocked(O::NoFolderThere),
            ),
            (
                (Some("a"), all),
                (None, part),
                Some("a"),
                V::Blocked(O::NoFolderThere),
            ),
            (
                (Some("?"), all),
                (None, all),
                None,
                V::Blocked(O::UnreadableHere),
            ),
        ];
        for row @ (here, there, base, verdict) in table {
            let (here, there) = (catalog(here.0, here.1), catalog(there.0, there.1));
            let of = |here, there| compare(here, there, &synced(*base))[0].verdict;
            assert_eq!(of(&here, &there), *verdict, "{row:?}");
            assert_eq!(
                of(&there, &here),
                swap(*verdict),
                "seen from the other: {row:?}"
            );
        }
    }

    #[test]
    fn a_folder_that_was_only_partly_listed_is_not_a_missing_one() {
        let here = catalog(Some("a"), true);
        let there = View::new(Catalog {
            versions: vec![version("terraria/Players/bob.plr", "b")],
            complete: vec![],
            unread: vec![],
            untouched: vec![],
        });
        let plan = compare(&here, &there, &Records::new());
        assert_eq!(plan[0].verdict, Verdict::Blocked(Obstacle::UnreadableThere));
        assert_eq!(plan[1].verdict, Verdict::Go(Direction::Receive));
    }

    #[test]
    fn a_folder_that_did_not_open_is_not_a_missing_one() {
        let here = catalog(Some("a"), true);
        let there = View::new(Catalog {
            unread: vec![Game::Terraria],
            ..Catalog::default()
        });
        let plan = compare(&here, &there, &Records::new());
        assert_eq!(plan[0].verdict, Verdict::Blocked(Obstacle::UnreadableThere));
    }

    #[test]
    fn an_unrecognized_version_never_replaces_a_known_one_by_itself() {
        let side = |print, warning| {
            let mut version = version(ID, print);
            version.save.warning = warning;
            View::new(Catalog {
                versions: vec![version],
                complete: vec![Game::Terraria],
                unread: vec![],
                untouched: vec![],
            })
        };
        let odd = Some(Warning::UnknownFormat);
        let verdict =
            |here: &View, there: &View| compare(here, there, &synced(Some("a")))[0].verdict;
        let (good, changed) = (side("a", None), side("b", odd));
        let ask = Verdict::Ask(Conflict::Unrecognized);
        assert_eq!(verdict(&good, &changed), ask);
        assert_eq!(verdict(&changed, &good), ask);
        // The game was updated on both phones.
        let receive = Verdict::Go(Direction::Receive);
        assert_eq!(verdict(&side("a", odd), &changed), receive);
        assert_eq!(verdict(&side("a", odd), &side("b", None)), receive);
    }

    #[test]
    fn a_version_with_less_progress_never_replaces_the_other_by_itself() {
        let character = |played_ms| Details::Character {
            difficulty: None,
            played_ms,
        };
        let world = |seed: &str, times_saved| Details::World {
            seed: seed.into(),
            width: 1,
            height: 1,
            mode: None,
            times_saved,
        };
        let ask = Verdict::Ask(Conflict::WentBack);
        let receive = Verdict::Go(Direction::Receive);
        for (old, new, verdict) in [
            (character(9), character(3), ask),
            // Saved again without playing.
            (character(9), character(9), receive),
            (character(9), character(10), receive),
            (world("s", 5), world("s", 4), ask),
            (world("s", 5), world("other", 6), ask),
            (world("s", 5), world("s", 6), receive),
        ] {
            let side = |print, details: &Details| {
                let mut version = version(ID, print);
                version.save.details = Some(details.clone());
                View::new(Catalog {
                    versions: vec![version],
                    complete: vec![Game::Terraria],
                    unread: vec![],
                    untouched: vec![],
                })
            };
            let (mine, theirs) = (side("a", &old), side("b", &new));
            let of = |here, there, base| compare(here, there, &synced(base))[0].verdict;
            assert_eq!(of(&mine, &theirs, Some("a")), verdict, "{old:?} {new:?}");
            assert_eq!(of(&theirs, &mine, Some("a")), swap(verdict));
            // Changed on both, or never synced, it was already a question.
            let both = Verdict::Ask(Conflict::BothChanged);
            assert_eq!(of(&mine, &theirs, Some("older")), both);
        }
    }

    #[test]
    fn a_region_goes_ahead_only_if_no_city_went_back() {
        let id = "theotown/regions/default";
        let region = |print: &str, region: &str, cities: &[(&str, u64, u64)]| {
            let mut version = version(id, print);
            let cities = cities.iter().map(|(file, times_saved, played)| {
                let city = City {
                    name: "City".into(),
                    inhabitants: 1,
                    times_saved: *times_saved,
                    played: *played,
                };
                ((*file).to_owned(), city)
            });
            version.save.details = Some(Details::Region {
                region: region.into(),
                cities: cities.collect(),
            });
            version
        };
        let side = |version: Option<Version>| {
            let (untouched, versions) = version
                .into_iter()
                .partition(|version| version.save.is_untouched());
            View::new(Catalog {
                versions,
                untouched,
                complete: vec![Game::Theotown],
                unread: vec![],
            })
        };
        let of = |mine: Option<Version>, theirs: Option<Version>, base: Option<&str>| {
            let record = base.map(|base| Record {
                fingerprint: base.into(),
                round: 1,
            });
            let base = record.map(|record| (id.to_owned(), record));
            let found = compare(&side(mine), &side(theirs), &base.into_iter().collect());
            assert!(found.len() < 2, "{found:?}");
            found.first().map(|comparison| comparison.verdict)
        };
        use {Conflict as C, Direction as D, Verdict as V};
        let old = || Some(region("old", "a", &[("1", 5, 50), ("2", 3, 30)]));
        let ahead = [
            region("new", "a", &[("1", 6, 60), ("2", 3, 30)]),
            region("new", "a", &[("1", 5, 50), ("2", 3, 30), ("3", 1, 1)]),
        ];
        for new in ahead {
            assert_eq!(
                of(Some(new.clone()), old(), Some("old")),
                Some(V::Go(D::Send))
            );
            assert_eq!(
                of(old(), Some(new.clone()), Some("old")),
                Some(V::Go(D::Receive))
            );
            assert_eq!(of(Some(new), old(), None), Some(V::Ask(C::NeverSynced)));
        }
        for back in [
            region("new", "a", &[("1", 4, 60), ("2", 3, 30)]),
            region("new", "a", &[("1", 6, 49), ("2", 3, 30)]),
            region("new", "a", &[("1", 9, 90)]),
            region("new", "b", &[("1", 6, 60), ("2", 3, 30)]),
        ] {
            assert_eq!(
                of(Some(back.clone()), old(), Some("old")),
                Some(V::Ask(C::WentBack))
            );
            assert_eq!(
                of(old(), Some(back), Some("old")),
                Some(V::Ask(C::WentBack))
            );
        }

        // Nobody touched the one of the other phone, or did not after a sync.
        let untouched = |print: &str| Some(region(print, "b", &[]));
        for base in [None, Some("old"), Some("wild")] {
            assert_eq!(
                of(old(), untouched("wild"), base),
                Some(V::Ask(C::NeverSynced))
            );
            assert_eq!(
                of(untouched("wild"), old(), base),
                Some(V::Ask(C::NeverSynced))
            );
        }
        // Never a question by themselves.
        assert_eq!(of(untouched("wild"), untouched("other"), None), None);
        assert_eq!(of(untouched("wild"), None, None), None);
        assert_eq!(of(None, untouched("wild"), None), None);
        assert_eq!(of(old(), None, None), Some(V::Go(D::Send)));
    }

    #[test]
    fn two_versions_of_a_game_without_a_reader_are_always_a_question() {
        let id = "invented/worlds/oak";
        let side = |print: Side| {
            View::new(Catalog {
                versions: print
                    .map(|print| {
                        let mut version = version(id, print);
                        // The other phone may say anything.
                        version.save.kind = SaveKind::World;
                        version
                    })
                    .into_iter()
                    .collect(),
                complete: vec![Game::Invented],
                unread: vec![],
                untouched: vec![],
            })
        };
        let of = |here, there, base: Option<&str>| {
            let base = base.map(|base| Record {
                fingerprint: base.into(),
                round: 1,
            });
            let base = base.map(|record| (id.to_owned(), record));
            compare(&side(here), &side(there), &base.into_iter().collect())[0].verdict
        };
        use {Conflict as C, Direction as D, Verdict as V};
        let (a, b) = (Some("a"), Some("b"));
        assert_eq!(of(a, a, None), V::Same);
        assert_eq!(of(a, b, a), V::Ask(C::NoProgress));
        assert_eq!(of(a, b, b), V::Ask(C::NoProgress));
        assert_eq!(of(a, b, Some("c")), V::Ask(C::BothChanged));
        assert_eq!(of(a, b, None), V::Ask(C::NeverSynced));
        // There is nothing to choose between, nor to lose.
        assert_eq!(of(a, None, None), V::Go(D::Send));
        // Never spread a deletion.
        assert_eq!(of(a, None, a), V::Ask(C::DeletedThere));
        assert_eq!(of(None, a, a), V::Ask(C::DeletedHere));
    }

    #[test]
    fn saves_gone_from_both_are_left_out() {
        let empty = catalog(None, true);
        assert_eq!(compare(&empty, &empty, &synced(Some("a"))), vec![]);
    }
}
