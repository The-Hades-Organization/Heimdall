//! What Heimdall may do with the app closed, as the person reads and changes it.

use heimdall_types::Ahead;

pub const TITLE: &str = "Com o app fechado";
pub const REFUSED: &str = "Nada está sendo preparado: o Android não deixou ligar a Depuração por \
     Wi-Fi nesta rede. Ligue-a nas Opções do desenvolvedor e permita sempre nesta rede.";

/// Each one is a permission that the person gives, and takes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Prepares,
    Sends,
}

impl Switch {
    /// Sending has nothing to send without the other.
    pub fn shown(ahead: Option<Ahead>) -> &'static [Self] {
        if ahead.is_some_and(|ahead| ahead.on) {
            &[Self::Prepares, Self::Sends]
        } else {
            &[Self::Prepares]
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Prepares => "Deixar os saves prontos",
            Self::Sends => "Mandar para o outro celular",
        }
    }

    pub fn support(self) -> &'static str {
        match self {
            Self::Prepares => {
                "No Wi-Fi, o Heimdall prepara os saves, sem enviar. Para isso, liga a Depuração por Wi-Fi e a deixa ligada."
            }
            Self::Sends => {
                "Tenta de vez em quando e só chega se o Heimdall estiver aberto lá na hora. Lá, nada é trocado sem um toque."
            }
        }
    }

    pub fn is_on(self, ahead: Ahead) -> bool {
        match self {
            Self::Prepares => ahead.on,
            Self::Sends => ahead.on && ahead.sends,
        }
    }

    /// Turning on the first never turns on the second.
    pub fn press(self, before: Ahead) -> Ahead {
        let after = match self {
            Self::Prepares => Ahead {
                on: !before.on,
                sends: false,
                ..before
            },
            Self::Sends => Ahead {
                sends: before.on && !before.sends,
                ..before
            },
        };
        Ahead {
            // It tries again from here.
            refused: false,
            ..after
        }
    }
}

/// Why nothing is being prepared, although the person wants it.
pub fn problem(ahead: Option<Ahead>) -> Option<&'static str> {
    ahead
        .filter(|ahead| ahead.on && ahead.refused)
        .map(|_| REFUSED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sending_is_a_choice_of_its_own() {
        let off = Ahead::default();
        assert_eq!(Switch::shown(None), [Switch::Prepares]);
        assert_eq!(Switch::shown(Some(off)), [Switch::Prepares]);
        // Not even a stored `sends` counts without the first.
        let odd = Ahead { sends: true, ..off };
        assert!(!Switch::Sends.is_on(odd));
        assert!(!Switch::Sends.press(off).sends);
        let on = Switch::Prepares.press(odd);
        assert!(on.on && !on.sends);
        assert_eq!(Switch::shown(Some(on)), [Switch::Prepares, Switch::Sends]);
        let sending = Switch::Sends.press(on);
        assert!(sending.on && sending.sends);
        assert_eq!(Switch::Prepares.press(sending), off);
    }

    #[test]
    fn a_refusal_shows_until_the_person_tries_again() {
        let refused = Ahead {
            on: true,
            sends: false,
            refused: true,
        };
        assert!(problem(Some(refused)).is_some());
        assert_eq!(problem(Some(Switch::Sends.press(refused))), None);
        let off = Ahead {
            on: false,
            ..refused
        };
        assert_eq!(problem(Some(off)), None);
    }
}
