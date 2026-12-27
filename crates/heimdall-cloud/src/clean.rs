//! Takes old versions away. It is the only thing that deletes from the shelf, and only what
//! this phone sent. Whatever leaves a doubt stays: a version too many costs some room, and
//! one too few could cost a save.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use crate::format::{Kind, Manifest, Name};
use crate::mailbox::{Mailbox, Result};
use crate::shelf::{Entry, Shelf};

/// Of each save from each phone.
pub const KEPT: usize = 3;
/// By the clock of the shelf. The version of a content may still be on its way before that.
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
        let mut old = Vec::new();
        for save_id in sent {
            if let Some(last) = self.last_sent(save_id)? {
                old.extend(outdated(&found, me, save_id, &last));
            }
        }
        old.truncate(MAX_DELETED);
        for version in old {
            shelf.delete(&version.entry.id).await?;
            cleaned.versions += 1;
            shelf.delete(&version.content.id).await?;
        }
        let on_its_way = self.on_its_way()?;
        let lost = orphans(&entries, me, on_its_way.as_deref());
        for orphan in lost.into_iter().take(MAX_DELETED) {
            shelf.delete(&orphan.id).await?;
            cleaned.orphans += 1;
        }
        Ok(cleaned)
    }
}

/// The versions of `save_id` that the phone `me` sent and nobody needs anymore. `last` is
/// the id of the last one it sent.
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
    let is_outdated = |version: &&Whole| {
        let old = &version.manifest;
        let is_older = kept.iter().all(|kept| {
            kept.manifest.number > old.number && kept.entry.created_ms >= version.entry.created_ms
        });
        let is_behind = newest.ancestors.contains(&old.fingerprint);
        // Also not while it is a question to somebody, who may want to look at it.
        let is_a_question = last_of_others.values().any(|theirs| {
            theirs.fingerprint != old.fingerprint
                && !theirs.ancestors.contains(&old.fingerprint)
                && !old.ancestors.contains(&theirs.fingerprint)
        });
        is_older && is_behind && !is_a_question
    };
    old.iter().copied().filter(is_outdated).collect()
}

/// `on_its_way` is the content of a send that was cut and goes on later.
fn orphans<'a>(entries: &'a [Entry], me: &str, on_its_way: Option<&str>) -> Vec<&'a Entry> {
    let named = || {
        entries
            .iter()
            .filter_map(|e| Some((e, Name::parse(&e.name)?)))
    };
    let told: HashSet<_> = named()
        .filter(|(_, name)| name.kind == Kind::Version)
        .map(|(_, name)| (name.phone, name.tag))
        .collect();
    let mine = named().filter(|(_, name)| name.phone == me);
    let now = mine.map(|(entry, _)| entry.created_ms).max();
    let latest = now.unwrap_or(0).saturating_sub(ORPHAN_AGE_MS);
    let is_orphan = |(entry, name): &(&Entry, Name)| {
        name.kind == Kind::Content
            && name.phone == me
            && entry.created_ms < latest
            && Some(entry.id.as_str()) != on_its_way
            && !told.contains(&(name.phone.clone(), name.tag.clone()))
    };
    named().filter(is_orphan).map(|(entry, _)| entry).collect()
}
