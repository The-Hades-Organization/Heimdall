//! "Mais opções", from the top bar.

use heimdall_view::ahead;
use heimdall_view::icons::Icon;
use nsh_base::{button, dialog};
use nsh_core::prelude::*;

use crate::pieces::{icon, state_layer};
use crate::theme::{Type, words};
use crate::ui::Ui;

type Item = (Icon, String, fn(Ui));

/// Each one closes the menu by itself.
fn items(_ui: Ui) -> Vec<Item> {
    vec![(Icon::Clock, ahead::TITLE.into(), Ui::open_ahead)]
}

pub fn menu(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let is_open = ui.keeping.is_menu_open;
    when(is_open, move || {
        dialog()
            .animation(ModalAnimation::Fade)
            .label("Mais opções")
            .on_cancel(move || is_open.set(false))
            .flex_1()
            .child(
                button()
                    .accessibility_label("Fechar o menu")
                    .on_press(move || is_open.set(false))
                    .absolute()
                    .inset_0(),
            )
            .child(
                view()
                    .absolute()
                    .top(move || px(safe_area().top.0 + 56.0))
                    .right(px(12.0))
                    .min_w(px(220.0))
                    .max_w(move || px((window().width.0 - 24.0).min(320.0)))
                    .p(px(4.0))
                    .rounded(px(16.0))
                    .bg(theme.color(|p| p.surface_container_low))
                    .shadow_lg()
                    .role(AccessibilityRole::Menu)
                    .children(items(ui).into_iter().map(|item| row(ui, item))),
            )
    })
}

fn row(ui: Ui, (mark, label, run): Item) -> impl IntoElement {
    let theme = ui.theme;
    let ink = theme.color(|p| p.on_surface);
    button()
        .on_press(move || run(ui))
        .group()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .min_h(px(48.0))
        .px(px(14.0))
        .py(px(8.0))
        .overflow_hidden()
        .rounded(px(12.0))
        .child(state_layer(ink))
        .child(icon(mark, 24.0, theme.color(|p| p.on_surface_variant)))
        .child(words(label, Type::BodyLarge, ink).flex_shrink(1.0))
}
