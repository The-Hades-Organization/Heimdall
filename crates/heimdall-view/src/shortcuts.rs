//! What the sheet that adds the tile and the widgets says and decides.

use heimdall_types::{Shortcuts, WidgetKind};

use crate::icons::Icon;

/// Of the sheet, and of the line of the menu that opens it.
pub const TITLE: &str = "Atalhos e widgets";
pub const HEADING: &str = "Sincronizar com um toque";
pub const LEAD: &str = "O atalho abre o Heimdall, compara os saves e copia se não houver nada a \
     escolher. Deixe o Heimdall aberto também no outro celular.";
pub const WIDGETS: &str = "Widgets";
pub const WIDGETS_NOTE: &str = "Todos estão também na lista de widgets do Android.";
/// Under a widget that is already there.
pub const ON_HOME_SCREEN: &str = "Na tela inicial";
/// For TalkBack, while the spinner shows.
pub const WAITING: &str = "Esperando a resposta do Android";

/// Later than this, the person opened the app for something else than the tap.
pub const TAP_LIFE_MS: u64 = 60_000;

/// With the clock set back there is no telling, so it is not.
pub fn is_tap_fresh(tapped_at: u64, now: u64) -> bool {
    now.checked_sub(tapped_at)
        .is_some_and(|age| age < TAP_LIFE_MS)
}

pub struct WidgetSet {
    pub title: &'static str,
    pub kinds: &'static [WidgetKind],
}

/// In the order of the sheet, with each widget once.
pub const SETS: [WidgetSet; 3] = [
    WidgetSet {
        title: "Um que se adapta",
        kinds: &[WidgetKind::Adaptive],
    },
    WidgetSet {
        title: "Um para cada uso",
        kinds: &[WidgetKind::Sync, WidgetKind::Game, WidgetKind::Games],
    },
    WidgetSet {
        title: "Save por save",
        kinds: &[WidgetKind::Saves, WidgetKind::Save],
    },
];

/// The same as in the list of widgets of Android, in `heimdall_strings.xml`.
fn name(kind: WidgetKind) -> &'static str {
    match kind {
        WidgetKind::Adaptive => "Heimdall",
        WidgetKind::Sync => "Sincronizar",
        WidgetKind::Game => "Um jogo",
        WidgetKind::Games => "Todos os jogos",
        WidgetKind::Saves => "Saves lado a lado",
        WidgetKind::Save => "Um save",
    }
}

pub fn support(kind: WidgetKind) -> &'static str {
    match kind {
        WidgetKind::Adaptive => "Aumente para ver mais",
        WidgetKind::Sync => "Só o botão",
        WidgetKind::Game => "Escolha o jogo ao soltar",
        WidgetKind::Games => "O que falta em cada um",
        WidgetKind::Saves => "Que celular está na frente",
        WidgetKind::Save => "Escolha o save ao soltar",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Tile,
    Widget(WidgetKind),
}

impl Shortcut {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tile => "Configurações rápidas",
            Self::Widget(kind) => name(kind),
        }
    }

    /// For TalkBack, once it is there.
    pub fn arrival(self) -> String {
        match self {
            Self::Tile => "Botão das Configurações rápidas adicionado".into(),
            Self::Widget(kind) => format!("Widget {} adicionado", name(kind)),
        }
    }

    /// Android only says it of a tile that Heimdall already saw coming or going, so not
    /// knowing is the usual answer before the first one. Adding it twice does no harm.
    pub fn is_there(self, found: Option<&Shortcuts>) -> bool {
        found.is_some_and(|found| match self {
            Self::Tile => found.tile == Some(true),
            Self::Widget(kind) => found.added.contains(&kind),
        })
    }

    /// A home screen takes the same widget many times; there is only one tile.
    /// `is_there` is `None` until Android answers.
    pub fn can_add(self, is_there: Option<bool>) -> bool {
        match self {
            Self::Tile => is_there == Some(false),
            Self::Widget(_) => true,
        }
    }

    /// What its button offers. Nothing before it is known whether the tile is there.
    pub fn action(self, is_there: Option<bool>) -> Option<(Icon, &'static str)> {
        Some(match (self, is_there) {
            (Self::Tile, None) => return None,
            (Self::Tile, Some(true)) => (Icon::Check, "Adicionado"),
            (Self::Widget(_), Some(true)) => (Icon::Add, "Adicionar outro"),
            (_, Some(false) | None) => (Icon::Add, "Adicionar"),
        })
    }

    /// What to say after asking Android, or `None` when there is nothing to explain. A
    /// phone where it can only be done by hand says how in the error.
    pub fn answer(self, added: Result<bool, String>) -> Option<String> {
        match (added, self) {
            (Ok(true), _) => None,
            (Ok(false), Self::Tile) => {
                Some("O botão não entrou nas Configurações rápidas. Nada mudou.".into())
            }
            (Ok(false), Self::Widget(_)) => {
                Some("A tela inicial não abriu o pedido do widget. Nada mudou.".into())
            }
            (Err(reason), _) => Some(reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: [Shortcut; 3] = [
        Shortcut::Tile,
        Shortcut::Widget(WidgetKind::Adaptive),
        Shortcut::Widget(WidgetKind::Save),
    ];

    #[test]
    fn a_tap_does_not_last() {
        assert!(is_tap_fresh(7, 7));
        assert!(!is_tap_fresh(7, 7 + TAP_LIFE_MS));
        assert!(!is_tap_fresh(8, 7));
    }

    #[test]
    fn each_widget_is_known_apart() {
        let found = Shortcuts {
            tile: None,
            widget: Some(true),
            added: vec![WidgetKind::Save],
        };
        let there = EVERY.map(|shortcut| shortcut.is_there(Some(&found)));
        assert_eq!(there, [false, false, true]);
        assert_eq!(EVERY.map(|shortcut| shortcut.is_there(None)), [false; 3]);
    }

    #[test]
    fn a_widget_can_be_added_again_and_the_tile_cannot() {
        let can_add = |is_there| EVERY.map(|shortcut| shortcut.can_add(is_there));
        assert_eq!(can_add(Some(true)), [false, true, true]);
        assert_eq!(can_add(Some(false)), [true; 3]);
        // The tile waits for Android to say whether it is there.
        assert_eq!(can_add(None), [false, true, true]);
    }

    #[test]
    fn only_a_refusal_or_a_failure_is_explained() {
        for shortcut in EVERY {
            assert_eq!(shortcut.answer(Ok(true)), None);
            assert!(shortcut.answer(Ok(false)).is_some());
            let failed = shortcut.answer(Err("Motivo.".into()));
            assert_eq!(failed.as_deref(), Some("Motivo."));
        }
    }

    #[test]
    fn every_widget_is_offered_once() {
        let offered: Vec<_> = SETS.iter().flat_map(|set| set.kinds).copied().collect();
        assert_eq!(
            offered,
            [
                WidgetKind::Adaptive,
                WidgetKind::Sync,
                WidgetKind::Game,
                WidgetKind::Games,
                WidgetKind::Saves,
                WidgetKind::Save,
            ]
        );
    }
}
