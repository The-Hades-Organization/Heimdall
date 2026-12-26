//! Whether a save may still be in the pieces a dead restore left.

use std::io;
use std::path::Path;

use heimdall_types::Game;

use super::disk::Look;
use super::failure::{Failure, Result};
use super::records::Journal;
use super::replace::{Hopeless, Unsettled};
use super::spot::{self, Spot};
use super::vault::{Vault, find_copy, hold, open_store};
use crate::saves::folder::Folder;
use crate::saves::location::{Location, Part};

/// When `false`, the files in place may belong to two versions. In doubt, `false`.
pub fn is_settled(root: &Path, store: &Path, save_id: &str) -> bool {
    let Some(location) = Location::parse(save_id) else {
        return false;
    };
    let is_untouched = match open_store(store) {
        Ok(store) => is_untouched(&store, &location),
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    };
    is_untouched && matches!(is_in_pieces(root, &location), Ok(false))
}

/// Games with a restore that may be halfway. In doubt, they are here. Changes nothing.
pub fn unsettled(root: &Path, stores: &[&Path]) -> Vec<Game> {
    let has_journal = |store: &Path, game| match open_store(store) {
        Ok(store) => !matches!(Journal::exists(&store, game), Ok(false)),
        Err(error) => !matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ),
    };
    let mut games = Game::ALL.to_vec();
    games.retain(|game| {
        stores.iter().any(|store| has_journal(store, *game)) || has_pieces(root, *game)
    });
    games
}

/// Ids of the saves left in pieces, or about to be settled. A journal that cannot be read
/// says nothing here, though its game is in [`unsettled`].
pub fn unsettled_saves(root: &Path, stores: &[&Path]) -> Vec<String> {
    let mut ids = Vec::new();
    for game in Game::ALL {
        let named = stores.iter().filter_map(|store| {
            let (_, location) = Journal::read(&open_store(store).ok()?, game).ok()?;
            Some(location.id())
        });
        ids.extend(named);
        let remains = spot::remains(root, game).into_iter();
        ids.extend(
            remains
                .filter(|r| r.is_in_pieces)
                .map(|r| r.spot.location.id()),
        );
    }
    ids.sort();
    ids.dedup();
    ids
}

/// Whether any save of the game was left in pieces with no journal in the store to tell.
pub fn has_pieces(root: &Path, game: Game) -> bool {
    spot::remains(root, game).iter().any(|r| r.is_in_pieces)
}

pub fn is_in_pieces(root: &Path, location: &Location) -> io::Result<bool> {
    match Spot::open(root, location) {
        Ok(spot) => spot.is_in_pieces(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn is_untouched(store: &Folder, location: &Location) -> bool {
    match Journal::exists(store, location.game()) {
        Ok(false) => true,
        Ok(true) => {
            Journal::read(store, location.game()).is_ok_and(|(_, pending)| pending != *location)
        }
        Err(_) => false,
    }
}

impl Vault<'_> {
    pub fn settle_save(&self, save_id: &str) -> Result<()> {
        let location = Location::parse(save_id).ok_or(Failure::SaveNotFound)?;
        self.settle_only(&location)
            .map_err(|failure| self.with_pieces_in_mind(&location, failure))
    }

    fn settle_only(&self, location: &Location) -> Result<()> {
        let game = location.game();
        let store = match open_store(self.store) {
            Ok(store) => {
                hold(&store)?;
                Some(store)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(_) => return Err(Failure::StoreUnavailable),
        };
        let has_journal = store.as_ref().is_some_and(|s| !is_untouched(s, location));
        if has_journal || self.has_solvable_remains(game, Some(location)) {
            let store = store.map_or_else(|| self.lock(), Ok)?;
            let (_, unsettled) = self.settle_each(&store, game, |_| Hopeless::Leave);
            for Unsettled { save, failure } in unsettled {
                if save.is_none_or(|save| save == *location) {
                    return Err(failure);
                }
            }
        }
        if is_in_pieces(self.root, location)? {
            return Err(Failure::Interrupted(game));
        }
        Ok(())
    }

    /// The person opened the game and says that the save in place is good: from here on it
    /// is one, whatever a restore left around it. Dying at any point loses nothing, and it
    /// can be asked for again.
    pub fn accept(&self, save_id: &str) -> Result<()> {
        let location = Location::parse(save_id).ok_or(Failure::SaveNotFound)?;
        self.accept_in_place(&location)
            .map_err(|failure| self.with_pieces_in_mind(&location, failure))
    }

    fn accept_in_place(&self, location: &Location) -> Result<()> {
        let game = location.game();
        let store = self.lock()?;
        self.require_closed(game)?;
        let (_, unsettled) = self.settle_each(&store, game, |_| Hopeless::Forget);
        for Unsettled { save, failure } in unsettled {
            // Forgotten, it left the mark that is about to go.
            if save.is_none_or(|save| save == *location)
                && !matches!(failure, Failure::Interrupted(_))
            {
                return Err(failure);
            }
        }
        let spot = Spot::open(self.root, location).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Failure::SaveNotFound,
            _ => error.into(),
        })?;
        if !spot.is_in_pieces()? {
            return Ok(());
        }
        if !spot.parts()?.contains_key(&Part::Main) {
            return Err(Failure::IncompleteSave);
        }
        let (kept, _) = match find_copy(&store, &spot, false)? {
            Some(copy) => copy,
            None => self.copy_save(&store, &spot, Look::default(), false)?,
        };
        // Opened meanwhile, it may be writing something else.
        self.require_closed(game)?;
        spot.clear(&self.disk)?;
        if !self.has_solvable_remains(game, None) {
            // What is left next to the main file of a character is hidden, and nobody's.
            spot.sweep(&self.disk).ok();
        }
        self.prune(&store, location, &[kept]);
        Ok(())
    }
}
