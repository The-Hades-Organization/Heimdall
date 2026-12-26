//! Terraria character (`.plr`): AES-128-CBC over Re-Logic's binary format.

use std::io::{Read, Seek, SeekFrom};

use aes::Aes128;
use cbc::Decryptor;
use cbc::cipher::array::Array;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit};
use heimdall_types::{Details, Difficulty, Warning};

use super::relogic::{FileType, Reader};
use super::{Summary, io_warning, read_start};

/// `h3y_gUyZ` in UTF-16LE, both key and initialization vector. Not a secret: it
/// is the same in every copy of the game.
const KEY: [u8; 16] = *b"h\x003\0y\0_\0g\0U\0y\0Z\0";

const BLOCK: u64 = 16;

/// Covers the fields read even with the longest name.
const START: u64 = 128 * BLOCK;

const TICKS_PER_MS: u64 = 10_000;

pub fn read(file: &mut (impl Read + Seek)) -> Result<Summary, Warning> {
    let size = file.seek(SeekFrom::End(0)).map_err(io_warning)?;
    let mut data = read_start(file, START)?;
    let mut reader = Reader::new(decrypt(&mut data));

    reader.header(FileType::Character)?;
    let name = reader.text()?.to_owned();
    let difficulty = difficulty(reader.u8()?);
    let ticks = u64::try_from(reader.i64()?).map_err(|_| Warning::UnknownFormat)?;

    Ok(Summary {
        name: Some(name),
        details: Some(Details::Character {
            difficulty,
            played_ms: ticks / TICKS_PER_MS,
        }),
        // A cut on a block boundary goes unnoticed: the format does not store its size.
        warning: (!size.is_multiple_of(BLOCK)).then_some(Warning::Incomplete),
    })
}

/// Decrypts in place and returns only the whole blocks.
fn decrypt(data: &mut [u8]) -> &[u8] {
    let (blocks, leftover) = Array::slice_as_chunks_mut(data);
    let leftover = leftover.len();
    Decryptor::<Aes128>::new(&KEY.into(), &KEY.into()).decrypt_blocks(blocks);
    let whole = data.len() - leftover;
    &data[..whole]
}

fn difficulty(value: u8) -> Option<Difficulty> {
    match value {
        0 => Some(Difficulty::Classic),
        1 => Some(Difficulty::Mediumcore),
        2 => Some(Difficulty::Hardcore),
        3 => Some(Difficulty::Journey),
        _ => None,
    }
}
