//! The files in the folder of a save, by the description of the game.

use std::collections::BTreeMap;
use std::io;

use heimdall_types::games::{Inside, Limits, Saves};

use super::folder::{EntryKind, Folder, Metadata};
use super::location::MAX_DEPTH;

/// Of names looked at, whether or not they count.
const MAX_ENTRIES: usize = 50_000;

/// Every file that counts, by its path. Fails rather than leave one out in silence, which
/// would make an incomplete copy.
pub fn files(own: &Folder, saves: &Saves) -> io::Result<BTreeMap<String, Metadata>> {
    let mut walk = Walk {
        found: BTreeMap::new(),
        entries: 0,
        bytes: 0,
        limits: saves.limits,
    };
    if let Some(inside) = &saves.inside {
        walk.folder(own, "", inside, MAX_DEPTH)?;
    }
    Ok(walk.found)
}

struct Walk {
    found: BTreeMap<String, Metadata>,
    entries: usize,
    bytes: u64,
    limits: Limits,
}

impl Walk {
    fn folder(
        &mut self,
        folder: &Folder,
        above: &str,
        inside: &Inside,
        depth: usize,
    ) -> io::Result<()> {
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
            let name = String::from_utf8(name).map_err(io::Error::other)?;
            let path = format!("{above}{name}");
            // `None` when it was deleted meanwhile, which whoever copies notices.
            let Some(metadata) = folder.metadata(name.as_bytes())? else {
                continue;
            };
            match metadata.kind {
                EntryKind::Folder if inside.leaves_out_folder(path.as_bytes()) => {}
                EntryKind::Folder => {
                    let below = folder.subfolder(name.as_bytes())?;
                    self.folder(&below, &format!("{path}/"), inside, depth)?;
                }
                _ if !inside.takes(path.as_bytes()) => {}
                EntryKind::File => {
                    self.bytes = self.bytes.saturating_add(metadata.size);
                    self.found.insert(path, metadata);
                    if self.found.len() > self.limits.files || self.bytes > self.limits.bytes {
                        return Err(io::Error::other("the save is over the limits"));
                    }
                }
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
