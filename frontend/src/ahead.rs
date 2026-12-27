//! What Heimdall may do with the app closed.

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::bridge::ahead as bridge;
use crate::sheet::SheetFrame;

#[component]
pub fn AheadSheet() -> impl IntoView {
    // `None` until Android says it, and if it never does.
    let is_on = RwSignal::new(None::<bool>);
    let is_changing = RwSignal::new(false);
    let failure = RwSignal::new(None::<String>);
    spawn_local(async move {
        let answer = bridge::works_ahead().await;
        // The sheet may have closed in the meantime.
        match answer {
            Ok(on) => is_on.try_set(Some(on)),
            Err(reason) => failure.try_set(Some(reason)).map(|_| None),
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
                Ok(()) => is_on.try_set(Some(!on)).map(|_| ()),
                Err(reason) => failure.try_set(Some(reason)).map(|_| ()),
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
                                    "No Wi-Fi, o Heimdall adianta o envio e liga a Depuração por Wi-Fi sozinho."
                                </span>
                            </span>
                            <span class="switch" aria-hidden="true"></span>
                        </button>
                        <div role="status">
                            {move || {
                                failure
                                    .get()
                                    .map(|text| view! { <p class="body-medium answer">{text}</p> })
                            }}
                        </div>
                    </li>
                </ul>
            </div>
        </SheetFrame>
    }
}
