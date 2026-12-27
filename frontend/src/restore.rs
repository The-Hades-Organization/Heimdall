//! The dialog that confirms a restore, or that a save is good, waits for it and explains a
//! failure.

use heimdall_types::{Game, RestoreFailure, Save};
use heimdall_view::text::close_label;
use leptos::html;
use leptos::prelude::*;

use crate::app::{App, hold_focus};
use crate::icons::{Icon, draw};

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

    /// The button that goes on, in the order: asking, running.
    fn button(&self) -> (Icon, &'static str, &'static str) {
        match self.errand {
            Errand::Restore(_) => (Icon::Restore, "Restaurar", "Restaurando"),
            Errand::Accept(_) => (Icon::Check, ACCEPT, "Guardando"),
        }
    }
}

impl Stage {
    fn text(&self, request: &Request) -> (String, String) {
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

    fn open_game(&self) -> Option<Game> {
        match self {
            Self::Failed(RestoreFailure::GameOpen { game, .. }) => Some(*game),
            _ => None,
        }
    }

    /// Repeating blindly could undo what the first attempt did.
    fn can_run(&self) -> bool {
        !matches!(self, Self::Failed(RestoreFailure::Unsure(_)))
    }
}

#[component]
pub fn RestoreDialog(request: Request) -> impl IntoView {
    let app = expect_context::<App>();
    let dialog = NodeRef::<html::Div>::new();
    hold_focus(dialog);
    let (icon, ask, doing) = request.button();
    let request = StoredValue::new(request);
    let text = Memo::new(move |_| {
        app.restore_stage
            .with(|stage| request.with_value(|request| stage.text(request)))
    });
    let running =
        Memo::new(move |_| matches!(app.restore_stage.get(), Stage::Running | Stage::Done));
    let failed = Memo::new(move |_| matches!(app.restore_stage.get(), Stage::Failed(_)));
    let open_game = Memo::new(move |_| app.restore_stage.with(Stage::open_game));
    let can_run = Memo::new(move |_| app.restore_stage.with(Stage::can_run));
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
    view! {
        <button class="scrim" aria-label="Fechar" tabindex="-1" on:click=move |_| app.close()></button>
        <div
            class="dialog"
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="restore-title"
            aria-describedby="restore-text"
            aria-busy=move || running.get().to_string()
            tabindex="-1"
            node_ref=dialog
        >
            <div aria-live="polite">
                <h2 id="restore-title" class="headline-small">
                    {move || text.with(|t| t.0.clone())}
                </h2>
                <p id="restore-text" class="body-medium">
                    {move || text.with(|t| t.1.clone())}
                </p>
            </div>
            <div class="choices">
                <Show when=move || !running.get()>
                    <button class="text-button label-large pressable" on:click=move |_| app.close()>
                        {move || if failed.get() { "Voltar" } else { "Cancelar" }}
                    </button>
                </Show>
                {move || {
                    open_game
                        .get()
                        .map(|game| {
                            view! {
                                <button
                                    class="text-button label-large pressable"
                                    aria-haspopup="dialog"
                                    on:click=move |_| app.ask_close_game(game, true)
                                >
                                    {draw(Icon::Stop)}
                                    <span>{close_label(game)}</span>
                                </button>
                            }
                        })
                }}
                <Show when=move || can_run.get()>
                    <button
                        class="text-button label-large pressable"
                        aria-disabled=move || running.get().then_some("true")
                        on:click=move |_| app.restore(request.get_value())
                    >
                        {move || {
                            if running.get() {
                                view! { <i class="spinner"></i> }.into_any()
                            } else {
                                draw(icon).into_any()
                            }
                        }}
                        <span>
                            {move || {
                                if running.get() {
                                    doing
                                } else if failed.get() {
                                    "Tentar de novo"
                                } else {
                                    ask
                                }
                            }}
                        </span>
                    </button>
                </Show>
            </div>
        </div>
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
}
