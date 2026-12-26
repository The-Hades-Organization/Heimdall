//! What the tile, the widget and the notifications show, so that all of them say
//! the same as the panel of the app.

use serde::{Deserialize, Serialize};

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
}

/// Where Heimdall already is, outside the app. `None` when Android does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shortcuts {
    pub tile: Option<bool>,
    pub widget: Option<bool>,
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
            r#"{"tone":"action","title":"3 saves para enviar","support":null,"action":"Sincronizar","short":"3 para copiar","isQuestion":false,"seenAt":7}"#
        );
        let copy = CopyGlance {
            title: "Enviando Ravena".into(),
            position: Some("2 de 3".into()),
            sizes: vec![5, 9],
            done: 6,
        };
        assert_eq!(
            serde_json::to_string(&copy).unwrap(),
            r#"{"title":"Enviando Ravena","position":"2 de 3","sizes":[5,9],"done":6}"#
        );
    }
}
