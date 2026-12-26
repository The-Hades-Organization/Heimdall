//! Made-up data to open each state in a browser with `?screen=`.
//! `?font=2` mimics Android's enlarged font.

mod shortcuts;
pub mod sync;

use std::cell::Cell;
use std::time::Duration;

use heimdall_types::{
    Action, Backup, Details, Difficulty, FolderState, Game, GameSaves, InstalledGame,
    RestoreFailure, Restored, SETUP_STEPS, Save, SaveKind, Season, ShizukuStatus, Snapshot, Status,
    Warning, WorldMode,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

pub use shortcuts::{add_shortcut, on_shortcut, shortcuts, show_glance, take_shortcut};

use crate::app::{App, Layer, Sheet};
use crate::{bridge, clock, storage};

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
const FOREVER: i32 = 600_000;
const READ_FAILURE: &str = "O Shizuku não respondeu a tempo.";
const FIELD: &str = include_str!("../samples/field.svg");
const LAYERS: &str = include_str!("../samples/layers.svg");

thread_local! {
    static STEP: Cell<Option<usize>> = const { Cell::new(None) };
    static READS: Cell<u32> = const { Cell::new(0) };
    static RESTORES: Cell<u32> = const { Cell::new(0) };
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
        "stopped-no-list" | "backups-stopped" => storage::save_ready(),
        name if matches!(name, "collapsed-warning" | "collapsed-interrupted")
            || name.ends_with("collapsed") =>
        {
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
        name if let Some(id) = sync::sheet_of(name) => sheet(Sheet::Save(id.into())),
        "stopped-help" => sheet(Sheet::HowToFix),
        "check-steps" => Some(Layer::Setup),
        "backups-target" => Some(Layer::Backups(Some("vale".into()))),
        name if name.starts_with("shortcuts") => sheet(Sheet::Shortcuts),
        // The tap has to bring the list back.
        "sync-shortcut-running" => Some(Layer::Backups(None)),
        "menu" | "menu-unpaired" => Some(Layer::Menu),
        "unpair" | "unpair-failure" => Some(Layer::Unpair),
        name if name.starts_with("backups") || name.starts_with("restore") => {
            Some(Layer::Backups(None))
        }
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
                "backups-reloading" | "backups-stale" => app.reload(true),
                name if name.starts_with("restore") => {
                    press_restore(!matches!(name, "restore" | "restore-warning"));
                }
                "unpair-failure" => sync::click(".choices button", 1),
                "shortcuts-asking" | "shortcuts-refused" | "shortcuts-by-hand" => {
                    sync::click(".shortcuts button", 0);
                }
                "shortcuts-widget-refused" => sync::click(".shortcuts button", 1),
                "sync-shortcut-running" => shortcuts::tap_later(),
                name if name.starts_with("sync-") || name.starts_with("pair") => {
                    sync::stage(app, name);
                }
                _ => {}
            }
        },
        Duration::from_millis(500),
    );
}

/// Taps the second backup and, if asked, confirms.
fn press_restore(confirm: bool) {
    let click = |selector, index| {
        document()
            .query_selector_all(selector)
            .expect("valid selector")
            .get(index)
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
            .expect("the scene has this button")
            .click();
    };
    spawn_local(async move {
        sleep(100).await;
        click(".kept button", 1);
        if confirm {
            sleep(100).await;
            click(".choices button", 1);
        }
    });
}

fn first_step() -> usize {
    match scene().as_str() {
        "first-use" | "setup-help" | "notice" => 0,
        "setup-progress" | "setup-wifi" | "setup-failure" => 2,
        "stopped" | "stopped-help" | "stopped-no-list" | "check-steps" | "backups-stopped" => 3,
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
    let reads = READS.get();
    READS.set(reads + 1);
    match scene().as_str() {
        "reading" => sleep(FOREVER).await,
        "reloading" if reads > 0 => sleep(FOREVER).await,
        "failure" | "failure-no-list" => return Err(READ_FAILURE.into()),
        _ => sleep(100).await,
    }
    Ok(snapshot())
}

pub async fn backups() -> Result<Vec<Backup>, String> {
    let reads = READS.get();
    match scene().as_str() {
        "backups-loading" => sleep(FOREVER).await,
        "backups-reloading" if reads > 1 => sleep(FOREVER).await,
        "backups-failure" | "backups-reloading" => return Err(READ_FAILURE.into()),
        "backups-stale" if reads > 1 => return Err(READ_FAILURE.into()),
        "backups-empty" => return Ok(Vec::new()),
        _ => sleep(100).await,
    }
    Ok(kept())
}

pub async fn restore(_id: String) -> Result<Restored, RestoreFailure> {
    match scene().as_str() {
        "restore-running" => sleep(FOREVER).await,
        "restore-game-open" => {
            return Err(RestoreFailure::Unchanged(
                "O Stardew Valley está aberto. Nada foi alterado. Feche o jogo, tire-o da lista de apps recentes e tente de novo.".into(),
            ));
        }
        "restore-no-answer" => {
            return Err(RestoreFailure::Unsure(
                "O Heimdall não conseguiu confirmar se a restauração terminou. Confira o save na lista antes de abrir o jogo.".into(),
            ));
        }
        _ => sleep(400).await,
    }
    RESTORES.set(RESTORES.get() + 1);
    Ok(Restored {
        replaced: (scene() != "restore-no-undo").then(|| format!("replaced-{}", RESTORES.get())),
    })
}

fn kept() -> Vec<Backup> {
    let saves: Vec<Save> = snapshot().games.into_iter().flat_map(|g| g.saves).collect();
    let copy = |save: &str, age, change: fn(&mut Save)| {
        let mut save = saves
            .iter()
            .find(|s| s.id == save)
            .cloned()
            .expect("the sample save exists");
        change(&mut save);
        Backup {
            id: format!("{}-{age}", save.id),
            created_at: clock::now() - age,
            save,
        }
    };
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
    let mut kept: Vec<Backup> = (1..=RESTORES.get())
        .rev()
        .map(|n| Backup {
            id: format!("replaced-{n}"),
            ..copy("cambuca", 0, |_| {})
        })
        .collect();
    kept.extend([
        copy("cambuca", DAY, |s| farm_day(s, 11, Season::Fall)),
        copy("cambuca", 2 * DAY, |s| farm_day(s, 8, Season::Fall)),
        copy("cambuca", 4 * DAY, |s| farm_day(s, 26, Season::Summer)),
        copy("ravena", 4 * DAY + HOUR, |_| {}),
        copy("vale", 4 * DAY + 2 * HOUR, |s| times(s, 208)),
        copy("vale", 6 * DAY, |s| times(s, 199)),
    ]);
    if scene() == "restore-warning" {
        kept[1].save.warning = Some(Warning::Incomplete);
    }
    if scene() == "backups-extremes" {
        kept[2].save.warning = Some(Warning::Incomplete);
        kept.push(Backup {
            id: "gone".into(),
            created_at: clock::now() - 400 * DAY,
            save: Save {
                id: "gone".into(),
                name: "Ravena".into(),
                details: None,
                warning: Some(Warning::UnknownFormat),
                ..save(Game::Terraria, SaveKind::World, "gone", "Ravena")
            },
        });
        for backup in &mut kept {
            if backup.save.id == "cambuca" {
                backup.save.size = 1_234_500_000;
            }
        }
    }
    kept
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
        "long-names" | "backups-extremes" | "restore-long-name" => {
            stardew[0].name = "Fazenda do Vale Encantado das Mangueiras Centenárias".into();
            terraria[0].name = "Mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm".into();
        }
        "sync-many" => {
            terraria.extend((1..=40).map(|n| {
                save(
                    Game::Terraria,
                    if n % 2 == 0 {
                        SaveKind::World
                    } else {
                        SaveKind::Character
                    },
                    &format!("extra-{n}"),
                    &format!("Extra {n}"),
                )
            }));
            terraria.sort_by_key(|save| save.kind == SaveKind::World);
        }
        name if name.starts_with("sync-repeated") => {
            terraria[2].name = "Ravena".into();
            terraria[1].name = "Ravena".into();
        }
        name if name.starts_with("sync-long") => {
            stardew[0].name = "Fazenda do Vale Encantado das Mangueiras Centenárias".into();
            terraria[0].name = "Mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm".into();
        }
        name if name.starts_with("sync-deleted-here") => {
            terraria.remove(0);
        }
        name if name.starts_with("sync-only-there") => stardew.clear(),
        _ => {}
    }
    let [stardew_folder, terraria_folder] = folders;
    Snapshot {
        taken_at: clock::now(),
        games: vec![
            GameSaves {
                game: Game::Stardew,
                folder: stardew_folder,
                interrupted: scene().ends_with("interrupted"),
                saves: stardew,
            },
            GameSaves {
                game: Game::Terraria,
                folder: terraria_folder,
                interrupted: false,
                saves: terraria,
            },
        ],
    }
}
