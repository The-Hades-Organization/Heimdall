//! The tile, the widget and the notifications: what they say and what they ask for.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use heimdall_types::{CopyGlance, Glance, GlanceList, Outcome, Shortcuts, WidgetKind};
use serde::Deserialize;
use serde_json::json;
use tokio::time::{Instant, timeout};

use crate::copies::{self, Outside};
use crate::{Engine, Event, Host, sentences};

type Result<T> = std::result::Result<T, String>;

/// An answer lost by Android must not keep the connection open for good.
const PROMPT_LIMIT: Duration = Duration::from_secs(120);

/// A press that Kotlin already gave away and the interface has not taken yet.
#[derive(Default)]
pub struct Press(Mutex<Option<Instant>>);

/// Later than this, the person opened the app for something else.
const PRESS_LIFE: Duration = Duration::from_secs(60);

impl Press {
    fn keep(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }

    fn take(&self) -> bool {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        kept.is_some_and(|at| at.elapsed() < PRESS_LIFE)
    }
}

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

struct Android<H: Host>(Arc<Engine<H>>);

impl<H: Host> Android<H> {
    async fn call(&self, command: &str, payload: serde_json::Value) {
        if let Err(error) = self.0.host.call::<()>(command, payload).await {
            eprintln!("shortcuts: {command}: {error:?}");
        }
    }
}

impl<H: Host> Outside for Android<H> {
    async fn show(&self, copy: CopyGlance, reached: Vec<String>) {
        let (shown, kept) = self.0.last_list.during_copy(&reached);
        let payload = json!({ "copy": copy, "shown": shown, "kept": kept, "reached": reached });
        self.call("showCopy", payload).await;
    }

    async fn end(&self, result: Option<Glance>, outcomes: Vec<Outcome>) {
        let list = self.0.last_list.settle(&outcomes);
        let result = result.map(|result| result.with_list(list));
        self.call("endCopy", json!({ "glance": result })).await;
    }
}

pub async fn follow_the_copies<H: Host>(engine: Arc<Engine<H>>) {
    copies::follow(engine.connection.copies(), Android(engine.clone())).await;
}

/// Asked beside the copy, which waits for no answer. The prompt takes the app off the
/// screen, and that is not leaving it.
pub fn ask_for_notifications<H: Host>(engine: &Arc<Engine<H>>) {
    let runtime = engine.host.runtime();
    let engine = engine.clone();
    runtime.spawn(async move {
        let _cover = engine.connection.presence().cover();
        let android = Android(engine.clone());
        let asked = android.call("allowNotifications", json!({}));
        if timeout(PROMPT_LIMIT, asked).await.is_err() {
            eprintln!("shortcuts: no answer about the notifications");
        }
    });
}

#[derive(Deserialize)]
struct Tile {
    added: bool,
}

#[derive(Deserialize)]
struct Widget {
    asked: bool,
}

#[derive(Deserialize)]
struct Shortcut {
    pressed: bool,
}

impl<H: Host> Engine<H> {
    pub async fn show_glance(&self, glance: Glance) -> Result<()> {
        let payload = json!({ "glance": glance });
        self.host.call("showGlance", payload).await
    }

    pub fn keep_list(&self, list: GlanceList) {
        self.last_list.keep(list);
    }

    pub async fn shortcuts(&self) -> Result<Shortcuts> {
        self.host.call("shortcuts", ()).await
    }

    pub async fn add_tile(&self) -> Result<bool> {
        let tile: Tile = self.host.call("addTile", ()).await?;
        Ok(tile.added)
    }

    pub async fn add_widget(&self, kind: WidgetKind) -> Result<bool> {
        let widget: Widget = self.host.call("addWidget", json!({ "kind": kind })).await?;
        Ok(widget.asked)
    }

    async fn take_from_android(&self) -> Result<bool> {
        let shortcut: Shortcut = self.host.call("takeShortcut", ()).await?;
        Ok(shortcut.pressed)
    }

    pub async fn take_shortcut(&self) -> Result<bool> {
        if self.press.take() {
            return Ok(true);
        }
        self.take_from_android().await
    }
}

/// The press always brings the app back to the screen, so this is when to look for it.
pub fn on_resumed<H: Host>(engine: &Arc<Engine<H>>) {
    let runtime = engine.host.runtime();
    let engine = engine.clone();
    runtime.spawn(async move {
        match engine.take_from_android().await {
            Ok(false) => {}
            Ok(true) => {
                // Kept for an interface that is not listening yet.
                engine.press.keep();
                engine.host.tell(Event::Shortcut);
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
