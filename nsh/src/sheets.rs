//! The sheet of a save and, in place of the menu of the app, the list of made-up states.

use heimdall_types::{Comparison, Direction, Save, Warning};
use heimdall_view::compare::file_note;
use heimdall_view::text;
use nsh_base::button;
use nsh_core::prelude::*;

use crate::clock;
use crate::compare::Versions;
use crate::pieces::{
    Face, Look, bottom_sheet, icon, main_button, state_layer, step_progress, switch_row,
    text_button,
};
use crate::samples::Scene;
use crate::theme::{Theme, Type, words};
use crate::ui::Ui;
use heimdall_view::icons::Icon;
use heimdall_view::outlook::{Body, Decision, Story, direction_label};
use heimdall_view::panel::Tone;

/// What the sheet shows, so that a copy under way does not make it again at each step.
#[derive(Clone, PartialEq)]
struct Details {
    save: Save,
    compared: Option<Compared>,
    stale_note: Option<&'static str>,
    file: Option<String>,
}

#[derive(Clone, PartialEq)]
struct Compared {
    story: Story,
    comparison: Comparison,
    peer: String,
}

impl Details {
    fn read(ui: Ui) -> Option<Self> {
        let id = ui.opened.get()?;
        ui.reading.with(|reading| {
            let save = reading.save(&id)?;
            let outlook = reading.outlook.as_ref();
            let own: Vec<Save> = reading
                .snapshot
                .iter()
                .flat_map(|snapshot| &snapshot.games)
                .flat_map(|game| game.saves.clone())
                .collect();
            let is_out_of_reach = reading.status.as_ref().is_some_and(|s| !s.is_ready());
            Some(Self {
                compared: outlook.and_then(|outlook| {
                    Some(Compared {
                        story: outlook.story(&id)?,
                        comparison: outlook.comparison(&id)?.clone(),
                        peer: outlook.peer.clone(),
                    })
                }),
                stale_note: if is_out_of_reach {
                    Some("Dados da última leitura. O Heimdall está sem acesso aos saves.")
                } else if reading.failure.is_some() {
                    Some("Dados da última leitura que funcionou.")
                } else {
                    None
                },
                file: file_note(outlook, &save, &own),
                save,
            })
        })
    }

    fn title(&self) -> String {
        match &self.compared {
            Some(compared) => compared.story.title.clone(),
            None => self.save.name.clone(),
        }
    }
}

pub fn details(ui: Ui) -> impl IntoElement {
    let shown = computed(move || Details::read(ui));
    bottom_sheet(
        ui.theme,
        ui.is_sheet_open,
        move || {
            shown
                .with(|shown| shown.as_ref().map(Details::title))
                .unwrap_or_default()
                .into()
        },
        move || view().children(shown.get().map(|shown| content(ui, shown))),
        move || shown.get().and_then(|shown| decisions(ui, &shown)),
    )
}

fn content(ui: Ui, details: Details) -> impl IntoElement {
    let theme = ui.theme;
    let ink = theme.color(|p| p.on_surface);
    let quiet = theme.color(|p| p.on_surface_variant);
    let paragraph = move |line: SharedString| words(line, Type::BodyLarge, ink).mt(px(6.0));
    let title = details.title();
    let Details {
        save,
        compared,
        stale_note,
        file,
    } = details;
    let lead = compared.as_ref().map(|compared| {
        let is_choice = compared.story.body == Body::Choice;
        let lead = compared.story.lead.clone();
        words(
            move || {
                let picked = ui.picked.get().filter(|_| is_choice);
                let consequence = picked.and_then(|direction| {
                    ui.reading
                        .with(|r| Some(r.outlook.as_ref()?.consequence(direction)))
                });
                consequence.unwrap_or_else(|| lead.clone())
            },
            Type::BodyLarge,
            ink,
        )
        .mt(px(6.0))
        .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
    });
    let body = match &compared {
        Some(Compared {
            story,
            comparison,
            peer,
        }) if matches!(story.body, Body::Sides(_) | Body::Choice) => view()
            .children(side_warnings(theme, comparison, peer))
            .child(Versions::new(theme, comparison, peer, story.body, ui.picked, ui.now).view()),
        _ => {
            let failure = compared.and_then(|compared| compared.story.failure);
            view()
                .children(failure.map(|reason| alert(theme, words(reason, Type::BodyLarge, ink))))
                .children(save.warning.map(|warning| {
                    let (title, explanation) = text::warning(warning);
                    warning_note(theme, title.into(), explanation)
                }))
                .children(facts(ui, &save))
        }
    };
    view()
        .child(
            words(title, Type::HeadlineSmall, ink)
                .role(AccessibilityRole::Header)
                .test_id("sheet-title"),
        )
        .children(stale_note.map(|note| paragraph(note.into())))
        .children(lead)
        .child(body)
        .child(words(text::description(&save), Type::BodyMedium, quiet).mt(px(12.0)))
        .children(file.map(|file| words(file, Type::BodyMedium, quiet).mt(px(4.0))))
}

/// A damaged version must not be picked, or replace the other, unnoticed.
fn side_warnings(theme: Theme, comparison: &Comparison, peer: &str) -> Vec<View> {
    let place = |save: &Option<Save>, place: String| {
        let warning: Warning = save.as_ref()?.warning?;
        let (title, explanation) = text::warning(warning);
        Some(warning_note(theme, format!("{title} {place}"), explanation))
    };
    [
        place(&comparison.here, "neste celular".into()),
        place(&comparison.there, format!("no {peer}")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn alert(theme: Theme, message: impl IntoElement) -> View {
    view()
        .flex_row()
        .gap(px(12.0))
        .mt(px(16.0))
        .child(icon(Icon::Error, 24.0, theme.color(|p| p.error)))
        .child(view().flex_1().child(message))
}

fn warning_note(theme: Theme, title: String, explanation: &'static str) -> View {
    alert(
        theme,
        view()
            .gap(px(2.0))
            .child(words(
                title,
                Type::TitleMedium,
                theme.color(|p| p.on_surface),
            ))
            .child(words(
                explanation,
                Type::BodyMedium,
                theme.color(|p| p.on_surface_variant),
            )),
    )
}

fn facts(ui: Ui, save: &Save) -> Option<View> {
    let theme = ui.theme;
    let facts = text::facts(save, clock::moment(save.saved_at), clock::moment(ui.now));
    (!facts.is_empty()).then(|| {
        view()
            .mt(px(16.0))
            .px(px(16.0))
            .py(px(6.0))
            .rounded(px(20.0))
            .bg(theme.color(|p| p.surface_container_high))
            .children(facts.into_iter().map(|(name, value)| {
                view()
                    .accessible(true)
                    .label(format!("{name}, {value}"))
                    .flex_row()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap_x(px(16.0))
                    .py(px(9.0))
                    .child(words(
                        name,
                        Type::BodyMedium,
                        theme.color(|p| p.on_surface_variant),
                    ))
                    .child(
                        words(value, Type::BodyLarge, theme.color(|p| p.on_surface)).tabular_nums(),
                    )
            }))
    })
}

/// What the person can do about this save from its sheet.
fn decisions(ui: Ui, details: &Details) -> Option<View> {
    let compared = details.compared.as_ref()?;
    let id = details.save.id.clone();
    let leave_id = id.clone();
    let leave = text_button(
        Some(Icon::Check),
        "Deixar como está",
        Type::TitleMedium,
        ui.theme.color(|p| p.primary),
        move || ui.decide(leave_id.clone(), Decision::Leave),
    );
    let filled = Look::Filled(Tone::Neutral);
    let main = match compared.story.body {
        Body::Choice => {
            let peer = compared.peer.clone();
            main_button(
                ui.theme,
                move || match ui.picked.get() {
                    None => Face {
                        icon: None,
                        disabled: true,
                        ..Face::new(filled, Icon::Check, "Escolha uma versão")
                    },
                    Some(Direction::Send) => {
                        Face::new(filled, Icon::Check, "Manter a deste celular")
                    }
                    Some(Direction::Receive) => {
                        Face::new(filled, Icon::Check, format!("Manter a do {peer}"))
                    }
                },
                move || {
                    if let Some(direction) = ui.picked.get_untracked() {
                        ui.decide(id.clone(), Decision::Copy(direction));
                    }
                },
            )
            .into_element()
        }
        Body::BringBack(direction) => main_button(
            ui.theme,
            move || {
                let mark = match direction {
                    Direction::Send => Icon::Upload,
                    Direction::Receive => Icon::Download,
                };
                Face::new(
                    filled,
                    mark,
                    format!("{} de novo", direction_label(direction)),
                )
            },
            move || ui.decide(id.clone(), Decision::Copy(direction)),
        )
        .into_element(),
        Body::Facts | Body::Sides(_) => return None,
    };
    Some(view().pt(px(12.0)).gap(px(4.0)).child(main).child(leave))
}

/// Where the app has its menu. Each line puts the screen in one state.
pub fn states(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let line = move |label: &'static str, run: Box<dyn Fn()>| {
        let ink = theme.color(|p| p.on_surface);
        button()
            .test_id(label)
            .on_press(run)
            .group()
            .justify_center()
            .min_h(px(48.0))
            .py(px(8.0))
            .px(px(12.0))
            .mx(px(-12.0))
            .overflow_hidden()
            .rounded(px(12.0))
            .child(state_layer(ink))
            .child(words(label, Type::BodyLarge, ink))
    };
    bottom_sheet(
        theme,
        ui.is_menu_open,
        || "Estados de exemplo".into(),
        move || {
            view()
                .child(
                    words(
                        "Estados de exemplo",
                        Type::HeadlineSmall,
                        theme.color(|p| p.on_surface),
                    )
                    .role(AccessibilityRole::Header)
                    .mb(px(8.0)),
                )
                .children(
                    Scene::ALL.map(|(scene, label)| line(label, Box::new(move || ui.show(scene)))),
                )
                .child(line(
                    "Peças",
                    Box::new(move || {
                        ui.is_menu_open.set(false);
                        ui.are_pieces_open.set(true);
                    }),
                ))
                .child(line(
                    "Atualizar widget e botão",
                    Box::new(move || ui.share()),
                ))
                .child(line(
                    "Verificar acesso",
                    Box::new(move || ui.check_access()),
                ))
        },
        || None::<View>,
    )
}

/// The pieces that the main screen does not use yet.
pub fn pieces(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let steps = signal([true, false, false]);
    let first = signal(true);
    let second = signal(false);
    bottom_sheet(
        theme,
        ui.are_pieces_open,
        || "Peças".into(),
        move || {
            view()
                .gap(px(16.0))
                .child(
                    words("Peças", Type::HeadlineSmall, theme.color(|p| p.on_surface))
                        .role(AccessibilityRole::Header),
                )
                .child(
                    view()
                        .child(switch_row(theme, "Avisar quando terminar", first))
                        .child(switch_row(theme, "Mostrar os mundos", second)),
                )
                .child(step_progress(theme, move || steps.get()))
                .child(main_button(
                    theme,
                    || Face::new(Look::Tonal, Icon::Check, "Próxima etapa"),
                    move || {
                        steps.update(|steps| match steps.iter().position(|done| !done) {
                            Some(next) => steps[next] = true,
                            None => *steps = [false; 3],
                        });
                    },
                ))
                .child(main_button(
                    theme,
                    || Face {
                        busy: true,
                        disabled: true,
                        ..Face::new(Look::Tonal, Icon::Refresh, "Lendo os saves")
                    },
                    || {},
                ))
                .child(text_button(
                    Some(Icon::Restore),
                    "Mostrar um aviso",
                    Type::TitleMedium,
                    theme.color(|p| p.primary),
                    move || {
                        ui.are_pieces_open.set(false);
                        ui.notify("Backup de Fazenda Cambucá restaurado", true);
                    },
                ))
        },
        || None::<View>,
    )
}
