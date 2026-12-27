//! The steps that let Heimdall reach the saves.

use std::time::Duration;

use heimdall_types::{Action, SETUP_STEPS, Status};
use heimdall_view::problem::Problem;
use heimdall_view::setup::{self as view, CodePairing, PAIRING_STEP};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::app::{App, Layer, Sheet};
use crate::icons::{Icon, draw};
use crate::panel::{self, AccessGap, PanelAction, Step, StepAction};
use crate::problem::ProblemCard;

/// The opening step stays hidden, and refuses focus, until its transition starts.
const STEP_VISIBLE: Duration = Duration::from_millis(60);
#[component]
pub fn Setup() -> impl IntoView {
    let app = expect_context::<App>();
    let steps = Memo::new(move |_| app.steps());
    let done_count = move || view::count(steps.get());
    let gap = Memo::new(move |_| app.status.with(|status| view::gap(status.as_ref())));
    let finished = move || gap.get().is_none();
    let current = Memo::new(move |_| {
        app.code_pairing
            .with(|pairing| view::current_step(gap.get(), pairing, steps.get()))
    });
    let title = move || view::title(gap.get());
    let progress = move || view::spoken_progress(gap.get(), steps.get());
    let undone_label = move || {
        app.undone
            .get()
            .map_or(String::new(), |n| view::undone_label(&step(app, n)))
    };

    Effect::new(move |before: Option<(Option<usize>, CodePairing)>| {
        let now = (current.get(), app.code_pairing.get());
        if before.as_ref().is_some_and(|before| *before != now) {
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
                                    <span>{view::HOW_TO.title}</span>
                                </button>
                            </div>
                        }
                    }
                >
                    <div class="actions">
                        <Show when=move || app.link.is_unpaired()>
                            <button
                                class="button title-medium pressable filled"
                                on:click=move |_| {
                                    app.show_saves();
                                    app.open_pairing(false);
                                }
                            >
                                {draw(Icon::QrCode)}
                                <span>{PanelAction::Pair.label()}</span>
                            </button>
                        </Show>
                        <button
                            class="title-medium pressable"
                            class:button=move || !app.link.is_unpaired()
                            class:filled=move || !app.link.is_unpaired()
                            class:text-button=move || app.link.is_unpaired()
                            on:click=move |_| app.show_saves()
                        >
                            <span>{view::SEE_SAVES}</span>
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
    let problem = Memo::new(move |_| app.failure.with(|f| f.as_ref().and_then(Problem::status)));
    view! { <ProblemCard problem busy=app.busy /> }
}

fn step(app: App, n: usize) -> Step {
    let undone = app.undone.get() == Some(n);
    app.status.with(|status| {
        let default_status = Status::default();
        panel::step(n, status.as_ref().unwrap_or(&default_status), undone)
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
                        {if n == PAIRING_STEP {
                            view! { <PairingStep step /> }.into_any()
                        } else {
                            view! { <SystemStep step is_open /> }.into_any()
                        }}
                    </div>
                </div>
            </div>
        </li>
    }
}

/// Done in a screen of Android.
#[component]
fn SystemStep(step: Memo<Step>, is_open: Memo<bool>) -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <p class="body-medium">{move || step.get().support}</p>
        {move || match step.get().action {
            StepAction::Open(action) => {
                let label = step.get().button;
                Some(view! { <OpenButton action label is_open /> })
            }
            StepAction::Pair => None,
        }}
        <Show when=move || step.get().needs_confirmation>
            <button
                class="text-button title-medium pressable"
                on:click=move |_| app.confirmed_wifi.set(true)
            >
                {draw(Icon::Check)}
                <span>{view::CONFIRM}</span>
            </button>
        </Show>
    }
}

#[component]
fn OpenButton(
    action: Action,
    label: &'static str,
    #[prop(into)] is_open: Signal<bool>,
) -> impl IntoView {
    let app = expect_context::<App>();
    let waiting = move || is_open.get() && app.waiting.get();
    view! {
        <button
            class="button title-medium pressable filled"
            aria-disabled=move || waiting().then_some("true")
            on:click=move |_| {
                if !untrack(waiting) {
                    app.perform(action);
                }
            }
        >
            {move || {
                if waiting() {
                    view! { <i class="spinner"></i> }.into_any()
                } else {
                    draw(Icon::Open).into_any()
                }
            }}
            <span>{move || if waiting() { view::AWAY } else { label }}</span>
        </button>
    }
}

#[component]
fn PairingStep(step: Memo<Step>) -> impl IntoView {
    let app = expect_context::<App>();
    let failure = move || {
        app.code_pairing.with(|pairing| match pairing {
            CodePairing::Failed(reason) => Some(reason.clone()),
            CodePairing::Idle
            | CodePairing::Preparing
            | CodePairing::Waiting
            | CodePairing::Checking => None,
        })
    };
    let no_answer = Memo::new(move |_| {
        app.status
            .with(|status| status.as_ref().and_then(panel::access_gap) == Some(AccessGap::NoAnswer))
    });
    view! {
        <div role="status">
            {move || {
                failure()
                    .map(|reason| {
                        view! { <p class="failure-note body-medium">{draw(Icon::Error)} <span>{reason}</span></p> }
                    })
            }}
            <Show when=move || app.code_pairing.with(|p| *p == CodePairing::Preparing)>
                <p class="under-way title-medium">
                    <i class="spinner"></i>
                    {view::PREPARING}
                </p>
            </Show>
            <Show when=move || app.code_pairing.with(|p| *p == CodePairing::Checking)>
                <p class="under-way title-medium">
                    <i class="spinner"></i>
                    {view::CHECKING}
                </p>
            </Show>
        </div>
        <Show when=move || app.code_pairing.with(|p| *p == CodePairing::Waiting)>
            <CodeGuide />
            <OpenButton
                action=Action::OpenWirelessDebugging
                label=panel::OPEN_DEBUGGING
                is_open=true
            />
        </Show>
        <Show when=move || !app.code_pairing.with(CodePairing::is_running)>
            <Show when=move || failure().is_none()>
                <p class="body-medium">{move || step.get().support}</p>
            </Show>
            <button
                class="button title-medium pressable filled"
                on:click=move |_| app.pair_with_code()
            >
                {draw(Icon::Key)}
                <span>{move || step.get().button}</span>
            </button>
            <Show when=move || no_answer.get()>
                <button
                    class="text-button title-medium pressable"
                    aria-disabled=move || app.busy.get().then_some("true")
                    on:click=move |_| app.run(PanelAction::Retry)
                >
                    {move || {
                        if app.busy.get() {
                            view! { <i class="spinner"></i> }.into_any()
                        } else {
                            draw(PanelAction::Retry.icon()).into_any()
                        }
                    }}
                    <span>{PanelAction::Retry.label()}</span>
                </button>
            </Show>
        </Show>
    }
}

/// Android closes the window with the code when the person leaves it, so the code goes
/// into a notification, opened over that window.
#[component]
fn CodeGuide() -> impl IntoView {
    view! {
        <div class="code-guide" tabindex="-1" role="group" aria-labelledby="code-guide-title">
            <p id="code-guide-title" class="under-way title-medium">
                <i class="spinner"></i>
                {view::CODE_GUIDE.0}
            </p>
            <CodePicture />
            <ol class="body-medium">
                {view::CODE_GUIDE.1.map(|line| view! { <li>{line}</li> }).collect_view()}
            </ol>
        </div>
    }
}

/// The notification with the field, over the window that shows the code.
#[component]
fn CodePicture() -> impl IntoView {
    view! {
        <svg class="code-picture" viewBox="0 0 240 150" aria-hidden="true">
            <path class="phone" d="M31 150V22a20 20 0 0 1 20-20h138a20 20 0 0 1 20 20v128"></path>
            <rect class="window" x="47" y="70" width="146" height="72" rx="14"></rect>
            <rect class="line" x="61" y="84" width="78" height="6" rx="3"></rect>
            <text class="code" x="120" y="121">"482 913"</text>
            <rect class="notification" x="39" y="14" width="162" height="48" rx="14"></rect>
            <circle class="mark" cx="57" cy="31" r="8"></circle>
            <rect class="line" x="72" y="27" width="56" height="6" rx="3"></rect>
            <rect class="field" x="72" y="39" width="117" height="16" rx="8"></rect>
            <text class="typed" x="80" y="50.5">"482 913"</text>
        </svg>
    }
}

/// The step that closed took focus with it, so focus moves to what comes next.
fn restore_focus() {
    let lost = document()
        .active_element()
        .is_none_or(|e| e.tag_name() == "BODY" || e.closest("[inert]").ok().flatten().is_some());
    if !lost {
        return;
    }
    if let Some(button) = document()
        .query_selector(".step.current .code-guide, .step.current .button, .setup .actions .button")
        .ok()
        .flatten()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
    {
        // A button that left the screen cannot take focus, and there is nothing to do about it.
        button.focus().ok();
    }
}
