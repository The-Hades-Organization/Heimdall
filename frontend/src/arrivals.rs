//! Versions that the other phone left here, for the person to decide.

use heimdall_types::{Arrival, Verdict};
use heimdall_view::arrivals::{DROP, Failure, USE, can_use, explain, title, used};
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
            failure: RwSignal::new(crate::samples::arrival_failure().and_then(
                |(save_id, reason)| {
                    let mut arrivals = crate::samples::arrivals().into_iter();
                    let arrival = arrivals.find(|a| a.comparison.save_id == save_id)?;
                    Some(Failure::new(&arrival, reason))
                },
            )),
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
                    self.notify(used(&arrival));
                }
                Ok(()) => {}
                Err(reason) => failure.set(Some(Failure::new(&arrival, reason))),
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
    let from = move || app.link.peer.with(|peer| Some(peer.as_ref()?.name.clone()));
    let note = move |arrival: Arrival| {
        let can_use = can_use(&arrival);
        let arrival = StoredValue::new(arrival);
        let is_busy = move || busy.with(Option::is_some);
        // Next to what the question is now, which may have changed with the failure.
        let failed = move || {
            let failure = failure.get()?;
            let is_this = arrival.with_value(|arrival| failure.is_about(arrival));
            is_this.then(|| view! { <Caution tone="failed" text=failure.reason /> })
        };
        let answer = move |is_wanted| app.answer_arrival(arrival.get_value(), is_wanted);
        view! {
            <div class="item note">
                <p class="body-large">
                    {move || arrival.with_value(|arrival| title(arrival, from().as_deref()))}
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
                            <span>{USE}</span>
                        </button>
                    </Show>
                    <button
                        class="text-button label-large pressable"
                        aria-disabled=move || is_busy().then_some("true")
                        on:click=move |_| answer(false)
                    >
                        <span>{DROP}</span>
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
