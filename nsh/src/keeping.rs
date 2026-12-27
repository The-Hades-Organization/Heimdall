//! What the screens of the backups and of the work with the app closed keep. What their
//! buttons do is in `keeping_live.rs`, or in `keeping_samples.rs` with made-up saves.

use heimdall_types::{Ahead, Game, Save, Shortcuts};
use heimdall_view::backups::newest_of;
use heimdall_view::icons::Icon;
use heimdall_view::restore::Request;
use heimdall_view::shortcuts::{SETS, Shortcut};
use heimdall_view::text;
use nsh_core::prelude::*;

use crate::clock;
use crate::pieces::{Face, Look, main_button, text_button};
use crate::screens::Ask;
use crate::theme::Type;
use crate::ui::Ui;

#[derive(Clone, Copy)]
pub struct Keeping {
    pub are_backups_open: Signal<bool>,
    /// The save whose sheet opened the backups, shown first.
    pub target: Signal<Option<String>>,
    /// The groups of the backups, as those of the main screen.
    pub collapsed: [Signal<bool>; 2],
    pub is_drive_open: Signal<bool>,
    pub is_ahead_open: Signal<bool>,
    /// `None` until Android says it, and if it never does.
    pub ahead: Signal<Option<Ahead>>,
    pub is_ahead_changing: Signal<bool>,
    pub ahead_failure: Signal<Option<String>>,
    pub are_shortcuts_open: Signal<bool>,
    /// `None` until the first answer; inside, `None` when nobody could say.
    pub found: Signal<Option<Option<Shortcuts>>>,
    /// Those that Android has not answered about yet.
    pub adding: Signal<Vec<Shortcut>>,
    /// The last answer that needs words, beside the row it is about.
    pub told: Signal<Option<(Shortcut, String)>>,
    /// What the button of the notice does.
    pub undo: Stored<Option<Request>>,
}

impl Keeping {
    pub fn new() -> Self {
        Self {
            are_backups_open: signal(false),
            target: signal(None),
            collapsed: [signal(false), signal(false)],
            is_drive_open: signal(false),
            is_ahead_open: signal(false),
            ahead: signal(None),
            is_ahead_changing: signal(false),
            ahead_failure: signal(None),
            are_shortcuts_open: signal(false),
            found: signal(None),
            adding: signal(Vec::new()),
            told: signal(None),
            undo: stored(None),
        }
    }
}

pub fn index(game: Game) -> usize {
    usize::from(game == Game::Terraria)
}

impl Ui {
    /// The backup shown first is the newest of `target`.
    pub fn open_backups(self, target: Option<String>) {
        let landing = target.and_then(|save_id| {
            self.reading.with_untracked(|reading| {
                let backup = newest_of(reading.shelf.list(), &save_id)?;
                Some((backup.id.clone(), backup.save.game))
            })
        });
        if let Some((_, game)) = &landing {
            // Without changing what the person chose for the next time.
            self.keeping.collapsed[index(*game)].set(false);
        }
        self.keeping.target.set(landing.map(|(id, _)| id));
        self.is_sheet_open.set(false);
        self.drop_undo();
        self.keeping.are_backups_open.set(true);
    }

    pub fn open_drive(self) {
        self.drop_undo();
        self.keeping.is_drive_open.set(true);
        self.ask(Ask::OpenDrive);
    }

    /// Another screen is in the place of the main one.
    pub fn is_home_covered(self) -> bool {
        self.keeping.are_backups_open.get() | self.keeping.is_drive_open.get()
    }

    pub fn open_ahead(self) {
        self.keeping.ahead_failure.set(None);
        self.drop_undo();
        self.keeping.is_ahead_open.set(true);
        self.load_ahead();
    }

    pub fn open_shortcuts(self) {
        self.keeping.told.set(None);
        self.drop_undo();
        self.keeping.are_shortcuts_open.set(true);
        self.start(async move { self.look_at_shortcuts().await });
    }

    /// What Android says now, telling a screen reader what has just come.
    pub async fn look_at_shortcuts(self) {
        let now = self.find_shortcuts().await;
        let before = self.keeping.found.get_untracked();
        self.keeping.found.set(Some(now.clone()));
        let Some(before) = before else { return };
        let of_widgets = SETS.iter().flat_map(|set| set.kinds);
        let every = of_widgets.map(|kind| Shortcut::Widget(*kind));
        for shortcut in every.chain([Shortcut::Tile]) {
            if shortcut.is_there(now.as_ref()) && !shortcut.is_there(before.as_ref()) {
                announce_for_accessibility(shortcut.arrival());
            }
        }
    }

    pub fn add_shortcut(self, shortcut: Shortcut) {
        let keeping = self.keeping;
        if keeping
            .adding
            .with_untracked(|adding| adding.contains(&shortcut))
        {
            return;
        }
        keeping.adding.update(|adding| adding.push(shortcut));
        keeping.told.set(None);
        self.start(async move {
            let answer = shortcut.answer(self.ask_for_shortcut(shortcut).await);
            self.look_at_shortcuts().await;
            keeping
                .adding
                .update(|adding| adding.retain(|other| *other != shortcut));
            keeping.told.set(answer.map(|text| (shortcut, text)));
        });
    }

    /// Asks before anything happens, over what is open.
    pub fn ask_restore(self, request: Request) {
        self.is_sheet_open.set(false);
        self.drop_undo();
        self.ask(Ask::OpenRestore(request));
    }

    pub fn notify_done(self, text: String, undo: Option<Request>) {
        let can_undo = undo.is_some();
        self.keeping.undo.replace(undo);
        self.notify(text, can_undo);
    }

    /// The button of the notice, which is an answer already.
    pub fn undo(self) {
        self.notice.set(None);
        if let Some(request) = self.keeping.undo.replace(None) {
            self.ask(Ask::UndoRestore(request));
        }
    }

    /// Its button would sit under whatever opens now.
    fn drop_undo(self) {
        let can_undo = self
            .notice
            .with_untracked(|notice| notice.as_ref().is_some_and(|notice| notice.undo));
        if can_undo {
            self.notice.set(None);
        }
    }
}

/// The ways out of the sheet of a save that lead to its backups.
pub fn sheet_buttons(
    ui: Ui,
    save: &Save,
    replaced: Option<String>,
    count: usize,
) -> Vec<AnyElement> {
    let undo = replaced.map(|backup_id| {
        let save = save.clone();
        main_button(
            ui.theme,
            || Face::new(Look::Tonal, Icon::Restore, "Voltar à versão anterior"),
            move || {
                let now = ui.now.get_untracked();
                let request = ui.reading.with_untracked(|reading| {
                    let backups = reading.shelf.list();
                    Request::undo_copy(&backup_id, &save, backups, now, clock::moment)
                });
                ui.ask_restore(request);
            },
        )
        .into_element()
    });
    let id = save.id.clone();
    let see = (count > 0).then(|| {
        text_button(
            Some(Icon::History),
            format!("Ver {}", text::backups(count)),
            Type::TitleMedium,
            ui.theme.color(|p| p.primary),
            move || ui.open_backups(Some(id.clone())),
        )
        .into_element()
    });
    undo.into_iter().chain(see).collect()
}
