//! What Heimdall may do with the app closed.

use heimdall_types::Ahead;
use heimdall_view::ahead::{Switch, TITLE, problem};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::arrivals::Caution;
use crate::bridge::ahead as bridge;
use crate::sheet::SheetFrame;

#[component]
pub fn AheadSheet() -> impl IntoView {
    // `None` until Android says it, and if it never does.
    let state = RwSignal::new(None::<Ahead>);
    let is_changing = RwSignal::new(false);
    let failure = RwSignal::new(None::<String>);
    spawn_local(async move {
        let answer = bridge::works_ahead().await;
        // The sheet may have closed in the meantime.
        match answer {
            Ok(ahead) => {
                state.try_set(Some(ahead));
            }
            Err(reason) => {
                failure.try_set(Some(reason));
            }
        };
    });
    let change = move |switch: Switch| {
        let Some(before) = state
            .get_untracked()
            .filter(|_| !is_changing.get_untracked())
        else {
            return;
        };
        let after = switch.press(before);
        is_changing.set(true);
        failure.set(None);
        spawn_local(async move {
            let changed = bridge::set_works_ahead(after.on, after.sends).await;
            is_changing.try_set(false);
            match changed {
                Ok(()) => {
                    state.try_set(Some(after));
                }
                Err(reason) => {
                    failure.try_set(Some(reason));
                }
            };
        });
    };
    let is_locked = Signal::derive(move || state.get().is_none() || is_changing.get());
    let row = move |switch: Switch| {
        view! {
            <SwitchRow
                name=switch.name()
                support=switch.support()
                is_on=Signal::derive(move || state.get().is_some_and(|ahead| switch.is_on(ahead)))
                is_locked
                on_press=move || change(switch)
            />
        }
    };
    view! {
        <SheetFrame name=TITLE>
            <div class="content">
                <h2 class="headline-small">{TITLE}</h2>
                <ul class="kept shortcuts">
                    <li>
                        {row(Switch::Prepares)}
                        <div role="status">
                            {move || {
                                failure
                                    .get()
                                    .or_else(|| problem(state.get()).map(Into::into))
                                    .map(|text| view! { <Caution tone="to-solve" text /> })
                            }}
                        </div>
                    </li>
                    <Show when=move || Switch::shown(state.get()).contains(&Switch::Sends)>
                        <li>{row(Switch::Sends)}</li>
                    </Show>
                </ul>
            </div>
        </SheetFrame>
    }
}

#[component]
fn SwitchRow(
    name: &'static str,
    support: &'static str,
    is_on: Signal<bool>,
    is_locked: Signal<bool>,
    on_press: impl Fn() + 'static,
) -> impl IntoView {
    view! {
        <button
            class="item pressable"
            role="switch"
            aria-checked=move || is_on.get().to_string()
            aria-disabled=move || is_locked.get().then_some("true")
            on:click=move |_| on_press()
        >
            <span class="text">
                <span class="name body-large">{name}</span>
                <span class="support body-medium">{support}</span>
            </span>
            <span class="switch" aria-hidden="true"></span>
        </button>
    }
}
