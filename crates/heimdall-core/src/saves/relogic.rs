//! Reader for Terraria's binaries. Every length is checked before use.

use std::ops::RangeInclusive;

use heimdall_types::Warning;

use super::MAX_TEXT;

/// Terraria 1.4.0.1 to 1.4.6.2. Across this range, the fields read here keep
/// the same positions in both file types.
const FORMATS: RangeInclusive<i32> = 225..=329;

const SIGNATURE: &[u8] = b"relogic";

#[derive(Clone, Copy)]
pub enum FileType {
    World = 2,
    Character = 3,
}

pub struct Reader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8], Warning> {
        let rest = self.data.get(self.position..).ok_or(Warning::Incomplete)?;
        let taken = rest.get(..count).ok_or(Warning::Incomplete)?;
        self.position += count;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Warning> {
        let (taken, _) = self
            .bytes(N)?
            .split_first_chunk()
            .ok_or(Warning::Incomplete)?;
        Ok(*taken)
    }

    pub fn u8(&mut self) -> Result<u8, Warning> {
        self.array().map(u8::from_le_bytes)
    }

    pub fn u16(&mut self) -> Result<u16, Warning> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Result<u32, Warning> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn i32(&mut self) -> Result<i32, Warning> {
        self.array().map(i32::from_le_bytes)
    }

    pub fn i64(&mut self) -> Result<i64, Warning> {
        self.array().map(i64::from_le_bytes)
    }

    /// .NET `BinaryWriter` text: length in 7-bit groups, then UTF-8.
    pub fn text(&mut self) -> Result<&'a str, Warning> {
        let low = usize::from(self.u8()?);
        let size = if low < 0x80 {
            low
        } else {
            // A third group would already exceed the cap.
            (low & 0x7f) | usize::from(self.u8()?) << 7
        };
        if size > MAX_TEXT {
            return Err(Warning::UnknownFormat);
        }
        std::str::from_utf8(self.bytes(size)?).map_err(|_| Warning::UnknownFormat)
    }

    /// Checks version, signature and type. Returns how many times the game saved.
    pub fn header(&mut self, file_type: FileType) -> Result<u32, Warning> {
        if !FORMATS.contains(&self.i32()?) {
            return Err(Warning::UnknownFormat);
        }
        if self.bytes(SIGNATURE.len())? != SIGNATURE || self.u8()? != file_type as u8 {
            return Err(Warning::UnknownFormat);
        }
        let revision = self.u32()?;
        let _favorite = self.bytes(8)?;
        Ok(revision)
    }
}
