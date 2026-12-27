//! The sheet of what Heimdall may do with the app closed.

use heimdall_view::ahead::{Switch, TITLE, problem};
use heimdall_view::icons::Icon;
use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use crate::pieces::{bottom_sheet, icon, switch_line};
use crate::theme::{Theme, Type, words};
use crate::ui::Ui;

pub fn ahead_sheet(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    bottom_sheet(
        theme,
        ui.keeping.is_ahead_open,
        || TITLE.into(),
        move || content(ui),
        || None::<View>,
    )
}

/// Only the parts that change are made again, so that a switch moves.
fn content(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let ahead = ui.keeping.ahead;
    let has_second = computed(move || Switch::shown(ahead.get()).contains(&Switch::Sends));
    let caution = computed(move || {
        let failure = ui.keeping.ahead_failure.get();
        failure.or_else(|| problem(ahead.get()).map(ToOwned::to_owned))
    });
    view()
        .child(
            words(TITLE, Type::HeadlineSmall, theme.color(|p| p.on_surface))
                .role(AccessibilityRole::Header)
                .test_id("ahead-title"),
        )
        .child(
            view()
                .mt(px(16.0))
                .gap(px(2.0))
                .overflow_hidden()
                .rounded(px(20.0))
                .child(
                    item(theme).child(row(ui, Switch::Prepares)).child(
                        view()
                            .accessibility_live_region(|| LiveRegion::Polite)
                            .child(dynamic(move || {
                                caution.get().map(|text| caution_box(theme, text))
                            })),
                    ),
                )
                .child(when(has_second, move || {
                    item(theme).child(row(ui, Switch::Sends))
                })),
        )
}

fn item(theme: Theme) -> View {
    view()
        .rounded(px(4.0))
        .bg(theme.color(|p| p.surface_container_high))
}

fn row(ui: Ui, switch: Switch) -> impl IntoElement {
    let ahead = ui.keeping.ahead;
    let is_on = computed(move || ahead.get().is_some_and(|ahead| switch.is_on(ahead)));
    let is_locked =
        computed(move || ahead.with(Option::is_none) || ui.keeping.is_ahead_changing.get());
    switch_line(
        ui.theme,
        switch.name(),
        Some(switch.support()),
        is_on,
        is_locked,
        move |_| ui.press_switch(switch),
    )
}

pub fn caution_box(theme: Theme, text: String) -> impl IntoElement {
    let ink = theme.color(|p| p.on_tertiary_container);
    view()
        .flex_row()
        .gap(px(12.0))
        .mx(px(16.0))
        .mb(px(16.0))
        .px(px(16.0))
        .py(px(12.0))
        .rounded(px(12.0))
        .bg(theme.color(|p| p.tertiary_container))
        .child(icon(Icon::Error, 24.0, ink))
        .child(words(text, Type::BodyMedium, ink).flex_1())
}
