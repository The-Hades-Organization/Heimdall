//! Dates, numbers and save descriptions, in Portuguese.

use std::collections::BTreeMap;

use heimdall_types::{
    Backup, City, Details, Difficulty, Game, Save, SaveKind, Season, Warning, WorldMode,
};

/// An instant already converted to the device time zone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    pub year: i32,
    /// From 1 to 12.
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];
const WEEKDAYS: [&str; 7] = [
    "Domingo", "Segunda", "Terça", "Quarta", "Quinta", "Sexta", "Sábado",
];

impl Moment {
    /// Days since 1970-01-01 in the Gregorian calendar.
    pub fn day_number(self) -> i64 {
        let month = i64::from(self.month);
        // The year starts in March so the leap day falls at the end.
        let year = i64::from(self.year) - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(self.day) - 1;
        era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year
            - 719_468
    }

    fn weekday(self) -> &'static str {
        // 1970-01-01 was a Thursday.
        WEEKDAYS[(self.day_number() + 4).rem_euclid(7) as usize]
    }

    fn day_label(self, now: Self) -> String {
        match now.day_number() - self.day_number() {
            0 => "Hoje".into(),
            1 => "Ontem".into(),
            2..=6 => self.weekday().into(),
            _ => {
                let month = MONTHS[(self.month.clamp(1, 12) - 1) as usize];
                if self.year == now.year {
                    format!("{} de {month}", self.day)
                } else {
                    format!("{} de {month} de {}", self.day, self.year)
                }
            }
        }
    }

    /// "21:40"
    pub fn time(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// "Hoje, 21:40"
    pub fn full(self, now: Self) -> String {
        format!("{}, {}", self.day_label(now), self.time())
    }

    /// "Hoje 21:40", for the supporting line in the list.
    pub fn short(self, now: Self) -> String {
        self.full(now).replace(',', "")
    }
}

/// Names a day in the list of backups. `None` when the date of the copy is not known.
pub fn day_title(day: Option<Moment>, now: Moment) -> String {
    day.map_or_else(|| "Sem data".into(), |day| day.day_label(now))
}

/// "Lido hoje, 21:40"
pub fn read_label(taken_at: Moment, now: Moment) -> String {
    format!("Lido {}", taken_at.full(now).to_lowercase())
}

pub fn integer(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut output = String::from(if n < 0 { "-" } else { "" });
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            output.push('.');
        }
        output.push(c);
    }
    output
}

/// In units of a thousand, as Android shows sizes.
pub fn size(bytes: u64) -> String {
    const KB: u64 = 1_000;
    const TENTH_OF_MB: u64 = 100_000;
    if bytes < KB {
        return format!("{bytes} B");
    }
    if bytes < TENTH_OF_MB {
        return format!("{} KB", bytes / KB);
    }
    let tenths = (bytes + TENTH_OF_MB / 2) / TENTH_OF_MB;
    format!(
        "{},{} MB",
        integer(i64::try_from(tenths / 10).unwrap_or(i64::MAX)),
        tenths % 10
    )
}

pub fn duration(ms: u64) -> String {
    let minutes = ms / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "menos de 1 min".into(),
        (0, m) => format!("{m} min"),
        (h, m) => format!(
            "{} h {m:02} min",
            integer(i64::try_from(h).unwrap_or(i64::MAX))
        ),
    }
}

pub fn saves(n: usize) -> String {
    if n == 1 {
        "1 save".into()
    } else {
        format!("{n} saves")
    }
}

pub fn backups(n: usize) -> String {
    if n == 1 {
        "1 backup".into()
    } else {
        format!("{n} backups")
    }
}

pub fn close_label(game: Game) -> String {
    format!("Fechar o {}", game.name())
}

fn season_day(day: u32, season: Season) -> String {
    let season = match season {
        Season::Spring => "da primavera",
        Season::Summer => "do verão",
        Season::Fall => "do outono",
        Season::Winter => "do inverno",
    };
    format!("{day} {season}")
}

pub fn kind_label(kind: SaveKind) -> &'static str {
    match kind {
        SaveKind::Farm => "fazenda",
        SaveKind::Character => "personagem",
        SaveKind::World => "mundo",
        SaveKind::Region => "região",
        SaveKind::Plain => "save",
    }
}

/// "2 cidades, 1.204 habitantes".
fn cities(cities: &BTreeMap<String, City>) -> String {
    let count = match cities.len() {
        0 => return "Nenhuma cidade jogada".into(),
        1 => "1 cidade".into(),
        n => format!("{n} cidades"),
    };
    format!("{count}, {}", inhabitants(population(cities)))
}

fn population(cities: &BTreeMap<String, City>) -> u64 {
    let each = cities.values().map(|city| city.inhabitants);
    each.fold(0, u64::saturating_add)
}

fn inhabitants(count: u64) -> String {
    match count {
        1 => "1 habitante".into(),
        n => format!(
            "{} habitantes",
            integer(i64::try_from(n).unwrap_or(i64::MAX))
        ),
    }
}

/// How far a save is, in a few words. With the version on the other phone, says only as
/// much as it takes to tell them apart.
pub fn progress(details: &Details, other: Option<&Details>) -> Option<String> {
    match details {
        Details::Farm {
            season, day, year, ..
        } => {
            let (other_season, other_year) = match other {
                Some(Details::Farm { season, year, .. }) => (season, year),
                _ => (season, year),
            };
            Some(if year != other_year {
                format!("Ano {year}, dia {}", season_day(*day, *season))
            } else if season != other_season {
                format!("Dia {}", season_day(*day, *season))
            } else {
                format!("Dia {day}")
            })
        }
        Details::Character { played_ms, .. } => Some(duration(*played_ms)),
        Details::World { times_saved: 0, .. } => None,
        Details::World { times_saved: 1, .. } => Some("Salvo 1 vez".into()),
        Details::World { times_saved, .. } => {
            Some(format!("Salvo {} vezes", integer((*times_saved).into())))
        }
        Details::Region { cities: own, .. } => {
            let text = cities(own);
            match other {
                Some(Details::Region { cities: other, .. })
                    if !own.is_empty() && text == cities(other) =>
                {
                    let times = own.values().map(|city| city.times_saved);
                    let times = times.fold(0, u64::saturating_add);
                    let times = i64::try_from(times).unwrap_or(i64::MAX);
                    Some(format!("Cidades salvas {} vezes", integer(times)))
                }
                _ => Some(text),
            }
        }
    }
}

/// What goes under the name in the list when there is no warning.
pub fn support(save: &Save, saved: Moment, now: Moment) -> String {
    match save.details {
        Some(Details::Farm { day, season, .. }) => {
            format!("Dia {}", season_day(day, season))
        }
        Some(Details::Character { .. } | Details::World { .. } | Details::Region { .. }) | None => {
            if save.saved_at == 0 {
                "Sem data".into()
            } else {
                saved.short(now)
            }
        }
    }
}

/// The warning in a few words, and the explanation with the next step.
pub fn warning(warning: Warning) -> (&'static str, &'static str) {
    match warning {
        Warning::UnknownFormat => (
            "Versão não reconhecida",
            "O jogo gravou este save em um formato que o Heimdall ainda não conhece. Uma atualização do Heimdall pode resolver.",
        ),
        Warning::Incomplete => (
            "Arquivo incompleto",
            "Falta uma parte deste save. Abra o jogo, salve de novo e toque em Atualizar.",
        ),
        Warning::Unreadable => (
            "Não abriu",
            "O Android não deixou ler este arquivo. Feche o jogo e toque em Atualizar.",
        ),
    }
}

/// Rows of the details sheet. The world seed is left out on purpose.
pub fn facts(save: &Save, saved: Moment, now: Moment) -> Vec<(&'static str, String)> {
    // Without a modification date, 1970 would be a lie.
    let saved = (save.saved_at > 0).then(|| ("Salvo", saved.full(now)));
    match &save.details {
        Some(Details::Farm {
            season,
            day,
            year,
            gold,
            played_ms,
            ..
        }) => [
            ("Dia", season_day(*day, *season)),
            ("Ano", year.to_string()),
            ("Ouro", integer(*gold)),
            ("Tempo jogado", duration(*played_ms)),
        ]
        .into_iter()
        .chain(saved)
        .collect(),
        Some(Details::Character { played_ms, .. }) => saved
            .into_iter()
            .chain([("Tempo jogado", duration(*played_ms))])
            .collect(),
        Some(Details::World { times_saved, .. }) => saved
            .into_iter()
            .chain([("Vezes salvo", integer((*times_saved).into()))])
            .collect(),
        Some(Details::Region { cities, .. }) => {
            let first = cities
                .values()
                .max_by_key(|city| (city.inhabitants, city.times_saved));
            let first = first.map(|city| {
                let text = format!("{}, {}", city.name, inhabitants(city.inhabitants));
                ("Cidade mais avançada", text)
            });
            let count = i64::try_from(cities.len()).unwrap_or(i64::MAX);
            let people = i64::try_from(population(cities)).unwrap_or(i64::MAX);
            saved
                .into_iter()
                .chain([
                    ("Cidades jogadas", integer(count)),
                    ("Habitantes", integer(people)),
                ])
                .chain(first)
                .collect()
        }
        None => saved.into_iter().collect(),
    }
}

/// An unreadable save reports zero bytes, which means unknown.
fn with_size(label: String, bytes: u64) -> String {
    if bytes == 0 {
        label
    } else {
        format!("{label}, {}", size(bytes))
    }
}

/// The sentence at the bottom of the details sheet.
pub fn description(save: &Save) -> String {
    match &save.details {
        Some(Details::Farm { farmer, .. }) => with_size(format!("Fazendeiro {farmer}"), save.size),
        Some(Details::Character { difficulty, .. }) => {
            let difficulty = match difficulty {
                Some(Difficulty::Classic) => "clássico",
                Some(Difficulty::Mediumcore) => "mediano",
                Some(Difficulty::Hardcore) => "difícil",
                Some(Difficulty::Journey) => "jornada",
                None => "dificuldade não reconhecida",
            };
            format!("Personagem do Terraria, {difficulty}")
        }
        Some(Details::World {
            width,
            height,
            mode,
            ..
        }) => {
            let mode = match mode {
                Some(WorldMode::Classic) => "clássico",
                Some(WorldMode::Expert) => "especialista",
                Some(WorldMode::Master) => "mestre",
                Some(WorldMode::Journey) => "jornada",
                None => "modo não reconhecido",
            };
            format!("Mundo do Terraria, {mode}, {width} × {height} blocos")
        }
        Some(Details::Region { .. }) => with_size("Região do TheoTown".into(), save.size),
        None => match save.kind {
            SaveKind::Farm => with_size("Fazenda do Stardew Valley".into(), save.size),
            SaveKind::Character => "Personagem do Terraria".into(),
            SaveKind::World => "Mundo do Terraria".into(),
            SaveKind::Region => with_size("Região do TheoTown".into(), save.size),
            SaveKind::Plain => with_size(format!("Save de {}", save.game.name()), save.size),
        },
    }
}

fn farm_date(details: Option<&Details>) -> Option<String> {
    match details {
        Some(Details::Farm {
            season, day, year, ..
        }) => Some(format!("dia {}, ano {year}", season_day(*day, *season))),
        _ => None,
    }
}

/// How far the save was when it was copied, which tells its backups apart.
pub fn backup_progress(save: &Save) -> String {
    if let Some(date) = farm_date(save.details.as_ref()) {
        return date.replacen('d', "D", 1);
    }
    match &save.details {
        Some(Details::Character { played_ms, .. }) => format!("{} de jogo", duration(*played_ms)),
        Some(Details::World { times_saved: 1, .. }) => "Salvo 1 vez".into(),
        Some(Details::World { times_saved, .. }) => {
            format!("Salvo {} vezes", integer((*times_saved).into()))
        }
        Some(Details::Region { cities: own, .. }) => cities(own),
        Some(Details::Farm { .. }) | None if save.size == 0 => "Sem detalhes".into(),
        Some(Details::Farm { .. }) | None => size(save.size),
    }
}

/// The version on the phone that a restore would replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Current {
    Present,
    Gone,
    /// The saves could not be read, so a promise would be a guess.
    Unknown,
}

/// What a warning means for who is about to restore the copy.
fn backup_warning(warning: Warning) -> &'static str {
    match warning {
        Warning::Incomplete => "Falta uma parte deste backup, e o jogo pode não abrir o save.",
        Warning::UnknownFormat | Warning::Unreadable => {
            "O Heimdall não conseguiu ler este backup e não sabe se o jogo abre o save."
        }
    }
}

/// What the confirmation dialog says before restoring.
pub fn restore_question(backup: &Backup, created: Moment, now: Moment, current: Current) -> String {
    let destination = match farm_date(backup.save.details.as_ref()) {
        Some(date) => format!("o {date}"),
        None if backup.created_at == 0 => "este backup".into(),
        None => format!("o backup de {}", created.full(now).to_lowercase()),
    };
    let consequence = match current {
        Current::Present => "A versão atual vira backup.",
        Current::Gone => "Este save não está mais no celular, então nada é substituído.",
        Current::Unknown => "Se houver uma versão atual, ela vira backup.",
    };
    let game = backup.save.game.name();
    let warning = backup.save.warning.map_or(String::new(), |warning| {
        format!(" {}", backup_warning(warning))
    });
    format!("Volta para {destination}.{warning} {consequence} Deixe o {game} fechado.")
}

#[cfg(test)]
mod tests {
    use heimdall_types::Game;

    use super::*;

    fn moment(year: i32, month: u32, day: u32) -> Moment {
        Moment {
            year,
            month,
            day,
            hour: 9,
            minute: 5,
        }
    }

    /// A Saturday.
    const NOW: Moment = Moment {
        year: 2026,
        month: 12,
        day: 26,
        hour: 21,
        minute: 47,
    };

    fn save(kind: SaveKind, details: Option<Details>) -> Save {
        Save {
            id: "a".into(),
            game: Game::Terraria,
            kind,
            name: "Vale Torto".into(),
            saved_at: 1,
            size: 3_400_000,
            details,
            warning: None,
        }
    }

    #[test]
    fn recent_days_become_words() {
        for (day, text) in [
            (26, "Hoje, 09:05"),
            (25, "Ontem, 09:05"),
            (22, "Terça, 09:05"),
            (20, "Domingo, 09:05"),
            (19, "19 de dezembro, 09:05"),
        ] {
            assert_eq!(moment(2026, 12, day).full(NOW), text);
        }
    }

    #[test]
    fn turn_of_the_year_counts_calendar_days() {
        assert_eq!(
            moment(2026, 12, 31).full(moment(2027, 1, 1)),
            "Ontem, 09:05"
        );
        assert_eq!(moment(2024, 2, 29).full(moment(2024, 3, 1)), "Ontem, 09:05");
    }

    #[test]
    fn other_years_and_future_dates_are_spelled_out() {
        assert_eq!(moment(2025, 3, 1).full(NOW), "1 de março de 2025, 09:05");
        assert_eq!(moment(2026, 12, 27).full(NOW), "27 de dezembro, 09:05");
    }

    #[test]
    fn short_form_has_no_comma() {
        assert_eq!(moment(2026, 12, 26).short(NOW), "Hoje 09:05");
        assert_eq!(read_label(moment(2026, 12, 26), NOW), "Lido hoje, 09:05");
    }

    #[test]
    fn integer_groups_thousands() {
        for (n, text) in [
            (0, "0"),
            (999, "999"),
            (48_210, "48.210"),
            (1_000_000, "1.000.000"),
            (-1_500, "-1.500"),
        ] {
            assert_eq!(integer(n), text);
        }
    }

    #[test]
    fn size_picks_the_unit() {
        for (bytes, text) in [
            (0, "0 B"),
            (999, "999 B"),
            (99_999, "99 KB"),
            (100_000, "0,1 MB"),
            (3_449_999, "3,4 MB"),
            (12_960_000, "13,0 MB"),
        ] {
            assert_eq!(size(bytes), text);
        }
    }

    #[test]
    fn duration_uses_hours_and_minutes() {
        for (minutes, text) in [
            (0, "menos de 1 min"),
            (59, "59 min"),
            (60, "1 h 00 min"),
            (1_805, "30 h 05 min"),
        ] {
            assert_eq!(duration(minutes * 60_000), text);
        }
    }

    #[test]
    fn farm_shows_the_season_day() {
        let s = save(
            SaveKind::Farm,
            Some(Details::Farm {
                farmer: "Téo".into(),
                season: Season::Spring,
                day: 4,
                year: 1,
                gold: 500,
                played_ms: 0,
            }),
        );
        assert_eq!(support(&s, NOW, NOW), "Dia 4 da primavera");
        assert_eq!(description(&s), "Fazendeiro Téo, 3,4 MB");
        assert_eq!(facts(&s, NOW, NOW).len(), 5);
    }

    #[test]
    fn progress_tells_two_farms_apart() {
        let farm = |day, season, year| Details::Farm {
            farmer: "Téo".into(),
            season,
            day,
            year,
            gold: 1,
            played_ms: 1,
        };
        let summer = farm(12, Season::Summer, 2);
        for (other, text) in [
            (None, "Dia 12"),
            (Some(farm(14, Season::Summer, 2)), "Dia 12"),
            (Some(farm(12, Season::Fall, 2)), "Dia 12 do verão"),
            (Some(farm(12, Season::Summer, 1)), "Ano 2, dia 12 do verão"),
        ] {
            assert_eq!(progress(&summer, other.as_ref()).unwrap(), text);
        }
        let world = world(1_208).details.unwrap();
        assert_eq!(progress(&world, None).unwrap(), "Salvo 1.208 vezes");
    }

    #[test]
    fn world_seed_is_never_shown() {
        let s = save(
            SaveKind::World,
            Some(Details::World {
                seed: "secret".into(),
                width: 6400,
                height: 1800,
                mode: None,
                times_saved: 214,
            }),
        );
        let everything = format!("{:?} {}", facts(&s, NOW, NOW), description(&s));
        assert!(!everything.contains("secret"));
        assert_eq!(
            description(&s),
            "Mundo do Terraria, modo não reconhecido, 6400 × 1800 blocos"
        );
    }

    fn backup(created_at: u64, save: Save) -> Backup {
        Backup {
            id: "b".into(),
            created_at,
            save,
        }
    }

    fn farm() -> Save {
        save(
            SaveKind::Farm,
            Some(Details::Farm {
                farmer: "Téo".into(),
                season: Season::Fall,
                day: 8,
                year: 2,
                gold: 1,
                played_ms: 1,
            }),
        )
    }

    fn world(times_saved: u32) -> Save {
        save(
            SaveKind::World,
            Some(Details::World {
                seed: "secret".into(),
                width: 1,
                height: 1,
                mode: None,
                times_saved,
            }),
        )
    }

    #[test]
    fn backup_progress_tells_versions_apart() {
        let character = save(
            SaveKind::Character,
            Some(Details::Character {
                difficulty: None,
                played_ms: 2_430 * 60_000,
            }),
        );
        let without_size = Save {
            size: 0,
            ..save(SaveKind::World, None)
        };
        for (save, progress) in [
            (farm(), "Dia 8 do outono, ano 2"),
            (character, "40 h 30 min de jogo"),
            (world(1), "Salvo 1 vez"),
            (world(1_208), "Salvo 1.208 vezes"),
            (save(SaveKind::World, None), "3,4 MB"),
            (without_size, "Sem detalhes"),
        ] {
            assert_eq!(backup_progress(&save), progress);
        }
    }

    #[test]
    fn restore_question_promises_only_what_is_known() {
        let created = moment(2026, 12, 22);
        for (backup, current, text) in [
            (
                backup(1, farm()),
                Current::Present,
                "Volta para o dia 8 do outono, ano 2. A versão atual vira backup. Deixe o Terraria fechado.",
            ),
            (
                backup(1, world(2)),
                Current::Gone,
                "Volta para o backup de terça, 09:05. Este save não está mais no celular, então nada é substituído. Deixe o Terraria fechado.",
            ),
            (
                backup(0, world(2)),
                Current::Unknown,
                "Volta para este backup. Se houver uma versão atual, ela vira backup. Deixe o Terraria fechado.",
            ),
        ] {
            assert_eq!(restore_question(&backup, created, NOW, current), text);
        }
    }

    #[test]
    fn restore_question_warns_about_a_damaged_backup() {
        let created = moment(2026, 12, 22);
        for (warning, text) in [
            (Warning::Incomplete, "Falta uma parte deste backup"),
            (
                Warning::UnknownFormat,
                "O Heimdall não conseguiu ler este backup",
            ),
            (
                Warning::Unreadable,
                "O Heimdall não conseguiu ler este backup",
            ),
        ] {
            let damaged = Save {
                warning: Some(warning),
                ..farm()
            };
            let question = restore_question(&backup(1, damaged), created, NOW, Current::Present);
            assert!(question.contains(text), "{question}");
            assert!(question.contains("A versão atual vira backup."));
        }
    }

    #[test]
    fn a_save_of_a_game_without_a_reader_has_a_date_and_a_size() {
        let s = Save {
            game: Game::Invented,
            ..save(SaveKind::Plain, None)
        };
        assert_eq!(
            description(&s),
            format!("Save de Tiny Town, {}", size(s.size))
        );
        assert_eq!(facts(&s, NOW, NOW).len(), 1);
        assert_eq!(support(&s, NOW, NOW), NOW.short(NOW));
        assert_eq!(backup_progress(&s), size(s.size));
    }

    #[test]
    fn a_region_says_how_many_cities_and_which_is_ahead() {
        let city = |name: &str, inhabitants| City {
            id: name.into(),
            name: name.into(),
            inhabitants,
            times_saved: 20,
            played: 180,
        };
        let details = |cities: &[City]| Details::Region {
            region: "x".into(),
            cities: cities.iter().map(|c| (c.name.clone(), c.clone())).collect(),
        };
        let s = Save {
            game: Game::Theotown,
            ..save(
                SaveKind::Region,
                Some(details(&[city("Porto", 1204), city("Vila", 30)])),
            )
        };
        assert_eq!(description(&s), "Região do TheoTown, 3,4 MB");
        assert_eq!(
            facts(&s, NOW, NOW)[1..],
            [
                ("Cidades jogadas", "2".to_owned()),
                ("Habitantes", "1.234".to_owned()),
                ("Cidade mais avançada", "Porto, 1.204 habitantes".to_owned()),
            ]
        );
        assert_eq!(backup_progress(&s), "2 cidades, 1.234 habitantes");
        let own = s.details.as_ref().unwrap();
        let shown = |other: &Details| progress(own, Some(other));
        assert_eq!(
            shown(&details(&[])).as_deref(),
            Some("2 cidades, 1.234 habitantes")
        );
        assert_eq!(shown(own).as_deref(), Some("Cidades salvas 40 vezes"));
        let one = details(&[city("Vila", 1)]);
        assert_eq!(
            progress(&one, None).as_deref(),
            Some("1 cidade, 1 habitante")
        );
        let none = details(&[]);
        assert_eq!(
            progress(&none, None).as_deref(),
            Some("Nenhuma cidade jogada")
        );
    }

    #[test]
    fn missing_details_and_date_add_no_facts() {
        let s = Save {
            saved_at: 0,
            ..save(SaveKind::Character, None)
        };
        assert!(facts(&s, NOW, NOW).is_empty());
        assert_eq!(support(&s, NOW, NOW), "Sem data");
        assert_eq!(description(&s), "Personagem do Terraria");
        let farm = Save {
            size: 0,
            ..save(SaveKind::Farm, None)
        };
        assert_eq!(description(&farm), "Fazenda do Stardew Valley");
    }
}
