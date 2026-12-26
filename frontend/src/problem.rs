//! A card that says what went wrong and offers the way out.

use heimdall_types::Warning;
use leptos::prelude::*;

use crate::app::App;
use crate::icons::{Icon, draw};
use crate::panel::{Failure, NO_STATUS, PanelAction};
use crate::text;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub title: &'static str,
    pub reason: String,
    pub action: PanelAction,
}

impl Problem {
    /// Only when Android did not even answer the status check.
    pub fn status(failure: &Failure) -> Option<Self> {
        match failure {
            Failure::Status(reason) => Some(Self {
                title: NO_STATUS,
                reason: reason.clone(),
                action: PanelAction::Retry,
            }),
            Failure::Read(_) => None,
        }
    }
}

/// The mark of a save, or of a copy of one, that cannot be fully trusted.
pub fn warning_badge(warning: Warning) -> impl IntoView {
    view! { <span class="badge label-large problem">{draw(Icon::Error)} {text::warning(warning).0}</span> }
}

#[component]
pub fn ProblemCard(
    problem: Memo<Option<Problem>>,
    #[prop(into)] busy: Signal<bool>,
) -> impl IntoView {
    let app = expect_context::<App>();
    let card = move |Problem {
                         title,
                         reason,
                         action,
                     }: Problem| {
        let retrying = move || action == PanelAction::Retry && busy.get();
        view! {
            <div class="problem-card">
                <p class="title-medium">{title}</p>
                <p class="body-medium">{reason}</p>
                <button
                    class="text-button title-medium pressable"
                    aria-disabled=move || retrying().then_some("true")
                    on:click=move |_| {
                        if !untrack(retrying) {
                            app.run(action);
                        }
                    }
                >
                    {move || {
                        if retrying() {
                            view! { <i class="spinner"></i> }.into_any()
                        } else {
                            draw(action.icon()).into_any()
                        }
                    }}
                    <span>{action.label()}</span>
                </button>
            </div>
        }
    };
    view! { <div role="status">{move || problem.get().map(card)}</div> }
}
