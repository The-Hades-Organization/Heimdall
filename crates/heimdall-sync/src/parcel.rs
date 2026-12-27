//! Parcels on disk and on the way. A parcel is a flat folder of files, whose
//! content is checked by whoever installs it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Seek};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::task::spawn_blocking;

use crate::pack::{self, BLOCK, MARK, MAX_WORKED};
use crate::ready::Worked;
use crate::secure::{Chunk, Connection, Fault, MAX_CHUNK, Wire};
use crate::wire::{
    Base, FileInfo, Part, Way, check_bases, check_files, check_parts, is_plain_name,
};
use crate::{Result, hex, messages, parcel_folder, secure};

/// Open to all, because the process that installs runs as another user. Only
/// the two can reach the app's folder in the shared storage.
const FOLDER_MODE: u32 = 0o777;
const FILE_MODE: u32 = 0o666;

/// Below this, sending a save compressed is faster than having the privileged process
/// copy the version in place to find out what changed.
const MIN_PACKED: u64 = 1024 * 1024;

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

/// A parcel of the outbox, as the privileged process left it, or one made ahead of time.
pub struct Staged {
    pub files: Vec<Stored>,
    /// One made ahead stays for the next time.
    folder: Option<Folder>,
}

/// Reads the same file even if another one takes its name.
pub struct Stored {
    pub name: String,
    pub size: u64,
    pub file: Arc<fs::File>,
    /// Only of one made ahead.
    pub known: Option<Worked>,
}

impl Staged {
    pub async fn open(outbox: &Path, id: &str) -> Result<Self> {
        let folder = Folder(parcel_folder(outbox, id).ok_or(messages::NOT_SENT)?);
        let path = folder.0.clone();
        let files = in_background(move || open_files(&path)).await;
        Ok(Self {
            files: files.map_err(not_sent)?,
            folder: Some(folder),
        })
    }

    pub fn made_ahead(files: Vec<Stored>) -> Self {
        Self {
            files,
            folder: None,
        }
    }
}

pub fn open_files(folder: &Path) -> io::Result<Vec<Stored>> {
    let open = |entry: io::Result<fs::DirEntry>| {
        let entry = entry?;
        let name = entry.file_name().into_string();
        let name = name.map_err(|_| io::Error::other("name is not text"))?;
        if !entry.file_type()?.is_file() {
            return Err(io::Error::other("not a plain file"));
        }
        let file = fs::File::open(entry.path())?;
        let size = file.metadata()?.len();
        let file = Arc::new(file);
        Ok(Stored {
            name,
            size,
            file,
            known: None,
        })
    };
    fs::read_dir(folder)?.map(open).collect()
}

impl Stored {
    /// Only for what fits in memory.
    pub fn read(file: &fs::File, size: u64) -> io::Result<Vec<u8>> {
        let mut content = vec![0; size as usize];
        file.read_exact_at(&mut content, 0)?;
        Ok(content)
    }

    pub fn digest(file: &fs::File, size: u64) -> io::Result<String> {
        let mut digest = Sha256::new();
        let mut buffer = vec![0; MAX_CHUNK];
        let mut done = 0;
        while done < size {
            let length = (size - done).min(MAX_CHUNK as u64) as usize;
            file.read_exact_at(&mut buffer[..length], done)?;
            digest.update(&buffer[..length]);
            done += length as u64;
        }
        Ok(hex::encode(&digest.finalize()))
    }
}

/// Work that would hold the connections of everybody else.
pub async fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    spawn_blocking(work).await.map_err(io::Error::other)?
}

/// A parcel ready to go, as many times as needed.
pub struct Outgoing {
    files: Vec<Leaving>,
    _folder: Option<Folder>,
}

pub struct Leaving {
    pub info: FileInfo,
    file: Arc<fs::File>,
    /// Only if it is smaller.
    pub packed: Option<Vec<u8>>,
}

/// What travels for one file. Without content, the file itself.
struct Load<'a> {
    part: Part,
    content: Option<Cow<'a, [u8]>>,
}

impl Outgoing {
    pub async fn prepare(staged: Staged) -> Result<Self> {
        let Staged { files, folder } = staged;
        let outgoing = Self {
            files: in_background(|| leave(files)).await.map_err(not_sent)?,
            _folder: folder,
        };
        check_files(&outgoing.infos()).map_err(|_| messages::TOO_BIG)?;
        Ok(outgoing)
    }

    pub fn infos(&self) -> Vec<FileInfo> {
        self.files.iter().map(|file| file.info.clone()).collect()
    }

    pub fn total(&self) -> u64 {
        self.files.iter().map(|file| file.info.size).sum()
    }

    /// Without `bases`, every file goes as it is. The inner error is a failure on this
    /// phone, which the other one was told about: the connection can go on.
    pub async fn send(
        &self,
        connection: &mut Connection,
        bases: Option<&[Base]>,
        on_progress: impl FnMut(u64),
    ) -> Wire<Result<()>> {
        let mut marks = HashMap::new();
        check_bases(bases.unwrap_or_default(), &self.infos())?;
        for base in bases.unwrap_or_default() {
            let content = receive_marks(connection, base).await?;
            marks.insert(base.name.as_str(), content);
        }
        let mut loads = Vec::new();
        for file in &self.files {
            let load = match bases {
                Some(_) => file.load(marks.remove(file.info.name.as_str())).await,
                None => Ok(file.whole()),
            };
            match load {
                Ok(load) => loads.push(load),
                Err(error) => {
                    connection.send(&Vec::<Part>::new()).await?;
                    return Ok(Err(not_sent(error)));
                }
            }
        }
        let parts: Vec<_> = loads.iter().map(|load| &load.part).collect();
        connection.send(&parts).await?;

        let mut progress = Progress::new(on_progress);
        for (file, load) in self.files.iter().zip(loads) {
            progress.start(file.info.size, load.part.size);
            match load.content {
                Some(content) => {
                    for chunk in content.chunks(MAX_CHUNK) {
                        connection.send_data(chunk).await?;
                        progress.advance(chunk.len());
                    }
                }
                None => {
                    if let Err(error) = file.stream(connection, &mut progress).await? {
                        connection.abort_data().await?;
                        return Ok(Err(not_sent(error)));
                    }
                }
            }
        }
        Ok(Ok(()))
    }
}

/// Gets every file of a parcel ready to go.
pub fn leave(files: Vec<Stored>) -> io::Result<Vec<Leaving>> {
    let mut room = MAX_WORKED;
    let prepare = |stored| Leaving::prepare(stored, &mut room);
    files.into_iter().map(prepare).collect()
}

impl Leaving {
    /// `room` is what is left for contents in memory.
    fn prepare(stored: Stored, room: &mut u64) -> io::Result<Self> {
        let Stored {
            name,
            size,
            file,
            known,
        } = stored;
        let (digest, packed) = if let Some(Worked { digest, packed }) = known {
            (digest, packed)
        } else if size <= *room {
            *room -= size;
            let content = Stored::read(&file, size)?;
            let packed = Some(pack::compress(&content));
            let packed = packed.filter(|packed| (packed.len() as u64) < size);
            (pack::digest(&content), packed)
        } else {
            (Stored::digest(&file, size)?, None)
        };
        let info = FileInfo {
            name,
            size,
            packed: packed.as_ref().map_or(size, |packed| packed.len() as u64),
            digest,
        };
        Ok(Self { info, file, packed })
    }

    fn whole(&self) -> Load<'_> {
        Load {
            part: Part {
                way: Way::Whole,
                size: self.info.size,
            },
            content: None,
        }
    }

    /// Whatever is smaller. `marks` are of the version that the other phone has.
    async fn load(&self, marks: Option<Vec<u8>>) -> io::Result<Load<'_>> {
        let Some(packed) = &self.packed else {
            return Ok(self.whole());
        };
        let delta = match marks {
            Some(marks) => {
                let (file, size) = (self.file.clone(), self.info.size);
                in_background(move || Ok(pack::delta(&Stored::read(&file, size)?, &marks))).await?
            }
            None => None,
        };
        let delta = delta.filter(|delta| delta.len() < packed.len());
        let (way, content) = match delta {
            Some(delta) => (Way::Delta, Cow::Owned(delta)),
            None => (Way::Compressed, Cow::Borrowed(&packed[..])),
        };
        let size = content.len() as u64;
        Ok(Load {
            part: Part { way, size },
            content: Some(content),
        })
    }

    /// The inner error is of reading the file.
    async fn stream(
        &self,
        connection: &mut Connection,
        progress: &mut Progress<impl FnMut(u64)>,
    ) -> Wire<io::Result<()>> {
        let mut file = match self.file.try_clone() {
            Ok(file) => File::from_std(file),
            Err(error) => return Ok(Err(error)),
        };
        // It may be the second time.
        if let Err(error) = file.rewind().await {
            return Ok(Err(error));
        }
        let mut buffer = vec![0; MAX_CHUNK];
        let mut left = self.info.size;
        while left > 0 {
            let wanted = left.min(MAX_CHUNK as u64) as usize;
            if let Err(error) = file.read_exact(&mut buffer[..wanted]).await {
                return Ok(Err(error));
            }
            connection.send_data(&buffer[..wanted]).await?;
            left -= wanted as u64;
            progress.advance(wanted);
        }
        Ok(Ok(()))
    }
}

async fn receive_marks(connection: &mut Connection, base: &Base) -> Wire<Vec<u8>> {
    // At most a few hundred kilobytes, as the number of blocks was checked.
    let size = base.blocks as usize * MARK;
    let mut marks = Vec::with_capacity(size);
    while marks.len() < size {
        let Chunk::Data(chunk) = connection.receive_data().await? else {
            return Err(Fault::Garbled("marks cut short"));
        };
        marks.extend(chunk);
    }
    if marks.len() > size {
        return Err(Fault::Garbled("more marks than announced"));
    }
    Ok(marks)
}

fn not_sent(error: io::Error) -> String {
    eprintln!("parcel to send: {error}");
    messages::NOT_SENT.into()
}

/// In bytes of the save, however few of them travel: the total is known from the start
/// and is the size that the person sees.
struct Progress<F> {
    show: F,
    /// Of the files before the current one.
    before: u64,
    size: u64,
    on_the_way: u64,
    passed: u64,
}

impl<F: FnMut(u64)> Progress<F> {
    fn new(show: F) -> Self {
        Self {
            show,
            before: 0,
            size: 0,
            on_the_way: 0,
            passed: 0,
        }
    }

    fn start(&mut self, size: u64, on_the_way: u64) {
        self.before += self.size;
        (self.size, self.on_the_way, self.passed) = (size, on_the_way, 0);
    }

    fn advance(&mut self, passed: usize) {
        self.passed += passed as u64;
        // Neither goes above `MAX_PARCEL`.
        (self.show)(self.before + self.size * self.passed / self.on_the_way.max(1));
    }
}

/// The version of a save that this phone has, for the other one to send only what
/// changed. It is a copy: the one in place may change meanwhile.
#[derive(Default)]
pub struct Bases {
    files: Vec<Known>,
    _folder: Option<Folder>,
}

struct Known {
    info: Base,
    marks: Vec<u8>,
    size: u64,
    file: Arc<fs::File>,
}

impl Bases {
    /// Whether there is enough to spare to be worth copying the version in place. What
    /// does not compress is encrypted or already compressed, and changes all over.
    pub fn pay_off(files: &[FileInfo]) -> bool {
        let sizes = files.iter().filter(|file| may_change_little(file));
        sizes.map(|file| file.packed).sum::<u64>() >= MIN_PACKED
    }

    /// `files` are the ones on the way, already checked.
    pub async fn of(staged: Staged, files: &[FileInfo]) -> Result<Self> {
        let Staged {
            files: mut stored,
            folder,
        } = staged;
        let mut room = MAX_WORKED;
        stored.retain(|stored| {
            let is_useful = (BLOCK as u64..=room).contains(&stored.size)
                && files
                    .iter()
                    .any(|file| file.name == stored.name && may_change_little(file));
            if is_useful {
                room -= stored.size;
            }
            is_useful
        });
        let mark = |stored| {
            let Stored {
                name, size, file, ..
            } = stored;
            let marks = pack::marks(&Stored::read(&file, size)?);
            let blocks = (marks.len() / MARK) as u32;
            let info = Base { name, blocks };
            Ok(Known {
                info,
                marks,
                size,
                file,
            })
        };
        let known = in_background(move || stored.into_iter().map(mark).collect()).await;
        Ok(Self {
            files: known.map_err(not_received)?,
            _folder: folder,
        })
    }

    pub fn infos(&self) -> Vec<Base> {
        self.files.iter().map(|file| file.info.clone()).collect()
    }

    pub async fn send_marks(&self, connection: &mut Connection) -> Wire<()> {
        for file in &self.files {
            for chunk in file.marks.chunks(MAX_CHUNK) {
                connection.send_data(chunk).await?;
            }
        }
        Ok(())
    }

    fn find(&self, name: &str) -> Option<(Arc<fs::File>, u64)> {
        let known = self.files.iter().find(|file| file.info.name == name)?;
        Some((known.file.clone(), known.size))
    }
}

/// An empty file is as small as it gets, and the other phone refuses a base for it.
fn may_change_little(file: &FileInfo) -> bool {
    file.packed < file.size && file.packed <= file.size / 10 * 9
}

/// Why a parcel did not arrive whole. The connection can still go on.
#[derive(Debug, PartialEq)]
pub enum Unreceived {
    /// The other phone gave up on sending it.
    Aborted,
    /// Some file is not the one announced.
    Unverified,
    Failed(String),
}

/// One file on its way in.
enum Arriving {
    Whole(File, Sha256),
    Packed(Vec<u8>),
}

impl Arriving {
    async fn take(&mut self, chunk: &[u8]) -> io::Result<()> {
        match self {
            Self::Whole(file, digest) => {
                digest.update(chunk);
                file.write_all(chunk).await?;
            }
            Self::Packed(packed) => packed.extend_from_slice(chunk),
        }
        Ok(())
    }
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

    pub fn path(&self) -> &Path {
        &self.folder.0
    }

    /// Of what was in memory. The names are plain ones.
    pub fn of(inbox: &Path, files: Vec<heimdall_cloud::File>) -> io::Result<Self> {
        let incoming = Self::create(inbox, Vec::new()).map_err(io::Error::other)?;
        for file in files {
            if !is_plain_name(&file.name) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let mut copy = fs::File::create_new(incoming.path().join(&file.name))?;
            io::Write::write_all(&mut copy, &file.content)?;
            copy.set_permissions(fs::Permissions::from_mode(FILE_MODE))?;
        }
        Ok(incoming)
    }

    /// Of files already checked, for the privileged process to read.
    pub fn copy_of(inbox: &Path, files: &[Stored]) -> io::Result<Self> {
        let incoming = Self::create(inbox, Vec::new()).map_err(io::Error::other)?;
        for stored in files {
            let path = incoming.path().join(&stored.name);
            let mut from: &fs::File = &stored.file;
            from.seek(io::SeekFrom::Start(0))?;
            let mut copy = fs::File::create_new(&path)?;
            io::copy(&mut from, &mut copy)?;
            copy.set_permissions(fs::Permissions::from_mode(FILE_MODE))?;
        }
        Ok(incoming)
    }

    pub fn total(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// Without `bases`, every file has to come as it is.
    pub async fn receive(
        &self,
        connection: &mut Connection,
        bases: Option<Bases>,
        on_progress: impl FnMut(u64),
    ) -> Wire<std::result::Result<(), Unreceived>> {
        let parts: Vec<Part> = connection.receive().await?;
        if parts.is_empty() {
            return Ok(Err(Unreceived::Aborted));
        }
        let is_last = bases.is_none();
        let bases = bases.unwrap_or_default();
        check_parts(&parts, &self.files, &bases.infos())?;
        let mut result = Ok(());
        if is_last {
            if parts.iter().any(|part| part.way != Way::Whole) {
                return Err(Fault::Garbled("not whole the second time"));
            }
            result = self.empty().map_err(failed);
        }

        let mut progress = Progress::new(on_progress);
        for (info, part) in self.files.iter().zip(&parts) {
            progress.start(info.size, part.size);
            let mut arriving = None;
            if result.is_ok() {
                match self.start_file(info, part.way).await {
                    Ok(started) => arriving = Some(started),
                    Err(error) => result = Err(failed(error)),
                }
            }
            let mut left = part.size;
            while left > 0 {
                let chunk = match connection.receive_data().await? {
                    Chunk::Data(chunk) => chunk,
                    Chunk::Aborted => return Ok(Err(Unreceived::Aborted)),
                };
                left = left
                    .checked_sub(chunk.len() as u64)
                    .ok_or(Fault::Garbled("more than announced"))?;
                // After a failure the rest is still read, to hear what comes next.
                if let Some(open) = &mut arriving
                    && let Err(error) = open.take(&chunk).await
                {
                    result = Err(failed(error));
                    arriving = None;
                }
                progress.advance(chunk.len());
            }
            if let Some(arriving) = arriving {
                result = self.end_file(info, part.way, arriving, &bases).await;
            }
        }
        Ok(result)
    }

    /// Of what came before and did not match.
    fn empty(&self) -> io::Result<()> {
        for info in &self.files {
            match fs::remove_file(self.folder.0.join(&info.name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    async fn start_file(&self, info: &FileInfo, way: Way) -> io::Result<Arriving> {
        Ok(match way {
            Way::Whole => {
                let file = self.create_file(&info.name).await?;
                Arriving::Whole(file, Sha256::new())
            }
            Way::Compressed | Way::Delta => Arriving::Packed(Vec::new()),
        })
    }

    async fn end_file(
        &self,
        info: &FileInfo,
        way: Way,
        arriving: Arriving,
        bases: &Bases,
    ) -> std::result::Result<(), Unreceived> {
        let packed = match arriving {
            Arriving::Whole(mut file, digest) => {
                file.flush().await.map_err(failed)?;
                return if hex::encode(&digest.finalize()) == info.digest {
                    Ok(())
                } else {
                    Err(unverified(way))
                };
            }
            Arriving::Packed(packed) => packed,
        };
        let base = bases.find(&info.name);
        // Fits in memory, as what was announced was checked.
        let (size, digest) = (info.size as usize, info.digest.clone());
        let unpack = move || {
            let content = match way {
                Way::Delta => {
                    let (file, base_size) = base.ok_or(io::ErrorKind::NotFound)?;
                    pack::apply(&Stored::read(&file, base_size)?, &packed, size)
                }
                Way::Whole | Way::Compressed => pack::decompress(&packed, size),
            };
            Ok(content.filter(|content| pack::digest(content) == digest))
        };
        let content = in_background(unpack).await.unwrap_or_else(|error| {
            eprintln!("base of a delta: {error}");
            None
        });
        let content = content.ok_or_else(|| unverified(way))?;
        let mut file = self.create_file(&info.name).await.map_err(failed)?;
        file.write_all(&content).await.map_err(failed)?;
        file.flush().await.map_err(failed)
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

fn unverified(way: Way) -> Unreceived {
    eprintln!("received parcel: a file came as {way:?} and does not match");
    Unreceived::Unverified
}

fn failed(error: io::Error) -> Unreceived {
    Unreceived::Failed(not_received(error))
}

fn not_received(error: io::Error) -> String {
    eprintln!("received parcel: {error}");
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => messages::NO_SPACE,
        _ => messages::NOT_RECEIVED,
    }
    .into()
}
