//! What Heimdall may do with the app closed.

use heimdall_types::Ahead;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::bridge::ahead as bridge;
use crate::sheet::SheetFrame;

const REFUSED: &str = "Nada está sendo preparado: o Android não deixou ligar a Depuração por \
     Wi-Fi nesta rede. Ligue-a nas Opções do desenvolvedor e permita sempre nesta rede.";

#[component]
pub fn AheadSheet() -> impl IntoView {
    // `None` until Android says it, and if it never does.
    let is_on = RwSignal::new(None::<bool>);
    let is_refused = RwSignal::new(false);
    let is_changing = RwSignal::new(false);
    let failure = RwSignal::new(None::<String>);
    spawn_local(async move {
        let answer = bridge::works_ahead().await;
        // The sheet may have closed in the meantime.
        match answer {
            Ok(Ahead { on, refused }) => {
                is_refused.try_set(refused);
                is_on.try_set(Some(on));
            }
            Err(reason) => {
                failure.try_set(Some(reason));
            }
        };
    });
    let is_locked = move || is_on.get().is_none() || is_changing.get();
    let switch = move |_| {
        let Some(on) = is_on
            .get_untracked()
            .filter(|_| !is_changing.get_untracked())
        else {
            return;
        };
        is_changing.set(true);
        failure.set(None);
        spawn_local(async move {
            let changed = bridge::set_works_ahead(!on).await;
            is_changing.try_set(false);
            match changed {
                Ok(()) => {
                    // It tries again from here.
                    is_refused.try_set(false);
                    is_on.try_set(Some(!on));
                }
                Err(reason) => {
                    failure.try_set(Some(reason));
                }
            };
        });
    };
    view! {
        <SheetFrame name="Com o app fechado">
            <div class="content">
                <h2 class="headline-small">"Com o app fechado"</h2>
                <ul class="kept shortcuts">
                    <li>
                        <button
                            class="item pressable"
                            role="switch"
                            aria-checked=move || (is_on.get() == Some(true)).to_string()
                            aria-disabled=move || is_locked().then_some("true")
                            on:click=switch
                        >
                            <span class="text">
                                <span class="name body-large">"Deixar os saves prontos"</span>
                                <span class="support body-medium">
                                    "No Wi-Fi, o Heimdall prepara os saves, sem enviar. Para isso, liga a Depuração por Wi-Fi e a deixa ligada."
                                </span>
                            </span>
                            <span class="switch" aria-hidden="true"></span>
                        </button>
                        <div role="status">
                            {move || {
                                let is_stuck = is_refused.get() && is_on.get() == Some(true);
                                failure
                                    .get()
                                    .or_else(|| is_stuck.then(|| REFUSED.into()))
                                    .map(|text| view! { <p class="body-medium answer">{text}</p> })
                            }}
                        </div>
                    </li>
                </ul>
            </div>
        </SheetFrame>
    }
}
