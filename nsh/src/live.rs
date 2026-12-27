//! The screen on the saves of this phone. The work goes on in the session of the process,
//! which outlives the screen: here is only the way there and back.

use heimdall_host::Note;
use heimdall_types::Comparison;
use heimdall_view::outlook::Decision;
use heimdall_view::panel::PanelAction;
use nsh_core::platform::Lifecycle;
use nsh_core::prelude::*;
use tokio::sync::broadcast::error::RecvError;

use crate::screens::Ask;
use crate::theme::Palette;
use crate::ui::Ui;
use crate::{bridge, clock};

impl Ui {
    /// Shows what the session knows, now and at each change.
    pub fn begin(self) {
        let live = match bridge::live() {
            Ok(live) => live,
            Err(reason) => return self.notify(reason, false),
        };
        self.begin_keeping(live);
        self.start(async move {
            let mut readings = live.follow();
            loop {
                let reading = readings.borrow_and_update().clone();
                self.now.set(clock::now());
                self.reading.set(reading);
                if readings.changed().await.is_err() {
                    return;
                }
            }
        });
        self.start(async move {
            let mut notes = live.notes();
            loop {
                match notes.recv().await {
                    Ok(Note::Notice(text)) => self.notify(text, false),
                    Ok(Note::Spoken(text)) => announce_for_accessibility(text),
                    Ok(Note::Done { text, undo }) => self.notify_done(text, undo),
                    Ok(Note::GoHome) => self.go_home(),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                }
            }
        });
        // The wallpaper may have changed while the app was away.
        effect(move || {
            if lifecycle() == Lifecycle::Background {
                return;
            }
            self.now.set(clock::now());
            self.start(async move {
                if let Some(colors) = live.colors().await {
                    self.theme.0.set(Palette::from(&colors));
                }
            });
        });
    }

    /// False when the versions are not those any more.
    pub fn keep_answer(self, about: &Comparison, decision: Decision) -> bool {
        bridge::live().is_ok_and(|live| live.decide(about, decision))
    }

    pub fn ask(self, ask: Ask) {
        let live = match bridge::live() {
            Ok(live) => live,
            Err(reason) => return self.notify(reason, false),
        };
        match ask {
            Ask::OpenPairing => live.open_pairing(),
            Ask::LeavePairing => live.leave_pairing(),
            Ask::ShowCode => live.show_code(),
            Ask::Scan => live.scan(),
            Ask::OpenUnpair => live.ask_unpair(),
            Ask::CloseUnpair => live.close_unpair(),
            Ask::Unpair => live.unpair(),
            Ask::OpenSetup => live.open_setup(),
            Ask::CloseSetup => live.close_setup(),
            Ask::ShowSaves => live.show_saves(),
            Ask::ConfirmWifi => live.confirm_wifi(),
            Ask::PairWithCode => live.pair_with_code(),
            Ask::PairThisPhone => live.pair_this_phone(),
            Ask::Perform(action) => live.perform(action),
            Ask::OpenCloseGame(game) => live.ask_close_game(game),
            Ask::CancelCloseGame => live.cancel_close_game(),
            Ask::GoOnClosing => live.go_on_closing(),
            Ask::AnswerArrival(arrival, is_wanted) => live.answer_arrival(arrival, is_wanted),
            Ask::OpenRestore(request) => live.ask_restore(request),
            Ask::DismissRestore => live.dismiss_restore(),
            Ask::ConfirmRestore => live.confirm_restore(),
            Ask::CloseGameOfRestore => live.close_game_of_restore(),
            Ask::UndoRestore(request) => live.undo_restore(request),
            Ask::OpenDrive => live.open_drive(),
            Ask::Drive(task) => live.run_drive(task),
        }
    }

    pub fn may_leave(self) -> bool {
        bridge::live().map_or(true, |live| live.may_leave())
    }

    pub fn run(self, action: PanelAction) {
        let live = match bridge::live() {
            Ok(live) => live,
            Err(reason) => return self.notify(reason, false),
        };
        match action {
            PanelAction::Sync | PanelAction::SyncOthers(_) => {
                let seen = self.reading.with_untracked(|reading| {
                    let plan_id = reading.outlook.as_ref()?.plan_id()?;
                    Some(plan_id.to_owned())
                });
                if let Some(plan_id) = seen {
                    live.sync_seen(&plan_id);
                }
            }
            PanelAction::Search
            | PanelAction::Verify
            | PanelAction::Retry
            | PanelAction::Refresh => live.reload(true),
            PanelAction::CompareVersions | PanelAction::Decide => self.open_question(),
            PanelAction::CloseGame(_)
            | PanelAction::OpenDebugging
            | PanelAction::HowToFix
            | PanelAction::HowToConnect
            | PanelAction::PairThisPhone
            | PanelAction::Pair => self.go_to(action),
        }
    }
}
