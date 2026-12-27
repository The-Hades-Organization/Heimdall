//! Pairing with the other phone: one shows a QR code and the other reads it.

use std::f32::consts::PI;

use heimdall_host::Code;
use heimdall_view::pairing::{self as view_of, QrPicture, Scan, Tab};
use nsh_base::button;
use nsh_core::LiveRegion;
use nsh_core::canvas::{FillRule, svg_path};
use nsh_core::prelude::*;

use crate::cards::{Label, problem_card};
use crate::pieces::{Face, Look, icon, main_button, spinner, state_layer};
use crate::screens::{Ask, back_bar};
use crate::theme::{Type, safe_bottom, words};
use crate::ui::Ui;
use heimdall_view::icons::Icon;
use heimdall_view::panel::Tone;

/// Of the square with the code.
const WIDEST: f32 = 320.0;
const PADDING: f32 = 28.0;

pub fn pairing(ui: Ui) -> impl IntoElement {
    let tab = computed(move || {
        ui.reading.with(|reading| {
            let pairing = reading.screens.pairing.as_ref();
            pairing.map_or(Tab::Show, |pairing| pairing.tab)
        })
    });
    let replaces = computed(move || {
        ui.reading
            .with(|r| r.screens.pairing.as_ref()?.replaces.clone())
    });
    let quiet = ui.theme.color(|p| p.on_surface_variant);
    view()
        .flex_1()
        .child(back_bar(ui, view_of::TITLE, Ask::LeavePairing))
        .child(
            scroll().flex_1().child(
                view()
                    .px(px(16.0))
                    .pb(move || px(safe_bottom() + 16.0))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(2.0))
                            .mt(px(4.0))
                            .mb(px(20.0))
                            .child(tab_button(ui, tab, Tab::Show))
                            .child(tab_button(ui, tab, Tab::Scan)),
                    )
                    .child(
                        view()
                            .accessibility_live_region(|| LiveRegion::Polite)
                            .child(dynamic(move || match tab.get() {
                                Tab::Show => code_pane(ui).into_element(),
                                Tab::Scan => scan_pane(ui).into_element(),
                            })),
                    )
                    .child(dynamic(move || {
                        replaces.get().map(|name| {
                            words(view_of::replaces(&name), Type::BodyMedium, quiet)
                                .mt(px(24.0))
                                .text_center()
                        })
                    })),
            ),
        )
}

fn tab_button(ui: Ui, tab: Memo<Tab>, own: Tab) -> impl IntoElement {
    let theme = ui.theme;
    let is_on = move || tab.get() == own;
    let ink = move || {
        theme.0.with(|p| {
            if is_on() {
                p.on_primary
            } else {
                p.on_surface_variant
            }
        })
    };
    let (outer, mark) = match own {
        Tab::Show => ((24.0, 8.0), Icon::QrCode),
        Tab::Scan => ((8.0, 24.0), Icon::Camera),
    };
    button()
        .selected(is_on)
        .on_press(move || match own {
            Tab::Show if untracked(is_on) => {}
            Tab::Show => ui.ask(Ask::ShowCode),
            Tab::Scan => ui.ask(Ask::Scan),
        })
        .group()
        .flex_1()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .min_h(px(48.0))
        .px(px(12.0))
        .py(px(8.0))
        .overflow_hidden()
        .rounded_l(move || px(if is_on() { 24.0 } else { outer.0 }))
        .rounded_r(move || px(if is_on() { 24.0 } else { outer.1 }))
        .bg(move || {
            theme.0.with(|p| {
                if is_on() {
                    p.primary
                } else {
                    p.surface_container_highest
                }
            })
        })
        .child(state_layer(ink))
        .child(icon(mark, 20.0, ink))
        .child(
            words(own.label(), Type::LabelLarge, ink)
                .flex_shrink(1.0)
                .text_center(),
        )
}

fn code_pane(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let code = computed(move || {
        ui.reading.with(|reading| {
            let pairing = reading.screens.pairing.as_ref();
            pairing.map_or(Code::Making, |pairing| pairing.code.clone())
        })
    });
    let trouble = move |title, reason| {
        problem_card(
            theme,
            title,
            reason,
            || Label::new(Icon::Refresh, view_of::ANOTHER_CODE, false),
            move || ui.ask(Ask::ShowCode),
        )
    };
    dynamic(move || match code.get() {
        Code::Making => frame(theme.color(|p| p.surface_container_highest))
            .accessible(true)
            .label(view_of::MAKING)
            .child(spinner(24.0, theme.color(|p| p.on_surface_variant))),
        Code::Ready(picture) => view()
            .child(
                // Always black on white: cameras read an inverted code badly.
                frame(|| AdaptiveColor::rgb(0xffffff, 0xffffff))
                    .test_id("qr")
                    .accessible(true)
                    .label(view_of::PICTURE)
                    .child(qr(picture)),
            )
            .child(instruction(ui, view_of::SHOW_HINT)),
        Code::Expired => trouble(view_of::EXPIRED.0, view_of::EXPIRED.1.into()),
        Code::Failed(reason) => trouble(view_of::NOT_PAIRED, reason),
    })
}

fn side() -> f32 {
    (window().width.0 - 32.0).min(WIDEST)
}

/// The square that has the code, or what stands for it.
fn frame(color: impl Fn() -> AdaptiveColor + 'static) -> View {
    view()
        .self_center()
        .w(move || px(side()))
        .h(move || px(side()))
        .items_center()
        .justify_center()
        .rounded(px(PADDING))
        .bg(color)
}

fn instruction(ui: Ui, line: &'static str) -> impl IntoElement {
    words(line, Type::TitleMedium, ui.theme.color(|p| p.on_surface))
        .mt(px(24.0))
        .text_center()
}

/// Each module takes whole pixels, or some scanners fail.
fn qr(picture: QrPicture) -> impl IntoElement {
    let QrPicture {
        side: modules,
        path,
    } = picture;
    let path = svg_path(&path);
    let modules = f32::from(modules);
    let module = move || {
        let ratio = pixel_ratio().max(1.0);
        ((side() - 2.0 * PADDING) * ratio / modules)
            .floor()
            .max(1.0)
            / ratio
    };
    canvas(move || {
        Painter::new()
            .scale(module(), module())
            .fill_color(rgb(0x00_0000))
            .fill_path(&path, FillRule::NonZero)
    })
    .w(move || px(module() * modules))
    .h(move || px(module() * modules))
    .flex_shrink_0()
    .accessibility_elements_hidden(true)
}

fn scan_pane(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let scan = computed(move || {
        ui.reading.with(|reading| {
            let pairing = reading.screens.pairing.as_ref();
            pairing.map_or(Scan::Idle, |pairing| pairing.scan.clone())
        })
    });
    let failure = computed(move || {
        scan.with(|scan| match scan {
            Scan::Failed(reason) => Some(reason.clone()),
            Scan::Idle | Scan::Running => None,
        })
    });
    let is_running = computed(move || scan.with(|scan| *scan == Scan::Running));
    let run = move || ui.ask(Ask::Scan);
    dynamic(move || match failure.get() {
        Some(reason) => problem_card(
            theme,
            view_of::NOT_PAIRED,
            reason,
            || Label::new(Icon::Camera, view_of::OPEN_CAMERA, false),
            run,
        ),
        None => view()
            .child(
                frame(theme.color(|p| p.surface_container_highest))
                    .accessibility_elements_hidden(true)
                    .child(viewfinder(ui)),
            )
            .child(instruction(ui, view_of::SCAN_HINT))
            .child(
                view()
                    .self_center()
                    .w(move || px(side()))
                    .mt(px(20.0))
                    .child(main_button(
                        theme,
                        move || {
                            let look = Look::Filled(Tone::Neutral);
                            if is_running.get() {
                                Face {
                                    busy: true,
                                    disabled: true,
                                    ..Face::new(look, Icon::Camera, view_of::PAIRING)
                                }
                            } else {
                                Face::new(look, Icon::Camera, view_of::OPEN_CAMERA)
                            }
                        },
                        run,
                    )),
            ),
    })
}

/// Four corners around a code.
fn viewfinder(ui: Ui) -> View {
    const LENGTH: f32 = 52.0;
    const WIDTH: f32 = 3.0;
    let ink = ui.theme.color(|p| p.on_surface_variant);
    let corner = move |n: usize| {
        let mark = canvas(move || {
            let edge = WIDTH / 2.0;
            let color = ink();
            Painter::new()
                .line_width(WIDTH)
                .stroke_color(if dark() { color.dark } else { color.light })
                .begin_path()
                .move_to(edge, LENGTH)
                .line_to(edge, PADDING)
                .arc(PADDING, PADDING, PADDING - edge, PI, 1.5 * PI)
                .line_to(LENGTH, edge)
                .stroke()
        })
        .absolute()
        .size(px(LENGTH))
        .rotate(move || deg(90.0 * n as f32));
        match n {
            0 => mark.top(px(0.0)).left(px(0.0)),
            1 => mark.top(px(0.0)).right(px(0.0)),
            2 => mark.bottom(px(0.0)).right(px(0.0)),
            _ => mark.bottom(px(0.0)).left(px(0.0)),
        }
    };
    view()
        .w(move || px(side() * 0.62))
        .h(move || px(side() * 0.62))
        .items_center()
        .justify_center()
        .children((0..4).map(corner))
        .child(icon(Icon::QrCode, 72.0, ink))
}
