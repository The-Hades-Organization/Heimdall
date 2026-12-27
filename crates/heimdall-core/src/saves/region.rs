//! TheoTown region: `region.json` says which cities the person created, and the start of
//! each city file, in JSON, how far that city went. The rest of the file is never read.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{BufReader, Read, Seek};

use heimdall_types::{City, Details, Warning};
use serde::de::{DeserializeSeed, Error as _, IgnoredAny, MapAccess, Visitor};
use serde_json::Value;
use serde_json::error::Category;

use super::{MAX_TEXT, read_start};

/// With hundreds of cities it does not get near this.
const MAX_MAP: u64 = 1024 * 1024;

/// What tells the progress is among the first keys of the file.
const MAX_HEADER: u64 = 256 * 1024;

/// So that the details fit in a backup.
const MAX_CITIES: usize = 150;
const MAX_FILE_NAME: usize = 40;
const MAX_NAME: usize = 60;
const MAX_ID: usize = 64;

/// 2^53 - 1, as in the other games.
const MAX_NUMBER: u64 = (1 << 53) - 1;

pub struct Map {
    pub name: Option<String>,
    pub id: String,
    /// Files of the cities that the person created.
    pub created: BTreeSet<String>,
}

pub fn read(file: &mut (impl Read + Seek)) -> Result<Map, Warning> {
    let data = read_start(file, MAX_MAP + 1)?;
    if data.len() as u64 > MAX_MAP {
        return Err(Warning::UnknownFormat);
    }
    let map: Value = serde_json::from_slice(&data).map_err(|error| warning(&error))?;
    let id = map["id"]
        .as_str()
        .filter(|id| (1..=MAX_ID).contains(&id.len()));
    let cities = map["cities"].as_object();
    let (Some(id), Some(cities)) = (id, cities) else {
        return Err(Warning::UnknownFormat);
    };
    let mut created = BTreeSet::new();
    for (file, city) in cities {
        // Without a yes or a no, a city of the person could pass for one of the game.
        if city["created"].as_bool().ok_or(Warning::UnknownFormat)? {
            created.insert(file.clone());
        }
    }
    Ok(Map {
        name: map["name"].as_str().map(|name| short(name, MAX_TEXT / 4)),
        id: id.to_owned(),
        created,
    })
}

/// All of the cities or nothing: one left out would pass for one that vanished.
pub fn details<F: Read>(
    region: String,
    created: BTreeSet<String>,
    open: impl Fn(&str) -> Result<F, Warning>,
) -> Result<Details, Warning> {
    if created.len() > MAX_CITIES || created.iter().any(|file| file.len() > MAX_FILE_NAME) {
        return Err(Warning::UnknownFormat);
    }
    let mut cities = BTreeMap::new();
    for file in created {
        let city = read_city(open(&file)?)?;
        cities.insert(file, city);
    }
    Ok(Details::Region { region, cities })
}

fn read_city(file: impl Read) -> Result<City, Warning> {
    let mut header = Header::default();
    let mut limited = BufReader::new(file.take(MAX_HEADER));
    let mut json = serde_json::Deserializer::from_reader(&mut limited);
    let result = (&mut header).deserialize(&mut json);
    drop(json);
    if let Some(city) = header.city() {
        return Ok(city);
    }
    let is_cut = result.is_err_and(|error| error.classify() == Category::Eof);
    // At the limit the file goes on.
    Err(if is_cut && limited.get_ref().limit() > 0 {
        Warning::Incomplete
    } else {
        Warning::UnknownFormat
    })
}

/// Filled in as the keys come, as the binary part or the limit may end the reading.
#[derive(Default)]
struct Header {
    name: Option<String>,
    inhabitants: Option<u64>,
    times_saved: Option<u64>,
    played: Option<u64>,
}

impl Header {
    fn city(&self) -> Option<City> {
        Some(City {
            name: self.name.clone()?,
            inhabitants: self.inhabitants?,
            times_saved: self.times_saved?,
            played: self.played?,
        })
    }
}

impl<'de> DeserializeSeed<'de> for &mut Header {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for &mut Header {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a city")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "name" => {
                    let name = map.next_value::<Value>()?;
                    self.name = name.as_str().map(|name| short(name, MAX_NAME));
                }
                "habitants" => self.inhabitants = number(&map.next_value()?),
                "save counter" => self.times_saved = number(&map.next_value()?),
                "info" => self.played = number(&map.next_value::<Value>()?["playtime"]),
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            if self.city().is_some() {
                return Err(A::Error::custom("nothing else is needed"));
            }
        }
        Ok(())
    }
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

fn warning(error: &serde_json::Error) -> Warning {
    if error.classify() == Category::Eof {
        Warning::Incomplete
    } else {
        Warning::UnknownFormat
    }
}
