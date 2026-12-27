//! What the app keeps in its private folder. Each file is replaced whole, so a
//! process killed halfway leaves the previous one.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use heimdall_types::Peer;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Result, hex, messages, secure};

const IDENTITY: &str = "identity.json";
const PEER: &str = "peer.json";
const PORT: &str = "port.json";

/// A key of X25519, public or private.
pub type Key = [u8; 32];

pub struct Store(PathBuf);

#[derive(Clone, Serialize, Deserialize)]
pub struct Identity {
    #[serde(with = "hex::array")]
    pub private: Key,
    #[serde(with = "hex::array")]
    pub public: Key,
}

/// The paired phone, and where it was last seen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paired {
    #[serde(with = "hex::array")]
    pub key: Key,
    pub name: String,
    pub addresses: Vec<SocketAddr>,
}

impl Paired {
    pub fn peer(&self) -> Peer {
        Peer {
            id: id_of(&self.key),
            name: self.name.clone(),
        }
    }
}

/// Short enough for the name of a service on the local network.
pub fn id_of(key: &Key) -> String {
    hex::encode(&Sha256::digest(key)[..16])
}

impl Store {
    pub fn folder(&self) -> &Path {
        &self.0
    }

    /// Without creating it.
    pub fn at(folder: PathBuf) -> Self {
        Self(folder)
    }

    pub fn open(folder: PathBuf) -> Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)
            .map_err(not_saved)?;
        Ok(Self(folder))
    }

    /// Creates it the first time. A damaged one is an error: replacing it in
    /// silence would undo the pairing without a word.
    pub fn identity(&self) -> Result<Identity> {
        let saved = self.read(IDENTITY).map_err(|error| {
            eprintln!("identity: {error}");
            messages::NOT_READ
        })?;
        if let Some(identity) = saved {
            return Ok(identity);
        }
        let identity = secure::new_identity()?;
        self.write(IDENTITY, &identity)?;
        Ok(identity)
    }

    /// A damaged file counts as no peer: pairing again fixes it.
    pub fn paired(&self) -> Result<Option<Paired>> {
        self.read_or_default(PEER)
    }

    pub fn save_paired(&self, paired: Option<&Paired>) -> Result<()> {
        self.write(PEER, &paired)
    }

    /// The last port used, so that addresses known by the peer stay good.
    pub fn port(&self) -> Result<u16> {
        self.read_or_default(PORT)
    }

    pub fn save_port(&self, port: u16) -> Result<()> {
        self.write(PORT, &port)
    }

    pub fn read_or_default<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        match self.read(name) {
            Ok(value) => Ok(value.unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                eprintln!("{name} is damaged, starting over: {error}");
                Ok(T::default())
            }
            Err(error) => {
                eprintln!("{name}: {error}");
                Err(messages::NOT_READ.into())
            }
        }
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> io::Result<Option<T>> {
        match fs::read(self.0.join(name)) {
            Ok(data) => {
                Ok(Some(serde_json::from_slice(&data).map_err(|error| {
                    io::Error::new(io::ErrorKind::InvalidData, error)
                })?))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Works with no room left, when nothing can be written.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        match fs::remove_file(self.0.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub fn write<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        let data = serde_json::to_vec(value).map_err(not_saved)?;
        replace(&self.0, name, &data).map_err(not_saved)
    }
}

fn replace(folder: &Path, name: &str, data: &[u8]) -> io::Result<()> {
    let draft = folder.join(format!(".{name}.draft"));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&draft)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(&draft, folder.join(name))?;
    File::open(folder)?.sync_all()
}

fn not_saved(error: impl std::fmt::Display) -> String {
    eprintln!("private folder: {error}");
    messages::NOT_SAVED.into()
}
