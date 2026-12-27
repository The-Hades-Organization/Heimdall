//! Backups that travel: one made in the outbox to be sent, or one received in
//! the inbox to be put in place.

use std::io;
use std::path::Path;

use heimdall_types::{Game, Parcel, Restored};

use super::disk::Look;
use super::failure::Failure;
use super::fingerprint::{self, Expected};
use super::records::{Manifest, StoredFile};
use super::spot::Spot;
use super::vault::{Replacement, Vault, open_store, split, verify};
use crate::saves::folder::Folder;
use crate::saves::location::{Location, Part, is_plain_name};
use crate::saves::whole;

/// Hidden from the app until open to it.
const DRAFT: &str = ".heimdall-outbox";

/// The app reads and deletes parcels as another user.
const SHARED: Look = Look {
    shared: true,
    modified: None,
};

#[derive(Debug)]
pub enum Refusal {
    /// The save to be sent is cut short or lacks a file.
    IncompleteSave,
    MissingParcel,
    /// Not what the other phone sent, or not a whole save.
    DamagedParcel,
    /// Sent in place of the one asked for.
    OtherSave,
    Failed(Failure),
}

impl<E: Into<Failure>> From<E> for Refusal {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

type Result<T> = std::result::Result<T, Refusal>;

impl Vault<'_> {
    /// For this, the store is the outbox.
    pub fn stage(&self, save_id: &str) -> Result<Parcel> {
        let location = Location::parse(save_id).ok_or(Failure::SaveNotFound)?;
        self.require_closed(location.game())?;
        let spot = Spot::open(self.root, &location).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Failure::SaveNotFound,
            _ => error.into(),
        })?;
        if spot.lacks_a_file()? {
            return Err(Refusal::IncompleteSave);
        }
        self.make_outbox()?;
        let outbox = self.lock()?;
        for name in outbox.all_names()?.collect::<io::Result<Vec<_>>>()? {
            // One that cannot be deleted only takes up space until the next time.
            self.disk.remove(&outbox, &name).ok();
        }

        let (id, manifest) = self.copy_save(&outbox, &spot, SHARED, spot.is_in_pieces()?)?;
        let id = id.to_string();
        let parcel = self.describe(&outbox, &id, &location, &manifest);
        if parcel.is_err() {
            // The next one to be made clears it again.
            self.disk.remove(&outbox, id.as_bytes()).ok();
        }
        parcel
    }

    /// Whether a new [`Self::stage`] would copy the version `known`, which an earlier one
    /// copied whole. Changes nothing.
    pub fn is_still(&self, save_id: &str, known: &str) -> Result<bool> {
        let location = Location::parse(save_id).ok_or(Failure::SaveNotFound)?;
        self.require_closed(location.game())?;
        let spot = Spot::open(self.root, &location).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Failure::SaveNotFound,
            _ => error.into(),
        })?;
        if spot.is_in_pieces()? || spot.lacks_a_file()? {
            return Err(Refusal::IncompleteSave);
        }
        let found = fingerprint::in_place(&spot)?;
        // Opened in the meantime, it may be about to write a newer version.
        self.require_closed(location.game())?;
        Ok(found.as_deref() == Some(known))
    }

    fn describe(
        &self,
        outbox: &Folder,
        id: &str,
        location: &Location,
        manifest: &Manifest,
    ) -> Result<Parcel> {
        let folder = outbox.subfolder(id.as_bytes())?;
        if manifest.in_pieces || !is_whole(&folder, location, manifest) {
            return Err(Refusal::IncompleteSave);
        }
        // Opened during the copy, it may be about to write a newer version.
        self.require_closed(location.game())?;
        let mut size = 0_u64;
        for name in folder.names()? {
            let metadata = folder.metadata(&name?)?;
            let metadata = metadata.ok_or(io::Error::from(io::ErrorKind::NotFound))?;
            size = size.saturating_add(metadata.size);
        }
        Ok(Parcel {
            id: id.to_owned(),
            fingerprint: fingerprint::of(location, &manifest.files)?,
            size,
        })
    }

    /// Under its name only once open to the app, as a call may die in between.
    fn make_outbox(&self) -> std::result::Result<(), Failure> {
        let (parent, name) = split(self.store)?;
        if parent.metadata(name.as_bytes())?.is_some() {
            return Ok(());
        }
        self.disk.remove(&parent, DRAFT.as_bytes())?;
        self.disk.make_folder(&parent, DRAFT, true)?;
        Ok(self.disk.rename(&parent, DRAFT, name)?)
    }

    /// Deletes the parcel, whether it was put in place or refused, unless another
    /// call holds the store.
    pub fn install(
        &self,
        inbox: &Path,
        save_id: &str,
        parcel_id: &str,
        expected: Option<&str>,
    ) -> Result<Restored> {
        if !is_plain_name(parcel_id) {
            return Err(Refusal::MissingParcel);
        }
        let store = self.lock()?;
        let inbox = open_store(inbox).map_err(missing_or_failed)?;
        let result = inbox
            .subfolder(parcel_id.as_bytes())
            .map_err(missing_or_failed)
            .and_then(|parcel| self.install_from(store, parcel, save_id, expected));
        // The app clears its inbox too.
        self.disk.remove(&inbox, parcel_id.as_bytes()).ok();
        result
    }

    fn install_from(
        &self,
        store: Folder,
        source: Folder,
        save_id: &str,
        expected: Option<&str>,
    ) -> Result<Restored> {
        let (manifest, location) = read_whole(&source, save_id)?;
        let replacement = Replacement {
            source,
            manifest,
            location,
            id: None,
            expected: Expected::Exactly(expected),
        };
        Ok(self.put_in_place(store, replacement)?)
    }
}

/// What [`Vault::install`] demands of a parcel, for whoever can still ask for another.
/// Looks at nothing outside it.
///
/// Says which version it is, from the content itself.
pub fn check(inbox: &Path, save_id: &str, parcel_id: &str) -> Result<String> {
    if !is_plain_name(parcel_id) {
        return Err(Refusal::MissingParcel);
    }
    let source = open_store(inbox)
        .and_then(|inbox| inbox.subfolder(parcel_id.as_bytes()))
        .map_err(missing_or_failed)?;
    let (manifest, location) = read_whole(&source, save_id)?;
    verify(&source, &manifest)?;
    Ok(fingerprint::of(&location, &manifest.files)?)
}

/// Everything but whether the content is the one that the manifest describes.
fn read_whole(source: &Folder, save_id: &str) -> Result<(Manifest, Location)> {
    // The summary of the save in it is what the other phone says, and goes unused.
    let (manifest, location) = Manifest::read(source).map_err(|_| Refusal::DamagedParcel)?;
    if manifest.save.id != save_id {
        return Err(Refusal::OtherSave);
    }
    if manifest.in_pieces || !is_whole(source, &location, &manifest) {
        return Err(Refusal::DamagedParcel);
    }
    Ok((manifest, location))
}

fn missing_or_failed(error: io::Error) -> Refusal {
    match error.kind() {
        io::ErrorKind::NotFound => Refusal::MissingParcel,
        _ => error.into(),
    }
}

fn is_whole(folder: &Folder, location: &Location, manifest: &Manifest) -> bool {
    if !manifest.fallbacks.is_empty() {
        return false;
    }
    let open = |wanted: &Part| {
        let is_wanted = |file: &StoredFile| file.part == *wanted;
        let index = manifest.files.iter().position(is_wanted)?;
        folder.file(index.to_string().as_bytes()).ok()
    };
    let kind = location.kind();
    let files = manifest.files.iter().enumerate();
    let inside = files.filter(|(_, file)| matches!(file.part, Part::Inside(_)));
    let inside = inside.map(|(index, _)| folder.file(index.to_string().as_bytes()));
    whole::check(kind, open(&Part::Main), open(&Part::Summary)).is_ok()
        && whole::check_inside(kind, inside).is_ok()
}

impl Refusal {
    /// The person may read these on the other phone, so none says "this phone".
    pub fn message_for_stage(&self) -> String {
        match self {
            Self::IncompleteSave => "O save está incompleto e não foi copiado. Nada foi alterado. \
                                     Abra-o no jogo ou restaure um backup dele."
                .into(),
            Self::Failed(Failure::StoreUnavailable) => {
                "Não deu para preparar o envio do save. Nada foi alterado. Feche o Heimdall, abra \
                 de novo e repita."
                    .into()
            }
            Self::MissingParcel | Self::DamagedParcel | Self::OtherSave => DAMAGED.into(),
            Self::Failed(failure) => failure.message("copiar o save"),
        }
    }

    pub fn open_game(&self) -> Option<Game> {
        match self {
            Self::Failed(failure) => failure.open_game(),
            Self::IncompleteSave | Self::MissingParcel | Self::DamagedParcel | Self::OtherSave => {
                None
            }
        }
    }

    /// Whether the save is surely as it was before the installation was asked for.
    pub fn keeps_the_save(&self) -> bool {
        match self {
            Self::Failed(failure) => failure.keeps_the_save(),
            Self::IncompleteSave | Self::MissingParcel | Self::DamagedParcel | Self::OtherSave => {
                true
            }
        }
    }

    pub fn message_for_install(&self) -> String {
        match self {
            Self::MissingParcel => "O save recebido não está mais no celular. Nada foi alterado. \
                                    Sincronize de novo."
                .into(),
            Self::OtherSave => "O save recebido não é o que foi pedido. Nada foi alterado. \
                                Atualize o Heimdall nos dois celulares e sincronize de novo."
                .into(),
            Self::IncompleteSave
            | Self::DamagedParcel
            | Self::Failed(
                Failure::DamagedBackup | Failure::UnknownBackup | Failure::IncompleteBackup,
            ) => DAMAGED.into(),
            Self::Failed(Failure::NamesCollide) => {
                "O save recebido e o atual têm arquivos com o mesmo nome, mudando só maiúsculas e \
                 minúsculas. Nada foi alterado."
                    .into()
            }
            Self::Failed(Failure::Pending(game, _)) => format!(
                "Uma cópia anterior do {} não terminou, e o save pode estar incompleto. Não abra o \
                 jogo. Sincronize de novo.",
                game.name()
            ),
            Self::Failed(Failure::SaveChanged) => {
                "O save que seria substituído mudou depois da comparação. Nada foi alterado. Feche \
                 o jogo e sincronize de novo."
                    .into()
            }
            Self::Failed(Failure::Undone) => {
                "A cópia falhou no meio, e o save voltou a ficar como \
                                              estava. Sincronize de novo."
                    .into()
            }
            Self::Failed(Failure::NotUndone {
                game,
                has_backup: true,
            }) => format!(
                "A cópia falhou no meio, e o save pode estar incompleto. Não abra o {}. A versão \
                 anterior está na lista de backups: restaure-a.",
                game.name()
            ),
            Self::Failed(Failure::NotUndone {
                game,
                has_backup: false,
            }) => format!(
                "A cópia falhou no meio, e o save pode estar incompleto. Não abra o {}. Sincronize \
                 de novo.",
                game.name()
            ),
            Self::Failed(failure) => failure.message("instalar o save recebido"),
        }
    }
}

const DAMAGED: &str = "O save recebido está incompleto ou danificado. Nada foi alterado. \
                       Sincronize de novo.";
