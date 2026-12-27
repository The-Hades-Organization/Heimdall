//! Made-up backups, and what the buttons of `keeping.rs` do with them. The backups are
//! those of `frontend/src/samples.rs`.

use std::sync::Arc;
use std::time::Duration;

use heimdall_host::Shelf;
use heimdall_types::{
    Ahead, Backup, Details, Game, RestoreFailure, Save, SaveKind, Season, Shortcuts, Snapshot,
    Warning, WidgetKind,
};
use heimdall_view::ahead::Switch;
use heimdall_view::restore::{Request, Stage};
use heimdall_view::shortcuts::Shortcut;
use nsh_core::prelude::*;

use crate::samples::Scene;
use crate::screens::Ask;
use crate::ui::Ui;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
const RESTORE_TIME: Duration = Duration::from_millis(1_500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptScene {
    Loading,
    Empty,
    Extremes,
    Failure,
    NoAccess,
    LeftBehind,
    Running,
    Unchanged,
    GameOpen,
    Unsure,
    AheadOff,
    AheadOn,
    AheadRefused,
    Shortcuts,
    ShortcutsAdded,
    ShortcutsByHand,
}

impl KeptScene {
    pub const ALL: [(Self, &str); 16] = [
        (Self::Loading, "Backups: lendo"),
        (Self::Empty, "Backups: nenhum"),
        (Self::Extremes, "Backups: nomes iguais"),
        (Self::Failure, "Backups: leitura falhou"),
        (Self::NoAccess, "Backups: sem acesso"),
        (Self::LeftBehind, "Backups: antigos de fora"),
        (Self::Running, "Restaurando"),
        (Self::Unchanged, "Restauração que falhou"),
        (Self::GameOpen, "Restauração com o jogo aberto"),
        (Self::Unsure, "Restauração sem resposta"),
        (Self::AheadOff, "App fechado: desligado"),
        (Self::AheadOn, "App fechado: ligado"),
        (Self::AheadRefused, "App fechado: recusado"),
        (Self::Shortcuts, "Atalhos: nenhum"),
        (Self::ShortcutsAdded, "Atalhos: na tela"),
        (Self::ShortcutsByHand, "Atalhos: na mão"),
    ];
}

pub fn shelf(snapshot: &Snapshot, now: u64) -> Shelf {
    let saves: Vec<&Save> = snapshot.games.iter().flat_map(|game| &game.saves).collect();
    let copy = |id: &str, age: u64, change: fn(&mut Save)| {
        let save = saves.iter().find(|save| save.id == id)?;
        let mut save = Save::clone(save);
        change(&mut save);
        Some(Backup {
            id: format!("{id}-{age}"),
            created_at: now - age,
            save,
        })
    };
    let kept = [
        copy("ravena", 10 * MINUTE, |_| {}),
        copy("vale", 11 * MINUTE, |save| times(save, 213)),
        copy("cambuca", DAY, |save| farm_day(save, 11, Season::Fall)),
        copy("ravena", DAY + 10 * MINUTE, |_| {}),
        copy("cambuca", 2 * DAY, |save| farm_day(save, 8, Season::Fall)),
        copy("cambuca", 4 * DAY, |save| {
            farm_day(save, 26, Season::Summer)
        }),
        copy("ravena", 4 * DAY + HOUR, |_| {}),
        copy("vale", 4 * DAY + 2 * HOUR, |save| times(save, 208)),
        copy("vale", 6 * DAY, |save| times(save, 199)),
        copy("vale", 30 * DAY, |save| times(save, 150)),
    ];
    Shelf {
        backups: Some(Arc::new(kept.into_iter().flatten().collect())),
        ..Shelf::default()
    }
}

fn farm_day(save: &mut Save, new_day: u32, new_season: Season) {
    if let Some(Details::Farm { day, season, .. }) = &mut save.details {
        *day = new_day;
        *season = new_season;
    }
}

fn times(save: &mut Save, times: u32) {
    if let Some(Details::World { times_saved, .. }) = &mut save.details {
        *times_saved = times;
    }
}

/// Another save with a name that is taken, once of another kind and once of the same.
fn with_the_same_names(kept: &mut Vec<Backup>, now: u64) {
    let Some(ravena) = kept
        .iter()
        .find(|backup| backup.save.id == "ravena")
        .cloned()
    else {
        return;
    };
    let other = |id: &str, kind, age| Backup {
        id: id.into(),
        created_at: now - age,
        save: Save {
            id: id.into(),
            kind,
            details: None,
            warning: Some(Warning::UnknownFormat),
            ..ravena.save.clone()
        },
    };
    kept.push(other("Worlds/Ravena.wld", SaveKind::World, 400 * DAY));
    kept.push(other("Players/Ravena2.plr", SaveKind::Character, HOUR));
    for backup in kept {
        if backup.save.id == "cambuca" {
            backup.save.warning = Some(Warning::Incomplete);
        }
    }
}

impl Ui {
    pub fn show_kept(self, scene: KeptScene) {
        let base = match scene {
            KeptScene::NoAccess => Scene::NoAccess,
            _ => Scene::Ready,
        };
        self.show(base);
        let now = self.now.get_untracked();
        self.reading.update(|reading| {
            let shelf = &mut reading.shelf;
            match scene {
                KeptScene::Loading => shelf.backups = None,
                KeptScene::Empty => shelf.backups = Some(Arc::default()),
                KeptScene::Extremes => {
                    let mut kept = shelf.list().to_vec();
                    with_the_same_names(&mut kept, now);
                    shelf.backups = Some(Arc::new(kept));
                }
                KeptScene::Failure => {
                    shelf.failure = Some("O celular não respondeu a tempo.".into());
                }
                KeptScene::LeftBehind => {
                    shelf.left_behind = 2;
                    shelf.not_moved = Some(
                        "Os backups antigos ainda não foram para Documentos: falta espaço no \
                         celular."
                            .into(),
                    );
                }
                _ => {}
            }
        });
        let failure = match scene {
            KeptScene::Unchanged => Some(RestoreFailure::Unchanged(
                "O backup não passou na conferência. Nada foi alterado.".into(),
            )),
            KeptScene::GameOpen => Some(RestoreFailure::GameOpen {
                game: Game::Terraria,
                reason: "O Terraria está aberto neste celular. Salve, feche o jogo e tente de \
                         novo. Nada foi alterado."
                    .into(),
            }),
            KeptScene::Unsure => Some(RestoreFailure::Unsure(
                "O celular parou de responder. Confira o save na lista antes de abrir o jogo."
                    .into(),
            )),
            _ => None,
        };
        let ahead = |on, refused| {
            self.keeping.ahead.set(Some(Ahead {
                on,
                sends: false,
                refused,
            }));
            self.open_ahead();
        };
        let widgets = |found: Shortcuts, told: Option<(Shortcut, String)>| {
            self.keeping.found.set(Some(Some(found)));
            self.open_shortcuts();
            self.keeping.told.set(told);
        };
        let none = Shortcuts {
            tile: Some(false),
            ..Shortcuts::default()
        };
        match scene {
            KeptScene::Shortcuts => widgets(none, None),
            KeptScene::ShortcutsAdded => {
                let added = vec![WidgetKind::Adaptive, WidgetKind::Save];
                let found = Shortcuts {
                    tile: Some(true),
                    widget: Some(true),
                    added,
                };
                widgets(found, None);
            }
            KeptScene::ShortcutsByHand => {
                let reason = "A tela inicial não aceitou o pedido. Toque e segure nela, abra a \
                              lista de widgets e escolha o Heimdall.";
                let adaptive = Shortcut::Widget(WidgetKind::Adaptive);
                widgets(none, Some((adaptive, reason.into())));
            }
            KeptScene::AheadOff => ahead(false, false),
            KeptScene::AheadOn => ahead(true, false),
            KeptScene::AheadRefused => ahead(true, true),
            KeptScene::Running | KeptScene::Unchanged | KeptScene::GameOpen | KeptScene::Unsure => {
                self.open_backups(None);
                let stage = failure.map_or(Stage::Running, Stage::Failed);
                self.reading.update(|reading| {
                    let backup = reading.shelf.list().iter().find(|b| b.save.id == "vale");
                    reading.shelf.dialog = backup.map(|backup| {
                        let request = Request {
                            errand: heimdall_view::restore::Errand::Restore(backup.id.clone()),
                            save_name: backup.save.name.clone(),
                            game: backup.save.game,
                            question: None,
                        };
                        (request, stage)
                    });
                });
            }
            _ => self.open_backups(None),
        }
    }

    pub fn keep_groups(self) {}

    pub fn confirm_restore(self) {
        let mut begun = None;
        self.reading
            .update(|reading| begun = reading.shelf.confirm());
        let Some(request) = begun else { return };
        self.start(async move {
            timer(RESTORE_TIME).await;
            self.reading.update(|reading| reading.shelf.dialog = None);
            let text = request.done();
            self.notify_done(text, request.undo(Some("replaced".into())));
        });
    }

    pub fn undo_restore(self, request: Request) {
        self.ask(Ask::OpenRestore(request));
        self.confirm_restore();
    }

    pub async fn find_shortcuts(self) -> Option<Shortcuts> {
        let found = self.keeping.found.get_untracked().flatten();
        found.or_else(|| {
            Some(Shortcuts {
                tile: Some(false),
                ..Shortcuts::default()
            })
        })
    }

    pub async fn ask_for_shortcut(self, shortcut: Shortcut) -> Result<bool, String> {
        timer(RESTORE_TIME).await;
        self.keeping.found.update(|found| {
            let found = found.get_or_insert_default().get_or_insert_default();
            match shortcut {
                Shortcut::Tile => found.tile = Some(true),
                Shortcut::Widget(kind) => found.added.push(kind),
            }
        });
        Ok(true)
    }

    pub fn load_ahead(self) {
        if self.keeping.ahead.with_untracked(Option::is_none) {
            self.keeping.ahead.set(Some(Ahead::default()));
        }
    }

    pub fn press_switch(self, switch: Switch) {
        self.keeping
            .ahead
            .update(|ahead| *ahead = ahead.map(|ahead| switch.press(ahead)));
    }
}
