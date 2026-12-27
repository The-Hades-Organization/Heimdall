//! Pieces that more than one of the screens around the main one has.

use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use crate::pieces::{icon, spinner, state_layer};
use crate::theme::{Theme, Type, words};
use heimdall_view::icons::Icon;

/// What a small button shows.
#[derive(Clone, PartialEq)]
pub struct Label {
    pub icon: Icon,
    pub text: String,
    /// A spinner takes the place of the icon, and no press counts.
    pub is_busy: bool,
}

impl Label {
    pub fn new(icon: Icon, text: impl Into<String>, is_busy: bool) -> Self {
        Self {
            icon,
            text: text.into(),
            is_busy,
        }
    }
}

/// A text button that changes while it is on the screen.
pub fn live_button(
    kind: Type,
    color: impl Fn() -> AdaptiveColor + Copy + 'static,
    label: impl Fn() -> Label + 'static,
    run: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let label = computed(label);
    let mark = computed(move || label.with(|label| (label.is_busy, label.icon)));
    button_shape(move || label.with(|label| label.is_busy), run)
        .child(state_layer(color))
        .child(dynamic(move || {
            let (is_busy, shown) = mark.get();
            if is_busy {
                spinner(20.0, color)
            } else {
                icon(shown, 20.0, color)
            }
        }))
        .child(
            words(move || label.with(|label| label.text.clone()), kind, color)
                .flex_shrink(1.0)
                .text_center(),
        )
}

fn button_shape(
    is_disabled: impl Fn() -> bool + 'static,
    run: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    nsh_base::button()
        .disabled(is_disabled)
        .on_press(run)
        .group()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        // A long answer breaks inside a dialog that wraps its buttons.
        .max_w_full()
        .min_h(px(48.0))
        .px(px(12.0))
        .py(px(8.0))
        .overflow_hidden()
        .rounded(px(24.0))
}

/// What went wrong and the way out.
pub fn problem_card(
    theme: Theme,
    title: &'static str,
    reason: String,
    label: impl Fn() -> Label + 'static,
    run: impl Fn() + 'static,
) -> View {
    let ink = theme.color(|p| p.on_tertiary_container);
    view()
        .test_id("problem")
        .pt(px(16.0))
        .px(px(16.0))
        .pb(px(8.0))
        .rounded(px(24.0))
        .bg(theme.color(|p| p.tertiary_container))
        .accessibility_live_region(|| LiveRegion::Polite)
        .child(words(title, Type::TitleMedium, ink))
        .child(words(reason, Type::BodyMedium, ink).mt(px(4.0)))
        .child(
            view()
                .flex_row()
                .mt(px(4.0))
                .ml(px(-12.0))
                .child(live_button(Type::TitleMedium, ink, label, run)),
        )
}

/// The lines of a list in order, each with its number.
pub fn numbered(
    kind: Type,
    gap: f32,
    color: impl Fn() -> AdaptiveColor + Copy + 'static,
    lines: impl IntoIterator<Item = AnyElement>,
) -> View {
    view()
        .gap(px(gap))
        .children(lines.into_iter().enumerate().map(move |(n, line)| {
            view()
                .flex_row()
                .gap(px(8.0))
                .child(
                    words(format!("{}.", n + 1), kind, color)
                        .tabular_nums()
                        .min_w(px(18.0)),
                )
                .child(view().flex_1().child(line))
        }))
}
