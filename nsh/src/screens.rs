//! Which screen shows, how the back button leaves it, and what the buttons of all the
//! screens but the main one ask for.

use heimdall_host::Task;
use heimdall_types::{Action, Arrival, Game};
use heimdall_view::panel::PanelAction;
use heimdall_view::restore::Request;
use nsh_core::prelude::*;

use crate::help::Help;
use crate::pieces::icon_button;
use crate::theme::{Type, words};
use crate::ui::Ui;
use heimdall_view::icons::Icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// It is not known yet which screen to open.
    Opening,
    Setup,
    Pairing,
    Home,
}

/// What a button asks for, whoever answers: the session or the made-up saves.
#[derive(Clone)]
#[allow(clippy::large_enum_variant)] // One for each press, and never kept in a list.
pub enum Ask {
    OpenPairing,
    LeavePairing,
    ShowCode,
    Scan,
    OpenUnpair,
    CloseUnpair,
    Unpair,
    OpenSetup,
    CloseSetup,
    ShowSaves,
    ConfirmWifi,
    PairWithCode,
    PairThisPhone,
    #[cfg_attr(feature = "samples", allow(dead_code))]
    Perform(Action),
    OpenCloseGame(Game),
    CancelCloseGame,
    GoOnClosing,
    /// `true` to use it, `false` to throw it away.
    AnswerArrival(Arrival, bool),
    OpenRestore(Request),
    DismissRestore,
    ConfirmRestore,
    /// From the restore that found it open.
    CloseGameOfRestore,
    UndoRestore(Request),
    OpenDrive,
    Drive(Task),
}

impl Ui {
    pub fn place(self) -> Place {
        self.reading.with(|reading| {
            let is_unknown = reading.status.is_none()
                && reading.failure.is_none()
                && reading.snapshot.is_none()
                && !reading.is_busy;
            if is_unknown {
                Place::Opening
            } else if reading.screens.setup.is_shown() {
                Place::Setup
            } else if reading.screens.pairing.is_some() {
                Place::Pairing
            } else {
                Place::Home
            }
        })
    }

    /// The buttons of the panel that lead to another screen.
    pub fn go_to(self, action: PanelAction) {
        match action {
            PanelAction::OpenDebugging => self.ask(Ask::Perform(Action::OpenWirelessDebugging)),
            PanelAction::PairThisPhone => self.ask(Ask::PairThisPhone),
            PanelAction::Pair => self.ask(Ask::OpenPairing),
            PanelAction::CloseGame(game) => self.ask(Ask::OpenCloseGame(game)),
            PanelAction::HowToFix => self.help.open(Help::Fix),
            PanelAction::HowToConnect => {
                // Fixed when it opens, so that a new search does not empty it.
                let reason = self.reading.with_untracked(|reading| {
                    let outlook = reading.outlook.as_ref()?;
                    outlook.why_not_compared().map(ToOwned::to_owned)
                });
                self.help.open(Help::Connect(reason.unwrap_or_default()));
            }
            PanelAction::Refresh
            | PanelAction::Retry
            | PanelAction::Search
            | PanelAction::Verify
            | PanelAction::Sync
            | PanelAction::SyncOthers(_)
            | PanelAction::CompareVersions
            | PanelAction::Decide => {}
        }
    }

    /// Whether the press was taken. If not, Android leaves the app. The sheets and the
    /// dialogs take theirs before this.
    pub fn go_back(self) -> bool {
        let place = untracked(move || self.place());
        let is_root = self
            .reading
            .with_untracked(|reading| reading.screens.setup.is_root);
        match place {
            Place::Setup if !is_root => self.ask(Ask::CloseSetup),
            Place::Pairing => self.ask(Ask::LeavePairing),
            Place::Home if self.keeping.are_backups_open.get_untracked() => {
                self.keeping.are_backups_open.set(false);
            }
            Place::Home if self.keeping.is_drive_open.get_untracked() => {
                self.keeping.is_drive_open.set(false);
            }
            Place::Opening | Place::Setup | Place::Home => return !self.may_leave(),
        }
        true
    }
}

/// The bar of a screen that has another under it.
pub fn back_bar(ui: Ui, title: &'static str, back: Ask) -> impl IntoElement {
    let theme = ui.theme;
    view()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .pt_safe_area()
        .px(px(4.0))
        .child(icon_button(theme, Icon::Back, "Voltar", move || {
            ui.ask(back.clone());
        }))
        .child(
            view()
                .flex_1()
                .justify_center()
                .min_h(px(64.0))
                .pl(px(4.0))
                .pr(px(16.0))
                .child(
                    words(title, Type::TitleLarge, theme.color(|p| p.on_surface))
                        .role(AccessibilityRole::Header),
                ),
        )
}
