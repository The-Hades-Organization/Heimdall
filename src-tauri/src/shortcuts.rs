//! The tile, the widget and the notifications: what they say and what they ask for.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use heimdall_bridge::Bridge;
use heimdall_types::{CopyGlance, Glance, GlanceList, Outcome, Shortcuts, WidgetKind};
use serde::Deserialize;
use serde_json::json;
use tauri::{AppHandle, Manager, State, Wry};
use tokio::time::timeout;

use crate::connection::Connection;
use crate::copies::{self, Outside};
use crate::sentences;

type Result<T> = std::result::Result<T, String>;

/// An answer lost by Android must not keep the connection open for good.
const PROMPT_LIMIT: Duration = Duration::from_secs(120);

/// A press that Kotlin already gave away and the interface has not taken yet.
#[derive(Default)]
pub struct Press(AtomicBool);

/// The saves of the widgets, as the interface last knew them. The result of a copy may come
/// with the interface asleep, and it replaces everything that Android keeps.
#[derive(Default)]
pub struct LastList(Mutex<GlanceList>);

impl LastList {
    fn keep(&self, list: GlanceList) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = list;
    }

    /// What to draw while a copy goes on, and what to find if it is cut short: nobody knows
    /// how the saves in `reached` ended. The list here stays, for when the result comes.
    fn during_copy(&self, reached: &[String]) -> (Glance, Option<Glance>) {
        let list = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let shown = Glance::default().with_list(list.clone());
        // Until the first save goes, what Android had before still holds.
        if reached.is_empty() {
            return (shown, None);
        }
        let lost = |id: &String| Outcome {
            save_id: id.clone(),
            arrived: None,
        };
        let mut unsure = list.clone();
        unsure.settle(&reached.iter().map(lost).collect::<Vec<_>>());
        (shown, Some(sentences::unknown().with_list(unsure)))
    }

    fn settle(&self, outcomes: &[Outcome]) -> GlanceList {
        let mut list = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        list.settle(outcomes);
        list.clone()
    }
}

struct Android(AppHandle);

impl Android {
    async fn call(&self, command: &str, payload: serde_json::Value) {
        let bridge = self.0.state::<Bridge<Wry>>();
        if let Err(error) = bridge.call::<()>(command, payload).await {
            eprintln!("shortcuts: {command}: {error:?}");
        }
    }
}

impl Outside for Android {
    async fn show(&self, copy: CopyGlance, reached: Vec<String>) {
        let (shown, kept) = self.0.state::<LastList>().during_copy(&reached);
        let payload = json!({ "copy": copy, "shown": shown, "kept": kept, "reached": reached });
        self.call("showCopy", payload).await;
    }

    async fn end(&self, result: Option<Glance>, outcomes: Vec<Outcome>) {
        let list = self.0.state::<LastList>().settle(&outcomes);
        let result = result.map(|result| result.with_list(list));
        self.call("endCopy", json!({ "glance": result })).await;
    }
}

pub async fn follow_the_copies(app: AppHandle) {
    let connection = app.state::<Connection>();
    copies::follow(connection.copies(), Android(app.clone())).await;
}

/// Asked beside the copy, which waits for no answer. The prompt takes the app off the
/// screen, and that is not leaving it.
pub fn ask_for_notifications(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _cover = app.state::<Connection>().presence().cover();
        let android = Android(app.clone());
        let asked = android.call("allowNotifications", json!({}));
        if timeout(PROMPT_LIMIT, asked).await.is_err() {
            eprintln!("shortcuts: no answer about the notifications");
        }
    });
}

#[tauri::command]
pub async fn show_glance(bridge: State<'_, Bridge<Wry>>, glance: Glance) -> Result<()> {
    let payload = json!({ "glance": glance });
    Ok(bridge.call("showGlance", payload).await?)
}

#[tauri::command]
pub fn keep_list(last: State<'_, LastList>, list: GlanceList) {
    last.keep(list);
}

#[tauri::command]
pub async fn shortcuts(bridge: State<'_, Bridge<Wry>>) -> Result<Shortcuts> {
    Ok(bridge.call("shortcuts", ()).await?)
}

#[derive(Deserialize)]
struct Tile {
    added: bool,
}

#[tauri::command]
pub async fn add_tile(bridge: State<'_, Bridge<Wry>>) -> Result<bool> {
    let tile: Tile = bridge.call("addTile", ()).await?;
    Ok(tile.added)
}

#[derive(Deserialize)]
struct Widget {
    asked: bool,
}

#[tauri::command]
pub async fn add_widget(bridge: State<'_, Bridge<Wry>>, kind: WidgetKind) -> Result<bool> {
    let widget: Widget = bridge.call("addWidget", json!({ "kind": kind })).await?;
    Ok(widget.asked)
}

#[derive(Deserialize)]
struct Shortcut {
    pressed: bool,
}

async fn take_from_android(app: &AppHandle) -> Result<bool> {
    let shortcut: Shortcut = app.state::<Bridge<Wry>>().call("takeShortcut", ()).await?;
    Ok(shortcut.pressed)
}

#[tauri::command]
pub async fn take_shortcut(app: AppHandle, press: State<'_, Press>) -> Result<bool> {
    if press.0.swap(false, Ordering::SeqCst) {
        return Ok(true);
    }
    take_from_android(&app).await
}

/// The press always brings the app back to the screen, so this is when to look for it.
#[cfg(mobile)]
pub fn on_resumed(app: &AppHandle) {
    use heimdall_types::SHORTCUT_EVENT;
    use tauri::Emitter;

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match take_from_android(&app).await {
            Ok(false) => {}
            Ok(true) => {
                // Kept for an interface that is not listening yet.
                app.state::<Press>().0.store(true, Ordering::SeqCst);
                if let Err(error) = app.emit(SHORTCUT_EVENT, ()) {
                    eprintln!("shortcuts: the interface missed a press: {error}");
                }
            }
            Err(error) => eprintln!("shortcuts: {error}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use heimdall_types::{Direction, Game, GlanceGame, GlanceSave, GlanceSide, SaveKind};

    use super::*;

    fn two_to_send() -> LastList {
        let save = |id: &str| GlanceSave {
            id: id.into(),
            name: id.into(),
            kind: SaveKind::Farm,
            side: GlanceSide::Here,
            here: Some("Dia 14".into()),
            there: Some("Dia 12".into()),
        };
        let game = GlanceGame {
            game: Game::Stardew,
            name: "Stardew Valley".into(),
            package: "p".into(),
            saves: vec![save("a"), save("b")],
        };
        let last = LastList::default();
        last.keep(GlanceList::new(Some("Moto".into()), Some(7), vec![game]));
        last
    }

    fn side(glance: &Glance, id: &str) -> GlanceSide {
        let mut saves = glance.games.iter().flat_map(|game| &game.saves);
        saves.find(|save| save.id == id).unwrap().side
    }

    #[test]
    fn a_copy_shows_the_latest_list_from_the_start() {
        let (shown, kept) = two_to_send().during_copy(&[]);
        assert_eq!(shown.compared_at, Some(7));
        assert_eq!(side(&shown, "a"), GlanceSide::Here);
        assert_eq!(kept, None);
    }

    #[test]
    fn a_copy_cut_short_leaves_the_saves_it_got_to_as_unknown() {
        let last = two_to_send();
        let (shown, kept) = last.during_copy(&["a".into()]);
        assert_eq!(side(&shown, "a"), GlanceSide::Here);
        let kept = kept.unwrap();
        assert_eq!(kept.title, sentences::unknown().title);
        assert_eq!(side(&kept, "a"), GlanceSide::Unknown);
        assert_eq!(side(&kept, "b"), GlanceSide::Here);

        // The result still finds what the copy started from.
        let sent = Outcome {
            save_id: "a".into(),
            arrived: Some(Direction::Send),
        };
        let list = last.settle(&[sent]);
        let mut saves = list.games.iter().flat_map(|game| &game.saves);
        let save = saves.find(|save| save.id == "a").unwrap();
        assert_eq!(save.side, GlanceSide::Same);
        assert_eq!(save.there.as_deref(), Some("Dia 14"));
    }
}
