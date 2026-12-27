//! Tells whether files copied out of the games' folders still make a whole save.

use std::fs::File;

use heimdall_types::{SaveKind, Warning};

use super::{Summary, character, region, stardew, world};

/// Fails only when a file is missing, cut short or unreadable: a format Heimdall
/// does not know may be just a newer version of the game.
pub fn check(kind: SaveKind, main: Option<File>, summary: Option<File>) -> Result<(), Warning> {
    let mut main = main.ok_or(Warning::Incomplete)?;
    match kind {
        SaveKind::Character => tolerate(character::read(&mut main)),
        SaveKind::World => tolerate(world::read(&mut main)),
        SaveKind::Region => tolerate(region::read(&mut main).map(|_| Summary::default())),
        // Nothing says more of a file that Heimdall does not read.
        SaveKind::Plain => match main.metadata() {
            Ok(metadata) if metadata.len() > 0 => Ok(()),
            Ok(_) => Err(Warning::Incomplete),
            Err(_) => Err(Warning::Unreadable),
        },
        SaveKind::Farm => {
            let mut summary = summary.ok_or(Warning::Incomplete)?;
            tolerate(stardew::read_summary(&mut summary))?;
            if stardew::main_is_whole(&mut main)? {
                Ok(())
            } else {
                Err(Warning::Incomplete)
            }
        }
    }
}

/// No file of a region is ever empty, and a city that is would be lost in silence.
pub fn allows_sizes(kind: SaveKind, mut sizes: impl Iterator<Item = u64>) -> bool {
    kind != SaveKind::Region || sizes.all(|size| size > 0)
}

fn tolerate(read: Result<Summary, Warning>) -> Result<(), Warning> {
    match read.map_or_else(Some, |summary| summary.warning) {
        None | Some(Warning::UnknownFormat) => Ok(()),
        Some(warning @ (Warning::Incomplete | Warning::Unreadable)) => Err(warning),
    }
}
