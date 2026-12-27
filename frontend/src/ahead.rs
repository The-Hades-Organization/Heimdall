//! What Heimdall may do with the app closed.

use heimdall_types::Ahead;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::arrivals::Caution;
use crate::bridge::ahead as bridge;
use crate::sheet::SheetFrame;

const REFUSED: &str = "Nada está sendo preparado: o Android não deixou ligar a Depuração por \
     Wi-Fi nesta rede. Ligue-a nas Opções do desenvolvedor e permita sempre nesta rede.";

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
    let change = move |choose: fn(Ahead) -> Ahead| {
        let Some(before) = state
            .get_untracked()
            .filter(|_| !is_changing.get_untracked())
        else {
            return;
        };
        let after = Ahead {
            // It tries again from here.
            refused: false,
            ..choose(before)
        };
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
    let is = move |of: fn(Ahead) -> bool| state.get().is_some_and(of);
    let is_locked = Signal::derive(move || state.get().is_none() || is_changing.get());
    view! {
        <SheetFrame name="Com o app fechado">
            <div class="content">
                <h2 class="headline-small">"Com o app fechado"</h2>
                <ul class="kept shortcuts">
                    <li>
                        <SwitchRow
                            name="Deixar os saves prontos"
                            support="No Wi-Fi, o Heimdall prepara os saves, sem enviar. Para isso, liga a Depuração por Wi-Fi e a deixa ligada."
                            is_on=Signal::derive(move || is(|ahead| ahead.on))
                            is_locked
                            on_press=move || {
                                change(|ahead| Ahead { on: !ahead.on, sends: false, ..ahead })
                            }
                        />
                        <div role="status">
                            {move || {
                                let is_stuck = is(|ahead| ahead.on && ahead.refused);
                                failure
                                    .get()
                                    .or_else(|| is_stuck.then(|| REFUSED.into()))
                                    .map(|text| view! { <Caution tone="to-solve" text /> })
                            }}
                        </div>
                    </li>
                    <Show when=move || is(|ahead| ahead.on)>
                        <li>
                            <SwitchRow
                                name="Mandar para o outro celular"
                                support="Tenta de vez em quando e só chega se o Heimdall estiver aberto lá na hora. Lá, nada é trocado sem um toque."
                                is_on=Signal::derive(move || is(|ahead| ahead.sends))
                                is_locked
                                on_press=move || {
                                    change(|ahead| Ahead { sends: !ahead.sends, ..ahead })
                                }
                            />
                        </li>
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
