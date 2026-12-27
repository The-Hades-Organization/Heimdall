//! The widgets in miniature, with made-up saves. They are pictures: only for the eyes, and
//! their text ignores the font size of the phone.

use heimdall_types::{Game, WidgetKind};
use heimdall_view::icons::Icon;
use nsh_core::prelude::*;

use crate::pieces::icon;
use crate::theme::{Palette, Theme};
use crate::ui::Ui;

type Paint = fn(&Palette) -> AdaptiveColor;

const INK: Paint = |p| p.on_surface;
const QUIET: Paint = |p| p.on_surface_variant;
const PRIMARY: Paint = |p| p.primary;
const ON_PRIMARY: Paint = |p| p.on_primary;
const ON_CONTAINER: Paint = |p| p.on_primary_container;

const PLAIN: f32 = 9.5;
const STRONG: f32 = 11.0;

pub fn miniature(ui: Ui, kind: WidgetKind) -> impl IntoElement {
    let theme = ui.theme;
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .min_h(px(112.0))
        .px(px(8.0))
        .py(px(14.0))
        .overflow_hidden()
        .rounded(px(12.0))
        .bg(theme.color(|p| p.secondary_container))
        .accessibility_elements_hidden(true)
        .pointer_events(PointerEvents::None)
        .children(match kind {
            WidgetKind::Adaptive => vec![adaptive_small(theme), adaptive(ui)],
            WidgetKind::Sync => vec![sync(theme), sync_round(theme)],
            WidgetKind::Game => vec![game(ui)],
            WidgetKind::Games => vec![games(ui)],
            WidgetKind::Saves => vec![saves(ui)],
            WidgetKind::Save => vec![save(ui)],
        })
}

fn adaptive_small(theme: Theme) -> View {
    view()
        .items_center()
        .justify_center()
        .gap(px(1.0))
        .w(px(56.0))
        .h(px(60.0))
        .rounded(px(16.0))
        .bg(theme.color(|p| p.primary_container))
        .child(mark(theme, Icon::Retry, 14.0, ON_CONTAINER))
        .child(strong(theme, "2 saves", ON_CONTAINER))
        .child(plain(theme, "às 21:35", ON_CONTAINER))
}

fn adaptive(ui: Ui) -> View {
    let theme = ui.theme;
    board(208.0)
        .bg(theme.color(|p| p.primary_container))
        .child(head(theme, ON_CONTAINER))
        .child(
            list()
                .child(row(ui, Game::Terraria, "Ravena", None).child(way(
                    theme,
                    Icon::Upload,
                    Some("Enviar"),
                )))
                .child(row(ui, Game::Stardew, "Boa Vista", None).child(way(
                    theme,
                    Icon::Download,
                    Some("Receber"),
                ))),
        )
}

fn sync(theme: Theme) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .h(px(60.0))
        .pl(px(16.0))
        .pr(px(20.0))
        .rounded(px(30.0))
        .bg(theme.color(PRIMARY))
        .child(mark(theme, Icon::Retry, 18.0, ON_PRIMARY))
        .child(
            view()
                .child(strong(theme, "Sincronizar", ON_PRIMARY))
                .child(plain(theme, "2 saves às 21:35", ON_PRIMARY)),
        )
}

fn sync_round(theme: Theme) -> View {
    view()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .size(px(60.0))
        .rounded(px(30.0))
        .bg(theme.color(PRIMARY))
        .child(mark(theme, Icon::Retry, 18.0, ON_PRIMARY))
        .child(small_text(theme, "2 às 21:35", 9.0, 600, ON_PRIMARY))
}

fn game(ui: Ui) -> View {
    let theme = ui.theme;
    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .w(px(252.0))
        .px(px(10.0))
        .py(px(9.0))
        .rounded(px(20.0))
        .bg(theme.color(|p| p.primary_container))
        .child(art(ui, Game::Stardew, 38.0, 19.0))
        .child(
            view()
                .flex_1()
                .child(strong(theme, "Falta receber", ON_CONTAINER))
                .child(plain(theme, "Boa Vista", ON_CONTAINER))
                .child(plain(theme, "Dia 14 no outro, às 21:35", ON_CONTAINER)),
        )
        .child(
            view()
                .items_center()
                .justify_center()
                .size(px(34.0))
                .rounded(px(17.0))
                .bg(theme.color(PRIMARY))
                .child(mark(theme, Icon::Retry, 14.0, ON_PRIMARY)),
        )
}

fn games(ui: Ui) -> View {
    let theme = ui.theme;
    let farm = row(
        ui,
        Game::Stardew,
        "Boa Vista",
        Some("Receber, dia 14 no outro"),
    );
    let hero = row(
        ui,
        Game::Terraria,
        "Ravena",
        Some("Enviar, 18 h 42 min aqui"),
    );
    board(252.0)
        .bg(theme.color(|p| p.surface_container_highest))
        .child(head(theme, INK))
        .child(
            list()
                .child(farm.child(way(theme, Icon::Download, None)))
                .child(hero.child(way(theme, Icon::Upload, None))),
        )
}

/// Two phones and the bridge between them, as in the icon of the app.
fn saves(ui: Ui) -> View {
    let theme = ui.theme;
    let kept = |game, name, detail| {
        filled(theme).child(art(ui, game, 18.0, 5.0)).child(
            view()
                .flex_1()
                .child(strong(theme, name, ON_CONTAINER))
                .child(plain(theme, detail, ON_CONTAINER)),
        )
    };
    let bridge = view()
        .items_center()
        .justify_center()
        .gap(px(1.0))
        .w(px(64.0))
        .h(px(36.0))
        .mt(px(22.0))
        .mx(px(-3.0))
        .rounded(px(12.0))
        .child(mark(theme, Icon::Retry, 14.0, ON_PRIMARY))
        .child(small_text(theme, "Sincronizar", 8.5, 600, ON_PRIMARY));
    let same = row(ui, Game::Terraria, "Vale Cinzento", None).child(way(
        theme,
        Icon::Check,
        Some("Igual"),
    ));
    phones(
        theme,
        264.0,
        kept(Game::Terraria, "Ravena", "18 h 42 min"),
        bridge,
        kept(Game::Stardew, "Boa Vista", "Dia 14"),
        same,
    )
}

fn save(ui: Ui) -> View {
    let theme = ui.theme;
    let behind = side()
        .justify_center()
        .border_1()
        .border_dashed()
        .border_color(theme.color(QUIET))
        .child(plain(theme, "Dia 12", QUIET));
    let ahead = filled(theme)
        .justify_center()
        .child(strong(theme, "Dia 14", ON_CONTAINER));
    let arrow = view()
        .items_center()
        .justify_center()
        .size(px(22.0))
        .mt(px(29.0))
        .mx(px(-4.0))
        .rounded(px(11.0))
        .child(mark(theme, Icon::Back, 14.0, ON_PRIMARY));
    let about = row(ui, Game::Stardew, "Boa Vista", Some("Visto às 21:35"));
    phones(theme, 160.0, behind, arrow, ahead, about)
}

fn phones(theme: Theme, width: f32, here: View, bridge: View, there: View, both: View) -> View {
    let phone = |owner, side: View| {
        view()
            .flex_1()
            .pt(px(7.0))
            .px(px(7.0))
            .pb(px(42.0))
            .rounded(px(18.0))
            .bg(theme.color(|p| p.surface_container_highest))
            .child(
                small_text(theme, owner, PLAIN, 400, INK)
                    .line_height(px(12.0))
                    .px(px(4.0))
                    .pb(px(3.0)),
            )
            .child(side)
    };
    view()
        .flex_row()
        .items_start()
        .w(px(width))
        .child(phone("Aqui", here))
        .child(bridge.z_index(1).flex_shrink_0().bg(theme.color(PRIMARY)))
        .child(phone("No outro", there))
        .child(
            both.absolute()
                .left(px(7.0))
                .right(px(7.0))
                .bottom(px(7.0))
                .h(px(28.0))
                .rounded(px(10.0))
                .z_index(1),
        )
}

fn side() -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .h(px(36.0))
        .px(px(6.0))
        .rounded(px(11.0))
}

fn filled(theme: Theme) -> View {
    side().bg(theme.color(|p| p.primary_container))
}

fn board(width: f32) -> View {
    view().w(px(width)).p(px(8.0)).rounded(px(18.0))
}

fn head(theme: Theme, ink: Paint) -> View {
    let button = view()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .h(px(28.0))
        .pl(px(8.0))
        .pr(px(10.0))
        .rounded(px(14.0))
        .bg(theme.color(PRIMARY))
        .child(mark(theme, Icon::Retry, 14.0, ON_PRIMARY))
        .child(small_text(theme, "Sincronizar", PLAIN, 600, ON_PRIMARY));
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .pl(px(4.0))
        .pb(px(6.0))
        .child(
            view()
                .flex_1()
                .child(strong(theme, "2 para copiar", ink))
                .child(plain(theme, "Visto às 21:35", ink)),
        )
        .child(button)
}

fn list() -> View {
    view().gap(px(1.0)).overflow_hidden().rounded(px(10.0))
}

fn row(ui: Ui, game: Game, name: &'static str, detail: Option<&'static str>) -> View {
    let theme = ui.theme;
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .min_h(px(26.0))
        .px(px(8.0))
        .py(px(3.0))
        .bg(theme.color(|p| p.surface_bright))
        .child(art(ui, game, 18.0, 5.0))
        .child(
            view()
                .flex_1()
                .child(strong(theme, name, INK))
                .children(detail.map(|detail| plain(theme, detail, QUIET))),
        )
}

/// Where the save goes.
fn way(theme: Theme, shown: Icon, label: Option<&'static str>) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .child(mark(theme, shown, 14.0, PRIMARY))
        .children(label.map(|label| small_text(theme, label, PLAIN, 600, PRIMARY)))
}

/// The icon of the game when it is installed, as in the widget itself.
fn art(ui: Ui, game: Game, size: f32, corner: f32) -> View {
    let source = computed(move || {
        ui.reading.with(|reading| {
            let games = &reading.status.as_ref()?.games;
            games.iter().find(|found| found.game == game)?.icon.clone()
        })
    });
    view()
        .size(px(size))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(corner))
        .child(dynamic(move || match source.get() {
            Some(source) => image(source)
                .size(px(size))
                .object_fit(ResizeMode::Contain)
                .into_element(),
            None => {
                let stand_in = match game {
                    Game::Stardew => Icon::Farm,
                    Game::Terraria => Icon::Character,
                };
                mark(ui.theme, stand_in, 14.0, INK).into_element()
            }
        }))
}

fn mark(theme: Theme, shown: Icon, size: f32, ink: Paint) -> CanvasView {
    icon(shown, size, theme.color(ink))
}

fn strong(theme: Theme, content: &'static str, ink: Paint) -> Text {
    small_text(theme, content, STRONG, 600, ink)
}

fn plain(theme: Theme, content: &'static str, ink: Paint) -> Text {
    small_text(theme, content, PLAIN, 400, ink)
}

fn small_text(theme: Theme, content: &'static str, size: f32, weight: u16, ink: Paint) -> Text {
    text(content)
        .allow_font_scaling(false)
        .text_size(px(size))
        .line_height(px((size * 1.3).round()))
        .font_weight(FontWeight(weight))
        .text_color(theme.color(ink))
        .number_of_lines(1)
}
