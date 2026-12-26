//! What both phones had in common the last time each save was synced.
//!
//! Each phone keeps its own copy, and either may miss the latest entry if the
//! connection fell. An entry is only written once both had that version, so the
//! one with the higher round is the truth, whichever phone has it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::store::Store;
use crate::view::{Found, View};

const FILE: &str = "synced.json";

pub type Records = BTreeMap<String, Record>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub fingerprint: String,
    /// Grows at each sync of this save.
    pub round: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Content {
    /// The phone these entries are about.
    peer: String,
    records: Records,
    /// Installs under way, which a dying app may not get to record.
    pending: Records,
}

pub struct Ledger {
    content: Content,
}

impl Ledger {
    /// A damaged file starts over: the person is asked more, and nothing is lost.
    pub fn open(store: &Store) -> Result<Self> {
        let content = store.read_or_default(FILE)?;
        Ok(Self { content })
    }

    pub fn records(&self, peer: &str) -> Records {
        if self.content.peer == peer {
            self.content.records.clone()
        } else {
            Records::new()
        }
    }

    /// Finds out from what is in place whether each install that was cut short
    /// had finished.
    pub fn settle(&mut self, store: &Store, peer: &str, view: &View) -> Result<()> {
        self.change(store, peer, |content| {
            let records = &mut content.records;
            content.pending.retain(|save_id, pending| {
                match view.look_up(save_id) {
                    Found::Unknown => return true,
                    Found::Exactly(now) if now == pending.fingerprint => {
                        advance(records, save_id, pending.clone());
                    }
                    // Not installed, or changed since: then only the person knows.
                    Found::Exactly(_) | Found::Nothing => {}
                }
                false
            });
        })
    }

    /// To be called before each install.
    pub fn expect(&mut self, store: &Store, peer: &str, installing: &Records) -> Result<()> {
        self.change(store, peer, |content| {
            content.pending.extend(installing.clone());
        })
    }

    /// Both phones now have these versions.
    pub fn record(&mut self, store: &Store, peer: &str, synced: &Records) -> Result<()> {
        self.change(store, peer, |content| {
            for (save_id, record) in synced {
                if content.pending.get(save_id) == Some(record) {
                    content.pending.remove(save_id);
                }
                advance(&mut content.records, save_id, record.clone());
            }
        })
    }

    /// For saves that no longer exist on either phone.
    pub fn drop(&mut self, store: &Store, peer: &str, gone: &BTreeSet<String>) -> Result<()> {
        self.change(store, peer, |content| {
            content.records.retain(|save_id, _| !gone.contains(save_id));
        })
    }

    fn change(
        &mut self,
        store: &Store,
        peer: &str,
        change: impl FnOnce(&mut Content),
    ) -> Result<()> {
        let mut content = if self.content.peer == peer {
            self.content.clone()
        } else {
            Content {
                peer: peer.into(),
                ..Content::default()
            }
        };
        change(&mut content);
        if content != self.content {
            store.write(FILE, &content)?;
            self.content = content;
        }
        Ok(())
    }
}

/// An older message must not undo a newer one.
fn advance(records: &mut Records, save_id: &str, record: Record) {
    let is_newer = records
        .get(save_id)
        .is_none_or(|known| record.round > known.round);
    if is_newer {
        records.insert(save_id.into(), record);
    }
}

/// The latest of what both phones say. A tie between different versions, which
/// only damaged files could cause, says nothing.
pub fn merge(mine: &Records, theirs: &Records) -> Records {
    let mut merged = mine.clone();
    for (save_id, record) in theirs {
        match merged.get(save_id) {
            Some(known) if known.round == record.round && known != record => {
                merged.remove(save_id);
            }
            _ => advance(&mut merged, save_id, record.clone()),
        }
    }
    merged
}

/// Above every round either phone knows.
pub fn next_round(mine: &Records, theirs: &Records, save_id: &str) -> u64 {
    let round = |records: &Records| records.get(save_id).map_or(0, |record| record.round);
    round(mine).max(round(theirs)).saturating_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(fingerprint: &str, round: u64) -> Record {
        Record {
            fingerprint: fingerprint.into(),
            round,
        }
    }

    fn records(entries: &[(&str, &str, u64)]) -> Records {
        entries
            .iter()
            .map(|(id, fingerprint, round)| ((*id).into(), record(fingerprint, *round)))
            .collect()
    }

    #[test]
    fn the_later_round_wins_whoever_has_it() {
        let mine = records(&[("a", "new", 5), ("b", "old", 1), ("c", "mine", 2)]);
        let theirs = records(&[("a", "old", 4), ("b", "new", 2), ("d", "theirs", 1)]);
        let merged = records(&[
            ("a", "new", 5),
            ("b", "new", 2),
            ("c", "mine", 2),
            ("d", "theirs", 1),
        ]);
        assert_eq!(merge(&mine, &theirs), merged);
        assert_eq!(merge(&theirs, &mine), merged);
        assert_eq!(next_round(&mine, &theirs, "a"), 6);
        assert_eq!(next_round(&mine, &theirs, "new"), 1);
    }

    #[test]
    fn a_contradiction_says_nothing() {
        let merged = merge(&records(&[("a", "x", 3)]), &records(&[("a", "y", 3)]));
        assert_eq!(merged, Records::new());
    }
}
