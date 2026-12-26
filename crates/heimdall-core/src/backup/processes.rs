//! Tells whether a game is open by looking at `/proc`.

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::io::Errno;

/// Far more than a package name; the rest of the command line does not matter.
const MAX_COMMAND: u64 = 4096;

#[derive(Clone, Copy)]
pub struct Processes<'a> {
    pub proc: &'a Path,
    pub own_uid: u32,
    /// Android gives apps user ids from here on.
    pub first_app_uid: u32,
}

impl Processes<'_> {
    pub fn system() -> Self {
        Self {
            proc: Path::new("/proc"),
            own_uid: rustix::process::getuid().as_raw(),
            first_app_uid: 10_000,
        }
    }

    /// Fails unless the answer is certain: Android can hide the processes of other
    /// users, and then every game would look closed.
    pub fn is_running(&self, package: &str) -> io::Result<bool> {
        let mut sees_others = false;
        for entry in fs::read_dir(self.proc)? {
            let entry = entry?;
            let is_process = entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.bytes().all(|b| b.is_ascii_digit()));
            if !is_process {
                continue;
            }
            let Some(uid) = unless_gone(fs::metadata(entry.path()))?.map(|m| m.uid()) else {
                continue;
            };
            let command = match unless_gone(read_command(&entry.path())) {
                Ok(Some(command)) => command,
                Ok(None) => continue,
                Err(error) if uid >= self.first_app_uid => return Err(error),
                // A system process, which is never the game.
                Err(_) => continue,
            };
            let name = command.split(|b| *b == 0).next().unwrap_or_default();
            if let Some(rest) = name.strip_prefix(package.as_bytes())
                && (rest.is_empty() || rest.starts_with(b":"))
            {
                return Ok(true);
            }
            sees_others |= uid != self.own_uid && !name.is_empty();
        }
        if sees_others {
            Ok(false)
        } else {
            Err(io::Error::other("processes of other users are hidden"))
        }
    }
}

fn read_command(process: &Path) -> io::Result<Vec<u8>> {
    let mut command = Vec::new();
    File::open(process.join("cmdline"))?
        .take(MAX_COMMAND)
        .read_to_end(&mut command)?;
    Ok(command)
}

/// `None` when the process ended while being looked at.
fn unless_gone<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                || error.raw_os_error() == Some(Errno::SRCH.raw_os_error()) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}
