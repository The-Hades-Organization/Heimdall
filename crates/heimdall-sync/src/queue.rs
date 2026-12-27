//! Which saves changed since the last look, and which of them still have to be left on the
//! other phone. On disk between runs, which may be hours and restarts apart.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use heimdall_types::{Game, Survey, Version};
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::store::Store;

/// For how long a save has to stay the same, with its game closed, to be a version.
pub const SETTLE: Duration = Duration::from_secs(60);
/// After the first failure to find the other phone, doubling from there. A bit less than
/// the hour between runs, which would otherwise skip one.
const FIRST_WAIT: Duration = Duration::from_secs(50 * 60);
const MAX_WAIT: Duration = Duration::from_secs(12 * 60 * 60);
/// About five days. Then only the next version, or a sync, tries again.
const MAX_TRIES: u32 = 13;

/// Times are in milliseconds since 1970, from a clock that the person may change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Queue {
    /// Whom it is for. Another pair starts over.
    peer: String,
    /// Games whose folder was read. The saves of the first time are the starting point
    /// and not news.
    looked: Vec<Game>,
    /// The last version of each save that settled. `None` for one that was already there
    /// and could not be read.
    settled: BTreeMap<String, Option<String>>,
    /// Versions that may still be changing.
    unsettled: BTreeMap<String, Sighting>,
    /// The newest version of each save, and never two.
    to_send: BTreeMap<String, String>,
    tries: u32,
    /// Not before this.
    due: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Sighting {
    fingerprint: String,
    since: u64,
}

fn millis(time: Duration) -> u64 {
    time.as_millis() as u64
}

impl Queue {
    pub const FILE: &str = "queue.json";

    /// A damaged one starts over: a version may go by a sync instead.
    pub fn open(folder: &Path, peer: &str) -> Result<Self> {
        let queue: Self = Store::open(folder.to_owned())?.read_or_default(Self::FILE)?;
        Ok(if queue.peer == peer {
            queue
        } else {
            Self {
                peer: peer.into(),
                ..Self::default()
            }
        })
    }

    /// What is there the first time is news too.
    pub fn from_nothing(mut self) -> Self {
        if self.looked.is_empty() && self.settled.is_empty() {
            self.looked = Game::ALL.to_vec();
        }
        self
    }

    pub fn save(&self, folder: &Path) -> Result<()> {
        Store::open(folder.to_owned())?.write(Self::FILE, self)
    }

    /// Takes note of what is on this phone at `now`. A new version that settled is to be
    /// sent if `is_news` says so. Returns whether some may settle soon.
    pub fn look(
        &mut self,
        now: u64,
        survey: &Survey,
        is_news: impl Fn(&str, &str) -> bool,
    ) -> bool {
        for version in &survey.catalog.versions {
            let id = &version.save.id;
            let is_first = !self.looked.contains(&version.save.game);
            if is_first || self.settled.get(id) == Some(&None) {
                self.settled.insert(id.clone(), version.fingerprint.clone());
                continue;
            }
            let Some(fingerprint) = &version.fingerprint else {
                continue;
            };
            if survey.busy.contains(&version.save.game) || self.is_settled(id, fingerprint) {
                // While the game is open, nothing says that the save is finished.
                self.unsettled.remove(id);
                continue;
            }
            let sighting = Sighting {
                fingerprint: fingerprint.clone(),
                since: now,
            };
            let seen = self
                .unsettled
                .entry(id.clone())
                .or_insert_with(|| sighting.clone());
            // Time only goes back when the clock is changed.
            if seen.fingerprint != *fingerprint || seen.since > now {
                *seen = sighting;
            } else if now - seen.since >= millis(SETTLE) {
                self.unsettled.remove(id);
                self.settled.insert(id.clone(), Some(fingerprint.clone()));
                self.to_send.remove(id);
                if is_news(id, fingerprint) {
                    self.to_send.insert(id.clone(), fingerprint.clone());
                    self.tries = 0;
                    self.due = now;
                }
            }
        }
        for game in Game::ALL {
            if !self.looked.contains(&game) && !survey.catalog.unread.contains(&game) {
                self.looked.push(game);
            }
        }
        self.forget_deleted(survey);
        !self.unsettled.is_empty()
    }

    /// Unless a folder could not be read: then nobody knows what is gone.
    fn forget_deleted(&mut self, survey: &Survey) {
        if !survey.catalog.unread.is_empty() {
            return;
        }
        let versions = &survey.catalog.versions;
        let is_there = |id: &String| versions.iter().any(|version| version.save.id == *id);
        self.settled.retain(|id, _| is_there(id));
        self.unsettled.retain(|id, _| is_there(id));
        self.to_send.retain(|id, _| is_there(id));
    }

    pub fn is_settled(&self, save_id: &str, fingerprint: &str) -> bool {
        let settled = self.settled.get(save_id);
        settled.is_some_and(|settled| settled.as_deref() == Some(fingerprint))
    }

    /// Whether it is time to look for the other phone.
    pub fn is_due(&self, now: u64) -> bool {
        // Further than any wait, it was written with the clock ahead.
        let is_waiting = now < self.due && self.due - now <= millis(MAX_WAIT);
        !self.to_send.is_empty() && !is_waiting
    }

    /// Those to send that are still in place. A save that changed again waits to settle.
    pub fn ready_to_go<'a>(&self, survey: &'a Survey) -> Vec<&'a Version> {
        let is_queued = |version: &&Version| {
            let queued = self.to_send.get(&version.save.id);
            queued.is_some() && queued == version.fingerprint.as_ref()
        };
        survey.catalog.versions.iter().filter(is_queued).collect()
    }

    /// It is on the other phone, or will never be.
    pub fn done(&mut self, save_id: &str) {
        self.to_send.remove(save_id);
    }

    /// The other phone was found.
    pub fn met(&mut self) {
        self.tries = 0;
        self.due = 0;
    }

    /// The other phone was not found, or the connection fell.
    pub fn missed(&mut self, now: u64) {
        self.tries += 1;
        if self.tries >= MAX_TRIES {
            self.stop_sending();
            return;
        }
        let wait = FIRST_WAIT.saturating_mul(1 << (self.tries - 1).min(8));
        self.due = now.saturating_add(millis(wait.min(MAX_WAIT)));
    }

    pub fn stop_sending(&mut self) {
        self.to_send.clear();
        self.met();
    }
}

#[cfg(test)]
mod tests {
    use heimdall_types::{Catalog, Save, SaveKind};

    use super::*;

    const MINUTE: u64 = 60_000;
    const WORLD: &str = "terraria/Worlds/earth.wld";

    fn survey(fingerprints: &[(&str, &str)], busy: &[Game]) -> Survey {
        let version = |(id, fingerprint): &(&str, &str)| Version {
            save: Save {
                id: (*id).into(),
                game: Game::Terraria,
                kind: SaveKind::World,
                name: (*id).into(),
                saved_at: 1,
                size: 1,
                details: None,
                warning: None,
            },
            fingerprint: Some((*fingerprint).into()),
        };
        Survey {
            catalog: Catalog {
                versions: fingerprints.iter().map(version).collect(),
                ..Catalog::default()
            },
            busy: busy.to_vec(),
        }
    }

    fn world(fingerprint: &str) -> Survey {
        survey(&[(WORLD, fingerprint)], &[])
    }

    fn queued(queue: &Queue) -> Vec<&str> {
        queue.to_send.values().map(String::as_str).collect()
    }

    fn started() -> Queue {
        let mut queue = Queue::default();
        assert!(!queue.look(0, &world("one"), |_, _| true));
        queue
    }

    /// With `print` settled and to be sent.
    fn with_news(print: &str) -> Queue {
        let mut queue = started();
        assert!(queue.look(MINUTE, &world(print), |_, _| true));
        assert!(!queue.look(2 * MINUTE, &world(print), |_, _| true));
        assert_eq!(queued(&queue), [print]);
        queue
    }

    #[test]
    fn what_was_already_there_is_not_news() {
        let queue = started();
        assert!(queue.is_settled(WORLD, "one"));
        assert!(!queue.is_due(MINUTE));
    }

    #[test]
    fn a_folder_not_read_the_first_time_has_no_news_later() {
        let mut queue = Queue::default();
        let mut unread = survey(&[], &[]);
        unread.catalog.unread = vec![Game::Terraria];
        queue.look(0, &unread, |_, _| true);
        for now in [MINUTE, 2 * MINUTE] {
            assert!(!queue.look(now, &world("one"), |_, _| true));
            assert!(queue.is_settled(WORLD, "one") && queued(&queue).is_empty());
        }
        // Nor a save that was there and could not be read.
        let mut queue = Queue::default();
        let mut damaged = world("one");
        damaged.catalog.versions[0].fingerprint = None;
        queue.look(0, &damaged, |_, _| true);
        for now in [MINUTE, 2 * MINUTE] {
            assert!(!queue.look(now, &world("one"), |_, _| true));
        }
        assert!(queued(&queue).is_empty());
        queue.look(3 * MINUTE, &world("two"), |_, _| true);
        queue.look(4 * MINUTE, &world("two"), |_, _| true);
        assert_eq!(queued(&queue), ["two"]);
    }

    #[test]
    fn a_save_settles_after_a_minute_the_same_with_the_game_closed() {
        let mut queue = started();
        assert!(queue.look(MINUTE, &world("two"), |_, _| true));
        assert!(queue.look(2 * MINUTE - 1, &world("two"), |_, _| true));
        assert!(!queue.is_settled(WORLD, "two"));
        // Still being written.
        assert!(queue.look(2 * MINUTE, &world("three"), |_, _| true));
        assert!(queue.look(3 * MINUTE - 1, &world("three"), |_, _| true));
        // The game opened again, and the minute starts over.
        let open = survey(&[(WORLD, "three")], &[Game::Terraria]);
        assert!(!queue.look(3 * MINUTE, &open, |_, _| true));
        assert!(queue.look(4 * MINUTE, &world("three"), |_, _| true));
        // The clock went back.
        assert!(queue.look(MINUTE, &world("three"), |_, _| true));
        assert!(queued(&queue).is_empty());
        assert!(!queue.look(2 * MINUTE, &world("three"), |_, _| true));
        assert_eq!(queued(&queue), ["three"]);
    }

    #[test]
    fn only_the_newest_version_waits_and_only_if_it_is_news() {
        let mut queue = with_news("two");
        queue.look(3 * MINUTE, &world("three"), |_, _| true);
        // The old one does not go while the new one may be changing.
        assert!(queue.ready_to_go(&world("three")).is_empty());
        queue.look(4 * MINUTE, &world("three"), |_, _| true);
        assert_eq!(queued(&queue), ["three"]);
        assert_eq!(queue.ready_to_go(&world("three")).len(), 1);
        // A sync put a version of the other phone in place.
        queue.look(5 * MINUTE, &world("theirs"), |_, _| false);
        queue.look(6 * MINUTE, &world("theirs"), |_, _| false);
        assert!(queued(&queue).is_empty());
    }

    #[test]
    fn a_deleted_save_is_forgotten_unless_its_folder_could_not_be_read() {
        let mut queue = with_news("two");
        let mut nothing = survey(&[], &[]);
        nothing.catalog.unread = vec![Game::Terraria];
        queue.look(3 * MINUTE, &nothing, |_, _| true);
        assert_eq!(queued(&queue), ["two"]);
        nothing.catalog.unread.clear();
        queue.look(3 * MINUTE, &nothing, |_, _| true);
        assert!(queued(&queue).is_empty());
    }

    #[test]
    fn the_waits_grow_up_to_a_limit_and_end() {
        let mut queue = with_news("two");
        let mut now = 2 * MINUTE;
        let mut before = 0;
        for _ in 1..MAX_TRIES {
            assert!(queue.is_due(now));
            queue.missed(now);
            assert!(!queue.is_due(queue.due - 1));
            let wait = queue.due - now;
            assert!(wait >= before && wait <= millis(MAX_WAIT));
            before = wait;
            now = queue.due;
        }
        assert_eq!(before, millis(MAX_WAIT));
        queue.missed(now);
        assert!(!queue.is_due(now * 2));
        // The next version has all its tries.
        queue.look(now, &world("three"), |_, _| true);
        queue.look(now + MINUTE, &world("three"), |_, _| true);
        assert!(queue.is_due(now + MINUTE));
        assert_eq!(queue.tries, 0);
    }

    #[test]
    fn a_clock_that_went_back_does_not_hold_the_queue() {
        let mut queue = with_news("two");
        queue.missed(1000 * millis(MAX_WAIT));
        assert!(queue.is_due(MINUTE));
    }

    #[test]
    fn it_survives_the_process_and_starts_over_with_another_pair() {
        let folder = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.tmp/heimdall-sync-tests")
            .join(format!("queue-{}", std::process::id()));
        let mut queue = Queue::open(&folder, "bia").unwrap();
        queue.look(0, &world("one"), |_, _| true);
        queue.look(MINUTE, &world("two"), |_, _| true);
        queue.save(&folder).unwrap();
        let mut queue = Queue::open(&folder, "bia").unwrap();
        queue.look(9 * MINUTE, &world("two"), |_, _| true);
        queue.missed(9 * MINUTE);
        queue.save(&folder).unwrap();
        assert_eq!(Queue::open(&folder, "bia").unwrap(), queue);
        assert_eq!(queued(&queue), ["two"]);
        let other = Queue::open(&folder, "caio").unwrap();
        assert!(other.looked.is_empty() && other.to_send.is_empty());

        std::fs::write(folder.join(Queue::FILE), "{").unwrap();
        assert!(Queue::open(&folder, "bia").unwrap().to_send.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
