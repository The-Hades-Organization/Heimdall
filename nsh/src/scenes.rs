//! What the buttons do with made-up saves, and the list of states that stands where the
//! app will have its menu.

use std::time::Duration;

use heimdall_types::{Copied, Direction, Game, Report, Verdict};
use heimdall_view::icons::Icon;
use heimdall_view::outlook::{CopyStep, Decision, Phase};
use heimdall_view::panel::PanelAction;
use heimdall_view::text;
use nsh_base::button;
use nsh_core::prelude::*;

use crate::keeping_samples::KeptScene;
use crate::pieces::{
    Face, Look, bottom_sheet, main_button, question_dialog, state_layer, step_progress, switch_row,
    text_button,
};
use crate::samples::{self, Scene};
use crate::theme::{Type, words};
use crate::ui::Ui;

const SEARCH_TIME: Duration = Duration::from_millis(1_200);
const COPY_TICK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
pub struct Scenes {
    pub is_menu_open: Signal<bool>,
    are_pieces_open: Signal<bool>,
    open_game: Signal<Game>,
    is_closing_asked: Signal<bool>,
    /// Ends what the state before this one was still doing.
    turn: Stored<u64>,
}

impl Scenes {
    pub fn new() -> Self {
        Self {
            is_menu_open: signal(false),
            are_pieces_open: signal(false),
            open_game: signal(Game::Terraria),
            is_closing_asked: signal(false),
            turn: stored(0),
        }
    }
}

impl Ui {
    pub fn begin(self) {
        self.set_scene(Scene::Ready);
    }

    fn set_scene(self, scene: Scene) {
        let now = self.now.get_untracked();
        self.reading.set(samples::reading(scene, now));
    }

    fn next_turn(self) -> u64 {
        self.scenes.turn.with(|turn| {
            *turn += 1;
            *turn
        })
    }

    pub fn show(self, scene: Scene) {
        self.next_turn();
        self.keeping.are_backups_open.set(false);
        self.scenes.is_menu_open.set(false);
        self.notice.set(None);
        self.set_scene(scene);
    }

    pub fn keep_answer(self, save_id: String, decision: Decision) {
        self.reading.update(|reading| {
            if let Some(outlook) = &mut reading.outlook {
                outlook.decisions.insert(save_id, decision);
            }
        });
    }

    pub fn run(self, action: PanelAction) {
        match action {
            PanelAction::Sync | PanelAction::SyncOthers(_) => self.copy(),
            PanelAction::Search | PanelAction::Verify | PanelAction::Retry => self.search(),
            PanelAction::Refresh => self.notify("A lista de exemplo já está atualizada", false),
            PanelAction::CompareVersions | PanelAction::Decide => self.open_question(),
            PanelAction::CloseGame(game) => {
                self.scenes.open_game.set(game);
                self.scenes.is_closing_asked.set(true);
            }
            PanelAction::OpenDebugging
            | PanelAction::HowToFix
            | PanelAction::HowToConnect
            | PanelAction::PairThisPhone
            | PanelAction::Pair => self.has_no_screen_yet(),
        }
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
        self.set_scene(Scene::Searching);
        self.start(async move {
            timer(SEARCH_TIME).await;
            if self.scenes.turn.get() == turn {
                self.set_scene(Scene::Ready);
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
                    if self.scenes.turn.get() != turn {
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
}

/// Where the app has its menu. Each line puts the screen in one state.
pub fn states(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let line = move |label: &'static str, run: Box<dyn Fn()>| {
        let ink = theme.color(|p| p.on_surface);
        button()
            .test_id(label)
            .on_press(run)
            .group()
            .justify_center()
            .min_h(px(48.0))
            .py(px(8.0))
            .px(px(12.0))
            .mx(px(-12.0))
            .overflow_hidden()
            .rounded(px(12.0))
            .child(state_layer(ink))
            .child(words(label, Type::BodyLarge, ink))
    };
    bottom_sheet(
        theme,
        ui.scenes.is_menu_open,
        || "Estados de exemplo".into(),
        move || {
            view()
                .child(
                    words(
                        "Estados de exemplo",
                        Type::HeadlineSmall,
                        theme.color(|p| p.on_surface),
                    )
                    .role(AccessibilityRole::Header)
                    .mb(px(8.0)),
                )
                .children(
                    Scene::ALL.map(|(scene, label)| line(label, Box::new(move || ui.show(scene)))),
                )
                .child(line(
                    "Peças",
                    Box::new(move || {
                        ui.scenes.is_menu_open.set(false);
                        ui.scenes.are_pieces_open.set(true);
                    }),
                ))
                .children(
                    KeptScene::ALL
                        .map(|(scene, label)| line(label, Box::new(move || ui.show_kept(scene)))),
                )
        },
        || None::<View>,
    )
}

/// The pieces that the main screen does not use yet.
pub fn pieces(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let steps = signal([true, false, false]);
    let first = signal(true);
    let second = signal(false);
    bottom_sheet(
        theme,
        ui.scenes.are_pieces_open,
        || "Peças".into(),
        move || {
            view()
                .gap(px(16.0))
                .child(
                    words("Peças", Type::HeadlineSmall, theme.color(|p| p.on_surface))
                        .role(AccessibilityRole::Header),
                )
                .child(
                    view()
                        .child(switch_row(theme, "Avisar quando terminar", first))
                        .child(switch_row(theme, "Mostrar os mundos", second)),
                )
                .child(step_progress(theme, move || steps.get()))
                .child(main_button(
                    theme,
                    || Face::new(Look::Tonal, Icon::Check, "Próxima etapa"),
                    move || {
                        steps.update(|steps| match steps.iter().position(|done| !done) {
                            Some(next) => steps[next] = true,
                            None => *steps = [false; 3],
                        });
                    },
                ))
                .child(main_button(
                    theme,
                    || Face {
                        busy: true,
                        disabled: true,
                        ..Face::new(Look::Tonal, Icon::Refresh, "Lendo os saves")
                    },
                    || {},
                ))
                .child(text_button(
                    Some(Icon::Restore),
                    "Mostrar um aviso",
                    Type::TitleMedium,
                    theme.color(|p| p.primary),
                    move || {
                        ui.scenes.are_pieces_open.set(false);
                        ui.notify("Backup de Fazenda Cambucá restaurado", true);
                    },
                ))
        },
        || None::<View>,
    )
}

pub fn closing(ui: Ui) -> impl IntoElement {
    let game = ui.scenes.open_game;
    question_dialog(
        ui.theme,
        ui.scenes.is_closing_asked,
        move || closing_question(game.get()),
        move || (Icon::Stop, text::close_label(game.get())),
        move || ui.notify(format!("{} fechado", game.get_untracked().name()), false),
    )
}

fn closing_question(game: Game) -> (String, &'static str) {
    (
        format!("Fechar o {}?", game.name()),
        "O que não foi salvo no jogo se perde.",
    )
}
