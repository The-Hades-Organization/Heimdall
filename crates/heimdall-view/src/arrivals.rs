//! Versions that the other phone left here, for the person to decide.

use heimdall_types::{Arrival, Comparison, Conflict, Details, Obstacle, Save, Verdict};

pub const USE: &str = "Usar esta versão";
pub const DROP: &str = "Descartar";

pub fn name(arrival: &Arrival) -> &str {
    let there = arrival.comparison.there.as_ref();
    there.map_or("", |save| &save.name)
}

/// `from` is the name of the other phone, when it is known.
pub fn title(arrival: &Arrival, from: Option<&str>) -> String {
    let from = from.unwrap_or("outro celular");
    format!("{}: chegou uma versão do {from}", name(arrival))
}

pub fn used(arrival: &Arrival) -> String {
    format!("{} atualizado", name(arrival))
}

pub fn can_use(arrival: &Arrival) -> bool {
    !matches!(arrival.comparison.verdict, Verdict::Blocked(_))
}

/// What using it would do, in the words of the case.
pub fn explain(arrival: &Arrival) -> &'static str {
    match arrival.comparison.verdict {
        Verdict::Blocked(Obstacle::NoFolderHere) => {
            "Falta o jogo neste celular. Abra o jogo aqui uma vez para usar esta versão."
        }
        Verdict::Blocked(_) => {
            "O Heimdall não conseguiu ler os saves deste jogo aqui. Por enquanto, ela fica guardada."
        }
        Verdict::Ask(Conflict::DeletedHere) => {
            "Este save foi apagado neste celular. Se usar, ele volta."
        }
        _ if arrival.comparison.here.is_none() => "Este save ainda não está neste celular.",
        Verdict::Ask(Conflict::WentBack) if is_other_region(&arrival.comparison) => {
            "É outra região com o mesmo nome. Se usar, a daqui vira backup."
        }
        Verdict::Ask(Conflict::WentBack) => {
            "Ela tem menos progresso que a deste celular. Se usar, a daqui vira backup."
        }
        Verdict::Ask(Conflict::Unrecognized) => {
            "O Heimdall não conseguiu ler os detalhes dela. Se usar, a daqui vira backup."
        }
        Verdict::Ask(Conflict::NoProgress) => {
            "O Heimdall não sabe qual tem mais progresso. Se usar, a daqui vira backup."
        }
        Verdict::Ask(Conflict::NeverSynced) => {
            "Este celular tem outra versão. Se usar, a daqui vira backup."
        }
        Verdict::Ask(_) => {
            "Este save também mudou neste celular. Se usar, a versão daqui vira backup."
        }
        _ => "É mais nova que a deste celular. Se usar, a daqui vira backup.",
    }
}

fn is_other_region(comparison: &Comparison) -> bool {
    let region = |save: &Option<Save>| match save.as_ref()?.details.as_ref()? {
        Details::Region { region, .. } => Some(region.clone()),
        Details::Farm { .. } | Details::Character { .. } | Details::World { .. } => None,
    };
    region(&comparison.here) != region(&comparison.there)
}

/// Why the answer about one version did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    save_id: String,
    fingerprint: String,
    pub reason: String,
}

impl Failure {
    pub fn new(arrival: &Arrival, reason: String) -> Self {
        Self {
            save_id: arrival.comparison.save_id.clone(),
            fingerprint: arrival.fingerprint.clone(),
            reason,
        }
    }

    /// Next to what the question is now, which may have changed with the failure.
    pub fn is_about(&self, arrival: &Arrival) -> bool {
        self.save_id == arrival.comparison.save_id && self.fingerprint == arrival.fingerprint
    }
}

#[cfg(test)]
mod tests {
    use heimdall_types::{Comparison, Direction, Game, Save, SaveKind};

    use super::*;

    fn arrival(verdict: Verdict, is_here: bool) -> Arrival {
        let save = Save {
            id: "cambuca".into(),
            game: Game::Stardew,
            kind: SaveKind::Farm,
            name: "Cambucá".into(),
            saved_at: 1,
            size: 1,
            details: None,
            warning: None,
        };
        Arrival {
            from: None,
            comparison: Comparison {
                save_id: save.id.clone(),
                here: is_here.then(|| save.clone()),
                there: Some(save),
                verdict,
            },
            fingerprint: "new".into(),
            expected: None,
        }
    }

    #[test]
    fn each_case_says_what_is_lost_or_why_it_cannot_be_used() {
        let blocked = arrival(Verdict::Blocked(Obstacle::NoFolderHere), true);
        assert!(!can_use(&blocked));
        assert!(explain(&blocked).starts_with("Falta o jogo"));
        let newer = arrival(Verdict::Go(Direction::Receive), true);
        assert!(can_use(&newer));
        assert!(explain(&newer).ends_with("vira backup."));
        let only_there = arrival(Verdict::Go(Direction::Receive), false);
        assert!(!explain(&only_there).contains("backup"));
        assert_eq!(
            title(&newer, None),
            "Cambucá: chegou uma versão do outro celular"
        );
    }

    #[test]
    fn a_failure_stays_with_the_version_it_is_about() {
        let first = arrival(Verdict::Go(Direction::Receive), true);
        let failure = Failure::new(&first, "Motivo.".into());
        assert!(failure.is_about(&first));
        let newer = Arrival {
            fingerprint: "newer".into(),
            ..first
        };
        assert!(!failure.is_about(&newer));
    }
}
