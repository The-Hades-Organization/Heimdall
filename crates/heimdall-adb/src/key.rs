//! The key that identifies Heimdall to the phone, kept in a private folder.

use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use libadb::keys::rsa::rand_core::OsRng;
use libadb::keys::zeroize::Zeroizing;
use libadb::{AdbKey, TlsClientConfig, TlsIdentity};

/// The phone shows this name among the paired devices.
const NAME: &str = "Heimdall@este-celular";

/// Exists only after the phone accepted it.
const PAIRED: &str = "adb-key.pem";
/// Made for a pairing that has not worked yet.
const CANDIDATE: &str = "adb-key-candidate.pem";
const UNFINISHED: &str = "adb-key.tmp";

const OWNER_ONLY_FILE: u32 = 0o600;
const OWNER_ONLY_FOLDER: u32 = 0o700;

/// Has no `Debug` on purpose: it holds a private key.
pub struct Key {
    pub(crate) adb: AdbKey,
    pub(crate) tls: TlsClientConfig,
    is_candidate: bool,
}

#[derive(Debug)]
pub enum KeyError {
    /// There is a key, but it cannot be read as one. Only a new pairing replaces it.
    Damaged(String),
    Storage(io::Error),
    /// Nothing wrong with what is stored.
    Failed(String),
}

/// `libadb` has a store of its own, but it needs hard links, which Android denies to apps.
pub struct KeyStore {
    folder: PathBuf,
}

impl KeyStore {
    /// The folder must be private to the app. It is created when first needed.
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// The key the phone accepted. `None` before the first pairing.
    pub fn paired(&self) -> Result<Option<Key>, KeyError> {
        self.load(PAIRED)
    }

    /// The key to pair with: the accepted one, so that pairing again does not leave
    /// two on the phone, or a new one. Making it takes a while.
    pub fn for_pairing(&self) -> Result<Key, KeyError> {
        for name in [PAIRED, CANDIDATE] {
            match self.load(name) {
                Ok(Some(key)) => return Ok(key),
                Ok(None) | Err(KeyError::Damaged(_)) => {}
                Err(error @ (KeyError::Storage(_) | KeyError::Failed(_))) => return Err(error),
            }
        }
        let name = libadb::keys::KeyName::new(NAME).map_err(failed)?;
        let adb = AdbKey::generate(&mut OsRng, name).map_err(failed)?;
        let pem = adb.to_pkcs8_pem().map_err(failed)?;
        self.save(CANDIDATE, pem.as_bytes())
            .map_err(KeyError::Storage)?;
        Key::new(adb, true)
    }

    /// The phone accepted `key`, which came from [`Self::for_pairing`].
    pub fn confirm(&self, key: &Key) -> Result<(), KeyError> {
        if !key.is_candidate {
            return Ok(());
        }
        fs::rename(self.folder.join(CANDIDATE), self.folder.join(PAIRED))
            .and_then(|()| sync_folder(&self.folder))
            .map_err(KeyError::Storage)
    }

    fn load(&self, name: &str) -> Result<Option<Key>, KeyError> {
        let bytes = match fs::read(self.folder.join(name)) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(KeyError::Storage(error)),
        };
        let damaged = |error: &dyn fmt::Display| KeyError::Damaged(error.to_string());
        let pem = std::str::from_utf8(&bytes).map_err(|error| damaged(&error))?;
        let owner = libadb::keys::KeyName::new(NAME).map_err(failed)?;
        let adb =
            AdbKey::from_pkcs8_pem(pem, &mut OsRng, owner).map_err(|error| damaged(&error))?;
        Key::new(adb, name == CANDIDATE).map(Some)
    }

    fn save(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(OWNER_ONLY_FOLDER)
            .create(&self.folder)?;
        let unfinished = self.folder.join(UNFINISHED);
        if let Err(error) = fs::remove_file(&unfinished)
            && error.kind() != ErrorKind::NotFound
        {
            return Err(error);
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(OWNER_ONLY_FILE)
            .open(&unfinished)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&unfinished, self.folder.join(name))?;
        sync_folder(&self.folder)
    }
}

impl Key {
    fn new(adb: AdbKey, is_candidate: bool) -> Result<Self, KeyError> {
        let identity = TlsIdentity::from_key(&adb, &mut OsRng).map_err(failed)?;
        let tls = TlsClientConfig::adb(&identity).map_err(failed)?;
        Ok(Self {
            adb,
            tls,
            is_candidate,
        })
    }
}

/// Without this, a phone that dies now could come back with the old name.
fn sync_folder(folder: &Path) -> io::Result<()> {
    File::open(folder)?.sync_all()
}

fn failed(error: impl fmt::Display) -> KeyError {
    KeyError::Failed(error.to_string())
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Damaged(why) => write!(f, "the stored key is damaged: {why}"),
            Self::Storage(error) => write!(f, "the key could not be read or stored: {error}"),
            Self::Failed(why) => write!(f, "the key could not be used: {why}"),
        }
    }
}

impl std::error::Error for KeyError {}
