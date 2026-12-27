//! "Mais opções", under its button.

use nsh_base::{button, dialog};
use nsh_core::prelude::*;

use crate::pieces::{icon, state_layer};
use crate::screens::Ask;
use crate::theme::{Theme, Type, words};
use crate::ui::Ui;
use heimdall_view::ahead::TITLE as AHEAD;
use heimdall_view::drive::TITLE as DRIVE;
use heimdall_view::icons::Icon;
use heimdall_view::outlook::peer_name;
use heimdall_view::pairing;
use heimdall_view::shortcuts::TITLE as SHORTCUTS;

/// One line of the menu, which closes with it.
fn line(ui: Ui, shown: Icon, label: String, run: impl Fn() + 'static) -> AnyElement {
    let theme: Theme = ui.theme;
    let ink = theme.color(|p| p.on_surface);
    button()
        .on_press(move || {
            ui.is_menu_open.set(false);
            run();
        })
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
        .child(icon(shown, 24.0, theme.color(|p| p.on_surface_variant)))
        .child(words(label, Type::BodyLarge, ink).flex_shrink(1.0))
        .into_element()
}

fn lines(ui: Ui) -> Vec<AnyElement> {
    let peer = ui.reading.with_untracked(|reading| {
        let outlook = reading.outlook.as_ref()?;
        Some(peer_name(&outlook.peer))
    });
    let mut lines = vec![
        line(ui, Icon::Widget, SHORTCUTS.into(), move || {
            ui.open_shortcuts();
        }),
        line(ui, Icon::Upload, DRIVE.into(), move || ui.open_drive()),
        line(ui, Icon::Clock, AHEAD.into(), move || ui.open_ahead()),
        line(
            ui,
            Icon::Phones,
            pairing::menu_label(peer.is_some()).into(),
            move || ui.ask(Ask::OpenPairing),
        ),
    ];
    if let Some(name) = peer {
        let label = pairing::unpair_label(&name);
        lines.push(line(ui, Icon::Unlink, label, move || {
            ui.ask(Ask::OpenUnpair);
        }));
    }
    #[cfg(feature = "samples")]
    {
        let (states, stages) = (ui.scenes.is_menu_open, ui.stages);
        lines.push(line(ui, Icon::Details, "Estados".into(), move || {
            states.set(true);
        }));
        lines.push(line(ui, Icon::Details, "Outras telas".into(), move || {
            stages.set(true);
        }));
    }
    lines
}

pub fn menu(ui: Ui) -> impl IntoElement {
    let open = ui.is_menu_open;
    when(open, move || {
        dialog()
            .animation(ModalAnimation::Fade)
            .role(AccessibilityRole::Menu)
            .label(move || "Mais opções".to_owned())
            .on_cancel(move || open.set(false))
            .flex_1()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .accessibility_elements_hidden(true)
                    .on_press(move || open.set(false)),
            )
            .child(
                view()
                    .test_id("menu")
                    .absolute()
                    .top(move || px(safe_area().top.0 + 56.0))
                    .right(px(12.0))
                    .min_w(px(220.0))
                    .max_w(move || px((window().width.0 - 24.0).min(320.0)))
                    .p(px(4.0))
                    .rounded(px(16.0))
                    .bg(ui.theme.color(|p| p.surface_container_low))
                    .shadow_lg()
                    .children(lines(ui)),
            )
    })
}
