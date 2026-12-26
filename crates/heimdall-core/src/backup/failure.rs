//! What can go wrong, in the words the person reads.

use std::io;

use heimdall_types::Game;

#[derive(Debug)]
pub enum Failure {
    /// Another call holds the store.
    Busy,
    StoreUnavailable,
    UnknownBackup,
    DamagedBackup,
    SaveNotFound,
    SaveChanged,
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
        has_backup: bool,
    },
    /// A previous restore died halfway and could not be undone.
    Interrupted(Game),
}

pub type Result<T> = std::result::Result<T, Failure>;

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

impl Failure {
    /// `action` completes "Não deu para ...".
    pub fn message(&self, action: &str) -> String {
        match self {
            Self::Busy => "Já há um backup ou uma restauração em andamento. Espere terminar e \
                           tente de novo."
                .into(),
            Self::StoreUnavailable => "Não deu para abrir a pasta de backups. Nada foi alterado. \
                                       Feche o Heimdall, abra de novo e repita."
                .into(),
            Self::UnknownBackup => "Esse backup não existe mais ou está danificado. Nada foi \
                                    alterado. Atualize a lista e escolha outro."
                .into(),
            Self::DamagedBackup => "Esse backup está danificado e não pode ser usado. Nada foi \
                                    alterado. Escolha outro backup."
                .into(),
            Self::SaveNotFound => "Esse save não está mais no celular. Nada foi alterado. \
                                   Atualize a lista de saves."
                .into(),
            Self::SaveChanged => "O save mudou durante a cópia. Nada foi alterado. Feche o jogo e \
                                  tente de novo."
                .into(),
            Self::SavesFolderMissing(game) => format!(
                "A pasta de saves do {} não existe neste celular. Nada foi alterado. Instale o \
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
                 Shizuku e tente de novo.",
                game.name()
            ),
            Self::Disk(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
                ) =>
            {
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
                 versão anterior é o backup mais recente desse save: restaure-a.",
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
                "Uma restauração do {} parou no meio, e o save pode estar incompleto. A versão \
                 anterior está na lista de backups: restaure-a.",
                game.name()
            ),
        }
    }
}
