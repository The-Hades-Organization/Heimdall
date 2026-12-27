//! Made-up saves, with the types of the app.

use heimdall_types::{
    Details, Game, Glance, GlanceGame, GlanceList, GlanceSave, GlanceSide, GlanceTone, Save,
    SaveKind, Season,
};

const HOUR: u64 = 3_600_000;

pub fn saves() -> Vec<Save> {
    let farm = |name: &str, day, year| Save {
        id: format!("stardew/{name}"),
        game: Game::Stardew,
        kind: SaveKind::Farm,
        name: name.into(),
        saved_at: 0,
        size: 900_000,
        details: Some(Details::Farm {
            farmer: "Ravena".into(),
            season: Season::Spring,
            day,
            year,
            gold: 5_000,
            played_ms: 12 * HOUR,
        }),
        warning: None,
    };
    let character = |name: &str, hours| Save {
        id: format!("terraria/Players/{name}.plr"),
        game: Game::Terraria,
        kind: SaveKind::Character,
        name: name.into(),
        saved_at: 0,
        size: 20_000,
        details: Some(Details::Character {
            difficulty: None,
            played_ms: hours * HOUR,
        }),
        warning: None,
    };
    let mut saves = vec![farm("Cambucá", 12, 2), farm("Jatobá", 3, 1)];
    // Enough to scroll.
    saves.extend((1..=12).map(|n| character(&format!("Explorador {n}"), n)));
    saves
}

pub fn progress(save: &Save) -> String {
    match &save.details {
        Some(Details::Farm { day, year, .. }) => format!("Dia {day}, ano {year}"),
        Some(Details::Character { played_ms, .. }) => format!("{} h de jogo", played_ms / HOUR),
        Some(Details::World { .. }) | None => "Sem detalhes".into(),
    }
}

/// What the widgets and the tile show.
pub fn glance(now: u64) -> Glance {
    let games = Game::ALL.map(|game| GlanceGame {
        game,
        name: game.name().into(),
        package: game.package().into(),
        saves: saves()
            .iter()
            .filter(|save| save.game == game)
            .map(|save| GlanceSave {
                id: save.id.clone(),
                name: save.name.clone(),
                kind: save.kind,
                side: GlanceSide::Here,
                here: Some(progress(save)),
                there: None,
            })
            .collect(),
    });
    Glance {
        tone: GlanceTone::Action,
        title: "14 saves para enviar".into(),
        action: Some("Sincronizar".into()),
        short: "14 para enviar".into(),
        seen_at: now,
        ..Glance::default()
    }
    .with_list(GlanceList::new(
        Some("Outro celular".into()),
        Some(now),
        games.into(),
    ))
}
