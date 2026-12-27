//! The files on the shelf, and the checks on what comes from there: anybody with the
//! account may have written them.

use std::collections::HashSet;
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use heimdall_types::{Game, Peer, Save};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::history::MAX_KNOWN;

/// Changes when an older app could take a file for what it is not.
const FORMAT: u32 = 1;
/// The format is in the name too, so that other files are not even read.
const PREFIX: &str = "heimdall1";

/// Of all the files of a save. Far above any real one, and all of it goes through memory.
pub const MAX_CONTENT: u64 = 64 * 1024 * 1024;
pub const MAX_MANIFEST: u64 = 2 * 1024 * 1024;
const MAX_FILES: usize = 4096;
const MAX_FILE_NAME: usize = 255;
const MAX_ID: usize = 512;
const MAX_SAVE_NAME: usize = 4096;
const MAX_PHONE_NAME: usize = 64;
const MAX_FINGERPRINT: usize = 128;
/// Of the numbers that JavaScript represents exactly.
const MAX_NUMBER: u64 = (1 << 53) - 1;
/// On a real world of Terraria, more is slower and saves little.
const LEVEL: u32 = 4;

/// One file of a parcel, whose content is checked again by whoever installs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub content: Vec<u8>,
}

/// A whole version, out of the shelf.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    /// Who sent it.
    pub phone: Peer,
    pub save: Save,
    pub fingerprint: String,
    /// Versions that this one surely came after.
    pub ancestors: Vec<String>,
    pub files: Vec<File>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub phone: Peer,
    /// Grows with each version that this phone sends. Only tells its own apart.
    pub number: u64,
    pub save: Save,
    pub fingerprint: String,
    pub ancestors: Vec<String>,
    pub files: Vec<FileInfo>,
    /// Of the file with the content.
    pub packed: u64,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub size: u64,
    pub digest: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Content,
    Version,
}

/// Name of a file on the shelf. The two of a version share the tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub kind: Kind,
    pub phone: String,
    pub tag: String,
}

impl Name {
    pub fn text(&self) -> String {
        let kind = match self.kind {
            Kind::Content => "content",
            Kind::Version => "version",
        };
        format!("{PREFIX}-{kind}-{}-{}", self.phone, self.tag)
    }

    /// Whether it is of Heimdall, even of one that this one does not understand.
    pub fn is_ours(text: &str) -> bool {
        text.starts_with("heimdall")
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('-');
        if parts.next()? != PREFIX {
            return None;
        }
        let kind = match parts.next()? {
            "content" => Kind::Content,
            "version" => Kind::Version,
            _ => return None,
        };
        let (phone, tag) = (parts.next()?, parts.next()?);
        let is_valid = is_hex(phone) && is_hex(tag) && parts.next().is_none();
        is_valid.then(|| Self {
            kind,
            phone: phone.into(),
            tag: tag.into(),
        })
    }
}

fn is_hex(text: &str) -> bool {
    let is_digit = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    (1..=64).contains(&text.len()) && text.bytes().all(is_digit)
}

pub fn digest(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `None` if it is too much for this way.
pub fn pack(package: &Package, number: u64) -> Option<(Manifest, Vec<u8>)> {
    let mut files: Vec<_> = package.files.iter().collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    let mut packer = DeflateEncoder::new(Vec::new(), Compression::new(LEVEL));
    for file in &files {
        packer.write_all(&file.content).ok()?;
    }
    let content = packer.finish().ok()?;
    let manifest = Manifest {
        format: FORMAT,
        phone: Peer {
            id: package.phone.id.clone(),
            name: clean_name(&package.phone.name),
        },
        number,
        save: package.save.clone(),
        fingerprint: package.fingerprint.clone(),
        ancestors: package.ancestors.iter().take(MAX_KNOWN).cloned().collect(),
        files: files
            .into_iter()
            .map(|file| FileInfo {
                name: file.name.clone(),
                size: file.content.len() as u64,
                digest: digest(&file.content),
            })
            .collect(),
        packed: content.len() as u64,
        digest: digest(&content),
    };
    let is_small = serde_json::to_vec(&manifest).ok()?.len() as u64 <= MAX_MANIFEST;
    (is_small && is_valid(&manifest)).then_some((manifest, content))
}

/// `None` for whatever is not a manifest that this app understands, of the phone that the
/// name says.
pub fn read(data: &[u8], name: &Name) -> Option<Manifest> {
    let mut manifest: Manifest = serde_json::from_slice(data).ok()?;
    manifest.phone.name = clean_name(&manifest.phone.name);
    (manifest.phone.id == name.phone && is_valid(&manifest)).then_some(manifest)
}

/// `None` unless every file is the one announced.
pub fn unpack(manifest: Manifest, content: &[u8]) -> Option<Package> {
    if content.len() as u64 != manifest.packed || digest(content) != manifest.digest {
        return None;
    }
    let mut unpacker = DeflateDecoder::new(content);
    let mut files = Vec::new();
    for info in manifest.files {
        // Grows with what comes, and not with what was announced.
        let mut file = Vec::new();
        let mut part = unpacker.by_ref().take(info.size);
        part.read_to_end(&mut file).ok()?;
        if file.len() as u64 != info.size || digest(&file) != info.digest {
            return None;
        }
        files.push(File {
            name: info.name,
            content: file,
        });
    }
    if unpacker.read(&mut [0]).ok()? != 0 {
        return None;
    }
    Some(Package {
        phone: manifest.phone,
        save: manifest.save,
        fingerprint: manifest.fingerprint,
        ancestors: manifest.ancestors,
        files,
    })
}

fn is_valid(manifest: &Manifest) -> bool {
    let save = &manifest.save;
    let mut names = HashSet::new();
    let mut total = 0_u64;
    manifest.format == FORMAT
        && is_hex(&manifest.phone.id)
        && save.id.len() <= MAX_ID
        && !save.id.contains(char::is_control)
        && game_of(&save.id) == Some(save.game)
        && save.name.len() <= MAX_SAVE_NAME
        && [save.saved_at, save.size, manifest.number, manifest.packed]
            .iter()
            .all(|number| *number <= MAX_NUMBER)
        && is_fingerprint(&manifest.fingerprint)
        && manifest.ancestors.len() <= MAX_KNOWN
        && manifest.ancestors.iter().all(|old| is_fingerprint(old))
        && !manifest.ancestors.contains(&manifest.fingerprint)
        && (1..=MAX_FILES).contains(&manifest.files.len())
        && manifest.files.iter().all(|file| {
            total = total.saturating_add(file.size);
            // The shared storage of Android ignores case.
            is_plain_name(&file.name) && names.insert(file.name.to_lowercase())
        })
        && total <= MAX_CONTENT
        // What does not compress grows a little.
        && manifest.packed <= MAX_CONTENT + MAX_CONTENT / 100
}

fn game_of(save_id: &str) -> Option<Game> {
    match save_id.split_once('/')?.0 {
        "stardew" => Some(Game::Stardew),
        "terraria" => Some(Game::Terraria),
        _ => None,
    }
}

fn is_plain_name(name: &str) -> bool {
    (1..=MAX_FILE_NAME).contains(&name.len())
        && !name.starts_with('.')
        && !name.contains(|c: char| c == '/' || c == '\\' || c.is_control())
}

fn is_fingerprint(fingerprint: &str) -> bool {
    (1..=MAX_FINGERPRINT).contains(&fingerprint.len())
        && fingerprint.bytes().all(|byte| byte.is_ascii_graphic())
}

fn clean_name(name: &str) -> String {
    let words = name.split(|c: char| c.is_control() || c.is_whitespace());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let name: String = words.join(" ").chars().take(MAX_PHONE_NAME).collect();
    if name.is_empty() {
        "Android".into()
    } else {
        name
    }
}
