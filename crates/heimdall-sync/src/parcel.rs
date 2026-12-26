//! Parcels on disk and on the way. A parcel is a flat folder of files, whose
//! content is checked by whoever installs it.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::secure::{Chunk, Connection, Fault, MAX_CHUNK, Wire};
use crate::wire::{FileInfo, check_files, is_plain_name};
use crate::{Result, hex, messages, parcel_folder, secure};

/// Open to all, because the process that installs runs as another user. Only
/// the two can reach the app's folder in the shared storage.
const FOLDER_MODE: u32 = 0o777;
const FILE_MODE: u32 = 0o666;

/// Removes what a killed app left behind.
pub fn clear(box_folder: &Path) {
    let entries = match fs::read_dir(box_folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => return eprintln!("{}: {error}", box_folder.display()),
    };
    for entry in entries.flatten() {
        // Neither follows links.
        let removed = match entry.file_type() {
            Ok(kind) if kind.is_dir() => fs::remove_dir_all(entry.path()),
            _ => fs::remove_file(entry.path()),
        };
        if let Err(error) = removed {
            eprintln!("leftover parcel: {error}");
        }
    }
}

/// The mode does not depend on the umask. Fails if `path` already exists.
fn make_folder(path: &Path) -> io::Result<()> {
    fs::create_dir(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(FOLDER_MODE))
}

fn make_inbox(inbox: &Path) -> io::Result<()> {
    if let Some(parent) = inbox.parent() {
        fs::create_dir_all(parent)?;
    }
    match make_folder(inbox) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

/// A folder deleted with it, whatever happens.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        match fs::remove_dir_all(&self.0) {
            Ok(()) => {}
            // Whoever installs also deletes it.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => eprintln!("used parcel: {error}"),
        }
    }
}

/// A parcel of the outbox, ready to go.
pub struct Outgoing {
    files: Vec<(FileInfo, File)>,
    _folder: Folder,
}

impl Outgoing {
    pub async fn open(outbox: &Path, id: &str) -> Result<Self> {
        let folder = Folder(parcel_folder(outbox, id).ok_or(messages::NOT_SENT)?);
        let files = open_files(&folder.0).await.map_err(|error| {
            eprintln!("parcel to send: {error}");
            messages::NOT_SENT
        })?;
        let outgoing = Self {
            files,
            _folder: folder,
        };
        check_files(&outgoing.infos()).map_err(|_| messages::TOO_BIG)?;
        Ok(outgoing)
    }

    pub fn infos(&self) -> Vec<FileInfo> {
        self.files.iter().map(|(info, _)| info.clone()).collect()
    }

    /// The inner error is a failure on this phone, which the other one was told
    /// about: the connection can go on.
    pub async fn send(
        mut self,
        connection: &mut Connection,
        mut on_progress: impl FnMut(u64),
    ) -> Wire<Result<()>> {
        let mut buffer = vec![0; MAX_CHUNK];
        let mut done = 0;
        for (info, file) in &mut self.files {
            let mut left = info.size;
            while left > 0 {
                let wanted = left.min(MAX_CHUNK as u64) as usize;
                if let Err(error) = file.read_exact(&mut buffer[..wanted]).await {
                    eprintln!("parcel to send: {error}");
                    connection.abort_data().await?;
                    return Ok(Err(messages::NOT_SENT.into()));
                }
                connection.send_data(&buffer[..wanted]).await?;
                left -= wanted as u64;
                done += wanted as u64;
                on_progress(done);
            }
        }
        Ok(Ok(()))
    }
}

async fn open_files(folder: &Path) -> io::Result<Vec<(FileInfo, File)>> {
    let mut files = Vec::new();
    let mut entries = tokio::fs::read_dir(folder).await?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name().into_string();
        let name = name.map_err(|_| io::Error::other("name is not text"))?;
        if !entry.file_type().await?.is_file() {
            return Err(io::Error::other("not a plain file"));
        }
        let file = File::open(entry.path()).await?;
        let size = file.metadata().await?.len();
        files.push((FileInfo { name, size }, file));
    }
    Ok(files)
}

/// Why a parcel did not arrive whole. The connection can still go on.
#[derive(Debug, PartialEq)]
pub enum Unreceived {
    /// The other phone gave up on sending it.
    Aborted,
    Failed(String),
}

/// A parcel arriving in the inbox.
pub struct Incoming {
    pub id: String,
    folder: Folder,
    files: Vec<FileInfo>,
}

impl Incoming {
    /// `files` were already checked.
    pub fn create(inbox: &Path, files: Vec<FileInfo>) -> Result<Self> {
        let id = hex::encode(&secure::random::<16>()?);
        let path = parcel_folder(inbox, &id).ok_or(messages::NOT_RECEIVED)?;
        make_inbox(inbox)
            .and_then(|()| make_folder(&path))
            .map_err(not_received)?;
        Ok(Self {
            id,
            folder: Folder(path),
            files,
        })
    }

    pub fn total(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    pub async fn receive(
        &self,
        connection: &mut Connection,
        mut on_progress: impl FnMut(u64),
    ) -> Wire<std::result::Result<(), Unreceived>> {
        let failed = |error| Err(Unreceived::Failed(not_received(error)));
        let mut done = 0;
        let mut result = Ok(());
        for info in &self.files {
            let mut file = None;
            if result.is_ok() {
                match self.create_file(&info.name).await {
                    Ok(created) => file = Some(created),
                    Err(error) => result = failed(error),
                }
            }
            let mut left = info.size;
            while left > 0 {
                let chunk = match connection.receive_data().await? {
                    Chunk::Data(chunk) => chunk,
                    Chunk::Aborted => return Ok(Err(Unreceived::Aborted)),
                };
                let length = chunk.len() as u64;
                left = left
                    .checked_sub(length)
                    .ok_or(Fault::Garbled("more than announced"))?;
                // After a failure the rest is still read, to hear what comes next.
                if let Some(open) = &mut file
                    && let Err(error) = open.write_all(&chunk).await
                {
                    result = failed(error);
                    file = None;
                }
                done += length;
                on_progress(done);
            }
            if let Some(mut file) = file
                && let Err(error) = file.flush().await
            {
                result = failed(error);
            }
        }
        Ok(result)
    }

    async fn create_file(&self, name: &str) -> io::Result<File> {
        if !is_plain_name(name) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let file = OpenOptions::new()
            .write(true)
            // Does not follow a link either.
            .create_new(true)
            .open(self.folder.0.join(name))
            .await?;
        file.set_permissions(fs::Permissions::from_mode(FILE_MODE))
            .await?;
        Ok(file)
    }
}

fn not_received(error: io::Error) -> String {
    eprintln!("received parcel: {error}");
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => messages::NO_SPACE,
        _ => messages::NOT_RECEIVED,
    }
    .into()
}
