//! Decides what the screen says about the other phone: the panel, each save's badge and its sheet.

use std::collections::BTreeMap;

use heimdall_types::{
    Comparison, Conflict, Copied, Details, Direction, Game, Obstacle, Plan, Report, Save, SaveKind,
    Verdict,
};

use crate::icons::Icon;
use crate::panel::{Panel, PanelAction, Progress, Shape, Tone};
use crate::text;

const NAMELESS: &str = "outro celular";
const ALL_SAME: &str = "Tudo igual";
const SEE_EACH_REASON: &str = "Toque em cada save com problema para ver o motivo.";
const CHECK_BEFORE_PLAYING: &str = "Verifique de novo antes de abrir os jogos.";

pub type Queue = Vec<(String, Direction)>;

/// Where this phone and the other one stand.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    /// Nothing compared since the app opened or since the saves stopped being readable.
    #[default]
    Resting,
    Searching,
    NotCompared {
        reason: String,
        /// The other phone was reached, so it is not the connection that is missing.
        reached: bool,
    },
    Planned(Plan),
    Syncing {
        plan: Plan,
        queue: Queue,
    },
    Finished {
        plan: Plan,
        queue: Queue,
        report: Report,
    },
    /// It ended without a report.
    Stopped {
        plan: Plan,
        queue: Queue,
        /// Why it did not even begin to copy. `None` when nothing understandable came
        /// back, so any save of the queue may have been copied.
        reason: Option<String>,
    },
    /// A copy without a plan here: the other phone started it, or this screen was recreated.
    Serving,
    /// That copy is over, and this screen does not know how it went.
    Served,
}

/// The answer to a question of the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Copy(Direction),
    Leave,
}

/// The copy under way, from the events of the connection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Copying {
    /// Saves whose turn is over. Only the report tells how they ended.
    pub passed: Vec<String>,
    pub current: Option<CopyStep>,
    /// What the other phone copies while the sync of this one waits for its turn.
    pub theirs: Option<CopyStep>,
    /// The other phone copied something during the sync of this one.
    pub has_served: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CopyStep {
    pub save_id: String,
    pub name: String,
    pub direction: Direction,
    pub done: u64,
    pub total: u64,
}

impl Copying {
    /// It takes no turn from the queue of this phone.
    pub fn serve(&mut self, step: CopyStep) {
        self.theirs = Some(step);
        self.has_served = true;
    }

    /// The save on the move, whoever leads.
    fn on_the_move(&self) -> Option<&CopyStep> {
        self.theirs.as_ref().or(self.current.as_ref())
    }

    pub fn advance(&mut self, step: CopyStep) {
        self.theirs = None;
        if let Some(before) = self.current.take()
            && before.save_id != step.save_id
            && !self.passed.contains(&before.save_id)
        {
            self.passed.push(before.save_id);
        }
        self.current = Some(step);
    }
}

/// Everything known about the paired phone at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outlook {
    pub peer: String,
    pub phase: Phase,
    pub decisions: BTreeMap<String, Decision>,
    pub copying: Copying,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeTone {
    Quiet,
    Moving,
    Question,
    Problem,
}

impl BadgeTone {
    pub fn class(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Moving => "moving",
            Self::Question => "question",
            Self::Problem => "problem",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    None,
    Spinner,
    Icon(Icon),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Badge {
    pub tone: BadgeTone,
    pub mark: Mark,
    pub text: &'static str,
    /// The date helps to recognize a version that is about to move.
    pub with_date: bool,
}

impl Badge {
    fn new(tone: BadgeTone, mark: Mark, text: &'static str) -> Self {
        Self {
            tone,
            mark,
            text,
            with_date: false,
        }
    }

    fn quiet(text: &'static str) -> Self {
        Self::new(BadgeTone::Quiet, Mark::None, text)
    }
}

/// How a save's sheet explains it.
#[derive(Clone, Debug, PartialEq)]
pub struct Story {
    pub title: String,
    pub lead: String,
    /// The copy failed for this reason.
    pub failure: Option<String>,
    pub body: Body,
    /// Backup that brings back the version this sync replaced here.
    pub undo: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// One version tells everything.
    Facts,
    /// Both side by side; `None` while nobody knows which one stays.
    Sides(Option<Direction>),
    /// Both side by side, and the person picks one.
    Choice,
    /// The save is gone from one phone and can only be brought back or left alone.
    BringBack(Direction),
}

/// On trying to leave the app halfway.
pub const COPY_CONTINUES: &str = "A cópia continua. Deixe o Heimdall aberto nos dois celulares.";
/// On asking for something that needs the connection, or the saves.
pub const WAIT_FOR_COPY: &str = "Espere a cópia terminar.";

/// "o Moto da sala", but never "o ".
pub fn peer_name(name: &str) -> String {
    match name.trim() {
        "" => NAMELESS.into(),
        name => name.into(),
    }
}

pub fn direction_label(direction: Direction) -> &'static str {
    match direction {
        Direction::Send => "Enviar",
        Direction::Receive => "Receber",
    }
}

fn direction_icon(direction: Direction) -> Icon {
    match direction {
        Direction::Send => Icon::Upload,
        Direction::Receive => Icon::Download,
    }
}

fn copying_label(direction: Direction) -> &'static str {
    match direction {
        Direction::Send => "Enviando",
        Direction::Receive => "Recebendo",
    }
}

/// The version marked in an open question, before the person confirms it. It says nothing
/// about other versions of the same save.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    about: Comparison,
    direction: Direction,
}

impl Pick {
    pub fn new(about: Comparison, direction: Direction) -> Self {
        Self { about, direction }
    }

    pub fn of(&self, comparison: &Comparison) -> Option<Direction> {
        (self.about == *comparison).then_some(self.direction)
    }
}

/// The version that is on some phone, preferring this one.
pub fn any_version(comparison: &Comparison) -> Option<&Save> {
    comparison.here.as_ref().or(comparison.there.as_ref())
}

fn source(comparison: &Comparison, direction: Direction) -> Option<&Save> {
    match direction {
        Direction::Send => comparison.here.as_ref(),
        Direction::Receive => comparison.there.as_ref(),
    }
}

fn destination(comparison: &Comparison, direction: Direction) -> Option<&Save> {
    match direction {
        Direction::Send => comparison.there.as_ref(),
        Direction::Receive => comparison.here.as_ref(),
    }
}

/// "Ravena", or "personagem Ravena" when another save has the same name.
fn spoken_name(plan: &Plan, save: &Save) -> String {
    let repeated = plan
        .comparisons
        .iter()
        .filter(|c| c.save_id != save.id)
        .filter_map(any_version)
        .any(|other| other.name == save.name);
    if repeated {
        format!("{} {}", text::kind_label(save.kind), save.name)
    } else {
        save.name.clone()
    }
}

/// Two saves that only share the name of the file.
fn are_different(comparison: &Comparison) -> Option<&'static str> {
    let (here, there) = (comparison.here.as_ref()?, comparison.there.as_ref()?);
    match (here.details.as_ref()?, there.details.as_ref()?) {
        (Details::World { seed: here, .. }, Details::World { seed: there, .. })
            if here != there =>
        {
            Some("As duas versões são mundos diferentes.")
        }
        (Details::Region { region: here, .. }, Details::Region { region: there, .. })
            if here != there =>
        {
            Some("As duas versões são regiões diferentes.")
        }
        _ => None,
    }
}

/// What sets apart the version of a [`Conflict::WentBack`]. Terraria keeps no play time
/// of a world, and two worlds with the same file name cannot be put in order.
fn less_progress(comparison: &Comparison) -> &'static str {
    if let Some(text) = are_different(comparison) {
        return text;
    }
    match any_version(comparison).map(|save| save.kind) {
        Some(SaveKind::World) => "A versão que mudou foi salva menos vezes.",
        Some(SaveKind::Region) => "Na versão que mudou, alguma cidade voltou atrás ou sumiu.",
        Some(SaveKind::Farm | SaveKind::Character | SaveKind::Plain) | None => {
            "A versão que mudou tem menos tempo jogado."
        }
    }
}

fn copied<'a>(report: &'a Report, id: &str) -> Option<&'a Copied> {
    report.copied.iter().find(|c| c.save_id == id)
}

fn left_out(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some("1 save fica de fora.".into()),
        n => Some(format!("{n} saves ficam de fora.")),
    }
}

/// The first two sentences, and whether there are more.
fn at_a_glance(reason: &str) -> (&str, bool) {
    reason
        .match_indices(". ")
        .nth(1)
        .map_or((reason, false), |(end, _)| (&reason[..=end], true))
}

fn sentences(parts: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

impl Outlook {
    fn plan(&self) -> Option<&Plan> {
        match &self.phase {
            Phase::Planned(plan)
            | Phase::Syncing { plan, .. }
            | Phase::Finished { plan, .. }
            | Phase::Stopped { plan, .. } => Some(plan),
            Phase::Resting
            | Phase::Searching
            | Phase::NotCompared { .. }
            | Phase::Serving
            | Phase::Served => None,
        }
    }

    /// Of the comparison on the screen, for the tap that accepts it.
    pub fn plan_id(&self) -> Option<&str> {
        self.plan().map(|plan| plan.id.as_str())
    }

    pub fn comparison(&self, id: &str) -> Option<&Comparison> {
        self.plan()?.comparisons.iter().find(|c| c.save_id == id)
    }

    pub fn why_not_compared(&self) -> Option<&str> {
        match &self.phase {
            Phase::NotCompared { reason, .. } => Some(reason),
            _ => None,
        }
    }

    /// The other phone answered, though the connection only lasts while it is used.
    pub fn is_linked(&self) -> bool {
        self.plan().is_some() || matches!(self.phase, Phase::Serving | Phase::Served)
    }

    /// Saves of `game` that only the other phone has, characters before worlds.
    pub fn only_there(&self, game: Game) -> Vec<Save> {
        let mut saves: Vec<Save> = self
            .plan()
            .iter()
            .flat_map(|plan| &plan.comparisons)
            .filter(|c| c.here.is_none())
            .filter_map(|c| c.there.clone())
            .filter(|save| save.game == game)
            .collect();
        saves.sort_by_key(|save| save.kind == SaveKind::World);
        saves
    }

    fn decision(&self, id: &str) -> Option<Decision> {
        self.decisions.get(id).copied()
    }

    /// Which way the save goes when the person taps to sync.
    fn direction(&self, comparison: &Comparison) -> Option<Direction> {
        match comparison.verdict {
            Verdict::Go(direction) => Some(direction),
            Verdict::Ask(_) => match self.decision(&comparison.save_id)? {
                Decision::Copy(direction) => Some(direction),
                Decision::Leave => None,
            },
            Verdict::Same | Verdict::Blocked(_) => None,
        }
    }

    pub fn queue(&self) -> Queue {
        self.plan()
            .iter()
            .flat_map(|plan| &plan.comparisons)
            .filter_map(|c| Some((c.save_id.clone(), self.direction(c)?)))
            .collect()
    }

    /// Still waiting for an answer, in the order of the plan.
    pub fn questions(&self) -> Vec<(&Comparison, Conflict)> {
        self.plan()
            .into_iter()
            .flat_map(|plan| &plan.comparisons)
            .filter_map(|c| match c.verdict {
                Verdict::Ask(conflict) if self.decision(&c.save_id).is_none() => {
                    Some((c, conflict))
                }
                Verdict::Ask(_) | Verdict::Same | Verdict::Go(_) | Verdict::Blocked(_) => None,
            })
            .collect()
    }

    /// There are saves to copy and nothing the person should see first: no question, no
    /// save left out and no version that Heimdall could not read whole.
    pub fn can_copy_unattended(&self) -> bool {
        let Phase::Planned(plan) = &self.phase else {
            return false;
        };
        let has_warning = |save: &Option<Save>| save.as_ref().is_some_and(|s| s.warning.is_some());
        !self.queue().is_empty()
            && self.questions().is_empty()
            && self.count_blocked() == 0
            && plan.unread_there.is_empty()
            && !plan
                .comparisons
                .iter()
                .any(|c| has_warning(&c.here) || has_warning(&c.there))
    }

    fn count_blocked(&self) -> usize {
        self.plan().map_or(0, |plan| {
            plan.comparisons
                .iter()
                .filter(|c| matches!(c.verdict, Verdict::Blocked(_)))
                .count()
        })
    }

    pub fn badge(&self, id: &str) -> Option<Badge> {
        if matches!(self.phase, Phase::Serving | Phase::Syncing { .. })
            && let Some(step) = self.copying.on_the_move()
            && step.save_id == id
        {
            return Some(Badge::new(
                BadgeTone::Moving,
                Mark::Spinner,
                copying_label(step.direction),
            ));
        }
        if self.phase == Phase::Serving {
            return None;
        }
        let comparison = self.comparison(id)?;
        let queued = |queue: &Queue| queue.iter().find(|(q, _)| q == id).map(|(_, d)| *d);
        match &self.phase {
            Phase::Syncing { queue, .. } if queued(queue).is_some() => {
                let has_passed = self.copying.passed.iter().any(|p| p == id);
                return Some(Badge::quiet(if has_passed {
                    "Conferindo"
                } else {
                    "Na fila"
                }));
            }
            Phase::Finished { queue, report, .. } => {
                if let Some(direction) = queued(queue) {
                    return Some(match copied(report, id) {
                        None => {
                            Badge::new(BadgeTone::Question, Mark::Icon(Icon::Help), "Sem resultado")
                        }
                        Some(Copied {
                            failure: Some(_), ..
                        }) => {
                            Badge::new(BadgeTone::Problem, Mark::Icon(Icon::Error), "Com problema")
                        }
                        Some(Copied { failure: None, .. }) => Badge::new(
                            BadgeTone::Moving,
                            Mark::Icon(Icon::Check),
                            match direction {
                                Direction::Send => "Enviado",
                                Direction::Receive => "Recebido",
                            },
                        ),
                    });
                }
            }
            Phase::Stopped {
                queue,
                reason: None,
                ..
            } if queued(queue).is_some() => {
                return Some(Badge::new(
                    BadgeTone::Question,
                    Mark::Icon(Icon::Help),
                    "Sem resultado",
                ));
            }
            _ => {}
        }
        Some(self.planned_badge(comparison))
    }

    fn planned_badge(&self, comparison: &Comparison) -> Badge {
        if let Some(direction) = self.direction(comparison) {
            return Badge {
                with_date: true,
                ..Badge::new(
                    BadgeTone::Moving,
                    Mark::Icon(direction_icon(direction)),
                    direction_label(direction),
                )
            };
        }
        let question = |text| Badge::new(BadgeTone::Question, Mark::Icon(Icon::Choose), text);
        match comparison.verdict {
            Verdict::Same | Verdict::Go(_) => Badge::quiet("Igual"),
            Verdict::Ask(_) if self.decision(&comparison.save_id) == Some(Decision::Leave) => {
                Badge::quiet("Fica como está")
            }
            Verdict::Ask(
                Conflict::BothChanged
                | Conflict::NeverSynced
                | Conflict::Unrecognized
                | Conflict::WentBack
                | Conflict::NoProgress,
            ) => question("Escolher versão"),
            Verdict::Ask(Conflict::DeletedHere) => question("Apagado neste celular"),
            Verdict::Ask(Conflict::DeletedThere) => question("Apagado no outro"),
            Verdict::Blocked(obstacle) => match obstacle {
                Obstacle::UnreadableHere => Badge::new(
                    BadgeTone::Problem,
                    Mark::Icon(Icon::Error),
                    "Não abriu neste celular",
                ),
                Obstacle::UnreadableThere => Badge::new(
                    BadgeTone::Problem,
                    Mark::Icon(Icon::Error),
                    "Não abriu no outro",
                ),
                Obstacle::NoFolderHere => Badge::quiet("Falta o jogo neste celular"),
                Obstacle::NoFolderThere => Badge::quiet("Falta o jogo no outro"),
                Obstacle::OutdatedThere => Badge::quiet("Atualize o outro Heimdall"),
            },
        }
    }

    /// What a collapsed game says, or `None` when nothing was compared.
    pub fn summary(&self, saves: &[Save]) -> Option<(BadgeTone, String)> {
        if let Some(step) = self.copying.on_the_move()
            && matches!(self.phase, Phase::Syncing { .. } | Phase::Serving)
            && let Some(save) = saves.iter().find(|s| s.id == step.save_id)
        {
            let label = copying_label(step.direction);
            return Some((BadgeTone::Moving, format!("{label} {}", save.name)));
        }
        let badges: Vec<Badge> = saves.iter().filter_map(|s| self.badge(&s.id)).collect();
        if badges.is_empty() || self.phase == Phase::Serving {
            return None;
        }
        let count = |wanted: &dyn Fn(&Badge) -> bool| badges.iter().filter(|b| wanted(b)).count();
        let labelled = |text: &'static str| count(&|b: &Badge| b.text == text);
        let failed = labelled("Com problema");
        let unknown = labelled("Sem resultado");
        let questions = count(&|b| b.mark == Mark::Icon(Icon::Choose));
        let blocked = count(&|b| b.tone == BadgeTone::Problem) - failed;
        let send = labelled(direction_label(Direction::Send));
        let receive = labelled(direction_label(Direction::Receive));
        let waiting = labelled("Na fila");
        let parts: Vec<String> = [
            (failed, "com problema"),
            (unknown, "sem resultado"),
            (questions, "para escolher"),
            (
                blocked,
                if blocked == 1 {
                    "não abriu"
                } else {
                    "não abriram"
                },
            ),
            (send, "para enviar"),
            (receive, "para receber"),
            (waiting, "na fila"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
        let tone = if failed + blocked > 0 {
            BadgeTone::Problem
        } else if questions + unknown > 0 {
            BadgeTone::Question
        } else if parts.is_empty() {
            BadgeTone::Quiet
        } else {
            BadgeTone::Moving
        };
        let unread = self.plan().is_some_and(|plan| {
            saves
                .first()
                .is_some_and(|save| plan.unread_there.contains(&save.game))
        });
        let all_same = !unread && badges.iter().all(|b| b.text == "Igual");
        Some(match parts.is_empty() {
            true if all_same => (tone, "Tudo igual".into()),
            true => (tone, text::saves(saves.len())),
            false => (tone, parts.join(", ")),
        })
    }

    /// `base` is what the panel says about this phone alone. `readable` is false when
    /// its saves cannot be read now; `all_read`, when some folder did not open.
    pub fn panel(&self, base: Panel, readable: bool, all_read: bool) -> Panel {
        let peer = &self.peer;
        match &self.phase {
            Phase::Syncing { queue, .. } => {
                let is_ours = self.copying.theirs.is_none();
                return self.copying_panel(is_ours.then_some(queue.len()));
            }
            Phase::Serving => return self.copying_panel(None),
            _ if !readable || base.shape.is_some() => return base,
            _ => {}
        }
        match &self.phase {
            Phase::Resting | Phase::Syncing { .. } | Phase::Serving => base,
            Phase::Searching => {
                Panel::new(Tone::Neutral, format!("Procurando o {peer}"), "Procurando")
                    .with_shape(Shape::Working)
            }
            Phase::NotCompared { reason, reached } => {
                let (title, short) = if *reached {
                    ("Não deu para comparar os saves".into(), "Sem comparação")
                } else {
                    (format!("Sem ligação com o {peer}"), "Sem ligação")
                };
                let (gist, rest) = at_a_glance(reason);
                Panel::new(Tone::Neutral, title, short)
                    .with_support(gist)
                    .with_actions(
                        PanelAction::Search,
                        rest.then_some(PanelAction::HowToConnect),
                    )
            }
            Phase::Planned(plan) => self.planned_panel(plan, base, all_read),
            Phase::Finished {
                plan,
                queue,
                report,
            } => self.finished_panel(plan, queue, report, all_read),
            Phase::Stopped { reason, .. } => match reason {
                Some(reason) => {
                    Panel::new(Tone::Failure, "A sincronização não começou", "Não começou")
                        .with_support(if self.copying.has_served {
                            reason.clone()
                        } else {
                            format!("{reason} Nenhum save foi copiado.")
                        })
                        .with_actions(PanelAction::Verify, None)
                }
                None => Panel::new(
                    Tone::Attention,
                    "Sem resposta da sincronização",
                    "Sem resultado",
                )
                .with_support(format!(
                    "Não dá para saber quais saves mudaram. {CHECK_BEFORE_PLAYING}"
                ))
                .with_actions(PanelAction::Verify, None),
            },
            Phase::Served => Panel::new(Tone::Neutral, "Cópia encerrada", "Cópia encerrada")
                .with_support("Verifique de novo para ver como os saves ficaram.")
                .with_actions(PanelAction::Verify, None),
        }
    }

    fn copying_panel(&self, count: Option<usize>) -> Panel {
        let step = self.copying.on_the_move();
        let title = match step {
            Some(step) => {
                let name = self
                    .comparison(&step.save_id)
                    .and_then(any_version)
                    .zip(self.plan())
                    .map_or_else(|| step.name.clone(), |(save, plan)| spoken_name(plan, save));
                format!("{} {name}", copying_label(step.direction))
            }
            None => "Preparando os saves".into(),
        };
        let part = step.map_or(0.0, |step| {
            if step.total == 0 {
                0.0
            } else {
                (step.done as f64 / step.total as f64).min(1.0)
            }
        });
        let bytes = step.filter(|step| step.total > 0).map(|step| {
            format!(
                "{} de {}",
                text::size(step.done.min(step.total)),
                text::size(step.total)
            )
        });
        let passed = self.copying.passed.len();
        let (fraction, position) = match count {
            Some(count) if count > 0 => (
                (passed as f64 + part) / count as f64,
                Some(format!("{} de {count}", (passed + 1).min(count))),
            ),
            _ => (part, None),
        };
        Panel {
            progress: Some(Progress {
                fraction: fraction.clamp(0.0, 1.0),
                spoken: [position.clone(), bytes]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(", "),
                position,
            }),
            ..Panel::new(Tone::Action, title, "Copiando")
                .with_support("Deixe o Heimdall aberto nos dois e os jogos fechados.")
        }
    }

    fn planned_panel(&self, plan: &Plan, base: Panel, all_read: bool) -> Panel {
        let queue = self.queue();
        let blocked = self.count_blocked();
        let questions = self.questions();
        if let Some((comparison, conflict)) = questions.first() {
            return self.question_panel(plan, comparison, *conflict, questions.len(), queue.len());
        }
        let send = queue.iter().filter(|(_, d)| *d == Direction::Send).count();
        let receive = queue.len() - send;
        if !queue.is_empty() {
            let (title, short) = match (send, receive) {
                (send, 0) => (
                    format!("{} para enviar", text::saves(send)),
                    format!("{send} para enviar"),
                ),
                (0, receive) => (
                    format!("{} para receber", text::saves(receive)),
                    format!("{receive} para receber"),
                ),
                (send, receive) => (
                    format!("{} para sincronizar", text::saves(send + receive)),
                    format!("{} para copiar", send + receive),
                ),
            };
            let both =
                (send > 0 && receive > 0).then(|| format!("Enviar {send}, receber {receive}."));
            return Panel {
                support: sentences([both, left_out(blocked)]),
                ..Panel::new(Tone::Action, title, short)
            }
            .with_actions(PanelAction::Sync, None);
        }
        // A folder that did not open here may hide a difference.
        if !all_read {
            return base;
        }
        if let Some(game) = plan.unread_there.first() {
            let peer = &self.peer;
            return Panel::new(
                Tone::Attention,
                format!("Não deu para ver tudo no {peer}"),
                "Leitura parcial",
            )
            .with_support(format!(
                "Pode haver outros saves do {} nele. Abra o Heimdall no {peer} e verifique \
                     de novo.",
                game.name()
            ))
            .with_actions(PanelAction::Verify, None);
        }
        if plan.comparisons.is_empty() {
            return Panel::new(
                Tone::Neutral,
                "Nenhum save nos dois celulares",
                "Nenhum save",
            )
            .with_actions(PanelAction::Verify, None);
        }
        if plan.comparisons.iter().all(|c| c.verdict == Verdict::Same) {
            return Panel::new(Tone::Neutral, "Tudo igual nos dois", ALL_SAME)
                .with_shape(Shape::Done)
                .with_actions(PanelAction::Verify, None);
        }
        let list_note = match blocked {
            0 => None,
            1 => Some("Toque nele para ver o motivo.".into()),
            _ => Some(SEE_EACH_REASON.into()),
        };
        let support =
            left_out(blocked).unwrap_or_else(|| "O que você deixou como está não muda.".into());
        Panel {
            list_note,
            ..Panel::new(Tone::Neutral, "Nada para copiar agora", "Nada para copiar")
        }
        .with_support(support)
        .with_actions(PanelAction::Verify, None)
    }

    fn question_panel(
        &self,
        plan: &Plan,
        comparison: &Comparison,
        conflict: Conflict,
        questions: usize,
        others: usize,
    ) -> Panel {
        let peer = &self.peer;
        let name = any_version(comparison).map_or(String::new(), |save| spoken_name(plan, save));
        let (title, support, action) = match conflict {
            Conflict::WentBack => (
                format!("Qual {name} vale?"),
                less_progress(comparison).to_owned(),
                PanelAction::CompareVersions,
            ),
            Conflict::BothChanged => (
                format!("Qual {name} vale?"),
                "Você jogou nos dois celulares.".to_owned(),
                PanelAction::CompareVersions,
            ),
            Conflict::NeverSynced => (
                format!("Qual {name} vale?"),
                "Cada celular tem uma versão diferente.".to_owned(),
                PanelAction::CompareVersions,
            ),
            Conflict::Unrecognized => (
                format!("Qual {name} vale?"),
                "O Heimdall não reconhece a versão que mudou.".to_owned(),
                PanelAction::CompareVersions,
            ),
            Conflict::NoProgress => (
                format!("Qual {name} vale?"),
                "O Heimdall não sabe qual tem mais progresso.".to_owned(),
                PanelAction::CompareVersions,
            ),
            Conflict::DeletedHere => (
                format!("Receber {name} de novo?"),
                format!("Não está mais neste celular, só no {peer}."),
                PanelAction::Decide,
            ),
            Conflict::DeletedThere => (
                format!("Enviar {name} de novo?"),
                format!("Não está mais no {peer}, só neste celular."),
                PanelAction::Decide,
            ),
        };
        let short = match conflict {
            Conflict::BothChanged
            | Conflict::NeverSynced
            | Conflict::Unrecognized
            | Conflict::WentBack
            | Conflict::NoProgress => "Escolher versão",
            Conflict::DeletedHere => "Receber de novo?",
            Conflict::DeletedThere => "Enviar de novo?",
        };
        let more = (questions > 1).then(|| format!("Faltam {questions} escolhas."));
        Panel {
            support: sentences([Some(support), more]),
            ..Panel::new(Tone::Attention, title, short)
        }
        .with_actions(
            action,
            (others > 0).then_some(PanelAction::SyncOthers(others)),
        )
    }

    fn finished_panel(&self, plan: &Plan, queue: &Queue, report: &Report, all_read: bool) -> Panel {
        let results = || queue.iter().map(|(id, _)| (id, copied(report, id)));
        let failures: Vec<(&String, &String)> = results()
            .filter_map(|(id, c)| Some((id, c?.failure.as_ref()?)))
            .collect();
        let missing = results().filter(|(_, c)| c.is_none()).count();
        let arrived = queue.len() - failures.len() - missing;
        if let Some((id, reason)) = failures.first() {
            let title = if failures.len() == 1 {
                let name = self
                    .comparison(id)
                    .and_then(any_version)
                    .map_or(String::new(), |save| spoken_name(plan, save));
                format!("Problema ao copiar {name}")
            } else {
                format!("Problema ao copiar {}", text::saves(failures.len()))
            };
            let same_reason = failures.iter().all(|(_, other)| other == reason);
            let others = match arrived {
                0 => None,
                1 => Some("O outro chegou.".into()),
                n => Some(format!("Os outros {n} chegaram.")),
            }
            .filter(|_| missing == 0);
            return Panel {
                support: sentences([same_reason.then(|| (*reason).clone()), others]),
                list_note: (!same_reason).then(|| SEE_EACH_REASON.into()),
                ..Panel::new(Tone::Failure, title, "Cópia com problema")
            }
            .with_actions(
                report
                    .open_here
                    .map_or(PanelAction::Retry, PanelAction::CloseGame),
                report.open_here.map(|_| PanelAction::Retry),
            );
        }
        if missing > 0 {
            return Panel::new(
                Tone::Attention,
                format!("Falta o resultado de {}", text::saves(missing)),
                "Falta o resultado",
            )
            .with_support(CHECK_BEFORE_PLAYING)
            .with_actions(PanelAction::Verify, None);
        }
        let replaced = queue.iter().any(|(id, direction)| {
            self.comparison(id)
                .is_some_and(|c| destination(c, *direction).is_some())
        });
        let everything = all_read && report.others_same;
        let (title, short) = match (everything, arrived) {
            (true, _) => ("Tudo igual nos dois".into(), ALL_SAME.into()),
            (false, 1) => ("1 save sincronizado".into(), "1 sincronizado".into()),
            (false, n) => (
                format!("{n} saves sincronizados"),
                format!("{n} sincronizados"),
            ),
        };
        Panel {
            support: sentences([
                replaced.then(|| "As versões antigas estão nos backups.".into()),
                left_out(self.count_blocked()),
            ]),
            ..Panel::new(Tone::Neutral, title, short)
        }
        .with_shape(Shape::Done)
        .with_actions(PanelAction::Verify, None)
    }

    /// Whether everything that was to be copied was copied.
    pub fn all_arrived(&self) -> bool {
        match &self.phase {
            Phase::Finished { queue, report, .. } => queue
                .iter()
                .all(|(id, _)| copied(report, id).is_some_and(|c| c.failure.is_none())),
            _ => false,
        }
    }

    /// A sync that failed, or whose result nobody knows, is not over until the person
    /// does something about it.
    pub fn is_unresolved(&self) -> bool {
        match &self.phase {
            Phase::Finished { .. } => !self.all_arrived(),
            Phase::Stopped { .. } => true,
            Phase::Resting
            | Phase::Searching
            | Phase::NotCompared { .. }
            | Phase::Planned(_)
            | Phase::Syncing { .. }
            | Phase::Serving
            | Phase::Served => false,
        }
    }

    /// What replacing means for the version that loses.
    pub fn consequence(&self, direction: Direction) -> String {
        match direction {
            Direction::Send => format!(
                "A versão do {} será substituída e vira backup nele.",
                self.peer
            ),
            Direction::Receive => {
                "A versão deste celular será substituída e vira backup aqui.".into()
            }
        }
    }

    /// The version whose date goes next to "Enviar" or "Receber".
    pub fn moving_version(&self, id: &str) -> Option<&Save> {
        let comparison = self.comparison(id)?;
        source(comparison, self.direction(comparison)?)
    }

    pub fn story(&self, id: &str) -> Option<Story> {
        let comparison = self.comparison(id)?;
        let plan = self.plan()?;
        let save = any_version(comparison)?;
        if let Some(story) = self.result_story(comparison, save) {
            return Some(story);
        }
        let peer = &self.peer;
        let game = save.game.name();
        let planned = matches!(self.phase, Phase::Planned(_));
        let tell = |lead: String, body| Story {
            title: save.name.clone(),
            lead,
            failure: None,
            body,
            undo: None,
        };
        Some(match comparison.verdict {
            Verdict::Same => tell("Os dois celulares têm a mesma versão.".into(), Body::Facts),
            Verdict::Go(direction) => {
                if destination(comparison, direction).is_some() {
                    tell(self.consequence(direction), Body::Sides(Some(direction)))
                } else {
                    let lead = match direction {
                        Direction::Send => {
                            format!("O {peer} ainda não tem este save. Nada será substituído nele.")
                        }
                        Direction::Receive => {
                            "Este celular ainda não tem este save. Nada será substituído aqui."
                                .into()
                        }
                    };
                    tell(lead, Body::Facts)
                }
            }
            Verdict::Ask(
                conflict @ (Conflict::BothChanged
                | Conflict::NeverSynced
                | Conflict::Unrecognized
                | Conflict::WentBack
                | Conflict::NoProgress),
            ) => {
                let origin = match conflict {
                    Conflict::NeverSynced => "Estas versões nunca foram sincronizadas. ".into(),
                    Conflict::Unrecognized => {
                        "O Heimdall não reconhece a versão que mudou, e ela pode estar danificada. "
                            .into()
                    }
                    Conflict::NoProgress => {
                        format!("O Heimdall não lê o progresso de {game}. ")
                    }
                    Conflict::WentBack if are_different(comparison).is_some() => {
                        format!("{} ", less_progress(comparison))
                    }
                    Conflict::WentBack => format!(
                        "{} Pode ser um backup restaurado ou outro save com o mesmo nome. ",
                        less_progress(comparison)
                    ),
                    Conflict::BothChanged | Conflict::DeletedHere | Conflict::DeletedThere => {
                        String::new()
                    }
                };
                let body = if planned {
                    Body::Choice
                } else {
                    Body::Sides(self.direction(comparison))
                };
                let lead = match self.direction(comparison) {
                    Some(direction) if !planned => self.consequence(direction),
                    _ if planned => format!("{origin}Escolha qual fica. A outra vira backup."),
                    _ => "Nada muda sem a sua escolha. Verifique de novo para escolher.".into(),
                };
                Story {
                    title: format!("Qual {} vale?", spoken_name(plan, save)),
                    ..tell(lead, body)
                }
            }
            Verdict::Ask(conflict @ (Conflict::DeletedHere | Conflict::DeletedThere)) => {
                let direction = match conflict {
                    Conflict::DeletedHere => Direction::Receive,
                    _ => Direction::Send,
                };
                let place = match direction {
                    Direction::Receive => format!("Não está mais neste celular, só no {peer}."),
                    Direction::Send => format!("Não está mais no {peer}, só neste celular."),
                };
                let plans = match self.decision(id) {
                    Some(Decision::Copy(Direction::Receive)) => {
                        "Vai ser recebido de novo quando você sincronizar."
                    }
                    Some(Decision::Copy(Direction::Send)) => {
                        "Vai ser enviado de novo quando você sincronizar."
                    }
                    Some(Decision::Leave) => "Fica como está.",
                    None => "Nada muda sem a sua escolha.",
                };
                let body = if planned {
                    Body::BringBack(direction)
                } else {
                    Body::Facts
                };
                Story {
                    title: format!(
                        "{} {} de novo?",
                        direction_label(direction),
                        spoken_name(plan, save)
                    ),
                    ..tell(format!("{place} {plans}"), body)
                }
            }
            Verdict::Blocked(obstacle) => tell(
                match obstacle {
                    Obstacle::UnreadableHere => format!(
                        "O save não abriu inteiro neste celular e fica de fora da sincronização. Feche o {game} e verifique de novo."
                    ),
                    Obstacle::UnreadableThere => format!(
                        "O save não abriu inteiro no {peer} e fica de fora da sincronização. Feche o {game} nele e verifique de novo."
                    ),
                    Obstacle::NoFolderHere => format!(
                        "Este celular ainda não tem a pasta de saves do {game}. Instale o jogo, abra uma vez e verifique de novo."
                    ),
                    Obstacle::NoFolderThere => format!(
                        "O {peer} ainda não tem a pasta de saves do {game}. Instale o jogo nele, abra uma vez e verifique de novo."
                    ),
                    Obstacle::OutdatedThere => format!(
                        "O Heimdall do {peer} ainda não conhece {game}. Atualize o app nele e verifique de novo."
                    ),
                },
                Body::Facts,
            ),
        })
    }

    /// Only for a save that was in the queue of a sync that ended.
    fn result_story(&self, comparison: &Comparison, save: &Save) -> Option<Story> {
        let (queue, report) = match &self.phase {
            Phase::Finished { queue, report, .. } => (queue, Some(report)),
            // With a reason, nothing had been copied yet.
            Phase::Stopped {
                queue,
                reason: None,
                ..
            } => (queue, None),
            _ => return None,
        };
        let id = &comparison.save_id;
        let direction = queue.iter().find(|(q, _)| q == id)?.1;
        let peer = &self.peer;
        let story = |lead: String| Story {
            title: save.name.clone(),
            lead,
            failure: None,
            body: Body::Facts,
            undo: None,
        };
        let Some(result) = report.and_then(|report| copied(report, id)) else {
            return Some(story(format!(
                "Não dá para saber se a cópia terminou. Verifique de novo antes de abrir o {}.",
                save.game.name()
            )));
        };
        let replaced = destination(comparison, direction).is_some();
        let lead = match (direction, result.failure.is_some(), replaced) {
            (Direction::Send, true, _) => format!("A cópia para o {peer} teve um problema."),
            (Direction::Receive, true, _) => format!("A cópia do {peer} teve um problema."),
            (Direction::Send, false, true) => {
                format!("Enviado ao {peer}. A versão antiga virou backup nele.")
            }
            (Direction::Send, false, false) => format!("Enviado ao {peer}."),
            (Direction::Receive, false, true) => {
                format!("Recebido do {peer}. A versão antiga virou backup aqui.")
            }
            (Direction::Receive, false, false) => format!("Recebido do {peer}."),
        };
        Some(Story {
            failure: result.failure.clone(),
            undo: result.replaced.clone(),
            ..story(lead)
        })
    }
}

/// The version saved last, when both dates are known and differ. It decides nothing.
pub fn newest(comparison: &Comparison) -> Option<Direction> {
    // It would speak for the very version in doubt: a restored backup is written last.
    if comparison.verdict == Verdict::Ask(Conflict::WentBack) {
        return None;
    }
    let here = comparison.here.as_ref()?.saved_at;
    let there = comparison.there.as_ref()?.saved_at;
    if here == 0 || there == 0 || here == there {
        return None;
    }
    Some(if here > there {
        Direction::Send
    } else {
        Direction::Receive
    })
}

#[cfg(test)]
mod tests;
