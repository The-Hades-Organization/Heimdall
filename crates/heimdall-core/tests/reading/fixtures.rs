//! Synthetic saves and a temporary root to hold them.

use std::fs::{self, File, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use aes::Aes128;
use cbc::Encryptor;
use cbc::cipher::array::Array;
use cbc::cipher::{BlockModeEncrypt, KeyIvInit};
use heimdall_core::saves;
use heimdall_types::{Game, GameSaves, Save};

pub const FORMAT: i32 = 329;
pub const CHARACTERS: &str = "com.and.games505.TerrariaPaid/Players";
pub const WORLDS: &str = "com.and.games505.TerrariaPaid/Worlds";
pub const FARMS: &str = "com.chucklefish.stardewvalley/files/Saves";

/// Date of every file under the root, in milliseconds.
pub const SAVED_AT: u64 = 1_700_000_000_123;

/// The test's own folder, deleted at the end.
pub struct Root(PathBuf);

impl Root {
    pub fn new(test: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
        if folder.exists() {
            fs::remove_dir_all(&folder).unwrap();
        }
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    pub fn folder(&self, relative: &str) -> &Self {
        fs::create_dir_all(self.path(relative)).unwrap();
        self
    }

    pub fn write(&self, relative: &str, data: impl AsRef<[u8]>) -> &Self {
        self.write_at(relative, data, SAVED_AT)
    }

    pub fn write_at(&self, relative: &str, data: impl AsRef<[u8]>, date: u64) -> &Self {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_millis(date))
            .unwrap();
        self
    }

    pub fn permissions(&self, relative: &str, mode: u32) -> &Self {
        fs::set_permissions(self.path(relative), Permissions::from_mode(mode)).unwrap();
        self
    }

    pub fn game(&self, game: Game) -> GameSaves {
        let snapshot = saves::read(&self.0);
        snapshot.games.into_iter().find(|g| g.game == game).unwrap()
    }

    /// The game's only save.
    pub fn save(&self, game: Game) -> Save {
        let [save] = <[Save; 1]>::try_from(self.game(game).saves).unwrap();
        save
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("left behind {}: {error}", self.0.display());
        }
    }
}

pub fn text(value: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut rest = value.len();
    while rest >= 0x80 {
        data.push((rest & 0x7f) as u8 | 0x80);
        rest >>= 7;
    }
    data.push(rest as u8);
    data.extend(value);
    data
}

fn header(format: i32, file_type: u8, revision: u32) -> Vec<u8> {
    let mut data = format.to_le_bytes().to_vec();
    data.extend(b"relogic");
    data.push(file_type);
    data.extend(revision.to_le_bytes());
    data.extend([0; 8]);
    data
}

pub struct Character<'a> {
    pub format: i32,
    pub name: &'a [u8],
    pub difficulty: u8,
    pub ticks: i64,
}

impl Default for Character<'_> {
    fn default() -> Self {
        Self {
            format: FORMAT,
            name: b"Ada",
            difficulty: 0,
            ticks: 0,
        }
    }
}

impl Character<'_> {
    /// Up to the end of the played time.
    pub fn header(&self) -> Vec<u8> {
        let mut data = header(self.format, 3, 7);
        data.extend(text(self.name));
        data.push(self.difficulty);
        data.extend(self.ticks.to_le_bytes());
        data
    }

    pub fn plr(&self) -> Vec<u8> {
        let mut data = self.header();
        data.resize((data.len() + 100).next_multiple_of(16), 0xaa);
        encrypt(data)
    }
}

pub fn encrypt(mut data: Vec<u8>) -> Vec<u8> {
    let key: Vec<u8> = "h3y_gUyZ"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let key = <[u8; 16]>::try_from(key).unwrap();
    let (blocks, rest) = Array::slice_as_chunks_mut(&mut data);
    assert!(rest.is_empty());
    Encryptor::<Aes128>::new(&key.into(), &key.into()).encrypt_blocks(blocks);
    data
}

pub struct World<'a> {
    pub format: i32,
    pub file_type: u8,
    pub name: &'a [u8],
    pub mode: i32,
    pub height: i32,
    pub sections: u16,
    pub section_offset: i32,
}

impl Default for World<'_> {
    fn default() -> Self {
        Self {
            format: FORMAT,
            file_type: 2,
            name: b"Earth",
            mode: 0,
            height: 1200,
            sections: 11,
            section_offset: 0,
        }
    }
}

impl World<'_> {
    const ID: i32 = 123_456;

    /// Up to the end of the game mode.
    pub fn header(&self) -> Vec<u8> {
        const TILE_TYPES: u16 = 754;
        let mut data = header(self.format, self.file_type, 42);
        data.extend(self.sections.to_le_bytes());
        let frames = usize::from(TILE_TYPES).div_ceil(8);
        let first = data.len() + usize::from(self.sections) * 4 + 2 + frames;
        for _ in 0..self.sections {
            data.extend((first as i32 + self.section_offset).to_le_bytes());
        }
        data.extend(TILE_TYPES.to_le_bytes());
        data.extend(vec![0; frames]);
        data.extend(text(self.name));
        data.extend(text(b"seed"));
        data.extend([0; 8 + 16]);
        data.extend(Self::ID.to_le_bytes());
        data.extend([0; 16]);
        for field in [self.height, 4200, self.mode] {
            data.extend(field.to_le_bytes());
        }
        data
    }

    pub fn wld(&self) -> Vec<u8> {
        let mut data = self.header();
        data.extend([0xaa; 200]);
        data.push(1);
        data.extend(text(self.name));
        data.extend(Self::ID.to_le_bytes());
        data
    }
}

pub const MAIN_FILE: &str = "<?xml version=\"1.0\"?><SaveGame><player/></SaveGame>";

/// `SaveGameInfo` with decoys: the same fields nested, before and after.
pub const SUMMARY: &str = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<Farmer xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
<items><Item><name>Axe</name><money>1</money></Item></items>\
<name>Zoé</name><farmName>Sun &amp; Se&#97;</farmName>\
<friend><name>Other</name><farmName>Wrong</farmName></friend>\
<seasonForSaveGame>1</seasonForSaveGame>\
<dayOfMonthForSaveGame>28</dayOfMonthForSaveGame>\
<yearForSaveGame>3</yearForSaveGame>\
<gameVersion>1.6.15.3</gameVersion>\
<millisecondsPlayed>90000</millisecondsPlayed>\
<money>-5</money></Farmer>";
