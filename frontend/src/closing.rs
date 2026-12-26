//! The dialog that closes a game still running on this phone, only when the person asks.

use heimdall_types::{Action, Game};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::{App, Layer, hold_focus};
use crate::bridge;
use crate::icons::{Icon, draw};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Closing {
    #[default]
    Asking,
    Running,
    Failed(String),
}

impl Closing {
    fn text(&self, game: Game) -> (String, String) {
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
}

pub fn close_label(game: Game) -> String {
    format!("Fechar o {}", game.name())
}

impl App {
    /// `over_dialog` takes the place of the dialog that told about the open game.
    pub fn ask_close_game(self, game: Game, over_dialog: bool) {
        if self.blocked_by_copy() {
            return;
        }
        self.closing.set(Closing::Asking);
        if over_dialog {
            self.replace_top(Layer::CloseGame(game));
        } else {
            self.open(Layer::CloseGame(game));
        }
    }

    /// What the person was doing is not repeated: they may want to look first.
    fn close_game(self, game: Game) {
        if self.closing.with_untracked(|c| *c == Closing::Running) {
            return;
        }
        self.closing.set(Closing::Running);
        spawn_local(async move {
            let result = bridge::close_game(game).await;
            let is_open = untrack(|| self.top()) == Some(Layer::CloseGame(game));
            match result {
                Ok(()) => {
                    self.closing.set(Closing::Asking);
                    if is_open {
                        self.close();
                    }
                    self.notify(format!("{} fechado", game.name()));
                }
                Err(reason) => {
                    if !is_open {
                        self.notify(reason.clone());
                    }
                    self.closing.set(Closing::Failed(reason));
                }
            }
            // The game may have saved on its way out.
            self.reload(false);
        });
    }

    /// Coming back to the app reads everything again.
    fn open_game_info(self, game: Game) {
        self.close();
        self.perform(Action::OpenGameInfo(game));
    }
}

#[component]
pub fn CloseGameDialog(game: Game) -> impl IntoView {
    let app = expect_context::<App>();
    let dialog = NodeRef::<html::Div>::new();
    hold_focus(dialog);
    let text = Memo::new(move |_| app.closing.with(|closing| closing.text(game)));
    let running = Memo::new(move |_| app.closing.with(|c| *c == Closing::Running));
    let failed = Memo::new(move |_| app.closing.with(|c| matches!(c, Closing::Failed(_))));
    // The pressed button may be gone in the next stage.
    Effect::new(move |before: Option<bool>| {
        let failed = failed.get();
        if failed
            && before == Some(false)
            && let Some(dialog) = dialog.get_untracked()
        {
            // The dialog is on screen and has a tabindex.
            dialog.focus().ok();
        }
        failed
    });
    let proceed = move |_| {
        if failed.get_untracked() {
            app.open_game_info(game);
        } else {
            app.close_game(game);
        }
    };
    view! {
        <button class="scrim" aria-label="Voltar" tabindex="-1" on:click=move |_| app.close()></button>
        <div
            class="dialog"
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="closing-title"
            aria-describedby="closing-text"
            aria-busy=move || running.get().to_string()
            tabindex="-1"
            node_ref=dialog
        >
            <div aria-live="polite">
                <h2 id="closing-title" class="headline-small">
                    {move || text.with(|t| t.0.clone())}
                </h2>
                <p id="closing-text" class="body-medium">
                    {move || text.with(|t| t.1.clone())}
                </p>
            </div>
            <div class="choices">
                <button class="text-button label-large pressable" on:click=move |_| app.close()>
                    "Cancelar"
                </button>
                <button
                    class="text-button label-large pressable"
                    aria-disabled=move || running.get().then_some("true")
                    on:click=proceed
                >
                    {move || {
                        if running.get() {
                            view! { <i class="spinner"></i> }.into_any()
                        } else if failed.get() {
                            draw(Icon::Open).into_any()
                        } else {
                            draw(Icon::Stop).into_any()
                        }
                    }}
                    <span>
                        {move || {
                            if failed.get() {
                                "Abrir informações do jogo".into()
                            } else {
                                close_label(game)
                            }
                        }}
                    </span>
                </button>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_warns_about_what_is_lost_and_a_failure_says_why() {
        let (title, text) = Closing::Asking.text(Game::Terraria);
        assert_eq!(title, "Fechar o Terraria?");
        assert_eq!(text, "O que não foi salvo no jogo se perde.");
        let failed = Closing::Failed("Motivo.".into()).text(Game::Terraria);
        assert_eq!(failed, ("O Terraria não fechou".into(), "Motivo.".into()));
    }
}
