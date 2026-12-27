//! A shelf in a folder of the disk, for tests. It fails when told to, before or after
//! doing what was asked.

use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use crate::format::digest;
use crate::shelf::{Entry, Shelf, ShelfError, Work};

type Result<T> = std::result::Result<T, ShelfError>;

pub struct FolderShelf {
    folder: PathBuf,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    clock: u64,
    /// Calls until the one that fails.
    fails_in: Option<(u32, ShelfError, bool)>,
    /// Ids that the list does not show yet.
    hidden: Vec<String>,
    is_late: bool,
    says_no_digest: bool,
    /// Ids up to this one were reserved and are no longer known.
    forgotten: u64,
    /// The names of what was deleted by its id.
    deleted: Vec<String>,
}

impl FolderShelf {
    pub fn new(folder: PathBuf) -> Self {
        fs::create_dir_all(&folder).unwrap();
        Self {
            folder,
            state: Mutex::default(),
        }
    }

    fn state<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The call after `calls` others fails. If `is_done`, only its answer is lost.
    pub fn fail_after(&self, calls: u32, error: ShelfError, is_done: bool) {
        self.state(|state| state.fails_in = Some((calls, error, is_done)));
    }

    pub fn work_again(&self) {
        self.state(|state| state.fails_in = None);
    }

    /// From now on, new files stay out of the list until it is no longer late.
    pub fn set_late(&self, is_late: bool) {
        self.state(|state| {
            state.is_late = is_late;
            if !is_late {
                state.hidden.clear();
            }
        });
    }

    /// The ids reserved until now are good for nothing.
    pub fn forget_reserved(&self) {
        self.state(|state| state.forgotten = state.clock);
    }

    pub fn now(&self) -> u64 {
        self.state(|state| state.clock)
    }

    /// For what is there to be older.
    pub fn pass_time(&self, ms: u64) {
        self.state(|state| state.clock += ms);
    }

    /// The names of what was deleted since the last question.
    pub fn take_deleted(&self) -> Vec<String> {
        self.state(|state| std::mem::take(&mut state.deleted))
    }

    pub fn hide_digests(&self) {
        self.state(|state| state.says_no_digest = true);
    }

    pub fn names(&self) -> Vec<String> {
        self.entries().into_iter().map(|entry| entry.name).collect()
    }

    /// Puts any file there, as whoever has the account could.
    pub fn plant(&self, name: &str, content: &[u8]) -> String {
        let id = self.state(|state| {
            state.clock += 1;
            format!("planted-{}", state.clock)
        });
        self.create(&id, name, content).unwrap();
        id
    }

    /// Changes the bytes behind the back of the shelf.
    pub fn damage(&self, name_part: &str, change: impl Fn(&mut Vec<u8>)) {
        for entry in self.entries() {
            if entry.name.contains(name_part) {
                let path = self.folder.join(&entry.id).join("content");
                let mut content = fs::read(&path).unwrap();
                change(&mut content);
                fs::write(path, content).unwrap();
            }
        }
    }

    pub fn remove_all(&self, name_part: &str) {
        for entry in self.entries() {
            if entry.name.contains(name_part) {
                fs::remove_dir_all(self.folder.join(entry.id)).unwrap();
            }
        }
    }

    pub(crate) fn entries(&self) -> Vec<Entry> {
        let folders = fs::read_dir(&self.folder).unwrap();
        let ids = folders.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        ids.filter_map(|id| self.entry(&id)).collect()
    }

    fn entry(&self, id: &str) -> Option<Entry> {
        let folder = self.folder.join(id);
        let name = fs::read_to_string(folder.join("name")).ok()?;
        let content = fs::read(folder.join("content")).ok()?;
        let created_ms = fs::read_to_string(folder.join("created")).ok()?;
        let says_digest = self.state(|state| !state.says_no_digest);
        Some(Entry {
            id: id.into(),
            name,
            size: content.len() as u64,
            sha256: says_digest.then(|| digest(&content)),
            created_ms: created_ms.parse().ok()?,
        })
    }

    fn create(&self, id: &str, name: &str, content: &[u8]) -> Result<Entry> {
        let folder = self.folder.join(id);
        if folder.is_dir() {
            let is_same = fs::read(folder.join("content")).unwrap() == content;
            return if is_same {
                Ok(self.entry(id).unwrap())
            } else {
                Err(ShelfError::Other("the id is taken".into()))
            };
        }
        let number = id.strip_prefix("file-").and_then(|n| n.parse().ok());
        if number.is_some_and(|number: u64| self.state(|state| number <= state.forgotten)) {
            return Err(ShelfError::NotFound);
        }
        let created = self.state(|state| {
            state.clock += 1;
            if state.is_late {
                state.hidden.push(id.into());
            }
            state.clock
        });
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("name"), name).unwrap();
        fs::write(folder.join("content"), content).unwrap();
        fs::write(folder.join("created"), created.to_string()).unwrap();
        Ok(self.entry(id).unwrap())
    }

    fn call<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let failure = self.state(|state| match &mut state.fails_in {
            Some((0, error, is_done)) => Some((error.clone(), *is_done)),
            Some((calls, ..)) => {
                *calls -= 1;
                None
            }
            None => None,
        });
        match failure {
            Some((error, is_done)) => {
                if is_done {
                    work().ok();
                }
                Err(error)
            }
            None => work(),
        }
    }
}

impl Shelf for FolderShelf {
    fn list(&self) -> Work<'_, Vec<Entry>> {
        Box::pin(async {
            self.call(|| {
                let hidden = self.state(|state| state.hidden.clone());
                let mut entries = self.entries();
                entries.retain(|entry| !hidden.contains(&entry.id));
                Ok(entries)
            })
        })
    }

    fn reserve(&self, count: usize) -> Work<'_, Vec<String>> {
        Box::pin(async move {
            self.call(|| {
                let id = |_| {
                    self.state(|state| {
                        state.clock += 1;
                        format!("file-{}", state.clock)
                    })
                };
                Ok((0..count).map(id).collect())
            })
        })
    }

    fn put<'a>(&'a self, id: &'a str, name: &'a str, content: &'a [u8]) -> Work<'a, Entry> {
        Box::pin(async move { self.call(|| self.create(id, name, content)) })
    }

    fn get<'a>(&'a self, id: &'a str, limit: u64) -> Work<'a, Vec<u8>> {
        Box::pin(async move {
            self.call(|| {
                let content = fs::read(self.folder.join(id).join("content"));
                let content = content.map_err(|_| ShelfError::NotFound)?;
                if content.len() as u64 > limit {
                    return Err(ShelfError::Other("above the limit".into()));
                }
                Ok(content)
            })
        })
    }

    fn delete<'a>(&'a self, id: &'a str) -> Work<'a, ()> {
        Box::pin(async move {
            self.call(|| {
                let name = self.entry(id).ok_or(ShelfError::NotFound)?.name;
                fs::remove_dir_all(self.folder.join(id)).map_err(|_| ShelfError::NotFound)?;
                self.state(|state| state.deleted.push(name));
                Ok(())
            })
        })
    }
}
