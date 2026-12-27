//! The buttons of `keeping.rs` on the saves of this phone.

use heimdall_host::{Closed, Cover};
use heimdall_types::{Game, Shortcuts};
use heimdall_view::ahead::Switch;
use heimdall_view::shortcuts::Shortcut;
use nsh_core::platform::Lifecycle;
use nsh_core::prelude::*;

use crate::bridge::{self, Live};
use crate::keeping::index;
use crate::ui::Ui;

impl Ui {
    /// Part of [`Ui::begin`].
    pub fn begin_keeping(self, live: &'static std::sync::Arc<Live>) {
        let closed = live.closed();
        for game in Game::ALL {
            let i = index(game);
            self.collapsed[i].set(closed.saves.contains(&game));
            self.keeping.collapsed[i].set(closed.backups.contains(&game));
        }
        effect(move || live.set_cover(self.cover()));
        effect(move || {
            if !self.keeping.is_drive_open.get() {
                live.close_drive();
            }
        });
        // Android answers about a widget only by having it, or not, when the app is back.
        effect(move || {
            if lifecycle() == Lifecycle::Active && self.keeping.are_shortcuts_open.get_untracked() {
                self.start(async move { self.look_at_shortcuts().await });
            }
        });
        // Nothing may stay under the setup when it becomes the only screen.
        let is_setup_root = computed(move || self.reading.with(|r| r.screens.setup.is_root));
        effect(move || {
            if is_setup_root.get() {
                self.go_home();
            }
        });
    }

    /// What only the interface knows. The questions, the setup and the pairing are in the
    /// session, which takes them for a [`Cover::Errand`] by itself.
    fn cover(self) -> Cover {
        let sheets = [
            self.is_sheet_open,
            self.is_menu_open,
            self.keeping.is_ahead_open,
            self.keeping.are_shortcuts_open,
        ];
        // Each one is read, so that the effect follows them all.
        let is_any_open = sheets.map(|sheet| sheet.get()).contains(&true) | self.help.is_open();
        let is_home_covered = self.is_home_covered();
        if is_any_open {
            Cover::Sheet
        } else if is_home_covered {
            Cover::Backups
        } else {
            Cover::Nothing
        }
    }

    /// A shortcut brought the person back to look at the panel.
    pub fn go_home(self) {
        self.is_sheet_open.set(false);
        self.is_menu_open.set(false);
        self.help.close();
        self.keeping.is_ahead_open.set(false);
        self.keeping.are_shortcuts_open.set(false);
        self.keeping.are_backups_open.set(false);
        self.keeping.is_drive_open.set(false);
    }

    /// The person opened or closed a group.
    pub fn keep_groups(self) {
        let closed = |list: [Signal<bool>; 2]| {
            let mut games = Game::ALL.to_vec();
            games.retain(|game| list[index(*game)].get_untracked());
            games.into_iter().collect()
        };
        if let Ok(live) = bridge::live() {
            live.keep_closed(&Closed {
                saves: closed(self.collapsed),
                backups: closed(self.keeping.collapsed),
            });
        }
    }

    pub async fn find_shortcuts(self) -> Option<Shortcuts> {
        bridge::live().ok()?.shortcuts().await
    }

    pub async fn ask_for_shortcut(self, shortcut: Shortcut) -> Result<bool, String> {
        bridge::live()?.add_shortcut(shortcut).await
    }

    pub fn load_ahead(self) {
        let Ok(live) = bridge::live() else { return };
        self.start(async move {
            match live.works_ahead().await {
                Ok(ahead) => self.keeping.ahead.set(Some(ahead)),
                Err(reason) => self.keeping.ahead_failure.set(Some(reason)),
            }
        });
    }

    pub fn press_switch(self, switch: Switch) {
        let keeping = self.keeping;
        let Some(before) = keeping.ahead.get_untracked() else {
            return;
        };
        if keeping.is_ahead_changing.get_untracked() {
            return;
        }
        let Ok(live) = bridge::live() else { return };
        let after = switch.press(before);
        keeping.is_ahead_changing.set(true);
        keeping.ahead_failure.set(None);
        self.start(async move {
            let changed = live.set_works_ahead(after).await;
            keeping.is_ahead_changing.set(false);
            match changed {
                Ok(()) => keeping.ahead.set(Some(after)),
                Err(reason) => keeping.ahead_failure.set(Some(reason)),
            }
        });
    }
}
