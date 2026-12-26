//! The widgets as the person picks them: how they are grouped, named and drawn.

use heimdall_types::{Game, WidgetKind};
use leptos::prelude::*;

use crate::app::App;
use crate::icons::{Icon, draw};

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
pub fn name(kind: WidgetKind) -> &'static str {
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

/// The widget in miniature, with made-up saves. Only for the eyes.
#[component]
pub fn Miniature(kind: WidgetKind) -> impl IntoView {
    let art = |game| view! { <Art game /> };
    let button = || view! { <span class="mini-button">{draw(Icon::Retry)} "Sincronizar"</span> };
    let row =
        move |game, name, detail: Option<&'static str>, icon, action: Option<&'static str>| {
            view! {
                <span class="mini-row">
                    {art(game)} <span class="mini-text">
                        <b>{name}</b>
                        {detail.map(|detail| view! { <span>{detail}</span> })}
                    </span> <span class="mini-move">{draw(icon)} {action}</span>
                </span>
            }
        };
    let drawing = match kind {
        WidgetKind::Adaptive => view! {
            <span class="mini adaptive small">
                {draw(Icon::Retry)} <b>"2 saves"</b> <span>"às 21:35"</span>
            </span>
            <span class="mini adaptive">
                <span class="mini-head">
                    <span class="mini-text">
                        <b>"2 para copiar"</b>
                        <span>"Visto às 21:35"</span>
                    </span>
                    {button()}
                </span>
                <span class="mini-list">
                    {row(Game::Terraria, "Ravena", None, Icon::Upload, Some("Enviar"))}
                    {row(Game::Stardew, "Boa Vista", None, Icon::Download, Some("Receber"))}
                </span>
            </span>
        }
        .into_any(),
        WidgetKind::Sync => view! {
            <span class="mini sync">
                {draw(Icon::Retry)} <span class="mini-text">
                    <b>"Sincronizar"</b>
                    <span>"2 saves às 21:35"</span>
                </span>
            </span>
            <span class="mini sync round">{draw(Icon::Retry)} <b>"2 às 21:35"</b></span>
        }
        .into_any(),
        WidgetKind::Game => view! {
            <span class="mini game">
                {art(Game::Stardew)} <span class="mini-text">
                    <b>"Falta receber"</b>
                    <span>"Boa Vista"</span>
                    <span>"Dia 14 no outro, às 21:35"</span>
                </span> <span class="mini-disc">{draw(Icon::Retry)}</span>
            </span>
        }
        .into_any(),
        WidgetKind::Games => view! {
            <span class="mini games">
                <span class="mini-head">
                    <span class="mini-text">
                        <b>"2 para copiar"</b>
                        <span>"Visto às 21:35"</span>
                    </span>
                    {button()}
                </span>
                <span class="mini-list">
                    {row(
                        Game::Stardew,
                        "Boa Vista",
                        Some("Receber, dia 14 no outro"),
                        Icon::Download,
                        None,
                    )}
                    {row(
                        Game::Terraria,
                        "Ravena",
                        Some("Enviar, 18 h 42 min aqui"),
                        Icon::Upload,
                        None,
                    )}
                </span>
            </span>
        }
        .into_any(),
        WidgetKind::Saves => view! {
            <span class="mini phones">
                <span class="mini-phone">
                    <span class="mini-owner">"Aqui"</span>
                    <span class="mini-save">
                        {art(Game::Terraria)} <span class="mini-text">
                            <b>"Ravena"</b>
                            <span>"18 h 42 min"</span>
                        </span>
                    </span>
                </span>
                <span class="mini-bridge">{draw(Icon::Retry)} "Sincronizar"</span>
                <span class="mini-phone">
                    <span class="mini-owner">"No outro"</span>
                    <span class="mini-save">
                        {art(Game::Stardew)} <span class="mini-text">
                            <b>"Boa Vista"</b>
                            <span>"Dia 14"</span>
                        </span>
                    </span>
                </span>
                <span class="mini-row mini-both">
                    {art(Game::Terraria)} <span class="mini-text">
                        <b>"Vale Cinzento"</b>
                    </span> <span class="mini-move">{draw(Icon::Check)} "Igual"</span>
                </span>
            </span>
        }
        .into_any(),
        WidgetKind::Save => view! {
            <span class="mini phones one">
                <span class="mini-phone">
                    <span class="mini-owner">"Aqui"</span>
                    <span class="mini-save behind">"Dia 12"</span>
                </span>
                <span class="mini-bridge arrow">{draw(Icon::Back)}</span>
                <span class="mini-phone">
                    <span class="mini-owner">"No outro"</span>
                    <span class="mini-save">
                        <b>"Dia 14"</b>
                    </span>
                </span>
                <span class="mini-row mini-both">
                    {art(Game::Stardew)} <span class="mini-text">
                        <b>"Boa Vista"</b>
                        <span>"Visto às 21:35"</span>
                    </span>
                </span>
            </span>
        }
        .into_any(),
    };
    view! {
        <span class="miniature" aria-hidden="true">
            {drawing}
        </span>
    }
}

/// The icon of the game when it is installed, as in the widget itself.
#[component]
fn Art(game: Game) -> impl IntoView {
    let app = expect_context::<App>();
    let icon = Memo::new(move |_| {
        app.status.with(|status| {
            let mut games = status.iter().flat_map(|status| &status.games);
            games.find(|found| found.game == game)?.icon.clone()
        })
    });
    move || match icon.get() {
        Some(icon) => view! { <img class="mini-art" src=icon alt="" /> }.into_any(),
        None => view! {
            <span class="mini-art">
                {draw(match game {
                    Game::Stardew => Icon::Farm,
                    Game::Terraria => Icon::Character,
                })}
            </span>
        }
        .into_any(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
