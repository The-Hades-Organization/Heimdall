//! The dialog that confirms a restore, or that a save is good, waits for it and explains a
//! failure. Over any screen.

use heimdall_view::icons::Icon;
use heimdall_view::panel::PanelAction;
use heimdall_view::restore::{Request, Stage};
use heimdall_view::text::close_label;
use nsh_base::{button, dialog};
use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use crate::pieces::{icon, spinner, state_layer, text_button};
use crate::theme::{Type, words};
use crate::ui::Ui;

pub fn restore_dialog(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    // The last one, for as long as the dialog takes to close.
    let last = stored(None::<(Request, Stage)>);
    let shown = computed(move || {
        let now = ui.reading.with(|reading| reading.shelf.dialog.clone());
        if now.is_some() {
            last.replace(now.clone());
        }
        now.or_else(|| last.with(|last| last.clone()))
    });
    let is_open = computed(move || ui.reading.with(|r| r.shelf.dialog.is_some()));
    let text = computed(move || {
        shown.with(|shown| {
            let (request, stage) = shown.as_ref()?;
            Some(stage.text(request))
        })
    });
    let title = move || text.with(|text| text.as_ref().map(|t| t.0.clone()).unwrap_or_default());
    let reason = move || text.with(|text| text.as_ref().map(|t| t.1.clone()).unwrap_or_default());
    let is_running = computed(move || {
        shown.with(|shown| shown.as_ref().is_some_and(|(_, stage)| stage.is_running()))
    });
    let leave = computed(move || {
        shown.with(|shown| {
            shown
                .as_ref()
                .map(|(_, stage)| stage.leave())
                .unwrap_or_default()
        })
    });
    let open_game = computed(move || {
        shown.with(|shown| shown.as_ref().and_then(|(_, stage)| stage.open_game()))
    });
    let go_on = computed(move || {
        shown.with(|shown| {
            let (request, stage) = shown.as_ref()?;
            stage.go_on(request)
        })
    });
    let color = theme.color(|p| p.primary);
    when(is_open, move || {
        dialog()
            .animation(ModalAnimation::Fade)
            .role(AccessibilityRole::AlertDialog)
            .label(title)
            .accessibility_description(reason)
            .on_cancel(move || ui.dismiss_dialog())
            .flex_1()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x0000_0066))
                    .accessibility_elements_hidden(true)
                    .on_press(move || ui.dismiss_dialog()),
            )
            .child(
                view()
                    .m(auto())
                    .w(move || px((window().width.0 - 48.0).min(400.0)))
                    .max_h(relative(0.8))
                    .flex_shrink(1.0)
                    .p(px(24.0))
                    .rounded(px(28.0))
                    .bg(theme.color(|p| p.surface_container_high))
                    .child(
                        scroll().flex_shrink(1.0).child(
                            view()
                                .gap(px(16.0))
                                .accessibility_live_region(|| LiveRegion::Polite)
                                .child(
                                    words(
                                        title,
                                        Type::HeadlineSmall,
                                        theme.color(|p| p.on_surface),
                                    )
                                    .role(AccessibilityRole::Header)
                                    .test_id("restore-title"),
                                )
                                .child(words(
                                    reason,
                                    Type::BodyMedium,
                                    theme.color(|p| p.on_surface_variant),
                                )),
                        ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(8.0))
                            .mt(px(20.0))
                            .child(dynamic(move || {
                                (!is_running.get()).then(|| {
                                    text_button(
                                        None,
                                        leave.get(),
                                        Type::LabelLarge,
                                        color,
                                        move || ui.dismiss_dialog(),
                                    )
                                })
                            }))
                            .child(dynamic(move || {
                                open_game.get().map(|game| {
                                    text_button(
                                        Some(Icon::Stop),
                                        close_label(game),
                                        Type::LabelLarge,
                                        color,
                                        move || {
                                            // Closing it is a question of its own.
                                            ui.dismiss_dialog();
                                            ui.run(PanelAction::CloseGame(game));
                                        },
                                    )
                                })
                            }))
                            .child(dynamic(move || {
                                go_on.get().map(|(mark, label)| {
                                    go_on_button(ui, is_running.get(), mark, label)
                                })
                            })),
                    ),
            )
    })
}

fn go_on_button(ui: Ui, is_running: bool, mark: Icon, label: &'static str) -> impl IntoElement {
    let theme = ui.theme;
    let color = move || {
        theme.0.with(|p| {
            if is_running {
                p.on_surface_variant
            } else {
                p.primary
            }
        })
    };
    let mark = if is_running {
        spinner(20.0, color)
    } else {
        icon(mark, 20.0, color)
    };
    button()
        .test_id("restore-go-on")
        .disabled(is_running)
        .on_press(move || ui.confirm_restore())
        .group()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .min_h(px(48.0))
        .px(px(12.0))
        .py(px(8.0))
        .overflow_hidden()
        .rounded(px(24.0))
        .child(state_layer(color))
        .child(mark)
        .child(
            words(label, Type::LabelLarge, color)
                .flex_shrink(1.0)
                .text_center(),
        )
}
