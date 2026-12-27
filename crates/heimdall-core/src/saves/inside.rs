//! The files in the folder of a save, by the description of the game.

use std::collections::BTreeMap;
use std::io;

use heimdall_types::games::{Inside, Limits, Saves, reach_into};

use super::folder::{EntryKind, Folder, Metadata};
use super::location::MAX_DEPTH;

/// Of names looked at, whether or not they count.
const MAX_ENTRIES: usize = 50_000;

/// Every file that counts, by its path. Fails rather than leave one out in silence, which
/// would make an incomplete copy.
pub fn files(own: &Folder, saves: &Saves) -> io::Result<BTreeMap<String, Metadata>> {
    match &saves.inside {
        Some(inside) => walk(own, saves, inside.include, |path| inside.takes(path)),
        None => Ok(BTreeMap::new()),
    }
}

/// As [`files`], of the ones that the game may fall back to.
pub fn fallbacks(own: &Folder, saves: &Saves) -> io::Result<BTreeMap<String, Metadata>> {
    match &saves.inside {
        Some(inside) if !inside.fallbacks.is_empty() => {
            walk(own, saves, inside.fallbacks, |path| {
                inside.is_fallback(path)
            })
        }
        _ => Ok(BTreeMap::new()),
    }
}

/// Whether an older copy is the only one left of its file.
pub fn has_lone_fallback(own: &Folder, saves: &Saves) -> io::Result<bool> {
    let fallbacks = fallbacks(own, saves)?;
    if fallbacks.is_empty() {
        return Ok(false);
    }
    let files = files(own, saves)?;
    Ok(fallbacks.keys().any(|copy| {
        let file = copy.rsplit_once('.').map(|(file, _)| file);
        file.is_none_or(|file| !files.contains_key(file))
    }))
}

fn walk(
    own: &Folder,
    saves: &Saves,
    patterns: &[&str],
    is_wanted: impl Fn(&[u8]) -> bool,
) -> io::Result<BTreeMap<String, Metadata>> {
    let mut walk = Walk {
        found: BTreeMap::new(),
        entries: 0,
        bytes: 0,
        limits: saves.limits,
        inside: saves.inside.as_ref(),
        patterns,
        is_wanted,
    };
    walk.folder(own, b"", MAX_DEPTH)?;
    Ok(walk.found)
}

struct Walk<'a, W> {
    found: BTreeMap<String, Metadata>,
    entries: usize,
    bytes: u64,
    limits: Limits,
    inside: Option<&'a Inside>,
    patterns: &'a [&'a str],
    is_wanted: W,
}

impl<W: Fn(&[u8]) -> bool> Walk<'_, W> {
    fn folder(&mut self, folder: &Folder, above: &[u8], depth: usize) -> io::Result<()> {
        let depth = depth
            .checked_sub(1)
            .ok_or_else(|| io::Error::other("too many nested folders"))?;
        for name in folder.names()? {
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                return Err(io::Error::other("too many files"));
            }
            let name = name?;
            // Hidden: never of the save.
            if name.starts_with(b".") {
                continue;
            }
            let path = [above, &name].concat();
            let is_wanted = (self.is_wanted)(&path);
            // Whatever else is there is not of the save, and its problems are not either.
            let has_wanted = reach_into(self.patterns, &path)
                && self
                    .inside
                    .is_none_or(|inside| !inside.leaves_out_folder(&path));
            if !is_wanted && !has_wanted {
                continue;
            }
            // `None` when it was deleted meanwhile, which whoever copies notices.
            let Some(metadata) = folder.metadata(&name)? else {
                continue;
            };
            match metadata.kind {
                EntryKind::Folder if has_wanted => {
                    let below = folder.subfolder(&name)?;
                    self.folder(&below, &[&path[..], b"/"].concat(), depth)?;
                }
                EntryKind::File if is_wanted => {
                    let path = String::from_utf8(path).map_err(io::Error::other)?;
                    self.bytes = self.bytes.saturating_add(metadata.size);
                    self.found.insert(path, metadata);
                    if self.found.len() > self.limits.files || self.bytes > self.limits.bytes {
                        return Err(io::Error::other("the save is over the limits"));
                    }
                }
                EntryKind::Folder | EntryKind::File => {}
                EntryKind::Other => return Err(io::Error::other("a link in the save")),
            }
        }
        Ok(())
    }
}

/// For all the files of a save, the main one too.
pub fn check<'a>(files: impl Iterator<Item = &'a Metadata>, limits: Limits) -> io::Result<()> {
    let (mut count, mut bytes) = (0, 0_u64);
    for metadata in files {
        count += 1;
        bytes = bytes.saturating_add(metadata.size);
    }
    if count > limits.files || bytes > limits.bytes {
        return Err(io::Error::other("the save is over the limits"));
    }
    Ok(())
}
