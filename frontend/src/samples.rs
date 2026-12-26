//! Made-up data to open each state in a browser with `?screen=`.
//! `?font=2` mimics Android's enlarged font.

use std::cell::Cell;
use std::time::Duration;

use heimdall_types::{
    Action, Details, Difficulty, FolderState, Game, GameSaves, InstalledGame, SETUP_STEPS, Save,
    SaveKind, Season, ShizukuStatus, Snapshot, Status, Warning, WorldMode,
};
use leptos::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::app::{App, Layer, Sheet};
use crate::{bridge, clock, storage};

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const FIELD: &str = include_str!("../samples/field.svg");
const LAYERS: &str = include_str!("../samples/layers.svg");

thread_local! {
    static STEP: Cell<Option<usize>> = const { Cell::new(None) };
    static READS: Cell<u32> = const { Cell::new(0) };
}

fn param(name: &str) -> Option<String> {
    let query = window().location().search().ok()?;
    query
        .trim_start_matches('?')
        .split('&')
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
        .map(str::to_owned)
}

fn scene() -> String {
    param("screen").unwrap_or_else(|| "ready".into())
}

async fn sleep(ms: i32) {
    let timer = js_sys::Promise::new(&mut |resolve, _| {
        window()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .expect("browsers have setTimeout");
    });
    JsFuture::from(timer)
        .await
        .expect("the timer never rejects");
}

/// Sets up what the app reads from storage when it opens.
pub fn prepare() {
    if let Ok(Some(store)) = window().local_storage() {
        store.clear().expect("storage is available");
    }
    if let (Some(font), Some(root)) = (
        param("font").and_then(|f| f.parse::<f64>().ok()),
        bridge::root(),
    ) {
        root.style()
            .set_property("font-size", &format!("{}px", 16.0 * font))
            .expect("valid size");
    }
    match scene().as_str() {
        "stopped" | "stopped-help" | "reloading" | "failure" | "no-status" | "check-steps" => {
            storage::save_ready();
            storage::save_snapshot(&Snapshot {
                taken_at: clock::now() - 26 * HOUR,
                ..snapshot()
            });
        }
        "stopped-no-list" => storage::save_ready(),
        "collapsed" | "collapsed-warning" => {
            storage::save_collapsed(&Game::ALL.into_iter().collect());
        }
        _ => {}
    }
}

/// Opens sheets and triggers changes after the first read.
pub fn stage(app: App) {
    let sheet = |sheet| Some(Layer::Sheet(sheet));
    let layer = match scene().as_str() {
        "details" => sheet(Sheet::Save("cambuca".into())),
        "details-character" => sheet(Sheet::Save("ravena".into())),
        "details-world" => sheet(Sheet::Save("vale".into())),
        "details-warning" => sheet(Sheet::Save("vale".into())),
        "details-unreadable" => sheet(Sheet::Save("cambuca".into())),
        "setup-help" => sheet(Sheet::HowTo),
        "stopped-help" => sheet(Sheet::HowToFix),
        "check-steps" => Some(Layer::Setup),
        _ => None,
    };
    set_timeout(
        move || {
            if let Some(layer) = layer {
                app.open(layer);
            }
            match scene().as_str() {
                "step-undone" | "setup-done" | "setup-failure" => app.reload(false),
                "reloading" => app.reload(true),
                "permission-refused" => app.perform(Action::RequestShizukuPermission),
                "notice" => app.perform(Action::InstallShizuku),
                _ => {}
            }
        },
        Duration::from_millis(500),
    );
}

fn first_step() -> usize {
    match scene().as_str() {
        "first-use" | "setup-help" | "notice" => 0,
        "setup-progress" | "setup-wifi" | "setup-failure" => 2,
        "stopped" | "stopped-help" | "stopped-no-list" | "check-steps" => 3,
        "step-undone" | "setup-done" | "setup-denied" | "permission-refused" => 4,
        _ => SETUP_STEPS,
    }
}

pub async fn status() -> Result<Status, String> {
    sleep(60).await;
    let scene = scene();
    if scene == "no-status" {
        return Err("Feche o Heimdall e abra de novo.".into());
    }
    let previous = STEP.get();
    if scene == "setup-failure" && previous.is_some() {
        return Err("Feche o Heimdall e abra de novo.".into());
    }
    let step = previous.unwrap_or_else(first_step);
    STEP.set(Some(match (scene.as_str(), previous) {
        ("step-undone", None) => 2,
        ("setup-done", None) => SETUP_STEPS,
        _ => step,
    }));
    let installed: &[Game] = match scene.as_str() {
        "not-installed" => &[Game::Stardew],
        "no-games" => &[],
        _ => &Game::ALL,
    };
    Ok(Status {
        shizuku: ShizukuStatus {
            installed: step > 0,
            running: step > 3,
            granted: step > 4,
            denied: scene == "setup-denied",
        },
        developer_options: step > 1,
        wireless_debugging: (scene != "setup-wifi").then_some(step > 2),
        games: installed
            .iter()
            .map(|&game| InstalledGame {
                game,
                icon: Some(icon(game)),
            })
            .collect(),
    })
}

fn icon(game: Game) -> String {
    let drawing = match game {
        Game::Stardew => FIELD,
        Game::Terraria => LAYERS,
    };
    let drawing = String::from(js_sys::encode_uri_component(drawing));
    format!("data:image/svg+xml,{drawing}")
}

pub async fn perform(action: Action) -> Result<(), String> {
    sleep(100).await;
    if scene() == "notice" {
        return Err("Não deu para abrir a Play Store.".into());
    }
    if scene() == "permission-refused" {
        return Ok(());
    }
    STEP.set(Some(match action {
        Action::InstallShizuku => 1,
        Action::OpenAboutPhone => 2,
        Action::OpenDeveloperOptions => 3,
        Action::OpenShizuku if storage::was_ready() => SETUP_STEPS,
        Action::OpenShizuku => 4,
        Action::RequestShizukuPermission => SETUP_STEPS,
    }));
    Ok(())
}

pub async fn read_saves() -> Result<Snapshot, String> {
    const FOREVER: i32 = 600_000;
    let reads = READS.get();
    READS.set(reads + 1);
    match scene().as_str() {
        "reading" => sleep(FOREVER).await,
        "reloading" if reads > 0 => sleep(FOREVER).await,
        "failure" | "failure-no-list" => return Err("O Shizuku não respondeu a tempo.".into()),
        _ => sleep(100).await,
    }
    Ok(snapshot())
}

fn save(game: Game, kind: SaveKind, id: &str, name: &str) -> Save {
    Save {
        id: id.into(),
        game,
        kind,
        name: name.into(),
        saved_at: clock::now() - 20 * MINUTE,
        size: 3_400_000,
        details: None,
        warning: None,
    }
}

fn unreadable(save: &mut Save) {
    save.details = None;
    save.saved_at = 0;
    save.size = 0;
    save.warning = Some(Warning::Unreadable);
}

fn snapshot() -> Snapshot {
    let mut stardew = vec![Save {
        details: Some(Details::Farm {
            farmer: "Téo".into(),
            season: Season::Fall,
            day: 14,
            year: 2,
            gold: 48_210,
            played_ms: 31 * HOUR + 20 * MINUTE,
        }),
        ..save(Game::Stardew, SaveKind::Farm, "cambuca", "Fazenda Cambucá")
    }];
    let character = |hours| {
        Some(Details::Character {
            difficulty: Some(Difficulty::Classic),
            played_ms: hours * HOUR + 5 * MINUTE,
        })
    };
    let world = |mode, times_saved, width, height| {
        Some(Details::World {
            seed: "never on screen".into(),
            width,
            height,
            mode: Some(mode),
            times_saved,
        })
    };
    let mut terraria = vec![
        Save {
            details: character(42),
            ..save(Game::Terraria, SaveKind::Character, "ravena", "Ravena")
        },
        Save {
            details: character(6),
            saved_at: clock::now() - 5 * 24 * HOUR,
            ..save(Game::Terraria, SaveKind::Character, "pipoca", "Pipoca")
        },
        Save {
            details: world(WorldMode::Expert, 214, 6400, 1800),
            ..save(Game::Terraria, SaveKind::World, "vale", "Vale Torto")
        },
        Save {
            details: world(WorldMode::Classic, 57, 4200, 1200),
            saved_at: clock::now() - 40 * 24 * HOUR,
            ..save(Game::Terraria, SaveKind::World, "brejo", "Brejo Fundo")
        },
    ];
    let mut folders = [FolderState::Read; 2];
    match scene().as_str() {
        "zero" | "no-games" => {
            stardew.clear();
            terraria.clear();
        }
        "one" | "not-installed" => terraria.clear(),
        "no-saves" => stardew.clear(),
        "no-folder" => {
            stardew.clear();
            folders[0] = FolderState::Missing;
        }
        "folder-failed" => {
            stardew.clear();
            folders[0] = FolderState::Failed;
        }
        "folder-partly-failed" => {
            terraria.truncate(2);
            folders[1] = FolderState::Failed;
        }
        "warnings" | "details-warning" | "details-unreadable" | "collapsed-warning" => {
            unreadable(&mut stardew[0]);
            terraria[0].warning = Some(Warning::UnknownFormat);
            terraria[0].details = None;
            // The core may keep the details of a save it does not fully trust.
            terraria[2].warning = Some(Warning::Incomplete);
        }
        "long-names" => {
            stardew[0].name = "Fazenda do Vale Encantado das Mangueiras Centenárias".into();
            terraria[0].name = "Mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm".into();
        }
        _ => {}
    }
    let [stardew_folder, terraria_folder] = folders;
    Snapshot {
        taken_at: clock::now(),
        games: vec![
            GameSaves {
                game: Game::Stardew,
                folder: stardew_folder,
                saves: stardew,
            },
            GameSaves {
                game: Game::Terraria,
                folder: terraria_folder,
                saves: terraria,
            },
        ],
    }
}
