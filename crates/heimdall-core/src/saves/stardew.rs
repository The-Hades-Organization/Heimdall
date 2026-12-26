//! Stardew Valley farm: the summary comes from `SaveGameInfo`; of the much
//! larger main file, only the end is checked.

use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::str::FromStr;

use heimdall_types::{Details, Season, Warning};
use quick_xml::errors::IllFormedError;
use quick_xml::escape::{EscapeError, resolve_xml_entity};
use quick_xml::events::{BytesRef, Event};
use quick_xml::{Error, Reader};

use super::{MAX_TEXT, Summary, io_warning, read_end};

const SUMMARY_ROOT: &str = "Farmer";
const SUMMARY_END: &str = "</Farmer>";
const MAIN_END: &str = "</SaveGame>";

/// Slack for spaces and line breaks after the last tag.
const TAIL: u64 = 64;

/// The summary starts at about 25 KB and grows with progress.
const MAX_SUMMARY: u64 = 16 * 1024 * 1024;

/// The only game series checked against real saves.
const SERIES: &str = "1.6.";

const DAYS_IN_SEASON: u32 = 28;

/// 2^53 - 1. The interface receives numbers as JavaScript doubles, and a larger
/// one would make it reject the whole reply instead of this save.
const MAX_NUMBER: u64 = (1 << 53) - 1;

/// The fields read, all direct children of the root.
#[derive(Default)]
struct Fields {
    farmer: Option<String>,
    farm: Option<String>,
    season: Option<String>,
    day: Option<String>,
    year: Option<String>,
    gold: Option<String>,
    played_ms: Option<String>,
    version: Option<String>,
}

impl Fields {
    fn by_tag(&mut self, tag: &str) -> Option<&mut Option<String>> {
        match tag {
            "name" => Some(&mut self.farmer),
            "farmName" => Some(&mut self.farm),
            "seasonForSaveGame" => Some(&mut self.season),
            "dayOfMonthForSaveGame" => Some(&mut self.day),
            "yearForSaveGame" => Some(&mut self.year),
            "money" => Some(&mut self.gold),
            "millisecondsPlayed" => Some(&mut self.played_ms),
            "gameVersion" => Some(&mut self.version),
            _ => None,
        }
    }

    fn summary(self) -> Option<Summary> {
        if !self.version?.starts_with(SERIES) {
            return None;
        }
        let farm = self.farm?;
        let farmer = self.farmer?;
        if farm.len().max(farmer.len()) > MAX_TEXT {
            return None;
        }
        let details = Details::Farm {
            farmer,
            season: season(&self.season?)?,
            day: number(self.day).filter(|day| (1..=DAYS_IN_SEASON).contains(day))?,
            year: number(self.year).filter(|year| *year > 0)?,
            gold: number(self.gold).filter(|gold: &i64| gold.unsigned_abs() <= MAX_NUMBER)?,
            played_ms: number(self.played_ms).filter(|ms| *ms <= MAX_NUMBER)?,
        };
        Some(Summary {
            name: Some(farm),
            details: Some(details),
            warning: None,
        })
    }
}

pub fn read_summary(file: &mut (impl Read + Seek)) -> Result<Summary, Warning> {
    if file.seek(SeekFrom::End(0)).map_err(io_warning)? > MAX_SUMMARY {
        return Err(Warning::UnknownFormat);
    }
    file.rewind().map_err(io_warning)?;
    match read_fields(&mut *file) {
        Ok(fields) => fields.summary().ok_or(Warning::UnknownFormat),
        // A cut inside an accented letter or an `&amp;` gives the same error as invalid
        // content; the end of the file tells which one it was.
        Err(Error::Encoding(_) | Error::IllFormed(IllFormedError::UnclosedReference))
            if !ends_with(file, SUMMARY_END)? =>
        {
            Err(Warning::Incomplete)
        }
        Err(Error::Io(error)) => Err(io_warning(error.kind().into())),
        Err(Error::Syntax(_)) => Err(Warning::Incomplete),
        Err(_) => Err(Warning::UnknownFormat),
    }
}

fn read_fields(file: impl Read) -> Result<Fields, Error> {
    // The file may grow after its size was checked.
    let mut reader = Reader::from_reader(BufReader::new(file.take(MAX_SUMMARY)));
    let mut buffer = Vec::new();
    let mut fields = Fields::default();
    let mut depth = 0_usize;
    // Field currently open and its text so far.
    let mut open_field: Option<(String, String)> = None;

    loop {
        buffer.clear();
        match reader.read_event_into(&mut buffer)? {
            Event::Start(tag) => {
                let name = tag.name().0;
                if depth == 0 && name != SUMMARY_ROOT {
                    return Ok(Fields::default());
                }
                if depth == 1 && fields.by_tag(name).is_some() {
                    open_field = Some((name.to_owned(), String::new()));
                }
                depth += 1;
            }
            Event::Empty(tag) if depth == 1 => {
                if let Some(field) = fields.by_tag(tag.name().0) {
                    field.get_or_insert_default();
                }
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(fields);
                }
                if depth == 1
                    && let Some((name, text)) = open_field.take()
                    && let Some(field) = fields.by_tag(&name)
                {
                    field.get_or_insert(text);
                }
            }
            Event::Text(chunk) if depth == 2 => append(&mut open_field, &chunk),
            Event::CData(chunk) if depth == 2 => append(&mut open_field, &chunk),
            Event::GeneralRef(reference) if depth == 2 => {
                let mut encoded = [0; 4];
                append(&mut open_field, resolve(&reference, &mut encoded)?);
            }
            Event::Eof => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
            _ => {}
        }
    }
}

fn append(open_field: &mut Option<(String, String)>, chunk: &str) {
    if let Some((_, text)) = open_field {
        text.push_str(chunk);
    }
}

fn resolve<'a>(reference: &BytesRef, encoded: &'a mut [u8; 4]) -> Result<&'a str, Error> {
    if let Some(character) = reference.resolve_char_ref()? {
        return Ok(character.encode_utf8(encoded));
    }
    resolve_xml_entity(reference).ok_or_else(|| {
        let name = reference.to_string();
        EscapeError::UnrecognizedEntity(0..name.len(), name).into()
    })
}

pub fn main_is_whole(file: &mut (impl Read + Seek)) -> Result<bool, Warning> {
    ends_with(file, MAIN_END)
}

fn ends_with(file: &mut (impl Read + Seek), tag: &str) -> Result<bool, Warning> {
    let tail = read_end(file, TAIL)?;
    Ok(tail.trim_ascii_end().ends_with(tag.as_bytes()))
}

fn number<N: FromStr>(field: Option<String>) -> Option<N> {
    field?.trim().parse().ok()
}

fn season(value: &str) -> Option<Season> {
    match value.trim() {
        "0" => Some(Season::Spring),
        "1" => Some(Season::Summer),
        "2" => Some(Season::Fall),
        "3" => Some(Season::Winter),
        _ => None,
    }
}
