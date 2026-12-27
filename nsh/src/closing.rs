//! The words of the dialog that closes a game still running on this phone.
//!
//! Copied from `frontend/src/closing.rs`, where they live beside the view.

use heimdall_types::Game;

pub fn close_label(game: Game) -> String {
    format!("Fechar o {}", game.name())
}

pub fn question(game: Game) -> (String, &'static str) {
    (
        format!("Fechar o {}?", game.name()),
        "O que não foi salvo no jogo se perde.",
    )
}
