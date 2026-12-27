//! The sheets that explain: how to set up the phone, how to turn the access on again and
//! why the phones did not find each other.

use nsh_core::prelude::*;

use crate::cards::numbered;
use crate::pieces::{Face, Look, bottom_sheet, main_button, text_button};
use crate::screens::Ask;
use crate::theme::{Type, words};
use crate::ui::Ui;
use heimdall_view::icons::Icon;
use heimdall_view::panel::{PanelAction, Tone};
use heimdall_view::setup::{CHECK_STEPS, HOW_TO, HOW_TO_FIX};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Help {
    #[default]
    HowTo,
    Fix,
    /// With the whole reason.
    Connect(String),
}

impl Help {
    fn title(&self) -> &'static str {
        match self {
            Self::HowTo => HOW_TO.title,
            Self::Fix => HOW_TO_FIX.title,
            Self::Connect(_) => "Como resolver",
        }
    }
}

#[derive(Clone, Copy)]
pub struct HelpSheet {
    /// It outlives the closing of the sheet.
    shown: Signal<Help>,
    is_open: Signal<bool>,
}

impl HelpSheet {
    pub fn new() -> Self {
        Self {
            shown: signal(Help::default()),
            is_open: signal(false),
        }
    }

    #[cfg(not(feature = "samples"))]
    pub fn is_open(self) -> bool {
        self.is_open.get()
    }

    #[cfg(not(feature = "samples"))]
    pub fn close(self) {
        self.is_open.set(false);
    }

    pub fn open(self, help: Help) {
        self.shown.set(help);
        self.is_open.set(true);
    }
}

pub fn help(ui: Ui) -> impl IntoElement {
    let HelpSheet { shown, is_open } = ui.help;
    let is_ready = computed(move || {
        ui.reading
            .with(|reading| reading.status.as_ref().is_some_and(|s| s.is_ready()))
    });
    effect(move || {
        // With the access back, it no longer makes sense.
        if is_ready.get() && shown.with_untracked(|help| *help == Help::Fix) {
            is_open.set(false);
        }
    });
    bottom_sheet(
        ui.theme,
        is_open,
        move || shown.with(|help| help.title()).into(),
        move || content(ui, &shown.get()),
        move || footer(ui, &shown.get()),
    )
}

fn content(ui: Ui, help: &Help) -> View {
    let ink = ui.theme.color(|p| p.on_surface);
    let quiet = ui.theme.color(|p| p.on_surface_variant);
    let sheet = view().child(
        words(help.title(), Type::HeadlineSmall, ink)
            .role(AccessibilityRole::Header)
            .test_id("help-title"),
    );
    match help {
        Help::HowTo => sheet
            .child(words(HOW_TO.why, Type::BodyMedium, quiet).mt(px(6.0)))
            .child(
                numbered(
                    Type::TitleMedium,
                    14.0,
                    ink,
                    HOW_TO.steps.map(|(title, explanation)| {
                        view()
                            .child(words(title, Type::TitleMedium, ink))
                            .child(words(explanation, Type::BodyMedium, quiet).mt(px(2.0)))
                            .into_element()
                    }),
                )
                .mt(px(16.0)),
            ),
        Help::Fix => sheet
            .child(
                numbered(
                    Type::BodyLarge,
                    14.0,
                    ink,
                    HOW_TO_FIX
                        .steps
                        .map(|step| words(step, Type::BodyLarge, ink).into_element()),
                )
                .mt(px(16.0)),
            )
            .child(words(HOW_TO_FIX.why, Type::BodyMedium, quiet).mt(px(16.0))),
        Help::Connect(reason) => {
            sheet.child(words(reason.clone(), Type::BodyLarge, ink).mt(px(6.0)))
        }
    }
}

fn footer(ui: Ui, help: &Help) -> Option<View> {
    let is_open = ui.help.is_open;
    let action = match help {
        Help::HowTo => return None,
        Help::Fix => PanelAction::OpenDebugging,
        Help::Connect(_) => PanelAction::Search,
    };
    let check = (*help == Help::Fix).then(|| {
        text_button(
            Some(Icon::Checklist),
            CHECK_STEPS,
            Type::TitleMedium,
            ui.theme.color(|p| p.primary),
            move || {
                is_open.set(false);
                ui.ask(Ask::OpenSetup);
            },
        )
    });
    Some(
        view()
            .pt(px(12.0))
            .gap(px(4.0))
            .child(main_button(
                ui.theme,
                move || Face::new(Look::Filled(Tone::Neutral), action.icon(), action.label()),
                move || {
                    is_open.set(false);
                    ui.run(action);
                },
            ))
            .children(check),
    )
}
