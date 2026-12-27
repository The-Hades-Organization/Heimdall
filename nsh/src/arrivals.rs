//! Versions that the other phone left here, over the list of saves.

use heimdall_types::Arrival;
use heimdall_view::arrivals as view_of;
use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use crate::cards::{Label, live_button};
use crate::pieces::{icon, state_layer};
use crate::screens::Ask;
use crate::theme::{Theme, Type, words};
use crate::ui::Ui;
use heimdall_view::icons::Icon;

pub fn arrivals(ui: Ui) -> impl IntoElement {
    let list = computed(move || {
        ui.reading
            .with(|reading| reading.screens.arrivals.list.clone())
    });
    when(
        move || list.with(|list| !list.is_empty()),
        move || {
            view()
                .test_id("arrivals")
                .overflow_hidden()
                .rounded(px(20.0))
                .gap(px(2.0))
                .child(each(
                    move || list.get(),
                    // A newer version, or a change here, is another question.
                    |arrival: &Arrival| {
                        (
                            arrival.comparison.save_id.clone(),
                            arrival.fingerprint.clone(),
                            arrival.expected.clone(),
                            view_of::can_use(arrival),
                        )
                    },
                    move |arrival, _| note(ui, arrival.get_untracked()),
                ))
        },
    )
}

fn note(ui: Ui, arrival: Arrival) -> impl IntoElement {
    let theme = ui.theme;
    let primary = theme.color(|p| p.primary);
    let is_busy = move || ui.reading.with(|r| r.screens.arrivals.is_busy);
    let failure = {
        let arrival = arrival.clone();
        computed(move || {
            ui.reading.with(|reading| {
                let failure = reading.screens.arrivals.failure.as_ref()?;
                failure.is_about(&arrival).then(|| failure.reason.clone())
            })
        })
    };
    let title = {
        let arrival = arrival.clone();
        move || {
            ui.reading.with(|reading| {
                let peer = reading.outlook.as_ref().map(|outlook| &*outlook.peer);
                let from = arrival.from.as_ref().map(|from| &*from.name);
                view_of::title(&arrival, from.or(peer))
            })
        }
    };
    let take = view_of::can_use(&arrival).then(|| {
        let arrival = arrival.clone();
        live_button(
            Type::LabelLarge,
            primary,
            move || Label::new(Icon::Check, view_of::USE, is_busy()),
            move || ui.ask(Ask::AnswerArrival(arrival.clone(), true)),
        )
    });
    let explanation = view_of::explain(&arrival);
    let discard = nsh_base::button()
        .disabled(is_busy)
        .on_press(move || ui.ask(Ask::AnswerArrival(arrival.clone(), false)))
        .group()
        .flex_row()
        .items_center()
        .justify_center()
        .min_h(px(48.0))
        .px(px(12.0))
        .py(px(8.0))
        .overflow_hidden()
        .rounded(px(24.0))
        .child(state_layer(primary))
        .child(words(view_of::DROP, Type::LabelLarge, primary));
    view()
        .rounded(px(4.0))
        .bg(theme.color(|p| p.surface_bright))
        .pt(px(12.0))
        .pr(px(16.0))
        .pb(px(16.0))
        .pl(px(24.0))
        .child(words(title, Type::BodyLarge, theme.color(|p| p.on_surface)))
        .child(
            view()
                .accessibility_live_region(|| LiveRegion::Polite)
                .child(dynamic(move || {
                    failure.get().map(|reason| failed(theme, reason))
                })),
        )
        .child(
            words(
                explanation,
                Type::BodyMedium,
                theme.color(|p| p.on_surface_variant),
            )
            .mt(px(4.0)),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_x(px(8.0))
                .mt(px(4.0))
                .mb(px(-8.0))
                .ml(px(-12.0))
                .children(take)
                .child(discard),
        )
}

fn failed(theme: Theme, reason: String) -> View {
    let ink = theme.color(|p| p.on_error_container);
    view()
        .flex_row()
        .gap(px(12.0))
        .my(px(8.0))
        .px(px(16.0))
        .py(px(12.0))
        .rounded(px(12.0))
        .bg(theme.color(|p| p.error_container))
        .child(icon(Icon::Error, 24.0, theme.color(|p| p.error)))
        .child(
            words(reason, Type::BodyMedium, ink)
                .flex_1()
                .test_id("arrival-failure"),
        )
}
