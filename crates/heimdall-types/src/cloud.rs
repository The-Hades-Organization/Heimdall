//! Saves left on the Drive of the person.

use serde::{Deserialize, Serialize};

use crate::{Game, Peer, Save};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloudState {
    /// This phone cannot sign in, for example without Google Play services.
    Unavailable,
    SignedOut,
    /// It was signed in, and only the person can go on.
    NeedsPerson,
    SignedIn,
}

/// What a version on Drive is to the one on this phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    /// The one in place.
    Same,
    /// It surely came after the one in place, or there is none and never was.
    News,
    /// This phone already went past it.
    Late,
    /// Only the person can tell.
    Question,
}

/// One version on Drive, of any phone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudVersion {
    /// Only for asking for it.
    pub id: String,
    /// Who sent it. The name can repeat; the id does not.
    pub phone: Peer,
    /// This phone sent it.
    pub is_mine: bool,
    /// The last one that `phone` sent of this save.
    pub is_latest: bool,
    pub save: Save,
    pub fingerprint: String,
    /// By the clock of Drive, in milliseconds since 1970.
    pub sent_at: u64,
    pub standing: Standing,
}

/// Sending by itself, with the app closed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudAuto {
    pub on: bool,
    /// Android did not let it turn on Wireless debugging, so nothing is being sent.
    pub refused: bool,
    /// Why the last versions did not go, for the person to read.
    pub failure: Option<String>,
}

/// Everything on Drive, with games in `Game::ALL` order and the newest first in each save.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CloudList {
    pub versions: Vec<CloudVersion>,
    /// Files that are damaged or of a newer Heimdall.
    pub unread: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudFailure {
    pub save_id: String,
    /// Ready for the person to read.
    pub reason: String,
}

/// What became of the saves that were to be sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CloudSent {
    /// Ids of the saves that are now on Drive.
    pub sent: Vec<String>,
    /// Those that already were, in this same version.
    pub already: Vec<String>,
    pub failures: Vec<CloudFailure>,
    /// Games with a folder that could not be read whole: some of their saves may be in none
    /// of the lists above.
    pub unread: Vec<Game>,
}
