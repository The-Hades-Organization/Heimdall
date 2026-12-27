//! The steps that let Heimdall reach the saves.

use heimdall_host::Setup;
use heimdall_types::{Action, SETUP_STEPS, Status};
use heimdall_view::panel::{
    self, AccessGap, Failure, NO_STATUS, OPEN_DEBUGGING, PanelAction, Step, StepAction, Tone,
};
use heimdall_view::setup::{self as view_of, CodePairing, PAIRING_STEP};
use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use crate::cards::{Label, live_button, numbered, problem_card};
use crate::help::Help;
use crate::pieces::{
    Face, Look, icon, icon_button, main_button, spinner, step_progress, text_button,
};
use crate::screens::Ask;
use crate::theme::{Theme, Type, safe_bottom, words};
use crate::ui::Ui;
use heimdall_view::icons::Icon;

/// What the screen shows, so that a copy or an arrival does not make it again.
#[derive(Clone, PartialEq)]
struct Shown {
    setup: Setup,
    status: Option<Status>,
    is_unpaired: bool,
}

impl Shown {
    fn steps(&self) -> [bool; SETUP_STEPS] {
        self.setup.steps(self.status.as_ref())
    }

    fn step(&self, n: usize) -> Step {
        self.setup.step(n, self.status.as_ref())
    }

    fn gap(&self) -> Option<AccessGap> {
        self.setup.gap(self.status.as_ref())
    }

    fn current(&self) -> Option<usize> {
        self.setup.current(self.status.as_ref())
    }

    fn spoken(&self) -> String {
        let undone = self
            .setup
            .undone
            .map(|n| view_of::undone_label(&self.step(n)));
        let progress = view_of::spoken_progress(self.gap(), self.steps());
        format!("{}{progress}", undone.unwrap_or_default())
    }
}

pub fn setup(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let shown = computed(move || {
        ui.reading.with(|reading| Shown {
            setup: reading.screens.setup.clone(),
            status: reading.status.clone(),
            is_unpaired: reading.is_unpaired,
        })
    });
    let spoken = computed(move || shown.with(Shown::spoken));
    let before = stored(None::<String>);
    effect(move || {
        let now = spoken.get();
        if before.replace(Some(now.clone())).is_some() {
            announce_for_accessibility(now);
        }
    });
    let failure = computed(move || {
        ui.reading.with(|reading| match &reading.failure {
            Some(Failure::Status(reason)) => Some(reason.clone()),
            Some(Failure::Read(_)) | None => None,
        })
    });
    let is_busy = move || ui.reading.with(|reading| reading.is_busy);
    let is_finished = computed(move || shown.with(|shown| shown.gap().is_none()));
    view()
        .test_id("setup")
        .flex_1()
        .child(heading(ui, shown))
        .child(
            scroll().flex_1().child(
                view()
                    .px(px(16.0))
                    .pb(move || px(safe_bottom() + 16.0))
                    .child(dynamic(move || {
                        // Without this, a failed check after coming back would leave the
                        // step stuck in silence.
                        failure.get().map(|reason| {
                            problem_card(
                                theme,
                                NO_STATUS,
                                reason,
                                move || retry(is_busy()),
                                move || ui.run(PanelAction::Retry),
                            )
                        })
                    }))
                    .child(
                        view()
                            .mt(px(20.0))
                            .gap(px(2.0))
                            .overflow_hidden()
                            .rounded(px(20.0))
                            .children((0..SETUP_STEPS).map(|n| step_row(ui, shown, n))),
                    )
                    .child(dynamic(move || {
                        if is_finished.get() {
                            ending(ui, shown)
                        } else {
                            view().items_center().mt(px(12.0)).child(text_button(
                                Some(Icon::Help),
                                view_of::HOW_TO.title,
                                Type::TitleMedium,
                                theme.color(|p| p.primary),
                                move || ui.help.open(Help::HowTo),
                            ))
                        }
                    })),
            ),
        )
}

fn retry(is_busy: bool) -> Label {
    let action = PanelAction::Retry;
    Label::new(action.icon(), action.label(), is_busy)
}

fn heading(ui: Ui, shown: Memo<Shown>) -> impl IntoElement {
    let theme = ui.theme;
    let is_root = computed(move || shown.with(|shown| shown.setup.is_root));
    let steps = computed(move || shown.with(Shown::steps));
    view()
        .flex_shrink_0()
        .pt_safe_area()
        .px(px(4.0))
        .pb(px(12.0))
        .child(when(
            move || !is_root.get(),
            move || {
                icon_button(theme, Icon::Back, "Voltar", move || {
                    ui.ask(Ask::CloseSetup);
                })
            },
        ))
        .child(
            view()
                .px(px(16.0))
                .pt(move || px(if is_root.get() { 20.0 } else { 4.0 }))
                .child(
                    words(
                        move || view_of::title(shown.with(Shown::gap)),
                        Type::HeadlineMedium,
                        theme.color(|p| p.on_surface),
                    )
                    .letter_spacing(px(-0.28))
                    .role(AccessibilityRole::Header)
                    .test_id("setup-title"),
                )
                .child(
                    view()
                        .mt(px(14.0))
                        .mb(px(6.0))
                        .child(step_progress(theme, move || steps.get())),
                )
                .child(
                    words(
                        move || format!("{} de {SETUP_STEPS}", view_of::count(steps.get())),
                        Type::BodyMedium,
                        theme.color(|p| p.on_surface_variant),
                    )
                    .tabular_nums()
                    // The bar says it.
                    .accessibility_elements_hidden(true),
                ),
        )
}

fn ending(ui: Ui, shown: Memo<Shown>) -> View {
    let theme = ui.theme;
    let is_unpaired = computed(move || shown.with(|shown| shown.is_unpaired));
    let look = Look::Filled(Tone::Neutral);
    let pair = move || {
        let action = PanelAction::Pair;
        main_button(
            theme,
            move || Face::new(look, action.icon(), action.label()),
            move || {
                ui.ask(Ask::ShowSaves);
                ui.ask(Ask::OpenPairing);
            },
        )
    };
    view()
        .mt(px(20.0))
        .gap(px(4.0))
        .child(when(is_unpaired, pair))
        .child(dynamic(move || {
            let run = move || ui.ask(Ask::ShowSaves);
            if is_unpaired.get() {
                let color = theme.color(|p| p.primary);
                text_button(None, view_of::SEE_SAVES, Type::TitleMedium, color, run).into_element()
            } else {
                let face = move || Face {
                    icon: None,
                    ..Face::new(look, Icon::Check, view_of::SEE_SAVES)
                };
                main_button(theme, face, run).into_element()
            }
        }))
}

fn step_row(ui: Ui, shown: Memo<Shown>, n: usize) -> impl IntoElement {
    let theme = ui.theme;
    let is_done = computed(move || shown.with(|shown| shown.steps()[n]));
    let is_open = computed(move || shown.with(|shown| shown.current() == Some(n)));
    let step = computed(move || shown.with(|shown| shown.step(n)));
    let ink = move || {
        theme.0.with(|p| {
            if is_open.get() {
                p.on_primary_container
            } else {
                p.on_surface_variant
            }
        })
    };
    view()
        .flex_row()
        .items_start()
        .gap(px(16.0))
        .px(px(16.0))
        .style_with(move |s| {
            if is_open.get() {
                s.py(px(20.0)).rounded(px(20.0))
            } else {
                s.py(px(14.0)).rounded(px(4.0))
            }
        })
        .bg(move || {
            theme.0.with(|p| {
                if is_open.get() {
                    p.primary_container
                } else {
                    p.surface_bright
                }
            })
        })
        .child(marker(theme, n, is_done, is_open))
        .child(
            view()
                .flex_1()
                .pt(px(2.0))
                .child(dynamic(move || {
                    let kind = if is_open.get() {
                        Type::TitleMedium
                    } else {
                        Type::BodyLarge
                    };
                    words(move || step.with(|step| step.title), kind, ink)
                }))
                .child(when(is_open, move || {
                    if n == PAIRING_STEP {
                        pairing_step(ui, shown, step)
                    } else {
                        system_step(ui, shown, step)
                    }
                })),
        )
}

fn marker(theme: Theme, n: usize, is_done: Memo<bool>, is_open: Memo<bool>) -> impl IntoElement {
    let colors = move || {
        theme.0.with(|p| {
            if is_open.get() {
                (p.primary, p.on_primary)
            } else if is_done.get() {
                (p.secondary_container, p.on_secondary_container)
            } else {
                (p.surface_container_highest, p.on_surface)
            }
        })
    };
    let ink = move || colors().1;
    let side = move || px(28.0 * (1.0 + (font_scale() - 1.0) * 0.6));
    view()
        .flex_shrink_0()
        .w(side)
        .h(side)
        .items_center()
        .justify_center()
        .rounded(px(28.0))
        .bg(move || colors().0)
        .child(dynamic(move || {
            if is_done.get() {
                view()
                    .accessible(true)
                    .label("Concluída")
                    .child(icon(Icon::Check, 18.0, ink))
                    .into_element()
            } else {
                words((n + 1).to_string(), Type::LabelLarge, ink).into_element()
            }
        }))
}

/// Opens a screen of Android, and waits for the person to come back.
fn open_button(
    ui: Ui,
    shown: Memo<Shown>,
    action: Action,
    label: impl Fn() -> &'static str + 'static,
) -> impl IntoElement {
    let look = Look::Filled(Tone::Action);
    view().mt(px(16.0)).child(main_button(
        ui.theme,
        move || {
            if shown.with(|shown| shown.setup.is_away) {
                Face {
                    busy: true,
                    disabled: true,
                    ..Face::new(look, Icon::Open, view_of::AWAY)
                }
            } else {
                Face::new(look, Icon::Open, label())
            }
        },
        move || ui.ask(Ask::Perform(action)),
    ))
}

/// Done in a screen of Android.
fn system_step(ui: Ui, shown: Memo<Shown>, step: Memo<Step>) -> View {
    let ink = ui.theme.color(|p| p.on_primary_container);
    let action = match untracked(move || step.with(|step| step.action)) {
        StepAction::Open(action) => Some(action),
        StepAction::Pair => None,
    };
    view()
        .child(
            words(
                move || step.with(|step| step.support),
                Type::BodyMedium,
                ink,
            )
            .mt(px(4.0)),
        )
        .children(
            action.map(|action| {
                open_button(ui, shown, action, move || step.with(|step| step.button))
            }),
        )
        .child(when(
            move || step.with(|step| step.needs_confirmation),
            move || {
                aside(text_button(
                    Some(Icon::Check),
                    view_of::CONFIRM,
                    Type::TitleMedium,
                    ink,
                    move || ui.ask(Ask::ConfirmWifi),
                ))
            },
        ))
}

/// The second way out of a step.
fn aside(button: impl IntoElement) -> View {
    view().mt(px(4.0)).mb(px(-8.0)).child(button)
}

fn pairing_step(ui: Ui, shown: Memo<Shown>, step: Memo<Step>) -> View {
    let ink = ui.theme.color(|p| p.on_primary_container);
    let code = computed(move || shown.with(|shown| shown.setup.code.clone()));
    let has_no_answer = computed(move || {
        shown.with(|shown| shown.status.as_ref().and_then(panel::access_gap))
            == Some(AccessGap::NoAnswer)
    });
    view()
        .accessibility_live_region(|| LiveRegion::Polite)
        .child(dynamic(move || match code.get() {
            CodePairing::Preparing => under_way(ui, view_of::PREPARING),
            CodePairing::Checking => under_way(ui, view_of::CHECKING),
            CodePairing::Waiting => view().child(code_guide(ui)).child(open_button(
                ui,
                shown,
                Action::OpenWirelessDebugging,
                || OPEN_DEBUGGING,
            )),
            CodePairing::Idle => {
                let support = words(
                    move || step.with(|step| step.support),
                    Type::BodyMedium,
                    ink,
                );
                pair_button(ui, step, support.mt(px(4.0)), has_no_answer)
            }
            CodePairing::Failed(reason) => {
                let note = view()
                    .test_id("code-failure")
                    .flex_row()
                    .gap(px(8.0))
                    .mt(px(4.0))
                    .child(icon(Icon::Error, 20.0, ui.theme.color(|p| p.error)))
                    .child(words(reason, Type::BodyMedium, ink).flex_1());
                pair_button(ui, step, note, has_no_answer)
            }
        }))
}

fn pair_button(
    ui: Ui,
    step: Memo<Step>,
    note: impl IntoElement,
    has_no_answer: Memo<bool>,
) -> View {
    let ink = ui.theme.color(|p| p.on_primary_container);
    let is_busy = move || ui.reading.with(|reading| reading.is_busy);
    view()
        .child(note)
        .child(view().mt(px(16.0)).child(main_button(
            ui.theme,
            move || {
                let label = step.with(|step| step.button);
                Face::new(Look::Filled(Tone::Action), Icon::Key, label)
            },
            move || ui.ask(Ask::PairWithCode),
        )))
        .child(when(has_no_answer, move || {
            aside(live_button(
                Type::TitleMedium,
                ink,
                move || retry(is_busy()),
                move || ui.run(PanelAction::Retry),
            ))
        }))
}

fn under_way(ui: Ui, line: &'static str) -> View {
    let ink = ui.theme.color(|p| p.on_primary_container);
    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .mt(px(12.0))
        .child(spinner(20.0, ink))
        .child(words(line, Type::TitleMedium, ink).flex_shrink(1.0))
}

fn code_guide(ui: Ui) -> View {
    let ink = ui.theme.color(|p| p.on_primary_container);
    let (title, lines) = view_of::CODE_GUIDE;
    view()
        .child(under_way(ui, title))
        .child(code_picture(ui.theme))
        .child(numbered(
            Type::BodyMedium,
            8.0,
            ink,
            lines.map(|line| words(line, Type::BodyMedium, ink).into_element()),
        ))
}

/// The notification with the field, over the window that shows the code.
fn code_picture(theme: Theme) -> View {
    let place = |left: f32, top: f32, width: f32, height: f32| {
        view()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
    };
    let bar = move |left, top, width| {
        place(left, top, width, 6.0)
            .rounded(px(3.0))
            .bg(theme.color(|p| p.on_surface_variant))
            .opacity(0.4)
    };
    // It is part of the drawing, so it does not grow with the text.
    let digits = move |size: f32| {
        text("482 913")
            .allow_font_scaling(false)
            .text_size(px(size))
            .line_height(px(size * 1.2))
            .font_weight(FontWeight(600))
            .tabular_nums()
            .text_color(theme.color(|p| p.on_surface))
    };
    let primary = theme.color(|p| p.primary);
    view()
        .self_center()
        .w(px(240.0))
        .h(px(150.0))
        .my(px(16.0))
        .overflow_hidden()
        .accessibility_elements_hidden(true)
        .child(
            place(30.0, 1.0, 180.0, 170.0)
                .rounded(px(21.0))
                .border(px(2.5))
                .border_color(theme.color(|p| p.on_primary_container)),
        )
        .child(
            place(47.0, 70.0, 146.0, 72.0)
                .rounded(px(14.0))
                .bg(theme.color(|p| p.surface_container_highest)),
        )
        .child(bar(61.0, 84.0, 78.0))
        .child(
            place(47.0, 100.0, 146.0, 30.0)
                .items_center()
                .child(digits(24.0)),
        )
        .child(
            place(39.0, 14.0, 162.0, 48.0)
                .rounded(px(14.0))
                .bg(theme.color(|p| p.surface_bright)),
        )
        .child(place(49.0, 23.0, 16.0, 16.0).rounded(px(8.0)).bg(primary))
        .child(bar(72.0, 27.0, 56.0))
        .child(
            place(72.0, 39.0, 117.0, 16.0)
                .rounded(px(8.0))
                .border(px(1.5))
                .border_color(primary)
                .justify_center()
                .pl(px(7.0))
                .child(digits(10.0)),
        )
}
