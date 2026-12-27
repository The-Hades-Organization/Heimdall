//! A catalog indexed by save.

use std::collections::{HashMap, HashSet};

use heimdall_types::{Catalog, Game, Version};

/// The saves of one phone.
pub struct View {
    catalog: Catalog,
    positions: HashMap<String, usize>,
    /// Games with something listed, whose folder therefore exists.
    seen: HashSet<Game>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found<'a> {
    Exactly(&'a str),
    Nothing,
    /// It could not be read, or may exist without having been listed.
    Unknown,
}

impl View {
    pub fn new(catalog: Catalog) -> Self {
        let versions = catalog.versions.iter().chain(&catalog.untouched);
        Self {
            positions: versions
                .clone()
                .enumerate()
                .map(|(position, version)| (version.save.id.clone(), position))
                .collect(),
            seen: versions.map(|version| version.save.game).collect(),
            catalog,
        }
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn version(&self, save_id: &str) -> Option<&Version> {
        let position = *self.positions.get(save_id)?;
        let Catalog {
            versions,
            untouched,
            ..
        } = &self.catalog;
        let after = position.checked_sub(versions.len());
        Some(after.map_or_else(|| &versions[position], |after| &untouched[after]))
    }

    /// It is there, with nothing of the person inside.
    pub fn is_untouched(&self, save_id: &str) -> bool {
        let position = self.positions.get(save_id);
        position.is_some_and(|position| *position >= self.catalog.versions.len())
    }

    /// The fingerprint in place, as far as this phone can tell.
    pub fn look_up(&self, save_id: &str) -> Found<'_> {
        match self.version(save_id) {
            Some(version) => match &version.fingerprint {
                Some(fingerprint) => Found::Exactly(fingerprint),
                None => Found::Unknown,
            },
            None if Game::of_save(save_id).is_some_and(|game| self.is_complete(game)) => {
                Found::Nothing
            }
            None => Found::Unknown,
        }
    }

    pub fn is_complete(&self, game: Game) -> bool {
        self.catalog.complete.contains(&game)
    }

    /// The folder is there and could not be read whole.
    pub fn is_unread(&self, game: Game) -> bool {
        self.catalog.unread.contains(&game)
    }

    pub fn has_any_of(&self, game: Game) -> bool {
        self.seen.contains(&game)
    }
}
