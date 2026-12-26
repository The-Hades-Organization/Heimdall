//! Terraria world (`.wld`). Reads only the start and the footer: the middle is
//! several megabytes of tiles that do not matter here.

use std::io::{Read, Seek};

use heimdall_types::{Details, Warning, WorldMode};

use super::relogic::{FileType, Reader};
use super::{Summary, read_end, read_start};

/// Covers the fields read even with sections, tile list and texts at their caps.
const START: u64 = 16 * 1024;

/// The game writes 11.
const MAX_SECTIONS: u16 = 64;

pub fn read(file: &mut (impl Read + Seek)) -> Result<Summary, Warning> {
    let data = read_start(file, START)?;
    let mut reader = Reader::new(&data);

    let times_saved = reader.header(FileType::World)?;
    skip_sections(&mut reader)?;
    let name = reader.text()?;
    let seed = reader.text()?.to_owned();
    let _generator_version = reader.bytes(8)?;
    let _guid = reader.bytes(16)?;
    let id = reader.i32()?;
    let _bounds = reader.bytes(16)?;
    let height = dimension(reader.i32()?)?;
    let width = dimension(reader.i32()?)?;
    let mode = mode(reader.i32()?);

    let whole = ends_with_footer(file, name, id)?;
    Ok(Summary {
        name: Some(name.to_owned()),
        details: Some(Details::World {
            seed,
            width,
            height,
            mode,
            times_saved,
        }),
        warning: (!whole).then_some(Warning::Incomplete),
    })
}

/// Advances to the first section, checking it starts where the file says.
fn skip_sections(reader: &mut Reader) -> Result<(), Warning> {
    let sections = reader.u16()?;
    if !(1..=MAX_SECTIONS).contains(&sections) {
        return Err(Warning::UnknownFormat);
    }
    let first = reader.i32()?;
    let _other_sections = reader.bytes(usize::from(sections - 1) * size_of::<i32>())?;
    let tile_types = usize::from(reader.u16()?);
    let _framed_tiles = reader.bytes(tile_types.div_ceil(8))?;
    if usize::try_from(first) != Ok(reader.position()) {
        return Err(Warning::UnknownFormat);
    }
    Ok(())
}

/// The game ends the file with `true`, the world's name and its id.
fn ends_with_footer(file: &mut (impl Read + Seek), name: &str, id: i32) -> Result<bool, Warning> {
    // The name's length takes one or two bytes.
    let length_bytes = if name.len() < 0x80 { 1 } else { 2 };
    let size = size_of::<bool>() + length_bytes + name.len() + size_of::<i32>();
    let footer = read_end(file, size as u64)?;

    let mut reader = Reader::new(&footer);
    Ok(reader.u8() == Ok(1) && reader.text() == Ok(name) && reader.i32() == Ok(id))
}

fn dimension(value: i32) -> Result<u32, Warning> {
    match u32::try_from(value) {
        Ok(blocks) if blocks > 0 => Ok(blocks),
        _ => Err(Warning::UnknownFormat),
    }
}

fn mode(value: i32) -> Option<WorldMode> {
    match value {
        0 => Some(WorldMode::Classic),
        1 => Some(WorldMode::Expert),
        2 => Some(WorldMode::Master),
        3 => Some(WorldMode::Journey),
        _ => None,
    }
}
