//! What the dialog that confirms a restore, or that a save is good, says and offers.

use heimdall_types::{Backup, Game, RestoreFailure, Save};

use crate::compare::undo_question;
use crate::icons::Icon;
use crate::text::{self, Current, Moment};

/// The same words in the notice and in the dialog it opens.
pub const ACCEPT: &str = "O save está certo";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Errand {
    /// Puts this backup back in place.
    Restore(String),
    /// Takes the save with this id, left in pieces, for a good one.
    Accept(String),
}

/// Everything the dialog says, fixed when it opens so a reload cannot change it midway.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub errand: Errand,
    pub save_name: String,
    pub game: Game,
    /// `None` when undoing, which was already a choice and is not asked again.
    pub question: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Asking,
    Running,
    /// Only until the dialog finishes closing.
    Done,
    Failed(RestoreFailure),
}

impl Request {
    /// The person says that `save` is good, after seeing it in the game.
    pub fn accept(save: &Save) -> Self {
        let game = save.game.name();
        Self {
            errand: Errand::Accept(save.id.clone()),
            save_name: save.name.clone(),
            game: save.game,
            question: Some(format!(
                "Antes, abra o {game} e confira este save. Depois feche o jogo e volte aqui. \
                 O Heimdall guarda uma cópia e tira o aviso."
            )),
        }
    }

    /// Asks before putting back a copy whose save is now called `save_name`. `moment_of`
    /// converts to the time zone of the phone.
    pub fn restore(
        backup: &Backup,
        save_name: String,
        current: Current,
        now: u64,
        moment_of: impl Fn(u64) -> Moment,
    ) -> Self {
        Self {
            errand: Errand::Restore(backup.id.clone()),
            save_name,
            game: backup.save.game,
            question: Some(text::restore_question(
                backup,
                moment_of(backup.created_at),
                moment_of(now),
                current,
            )),
        }
    }

    /// Asks before going back to the version that a copy of `save` replaced here.
    pub fn undo_copy(
        backup_id: &str,
        save: &Save,
        backups: &[Backup],
        now: u64,
        moment_of: impl Fn(u64) -> Moment,
    ) -> Self {
        let backup = backups.iter().find(|backup| backup.id == backup_id);
        let question = undo_question(backup, save, moment_of(now), moment_of);
        Self {
            errand: Errand::Restore(backup_id.into()),
            save_name: save.name.clone(),
            game: save.game,
            question: Some(question),
        }
    }

    /// The save that this is about, unless the backup is not listed any more.
    pub fn save_id<'a>(&'a self, backups: &'a [Backup]) -> Option<&'a str> {
        match &self.errand {
            Errand::Accept(save_id) => Some(save_id),
            Errand::Restore(backup_id) => {
                let backup = backups.iter().find(|backup| backup.id == *backup_id)?;
                Some(&backup.save.id)
            }
        }
    }

    /// What to say once it is done.
    pub fn done(&self) -> String {
        let name = &self.save_name;
        match self.errand {
            Errand::Accept(_) => format!("Aviso de {name} resolvido"),
            Errand::Restore(_) if self.question.is_none() => {
                format!("Restauração de {name} desfeita")
            }
            Errand::Restore(_) => format!("Backup de {name} restaurado"),
        }
    }

    /// Undoing twice would go back and forth, and there may be nothing to go back to.
    pub fn undo(self, replaced: Option<String>) -> Option<Self> {
        self.question.as_ref()?;
        Some(Self {
            errand: Errand::Restore(replaced?),
            question: None,
            ..self
        })
    }

    /// The button that goes on, in the order: asking, running.
    fn button(&self) -> (Icon, &'static str, &'static str) {
        match self.errand {
            Errand::Restore(_) => (Icon::Restore, "Restaurar", "Restaurando"),
            Errand::Accept(_) => (Icon::Check, ACCEPT, "Guardando"),
        }
    }
}

impl Stage {
    /// Nothing may close the dialog.
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running | Self::Done)
    }

    pub fn has_failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }

    /// The button that leaves things as they are.
    pub fn leave(&self) -> &'static str {
        if self.has_failed() {
            "Voltar"
        } else {
            "Cancelar"
        }
    }

    /// The button that goes on. `None` when there is no going on.
    pub fn go_on(&self, request: &Request) -> Option<(Icon, &'static str)> {
        let (icon, ask, doing) = request.button();
        self.can_run().then_some(match self {
            Self::Asking => (icon, ask),
            Self::Running | Self::Done => (icon, doing),
            Self::Failed(_) => (icon, "Tentar de novo"),
        })
    }

    /// The title and the text of the dialog.
    pub fn text(&self, request: &Request) -> (String, String) {
        let name = &request.save_name;
        let game = request.game.name();
        let is_accepting = matches!(request.errand, Errand::Accept(_));
        match self {
            Self::Asking if is_accepting => (
                format!("{name} está certo?"),
                request.question.clone().unwrap_or_default(),
            ),
            Self::Running | Self::Done if is_accepting => (
                format!("Guardando uma cópia de {name}"),
                format!("Não feche o Heimdall nem abra o {game}."),
            ),
            Self::Failed(
                RestoreFailure::Unchanged(reason) | RestoreFailure::GameOpen { reason, .. },
            ) if is_accepting => ("O aviso continua".into(), reason.clone()),
            Self::Asking => (
                format!("Restaurar {name}?"),
                request.question.clone().unwrap_or_default(),
            ),
            Self::Running | Self::Done => (
                format!("Restaurando {name}"),
                format!("Não feche o Heimdall nem abra o {game}."),
            ),
            Self::Failed(
                RestoreFailure::Unchanged(reason) | RestoreFailure::GameOpen { reason, .. },
            ) => ("O save não mudou".into(), reason.clone()),
            Self::Failed(RestoreFailure::Unsure(reason)) => {
                ("O save pode ter mudado".into(), reason.clone())
            }
        }
    }

    /// What to close before trying again.
    pub fn open_game(&self) -> Option<Game> {
        match self {
            Self::Failed(RestoreFailure::GameOpen { game, .. }) => Some(*game),
            _ => None,
        }
    }

    /// Repeating blindly could undo what the first attempt did.
    pub fn can_run(&self) -> bool {
        !matches!(self, Self::Failed(RestoreFailure::Unsure(_)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_failure_that_changed_nothing_can_be_repeated() {
        let request = Request {
            errand: Errand::Restore("1".into()),
            save_name: "Vale Torto".into(),
            game: Game::Terraria,
            question: None,
        };
        for (failure, title, can_run) in [
            (
                RestoreFailure::Unchanged("reason".into()),
                "O save não mudou",
                true,
            ),
            (
                RestoreFailure::GameOpen {
                    game: Game::Terraria,
                    reason: "reason".into(),
                },
                "O save não mudou",
                true,
            ),
            (
                RestoreFailure::Unsure("reason".into()),
                "O save pode ter mudado",
                false,
            ),
        ] {
            let stage = Stage::Failed(failure);
            assert_eq!(stage.text(&request), (title.into(), "reason".into()));
            assert_eq!(stage.can_run(), can_run);
        }
    }

    #[test]
    fn accepting_asks_for_a_look_in_the_game_first_and_promises_a_copy() {
        let request = Request::accept(&Save {
            id: "a".into(),
            game: Game::Terraria,
            kind: heimdall_types::SaveKind::Character,
            name: "Ravena".into(),
            saved_at: 1,
            size: 1,
            details: None,
            warning: None,
        });
        let (title, text) = Stage::Asking.text(&request);
        assert_eq!(title, "Ravena está certo?");
        for part in ["abra o Terraria", "feche o jogo", "guarda uma cópia"] {
            assert!(text.contains(part), "{part}");
        }
        let failed = Stage::Failed(RestoreFailure::Unchanged("reason".into()));
        assert_eq!(failed.text(&request).0, "O aviso continua");
        assert!(failed.can_run());
    }

    #[test]
    fn only_a_restore_that_replaced_something_can_be_undone_and_once() {
        let asked = Request {
            errand: Errand::Restore("1".into()),
            save_name: "Vale Torto".into(),
            game: Game::Terraria,
            question: Some("?".into()),
        };
        assert_eq!(asked.done(), "Backup de Vale Torto restaurado");
        assert_eq!(asked.clone().undo(None), None);
        let undo = asked.undo(Some("2".into())).unwrap();
        assert_eq!(undo.errand, Errand::Restore("2".into()));
        assert_eq!(undo.done(), "Restauração de Vale Torto desfeita");
        assert_eq!(undo.undo(Some("3".into())), None);
    }

    #[test]
    fn the_buttons_follow_the_stage() {
        let request = Request {
            errand: Errand::Restore("1".into()),
            save_name: "Vale Torto".into(),
            game: Game::Terraria,
            question: None,
        };
        let labels = |stage: Stage| (stage.leave(), stage.go_on(&request).map(|b| b.1));
        assert_eq!(labels(Stage::Asking), ("Cancelar", Some("Restaurar")));
        let unchanged = Stage::Failed(RestoreFailure::Unchanged("reason".into()));
        assert_eq!(labels(unchanged), ("Voltar", Some("Tentar de novo")));
        let unsure = Stage::Failed(RestoreFailure::Unsure("reason".into()));
        assert_eq!(labels(unsure), ("Voltar", None));
        assert!(Stage::Running.is_running());
    }
}
