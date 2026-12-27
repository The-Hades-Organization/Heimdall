//! What survives closing the app, as `storage.rs` of today's interface: the last read, the
//! last comparison and the groups that the person closed.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use heimdall_types::{Game, Snapshot};
use heimdall_view::record::{Record, snapshot_to_store};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const FOLDER: &str = "screen";
const SNAPSHOT: &str = "snapshot.json";
const RECORD: &str = "comparison.json";
const SENDING: &str = "sending.json";
const CLOSED: &str = "closed.json";

/// The games whose group is closed, in each of the two lists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Closed {
    pub saves: BTreeSet<Game>,
    pub backups: BTreeSet<Game>,
}

/// Without a folder the app still works, it just forgets, so a failure only goes to the log.
pub struct Store {
    folder: Option<PathBuf>,
}

impl Store {
    pub fn new(private_folder: Option<PathBuf>) -> Self {
        let folder = private_folder.map(|folder| folder.join(FOLDER));
        if let Some(folder) = &folder
            && let Err(error) = fs::create_dir_all(folder)
        {
            heimdall_core::log(&format!("store: {error}"));
        }
        Self { folder }
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        self.read(SNAPSHOT)
    }

    pub fn keep_snapshot(&self, snapshot: &Snapshot) {
        self.write(SNAPSHOT, &snapshot_to_store(snapshot));
    }

    pub fn record(&self) -> Option<Record> {
        self.read(RECORD)
    }

    /// `None` forgets it.
    pub fn keep_record(&self, record: Option<&Record>) {
        self.write(RECORD, &record.map(Record::to_store));
    }

    pub fn closed(&self) -> Closed {
        self.read(CLOSED).unwrap_or_default()
    }

    pub fn keep_closed(&self, closed: &Closed) {
        self.write(CLOSED, closed);
    }

    /// Whether a send to Drive was under way when the process ended.
    pub fn was_sending(&self) -> bool {
        self.read(SENDING).unwrap_or(false)
    }

    pub fn keep_sending(&self, is_sending: bool) {
        self.write(SENDING, &is_sending);
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let text = fs::read(self.folder.as_ref()?.join(name)).ok()?;
        serde_json::from_slice(&text)
            .inspect_err(|error| heimdall_core::log(&format!("store: {name}: {error}")))
            .ok()
    }

    fn write(&self, name: &str, value: &impl Serialize) {
        let Some(folder) = &self.folder else { return };
        if let Err(error) = replace(folder, name, value) {
            heimdall_core::log(&format!("store: {name}: {error}"));
        }
    }
}

/// The process may end in the middle, and half a file must not take the place of a good one.
fn replace(folder: &Path, name: &str, value: &impl Serialize) -> std::io::Result<()> {
    let new = folder.join(format!("{name}.new"));
    fs::write(&new, serde_json::to_vec(value)?)?;
    fs::rename(new, folder.join(name))
}
