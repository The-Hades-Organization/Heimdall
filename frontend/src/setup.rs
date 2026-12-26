//! The five steps that let Heimdall reach the saves.

use std::time::Duration;

use heimdall_types::{SETUP_STEPS, Status};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::app::{App, Layer, Sheet};
use crate::icons::{Icon, draw};
use crate::panel::{self, Failure, PanelAction, Step};

/// The opening step stays hidden, and refuses focus, until its transition starts.
const STEP_VISIBLE: Duration = Duration::from_millis(60);

#[component]
pub fn Setup() -> impl IntoView {
    let app = expect_context::<App>();
    let steps = Memo::new(move |_| app.steps());
    let done_count = move || steps.get().into_iter().filter(|ok| *ok).count();
    let current = Memo::new(move |_| steps.get().iter().position(|ok| !ok));
    let finished = move || current.get().is_none();
    let only_restart = Memo::new(move |_| {
        app.status.with(|e| {
            e.as_ref()
                .is_some_and(|e| panel::only_needs_restart(e, app.was_ready.get()))
        })
    });
    let title = move || {
        if finished() {
            "Celular pronto"
        } else if only_restart.get() {
            "Iniciar o Shizuku"
        } else {
            "Preparar este celular"
        }
    };
    let progress = move || {
        if finished() {
            format!("Todas as {SETUP_STEPS} etapas concluídas")
        } else {
            format!("{} de {SETUP_STEPS} etapas concluídas", done_count())
        }
    };
    let undone_label = move || {
        app.undone.get().map_or(String::new(), |n| {
            format!("Etapa desfeita: {}. ", step(app, n).title)
        })
    };

    Effect::new(move |before: Option<Option<usize>>| {
        let now = current.get();
        if before.is_some_and(|before| before != now) {
            set_timeout(restore_focus, STEP_VISIBLE);
        }
        now
    });

    view! {
        <main class="screen setup">
            <header class="top-bar large" class:root=move || app.setup_is_root()>
                <Show when=move || !app.setup_is_root()>
                    <button class="icon-button pressable" aria-label="Voltar" on:click=move |_| app.close()>
                        {draw(Icon::Back)}
                    </button>
                </Show>
                <div class="heading">
                    <h1 class="headline-medium" tabindex="-1">
                        {title}
                    </h1>
                    <div
                        class="progress"
                        class:complete=finished
                        role="progressbar"
                        aria-label="Preparo do celular"
                        aria-valuemin="0"
                        aria-valuemax=SETUP_STEPS
                        aria-valuenow=done_count
                        aria-valuetext=progress
                    >
                        {(0..SETUP_STEPS)
                            .map(|n| view! { <i class:done=move || steps.get()[n]></i> })
                            .collect_view()}
                    </div>
                    <p class="body-medium tabular" aria-hidden="true">
                        {move || format!("{} de {SETUP_STEPS}", done_count())}
                    </p>
                    <p class="sr-only" role="status">
                        {undone_label}
                        {progress}
                    </p>
                </div>
            </header>
            <div class="scroll">
                <CheckFailure />
                <ol class="steps">
                    {(0..SETUP_STEPS).map(|n| view! { <StepRow n steps current /> }).collect_view()}
                </ol>
                <Show
                    when=finished
                    fallback=move || {
                        view! {
                            <div class="help">
                                <button
                                    class="text-button title-medium pressable"
                                    on:click=move |_| app.open(Layer::Sheet(Sheet::HowTo))
                                >
                                    {draw(Icon::Help)}
                                    <span>"Como fazer"</span>
                                </button>
                            </div>
                        }
                    }
                >
                    <div class="actions">
                        <button class="button title-medium pressable filled" on:click=move |_| app.show_saves()>
                            <span>"Ver os saves"</span>
                        </button>
                    </div>
                </Show>
            </div>
        </main>
    }
}

/// Without this, a failed check after coming back would leave the step stuck in silence.
#[component]
fn CheckFailure() -> impl IntoView {
    let app = expect_context::<App>();
    let reason = Memo::new(move |_| {
        app.failure.with(|failure| match failure {
            Some(Failure::Status(reason)) => Some(reason.clone()),
            Some(Failure::Read(_)) | None => None,
        })
    });
    let busy = move || app.busy.get();
    view! {
        <div role="status">
            {move || {
                reason
                    .get()
                    .map(|reason| {
                        view! {
                            <div class="check-failure">
                                <p class="title-medium">"O Android não respondeu"</p>
                                <p class="body-medium">{reason}</p>
                                <button
                                    class="text-button title-medium pressable"
                                    aria-disabled=move || busy().then_some("true")
                                    on:click=move |_| {
                                        if !app.busy.get_untracked() {
                                            app.reload(true);
                                        }
                                    }
                                >
                                    {move || {
                                        if busy() {
                                            view! { <i class="spinner"></i> }.into_any()
                                        } else {
                                            draw(PanelAction::Retry.icon()).into_any()
                                        }
                                    }}
                                    <span>{PanelAction::Retry.label()}</span>
                                </button>
                            </div>
                        }
                    })
            }}
        </div>
    }
}

fn step(app: App, n: usize) -> Step {
    let undone = app.undone.get() == Some(n);
    app.status.with(|status| {
        let default_status = Status::default();
        panel::step(
            n,
            status.as_ref().unwrap_or(&default_status),
            undone,
            app.was_ready.get(),
        )
    })
}

#[component]
fn StepRow(
    n: usize,
    steps: Memo<[bool; SETUP_STEPS]>,
    current: Memo<Option<usize>>,
) -> impl IntoView {
    let app = expect_context::<App>();
    let done = move || steps.get()[n];
    let is_open = Memo::new(move |_| current.get() == Some(n));
    let step = Memo::new(move |_| step(app, n));
    let waiting = move || is_open.get() && app.waiting.get();
    view! {
        <li
            class="step"
            class:done=done
            class:current=move || is_open.get()
            aria-current=move || is_open.get().then_some("step")
        >
            <span class="marker label-large">
                <span class="number">{n + 1}</span>
                {draw(Icon::Check)}
                {move || done().then(|| view! { <span class="sr-only">"Concluída"</span> })}
            </span>
            <div class="content">
                <p class=move || if is_open.get() { "title-medium" } else { "body-large" }>
                    {move || step.get().title}
                </p>
                <div class="fold" inert=move || !is_open.get()>
                    <div>
                        {move || {
                            step.get().support.map(|support| view! { <p class="body-medium">{support}</p> })
                        }}
                        <button
                            class="button title-medium pressable filled"
                            aria-disabled=move || waiting().then_some("true")
                            on:click=move |_| {
                                if !waiting() {
                                    app.perform(step.get().action);
                                }
                            }
                        >
                            {move || {
                                if waiting() {
                                    view! { <i class="spinner"></i> }.into_any()
                                } else if n + 1 == SETUP_STEPS
                                    && step.get().action == heimdall_types::Action::RequestShizukuPermission
                                {
                                    draw(Icon::Key).into_any()
                                } else {
                                    draw(Icon::Open).into_any()
                                }
                            }}
                            <span>
                                {move || {
                                    if waiting() {
                                        "Esperando você voltar"
                                    } else {
                                        step.get().button
                                    }
                                }}
                            </span>
                        </button>
                        <Show when=move || step.get().needs_confirmation>
                            <button
                                class="text-button title-medium pressable"
                                on:click=move |_| app.confirmed_wifi.set(true)
                            >
                                {draw(Icon::Check)}
                                <span>"Já liguei"</span>
                            </button>
                        </Show>
                    </div>
                </div>
            </div>
        </li>
    }
}

/// The step that closed took focus with it, so focus moves to the next button.
fn restore_focus() {
    let lost = document()
        .active_element()
        .is_none_or(|e| e.tag_name() == "BODY" || e.closest("[inert]").ok().flatten().is_some());
    if !lost {
        return;
    }
    if let Some(button) = document()
        .query_selector(".step.current .button, .setup .actions .button")
        .ok()
        .flatten()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
    {
        // A button that left the screen cannot take focus, and there is nothing to do about it.
        button.focus().ok();
    }
}
