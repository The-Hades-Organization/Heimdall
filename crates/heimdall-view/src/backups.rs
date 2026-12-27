//! Arranges the backups by game and, within each game, by the day of the copy.

use std::collections::BTreeMap;

use heimdall_types::{Backup, FolderState, Game, Save, Snapshot, Status};

use crate::panel::{self, Failure, PanelAction};
use crate::problem::Problem;
use crate::text::{self, Current, Moment};

#[derive(Clone, Debug, PartialEq)]
pub struct GameGroup {
    pub game: Game,
    /// The newest first.
    pub days: Vec<Day>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    /// Any moment of the day, in the time zone of the phone. `None` for the copies
    /// without a date.
    pub moment: Option<Moment>,
    /// The newest first.
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub backup: Backup,
    /// The current name of the save, with what tells it apart from others with the same
    /// name: the kind and, if that is not enough, the file.
    pub title: String,
}

impl GameGroup {
    pub fn count(&self) -> usize {
        self.days.iter().map(|day| day.rows.len()).sum()
    }
}

impl Day {
    /// Tells the days of a game apart.
    pub fn key(&self) -> Option<i64> {
        self.moment.map(Moment::day_number)
    }
}

/// In the order of the main list, with only the games that have backups, installed or
/// not. `moment_of` converts to the time zone of the phone.
pub fn groups(
    backups: &[Backup],
    snapshot: Option<&Snapshot>,
    moment_of: impl Fn(u64) -> Moment,
) -> Vec<GameGroup> {
    Game::ALL
        .into_iter()
        .filter_map(|game| {
            let mut kept: Vec<&Backup> = backups.iter().filter(|b| b.save.game == game).collect();
            kept.sort_by_key(|backup| std::cmp::Reverse(backup.created_at));
            let days = days(titled(kept, snapshot), &moment_of);
            (!days.is_empty()).then_some(GameGroup { game, days })
        })
        .collect()
}

fn titled(backups: Vec<&Backup>, snapshot: Option<&Snapshot>) -> Vec<Row> {
    // The first copy found is the newest, so its name is the best one for a save that is
    // no longer on the phone.
    let mut saves: BTreeMap<&str, &Save> = BTreeMap::new();
    for backup in &backups {
        let id = backup.save.id.as_str();
        saves.entry(id).or_insert_with(|| {
            snapshot
                .and_then(|snapshot| find_save(snapshot, id))
                .unwrap_or(&backup.save)
        });
    }
    let is_repeated = |save: &Save, by_kind: bool| {
        let mut others = saves.values().filter(|other| other.id != save.id);
        others.any(|other| other.name == save.name && (!by_kind || other.kind == save.kind))
    };
    let titles: BTreeMap<&str, String> = saves
        .iter()
        .map(|(id, save)| {
            let mut title = save.name.clone();
            if is_repeated(save, false) {
                title = format!("{title}, {}", text::kind_label(save.kind));
            }
            if is_repeated(save, true) {
                title = format!("{title} ({})", file_name(id));
            }
            (*id, title)
        })
        .collect();
    backups
        .into_iter()
        .map(|backup| Row {
            backup: backup.clone(),
            title: titles[backup.save.id.as_str()].clone(),
        })
        .collect()
}

/// Of the file or folder that the id ends with, without the extension of Terraria.
fn file_name(id: &str) -> &str {
    let name = id.rsplit('/').next().unwrap_or(id);
    [".plr", ".wld"]
        .into_iter()
        .find_map(|extension| name.strip_suffix(extension))
        .unwrap_or(name)
}

/// `rows` come with the newest first, so the copies without a date are the last.
fn days(rows: Vec<Row>, moment_of: impl Fn(u64) -> Moment) -> Vec<Day> {
    let mut days: Vec<Day> = Vec::new();
    for row in rows {
        let created_at = row.backup.created_at;
        let moment = (created_at > 0).then(|| moment_of(created_at));
        let day = Day {
            moment,
            rows: vec![row],
        };
        match days.last_mut() {
            Some(last) if last.key() == day.key() => last.rows.extend(day.rows),
            _ => days.push(day),
        }
    }
    days
}

/// The newest backup of the save, which is where who comes from its details lands.
pub fn newest_of<'a>(backups: &'a [Backup], save_id: &str) -> Option<&'a Backup> {
    backups
        .iter()
        .filter(|backup| backup.save.id == save_id)
        // On a tie, the first one listed.
        .rev()
        .max_by_key(|backup| backup.created_at)
}

pub fn find_save<'a>(snapshot: &'a Snapshot, id: &str) -> Option<&'a Save> {
    snapshot
        .games
        .iter()
        .flat_map(|game| &game.saves)
        .find(|save| save.id == id)
}

/// Whether there is a version on the phone for the restore to replace.
pub fn current(save: &Save, snapshot: Option<&Snapshot>, up_to_date: bool) -> Current {
    let Some(snapshot) = snapshot else {
        return Current::Unknown;
    };
    let mut untouched = snapshot.games.iter().flat_map(|game| &game.untouched);
    if find_save(snapshot, &save.id).is_some() || untouched.any(|own| own.id == save.id) {
        return Current::Present;
    }
    let folder_failed = snapshot
        .games
        .iter()
        .any(|game| game.game == save.game && game.folder == FolderState::Failed);
    if up_to_date && !folder_failed {
        Current::Gone
    } else {
        Current::Unknown
    }
}

pub const EMPTY: &str = "Nenhum backup ainda";

/// `folder` is the one inside Documents.
pub fn empty_note(folder: &str) -> String {
    format!(
        "Quando o Heimdall substituir um save, a versão antiga aparece aqui. Ela fica em \
         Documentos/{folder}, mesmo se você desinstalar o app."
    )
}

pub fn closing_note(folder: &str) -> String {
    format!(
        "O Heimdall guarda uma cópia antes de substituir um save. Os 10 mais recentes de cada \
         save ficam em Documentos/{folder}, mesmo se você desinstalar o app."
    )
}

/// What keeps the list from being true, with the way out. Android not answering explains
/// more than the list that failed.
pub fn problem(
    status: Option<&Status>,
    failure: Option<&Failure>,
    backups_failure: Option<&str>,
) -> Option<Problem> {
    if let Some(problem) = failure.and_then(Problem::status) {
        return Some(problem);
    }
    if let Some(gap) = status.and_then(panel::access_gap)
        && let Some(action) = gap.action()
    {
        return Some(Problem {
            title: gap.title(),
            reason: gap.reason().into(),
            action,
        });
    }
    backups_failure.map(|reason| Problem {
        title: "Não deu para ler os backups",
        reason: reason.into(),
        action: PanelAction::Retry,
    })
}

/// The copies of an earlier version that go away with the app.
pub fn left_behind_note(count: u32) -> Option<String> {
    match count {
        0 => None,
        1 => Some(
            "1 backup antigo não pôde ser lido. Se você desinstalar o app, ele será apagado."
                .into(),
        ),
        _ => Some(format!(
            "{count} backups antigos não puderam ser lidos. \
             Se você desinstalar o app, eles serão apagados."
        )),
    }
}

#[cfg(test)]
mod tests {
    use heimdall_types::{GameSaves, SaveKind};

    use super::*;

    const MINUTE: u64 = 60_000;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    /// 2026-12-26 00:00 in UTC.
    const DEC_26: u64 = 20_813 * DAY;

    fn save(game: Game, id: &str, name: &str) -> Save {
        Save {
            id: id.into(),
            game,
            kind: if id.starts_with('w') {
                SaveKind::World
            } else {
                SaveKind::Character
            },
            name: name.into(),
            saved_at: 1,
            size: 1,
            details: None,
            warning: None,
        }
    }

    fn backup(id: &str, created_at: u64, save: Save) -> Backup {
        Backup {
            id: id.into(),
            created_at,
            save,
        }
    }

    fn ana() -> Save {
        save(Game::Terraria, "c1", "Ana")
    }

    /// A clock `offset_hours` away from UTC, by the algorithm of `days_from_civil`
    /// turned around.
    fn clock(offset_hours: i64) -> impl Fn(u64) -> Moment {
        move |ms| {
            let minutes = i64::try_from(ms / MINUTE).unwrap() + offset_hours * 60;
            let shifted = minutes.div_euclid(24 * 60) + 719_468;
            let era = shifted.div_euclid(146_097);
            let of_era = shifted.rem_euclid(146_097);
            let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
            let of_year = of_era - (365 * year + year / 4 - year / 100);
            let shifted_month = (5 * of_year + 2) / 153;
            let month = (shifted_month + 2) % 12 + 1;
            Moment {
                year: i32::try_from(year + era * 400 + i64::from(month <= 2)).unwrap(),
                month: u32::try_from(month).unwrap(),
                day: u32::try_from(of_year - (153 * shifted_month + 2) / 5 + 1).unwrap(),
                hour: u32::try_from(minutes.rem_euclid(24 * 60) / 60).unwrap(),
                minute: u32::try_from(minutes.rem_euclid(60)).unwrap(),
            }
        }
    }

    /// The titles of the days with the ids in each, for a single game.
    fn shelf(created: &[(&str, u64)], now: u64, offset_hours: i64) -> Vec<(String, Vec<String>)> {
        let backups: Vec<_> = created
            .iter()
            .map(|(id, at)| backup(id, *at, ana()))
            .collect();
        let clock = clock(offset_hours);
        let groups = groups(&backups, None, &clock);
        assert_eq!(groups.len(), 1);
        groups[0]
            .days
            .iter()
            .map(|day| {
                let ids = day.rows.iter().map(|row| row.backup.id.clone()).collect();
                (text::day_title(day.moment, clock(now)), ids)
            })
            .collect()
    }

    fn day(title: &str, ids: &[&str]) -> (String, Vec<String>) {
        (title.into(), ids.iter().map(|id| (*id).into()).collect())
    }

    #[test]
    fn midnight_parts_today_from_yesterday() {
        let created = [
            ("after", DEC_26 + MINUTE),
            ("midnight", DEC_26),
            ("before", DEC_26 - 1),
            ("morning", DEC_26 - 20 * HOUR),
            ("older", DEC_26 - DAY - 1),
        ];
        assert_eq!(
            shelf(&created, DEC_26 + 2 * MINUTE, 0),
            [
                day("Hoje", &["after", "midnight"]),
                day("Ontem", &["before", "morning"]),
                day("Quinta", &["older"]),
            ]
        );
    }

    #[test]
    fn the_day_is_the_one_of_the_time_zone_of_the_phone() {
        let created = [("late", DEC_26 + 2 * HOUR), ("early", DEC_26 - 2 * HOUR)];
        let now = DEC_26 + 12 * HOUR;
        assert_eq!(
            shelf(&created, now, 0),
            [day("Hoje", &["late"]), day("Ontem", &["early"])]
        );
        // In Brasília both were made on the 25th.
        assert_eq!(shelf(&created, now, -3), [day("Ontem", &["late", "early"])]);
        assert_eq!(shelf(&created, now, 3), [day("Hoje", &["late", "early"])]);
    }

    #[test]
    fn months_and_years_turn_without_mixing_days() {
        // 2027-01-01 00:30.
        let new_year = DEC_26 + 6 * DAY + 30 * MINUTE;
        let created = [
            ("new", new_year),
            ("eve", new_year - HOUR),
            ("dec 1", DEC_26 - 25 * DAY),
            ("nov 30", DEC_26 - 25 * DAY - HOUR),
            ("a year before", DEC_26 - 365 * DAY),
        ];
        assert_eq!(
            shelf(&created, new_year + MINUTE, 0),
            [
                day("Hoje", &["new"]),
                day("Ontem", &["eve"]),
                day("1 de dezembro de 2026", &["dec 1"]),
                day("30 de novembro de 2026", &["nov 30"]),
                day("26 de dezembro de 2025", &["a year before"]),
            ]
        );
    }

    #[test]
    fn the_newest_come_first_and_the_ones_without_a_date_last() {
        let created = [
            ("no date", 0),
            ("old", DEC_26 - 10 * DAY),
            ("new", DEC_26 + HOUR),
            ("newer", DEC_26 + 2 * HOUR),
        ];
        assert_eq!(
            shelf(&created, DEC_26 + 3 * HOUR, 0),
            [
                day("Hoje", &["newer", "new"]),
                day("16 de dezembro", &["old"]),
                day("Sem data", &["no date"]),
            ]
        );
    }

    #[test]
    fn games_follow_the_main_list_even_off_the_phone() {
        let snapshot = Snapshot {
            taken_at: 1,
            games: vec![GameSaves {
                game: Game::Terraria,
                folder: FolderState::Read,
                interrupted: false,
                interrupted_saves: Vec::new(),
                saves: vec![ana()],
                untouched: vec![],
            }],
        };
        let backups = [
            backup("3", DEC_26 + 3, save(Game::Terraria, "gone", "Caio")),
            backup("2", DEC_26 + 2, ana()),
            // This game is not on the phone at all.
            backup("1", DEC_26 + 1, save(Game::Stardew, "farm", "Cambucá")),
        ];
        let groups = groups(&backups, Some(&snapshot), clock(0));
        let found: Vec<_> = groups
            .iter()
            .map(|group| {
                let rows = group.days.iter().flat_map(|day| &day.rows);
                let titles: Vec<_> = rows.map(|row| row.title.as_str()).collect();
                (group.game, group.count(), titles)
            })
            .collect();
        assert_eq!(
            found,
            [
                (Game::Stardew, 1, vec!["Cambucá"]),
                (Game::Terraria, 2, vec!["Caio", "Ana"]),
            ]
        );
    }

    #[test]
    fn nothing_kept_makes_no_group() {
        assert!(groups(&[], None, clock(0)).is_empty());
        assert_eq!(newest_of(&[], "c1"), None);
    }

    #[test]
    fn the_current_name_wins_and_a_repeated_one_carries_the_kind() {
        let snapshot = Snapshot {
            taken_at: 1,
            games: vec![GameSaves {
                game: Game::Terraria,
                folder: FolderState::Read,
                interrupted: false,
                interrupted_saves: Vec::new(),
                saves: vec![ana()],
                untouched: vec![],
            }],
        };
        let old_name = save(Game::Terraria, "c1", "Old name");
        let backups = [
            backup("4", 4, old_name.clone()),
            backup("3", 3, save(Game::Terraria, "w1", "Ana")),
            backup("2", 2, old_name),
            // The same name in another game confuses nobody.
            backup("1", 1, save(Game::Stardew, "s1", "Ana")),
        ];
        let titles: Vec<_> = groups(&backups, Some(&snapshot), clock(0))
            .into_iter()
            .flat_map(|group| group.days)
            .flat_map(|day| day.rows)
            .map(|row| row.title)
            .collect();
        assert_eq!(
            titles,
            ["Ana", "Ana, personagem", "Ana, mundo", "Ana, personagem"]
        );
    }

    #[test]
    fn the_same_name_and_kind_carry_the_file() {
        let backups = [
            backup(
                "4",
                4,
                save(Game::Terraria, "terraria/Players/Ana.plr", "Ana"),
            ),
            backup(
                "3",
                3,
                save(Game::Terraria, "terraria/Players/Ana_2.plr", "Ana"),
            ),
            backup("2", 2, save(Game::Terraria, "w1", "Ana")),
            backup(
                "1",
                1,
                save(Game::Terraria, "terraria/Players/Bia.plr", "Bia"),
            ),
        ];
        let titles: Vec<_> = groups(&backups, None, clock(0))
            .into_iter()
            .flat_map(|group| group.days)
            .flat_map(|day| day.rows)
            .map(|row| row.title)
            .collect();
        assert_eq!(
            titles,
            [
                "Ana, personagem (Ana)",
                "Ana, personagem (Ana_2)",
                "Ana, mundo",
                "Bia",
            ]
        );
        assert_eq!(file_name("stardew/Saves/Ana_123"), "Ana_123");
    }

    #[test]
    fn who_comes_from_a_save_lands_on_its_newest_backup() {
        let backups = [
            backup("other", 9, save(Game::Terraria, "c2", "Bia")),
            backup("old", 1, ana()),
            backup("new", 5, ana()),
            backup("same time", 5, ana()),
        ];
        assert_eq!(newest_of(&backups, "c1").unwrap().id, "new");
        assert_eq!(newest_of(&backups, "gone"), None);
    }
}

#[cfg(test)]
mod current_tests {
    use heimdall_types::{GameSaves, SaveKind};

    use super::*;

    fn save(id: &str, name: &str) -> Save {
        Save {
            id: id.into(),
            game: Game::Terraria,
            kind: if id.starts_with('w') {
                SaveKind::World
            } else {
                SaveKind::Character
            },
            name: name.into(),
            saved_at: 1,
            size: 1,
            details: None,
            warning: None,
        }
    }

    fn snapshot(folder: FolderState, saves: Vec<Save>) -> Snapshot {
        Snapshot {
            taken_at: 1,
            games: vec![GameSaves {
                game: Game::Terraria,
                folder,
                interrupted: false,
                interrupted_saves: Vec::new(),
                saves,
                untouched: vec![],
            }],
        }
    }

    #[test]
    fn a_save_counts_as_gone_only_after_a_good_read() {
        let missing = save("c1", "Ana");
        let read = snapshot(FolderState::Read, vec![]);
        let failed = snapshot(FolderState::Failed, vec![]);
        let present = snapshot(FolderState::Read, vec![missing.clone()]);
        assert_eq!(current(&missing, Some(&read), true), Current::Gone);
        assert_eq!(current(&missing, Some(&read), false), Current::Unknown);
        assert_eq!(current(&missing, Some(&failed), true), Current::Unknown);
        assert_eq!(current(&missing, None, true), Current::Unknown);
        assert_eq!(current(&missing, Some(&present), false), Current::Present);
    }

    #[test]
    fn a_silent_phone_explains_more_than_the_failed_read() {
        let status = |connected| Status {
            access: heimdall_types::Access {
                paired: true,
                connected,
            },
            developer_options: true,
            wireless_debugging: Some(true),
            on_wifi: true,
            ..Status::default()
        };
        let action = |status, reason| problem(Some(&status), None, reason).map(|p| p.action);
        assert_eq!(
            action(status(false), Some("x")),
            Some(PanelAction::PairThisPhone)
        );
        assert_eq!(action(status(true), Some("x")), Some(PanelAction::Retry));
        assert_eq!(action(status(true), None), None);
    }
}
