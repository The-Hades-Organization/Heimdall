//! Letting Heimdall reach the saves of this phone, one step at a time.

use heimdall_types::{SETUP_STEPS, Status};

use crate::panel::{self, AccessGap, Step};

/// The one that takes the code of Android.
pub const PAIRING_STEP: usize = SETUP_STEPS - 1;

pub const PREPARING: &str = "Preparando o pareamento";
pub const CHECKING: &str = "Conferindo o acesso";
/// While another app or a screen of Android is open.
pub const AWAY: &str = "Esperando você voltar";
pub const CONFIRM: &str = "Já liguei";
pub const SEE_SAVES: &str = "Ver os saves";
pub const CHECK_STEPS: &str = "Conferir as etapas";

/// Android closes the window with the code when the person leaves it, so the code goes
/// into a notification, opened over that window.
pub const CODE_GUIDE: (&str, [&str; 3]) = (
    "Esperando o código",
    [
        "Na Depuração por Wi-Fi, toque na opção de parear com código.",
        "Deixe a janela do código aberta e puxe as notificações.",
        "Digite o código na notificação do Heimdall.",
    ],
);

/// The whole explanation of the steps.
pub struct HowTo {
    pub title: &'static str,
    pub why: &'static str,
    pub steps: [(&'static str, &'static str); SETUP_STEPS],
}

pub const HOW_TO: HowTo = HowTo {
    title: "Como fazer",
    why: "O Android não deixa um app ver a pasta de outro. A Depuração por Wi-Fi abre essa \
          porta, sem outro app. Faça isto uma vez em cada celular.",
    steps: [
        (
            "Ativar as Opções do desenvolvedor",
            "Fica em Configurações, Sobre o telefone, Informações do software. Toque 7 vezes em \
             Número de compilação.",
        ),
        (
            "Ligar a Depuração por Wi-Fi",
            "Fica nas Opções do desenvolvedor. O Android desliga quando o celular reinicia ou sai \
             do Wi-Fi. Depois de pareado, o Heimdall liga de novo sozinho quando precisa.",
        ),
        (
            "Parear com código",
            "Toque em Parear no Heimdall. Depois, na Depuração por Wi-Fi, toque na opção de parear \
             com código. A janela do código fecha se você sair dela, então abra as notificações \
             por cima e digite o código na do Heimdall.",
        ),
    ],
};

/// When only Wireless debugging went off.
pub struct HowToFix {
    pub title: &'static str,
    pub steps: [&'static str; 3],
    pub why: &'static str,
}

pub const HOW_TO_FIX: HowToFix = HowToFix {
    title: "Ligar a Depuração por Wi-Fi",
    steps: [
        "Abra a Depuração por Wi-Fi e ligue a chave.",
        "Se o Android perguntar, permita nesta rede.",
        "Volte ao Heimdall.",
    ],
    why: "O pareamento continua valendo. O Android desliga esse ajuste quando o celular reinicia \
          ou sai do Wi-Fi. O Heimdall tenta ligar sozinho, mas nem sempre o Android deixa.",
};

/// Pairing with the Android of this phone, by the code it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CodePairing {
    #[default]
    Idle,
    /// Not yet the time to leave the app.
    Preparing,
    /// The person is after the code, probably outside the app.
    Waiting,
    /// Paired; the next status tells whether the phone answers.
    Checking,
    /// With the message for the person.
    Failed(String),
}

impl CodePairing {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Preparing | Self::Waiting | Self::Checking)
    }
}

/// Without a status yet, nothing is ready.
pub fn gap(status: Option<&Status>) -> Option<AccessGap> {
    status.map_or(Some(AccessGap::Unprepared), panel::access_gap)
}

pub fn title(gap: Option<AccessGap>) -> &'static str {
    match gap {
        None => "Celular pronto",
        Some(AccessGap::Unprepared) => AccessGap::Unprepared.title(),
        Some(AccessGap::NoWifi | AccessGap::DebuggingOff | AccessGap::NoAnswer) => {
            "Recuperar o acesso"
        }
    }
}

/// The step that is open. `None` once the phone is ready.
pub fn current_step(
    gap: Option<AccessGap>,
    pairing: &CodePairing,
    steps: [bool; SETUP_STEPS],
) -> Option<usize> {
    gap?;
    if pairing.is_running() {
        // A status read halfway through must not take the instructions away.
        return Some(PAIRING_STEP);
    }
    steps.iter().position(|done| !done)
}

pub fn count(steps: [bool; SETUP_STEPS]) -> usize {
    steps.into_iter().filter(|done| *done).count()
}

/// For a screen reader.
pub fn spoken_progress(gap: Option<AccessGap>, steps: [bool; SETUP_STEPS]) -> String {
    if gap.is_none() {
        format!("Todas as {SETUP_STEPS} etapas concluídas")
    } else {
        format!("{} de {SETUP_STEPS} etapas concluídas", count(steps))
    }
}

pub fn undone_label(step: &Step) -> String {
    format!("Etapa desfeita: {}. ", step.title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pairing_keeps_its_step_open_until_the_phone_answers() {
        let gap = Some(AccessGap::NoAnswer);
        let halfway = [true, false, false];
        assert_eq!(current_step(gap, &CodePairing::Idle, halfway), Some(1));
        for pairing in [
            CodePairing::Preparing,
            CodePairing::Waiting,
            CodePairing::Checking,
        ] {
            assert_eq!(current_step(gap, &pairing, halfway), Some(PAIRING_STEP));
            assert_eq!(current_step(None, &pairing, [true; 3]), None);
        }
        let failed = CodePairing::Failed("Motivo.".into());
        assert_eq!(current_step(gap, &failed, halfway), Some(1));
    }

    #[test]
    fn the_heading_tells_a_phone_never_set_up_from_one_that_lost_the_access() {
        assert_eq!(gap(None), Some(AccessGap::Unprepared));
        assert_eq!(title(gap(None)), "Preparar este celular");
        assert_eq!(title(Some(AccessGap::DebuggingOff)), "Recuperar o acesso");
        assert_eq!(title(None), "Celular pronto");
        let halfway = [true, false, false];
        assert_eq!(
            spoken_progress(gap(None), halfway),
            "1 de 3 etapas concluídas"
        );
        assert_eq!(
            spoken_progress(None, [true; 3]),
            "Todas as 3 etapas concluídas"
        );
    }
}
