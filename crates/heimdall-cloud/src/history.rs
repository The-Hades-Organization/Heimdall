//! What each version of a save came after, as far as this phone knows. Neither phone can
//! tell what the other did meanwhile, so nothing here looks at a clock or counts rounds.
//!
//! Being wrong is only allowed in one direction: forgetting that a version came after
//! another makes the person choose, and saying so when it did not could cost a save.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Older ones are forgotten.
pub const MAX_KNOWN: usize = 500;

/// The fingerprint of no save.
const UNKNOWN: &str = "-";

pub type Histories = BTreeMap<String, History>;

/// Of one save on this phone, by fingerprints.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    /// In place when last seen. `None` if there was none.
    head: Option<String>,
    /// Everything that `head` surely came after, the newest first.
    ancestors: Vec<String>,
    /// Others that were in place here. The one there now may not have come after them.
    left: Vec<String>,
    /// An install under way, or one that nobody saw the end of.
    #[serde(default)]
    pending: Option<Pending>,
    /// In place at the last look, with the game open. It came after `head`, and may never
    /// be seen again.
    #[serde(default)]
    passing: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Pending {
    fingerprint: String,
    ancestors: Vec<String>,
    follows: bool,
}

/// What an offered version is to the one in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Same,
    /// It came after the one in place.
    After,
    /// The one in place came after it.
    Before,
    /// It was here, and the one in place did not come after it.
    Left,
    /// Nobody can tell.
    Apart,
    /// This phone does not have the save, and never did.
    New,
    /// This phone no longer has the save.
    Gone,
}

impl History {
    pub fn ancestors(&self) -> &[String] {
        &self.ancestors
    }

    /// The same as [`Self::observe`], with the game open: a version that another one takes
    /// the place of before the game closes is not told of as an ancestor, since nobody will
    /// ever have it. This only claims less, and what was seen is still known when it is back.
    pub fn observe_open(&mut self, now: Option<&str>) {
        let is_new = |now: &str| self.pending.is_none() && self.head.is_some() && !self.saw(now);
        match now {
            Some(now) if self.passing.as_deref() == Some(now) => {}
            Some(now) if is_new(now) => {
                put(&mut self.left, self.passing.replace(now.into()));
            }
            _ => self.observe(now),
        }
    }

    fn saw(&self, fingerprint: &str) -> bool {
        let old = self.ancestors.iter().chain(&self.left);
        old.chain(&self.head).any(|old| old == fingerprint)
    }

    /// What was passing counts as any other version from here on.
    fn stop(&mut self) {
        if let Some(passing) = self.passing.take() {
            self.observe(Some(&passing));
        }
    }

    /// `now` is what was found in place, `None` when there is surely no save.
    pub fn observe(&mut self, now: Option<&str>) {
        if self.passing.as_deref() == now {
            self.passing = None;
        } else if now.is_some_and(|now| !self.saw(now)) {
            put(&mut self.left, self.passing.take());
        } else {
            self.stop();
        }
        if now == self.head.as_deref() {
            return;
        }
        if let Some(pending) = self.pending.take() {
            if now == Some(pending.fingerprint.as_str()) {
                return self.settle(pending);
            }
            // It may have been in place for a while.
            if pending.fingerprint != UNKNOWN {
                put(&mut self.left, [pending.fingerprint]);
            }
            if !pending.follows {
                self.leave_all();
            }
        }
        let Some(now) = now else {
            return self.leave_all();
        };
        let was_here = self
            .ancestors
            .iter()
            .chain(&self.left)
            .any(|old| old == now);
        if was_here {
            // Restored: it did not come after anything that was here since.
            self.leave_all();
            self.left.retain(|old| old != now);
        } else if let Some(head) = self.head.take() {
            put(&mut self.ancestors, [head]);
        }
        self.head = Some(now.into());
    }

    /// Before an install. `ancestors` are those of the new version, and `follows` says that
    /// it also came after the one in place.
    pub fn expect(&mut self, fingerprint: &str, ancestors: &[String], follows: bool) {
        self.stop();
        self.pending = Some(Pending {
            fingerprint: fingerprint.into(),
            ancestors: ancestors.to_vec(),
            follows,
        });
        if self.head.as_deref() == Some(fingerprint) {
            self.pending = None;
        }
    }

    /// Before a backup may take the place of this save. Whatever is found next came after
    /// nothing, even if the person plays before anybody looks.
    pub fn doubt(&mut self) {
        self.stop();
        self.pending = Some(Pending {
            fingerprint: UNKNOWN.into(),
            ancestors: Vec::new(),
            follows: false,
        });
    }

    /// After it, and after looking at what is in place.
    pub fn trust(&mut self) {
        self.pending
            .take_if(|pending| pending.fingerprint == UNKNOWN);
    }

    fn settle(&mut self, pending: Pending) {
        let Pending {
            fingerprint,
            ancestors,
            follows,
        } = pending;
        if follows {
            if let Some(head) = self.head.take() {
                put(&mut self.ancestors, [head]);
            }
        } else {
            self.leave_all();
        }
        put(&mut self.ancestors, ancestors.into_iter().rev());
        self.ancestors.retain(|old| *old != fingerprint);
        let ancestors = &self.ancestors;
        self.left
            .retain(|old| *old != fingerprint && !ancestors.contains(old));
        self.head = Some(fingerprint);
    }

    fn leave_all(&mut self) {
        let old = std::mem::take(&mut self.ancestors);
        put(
            &mut self.left,
            old.into_iter().rev().chain(self.head.take()),
        );
    }

    /// Another phone has the same version, and knows what it came after.
    pub fn learn(&mut self, fingerprint: &str, ancestors: &[String]) {
        self.stop();
        if self.head.as_deref() == Some(fingerprint) && self.pending.is_none() {
            let head = self.head.clone();
            // What was put aside here on purpose stays so.
            let new = ancestors.iter().rev();
            let new = new.filter(|old| {
                Some(*old) != head.as_ref()
                    && !self.left.contains(old)
                    && !self.ancestors.contains(old)
            });
            let new: Vec<_> = new.cloned().collect();
            // They are older than what this phone saw itself.
            self.ancestors.extend(new.into_iter().rev());
            self.ancestors.truncate(MAX_KNOWN);
        }
    }

    /// Of the version `fingerprint`, which came after `ancestors`, to the one in place.
    pub fn relation(&self, fingerprint: &str, ancestors: &[String]) -> Relation {
        if self.passing.is_some() {
            let mut stopped = self.clone();
            stopped.stop();
            return stopped.relation(fingerprint, ancestors);
        }
        let Some(head) = &self.head else {
            return if self.left.is_empty() {
                Relation::New
            } else {
                Relation::Gone
            };
        };
        if head == fingerprint {
            return Relation::Same;
        }
        let is_after = ancestors.contains(head);
        let is_before = self.ancestors.iter().any(|old| old == fingerprint);
        match (is_after, is_before) {
            (true, true) => Relation::Apart,
            (false, true) => Relation::Before,
            _ if self.left.iter().any(|old| old == fingerprint) => Relation::Left,
            (true, false) => Relation::After,
            (false, false) => Relation::Apart,
        }
    }
}

/// Each in front of the ones before it.
fn put(list: &mut Vec<String>, new: impl IntoIterator<Item = String>) {
    for fingerprint in new {
        list.retain(|old| *old != fingerprint);
        list.insert(0, fingerprint);
    }
    list.truncate(MAX_KNOWN);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(list: &[&str]) -> Vec<String> {
        list.iter().map(|text| (*text).into()).collect()
    }

    fn after(steps: &[Option<&str>]) -> History {
        let mut history = History::default();
        for step in steps {
            history.observe(*step);
        }
        history
    }

    #[test]
    fn playing_comes_after_everything_before_it() {
        let history = after(&[Some("a"), Some("b"), Some("b"), Some("c")]);
        assert_eq!(history.ancestors, texts(&["b", "a"]));
        assert_eq!(history.relation("a", &[]), Relation::Before);
        assert_eq!(history.relation("c", &[]), Relation::Same);
        assert_eq!(history.relation("d", &texts(&["c"])), Relation::After);
        assert_eq!(history.relation("d", &texts(&["b"])), Relation::Apart);
        assert_eq!(History::default().relation("a", &[]), Relation::New);
    }

    #[test]
    fn a_restored_or_deleted_save_is_above_nothing() {
        let mut history = after(&[Some("a"), Some("b"), Some("a")]);
        assert_eq!(history.ancestors, texts(&[]));
        assert_eq!(history.relation("b", &texts(&["a"])), Relation::Left);
        history.observe(Some("c"));
        assert_eq!(history.ancestors, texts(&["a"]));
        assert_eq!(history.relation("b", &texts(&["a"])), Relation::Left);

        let mut history = after(&[Some("a"), None]);
        assert_eq!(history.relation("a", &[]), Relation::Gone);
        history.observe(Some("b"));
        assert_eq!(history.ancestors, texts(&[]));
        assert_eq!(history.relation("c", &texts(&["a"])), Relation::Apart);
    }

    #[test]
    fn a_version_chosen_over_another_is_not_above_it() {
        for follows in [true, false] {
            let mut history = after(&[Some("a"), Some("b")]);
            history.expect("x", &texts(&["w", "a"]), follows);
            // Not yet.
            history.observe(Some("b"));
            history.observe(Some("x"));
            let above = history.ancestors.contains(&"b".into());
            assert_eq!(above, follows);
            assert!(history.ancestors.contains(&"w".into()));
            let expected = if follows {
                Relation::Before
            } else {
                Relation::Left
            };
            assert_eq!(history.relation("b", &[]), expected);
        }
    }

    #[test]
    fn a_restore_is_above_nothing_even_if_nobody_saw_it() {
        let mut history = after(&[Some("a"), Some("b")]);
        history.doubt();
        // Of before anything known here, or played after the backup came back.
        history.observe(Some("c"));
        history.trust();
        assert_eq!(history.ancestors, texts(&[]));
        assert_eq!(history.relation("b", &[]), Relation::Left);
        // It failed, and nothing was replaced.
        history.doubt();
        history.observe(Some("c"));
        history.trust();
        history.observe(Some("d"));
        assert_eq!(history.ancestors, texts(&["c"]));
    }

    /// The app died, and the save changed before anybody looked.
    #[test]
    fn an_install_nobody_saw_the_end_of_claims_nothing_new() {
        let mut history = after(&[Some("a")]);
        history.expect("x", &texts(&["w"]), false);
        history.observe(Some("z"));
        assert_eq!(history.ancestors, texts(&[]));
        assert_eq!(history.relation("x", &[]), Relation::Left);
        assert_eq!(history.relation("a", &[]), Relation::Left);
    }

    #[test]
    fn what_passed_with_the_game_open_is_no_ancestor() {
        let mut history = after(&[Some("a")]);
        for now in ["b", "c", "d", "d"] {
            history.observe_open(Some(now));
        }
        // Still the one in place, whatever is offered meanwhile.
        assert_eq!(history.relation("e", &texts(&["a"])), Relation::Apart);
        assert_eq!(history.relation("d", &[]), Relation::Same);
        history.observe(Some("d"));
        assert_eq!(history.ancestors, texts(&["a"]));
        // One of them is back, so it came after nothing.
        history.observe(Some("b"));
        assert_eq!(history.ancestors, texts(&[]));
    }

    /// Beside a phone that looks in the same way with the game open and closed: whatever
    /// happens, no more is claimed, and nothing that was seen is forgotten.
    #[test]
    fn looking_with_the_game_open_never_claims_more() {
        let mut seed = 7_u64;
        let mut below = |limit: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 16) as usize % limit
        };
        let mut fewer = 0;
        for _ in 0..3000 {
            let mut plain = History::default();
            let mut open = History::default();
            let mut prints: Vec<String> = vec!["p0".into()];
            for step in 1..25 {
                let old = prints[below(prints.len())].clone();
                let past: Vec<_> = (0..below(4))
                    .map(|_| prints[below(prints.len())].clone())
                    .filter(|print| *print != old)
                    .collect();
                match below(14) {
                    0 => {
                        plain.observe(None);
                        open.observe_open(None);
                    }
                    1 | 2 => {
                        plain.observe(Some(&old));
                        open.observe_open(Some(&old));
                    }
                    3 => {
                        let follows = plain.relation(&old, &past) == Relation::After;
                        plain.expect(&old, &past, follows);
                        open.expect(&old, &past, follows);
                    }
                    4 => {
                        plain.doubt();
                        open.doubt();
                    }
                    5 => {
                        plain.trust();
                        open.trust();
                    }
                    6 => {
                        plain.learn(&old, &past);
                        open.learn(&old, &past);
                    }
                    look => {
                        let now = format!("p{step}");
                        plain.observe(Some(&now));
                        if look < 11 {
                            open.observe_open(Some(&now));
                        } else {
                            open.observe(Some(&now));
                        }
                        prints.push(now);
                    }
                }
                for print in &prints {
                    let seen = open.saw(print) || open.passing.as_ref() == Some(print);
                    assert_eq!(plain.saw(print), seen);
                    // Offered to this phone, from any past.
                    let (was, is) = (plain.relation(print, &past), open.relation(print, &past));
                    for claim in [Relation::Same, Relation::After, Relation::Before] {
                        assert!(is != claim || was == claim, "{was:?}, {is:?}");
                    }
                    for claim in [Relation::New, Relation::Gone] {
                        assert_eq!(was == claim, is == claim);
                    }
                }
                // And what it tells the others.
                let is_told = |print: &String| plain.ancestors.contains(print);
                assert!(open.ancestors.iter().all(is_told));
                fewer += plain.ancestors.len() - open.ancestors.len();
            }
        }
        assert!(fewer > 1000);
    }
}
