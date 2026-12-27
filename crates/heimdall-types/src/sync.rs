//! What two paired phones say about their saves, and what the person decides.

use serde::{Deserialize, Serialize};

use crate::{Game, Save};

/// A save together with what identifies its exact content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub save: Save,
    /// Equal on both phones only when every file of the save is equal. Dates do
    /// not count. `None` when some file could not be read.
    pub fingerprint: Option<String>,
}

/// Every save on one phone, ready to compare.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Catalog {
    pub versions: Vec<Version>,
    /// Games whose saves were all listed. In any other, a save that is not in
    /// `versions` may still exist, and nothing can be installed.
    pub complete: Vec<Game>,
    /// Games with a folder that is there but could not be read whole.
    pub unread: Vec<Game>,
    /// Never sent nor shown by themselves, but in the way of a version with the same id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub untouched: Vec<Version>,
}

/// A save copied out of the game's folder, waiting to be sent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Parcel {
    /// Name of its folder in the outbox.
    pub id: String,
    pub fingerprint: String,
    /// Bytes of all its files, for the progress.
    pub size: u64,
}

/// The saves as they are, for work with nobody waiting for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Survey {
    pub catalog: Catalog,
    /// Games to stay away from: open, maybe open, or with a restore left halfway.
    pub busy: Vec<Game>,
}

/// The other phone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    /// From its public key; the name can change or repeat.
    pub id: String,
    pub name: String,
}

/// What this phone shows for the other to scan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    /// A whole `<svg>` made by Heimdall, always black on white.
    pub qr_svg: String,
    /// Milliseconds since 1970.
    pub expires_at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    /// From this phone to the other.
    Send,
    /// From the other phone to this one.
    Receive,
}

/// Why Heimdall does not decide alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Conflict {
    /// Both changed since the last sync.
    BothChanged,
    /// They differ and were never synced, so there is no telling which is newer.
    NeverSynced,
    /// Only one changed, into something Heimdall cannot read, maybe damaged.
    Unrecognized,
    /// Only one changed, into a version with less progress: a restored backup, or
    /// another save with the same name.
    WentBack,
    /// Nothing tells how far each one went, as Heimdall does not read the files of this
    /// game.
    NoProgress,
    /// Synced before and no longer on this phone.
    DeletedHere,
    /// Synced before and no longer on the other phone.
    DeletedThere,
}

/// Why this save stays out of the sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Obstacle {
    /// It could not be read whole on this phone, or on the other.
    UnreadableHere,
    UnreadableThere,
    /// The destination has no saves folder: the game is missing or never opened.
    NoFolderHere,
    NoFolderThere,
    /// The Heimdall of the other phone does not know this game.
    OutdatedThere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Same,
    Go(Direction),
    /// Left as it is unless the person chooses a direction.
    Ask(Conflict),
    Blocked(Obstacle),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub save_id: String,
    /// `None` when that phone does not have the save. Never both.
    pub here: Option<Save>,
    pub there: Option<Save>,
    pub verdict: Verdict,
}

/// Both phones compared. Valid until the next one or the end of the connection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub peer: Peer,
    pub comparisons: Vec<Comparison>,
    /// Games that may have more saves on the other phone, which could not read them.
    #[serde(default)]
    pub unread_there: Vec<Game>,
}

/// A version that the other phone left on this one, for the person to decide.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Arrival {
    /// What arrived is `there`. The verdict is to receive it, a question, or why it
    /// cannot be used now.
    pub comparison: Comparison,
    /// Of what arrived.
    pub fingerprint: String,
    /// Of what this phone had when compared.
    pub expected: Option<String>,
    /// The phone that sent it through Drive. `None` when the paired one left it here.
    #[serde(default)]
    pub from: Option<Peer>,
}

/// Name of the Tauri event that says that there is a new [`Arrival`].
pub const ARRIVAL_EVENT: &str = "arrival";

/// The answer to one `Verdict::Ask`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub save_id: String,
    pub direction: Direction,
}

/// What became of one save that was to be copied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Copied {
    pub save_id: String,
    pub direction: Direction,
    /// Ready for the person to read. `None` when it was copied and checked.
    pub failure: Option<String>,
    /// Backup of the version replaced on this phone, which restoring undoes.
    /// `None` when sending or when there was nothing to replace.
    pub replaced: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Report {
    pub copied: Vec<Copied>,
    /// Right before copying, every save left out of the copy was equal on both phones.
    pub others_same: bool,
    /// A copy was refused because this game is open on this phone.
    pub open_here: Option<Game>,
}

/// Name of the Tauri event that carries [`LinkState`].
pub const LINK_EVENT: &str = "link";

/// What the connection with the other phone is doing, on both phones.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LinkState {
    /// Nothing asked, or Heimdall is in the background.
    #[default]
    Idle,
    Searching,
    Connected {
        peer: Peer,
    },
    /// Also shown on the phone that did not start the sync.
    Copying {
        /// This phone started the sync.
        leads: bool,
        save_id: String,
        name: String,
        direction: Direction,
        done: u64,
        total: u64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_json_shapes_are_fixed() {
        for (value, json) in [
            (Verdict::Same, r#""same""#),
            (Verdict::Go(Direction::Send), r#"{"go":"send"}"#),
            (
                Verdict::Ask(Conflict::BothChanged),
                r#"{"ask":"bothChanged"}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&value).unwrap(), json);
        }
        assert_eq!(
            serde_json::to_string(&LinkState::Searching).unwrap(),
            r#"{"state":"searching"}"#
        );
    }
}
