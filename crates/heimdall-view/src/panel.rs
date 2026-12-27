//! Decides what the screen says: the panel sentence, each game's content and the setup steps.

use heimdall_types::{
    Action, FolderState, Game, GameSaves, SETUP_STEPS, Save, SaveKind, Snapshot, Status,
};

use crate::icons::Icon;
use crate::text::{self, close_label};

pub const NO_STATUS: &str = "O Android não respondeu";
/// The same place has the same name on every button.
pub const OPEN_DEBUGGING: &str = "Abrir a Depuração";
const OLD_LIST: &str = "Esta lista é antiga, da última leitura.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Nothing to decide.
    Neutral,
    /// The user has something to solve.
    Attention,
    /// There are saves to copy, or a copy is under way.
    Action,
    /// A copy failed.
    Failure,
}

/// Material's cookie next to the title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Working,
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// From 0 to 1.
    pub fraction: f64,
    /// "2 de 3"; `None` when the total is unknown.
    pub position: Option<String>,
    pub spoken: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelAction {
    Refresh,
    Retry,
    OpenDebugging,
    HowToFix,
    /// Pairs Heimdall with the Android of this phone.
    PairThisPhone,
    /// Pairs with the other phone.
    Pair,
    /// Looks for the other phone again.
    Search,
    /// The whole reason why the phones did not connect.
    HowToConnect,
    /// Compares both phones again.
    Verify,
    Sync,
    /// Everything but what still waits for an answer.
    SyncOthers(usize),
    CompareVersions,
    /// About a save that is gone from one of the phones.
    Decide,
    /// Asks before closing a game that is open on this phone.
    CloseGame(Game),
}

impl PanelAction {
    pub fn label(self) -> String {
        match self {
            Self::Refresh => "Atualizar",
            Self::Retry => "Tentar de novo",
            Self::OpenDebugging => OPEN_DEBUGGING,
            Self::PairThisPhone => "Parear este celular",
            Self::HowToFix | Self::HowToConnect => "Como resolver",
            Self::Pair => "Parear com o outro celular",
            Self::Search => "Procurar de novo",
            Self::Verify => "Verificar de novo",
            Self::Sync => "Sincronizar",
            Self::SyncOthers(1) => "Sincronizar o outro save",
            Self::SyncOthers(n) => return format!("Sincronizar os outros {n}"),
            Self::CompareVersions => "Comparar versões",
            Self::Decide => "Escolher o que fazer",
            Self::CloseGame(game) => return close_label(game),
        }
        .into()
    }

    /// A tap outside the app compares and at most copies. For anything else a button
    /// there would only open the app, which its body already does.
    pub fn works_outside(self) -> bool {
        match self {
            Self::Refresh
            | Self::Retry
            | Self::Search
            | Self::Verify
            | Self::Sync
            | Self::SyncOthers(_)
            | Self::CompareVersions
            | Self::Decide => true,
            Self::OpenDebugging
            | Self::HowToFix
            | Self::PairThisPhone
            | Self::Pair
            | Self::HowToConnect
            // Never from a widget, where nothing would ask first.
            | Self::CloseGame(_) => false,
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Refresh | Self::Search | Self::Verify => Icon::Refresh,
            Self::Retry | Self::Sync | Self::SyncOthers(_) => Icon::Retry,
            Self::OpenDebugging => Icon::Open,
            Self::PairThisPhone => Icon::Key,
            Self::HowToFix | Self::HowToConnect => Icon::Help,
            Self::Pair => Icon::QrCode,
            Self::CompareVersions => Icon::Details,
            Self::Decide => Icon::Choose,
            Self::CloseGame(_) => Icon::Stop,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub tone: Tone,
    pub title: String,
    /// The title in a few words, for the tile of the Quick Settings.
    pub short: String,
    pub support: Option<String>,
    /// More support, about the list above the panel, so it stays inside the app.
    pub list_note: Option<String>,
    pub primary: Option<PanelAction>,
    pub secondary: Option<PanelAction>,
    pub shape: Option<Shape>,
    pub progress: Option<Progress>,
}

impl Panel {
    pub fn new(tone: Tone, title: impl Into<String>, short: impl Into<String>) -> Self {
        Self {
            tone,
            title: title.into(),
            short: short.into(),
            support: None,
            list_note: None,
            primary: None,
            secondary: None,
            shape: None,
            progress: None,
        }
    }

    pub fn with_support(self, support: impl Into<String>) -> Self {
        Self {
            support: Some(support.into()),
            ..self
        }
    }

    pub fn with_list_note(self, note: impl Into<String>) -> Self {
        Self {
            list_note: Some(note.into()),
            ..self
        }
    }

    /// Everything that goes under the title in the app.
    pub fn whole_support(&self) -> Option<String> {
        let parts: Vec<&str> = [&self.support, &self.list_note]
            .into_iter()
            .filter_map(Option::as_deref)
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    /// A save waits for an answer.
    pub fn is_question(&self) -> bool {
        matches!(
            self.primary,
            Some(PanelAction::CompareVersions | PanelAction::Decide)
        )
    }

    pub fn with_shape(self, shape: Shape) -> Self {
        Self {
            shape: Some(shape),
            ..self
        }
    }

    pub fn with_actions(self, primary: PanelAction, secondary: Option<PanelAction>) -> Self {
        Self {
            primary: Some(primary),
            secondary,
            ..self
        }
    }
}

/// What changes on the panel of this phone alone.
impl Panel {
    pub fn offering_to_pair(self) -> Self {
        match self.primary {
            Some(PanelAction::Refresh) => {
                self.with_actions(PanelAction::Pair, Some(PanelAction::Refresh))
            }
            _ => self,
        }
    }

    /// Whether there is a paired phone could not be read, so nothing is offered.
    pub fn without_peer(self, reason: Option<&str>) -> Self {
        match (self.primary, reason) {
            (Some(PanelAction::Refresh), Some(reason)) => self
                .with_support(reason)
                .with_actions(PanelAction::Retry, None),
            _ => self,
        }
    }
}

/// Where the last attempt stopped, with the message for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Status(String),
    Read(String),
}

pub fn panel(
    status: Option<&Status>,
    snapshot: Option<&Snapshot>,
    failure: Option<&Failure>,
) -> Panel {
    if let Some(Failure::Status(reason)) = failure {
        return Panel::new(Tone::Attention, NO_STATUS, "Sem resposta")
            .with_support(reason)
            .with_actions(PanelAction::Retry, None);
    }
    if let Some(gap) = status.and_then(access_gap) {
        let panel = gap.panel();
        return if snapshot.is_some() {
            panel.with_list_note(OLD_LIST)
        } else {
            panel
        };
    }
    if let Some(Failure::Read(reason)) = failure {
        let failed = Panel::new(
            Tone::Attention,
            "Não deu para ler os saves",
            "Saves não lidos",
        )
        .with_support(reason)
        .with_actions(PanelAction::Retry, None);
        return if snapshot.is_some() {
            failed.with_list_note(OLD_LIST)
        } else {
            failed
        };
    }
    let Some(snapshot) = snapshot else {
        return Panel::new(Tone::Neutral, "Lendo os saves", "Lendo os saves")
            .with_shape(Shape::Working);
    };
    save_count(status, snapshot)
}

fn save_count(status: Option<&Status>, snapshot: &Snapshot) -> Panel {
    let total: usize = snapshot.games.iter().map(|j| j.saves.len()).sum();
    let failed_folders: Vec<_> = snapshot
        .games
        .iter()
        .filter(|j| j.folder == FolderState::Failed)
        .map(|j| j.game.name())
        .collect();
    if !failed_folders.is_empty() {
        let title = if total == 0 {
            "Os saves não abriram".into()
        } else {
            on_this_phone(total)
        };
        let support = match failed_folders.as_slice() {
            [game] => format!("A pasta do {game} não abriu."),
            _ => "As pastas dos jogos não abriram.".into(),
        };
        return Panel::new(Tone::Attention, title, "Pasta não abriu")
            .with_support(support)
            .with_actions(PanelAction::Retry, None);
    }
    if total == 0 && status.is_some_and(|e| e.games.is_empty()) {
        return Panel::new(Tone::Neutral, "Nenhum jogo instalado", "Sem jogos")
            .with_support("Instale o Stardew Valley ou o Terraria.")
            .with_actions(PanelAction::Refresh, None);
    }
    let short = match total {
        0 => "Nenhum save".into(),
        n => format!("{} aqui", text::saves(n)),
    };
    Panel::new(Tone::Neutral, on_this_phone(total), short).with_actions(PanelAction::Refresh, None)
}

fn on_this_phone(total: usize) -> String {
    match total {
        0 => "Nenhum save neste celular".into(),
        n => format!("{} neste celular", text::saves(n)),
    }
}

pub fn all_folders_read(snapshot: &Snapshot) -> bool {
    snapshot
        .games
        .iter()
        .all(|game| game.folder != FolderState::Failed)
}

/// Every folder was read and no restore of a game is left halfway.
pub fn is_sound(snapshot: &Snapshot) -> bool {
    all_folders_read(snapshot) && snapshot.games.iter().all(|game| !game.interrupted)
}

/// Why this phone does not reach its own saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessGap {
    /// The setup never ended, or one of its steps was undone by hand.
    Unprepared,
    NoWifi,
    DebuggingOff,
    /// Everything looks right: most likely Android forgot the pairing.
    NoAnswer,
}

/// `None` once connected.
pub fn access_gap(status: &Status) -> Option<AccessGap> {
    if status.is_ready() {
        None
    } else if !status.access.paired || !status.developer_options {
        Some(AccessGap::Unprepared)
    } else if !status.on_wifi {
        Some(AccessGap::NoWifi)
    } else if status.wireless_debugging == Some(false) {
        Some(AccessGap::DebuggingOff)
    } else {
        Some(AccessGap::NoAnswer)
    }
}

/// The setup screen is the only way forward.
pub fn needs_setup(status: &Status) -> bool {
    access_gap(status) == Some(AccessGap::Unprepared)
}

impl AccessGap {
    pub fn title(self) -> &'static str {
        match self {
            Self::Unprepared => "Preparar este celular",
            Self::NoWifi => "Este celular está sem Wi-Fi",
            Self::DebuggingOff => "A Depuração por Wi-Fi está desligada",
            Self::NoAnswer => "O acesso aos saves parou",
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::Unprepared => "Faltam etapas para o Heimdall alcançar os saves.",
            Self::NoWifi => "O Heimdall só alcança os saves com o celular no Wi-Fi.",
            Self::DebuggingOff => "Ligue a chave e volte ao Heimdall.",
            Self::NoAnswer => "O Android pode ter esquecido o pareamento.",
        }
    }

    /// `None` when the setup screen, which has its own buttons, is what shows.
    pub fn action(self) -> Option<PanelAction> {
        match self {
            Self::Unprepared => None,
            Self::NoWifi => Some(PanelAction::Retry),
            Self::DebuggingOff => Some(PanelAction::OpenDebugging),
            Self::NoAnswer => Some(PanelAction::PairThisPhone),
        }
    }

    fn panel(self) -> Panel {
        let (short, secondary) = match self {
            Self::Unprepared => ("Falta o preparo", None),
            Self::NoWifi => ("Sem Wi-Fi", None),
            Self::DebuggingOff => ("Acesso desligado", Some(PanelAction::HowToFix)),
            Self::NoAnswer => ("Acesso parado", Some(PanelAction::Retry)),
        };
        Panel {
            primary: self.action(),
            secondary,
            ..Panel::new(Tone::Attention, self.title(), short).with_support(self.reason())
        }
    }
}

/// What shows inside a game's group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub saves: Vec<Save>,
    /// Title and next step, in place of the saves or after them.
    pub notice: Option<(&'static str, &'static str)>,
    /// Saves that a restore may have left with files of two versions, each with its own
    /// notice and ways out.
    pub interrupted: Vec<Save>,
    pub skeleton: bool,
    /// Read in the header while the group is collapsed.
    pub summary: String,
    pub has_problem: bool,
}

impl Group {
    /// Adds the saves that only the other phone has.
    pub fn with_more(mut self, saves: Vec<Save>) -> Self {
        // It may have just arrived here and still be in the old comparison.
        let more: Vec<Save> = saves
            .into_iter()
            .filter(|save| self.saves.iter().all(|own| own.id != save.id))
            .collect();
        if !more.is_empty() {
            self.saves.extend(more);
            if matches!(self.notice, Some((title, _)) if title.starts_with("Nenhum")) {
                self.notice = None;
            }
        }
        self
    }
}

pub fn group(
    game: Game,
    status: Option<&Status>,
    snapshot: Option<&Snapshot>,
    failed: bool,
) -> Group {
    let installed = status.is_none_or(|e| e.games.iter().any(|j| j.game == game));
    let out_of_reach = status.is_some_and(|e| !e.is_ready());
    let game_saves = snapshot.and_then(|l| l.games.iter().find(|j| j.game == game));

    if let Some(game_saves) = game_saves.filter(|l| l.interrupted || !l.saves.is_empty()) {
        return with_saves(game_saves);
    }
    if !installed {
        return notice(
            "Não instalado neste celular",
            "Instale e abra o jogo uma vez.",
            "Não instalado",
        );
    }
    let Some(game_saves) = game_saves else {
        return if out_of_reach {
            notice(
                "Ainda não lido",
                "Os saves aparecem quando o acesso voltar.",
                "Ainda não lido",
            )
        } else if failed {
            notice("Não lido", "Toque em Tentar de novo.", "Não lido")
        } else if snapshot.is_some() {
            notice("Não lido", "Toque em Atualizar.", "Não lido")
        } else {
            Group {
                skeleton: true,
                summary: "Lendo".into(),
                ..Group::default()
            }
        };
    };
    let first = game.description().saves.first().map(|saves| saves.kind);
    match (game_saves.folder, first) {
        (FolderState::Failed, _) => Group {
            has_problem: true,
            ..notice(FOLDER_FAILED.0, FOLDER_FAILED.1, FOLDER_FAILED.0)
        },
        (FolderState::Missing, _) => notice(
            "Nenhum save ainda",
            "Abra o jogo uma vez para ele criar a pasta.",
            "Nenhum save",
        ),
        (FolderState::Read, Some(SaveKind::Farm)) => notice(
            "Nenhuma fazenda ainda",
            "O jogo só salva quando você dorme.",
            "Nenhuma fazenda",
        ),
        (FolderState::Read, Some(SaveKind::Character)) => notice(
            "Nenhum personagem ou mundo ainda",
            "O jogo salva quando você sai do mundo.",
            "Nenhum save",
        ),
        (FolderState::Read, Some(SaveKind::Region)) => notice(
            "Nenhuma cidade ainda",
            "Crie uma cidade, saia do jogo e atualize a lista.",
            "Nenhuma cidade",
        ),
        (FolderState::Read, _) => notice(
            "Nenhum save ainda",
            "Jogue um pouco, saia do jogo e atualize a lista.",
            "Nenhum save",
        ),
    }
}

const FOLDER_FAILED: (&str, &str) = ("A pasta não abriu", "Feche o jogo e tente de novo.");
/// Reading again finishes or undoes it, unless its old version was lost.
pub fn interrupted_text(save: &Save) -> String {
    format!(
        "{} pode ter partes de duas versões. Feche o jogo e atualize a lista. Se o aviso continuar, escolha:",
        save.name
    )
}

/// When nothing tells which save it is.
pub const INTERRUPTED: (&str, &str) = (
    "Restauração interrompida",
    "Feche o jogo e atualize a lista antes de abrir de novo. Se o aviso continuar, restaure um backup desse save.",
);

fn notice(title: &'static str, text: &'static str, summary: &str) -> Group {
    Group {
        notice: Some((title, text)),
        summary: summary.into(),
        ..Group::default()
    }
}

fn with_saves(game_saves: &GameSaves) -> Group {
    let problem = if game_saves.interrupted {
        Some(INTERRUPTED)
    } else {
        (game_saves.folder == FolderState::Failed).then_some(FOLDER_FAILED)
    };
    let is_named = |save: &&Save| game_saves.interrupted_saves.contains(&save.id);
    let interrupted: Vec<_> = game_saves.saves.iter().filter(is_named).cloned().collect();
    let warnings = game_saves
        .saves
        .iter()
        .filter(|s| s.warning.is_some())
        .count();
    let total = text::saves(game_saves.saves.len());
    let summary = match (problem, warnings) {
        (Some((title, _)), _) => title.into(),
        (None, 0) => total,
        (None, n) => format!("{total}, {n} com aviso"),
    };
    Group {
        saves: game_saves.saves.clone(),
        notice: problem.filter(|_| interrupted.is_empty()),
        interrupted,
        skeleton: false,
        summary,
        has_problem: problem.is_some() || warnings > 0,
    }
}

/// The steps as the user sees them, including what Android does not let us check.
///
/// All of them are done only when the phone is connected.
pub fn steps(status: &Status, confirmed_wifi: bool) -> [bool; SETUP_STEPS] {
    let [developer, debugging, paired] = status.setup_steps();
    if status.is_ready() {
        return [true; SETUP_STEPS];
    }
    let confirmed = developer && status.wireless_debugging.is_none() && confirmed_wifi;
    [
        developer,
        status.on_wifi && (debugging || confirmed),
        paired && access_gap(status) != Some(AccessGap::NoAnswer),
    ]
}

/// The first step that was done and no longer is.
pub fn undone(before: [bool; SETUP_STEPS], after: [bool; SETUP_STEPS]) -> Option<usize> {
    before
        .into_iter()
        .zip(after)
        .position(|(before, after)| before && !after)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepAction {
    Open(Action),
    Pair,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub title: &'static str,
    pub support: &'static str,
    pub button: &'static str,
    pub action: StepAction,
    /// The user has to say it is done, because Android does not tell.
    pub needs_confirmation: bool,
}

pub fn step(n: usize, status: &Status, undone: bool) -> Step {
    match n {
        0 => Step {
            title: "Ativar as Opções do desenvolvedor",
            support: if undone {
                "Foram desligadas. Ative de novo."
            } else {
                "Toque 7 vezes em Número de compilação."
            },
            button: "Abrir Sobre o telefone",
            action: StepAction::Open(Action::OpenAboutPhone),
            needs_confirmation: false,
        },
        1 => Step {
            title: "Ligar a Depuração por Wi-Fi",
            support: if !status.on_wifi {
                "Conecte primeiro o celular a uma rede Wi-Fi."
            } else if undone || status.access.paired {
                "Foi desligada. Ligue de novo."
            } else {
                "Ligue a chave e volte ao Heimdall."
            },
            button: OPEN_DEBUGGING,
            action: StepAction::Open(Action::OpenWirelessDebugging),
            needs_confirmation: status.on_wifi && status.wireless_debugging.is_none(),
        },
        _ => {
            let again = undone || status.access.paired;
            Step {
                title: "Parear com código",
                support: if status.access.paired {
                    "Já pareado, mas o Android não respondeu."
                } else if undone {
                    "O pareamento foi desfeito."
                } else {
                    "Depois, o Heimdall liga a Depuração por Wi-Fi sozinho quando precisa."
                },
                button: if again { "Parear de novo" } else { "Parear" },
                action: StepAction::Pair,
                needs_confirmation: false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use heimdall_types::{Access, InstalledGame, SaveKind, Warning};

    use super::*;

    fn status(connected: bool, games: &[Game]) -> Status {
        Status {
            access: Access {
                paired: true,
                connected,
            },
            developer_options: true,
            wireless_debugging: Some(true),
            on_wifi: true,
            games: games
                .iter()
                .map(|&game| InstalledGame { game, icon: None })
                .collect(),
        }
    }

    fn save(warning: Option<Warning>) -> Save {
        Save {
            id: "x".into(),
            game: Game::Stardew,
            kind: SaveKind::Farm,
            name: "Cambucá".into(),
            saved_at: 1,
            size: 1,
            details: None,
            warning,
        }
    }

    fn snapshot(folder: FolderState, saves: Vec<Save>) -> Snapshot {
        Snapshot {
            taken_at: 1,
            games: vec![GameSaves {
                game: Game::Stardew,
                folder,
                interrupted: false,
                interrupted_saves: Vec::new(),
                saves,
                untouched: vec![],
            }],
        }
    }

    #[test]
    fn title_counts_the_saves() {
        let e = status(true, &Game::ALL);
        for (n, title) in [
            (0, "Nenhum save neste celular"),
            (1, "1 save neste celular"),
            (4, "4 saves neste celular"),
        ] {
            let l = snapshot(FolderState::Read, vec![save(None); n]);
            let p = panel(Some(&e), Some(&l), None);
            assert_eq!(p.title, title);
            assert_eq!(p.primary, Some(PanelAction::Refresh));
        }
    }

    #[test]
    fn panel_says_it_is_reading_before_the_first_snapshot() {
        let p = panel(Some(&status(true, &Game::ALL)), None, None);
        assert_eq!(p.shape, Some(Shape::Working));
        assert_eq!(p.primary, None);
    }

    #[test]
    fn a_silent_phone_says_the_list_is_old() {
        let l = snapshot(FolderState::Read, vec![save(None)]);
        let e = status(false, &Game::ALL);
        let old = |snapshot| {
            let panel = panel(Some(&e), snapshot, None);
            assert_eq!(panel.title, "O acesso aos saves parou");
            panel.whole_support().unwrap().contains("antiga")
        };
        assert!(old(Some(&l)));
        assert!(!old(None));
    }

    #[test]
    fn each_reason_for_the_silence_has_its_own_way_out() {
        let silent = status(false, &[]);
        let off = Status {
            wireless_debugging: Some(false),
            ..silent.clone()
        };
        let away = Status {
            on_wifi: false,
            ..off.clone()
        };
        let unprepared = Status {
            access: Access::default(),
            ..silent.clone()
        };
        let no_options = Status {
            developer_options: false,
            ..silent.clone()
        };
        for (status, gap, open_step) in [
            (&silent, AccessGap::NoAnswer, 2),
            (&off, AccessGap::DebuggingOff, 1),
            (&away, AccessGap::NoWifi, 1),
            (&unprepared, AccessGap::Unprepared, 2),
            (&no_options, AccessGap::Unprepared, 0),
        ] {
            assert_eq!(access_gap(status), Some(gap));
            assert_eq!(panel(Some(status), None, None).primary, gap.action());
            let open = steps(status, false).iter().position(|done| !done);
            assert_eq!(open, Some(open_step), "{gap:?}");
        }
        let ready = status(true, &[]);
        assert_eq!(access_gap(&ready), None);
        assert_eq!(steps(&ready, false), [true; SETUP_STEPS]);
    }

    #[test]
    fn read_failure_keeps_the_reason_and_offers_a_retry() {
        let failure = Failure::Read("Tempo esgotado.".into());
        let p = panel(Some(&status(true, &[])), None, Some(&failure));
        assert_eq!(p.support.as_deref(), Some("Tempo esgotado."));
        assert_eq!(p.primary, Some(PanelAction::Retry));
    }

    #[test]
    fn no_installed_game_says_what_to_do() {
        let l = snapshot(FolderState::Missing, vec![]);
        let p = panel(Some(&status(true, &[])), Some(&l), None);
        assert_eq!(p.title, "Nenhum jogo instalado");
    }

    #[test]
    fn failed_folder_shows_in_panel_and_group() {
        let e = status(true, &Game::ALL);
        let l = snapshot(FolderState::Failed, vec![]);
        let p = panel(Some(&e), Some(&l), None);
        assert_eq!(p.title, "Os saves não abriram");
        assert_eq!(p.primary, Some(PanelAction::Retry));
        assert!(group(Game::Stardew, Some(&e), Some(&l), false).has_problem);
    }

    #[test]
    fn collapsed_group_counts_warnings() {
        let e = status(true, &Game::ALL);
        let l = snapshot(
            FolderState::Read,
            vec![save(None), save(Some(Warning::Incomplete))],
        );
        let g = group(Game::Stardew, Some(&e), Some(&l), false);
        assert_eq!(g.summary, "2 saves, 1 com aviso");
        assert!(g.has_problem);
    }

    #[test]
    fn an_interrupted_restore_shows_with_or_without_saves() {
        let e = status(true, &Game::ALL);
        for saves in [vec![], vec![save(None)]] {
            let mut l = snapshot(FolderState::Read, saves.clone());
            l.games[0].interrupted = true;
            let g = group(Game::Stardew, Some(&e), Some(&l), false);
            assert_eq!(g.notice, Some(INTERRUPTED));
            assert_eq!(g.summary, INTERRUPTED.0);
            assert_eq!(g.saves, saves);
            assert!(g.has_problem);
        }
    }

    #[test]
    fn the_notice_names_the_save_in_pieces_when_it_is_known() {
        let e = status(true, &Game::ALL);
        let mut l = snapshot(FolderState::Read, vec![save(None)]);
        l.games[0].interrupted = true;
        l.games[0].interrupted_saves = vec!["x".into()];
        let g = group(Game::Stardew, Some(&e), Some(&l), false);
        assert_eq!(g.interrupted, [save(None)]);
        assert_eq!(g.notice, None);
        assert_eq!(g.summary, INTERRUPTED.0);
        assert!(interrupted_text(&g.interrupted[0]).starts_with("Cambucá"));
        // One that is not in the list leaves the notice for the whole game.
        l.games[0].interrupted_saves = vec!["gone".into()];
        let g = group(Game::Stardew, Some(&e), Some(&l), false);
        assert_eq!((g.interrupted, g.notice), (Vec::new(), Some(INTERRUPTED)));
    }

    #[test]
    fn empty_group_explains_why() {
        let e = status(true, &[Game::Stardew]);
        let title = |game, l: Option<&Snapshot>, failed| {
            group(game, Some(&e), l, failed).notice.map(|r| r.0)
        };
        let empty = snapshot(FolderState::Read, vec![]);
        let missing_folder = snapshot(FolderState::Missing, vec![]);
        assert_eq!(
            title(Game::Terraria, Some(&empty), false),
            Some("Não instalado neste celular")
        );
        assert_eq!(
            title(Game::Stardew, Some(&empty), false),
            Some("Nenhuma fazenda ainda")
        );
        assert_eq!(
            title(Game::Stardew, Some(&missing_folder), false),
            Some("Nenhum save ainda")
        );
        assert_eq!(title(Game::Stardew, None, true), Some("Não lido"));
        assert!(group(Game::Stardew, Some(&e), None, false).skeleton);
    }

    #[test]
    fn unreadable_debugging_state_moves_on_once_confirmed() {
        let e = Status {
            access: Access::default(),
            wireless_debugging: None,
            ..status(false, &[])
        };
        assert!(step(1, &e, false).needs_confirmation);
        assert_eq!(steps(&e, false), [true, false, false]);
        assert_eq!(steps(&e, true), [true, true, false]);
        let switched_off = Status {
            wireless_debugging: Some(false),
            ..e.clone()
        };
        assert!(!steps(&switched_off, true)[1]);
        let away = Status {
            on_wifi: false,
            ..e
        };
        assert!(!steps(&away, true)[1]);
        assert!(!step(1, &away, false).needs_confirmation);
    }

    #[test]
    fn a_paired_phone_is_asked_to_pair_again() {
        let silent = status(false, &[]);
        assert_eq!(step(2, &silent, false).button, "Parear de novo");
        let fresh = Status {
            access: Access::default(),
            ..silent
        };
        assert_eq!(step(2, &fresh, false).button, "Parear");
        assert_eq!(step(2, &fresh, false).action, StepAction::Pair);
    }

    #[test]
    fn undone_step_is_the_first_that_fell() {
        let everything = [true; SETUP_STEPS];
        assert_eq!(undone(everything, everything), None);
        assert_eq!(undone(everything, [true, false, false]), Some(1));
        assert_eq!(undone([false; SETUP_STEPS], everything), None);
    }
}
