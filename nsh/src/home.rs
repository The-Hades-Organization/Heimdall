//! The list of saves, the panel at the base and the sheet of one save.

use heimdall_adb::KeyStore;
use heimdall_types::{Colors, Game, Save};
use nsh_base::{SheetEvent, button, sheet};
use nsh_core::platform::Lifecycle;
use nsh_core::prelude::*;
use nsh_core::time::unix_ms;

use crate::palette::Palette;
use crate::{bridge, samples};

pub fn home() -> impl IntoElement {
    let palette = signal(Palette::default());
    let note = signal(SharedString::from("Dados de exemplo"));
    let opened = signal(None::<Save>);

    effect(move || {
        let is_visible = lifecycle() != Lifecycle::Background;
        spawn(async move {
            follow_app(is_visible, palette, note).await;
        });
    });
    check_access(note);

    view()
        .flex_1()
        .bg(move || palette.get().surface)
        .child(
            scroll().flex_1().child(
                view()
                    .pt_safe_area_plus(px(16.0))
                    .px(px(16.0))
                    .pb(px(24.0))
                    .child(
                        text("Heimdall")
                            .text_size(px(22.0))
                            .text_color(move || palette.get().text)
                            .role(AccessibilityRole::Header),
                    )
                    .child(game(Game::Stardew, palette, opened))
                    .child(game(Game::Terraria, palette, opened)),
            ),
        )
        .child(panel(palette, note))
        .child(details(palette, opened))
}

/// The color of the wallpaper may have changed while the app was away.
async fn follow_app(is_visible: bool, palette: Signal<Palette>, note: Signal<SharedString>) {
    if !is_visible {
        if let Err(error) = bridge::call("appLeft", &()).await {
            heimdall_core::log(&error);
        }
        return;
    }
    match bridge::call("appVisible", &()).await {
        Ok(pressed) if pressed == "true" => note.set("Aberto pelo atalho".into()),
        Ok(_) => {}
        Err(error) => heimdall_core::log(&error),
    }
    match bridge::call("colors", &()).await {
        Ok(json) => {
            if let Ok(colors) = serde_json::from_str::<Colors>(&json) {
                palette.set(Palette::from(&colors));
            }
        }
        Err(error) => heimdall_core::log(&error),
    }
}

/// Reads the key of the ADB connection and finds the privileged program.
fn check_access(note: Signal<SharedString>) {
    let Some(folder) = data_dir() else { return };
    spawn(async move {
        let key = blocking(move || KeyStore::new(folder.join("adb")).paired()).await;
        let pairing = match key {
            Ok(Ok(Some(_))) => "Pareado",
            Ok(Ok(None)) => "Sem pareamento",
            Ok(Err(_)) | Err(_) => "Pareamento ilegível",
        };
        let program = match bridge::call("privilegedProgram", &()).await {
            Ok(_) => "programa instalado".to_owned(),
            Err(error) => error,
        };
        note.set(format!("{pairing}, {program}").into());
    });
}

fn game(game: Game, palette: Signal<Palette>, opened: Signal<Option<Save>>) -> impl IntoElement {
    let saves: Vec<_> = samples::saves()
        .into_iter()
        .filter(|save| save.game == game)
        .collect();
    let rows: Vec<_> = saves
        .into_iter()
        .map(|save| row(save, palette, opened))
        .collect();
    view()
        .pt(px(24.0))
        .gap(px(2.0))
        .child(
            text(game.name())
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || palette.get().text)
                .role(AccessibilityRole::Header)
                .pb(px(8.0)),
        )
        .child(
            view()
                .rounded(px(20.0))
                .overflow_hidden()
                .gap(px(2.0))
                .children(rows),
        )
}

fn row(save: Save, palette: Signal<Palette>, opened: Signal<Option<Save>>) -> impl IntoElement {
    let progress = samples::progress(&save);
    button()
        .accessibility_label(format!("{}, {progress}. Ver detalhes", save.name))
        .min_h(px(72.0))
        .justify_center()
        .px(px(16.0))
        .py(px(12.0))
        .rounded(px(4.0))
        .bg(move || palette.get().item)
        .active(|style| style.opacity(0.7))
        .child(
            text(save.name.clone())
                .text_size(px(16.0))
                .text_color(move || palette.get().text),
        )
        .child(
            text(progress)
                .text_size(px(14.0))
                .tabular_nums()
                .text_color(move || palette.get().quiet_text),
        )
        .on_press(move || opened.set(Some(save.clone())))
}

fn panel(palette: Signal<Palette>, note: Signal<SharedString>) -> impl IntoElement {
    let share = move || {
        spawn(async move {
            let glance = samples::glance(unix_ms() as u64);
            note.set(match bridge::call("showGlance", &glance).await {
                Ok(_) => "Widget e botão atualizados".into(),
                Err(error) => error.into(),
            });
        });
    };
    view()
        .p(px(24.0))
        .pb_safe_area_plus(px(24.0))
        .gap(px(16.0))
        .rounded_t(px(32.0))
        .bg(move || palette.get().panel)
        .child(
            text("14 saves para enviar")
                .text_size(px(28.0))
                .text_color(move || palette.get().on_panel)
                .role(AccessibilityRole::Header),
        )
        .child(
            text(note)
                .text_size(px(14.0))
                .text_color(move || palette.get().on_panel),
        )
        .child(
            button()
                .min_h(px(56.0))
                .items_center()
                .justify_center()
                .rounded(px(28.0))
                .bg(move || palette.get().button)
                .active(|style| style.rounded(px(16.0)))
                .on_press(share)
                .child(
                    text("Atualizar widget e botão")
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || palette.get().on_button),
                ),
        )
}

fn details(palette: Signal<Palette>, opened: Signal<Option<Save>>) -> impl IntoElement {
    let name = move || opened.get().map(|save| save.name).unwrap_or_default();
    let fact = move || {
        opened
            .get()
            .map(|save| samples::progress(&save))
            .unwrap_or_default()
    };
    sheet()
        .open(move || Some(opened.get().is_some()))
        .close_on_swipe(true)
        .on_open_change(move |event: &SheetEvent| {
            if let SheetEvent::OpenChange(false, _) = event {
                opened.set(None);
            }
        })
        .child(
            view()
                .p(px(24.0))
                .pb_safe_area_plus(px(24.0))
                .gap(px(8.0))
                .rounded_t(px(28.0))
                .bg(move || palette.get().surface)
                .child(
                    text(name)
                        .text_size(px(22.0))
                        .text_color(move || palette.get().text)
                        .role(AccessibilityRole::Header),
                )
                .child(
                    text(fact)
                        .text_size(px(16.0))
                        .text_color(move || palette.get().quiet_text),
                ),
        )
}
