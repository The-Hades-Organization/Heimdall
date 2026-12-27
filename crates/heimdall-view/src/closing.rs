//! Closing a game that is still running on this phone, only when the person asks.

use heimdall_types::Game;

use crate::icons::Icon;
use crate::text::close_label;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Closing {
    #[default]
    Asking,
    Running,
    Failed(String),
}

impl Closing {
    /// Title and text of the dialog.
    pub fn text(&self, game: Game) -> (String, String) {
        let name = game.name();
        match self {
            Self::Asking => (
                format!("Fechar o {name}?"),
                "O que não foi salvo no jogo se perde.".into(),
            ),
            Self::Running => (format!("Fechando o {name}"), String::new()),
            Self::Failed(reason) => (format!("O {name} não fechou"), reason.clone()),
        }
    }

    /// Of the button that goes on.
    pub fn answer(&self, game: Game) -> (Icon, String) {
        match self {
            Self::Asking | Self::Running => (Icon::Stop, close_label(game)),
            Self::Failed(_) => (Icon::Open, "Abrir informações do jogo".into()),
        }
    }
}

pub fn closed(game: Game) -> String {
    format!("{} fechado", game.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_warns_about_what_is_lost_and_a_failure_says_why() {
        let (title, text) = Closing::Asking.text(Game::Terraria);
        assert_eq!(title, "Fechar o Terraria?");
        assert_eq!(text, "O que não foi salvo no jogo se perde.");
        let failed = Closing::Failed("Motivo.".into());
        assert_eq!(
            failed.text(Game::Terraria),
            ("O Terraria não fechou".into(), "Motivo.".into())
        );
        assert_eq!(failed.answer(Game::Terraria).0, Icon::Open);
    }
}
