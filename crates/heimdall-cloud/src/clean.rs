//! Takes old versions away. It is the only thing that deletes from the shelf, and only what
//! this phone sent. Whatever leaves a doubt stays: a version too many costs some room, and
//! one too few could cost a save.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use heimdall_types::games::kind_of;
use heimdall_types::{Details, Save, SaveKind};

use crate::format::{Kind, Manifest, Name};
use crate::mailbox::{Mailbox, Needed, Result};
use crate::shelf::{Entry, Shelf};

/// Of each save from each phone.
pub const KEPT: usize = 3;
/// By the clock of the shelf, since this phone first saw it without a version.
const ORPHAN_AGE_MS: u64 = 24 * 60 * 60 * 1000;
/// In one go. The rest is for the next one.
const MAX_DELETED: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub versions: usize,
    /// Contents that no version speaks of.
    pub orphans: usize,
}

/// A version that is whole, with its two files.
pub struct Whole {
    pub entry: Entry,
    pub content: Entry,
    pub manifest: Manifest,
}

impl Mailbox {
    /// To be called after a send that ended well, with the saves that were sent. Anything
    /// that fails ends it there, and what is left waits for the next time.
    ///
    /// A version goes in this order: first its manifest, so that nobody sees it anymore,
    /// and then its content. A cut between them leaves an orphan.
    pub async fn clean(&self, shelf: &Arc<dyn Shelf>, sent: &[String]) -> Result<Cleaned> {
        let _turn = self.take_turn().await;
        let mut cleaned = Cleaned::default();
        // Another one, made after the send: it has to show what was just sent.
        let entries = shelf.list().await?;
        let mut unread = 0;
        let found = self.pair(shelf, &entries, &mut unread).await?;
        let is_strange = |e: &Entry| Name::is_ours(&e.name) && Name::parse(&e.name).is_none();
        if unread > 0 || entries.iter().any(is_strange) {
            return Ok(cleaned);
        }
        let me = &self.phone().id;
        let needed = self.needed()?;
        let mut old = Vec::new();
        for save_id in sent {
            if let Some(last) = needed.versions.get(save_id) {
                old.extend(outdated(&found, me, save_id, last));
            }
        }
        old.truncate(MAX_DELETED);
        for version in old {
            shelf.delete(&version.entry.id).await?;
            cleaned.versions += 1;
            shelf.delete(&version.content.id).await?;
        }
        for orphan in self.orphans(&entries, &needed)? {
            shelf.delete(&orphan.id).await?;
            cleaned.orphans += 1;
        }
        Ok(cleaned)
    }

    /// Contents of this phone that no version speaks of. The shelf may be late to show a
    /// version, even one whose content is old because its send was cut for days. So none
    /// goes that the notes know of, none while the list lacks the last version of any save,
    /// and none the first time it is seen: it has to be without a version for a day.
    fn orphans<'a>(&self, entries: &'a [Entry], needed: &Needed) -> Result<Vec<&'a Entry>> {
        let is_listed = |id: &String| entries.iter().any(|entry| entry.id == *id);
        if !needed.versions.values().all(is_listed) {
            return Ok(Vec::new());
        }
        let me = &self.phone().id;
        let named = || {
            entries
                .iter()
                .filter_map(|e| Some((e, Name::parse(&e.name)?)))
        };
        let told: HashSet<_> = named()
            .filter(|(_, name)| name.kind == Kind::Version)
            .map(|(_, name)| (name.phone, name.tag))
            .collect();
        let mine = named().filter(|(_, name)| name.phone == *me);
        let now = mine.map(|(entry, _)| entry.created_ms).max().unwrap_or(0);
        let is_lost = |(entry, name): &(&Entry, Name)| {
            name.kind == Kind::Content
                && name.phone == *me
                && !needed.contents.contains(&entry.id)
                && !told.contains(&(name.phone.clone(), name.tag.clone()))
        };
        let mut lost: Vec<_> = named().filter(is_lost).map(|(entry, _)| entry).collect();
        let since = self.note_lost(&lost, now)?;
        lost.retain(|entry| {
            let since = since.get(&entry.id).copied().unwrap_or(now);
            now.saturating_sub(since.max(entry.created_ms)) > ORPHAN_AGE_MS
        });
        lost.truncate(MAX_DELETED);
        Ok(lost)
    }
}

/// The versions of `save_id` that the phone `me` sent and nobody needs anymore, the oldest
/// first, so that those left can still be followed step by step. `last` is the id of the
/// last one it sent.
fn outdated<'a>(found: &'a [Whole], me: &str, save_id: &str, last: &str) -> Vec<&'a Whole> {
    let of_save = found
        .iter()
        .filter(|version| version.manifest.save.id == save_id);
    let (mut mine, others): (Vec<_>, Vec<_>) =
        of_save.partition(|version| version.manifest.phone.id == me);
    mine.sort_by_key(|version| std::cmp::Reverse(version.manifest.number));
    let Some((kept, old)) = mine.split_at_checked(KEPT) else {
        return Vec::new();
    };
    // A late list, or one with something that this phone does not remember.
    if kept[0].entry.id != last {
        return Vec::new();
    }
    // Only what the shelf itself says that is there as it was sent.
    let is_sure = |version: &&Whole| {
        let digest = version.content.sha256.as_ref();
        version.entry.sha256.is_some() && digest == Some(&version.manifest.digest)
    };
    if !kept.iter().all(is_sure) {
        return Vec::new();
    }
    let newest = &kept[0].manifest;
    let mut last_of_others: BTreeMap<&str, &Manifest> = BTreeMap::new();
    for version in others {
        let manifest = &version.manifest;
        let last = last_of_others.entry(&manifest.phone.id).or_insert(manifest);
        if manifest.number > last.number {
            *last = manifest;
        }
    }
    let of_save: Vec<_> = found
        .iter()
        .map(|version| &version.manifest)
        .filter(|manifest| manifest.save.id == save_id)
        .collect();
    let is_outdated = |version: &&Whole| {
        let old = &version.manifest;
        let is_older = kept.iter().all(|kept| {
            kept.manifest.number > old.number && kept.entry.created_ms >= version.entry.created_ms
        });
        // Also not while it is a question to somebody, who may want to look at it.
        let is_a_question = last_of_others.values().any(|theirs| {
            theirs.fingerprint != old.fingerprint
                && !theirs.ancestors.contains(&old.fingerprint)
                && !old.ancestors.contains(&theirs.fingerprint)
        });
        is_older && grew_into(&of_save, old, newest) && !is_a_question
    };
    old.iter().rev().copied().filter(is_outdated).collect()
}

/// Whether `newest` is what `old` became by playing. What it came after is not enough: a
/// save made again with the same name, or a file that got damaged, also came after the good
/// one. So every step between them has to be on the shelf and show that it went on.
///
/// Of a game that Heimdall does not read there are no details, and nothing ever shows it:
/// all of its versions stay. A few files too many are better than guessing.
fn grew_into(of_save: &[&Manifest], old: &Manifest, newest: &Manifest) -> bool {
    let mut steps = newest.ancestors.iter();
    let Some(position) = steps.position(|step| *step == old.fingerprint) else {
        return false;
    };
    let mut after = newest;
    // The newest first, down to `old`.
    for step in &newest.ancestors[..=position] {
        let mut same = of_save.iter().filter(|m| m.fingerprint == *step);
        let Some(before) = same.next() else {
            return false;
        };
        // Told in two ways, one of them is wrong.
        let is_agreed = same.all(|other| other.save.details == before.save.details);
        if !is_agreed || !went_on(&before.save, &after.save) {
            return false;
        }
        after = before;
    }
    went_on(&old.save, &newest.save)
}

/// Whether `new` surely is `old` with as much progress or more.
fn went_on(old: &Save, new: &Save) -> bool {
    // By the id, whatever the manifest says.
    let has_progress = kind_of(&old.id).is_some_and(SaveKind::has_progress);
    if !has_progress || old.warning.is_some() || new.warning.is_some() {
        return false;
    }
    let (Some(old), Some(new)) = (&old.details, &new.details) else {
        return false;
    };
    let is_the_same = match (old, new) {
        (Details::Farm { farmer: old, .. }, Details::Farm { farmer: new, .. }) => old == new,
        (
            Details::Character {
                difficulty: old, ..
            },
            Details::Character {
                difficulty: new, ..
            },
        ) => old == new,
        // Of these, going back says it all, another seed or another region included.
        (Details::World { .. }, Details::World { .. })
        | (Details::Region { .. }, Details::Region { .. }) => true,
        _ => false,
    };
    is_the_same && !new.went_back(old)
}
