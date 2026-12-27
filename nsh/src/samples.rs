//! Made-up saves and a made-up second phone, in each state that the screen has.
//!
//! The saves and the phrases of failure are those of `frontend/src/samples.rs`.

use heimdall_types::{
    Access, Comparison, Conflict, Copied, Details, Difficulty, Direction, FolderState, Game,
    GameSaves, Glance, GlanceGame, GlanceList, GlanceSave, GlanceSide, GlanceTone, InstalledGame,
    Obstacle, Peer, Plan, Report, Save, SaveKind, Season, Snapshot, Status, Verdict, Warning,
    WorldMode,
};
use nsh_core::prelude::{ImageAsset, asset};

use crate::ui::Reading;
use heimdall_view::outlook::{CopyStep, Copying, Outlook, Phase};
use heimdall_view::panel::Failure;
use heimdall_view::text;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

// Stand-ins for the icons of the installed games, which come from Android.
const FIELD: ImageAsset = asset!("field.png");
const LAYERS: ImageAsset = asset!("layers.png");

const UNREACHABLE: &str = "Não achei o outro celular (Moto da sala). Abra o Heimdall nele e confira se os dois estão no mesmo Wi-Fi. Se já estiverem, o roteador pode estar impedindo que um veja o outro: ligue o ponto de acesso de um celular, conecte o outro nele e tente de novo.";
const GAME_OPEN: &str = "O Terraria está aberto neste celular. Salve, feche o jogo e tente de novo. Nada foi substituído.";
const DROPPED: &str = "A conexão caiu no meio da cópia. Nada foi substituído neste celular.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Ready,
    Reading,
    Searching,
    Copying,
    Done,
    Same,
    Conflict,
    DeletedThere,
    Failed,
    GameOpen,
    Blocked,
    Interrupted,
    Unreachable,
    NoAccess,
    ReadFailed,
    Empty,
    NoGames,
    LongNames,
}

impl Scene {
    pub const ALL: [(Self, &str); 18] = [
        (Self::Ready, "Pronto para copiar"),
        (Self::Reading, "Lendo os saves"),
        (Self::Searching, "Procurando o outro celular"),
        (Self::Copying, "Copiando"),
        (Self::Done, "Cópia pronta"),
        (Self::Same, "Tudo igual"),
        (Self::Conflict, "Escolher versão"),
        (Self::DeletedThere, "Apagado no outro celular"),
        (Self::Failed, "Cópia com problema"),
        (Self::GameOpen, "Jogo aberto"),
        (Self::Blocked, "Saves de fora"),
        (Self::Interrupted, "Restauração interrompida"),
        (Self::Unreachable, "Outro celular não achado"),
        (Self::NoAccess, "Sem acesso aos saves"),
        (Self::ReadFailed, "Leitura falhou"),
        (Self::Empty, "Nenhum save"),
        (Self::NoGames, "Nenhum jogo instalado"),
        (Self::LongNames, "Nomes longos"),
    ];
}

pub fn reading(scene: Scene, now: u64) -> Reading {
    let mut reading = Reading {
        status: Some(status()),
        snapshot: Some(snapshot(now)),
        failure: None,
        outlook: None,
    };
    let every_save = |change: &dyn Fn(&mut GameSaves), reading: &mut Reading| {
        for game in reading.snapshot.iter_mut().flat_map(|s| &mut s.games) {
            change(game);
        }
    };
    match scene {
        Scene::Reading => reading.snapshot = None,
        Scene::ReadFailed => {
            reading.failure = Some(Failure::Read("O celular não respondeu a tempo.".into()));
        }
        Scene::NoAccess => {
            if let Some(status) = &mut reading.status {
                status.access.connected = false;
                status.wireless_debugging = Some(false);
            }
        }
        Scene::Empty | Scene::NoGames => {
            every_save(&|game| game.saves.clear(), &mut reading);
            if let (Scene::NoGames, Some(status)) = (scene, &mut reading.status) {
                status.games.clear();
            }
        }
        Scene::Interrupted => every_save(
            &|game| {
                if game.game == Game::Stardew {
                    game.interrupted = true;
                    game.interrupted_saves = vec!["cambuca".into()];
                }
            },
            &mut reading,
        ),
        Scene::LongNames => every_save(
            &|game| {
                if let Some(save) = game.saves.first_mut() {
                    save.name = match game.game {
                        Game::Stardew => {
                            "Fazenda do Vale Encantado das Mangueiras Centenárias".into()
                        }
                        Game::Terraria => "M".repeat(36),
                    };
                }
            },
            &mut reading,
        ),
        _ => {}
    }
    let has_peer = !matches!(
        scene,
        Scene::Reading | Scene::ReadFailed | Scene::NoAccess | Scene::Empty | Scene::NoGames
    );
    if has_peer {
        let saves = reading.snapshot.iter().flat_map(|s| &s.games);
        let saves: Vec<Save> = saves.flat_map(|game| game.saves.clone()).collect();
        reading.outlook = Some(outlook(scene, &saves));
    }
    reading
}

fn status() -> Status {
    let icon = |game| match game {
        Game::Stardew => FIELD,
        Game::Terraria => LAYERS,
    };
    Status {
        access: Access {
            paired: true,
            connected: true,
        },
        developer_options: true,
        wireless_debugging: Some(true),
        on_wifi: true,
        games: Game::ALL
            .map(|game| InstalledGame {
                game,
                icon: Some(icon(game).url.to_string()),
            })
            .into(),
    }
}

fn snapshot(now: u64) -> Snapshot {
    let save = |game, kind, id: &str, name: &str, age, details| Save {
        id: id.into(),
        game,
        kind,
        name: name.into(),
        saved_at: now - age,
        size: 3_400_000,
        details: Some(details),
        warning: None,
    };
    let character = |hours| Details::Character {
        difficulty: Some(Difficulty::Classic),
        played_ms: hours * HOUR + 5 * MINUTE,
    };
    let world = |mode, times_saved, width, height| Details::World {
        seed: "never on screen".into(),
        width,
        height,
        mode: Some(mode),
        times_saved,
    };
    let farm = Details::Farm {
        farmer: "Téo".into(),
        season: Season::Fall,
        day: 14,
        year: 2,
        gold: 48_210,
        played_ms: 31 * HOUR + 20 * MINUTE,
    };
    let recent = 20 * MINUTE;
    let (hero, land) = (SaveKind::Character, SaveKind::World);
    let (small, large) = (
        world(WorldMode::Classic, 57, 4200, 1200),
        world(WorldMode::Expert, 214, 6400, 1800),
    );
    let of = |game, saves| GameSaves {
        game,
        folder: FolderState::Read,
        interrupted: false,
        interrupted_saves: Vec::new(),
        saves,
    };
    use Game::{Stardew, Terraria};
    Snapshot {
        taken_at: now,
        games: vec![
            of(
                Stardew,
                vec![save(
                    Stardew,
                    SaveKind::Farm,
                    "cambuca",
                    "Fazenda Cambucá",
                    recent,
                    farm,
                )],
            ),
            of(
                Terraria,
                vec![
                    save(Terraria, hero, "ravena", "Ravena", recent, character(42)),
                    save(Terraria, hero, "pipoca", "Pipoca", 5 * DAY, character(6)),
                    save(Terraria, land, "vale", "Vale Torto", recent, large),
                    save(Terraria, land, "brejo", "Brejo Fundo", 40 * DAY, small),
                ],
            ),
        ],
    }
}

fn older(save: &Save, age: u64) -> Save {
    let mut save = save.clone();
    save.saved_at -= age;
    save.size -= 100_000;
    match &mut save.details {
        Some(Details::Farm {
            day,
            gold,
            played_ms,
            ..
        }) => {
            *day -= 3;
            *gold -= 6_235;
            *played_ms -= HOUR + 15 * MINUTE;
        }
        Some(Details::Character { played_ms, .. }) => *played_ms -= HOUR + 35 * MINUTE,
        Some(Details::World { times_saved, .. }) => *times_saved -= 6,
        None => {}
    }
    save
}

fn plan(scene: Scene, saves: &[Save]) -> Plan {
    let comparisons = saves.iter().map(|save| {
        let mut comparison = Comparison {
            save_id: save.id.clone(),
            here: Some(save.clone()),
            there: Some(save.clone()),
            verdict: Verdict::Same,
        };
        if scene == Scene::Same {
            return comparison;
        }
        match save.id.as_str() {
            "cambuca" | "ravena" => {
                comparison.there = Some(older(save, DAY));
                comparison.verdict = Verdict::Go(Direction::Send);
            }
            "vale" => {
                comparison.here = Some(older(save, 4 * DAY));
                comparison.verdict = Verdict::Go(Direction::Receive);
            }
            _ => {}
        }
        match (scene, save.id.as_str()) {
            (Scene::Conflict | Scene::LongNames, "cambuca") => {
                comparison.verdict = Verdict::Ask(Conflict::BothChanged);
            }
            (Scene::DeletedThere, "ravena") => {
                comparison.there = None;
                comparison.verdict = Verdict::Ask(Conflict::DeletedThere);
            }
            (Scene::Blocked, "cambuca") => {
                comparison.there = None;
                comparison.verdict = Verdict::Blocked(Obstacle::NoFolderThere);
            }
            (Scene::Blocked, "ravena") => {
                comparison.verdict = Verdict::Blocked(Obstacle::UnreadableHere);
                if let Some(save) = &mut comparison.here {
                    save.warning = Some(Warning::Unreadable);
                }
            }
            (Scene::Blocked, "vale") => {
                comparison.verdict = Verdict::Blocked(Obstacle::UnreadableThere);
            }
            _ => {}
        }
        comparison
    });
    Plan {
        id: "plan".into(),
        peer: Peer {
            id: "moto".into(),
            name: "Moto da sala".into(),
        },
        comparisons: comparisons.collect(),
        unread_there: Vec::new(),
    }
}

fn outlook(scene: Scene, saves: &[Save]) -> Outlook {
    let plan = plan(scene, saves);
    let mut outlook = Outlook {
        peer: plan.peer.name.clone(),
        phase: Phase::Planned(plan.clone()),
        ..Outlook::default()
    };
    let queue = outlook.queue();
    let finished = |failure: &dyn Fn(&str) -> Option<&'static str>, open_here| Phase::Finished {
        plan: plan.clone(),
        queue: queue.clone(),
        report: Report {
            copied: queue
                .iter()
                .map(|(id, direction)| Copied {
                    save_id: id.clone(),
                    direction: *direction,
                    failure: failure(id).map(Into::into),
                    replaced: None,
                })
                .collect(),
            others_same: true,
            open_here,
        },
    };
    match scene {
        Scene::Searching => outlook.phase = Phase::Searching,
        Scene::Unreachable => {
            outlook.phase = Phase::NotCompared {
                reason: UNREACHABLE.into(),
                reached: false,
            };
        }
        Scene::Copying => {
            outlook.copying = Copying {
                passed: vec!["cambuca".into()],
                current: Some(CopyStep {
                    save_id: "ravena".into(),
                    name: "Ravena".into(),
                    direction: Direction::Send,
                    done: 2_040_000,
                    total: 3_400_000,
                }),
                ..Copying::default()
            };
            outlook.phase = Phase::Syncing { plan, queue };
        }
        Scene::Done => outlook.phase = finished(&|_| None, None),
        Scene::Failed => {
            outlook.phase = finished(&|id| (id == "vale").then_some(DROPPED), None);
        }
        Scene::GameOpen => {
            let fails = |id: &str| (id != "cambuca").then_some(GAME_OPEN);
            outlook.phase = finished(&fails, Some(Game::Terraria));
        }
        _ => {}
    }
    outlook
}

/// What the widgets and the tile show.
pub fn glance(now: u64) -> Glance {
    let games = Game::ALL.map(|game| GlanceGame {
        game,
        name: game.name().into(),
        package: game.package().into(),
        saves: snapshot(now)
            .games
            .iter()
            .flat_map(|game| &game.saves)
            .filter(|save| save.game == game)
            .map(|save| GlanceSave {
                id: save.id.clone(),
                name: save.name.clone(),
                kind: save.kind,
                side: GlanceSide::Here,
                here: save.details.as_ref().and_then(|d| text::progress(d, None)),
                there: None,
            })
            .collect(),
    });
    Glance {
        tone: GlanceTone::Action,
        title: "3 saves para sincronizar".into(),
        action: Some("Sincronizar".into()),
        short: "3 para copiar".into(),
        seen_at: now,
        ..Glance::default()
    }
    .with_list(GlanceList::new(
        Some("Outro celular".into()),
        Some(now),
        games.into(),
    ))
}
