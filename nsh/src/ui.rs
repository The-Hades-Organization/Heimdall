//! What the screen shows, and what its buttons do with made-up saves.

use std::time::Duration;

use heimdall_types::{Copied, Direction, Game, Report, Save, Snapshot, Status, Verdict};
use nsh_core::prelude::*;

use crate::pieces::Notice;
use crate::samples::{self, Scene};
use crate::theme::{Palette, Theme};
use crate::{bridge, clock};
use heimdall_view::outlook::{CopyStep, Decision, Outlook, Phase, any_version};
use heimdall_view::panel::{self, Failure, Panel, PanelAction};

const NOTICE_TIME: Duration = Duration::from_secs(6);
/// Long enough to find the button with a screen reader.
const UNDO_TIME: Duration = Duration::from_secs(20);
const SEARCH_TIME: Duration = Duration::from_millis(1_200);
const COPY_TICK: Duration = Duration::from_millis(80);

/// Everything the app reads, on this phone and on the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub status: Option<Status>,
    pub snapshot: Option<Snapshot>,
    pub failure: Option<Failure>,
    pub outlook: Option<Outlook>,
}

impl Reading {
    /// As `current_panel` of the app.
    fn panel(&self) -> Panel {
        let status = self.status.as_ref();
        let base = panel::panel(status, self.snapshot.as_ref(), self.failure.as_ref());
        let is_readable = self.failure.is_none() && status.is_none_or(Status::is_ready);
        let all_read = self.snapshot.as_ref().is_some_and(panel::all_folders_read);
        match &self.outlook {
            Some(outlook) => outlook.panel(base, is_readable, all_read),
            None => base.offering_to_pair(),
        }
    }

    /// The version on this phone, or the only one there is.
    pub fn save(&self, id: &str) -> Option<Save> {
        let own = self
            .snapshot
            .iter()
            .flat_map(|snapshot| &snapshot.games)
            .flat_map(|game| &game.saves)
            .find(|save| save.id == id);
        own.or_else(|| any_version(self.outlook.as_ref()?.comparison(id)?))
            .cloned()
    }
}

#[derive(Clone, Copy)]
pub struct Ui {
    pub theme: Theme,
    pub reading: Signal<Reading>,
    pub panel: Memo<Panel>,
    pub now: u64,
    pub collapsed: [Signal<bool>; 2],
    /// The save whose sheet shows. It outlives the closing of the sheet.
    pub opened: Signal<Option<String>>,
    pub is_sheet_open: Signal<bool>,
    pub picked: Signal<Option<Direction>>,
    /// The list of made-up states, where the app has its menu.
    pub is_menu_open: Signal<bool>,
    pub are_pieces_open: Signal<bool>,
    pub open_game: Signal<Game>,
    pub is_closing_asked: Signal<bool>,
    pub notice: Signal<Option<Notice>>,
    /// Ends what the state before this one was still doing.
    turn: Stored<u64>,
    /// The whole app: what a button starts must outlive the button.
    owner: Owner,
}

impl Ui {
    pub fn new() -> Self {
        let now = clock::now();
        let reading = signal(samples::reading(Scene::Ready, now));
        Self {
            theme: Theme(signal(Palette::default())),
            reading,
            panel: computed(move || reading.with(Reading::panel)),
            now,
            collapsed: [signal(false), signal(false)],
            opened: signal(None),
            is_sheet_open: signal(false),
            picked: signal(None),
            is_menu_open: signal(false),
            are_pieces_open: signal(false),
            open_game: signal(Game::Terraria),
            is_closing_asked: signal(false),
            notice: signal(None),
            turn: stored(0),
            owner: Owner::current(),
        }
    }

    fn start(self, work: impl Future<Output = ()> + 'static) {
        self.owner.run(|| {
            spawn(work);
        });
    }

    fn next_turn(self) -> u64 {
        self.turn.with(|turn| {
            *turn += 1;
            *turn
        })
    }

    pub fn show(self, scene: Scene) {
        self.next_turn();
        self.is_menu_open.set(false);
        self.notice.set(None);
        self.reading.set(samples::reading(scene, self.now));
    }

    pub fn open_save(self, id: String) {
        let decision = self
            .reading
            .with_untracked(|r| r.outlook.as_ref()?.decisions.get(&id).copied());
        self.picked.set(match decision {
            Some(Decision::Copy(direction)) => Some(direction),
            Some(Decision::Leave) | None => None,
        });
        self.opened.set(Some(id));
        self.is_sheet_open.set(true);
    }

    pub fn notify(self, text: impl Into<String>, undo: bool) {
        let notice = Notice {
            text: text.into(),
            undo,
        };
        self.notice.set(Some(notice.clone()));
        let time = if undo { UNDO_TIME } else { NOTICE_TIME };
        self.start(async move {
            timer(time).await;
            if self
                .notice
                .with_untracked(|now| now.as_ref() == Some(&notice))
            {
                self.notice.set(None);
            }
        });
    }

    pub fn decide(self, save_id: String, decision: Decision) {
        self.reading.update(|reading| {
            if let Some(outlook) = &mut reading.outlook {
                outlook.decisions.insert(save_id, decision);
            }
        });
        announce_for_accessibility(match decision {
            Decision::Copy(Direction::Send) => "Vai ser enviado quando você sincronizar",
            Decision::Copy(Direction::Receive) => "Vai ser recebido quando você sincronizar",
            Decision::Leave => "Fica como está",
        });
        self.is_sheet_open.set(false);
    }

    pub fn run(self, action: PanelAction) {
        match action {
            PanelAction::Sync | PanelAction::SyncOthers(_) => self.copy(),
            PanelAction::Search | PanelAction::Verify | PanelAction::Retry => self.search(),
            PanelAction::Refresh => self.notify("A lista de exemplo já está atualizada", false),
            PanelAction::CompareVersions | PanelAction::Decide => {
                let question = self.reading.with_untracked(|r| {
                    let questions = r.outlook.as_ref()?.questions();
                    Some(questions.first()?.0.save_id.clone())
                });
                if let Some(id) = question {
                    self.open_save(id);
                }
            }
            PanelAction::CloseGame(game) => {
                self.open_game.set(game);
                self.is_closing_asked.set(true);
            }
            PanelAction::OpenDebugging
            | PanelAction::HowToFix
            | PanelAction::HowToConnect
            | PanelAction::PairThisPhone
            | PanelAction::Pair => {
                self.notify("Esta parte ainda não existe na nova interface", false);
            }
        }
    }

    pub fn close_game(self) {
        let game = self.open_game.get_untracked();
        self.notify(format!("{} fechado", game.name()), false);
    }

    fn set_phase(self, phase: Phase) {
        self.reading.update(|reading| {
            if let Some(outlook) = &mut reading.outlook {
                outlook.phase = phase;
            }
        });
    }

    fn search(self) {
        let turn = self.next_turn();
        self.reading
            .set(samples::reading(Scene::Searching, self.now));
        self.start(async move {
            timer(SEARCH_TIME).await;
            if self.turn.get() == turn {
                self.reading.set(samples::reading(Scene::Ready, self.now));
            }
        });
    }

    /// Goes through the queue as a real copy does, one save after the other.
    fn copy(self) {
        let Some((plan, queue)) = self.reading.with_untracked(|reading| {
            let outlook = reading.outlook.as_ref()?;
            let Phase::Planned(plan) = &outlook.phase else {
                return None;
            };
            Some((plan.clone(), outlook.queue()))
        }) else {
            return;
        };
        let turn = self.next_turn();
        self.set_phase(Phase::Syncing {
            plan: plan.clone(),
            queue: queue.clone(),
        });
        self.start(async move {
            for (id, direction) in &queue {
                let Some(save) = self.reading.with_untracked(|r| r.save(id)) else {
                    continue;
                };
                for tenth in 0..=10 {
                    timer(COPY_TICK).await;
                    if self.turn.get() != turn {
                        return;
                    }
                    self.reading.update(|reading| {
                        if let Some(outlook) = &mut reading.outlook {
                            outlook.copying.advance(CopyStep {
                                save_id: id.clone(),
                                name: save.name.clone(),
                                direction: *direction,
                                done: save.size / 10 * tenth,
                                total: save.size,
                            });
                        }
                    });
                }
            }
            let is_queued = |id: &String| queue.iter().any(|(queued, _)| queued == id);
            let report = Report {
                copied: queue
                    .iter()
                    .map(|(id, direction)| Copied {
                        save_id: id.clone(),
                        direction: *direction,
                        failure: None,
                        replaced: None,
                    })
                    .collect(),
                others_same: plan
                    .comparisons
                    .iter()
                    .all(|c| c.verdict == Verdict::Same || is_queued(&c.save_id)),
                open_here: None,
            };
            self.set_phase(Phase::Finished {
                plan,
                queue,
                report,
            });
        });
    }

    /// Runs the Kotlin layer, which only exists in the APK.
    pub fn share(self) {
        self.is_menu_open.set(false);
        self.start(async move {
            let glance = samples::glance(self.now);
            let answer = bridge::call("showGlance", &glance).await;
            self.notify(
                answer.map_or_else(|error| error, |_| "Widget e botão atualizados".into()),
                false,
            );
        });
    }

    /// The key of the ADB connection and the privileged program.
    pub fn check_access(self) {
        self.is_menu_open.set(false);
        let Some(folder) = data_dir() else { return };
        self.start(async move {
            let key =
                blocking(move || heimdall_adb::KeyStore::new(folder.join("adb")).paired()).await;
            let pairing = match key {
                Ok(Ok(Some(_))) => "Pareado",
                Ok(Ok(None)) => "Sem pareamento",
                Ok(Err(_)) | Err(_) => "Pareamento ilegível",
            };
            let program = match bridge::call("privilegedProgram", &()).await {
                Ok(_) => "programa instalado".to_owned(),
                Err(error) => error,
            };
            self.notify(format!("{pairing}, {program}"), false);
        });
    }
}
