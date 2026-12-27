//! Versions that the other phone left here, for the person to decide.

use heimdall_types::{Arrival, Conflict, Obstacle, Verdict};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::App;
use crate::bridge::arrivals as bridge;
use crate::icons::{Icon, draw};

#[derive(Clone)]
struct Failure {
    save_id: String,
    fingerprint: String,
    reason: String,
}

#[derive(Clone, Copy)]
pub struct Arrivals {
    list: RwSignal<Vec<Arrival>>,
    /// The save whose answer is being carried out.
    busy: RwSignal<Option<String>>,
    /// The version whose last answer did not work, and why.
    failure: RwSignal<Option<Failure>>,
}

impl Arrivals {
    pub fn new() -> Self {
        Self {
            list: RwSignal::new(Vec::new()),
            busy: RwSignal::new(None),
            #[cfg(not(feature = "samples"))]
            failure: RwSignal::new(None),
            #[cfg(feature = "samples")]
            failure: RwSignal::new(crate::samples::arrival_failure().map(|(save_id, reason)| {
                Failure {
                    save_id,
                    fingerprint: "new".into(),
                    reason,
                }
            })),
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
        busy.set(Some(arrival.comparison.save_id.clone()));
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
                Err(reason) => failure.set(Some(Failure {
                    save_id: arrival.comparison.save_id.clone(),
                    fingerprint: arrival.fingerprint.clone(),
                    reason,
                })),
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
        Verdict::Blocked(Obstacle::NoFolderHere) => {
            "Falta o jogo neste celular. Abra o jogo aqui uma vez para usar esta versão."
        }
        Verdict::Blocked(_) => {
            "O Heimdall não conseguiu ler os saves deste jogo aqui. Por enquanto, ela fica guardada."
        }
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

/// Something that the person has to know before going on, with its icon.
#[component]
pub fn Caution(tone: &'static str, #[prop(into)] text: String) -> impl IntoView {
    view! {
        <p class=format!("caution body-medium {tone}")>
            {draw(Icon::Error)} <span>{text}</span>
        </p>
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
        let can_use = !matches!(arrival.comparison.verdict, Verdict::Blocked(_));
        let arrival = StoredValue::new(arrival);
        let is_busy = move || busy.with(Option::is_some);
        // Next to what the question is now, which may have changed with the failure.
        let failed = move || {
            let failure = failure.get()?;
            let is_this = arrival.with_value(|arrival| {
                failure.save_id == arrival.comparison.save_id
                    && failure.fingerprint == arrival.fingerprint
            });
            is_this.then(|| view! { <Caution tone="failed" text=failure.reason /> })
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
                <div role="status">{failed}</div>
                <p class="body-medium">{arrival.with_value(explain)}</p>
                <div class="ways-out">
                    <Show when=move || can_use>
                        <button
                            class="text-button label-large pressable"
                            aria-disabled=move || is_busy().then_some("true")
                            on:click=move |_| answer(true)
                        >
                            {draw(Icon::Check)}
                            <span>"Usar esta versão"</span>
                        </button>
                    </Show>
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
                            matches!(arrival.comparison.verdict, Verdict::Blocked(_)),
                        )
                    }
                    children=note
                />
            </section>
        </Show>
    }
}
