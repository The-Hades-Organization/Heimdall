//! Finds the saves of the games and reads a summary of each. Never writes.

mod character;
pub(crate) mod discovery;
pub(crate) mod folder;
pub(crate) mod inside;
pub(crate) mod location;
pub(crate) mod region;
mod relogic;
mod stardew;
pub(crate) mod whole;
mod world;

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use heimdall_types::{Details, Snapshot, Warning};

/// Where Android keeps the games' data.
pub const ROOT: &str = "/sdcard/Android/data";

/// Cap for text coming from the files, in bytes. The games accept far less.
const MAX_TEXT: usize = 1024;

/// Reads the saves under `root`, which holds one folder per package.
///
/// Only `root` itself may be a symbolic link, as `/sdcard` is; none is followed
/// below it.
pub fn read(root: &Path) -> Snapshot {
    // Only fails with a clock before 1970, a date the contract cannot represent.
    let taken_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    Snapshot {
        taken_at,
        games: discovery::read_games(root),
    }
}

/// What could be recovered from inside a file.
#[derive(Default)]
struct Summary {
    name: Option<String>,
    details: Option<Details>,
    warning: Option<Warning>,
}

impl From<Warning> for Summary {
    fn from(warning: Warning) -> Self {
        Self {
            name: None,
            details: None,
            warning: Some(warning),
        }
    }
}

fn io_warning(error: io::Error) -> Warning {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        Warning::Incomplete
    } else {
        Warning::Unreadable
    }
}

/// Reads up to `limit` bytes from the start.
fn read_start(file: &mut (impl Read + Seek), limit: u64) -> Result<Vec<u8>, Warning> {
    let mut data = Vec::new();
    file.rewind().map_err(io_warning)?;
    file.take(limit)
        .read_to_end(&mut data)
        .map_err(io_warning)?;
    Ok(data)
}

/// Reads up to `limit` bytes from the end.
fn read_end(file: &mut (impl Read + Seek), limit: u64) -> Result<Vec<u8>, Warning> {
    let size = file.seek(SeekFrom::End(0)).map_err(io_warning)?;
    let mut data = Vec::new();
    file.seek(SeekFrom::Start(size.saturating_sub(limit)))
        .map_err(io_warning)?;
    file.take(limit)
        .read_to_end(&mut data)
        .map_err(io_warning)?;
    Ok(data)
}
