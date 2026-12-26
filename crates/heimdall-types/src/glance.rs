//! What the tile, the widget and the notifications show, so that all of them say
//! the same as the panel of the app.

use serde::{Deserialize, Serialize};

use crate::{Direction, Game, SaveKind};

/// The answer of the panel to "is there something to do?".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlanceTone {
    /// Nothing to decide.
    #[default]
    Quiet,
    /// There are saves to copy.
    Action,
    /// The person has to solve something.
    Attention,
    Failure,
}

/// The panel at rest. A copy under way is shown as [`CopyGlance`] instead.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Glance {
    pub tone: GlanceTone,
    pub title: String,
    pub support: Option<String>,
    /// Label of the button, the same as on the panel.
    pub action: Option<String>,
    /// The title in one to three words, for the tile.
    pub short: String,
    /// A save waits for an answer, which also deserves a notification.
    pub is_question: bool,
    /// When this was true, in milliseconds since 1970. It gets old while the app is closed.
    pub seen_at: u64,
    /// Name of the other phone. `None` when there is no list to show.
    pub counterpart: Option<String>,
    /// When the phones were compared, in milliseconds since 1970: how old `games` is, while
    /// `seen_at` is about the title. `None` when they never were.
    pub compared_at: Option<u64>,
    /// What needs an action comes first, of the games and inside each one.
    pub games: Vec<GlanceGame>,
}

/// The part of a [`Glance`] about each save, which outlives many sentences.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GlanceList {
    pub counterpart: Option<String>,
    pub compared_at: Option<u64>,
    pub games: Vec<GlanceGame>,
}

/// What a copy did to a save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub save_id: String,
    /// `None` when it is not known how the save ended.
    pub arrived: Option<Direction>,
}

impl Glance {
    pub fn with_list(self, list: GlanceList) -> Self {
        Self {
            counterpart: list.counterpart,
            compared_at: list.compared_at,
            games: list.games,
            ..self
        }
    }
}

impl GlanceList {
    pub fn new(
        counterpart: Option<String>,
        compared_at: Option<u64>,
        games: Vec<GlanceGame>,
    ) -> Self {
        let mut list = Self {
            counterpart,
            compared_at,
            games,
        };
        list.arrange();
        list
    }

    /// Between equals, the order stays.
    fn arrange(&mut self) {
        self.games.retain(|game| !game.saves.is_empty());
        for game in &mut self.games {
            game.saves.sort_by_key(|save| save.side.urgency());
        }
        self.games
            .sort_by_key(|game| game.saves.first().map(|save| save.side.urgency()));
    }

    /// Takes in how a copy ended, until the phones are compared again.
    pub fn settle(&mut self, outcomes: &[Outcome]) {
        for save in self.games.iter_mut().flat_map(|game| &mut game.saves) {
            for outcome in outcomes.iter().filter(|o| o.save_id == save.id) {
                let Some(direction) = outcome.arrived else {
                    // Either phone may have another version by now.
                    save.side = GlanceSide::Unknown;
                    save.here = None;
                    save.there = None;
                    continue;
                };
                save.side = GlanceSide::Same;
                match direction {
                    Direction::Send => save.there.clone_from(&save.here),
                    Direction::Receive => save.here.clone_from(&save.there),
                }
            }
        }
        self.arrange();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlanceGame {
    pub game: Game,
    pub name: String,
    /// The Android package, for the icon.
    pub package: String,
    #[serde(default)]
    pub saves: Vec<GlanceSave>,
}

/// A save on both phones, as of the last comparison.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlanceSave {
    pub id: String,
    pub name: String,
    pub kind: SaveKind,
    #[serde(default)]
    pub side: GlanceSide,
    /// Progress on this phone, short and ready to read: "Dia 12", "18 h 42 min". `None`
    /// when the save is not here or its progress is not known.
    #[serde(default)]
    pub here: Option<String>,
    #[serde(default)]
    pub there: Option<String>,
}

/// The phone where a save is ahead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlanceSide {
    /// Never compared, or the comparison no longer holds.
    #[default]
    Unknown,
    Same,
    /// This phone: the save is to be sent.
    Here,
    There,
    /// Only the person can tell.
    Question,
}

impl GlanceSide {
    /// The lowest comes first.
    fn urgency(self) -> u8 {
        match self {
            Self::Question => 0,
            Self::Here | Self::There => 1,
            Self::Unknown => 2,
            Self::Same => 3,
        }
    }
}

/// A copy under way, on either phone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CopyGlance {
    /// "Enviando Ravena".
    pub title: String,
    /// "2 de 3"; `None` on the phone that did not start the sync, which cannot know.
    pub position: Option<String>,
    /// Bytes of each save, in order. Only the current one when the rest is unknown.
    pub sizes: Vec<u64>,
    /// Bytes copied, over all of them.
    pub done: u64,
    /// The save on the move.
    pub save_id: Option<String>,
}

/// The widgets of Heimdall. Each one has its own provider in Android.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetKind {
    Adaptive,
    Sync,
    Game,
    Games,
    Saves,
    Save,
}

/// Where Heimdall already is, outside the app. `None` when Android does not say.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shortcuts {
    pub tile: Option<bool>,
    /// Some widget, of any kind.
    pub widget: Option<bool>,
    /// The widgets on some home screen, each kind once.
    pub added: Vec<WidgetKind>,
}

/// Name of the Tauri event sent when the button of the tile, of the widget or of a
/// notification brings back an app that was already running.
pub const SHORTCUT_EVENT: &str = "shortcut";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_json_shapes_are_fixed() {
        let glance = Glance {
            tone: GlanceTone::Action,
            title: "3 saves para enviar".into(),
            action: Some("Sincronizar".into()),
            short: "3 para copiar".into(),
            seen_at: 7,
            ..Glance::default()
        };
        assert_eq!(
            serde_json::to_string(&glance).unwrap(),
            r#"{"tone":"action","title":"3 saves para enviar","support":null,"action":"Sincronizar","short":"3 para copiar","isQuestion":false,"seenAt":7,"counterpart":null,"comparedAt":null,"games":[]}"#
        );
        let copy = CopyGlance {
            title: "Enviando Ravena".into(),
            position: Some("2 de 3".into()),
            sizes: vec![5, 9],
            done: 6,
            save_id: Some("a".into()),
        };
        assert_eq!(
            serde_json::to_string(&copy).unwrap(),
            r#"{"title":"Enviando Ravena","position":"2 de 3","sizes":[5,9],"done":6,"saveId":"a"}"#
        );
        let game = GlanceGame {
            game: Game::Stardew,
            name: "Stardew Valley".into(),
            package: "p".into(),
            saves: vec![GlanceSave {
                id: "a".into(),
                name: "Cambucá".into(),
                kind: SaveKind::Farm,
                side: GlanceSide::Here,
                here: Some("Dia 12".into()),
                there: None,
            }],
        };
        assert_eq!(
            serde_json::to_string(&game).unwrap(),
            r#"{"game":"stardew","name":"Stardew Valley","package":"p","saves":[{"id":"a","name":"Cambucá","kind":"farm","side":"here","here":"Dia 12","there":null}]}"#
        );
        let shortcuts = Shortcuts {
            tile: None,
            widget: Some(true),
            added: vec![WidgetKind::Adaptive, WidgetKind::Save],
        };
        assert_eq!(
            serde_json::to_string(&shortcuts).unwrap(),
            r#"{"tile":null,"widget":true,"added":["adaptive","save"]}"#
        );
    }

    #[test]
    fn what_the_first_version_stored_is_still_read() {
        let glance: Glance = serde_json::from_str(
            r#"{"tone":"quiet","title":"Tudo igual","support":null,"action":null,"short":"Tudo igual","isQuestion":false,"seenAt":7}"#,
        )
        .unwrap();
        assert_eq!(glance.seen_at, 7);
        assert_eq!(glance.counterpart, None);
        assert!(glance.games.is_empty());
        let shortcuts: Shortcuts = serde_json::from_str(r#"{"tile":null,"widget":true}"#).unwrap();
        assert!(shortcuts.added.is_empty());
    }

    fn save(id: &str, side: GlanceSide) -> GlanceSave {
        GlanceSave {
            id: id.into(),
            name: id.into(),
            kind: SaveKind::World,
            side,
            here: Some("aqui".into()),
            there: Some("lá".into()),
        }
    }

    /// The name is what tells games apart here, as a third one would.
    fn game(name: &str, saves: Vec<GlanceSave>) -> GlanceGame {
        GlanceGame {
            game: Game::Terraria,
            name: name.into(),
            package: name.into(),
            saves,
        }
    }

    fn order(list: &GlanceList) -> Vec<(&str, Vec<&str>)> {
        list.games
            .iter()
            .map(|game| {
                let saves = game.saves.iter().map(|save| save.id.as_str()).collect();
                (game.name.as_str(), saves)
            })
            .collect()
    }

    #[test]
    fn what_needs_an_action_comes_first_with_any_number_of_games() {
        use GlanceSide::{Here, Question, Same, There, Unknown};
        let list = GlanceList::new(
            Some("Pixel 8".into()),
            Some(1),
            vec![
                game("calm", vec![save("a", Same), save("b", Same)]),
                game("empty", vec![]),
                game(
                    "copies",
                    vec![save("c", Same), save("d", Unknown), save("e", There)],
                ),
                game("asks", vec![save("f", Here), save("g", Question)]),
            ],
        );
        assert_eq!(
            order(&list),
            [
                ("asks", vec!["g", "f"]),
                ("copies", vec!["e", "d", "c"]),
                ("calm", vec!["a", "b"]),
            ]
        );
    }

    #[test]
    fn a_copy_changes_only_the_saves_that_it_moved() {
        let saves = ["sent", "received", "lost", "other"].map(|id| save(id, GlanceSide::Here));
        let mut list = GlanceList::new(None, None, vec![game("one", saves.to_vec())]);
        let outcome = |id: &str, arrived| Outcome {
            save_id: id.into(),
            arrived,
        };
        list.settle(&[
            outcome("sent", Some(Direction::Send)),
            outcome("received", Some(Direction::Receive)),
            outcome("lost", None),
        ]);
        let found: Vec<_> = list.games[0]
            .saves
            .iter()
            .map(|save| {
                let (here, there) = (save.here.as_deref(), save.there.as_deref());
                (save.id.as_str(), save.side, here, there)
            })
            .collect();
        assert_eq!(
            found,
            [
                ("other", GlanceSide::Here, Some("aqui"), Some("lá")),
                ("lost", GlanceSide::Unknown, None, None),
                ("sent", GlanceSide::Same, Some("aqui"), Some("aqui")),
                ("received", GlanceSide::Same, Some("lá"), Some("lá")),
            ]
        );
    }
}
