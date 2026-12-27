//! What the tile, the widget and the notifications say when the interface may not be
//! running: the copy under way and its result, in the same words as the panel, which are
//! in `heimdall-view/src/outlook.rs`.

use std::time::{SystemTime, UNIX_EPOCH};

use heimdall_types::{
    Choice, CopyGlance, Direction, Glance, GlanceTone, Outcome, Plan, Report, Save, SaveKind,
    Verdict,
};

const VERIFY: &str = "Verificar de novo";
const RETRY: &str = "Tentar de novo";
const CHECK_BEFORE_PLAYING: &str = "Verifique de novo antes de abrir os jogos.";

/// The event of a copy, on either phone.
#[derive(Clone, Copy, Debug)]
pub struct Step<'a> {
    pub save_id: &'a str,
    pub name: &'a str,
    pub direction: Direction,
    pub done: u64,
    pub total: u64,
}

#[derive(Debug)]
struct Item {
    save_id: String,
    name: String,
    size: u64,
    replaces: bool,
}

/// What this phone set out to copy, in order.
#[derive(Debug, Default)]
pub struct Queue {
    items: Vec<Item>,
    blocked: usize,
    /// Saves whose turn came, the current one last.
    seen: Vec<String>,
}

impl Queue {
    pub fn new(plan: &Plan, choices: &[Choice]) -> Self {
        let mut queue = Self::default();
        for comparison in &plan.comparisons {
            let direction = match comparison.verdict {
                Verdict::Go(direction) => direction,
                Verdict::Ask(_) => {
                    let mut choices = choices.iter();
                    match choices.find(|choice| choice.save_id == comparison.save_id) {
                        Some(choice) => choice.direction,
                        None => continue,
                    }
                }
                Verdict::Same => continue,
                Verdict::Blocked(_) => {
                    queue.blocked += 1;
                    continue;
                }
            };
            let (from, to) = match direction {
                Direction::Send => (&comparison.here, &comparison.there),
                Direction::Receive => (&comparison.there, &comparison.here),
            };
            let Some(any) = comparison.here.as_ref().or(comparison.there.as_ref()) else {
                continue;
            };
            queue.items.push(Item {
                save_id: comparison.save_id.clone(),
                name: spoken_name(plan, any),
                size: from.as_ref().map_or(0, |save| save.size),
                replaces: to.is_some(),
            });
        }
        queue
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn position(&self, turn: usize) -> Option<String> {
        let count = self.items.len();
        Some(format!("{} de {count}", turn.clamp(1, count)))
    }

    /// Before the first save goes.
    pub fn preparing(&self) -> CopyGlance {
        CopyGlance {
            title: "Preparando os saves".into(),
            position: self.position(1),
            sizes: self.items.iter().map(|item| item.size).collect(),
            done: 0,
            save_id: None,
        }
    }

    pub fn advance(&mut self, step: Step) -> CopyGlance {
        if !self.seen.iter().any(|id| id == step.save_id) {
            self.seen.push(step.save_id.into());
        }
        let Some(index) = self.items.iter().position(|it| it.save_id == step.save_id) else {
            return serving(step);
        };
        // The comparison only had the size on the disk of the game.
        self.items[index].size = step.total;
        let before: u64 = self.items[..index].iter().map(|item| item.size).sum();
        CopyGlance {
            title: copying(step.direction, &self.items[index].name),
            position: self.position(self.seen.len()),
            sizes: self.items.iter().map(|item| item.size).collect(),
            done: before + step.done.min(step.total),
            save_id: Some(step.save_id.into()),
        }
    }

    /// How each save ended. Without a report, or with a failure, that is not known.
    pub fn outcomes(&self, report: Option<&Report>) -> Vec<Outcome> {
        let copied = |id: &str| {
            let mut copied = report?.copied.iter();
            copied.find(|copied| copied.save_id == id && copied.failure.is_none())
        };
        let outcome = |item: &Item| Outcome {
            save_id: item.save_id.clone(),
            arrived: copied(&item.save_id).map(|copied| copied.direction),
        };
        self.items.iter().map(outcome).collect()
    }

    /// `None` when nothing was to be copied.
    pub fn finished(&self, report: &Report) -> Option<Glance> {
        let count = self.items.len();
        if count == 0 {
            return None;
        }
        let results = self.items.iter().map(|item| {
            let mut copied = report.copied.iter();
            (item, copied.find(|copied| copied.save_id == item.save_id))
        });
        let mut failures = Vec::new();
        let mut missing = 0;
        for (item, copied) in results {
            match copied {
                Some(copied) => failures.extend(copied.failure.as_ref().map(|why| (item, why))),
                None => missing += 1,
            }
        }
        let arrived = count - failures.len() - missing;

        if let Some((item, why)) = failures.first() {
            let title = match failures.len() {
                1 => format!("Problema ao copiar {}", item.name),
                n => format!("Problema ao copiar {}", saves(n)),
            };
            let why = if failures.iter().all(|(_, other)| other == why) {
                (*why).clone()
            } else {
                "Abra o app e toque em cada um para ver o motivo.".into()
            };
            let others = match arrived {
                0 => None,
                _ if missing > 0 => None,
                1 => Some("O outro chegou.".into()),
                n => Some(format!("Os outros {n} chegaram.")),
            };
            return Some(Glance {
                support: sentences([Some(why), others]),
                action: Some(RETRY.into()),
                ..glance(GlanceTone::Failure, title, "Cópia com problema")
            });
        }
        if missing > 0 {
            let title = format!("Falta o resultado de {}", saves(missing));
            return Some(Glance {
                support: Some(CHECK_BEFORE_PLAYING.into()),
                ..glance(GlanceTone::Attention, title, "Falta o resultado")
            });
        }
        let (title, short) = if report.others_same {
            ("Tudo igual nos dois".into(), "Tudo igual".into())
        } else {
            let short = match count {
                1 => "1 sincronizado".into(),
                n => format!("{n} sincronizados"),
            };
            (synced(count), short)
        };
        let replaced = self.items.iter().any(|item| item.replaces);
        Some(Glance {
            support: sentences([
                replaced.then(|| "As versões antigas estão nos backups.".into()),
                left_out(self.blocked),
            ]),
            ..glance(GlanceTone::Quiet, title, short)
        })
    }
}

/// The phone that only answers knows one save at a time.
pub fn serving(step: Step) -> CopyGlance {
    CopyGlance {
        title: copying(step.direction, step.name),
        position: None,
        sizes: vec![step.total],
        done: step.done.min(step.total),
        save_id: Some(step.save_id.into()),
    }
}

/// It never hears how the other phone ended it.
pub fn served() -> Glance {
    Glance {
        support: Some("Verifique de novo para ver como os saves ficaram.".into()),
        ..glance(GlanceTone::Quiet, "Cópia encerrada", "Cópia encerrada")
    }
}

/// The connection only fails as a whole before the first save.
pub fn not_started(reason: &str, has_served: bool) -> Glance {
    // The other phone may have copied some while this one waited.
    let nothing = (!has_served).then(|| "Nenhum save foi copiado.".into());
    Glance {
        support: sentences([Some(reason.into()), nothing]),
        ..glance(
            GlanceTone::Failure,
            "A sincronização não começou",
            "Não começou",
        )
    }
}

/// It ended without a report.
pub fn unknown() -> Glance {
    Glance {
        support: Some(format!(
            "Não dá para saber quais saves mudaram. {CHECK_BEFORE_PLAYING}"
        )),
        ..glance(
            GlanceTone::Attention,
            "Sem resposta da sincronização",
            "Sem resultado",
        )
    }
}

fn glance(tone: GlanceTone, title: impl Into<String>, short: impl Into<String>) -> Glance {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    Glance {
        tone,
        title: title.into(),
        support: None,
        action: Some(VERIFY.into()),
        short: short.into(),
        is_question: false,
        // Before 1970 the clock is wrong, and an old date is the honest answer.
        seen_at: now.map_or(0, |now| now.as_millis() as u64),
        ..Glance::default()
    }
}

fn copying(direction: Direction, name: &str) -> String {
    match direction {
        Direction::Send => format!("Enviando {name}"),
        Direction::Receive => format!("Recebendo {name}"),
    }
}

/// "Ravena", or "personagem Ravena" when another save has the same name.
fn spoken_name(plan: &Plan, save: &Save) -> String {
    let is_repeated = plan
        .comparisons
        .iter()
        .filter(|comparison| comparison.save_id != save.id)
        .filter_map(|comparison| comparison.here.as_ref().or(comparison.there.as_ref()))
        .any(|other| other.name == save.name);
    if !is_repeated {
        return save.name.clone();
    }
    let kind = match save.kind {
        SaveKind::Farm => "fazenda",
        SaveKind::Character => "personagem",
        SaveKind::World => "mundo",
        SaveKind::Region => "região",
        SaveKind::Plain => "save",
    };
    format!("{kind} {}", save.name)
}

fn saves(count: usize) -> String {
    match count {
        1 => "1 save".into(),
        n => format!("{n} saves"),
    }
}

fn synced(count: usize) -> String {
    match count {
        1 => "1 save sincronizado".into(),
        n => format!("{n} saves sincronizados"),
    }
}

fn left_out(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 save fica de fora.".into()),
        n => Some(format!("{n} saves ficam de fora.")),
    }
}

fn sentences(parts: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

#[cfg(test)]
pub mod tests {
    use heimdall_types::{Comparison, Conflict, Copied, Game, Obstacle, Peer};

    use super::*;

    fn save(id: &str, name: &str, kind: SaveKind, size: u64) -> Save {
        Save {
            id: id.into(),
            game: Game::Terraria,
            kind,
            name: name.into(),
            saved_at: 0,
            size,
            details: None,
            warning: None,
        }
    }

    fn comparison(id: &str, verdict: Verdict) -> Comparison {
        let save = save(id, id, SaveKind::World, 10);
        Comparison {
            save_id: id.into(),
            here: Some(save.clone()),
            there: Some(save),
            verdict,
        }
    }

    fn plan(comparisons: Vec<Comparison>) -> Plan {
        Plan {
            id: "plan".into(),
            peer: Peer {
                id: "peer".into(),
                name: "Moto".into(),
            },
            comparisons,
            unread_there: vec![],
        }
    }

    /// `a` goes, `b` comes.
    pub fn two_saves() -> Queue {
        let plan = plan(vec![
            comparison("a", Verdict::Go(Direction::Send)),
            comparison("b", Verdict::Go(Direction::Receive)),
        ]);
        Queue::new(&plan, &[])
    }

    fn step(save_id: &str, done: u64, total: u64) -> Step<'_> {
        Step {
            save_id,
            name: save_id,
            direction: Direction::Send,
            done,
            total,
        }
    }

    fn report(results: &[(&str, Option<&str>)], others_same: bool) -> Report {
        let copied = results.iter().map(|(id, failure)| Copied {
            save_id: (*id).into(),
            direction: Direction::Send,
            failure: failure.map(Into::into),
            replaced: None,
        });
        Report {
            copied: copied.collect(),
            others_same,
            open_here: None,
        }
    }

    #[test]
    fn the_queue_has_what_goes_and_what_was_chosen() {
        let ask = Verdict::Ask(Conflict::BothChanged);
        let plan = plan(vec![
            comparison("same", Verdict::Same),
            comparison("goes", Verdict::Go(Direction::Send)),
            comparison("chosen", ask),
            comparison("left", ask),
            comparison("blocked", Verdict::Blocked(Obstacle::NoFolderThere)),
        ]);
        let choice = Choice {
            save_id: "chosen".into(),
            direction: Direction::Receive,
        };
        let queue = Queue::new(&plan, &[choice]);
        let ids: Vec<_> = queue.items.iter().map(|it| it.save_id.as_str()).collect();
        assert_eq!(ids, ["goes", "chosen"]);
        assert_eq!(queue.blocked, 1);
        assert!(!queue.is_empty());
    }

    #[test]
    fn the_progress_adds_up_over_the_whole_queue() {
        let mut queue = two_saves();
        assert_eq!(queue.preparing().position.as_deref(), Some("1 de 2"));

        let first = queue.advance(step("a", 6, 12));
        assert_eq!((first.sizes, first.done), (vec![12, 10], 6));
        assert_eq!(first.title, "Enviando a");

        let second = queue.advance(step("b", 3, 10));
        assert_eq!(second.position.as_deref(), Some("2 de 2"));
        assert_eq!(second.done, 15);
    }

    #[test]
    fn a_repeated_name_comes_with_the_kind() {
        let mut character = comparison("c", Verdict::Go(Direction::Send));
        character.here = Some(save("c", "Ravena", SaveKind::Character, 1));
        let mut world = comparison("w", Verdict::Same);
        world.here = Some(save("w", "Ravena", SaveKind::World, 1));
        let mut queue = Queue::new(&plan(vec![character, world]), &[]);
        let copy = queue.advance(step("c", 0, 1));
        assert_eq!(copy.title, "Enviando personagem Ravena");
    }

    #[test]
    fn everything_equal_is_only_said_when_the_rest_was_checked() {
        let queue = two_saves();
        let arrived = [("a", None), ("b", None)];
        let all = queue.finished(&report(&arrived, true)).unwrap();
        assert_eq!(all.title, "Tudo igual nos dois");
        assert!(all.seen_at > 0);
        let some = queue.finished(&report(&arrived, false)).unwrap();
        assert_eq!(some.title, "2 saves sincronizados");
        assert_eq!(some.tone, GlanceTone::Quiet);
    }

    #[test]
    fn a_failure_wins_over_what_arrived() {
        let results = [("a", None), ("b", Some("A conexão caiu."))];
        let glance = two_saves().finished(&report(&results, true)).unwrap();
        assert_eq!(glance.tone, GlanceTone::Failure);
        assert_eq!(glance.title, "Problema ao copiar b");
        let support = glance.support.as_deref();
        assert_eq!(support, Some("A conexão caiu. O outro chegou."));
    }

    #[test]
    fn only_a_copy_that_was_checked_is_known_to_have_arrived() {
        let arrived = |report: Option<&Report>| -> Vec<_> {
            let outcomes = two_saves().outcomes(report);
            outcomes
                .into_iter()
                .map(|outcome| outcome.arrived)
                .collect()
        };
        let results = [("a", None), ("b", Some("A conexão caiu."))];
        assert_eq!(
            arrived(Some(&report(&results, true))),
            [Some(Direction::Send), None]
        );
        assert_eq!(arrived(Some(&report(&[], true))), [None, None]);
        assert_eq!(arrived(None), [None, None]);
    }

    #[test]
    fn different_reasons_are_left_for_the_app() {
        let results = [("a", Some("Um motivo.")), ("b", Some("Outro."))];
        let glance = two_saves().finished(&report(&results, false)).unwrap();
        assert_eq!(glance.title, "Problema ao copiar 2 saves");
        assert!(!glance.support.unwrap().contains("Um motivo."));
    }

    #[test]
    fn a_missing_result_is_never_a_success() {
        let glance = two_saves().finished(&report(&[("a", None)], true));
        let glance = glance.unwrap();
        assert_eq!(glance.tone, GlanceTone::Attention);
        assert_eq!(glance.title, "Falta o resultado de 1 save");
    }

    #[test]
    fn nothing_to_copy_has_no_result() {
        assert_eq!(Queue::default().finished(&Report::default()), None);
    }
}
