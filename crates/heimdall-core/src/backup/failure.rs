//! What can go wrong, in the words the person reads.

use std::io;

use heimdall_types::Game;

use super::STORE;

#[derive(Debug)]
pub enum Failure {
    /// Another call holds the store.
    Busy,
    StoreUnavailable,
    UnknownBackup,
    DamagedBackup,
    /// A copy of a save that had already lost its main file.
    IncompleteBackup,
    /// Names that the phone's storage would take for the same file.
    NamesCollide,
    SaveNotFound,
    /// Without its main file, the save cannot be declared good.
    IncompleteSave,
    SaveChanged,
    /// Its files have more names than a restore could write down.
    TooManyNames,
    SavesFolderMissing(Game),
    GameOpen(Game),
    GameUnknown(Game),
    /// The disk refused something before the save was touched.
    Disk(io::Error),
    /// Failed halfway, with the previous version back in place.
    Undone,
    /// Failed halfway, and the previous version, if any, is only in the backups.
    NotUndone {
        game: Game,
        /// Whether there is one to restore.
        has_backup: bool,
    },
    /// A previous restore died halfway and could not be undone.
    Interrupted(Game),
    /// It changed nothing, but what is in place is a save in pieces.
    OverPieces(Box<Self>),
    /// A previous restore was finished or undone just now, but this one failed.
    Settled(Game),
    /// A previous restore died halfway, and the disk refused to finish or undo it.
    Pending(
        Game,
        #[expect(dead_code, reason = "only reaches the log, through Debug")] io::Error,
    ),
}

pub type Result<T> = std::result::Result<T, Failure>;

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

impl Failure {
    /// Whether the save is surely as it was before the restore was asked for.
    pub fn keeps_the_save(&self) -> bool {
        match self {
            // What holds the store may be another restore of the same save.
            Self::Busy
            | Self::NotUndone { .. }
            | Self::OverPieces(_)
            | Self::Interrupted(_)
            | Self::Settled(_)
            | Self::Pending(..) => false,
            Self::StoreUnavailable
            | Self::UnknownBackup
            | Self::DamagedBackup
            | Self::IncompleteBackup
            | Self::NamesCollide
            | Self::SaveNotFound
            | Self::IncompleteSave
            | Self::SaveChanged
            | Self::TooManyNames
            | Self::SavesFolderMissing(_)
            | Self::GameOpen(_)
            | Self::GameUnknown(_)
            | Self::Disk(_)
            | Self::Undone => true,
        }
    }

    /// The game that has to be closed first. Nothing was changed because of it.
    pub fn open_game(&self) -> Option<Game> {
        match self {
            Self::GameOpen(game) => Some(*game),
            Self::OverPieces(failure) => failure.open_game(),
            _ => None,
        }
    }

    /// The game this failure, found while recovering, leaves with a restore pending.
    pub fn pending_game(&self) -> Option<Game> {
        match self {
            Self::GameOpen(game)
            | Self::GameUnknown(game)
            | Self::NotUndone { game, .. }
            | Self::Interrupted(game)
            | Self::Pending(game, _) => Some(*game),
            Self::OverPieces(failure) => failure.pending_game(),
            Self::Busy
            | Self::StoreUnavailable
            | Self::UnknownBackup
            | Self::DamagedBackup
            | Self::IncompleteBackup
            | Self::NamesCollide
            | Self::SaveNotFound
            | Self::IncompleteSave
            | Self::SaveChanged
            | Self::TooManyNames
            | Self::SavesFolderMissing(_)
            | Self::Disk(_)
            | Self::Settled(_)
            | Self::Undone => None,
        }
    }

    /// For when the backups of an earlier version could not all be brought over.
    pub fn message_for_adoption(&self) -> String {
        match self {
            Self::Disk(error) if is_full(error) => {
                "Falta espaço no celular para mudar os backups antigos de pasta. Nenhum backup foi \
                 apagado. Libere espaço e tente de novo."
                    .into()
            }
            Self::Disk(_) => "Não deu para mudar os backups antigos de pasta. Nenhum backup foi \
                              apagado. Tente de novo."
                .into(),
            failure => failure.message("mudar os backups antigos de pasta"),
        }
    }

    /// `action` completes "Não deu para ...".
    pub fn message(&self, action: &str) -> String {
        match self {
            Self::Busy => "Já há um backup ou uma restauração em andamento. Espere terminar e \
                           tente de novo."
                .into(),
            Self::StoreUnavailable => format!(
                "Não deu para abrir a pasta de backups, {}. Se houver um arquivo com um desses \
                 nomes no lugar da pasta, mude o nome dele e tente de novo.",
                STORE.trim_start_matches("/sdcard/")
            ),
            Self::UnknownBackup => "Esse backup não existe mais ou está danificado. Nada foi \
                                    alterado. Atualize a lista e escolha outro."
                .into(),
            Self::DamagedBackup => "Esse backup está danificado e não pode ser usado. Nada foi \
                                    alterado. Escolha outro backup."
                .into(),
            Self::IncompleteBackup => {
                "Falta o arquivo principal nesse backup, e o jogo não abriria o \
                                       save. Nada foi alterado. Escolha outro backup."
                    .into()
            }
            Self::NamesCollide => {
                "Esse backup e o save atual têm arquivos com o mesmo nome, mudando \
                                   só maiúsculas e minúsculas. Nada foi alterado. Escolha outro \
                                   backup."
                    .into()
            }
            Self::SaveNotFound => "Esse save não está mais no celular. Nada foi alterado. \
                                   Atualize a lista de saves."
                .into(),
            Self::IncompleteSave => {
                "Falta o arquivo principal deste save, e o jogo não o abriria. Restaure um backup \
                 dele ou apague-o no jogo."
                    .into()
            }
            Self::OverPieces(failure) => still_in_pieces(&failure.message(action)),
            Self::SaveChanged => "O save mudou durante a cópia. Nada foi alterado. Feche o jogo e \
                                  tente de novo."
                .into(),
            Self::TooManyNames => {
                "Este save tem arquivos demais para o Heimdall copiar e depois trazer de volta. \
                 Nada foi alterado."
                    .into()
            }
            Self::SavesFolderMissing(game) => format!(
                "Falta a pasta de saves do {}. Nada foi alterado. Instale o \
                 jogo, abra-o uma vez e tente de novo.",
                game.name()
            ),
            Self::GameOpen(game) => format!(
                "O {} está aberto. Nada foi alterado. Feche o jogo, tire-o da lista de apps \
                 recentes e tente de novo.",
                game.name()
            ),
            Self::GameUnknown(game) => format!(
                "Não deu para confirmar que o {} está fechado. Nada foi alterado. Reinicie o \
                 celular e tente de novo.",
                game.name()
            ),
            Self::Disk(error) if is_full(error) => {
                "Falta espaço no celular. Nada foi alterado. Libere espaço e tente de novo.".into()
            }
            Self::Disk(_) => {
                format!("Não deu para {action}. Nada foi alterado. Tente de novo.")
            }
            Self::Undone => "A restauração falhou no meio, e o save voltou a ficar como estava. \
                             Tente de novo."
                .into(),
            Self::NotUndone {
                game,
                has_backup: true,
            } => format!(
                "A restauração falhou no meio, e o save pode estar incompleto. Não abra o {}. A \
                 versão anterior está na lista de backups: restaure-a.",
                game.name()
            ),
            Self::NotUndone {
                game,
                has_backup: false,
            } => format!(
                "A restauração falhou no meio, e o save pode estar incompleto. Não abra o {}. \
                 Tente restaurar de novo.",
                game.name()
            ),
            Self::Interrupted(game) => format!(
                "Uma restauração do {} parou no meio, e o save pode estar incompleto. Não abra o \
                 jogo. Na lista de saves, restaure um backup dele ou diga que ele está certo.",
                game.name()
            ),
            Self::Settled(game) => format!(
                "Uma restauração anterior do {} tinha parado no meio e foi resolvida agora, mas a \
                 nova falhou. Confira o save na lista e tente de novo.",
                game.name()
            ),
            Self::Pending(game, _) => format!(
                "Uma restauração anterior do {} não terminou, e o save pode estar incompleto. Não \
                 abra o jogo. Tente de novo.",
                game.name()
            ),
        }
    }
}

/// Beside a save in pieces, "nothing changed" would pass for "all is well".
pub fn still_in_pieces(message: &str) -> String {
    const STATE: &str = "O save continua incompleto.";
    let told = message.replace("Nada foi alterado.", STATE);
    if told.contains(STATE) {
        told
    } else {
        format!("{told} {STATE}")
    }
}

fn is_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}
