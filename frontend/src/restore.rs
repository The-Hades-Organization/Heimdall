//! The dialog that confirms a restore, waits for it and explains a failure.

use heimdall_types::{Game, RestoreFailure};
use leptos::html;
use leptos::prelude::*;

use crate::app::{App, hold_focus};
use crate::icons::{Icon, draw};

/// Everything the dialog says, fixed when it opens so a reload cannot change it midway.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub backup_id: String,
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

impl Stage {
    fn text(&self, request: &Request) -> (String, String) {
        let name = &request.save_name;
        let game = request.game.name();
        match self {
            Self::Asking => (
                format!("Restaurar {name}?"),
                request.question.clone().unwrap_or_default(),
            ),
            Self::Running | Self::Done => (
                format!("Restaurando {name}"),
                format!("Não feche o Heimdall nem abra o {game}."),
            ),
            Self::Failed(RestoreFailure::Unchanged(reason)) => {
                ("O save não mudou".into(), reason.clone())
            }
            Self::Failed(RestoreFailure::Unsure(reason)) => {
                ("O save pode ter mudado".into(), reason.clone())
            }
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
    let request = StoredValue::new(request);
    let text = Memo::new(move |_| {
        app.restore_stage
            .with(|stage| request.with_value(|request| stage.text(request)))
    });
    let running =
        Memo::new(move |_| matches!(app.restore_stage.get(), Stage::Running | Stage::Done));
    let failed = Memo::new(move |_| matches!(app.restore_stage.get(), Stage::Failed(_)));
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
                        {move || if failed.get() { "Fechar" } else { "Cancelar" }}
                    </button>
                </Show>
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
                                draw(Icon::Restore).into_any()
                            }
                        }}
                        <span>
                            {move || {
                                if running.get() {
                                    "Restaurando"
                                } else if failed.get() {
                                    "Tentar de novo"
                                } else {
                                    "Restaurar"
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
            backup_id: "1".into(),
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
}
