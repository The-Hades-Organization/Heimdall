//! Made-up second phone. Its scenes are the ones that start with `sync-`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use heimdall_types::{
    Choice, Comparison, Conflict, Copied, Details, Direction, Game, Invitation, LinkState,
    Obstacle, Peer, Plan, Report, Save, SaveKind, Season, Verdict, Warning,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use super::{DAY, FOREVER, HOUR, MINUTE, save, scene, sleep, snapshot};
use crate::app::App;
use crate::bridge::link::SyncFailure;
use crate::clock;

const UNREACHABLE: &str = "Não achei o outro celular (Moto da sala). Abra o Heimdall nele e confira se os dois estão no mesmo Wi-Fi. Se já estiverem, o roteador pode estar impedindo que um veja o outro: ligue o ponto de acesso de um celular, conecte o outro nele e tente de novo.";
const GAME_OPEN: &str = "O Terraria está aberto no Moto da sala. Salve, feche o jogo e tente de novo. Nada foi substituído.";
const DROPPED: &str = "A conexão caiu no meio da cópia. Nada foi substituído neste celular.";

type Handler = Rc<dyn Fn(LinkState)>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    static PAIRED: Cell<Option<bool>> = const { Cell::new(None) };
    static INVITATIONS: Cell<u32> = const { Cell::new(0) };
    static SYNCS: Cell<u32> = const { Cell::new(0) };
}

pub fn watch(handler: impl Fn(LinkState) + 'static) {
    HANDLER.set(Some(Rc::new(handler)));
}

fn emit(state: LinkState) {
    if let Some(handler) = HANDLER.with_borrow(Clone::clone) {
        handler(state);
    }
}

fn the_peer() -> Peer {
    Peer {
        id: "moto".into(),
        name: if scene().starts_with("sync-long") {
            "Motorola Edge do escritório da Maria Aparecida".into()
        } else {
            "Moto da sala".into()
        },
    }
}

fn is_paired() -> bool {
    let scene = scene();
    PAIRED.get().unwrap_or_else(|| {
        scene.starts_with("sync-")
            || scene.starts_with("shortcuts")
            || matches!(
                scene.as_str(),
                "menu" | "unpair" | "unpair-failure" | "pair-again" | "silent-paired"
            )
    })
}

pub async fn peer() -> Result<Option<Peer>, String> {
    sleep(20).await;
    if scene() == "peer-failure" {
        return Err("O Heimdall não conseguiu abrir o pareamento salvo.".into());
    }
    Ok(is_paired().then(the_peer))
}

pub async fn forget_peer() -> Result<(), String> {
    sleep(200).await;
    if scene() == "unpair-failure" {
        return Err("Não deu para apagar o pareamento. Tente de novo.".into());
    }
    PAIRED.set(Some(false));
    Ok(())
}

pub async fn invite() -> Result<Invitation, String> {
    let made = INVITATIONS.get();
    INVITATIONS.set(made + 1);
    match scene().as_str() {
        "pair-making" => sleep(FOREVER).await,
        "pair-failure" => {
            return Err("Este celular não está em uma rede Wi-Fi. Conecte e tente de novo.".into());
        }
        _ => sleep(100).await,
    }
    // Not a real code: only its shape matters here.
    let cells: String = (0..29 * 29)
        .filter(|i| (i * i + i * 7 + made * 13) % 11 < 5)
        .map(|i| format!("M{} {}h1v1h-1z", i % 29, i / 29))
        .collect();
    let valid = if scene() == "pair-renewed" {
        1_500
    } else {
        2 * MINUTE
    };
    Ok(Invitation {
        qr_svg: format!(
            "<svg viewBox=\"0 0 29 29\"><path fill=\"#fff\" d=\"M0 0h29v29H0z\"/><path d=\"{cells}\"/></svg>"
        ),
        expires_at: clock::now() + valid,
    })
}

pub async fn wait_for_peer() -> Result<Peer, String> {
    match scene().as_str() {
        "pair-done" => sleep(1_500).await,
        "pair-renewed" => {
            sleep(1_500).await;
            return Err("O código expirou.".into());
        }
        _ => sleep(FOREVER).await,
    }
    PAIRED.set(Some(true));
    Ok(the_peer())
}

pub async fn scan_invitation() -> Result<Option<Peer>, String> {
    match scene().as_str() {
        "pair-scan" => sleep(FOREVER).await,
        "pair-scan-failure" => {
            return Err("Este QR não é de um pareamento do Heimdall. Aponte para o código que o outro celular mostra.".into());
        }
        "pair-scan-given-up" => return Ok(None),
        _ => sleep(600).await,
    }
    PAIRED.set(Some(true));
    Ok(Some(the_peer()))
}

/// The save whose sheet the scene opens.
pub fn sheet_of(scene: &str) -> Option<&'static str> {
    Some(match scene {
        "sync-sheet-send" => "cambuca",
        "sync-went-back-world-sheet"
        | "sync-other-world-sheet"
        | "sync-sheet-receive"
        | "sync-sheet-blocked"
        | "sync-sheet-one-side"
        | "sync-unrecognized-sheet" => "vale",
        "sync-sheet-same" => "pipoca",
        "sync-conflict-sheet"
        | "sync-conflict-picked"
        | "sync-long-conflict-sheet"
        | "sync-never-sheet"
        | "sync-went-back-sheet"
        | "sync-went-back-picked"
        | "sync-hidden-difference" => "cambuca",
        "sync-deleted-there-sheet" | "sync-repeated-sheet" => "ravena",
        _ => return None,
    })
}

/// By then the scene has compared the saves.
const COMPARED: std::time::Duration = std::time::Duration::from_millis(1_200);

/// Taps what leads to the scenes that only exist after a sync.
pub fn stage(app: App, scene: &str) {
    match scene {
        "pair-scan" | "pair-scan-failure" | "pair-scan-given-up" => {
            app.open_pairing(false);
            click(".tabs button", 1);
        }
        name if name.starts_with("pair") => app.open_pairing(false),
        "sync-unreachable-help" => click(".panel .actions button", 1),
        "sync-conflict-picked" | "sync-went-back-picked" => {
            set_timeout(|| click(".side", 1), COMPARED);
        }
        "sync-serving" => serve(false),
        "sync-served" => serve(true),
        "sync-served-tapped" => {
            serve(true);
            super::shortcuts::tap_later();
        }
        "sync-copying"
        | "sync-copying-collapsed"
        | "sync-long-copying"
        | "sync-preparing"
        | "sync-stopped"
        | "sync-turn"
        | "sync-turn-stopped"
        | "sync-no-answer"
        | "sync-done"
        | "sync-partial"
        | "sync-failure"
        | "sync-failures"
        | "sync-missing"
        | "sync-received-sheet"
        | "sync-failed-sheet"
        | "sync-questions-left" => {
            click(
                ".panel .actions button",
                u32::from(scene == "sync-questions-left"),
            );
        }
        _ => {}
    }
    if let Some(id) = match scene {
        "sync-received-sheet" | "sync-failed-sheet" => Some("vale"),
        // Not on this phone, so there is nothing to open before the comparison.
        "sync-deleted-here-sheet" => Some("ravena"),
        _ => None,
    } {
        set_timeout(
            move || {
                app.open(crate::app::Layer::Sheet(crate::app::Sheet::Save(id.into())));
            },
            COMPARED,
        );
    }
}

/// One frame later, so that what the scene opened is already there.
pub fn click(selector: &'static str, index: u32) {
    set_timeout(
        move || {
            document()
                .query_selector_all(selector)
                .expect("valid selector")
                .get(index)
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
                .expect("the scene has this button")
                .click();
        },
        std::time::Duration::from_millis(100),
    );
}

fn serve(until_the_end: bool) {
    spawn_local(async move {
        for done in 1..=if until_the_end { 10 } else { 6 } {
            emit(step(false, "vale", "Vale Torto", Direction::Receive, done));
            sleep(50).await;
        }
        if until_the_end {
            emit(LinkState::Idle);
        }
    });
}

fn step(leads: bool, id: &str, name: &str, direction: Direction, tenths: u64) -> LinkState {
    LinkState::Copying {
        leads,
        save_id: id.into(),
        name: name.into(),
        direction,
        done: tenths * 680_000,
        total: 6_800_000,
    }
}

fn older(save: &Save, age: u64) -> Save {
    let mut save = save.clone();
    save.saved_at = clock::now() - age;
    save.size = save.size.saturating_sub(100_000);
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
        Some(Details::Region { .. }) | None => {}
    }
    save
}

pub async fn compare() -> Result<Plan, String> {
    emit(LinkState::Searching);
    let scene = scene();
    match scene.as_str() {
        "sync-searching" => sleep(FOREVER).await,
        "sync-unreachable" | "sync-unreachable-help" => {
            sleep(100).await;
            return Err(UNREACHABLE.into());
        }
        "sync-not-compared" => {
            emit(LinkState::Connected { peer: the_peer() });
            sleep(100).await;
            return Err(
                "O Moto da sala não alcançou os saves dele. Abra o Heimdall nele e siga o aviso."
                    .into(),
            );
        }
        _ => sleep(150).await,
    }
    emit(LinkState::Connected { peer: the_peer() });
    Ok(Plan {
        id: "plan".into(),
        peer: the_peer(),
        comparisons: comparisons(&scene),
        unread_there: if scene == "sync-unread" {
            vec![Game::Terraria]
        } else {
            vec![]
        },
    })
}

fn comparisons(scene: &str) -> Vec<Comparison> {
    let saves: Vec<Save> = snapshot().games.into_iter().flat_map(|g| g.saves).collect();
    let after_sync = SYNCS.get() > 0;
    let all_same = after_sync || matches!(scene, "sync-same" | "sync-sheet-same" | "sync-unread");
    let mut comparisons: Vec<Comparison> = saves
        .iter()
        .map(|save| {
            let compared = |here: Save, there: Save, verdict| Comparison {
                save_id: save.id.clone(),
                here: Some(here),
                there: Some(there),
                verdict,
            };
            match save.id.as_str() {
                "cambuca" | "ravena" if !all_same => {
                    compared(save.clone(), older(save, DAY), Verdict::Go(Direction::Send))
                }
                "vale" if !all_same => compared(
                    older(save, 4 * DAY),
                    save.clone(),
                    Verdict::Go(Direction::Receive),
                ),
                "extra-3" | "extra-8" => {
                    compared(save.clone(), older(save, DAY), Verdict::Go(Direction::Send))
                }
                _ => compared(save.clone(), save.clone(), Verdict::Same),
            }
        })
        .collect();
    let mut change = |id: &str, change: &dyn Fn(&mut Comparison)| {
        if let Some(comparison) = comparisons.iter_mut().find(|c| c.save_id == id) {
            change(comparison);
        }
    };
    // The version with less progress was written last, as a restored backup is.
    let went_back = |c: &mut Comparison| {
        c.verdict = Verdict::Ask(Conflict::WentBack);
        // Whichever side the scene made newer has the most progress.
        let newest = if c.save_id == "vale" {
            &c.there
        } else {
            &c.here
        };
        if let Some(newest) = newest.clone() {
            c.here = Some(older(&newest, 5 * MINUTE));
            c.there = Some(newest);
        }
    };
    let ask = |conflict| move |c: &mut Comparison| c.verdict = Verdict::Ask(conflict);
    match scene {
        "sync-conflict"
        | "sync-conflict-sheet"
        | "sync-conflict-picked"
        | "sync-conflict-collapsed"
        | "sync-shortcut-conflict"
        | "sync-long-conflict"
        | "sync-long-conflict-sheet"
        | "sync-questions-left" => {
            change("cambuca", &ask(Conflict::BothChanged));
        }
        "sync-conflicts" => {
            for id in ["cambuca", "ravena", "vale"] {
                change(id, &ask(Conflict::BothChanged));
            }
        }
        "sync-repeated" | "sync-repeated-sheet" => {
            change("ravena", &ask(Conflict::BothChanged));
        }
        "sync-went-back" | "sync-went-back-sheet" | "sync-went-back-picked" => {
            change("cambuca", &went_back);
        }
        "sync-went-back-world" | "sync-went-back-world-sheet" => change("vale", &went_back),
        "sync-other-world" | "sync-other-world-sheet" => change("vale", &|c| {
            went_back(c);
            if let Some(Details::World { seed, .. }) =
                c.here.as_mut().and_then(|save| save.details.as_mut())
            {
                seed.push_str(" of another world");
            }
        }),
        "sync-never" | "sync-never-sheet" => change("cambuca", &ask(Conflict::NeverSynced)),
        "sync-unrecognized" | "sync-unrecognized-sheet" => change("vale", &|c| {
            c.verdict = Verdict::Ask(Conflict::Unrecognized);
            if let Some(save) = &mut c.there {
                save.warning = Some(Warning::UnknownFormat);
                save.details = None;
            }
        }),
        "sync-hidden-difference" => change("cambuca", &|c| {
            c.verdict = Verdict::Ask(Conflict::BothChanged);
            c.there.clone_from(&c.here);
        }),
        "sync-deleted-there" | "sync-deleted-there-sheet" => change("ravena", &|c| {
            c.verdict = Verdict::Ask(Conflict::DeletedThere);
            c.there = None;
        }),
        "sync-sheet-one-side" => change("vale", &|c| {
            c.here = c.there.take();
            c.verdict = Verdict::Go(Direction::Send);
        }),
        "sync-blocked" | "sync-sheet-blocked" => {
            change("cambuca", &|c| {
                c.verdict = Verdict::Blocked(Obstacle::NoFolderThere);
                c.there = None;
            });
            change("ravena", &|c| {
                c.verdict = Verdict::Blocked(Obstacle::UnreadableHere);
            });
            change("vale", &|c| {
                c.verdict = Verdict::Blocked(Obstacle::UnreadableThere);
            });
        }
        _ => {}
    }
    if scene.starts_with("sync-deleted-here") {
        comparisons.push(Comparison {
            save_id: "ravena".into(),
            here: None,
            there: Some(save(
                Game::Terraria,
                SaveKind::Character,
                "ravena",
                "Ravena",
            )),
            verdict: Verdict::Ask(Conflict::DeletedHere),
        });
    }
    if scene.starts_with("sync-only-there") {
        comparisons.push(Comparison {
            save_id: "sitio".into(),
            here: None,
            there: Some(Save {
                details: Some(Details::Farm {
                    farmer: "Lia".into(),
                    season: Season::Spring,
                    day: 9,
                    year: 1,
                    gold: 2_310,
                    played_ms: 5 * HOUR,
                }),
                ..save(Game::Stardew, SaveKind::Farm, "sitio", "Sítio da Lia")
            }),
            verdict: Verdict::Go(Direction::Receive),
        });
    }
    comparisons
}

pub async fn sync(_plan_id: String, choices: Vec<Choice>) -> Result<Report, SyncFailure> {
    let scene = scene();
    let mut queue: Vec<(String, String, Direction)> = comparisons(&scene)
        .into_iter()
        .filter_map(|c| {
            let chosen = || choices.iter().find(|choice| choice.save_id == c.save_id);
            let direction = match c.verdict {
                Verdict::Go(direction) => direction,
                Verdict::Ask(_) => chosen()?.direction,
                Verdict::Same | Verdict::Blocked(_) => return None,
            };
            let name = c.here.or(c.there)?.name;
            Some((c.save_id, name, direction))
        })
        .collect();
    if scene == "sync-preparing" {
        sleep(FOREVER).await;
    }
    if scene.starts_with("sync-turn") {
        // The other person tapped first, about a save that is not in this queue.
        for tenths in 1..=6 {
            emit(step(false, "pipoca", "Pipoca", Direction::Receive, tenths));
            sleep(30).await;
        }
        if scene == "sync-turn" {
            sleep(FOREVER).await;
        }
        emit(LinkState::Searching);
        return Err(SyncFailure::Said("Não achei o Moto da sala.".into()));
    }
    for (n, (id, name, direction)) in queue.iter().enumerate() {
        for tenths in 1..=10 {
            emit(step(true, id, name, *direction, tenths));
            let paused = scene.contains("copying") && n == 1 && tenths == 6;
            sleep(if paused { FOREVER } else { 30 }).await;
        }
    }
    match scene.as_str() {
        "sync-stopped" => {
            return Err(SyncFailure::Said("Não achei o Moto da sala.".into()));
        }
        "sync-no-answer" => return Err(SyncFailure::Unknown),
        "sync-missing" => {
            queue.pop();
        }
        _ => {}
    }
    SYNCS.set(SYNCS.get() + 1);
    let failure = |id: &str| match scene.as_str() {
        "sync-partial" | "sync-failed-sheet" if id == "vale" => Some(DROPPED.to_owned()),
        "sync-failure" => Some(GAME_OPEN.to_owned()),
        "sync-failures" if id != "cambuca" => {
            Some(if id == "vale" { DROPPED } else { GAME_OPEN }.into())
        }
        _ => None,
    };
    let is_queued = |c: &Comparison| queue.iter().any(|(id, ..)| *id == c.save_id);
    Ok(Report {
        open_here: None,
        others_same: scene != "sync-unread"
            && comparisons(&scene)
                .iter()
                .all(|c| c.verdict == Verdict::Same || is_queued(c)),
        copied: queue
            .into_iter()
            .map(|(save_id, _, direction)| {
                let failure = failure(&save_id);
                Copied {
                    // The sample backup of the replaced version.
                    replaced: (failure.is_none() && direction == Direction::Receive)
                        .then(|| format!("{save_id}-{}", 4 * DAY + 2 * HOUR)),
                    save_id,
                    direction,
                    failure,
                }
            })
            .collect(),
    })
}
