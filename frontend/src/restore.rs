//! The dialog that confirms a restore, or that a save is good, waits for it and explains a
//! failure.

use heimdall_view::restore::{Request, Stage};
use heimdall_view::text::close_label;
use leptos::html;
use leptos::prelude::*;

use crate::app::{App, hold_focus};
use crate::icons::{Icon, draw};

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
    let running = Memo::new(move |_| app.restore_stage.with(Stage::is_running));
    let failed = Memo::new(move |_| app.restore_stage.with(Stage::has_failed));
    let open_game = Memo::new(move |_| app.restore_stage.with(Stage::open_game));
    let go_on = Memo::new(move |_| {
        app.restore_stage
            .with(|stage| request.with_value(|request| stage.go_on(request)))
    });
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
                        {move || app.restore_stage.with(Stage::leave)}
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
                <Show when=move || go_on.with(Option::is_some)>
                    <button
                        class="text-button label-large pressable"
                        aria-disabled=move || running.get().then_some("true")
                        on:click=move |_| app.restore(request.get_value())
                    >
                        {move || {
                            if running.get() {
                                view! { <i class="spinner"></i> }.into_any()
                            } else {
                                go_on.get().map(|(icon, _)| draw(icon)).into_any()
                            }
                        }}
                        <span>{move || go_on.get().map(|(_, label)| label)}</span>
                    </button>
                </Show>
            </div>
        </div>
    }
}
