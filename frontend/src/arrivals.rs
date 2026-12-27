//! Versions that the other phone left here, for the person to decide.

use heimdall_types::{Arrival, Conflict, Verdict};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::App;
use crate::bridge::arrivals as bridge;
use crate::icons::{Icon, draw};

#[derive(Clone, Copy)]
pub struct Arrivals {
    list: RwSignal<Vec<Arrival>>,
    /// The save whose answer is being carried out.
    busy: RwSignal<Option<String>>,
    /// Why the last answer did not work, by save.
    failure: RwSignal<Option<(String, String)>>,
}

impl Arrivals {
    pub fn new() -> Self {
        Self {
            list: RwSignal::new(Vec::new()),
            busy: RwSignal::new(None),
            failure: RwSignal::new(None),
        }
    }

    /// Best effort: whatever is not shown now waits for the next time.
    fn load(self) {
        spawn_local(async move {
            if let Ok(list) = bridge::arrivals().await {
                self.list.set(list);
            }
        });
    }
}

impl App {
    /// Looks again whenever the saves are read, as what is here may have changed.
    pub fn watch_arrivals(self) {
        Effect::new(move || {
            if self.snapshot.with(Option::is_some) {
                self.arrivals.load();
            }
        });
        spawn_local(bridge::watch(move || self.arrivals.load()));
    }

    fn answer_arrival(self, arrival: Arrival, is_wanted: bool) {
        let Arrivals { busy, failure, .. } = self.arrivals;
        if busy.with_untracked(Option::is_some) {
            return;
        }
        let save_id = arrival.comparison.save_id.clone();
        busy.set(Some(save_id.clone()));
        failure.set(None);
        spawn_local(async move {
            let answered = if is_wanted {
                bridge::use_arrival(&arrival).await
            } else {
                bridge::drop_arrival(&arrival).await
            };
            busy.set(None);
            match answered {
                Ok(()) if is_wanted => {
                    self.notify(format!("{} atualizado", name(&arrival)));
                }
                Ok(()) => {}
                Err(reason) => failure.set(Some((save_id, reason))),
            }
            if is_wanted {
                // Even a failed attempt may have created a backup.
                self.reload(false);
            } else {
                self.arrivals.load();
            }
        });
    }
}

fn name(arrival: &Arrival) -> String {
    let there = arrival.comparison.there.as_ref();
    there.map_or_else(String::new, |save| save.name.clone())
}

/// What using it would do, in the words of the case.
fn explain(arrival: &Arrival) -> &'static str {
    match arrival.comparison.verdict {
        Verdict::Ask(Conflict::DeletedHere) => {
            "Este save foi apagado neste celular. Se usar, ele volta."
        }
        _ if arrival.comparison.here.is_none() => "Este save ainda não está neste celular.",
        Verdict::Ask(Conflict::WentBack) => {
            "Ela tem menos progresso que a deste celular. Se usar, a daqui vira backup."
        }
        Verdict::Ask(Conflict::Unrecognized) => {
            "O Heimdall não conseguiu ler os detalhes dela. Se usar, a daqui vira backup."
        }
        Verdict::Ask(Conflict::NeverSynced) => {
            "Este celular tem outra versão. Se usar, a daqui vira backup."
        }
        Verdict::Ask(_) => {
            "Este save também mudou neste celular. Se usar, a versão daqui vira backup."
        }
        _ => "É mais nova que a deste celular. Se usar, a daqui vira backup.",
    }
}

#[component]
pub fn ArrivalNotes() -> impl IntoView {
    let app = expect_context::<App>();
    let Arrivals {
        list,
        busy,
        failure,
    } = app.arrivals;
    let from = move || {
        let peer = app.link.peer.with(|peer| Some(peer.as_ref()?.name.clone()));
        peer.unwrap_or_else(|| "outro celular".into())
    };
    let note = move |arrival: Arrival| {
        let save_id = StoredValue::new(arrival.comparison.save_id.clone());
        let arrival = StoredValue::new(arrival);
        let is_busy = move || busy.with(Option::is_some);
        let text = move || {
            let failure = failure.get();
            let failure = failure.filter(|(id, _)| save_id.with_value(|save_id| id == save_id));
            failure.map_or_else(
                || arrival.with_value(|arrival| explain(arrival).to_owned()),
                |(_, reason)| reason,
            )
        };
        let answer = move |is_wanted| app.answer_arrival(arrival.get_value(), is_wanted);
        view! {
            <div class="item note">
                <p class="body-large">
                    {move || {
                        format!(
                            "{}: chegou uma versão do {}",
                            arrival.with_value(name),
                            from(),
                        )
                    }}
                </p>
                <p class="body-medium" role="status">{text}</p>
                <div class="ways-out">
                    <button
                        class="text-button label-large pressable"
                        aria-disabled=move || is_busy().then_some("true")
                        on:click=move |_| answer(true)
                    >
                        {draw(Icon::Check)}
                        <span>"Usar esta versão"</span>
                    </button>
                    <button
                        class="text-button label-large pressable"
                        aria-disabled=move || is_busy().then_some("true")
                        on:click=move |_| answer(false)
                    >
                        <span>"Descartar"</span>
                    </button>
                </div>
            </div>
        }
    };
    view! {
        <Show when=move || list.with(|list| !list.is_empty())>
            <section class="arrivals" aria-label="Versões que chegaram">
                <For
                    each=move || list.get()
                    // A newer version, or a change here, is another question.
                    key=|arrival| {
                        (
                            arrival.comparison.save_id.clone(),
                            arrival.fingerprint.clone(),
                            arrival.expected.clone(),
                        )
                    }
                    children=note
                />
            </section>
        </Show>
    }
}
