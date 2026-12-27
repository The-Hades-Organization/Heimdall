//! TheoTown region. `region.json` has its name and its id. Each city file starts with two
//! bytes with the length of a header in JSON, which says how far the city went, and goes on
//! with gzip, of which only the wholeness is ever looked at.

pub mod factory;

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Seek};

use flate2::bufread::GzDecoder;
use heimdall_types::{City, Details, Warning};
use serde_json::Value;
use serde_json::error::Category;

use super::{MAX_TEXT, io_warning, read_start};

/// With hundreds of cities it does not get near this.
const MAX_MAP: u64 = 1024 * 1024;

/// Of all the cities of a region, once unpacked. Eight times the largest that a backup
/// takes, when real ones unpack to some six times their size.
pub const MAX_UNPACKED: u64 = 4 * 1024 * 1024 * 1024;

/// So that the details fit in a backup.
const MAX_CITIES: usize = 150;
const MAX_FILE_NAME: usize = 40;
const MAX_NAME: usize = 50;
const MAX_ID: usize = 40;

/// 2^53 - 1, as in the other games.
const MAX_NUMBER: u64 = (1 << 53) - 1;

pub struct Map {
    pub name: Option<String>,
    pub id: String,
}

pub fn read(file: &mut (impl Read + Seek)) -> Result<Map, Warning> {
    let data = read_start(file, MAX_MAP + 1)?;
    if data.len() as u64 > MAX_MAP {
        return Err(Warning::UnknownFormat);
    }
    let map: Value = serde_json::from_slice(&data).map_err(|error| match error.classify() {
        Category::Eof => Warning::Incomplete,
        _ => Warning::UnknownFormat,
    })?;
    Ok(Map {
        name: map["name"].as_str().map(|name| short(name, MAX_TEXT / 4)),
        id: id(&map).ok_or(Warning::UnknownFormat)?,
    })
}

/// `folder` is the name of the one that the region is in, and `cities` all of its files.
///
/// All of the cities are read or nothing is told: one left out would pass for one that
/// vanished, or a region that somebody played for one from the factory.
pub fn details<F: Read>(
    folder: &str,
    region: String,
    cities: impl Iterator<Item = String>,
    open: impl Fn(&str) -> Result<F, Warning>,
) -> Result<Details, Warning> {
    let mut played = BTreeMap::new();
    let mut from_factory = 0;
    for file in cities {
        let city = read_city(open(&file)?)?;
        if factory::has(folder, &file, &city) {
            from_factory += 1;
        } else if played.len() < MAX_CITIES && file.len() <= MAX_FILE_NAME {
            played.insert(file, city);
        } else {
            return Err(Warning::UnknownFormat);
        }
    }
    // Nobody touched a region only if it is all there.
    if played.is_empty() && factory::cities(folder).is_none_or(|all| all.len() != from_factory) {
        return Err(Warning::UnknownFormat);
    }
    Ok(Details::Region {
        region,
        cities: played,
    })
}

fn read_city(file: impl Read) -> Result<City, Warning> {
    let header = read_header(&mut BufReader::new(file))?;
    let header: Value = serde_json::from_slice(&header).map_err(|_| Warning::UnknownFormat)?;
    let city = || {
        Some(City {
            id: id(&header)?,
            name: short(header["name"].as_str()?, MAX_NAME),
            inhabitants: number(&header["habitants"])?,
            times_saved: number(&header["save counter"])?,
            played: number(&header["info"]["playtime"])?,
        })
    };
    city().ok_or(Warning::UnknownFormat)
}

/// `Incomplete` when the file does not even have what its first bytes say.
fn read_header(file: &mut impl BufRead) -> Result<Vec<u8>, Warning> {
    let mut length = [0; 2];
    file.read_exact(&mut length).map_err(io_warning)?;
    let mut header = vec![0; u16::from_be_bytes(length).into()];
    file.read_exact(&mut header).map_err(io_warning)?;
    // The city itself comes after it.
    if header.is_empty() || file.fill_buf().map_err(io_warning)?.is_empty() {
        return Err(Warning::Incomplete);
    }
    Ok(header)
}

/// Reads a city to its end, against the checksum in it. Too slow for a list. Takes what it
/// unpacked from `room`, and keeps none of it.
pub fn check_city(file: impl Read, room: &mut u64) -> Result<(), Warning> {
    let mut file = BufReader::new(file);
    read_header(&mut file)?;
    let mut unpacked = GzDecoder::new(file).take(room.saturating_add(1));
    let size = io::copy(&mut unpacked, &mut io::sink()).map_err(|_| Warning::Incomplete)?;
    *room = room.checked_sub(size).ok_or(Warning::UnknownFormat)?;
    Ok(())
}

fn id(value: &Value) -> Option<String> {
    let id = value["id"].as_str()?;
    (1..=MAX_ID).contains(&id.len()).then(|| id.to_owned())
}

fn number(value: &Value) -> Option<u64> {
    let whole = || {
        let number = value.as_f64().filter(|number| *number >= 0.0)?;
        // Saturates, and is checked below.
        Some(number as u64)
    };
    value.as_u64().or_else(whole).filter(|n| *n <= MAX_NUMBER)
}

fn short(text: &str, limit: usize) -> String {
    let visible = text.chars().filter(|c| !c.is_control());
    visible.take(limit).collect()
}
