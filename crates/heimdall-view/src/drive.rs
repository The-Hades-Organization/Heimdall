//! What the screen of Google Drive says.

use heimdall_types::{CloudAuto, CloudVersion, DriveTrouble, Game, Standing};

use crate::text::Moment;

pub const TITLE: &str = "Google Drive";
pub const INTRO: &str = "Guarde uma cópia dos saves no seu Drive e traga para outro celular \
     quando quiser, mesmo com este desligado.";
/// What the person has to know before signing in.
pub const FACTS: [&str; 3] = [
    "É opcional. A cópia direta entre os celulares continua funcionando sem conta.",
    "Os saves vão sem criptografia. Quem entrar na sua conta Google consegue ler.",
    "Desconectar o Heimdall nas configurações do Drive apaga essas cópias, e elas não voltam.",
];
pub const SIGN_IN: &str = "Entrar com o Google";
pub const SIGN_OUT: &str = "Sair da conta";
pub const SIGN_OUT_NOTE: &str = "Sair vale só para este celular. As cópias continuam no Drive.";
pub const SEND: &str = "Enviar agora";
pub const SENDING: &str = "Enviando";
pub const SENT: &str = "Já está no Drive";
pub const NOTHING_TO_SEND: &str = "Nenhum save encontrado neste celular.";
/// The app was closed in the middle.
pub const SEND_CUT: &str = "O último envio parou antes do fim, porque o Heimdall foi fechado. \
     O que já foi enviado continua no Drive. Envie de novo.";
/// After [`not_all_sent`].
pub const NOT_READ: &str = "Atualize a lista de saves e envie de novo.";
pub const AUTO: &str = "Enviar depois de jogar";
pub const AUTO_SUPPORT: &str = "Com o app fechado, no Wi-Fi e com o jogo fechado. Para isso, o \
     Heimdall liga a Depuração por Wi-Fi e a deixa ligada. Trazer continua sendo só com um toque.";
pub const AUTO_REFUSED: &str = "Nada está sendo enviado: o Android não deixou ligar a Depuração \
     por Wi-Fi nesta rede. Ligue-a nas Opções do desenvolvedor e permita sempre nesta rede.";
/// What leaves Drive by itself.
pub const KEPT: &str = "De cada save, o Drive guarda pelo menos as 3 últimas versões de cada \
     celular. As mais antigas só saem quando o Heimdall vê que a mais nova é continuação delas.";
pub const BRING: &str = "Trazer";
pub const LIST: &str = "No Drive";
pub const EMPTY: &str = "Nenhum save no Drive ainda.";
pub const RETRY: &str = "Tentar de novo";
/// The question itself is on the main screen, as with any version that arrives.
pub const BROUGHT: &str = "Versão recebida. Escolha se quer usar.";
pub const SAME: &str = "Este celular já tem essa versão.";

/// Why nothing goes by itself, although the person wants it.
pub fn auto_problem(auto: &CloudAuto) -> Option<String> {
    if !auto.on {
        return None;
    }
    if auto.refused {
        return Some(AUTO_REFUSED.into());
    }
    let reason = auto.failure.as_ref()?;
    Some(format!("O último envio automático não deu certo. {reason}"))
}

/// Which phone sent it, and when.
pub fn support(version: &CloudVersion, sent: Moment, now: Moment) -> String {
    let phone = if version.is_mine {
        "Este celular"
    } else {
        &version.phone.name
    };
    format!("{phone}, {}", sent.short(now))
}

/// The one in place has nothing to bring.
pub fn can_bring(version: &CloudVersion) -> bool {
    version.standing != Standing::Same
}

/// About files that cannot be read.
pub fn unread_note(count: u32) -> Option<String> {
    match count {
        0 => None,
        1 => Some("Há 1 arquivo que esta versão do Heimdall não consegue ler.".into()),
        n => Some(format!(
            "Há {n} arquivos que esta versão do Heimdall não consegue ler."
        )),
    }
}

/// `failed` is how many of the saves did not go, with the reason of the first.
/// Of the folders that could not be read, nobody knows how many saves are missing.
pub fn folder_not_sent(games: &[Game], is_any_sent: bool) -> String {
    let names: Vec<_> = games.iter().map(|game| game.name()).collect();
    let names = names.join(" e ");
    let start = if is_any_sent {
        "Só uma parte foi enviada."
    } else {
        "Nada foi enviado."
    };
    format!("{start} Não deu para ler todos os saves de {names}. Feche o jogo e tente de novo.")
}

pub fn not_all_sent(failed: usize, reason: &str) -> String {
    match failed {
        1 => format!("1 save não foi enviado. {reason}"),
        n => format!("{n} saves não foram enviados. {reason}"),
    }
}

/// By game, in the order of the main screen. Inside each, as they came.
pub fn by_game(versions: &[CloudVersion]) -> Vec<(Game, Vec<CloudVersion>)> {
    let of = |game| {
        let mut list = versions.to_vec();
        list.retain(|version: &CloudVersion| version.save.game == game);
        (game, list)
    };
    let mut groups: Vec<_> = Game::ALL.into_iter().map(of).collect();
    groups.retain(|(_, list)| !list.is_empty());
    groups
}

/// What went wrong and what to do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub title: &'static str,
    pub reason: String,
    /// The way out is the screen of Google, not the same thing again.
    pub signs_in: bool,
}

pub fn problem(trouble: &DriveTrouble) -> Problem {
    let (title, reason) = match trouble {
        DriveTrouble::NeedsPerson => (
            "Entre de novo no Google",
            "O acesso ao Drive venceu ou foi retirado.",
        ),
        DriveTrouble::Refused => (
            "O acesso não foi permitido",
            "Entre de novo e aceite o acesso ao Drive na tela do Google.",
        ),
        DriveTrouble::NoServices => (
            "Falta o Google Play Services",
            "Instale ou atualize o Google Play Services. Sem ele, use a cópia direta.",
        ),
        DriveTrouble::Offline => ("Sem internet", "Conecte o celular e tente de novo."),
        DriveTrouble::NotSetUp => (
            "O Google não reconheceu o Heimdall",
            "Se o Heimdall acabou de ser instalado, tente de novo mais tarde. Se continuar, procure uma atualização.",
        ),
        DriveTrouble::Told(reason) => ("Não deu certo", reason.as_str()),
        DriveTrouble::Failed => (
            "Não deu certo",
            "Os saves deste celular não mudaram. Tente de novo.",
        ),
    };
    Problem {
        title,
        reason: reason.into(),
        signs_in: matches!(trouble, DriveTrouble::NeedsPerson | DriveTrouble::Refused),
    }
}

#[cfg(test)]
mod tests {
    use heimdall_types::{Peer, Save, SaveKind};

    use super::*;

    fn version(game: Game, id: &str) -> CloudVersion {
        CloudVersion {
            id: id.into(),
            phone: Peer {
                id: "b".into(),
                name: "Galaxy A54".into(),
            },
            is_mine: false,
            is_latest: true,
            save: Save {
                id: "cambuca".into(),
                game,
                kind: SaveKind::World,
                name: "Cambucá".into(),
                saved_at: 1,
                size: 1,
                details: None,
                warning: None,
            },
            fingerprint: id.into(),
            sent_at: 1,
            standing: Standing::News,
        }
    }

    #[test]
    fn the_list_goes_by_game() {
        let [first, second] = Game::FIRST;
        let versions = [
            version(second, "1"),
            version(first, "2"),
            version(second, "3"),
        ];
        let groups = by_game(&versions);
        assert_eq!(groups[0].0, first);
        let ids: Vec<_> = groups[1].1.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["1", "3"]);
        assert_eq!(by_game(&versions[..1]).len(), 1);
    }

    #[test]
    fn the_version_in_place_is_not_brought() {
        let mut version = version(Game::Terraria, "1");
        assert!(can_bring(&version));
        version.standing = Standing::Same;
        assert!(!can_bring(&version));
    }

    #[test]
    fn only_the_account_sends_the_person_to_google() {
        assert!(problem(&DriveTrouble::NeedsPerson).signs_in);
        assert!(problem(&DriveTrouble::Refused).signs_in);
        assert!(!problem(&DriveTrouble::NotSetUp).signs_in);
        assert!(!problem(&DriveTrouble::Offline).signs_in);
    }
}
