//! What survives closing the app: last snapshot, last comparison and collapsed groups.

use std::collections::BTreeSet;

use heimdall_types::{Details, Game, Snapshot};
use leptos::prelude::window;
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::JsValue;

use crate::record::Record;

const SNAPSHOT: &str = "heimdall-snapshot";
const RECORD: &str = "heimdall-comparison";
const COLLAPSED: &str = "heimdall-collapsed";
const COLLAPSED_BACKUPS: &str = "heimdall-collapsed-backups";

/// Without storage the app still works, it just forgets, so the failure goes to the console.
fn notify(what: &str, reason: &JsValue) {
    web_sys::console::warn_2(&format!("heimdall: {what}").into(), reason);
}

fn store() -> Option<web_sys::Storage> {
    window()
        .local_storage()
        .inspect_err(|e| notify("no storage", e))
        .ok()
        .flatten()
}

fn read<T: DeserializeOwned>(key: &str) -> Option<T> {
    let text = store()?.get_item(key).ok().flatten()?;
    let value = js_sys::JSON::parse(&text)
        .and_then(|v| serde_wasm_bindgen::from_value(v).map_err(JsValue::from));
    value
        .inspect_err(|e| notify("unreadable stored value", e))
        .ok()
}

fn write(key: &str, value: &impl Serialize) {
    let Some(store) = store() else { return };
    let done = value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(JsValue::from)
        .and_then(|v| js_sys::JSON::stringify(&v))
        .and_then(|text| store.set_item(key, &String::from(text)));
    if let Err(e) = done {
        notify("could not store value", &e);
    }
}

pub fn snapshot() -> Option<Snapshot> {
    read(SNAPSHOT)
}

pub fn save_snapshot(snapshot: &Snapshot) {
    let mut copy = snapshot.clone();
    for save in copy.games.iter_mut().flat_map(|j| &mut j.saves) {
        // The screen never shows the seed, so there is no need to keep it.
        if let Some(Details::World { seed, .. }) = &mut save.details {
            seed.clear();
        }
    }
    write(SNAPSHOT, &copy);
}

pub fn record() -> Option<Record> {
    read(RECORD)
}

/// `None` forgets it.
pub fn save_record(record: Option<&Record>) {
    if let Some(record) = record {
        write(RECORD, &record.to_store());
    } else if let Some(store) = store()
        && let Err(e) = store.remove_item(RECORD)
    {
        notify("could not forget the comparison", &e);
    }
}

/// The two lists of games that open and close, each with its own memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameList {
    Saves,
    Backups,
}

impl GameList {
    fn key(self) -> &'static str {
        match self {
            Self::Saves => COLLAPSED,
            Self::Backups => COLLAPSED_BACKUPS,
        }
    }
}

pub fn collapsed(list: GameList) -> BTreeSet<Game> {
    read(list.key()).unwrap_or_default()
}

pub fn save_collapsed(list: GameList, games: &BTreeSet<Game>) {
    write(list.key(), games);
}
