//! Main screen: the games, their saves and the status panel at the bottom.

use heimdall_types::{Game, Save, SaveKind};
use heimdall_view::text;
use nsh_base::{button, collapsible};
use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use crate::arrivals::arrivals;
use crate::keeping::index;
use crate::pieces::{
    Face, Look, badge, cookie, icon, icon_button, main_button, panel_colors, progress_bar,
    snackbar, state_layer, text_button,
};
use crate::screens::Place;
use crate::theme::{
    EASE_OUT, Theme, Type, is_large_text, is_wide, panel_motion, safe_bottom, words,
};
use crate::ui::Ui;
use crate::{ahead, backups, clock, dialogs, drive, help, menu, pairing, setup, sheets, shortcuts};
use heimdall_view::icons::Icon;
use heimdall_view::outlook::{BadgeTone, Mark};
use heimdall_view::panel::{self, Group, Panel, PanelAction, Tone};
use heimdall_view::restore::{ACCEPT, Request};

/// The whole app: one screen at a time, and what opens over any of them.
pub fn home() -> impl IntoElement {
    let ui = Ui::new();
    let theme = ui.theme;
    ui.begin();
    on_back_press(move || ui.go_back());
    let panel_height = signal(0.0_f32);
    let place = computed(move || ui.place());
    view()
        .flex_1()
        .bg(theme.color(|p| p.surface_container))
        .child(dynamic(move || match place.get() {
            Place::Opening => view().flex_1().into_element(),
            Place::Setup => setup::setup(ui).into_element(),
            Place::Pairing => pairing::pairing(ui).into_element(),
            Place::Home => main_screen(ui, panel_height).into_element(),
        }))
        .child(snackbar(
            theme,
            ui.notice,
            move || {
                if place.get() != Place::Home || ui.is_home_covered() {
                    return safe_bottom() + 16.0;
                }
                let height = panel_height.get();
                if is_wide() {
                    (height + safe_bottom() + 24.0).min(window().height.0 - 72.0)
                } else {
                    height + 8.0
                }
            },
            move || ui.undo(),
        ))
        .child(sheets::details(ui))
        .child(help::help(ui))
        .child(ahead::ahead_sheet(ui))
        .child(shortcuts::shortcuts_sheet(ui))
        .child(menu::menu(ui))
        .child(dialogs::closing(ui))
        .child(dialogs::unpairing(ui))
        .child(dialogs::restoring(ui))
        .children(samples_only(ui))
}

fn main_screen(ui: Ui, panel_height: Signal<f32>) -> impl IntoElement {
    view()
        .flex_1()
        .child(top_bar(ui))
        .child(backups::screen(ui))
        .child(drive::screen(ui))
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                // It stays as it was behind the backups.
                .style_when(move || ui.is_home_covered(), |s| s.hidden())
                .style_when(is_wide, |s| s.flex_row())
                .child(
                    scroll().flex_1().child(
                        view()
                            .gap(px(12.0))
                            .pt(px(4.0))
                            .px(px(16.0))
                            .pb(px(24.0))
                            .child(arrivals(ui))
                            .children(Game::ALL.map(|game| game_section(ui, game))),
                    ),
                )
                .child(status_panel(ui, panel_height)),
        )
}

#[cfg(not(feature = "samples"))]
fn samples_only(_ui: Ui) -> [AnyElement; 0] {
    []
}

/// What is not yet part of the app.
#[cfg(feature = "samples")]
fn samples_only(ui: Ui) -> [AnyElement; 3] {
    use crate::{scenes, stages};
    [
        scenes::states(ui).into_element(),
        scenes::pieces(ui).into_element(),
        stages::stages(ui).into_element(),
    ]
}

fn top_bar(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let line = computed(move || {
        ui.reading.with(|reading| {
            let linked = reading.outlook.as_ref().filter(|o| o.is_linked());
            match (linked, &reading.snapshot) {
                (Some(outlook), _) => Some(format!("Pareado com o {}", outlook.peer)),
                (None, Some(snapshot)) => Some(text::read_label(
                    clock::moment(snapshot.taken_at),
                    clock::moment(ui.now.get()),
                )),
                (None, None) => None,
            }
        })
    });
    view()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .style_when(move || ui.is_home_covered(), |s| s.hidden())
        .pt_safe_area()
        .px(px(4.0))
        .child(
            view()
                .flex_1()
                .justify_center()
                .min_h(px(64.0))
                .px(px(16.0))
                .child(
                    words("Heimdall", Type::TitleLarge, theme.color(|p| p.on_surface))
                        .role(AccessibilityRole::Header),
                )
                .child(dynamic(move || {
                    line.get().map(|line| {
                        words(
                            line,
                            Type::BodyMedium,
                            theme.color(|p| p.on_surface_variant),
                        )
                        .tabular_nums()
                    })
                })),
        )
        .child(icon_button(theme, Icon::History, "Backups", move || {
            ui.open_backups(None);
        }))
        .child(icon_button(theme, Icon::More, "Mais opções", move || {
            ui.is_menu_open.set(true);
        }))
}

/// One game with its saves, which the person opens and closes. A summary stands for them
/// while closed.
fn game_section(ui: Ui, game: Game) -> impl IntoElement {
    let collapsed = ui.collapsed[index(game)];
    let group = computed(move || {
        ui.reading.with(|reading| {
            let only_there = reading
                .outlook
                .as_ref()
                .map_or_else(Vec::new, |o| o.only_there(game));
            panel::group(
                game,
                reading.status.as_ref(),
                reading.snapshot.as_ref(),
                reading.failure.is_some(),
            )
            .with_more(only_there)
        })
    });
    let summary = computed(move || {
        group.with(|group| {
            // A folder that did not open matters more than the comparison.
            if group.has_problem {
                return (BadgeTone::Problem, group.summary.clone());
            }
            ui.reading
                .with(|r| r.outlook.as_ref()?.summary(&group.saves))
                .unwrap_or_else(|| (BadgeTone::Quiet, group.summary.clone()))
        })
    });
    section(ui, game, collapsed, summary, group_content(ui, group))
}

/// What the lists of saves and of backups have in common.
pub fn section(
    ui: Ui,
    game: Game,
    collapsed: Signal<bool>,
    summary: Memo<(BadgeTone, String)>,
    content: impl IntoElement,
) -> impl IntoElement {
    let theme = ui.theme;
    let ink = theme.color(|p| p.on_surface);
    let quiet = theme.color(|p| p.on_surface_variant);
    let chevron = view()
        .mr(px(8.0))
        .rotate(move || deg(if collapsed.get() { 0.0 } else { 180.0 }))
        .style_when(
            || !reduce_motion(),
            |s| {
                s.transition_transform()
                    .duration(300.0)
                    .ease_bezier(0.2, 0.0, 0.0, 1.0)
            },
        )
        .child(icon(Icon::Chevron, 24.0, quiet));
    let header = button()
        .on_press(move || {
            collapsed.update(|collapsed| *collapsed = !*collapsed);
            ui.keep_groups();
        })
        .expanded(move || Some(!collapsed.get()))
        .group()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .min_h(px(64.0))
        .px(px(16.0))
        .py(px(8.0))
        .overflow_hidden()
        .bg(theme.color(|p| p.surface_bright))
        .child(state_layer(ink))
        .child(game_icon(ui, game))
        .child(
            view()
                .flex_1()
                .child(words(game.name(), Type::TitleMedium, ink))
                .child(when(collapsed, move || {
                    dynamic(move || {
                        let (tone, label) = summary.get();
                        let mark = match tone {
                            BadgeTone::Problem => Mark::Icon(Icon::Error),
                            BadgeTone::Question => Mark::Icon(Icon::Choose),
                            BadgeTone::Quiet | BadgeTone::Moving => Mark::None,
                        };
                        badge(theme, tone, mark, label)
                    })
                })),
        )
        .child(chevron);
    collapsible()
        .open(move || !collapsed.get())
        .reveal(true)
        .reveal_spring(Some(Spring::new(300.0)))
        .overflow_hidden()
        .rounded(px(20.0))
        .child(header)
        .content(content)
}

fn game_icon(ui: Ui, game: Game) -> impl IntoElement {
    let theme = ui.theme;
    let source = computed(move || {
        ui.reading.with(|reading| {
            let games = &reading.status.as_ref()?.games;
            games.iter().find(|g| g.game == game)?.icon.clone()
        })
    });
    let is_broken = signal(false);
    dynamic(move || match source.get().filter(|_| !is_broken.get()) {
        Some(source) => image(source)
            .size(px(40.0))
            .object_fit(ResizeMode::Contain)
            .on_error(move |_: &str| is_broken.set(true))
            .accessibility_elements_hidden(true)
            .into_element(),
        None => view()
            .size(px(40.0))
            .items_center()
            .justify_center()
            .rounded(px(20.0))
            .bg(theme.color(|p| p.surface_container_highest))
            .child(icon(
                Icon::NoGame,
                24.0,
                theme.color(|p| p.on_surface_variant),
            ))
            .into_element(),
    })
}

/// The space and the surface of an item of the segmented list.
fn item(theme: Theme) -> View {
    view()
        .mt(px(2.0))
        .rounded(px(4.0))
        .bg(theme.color(|p| p.surface_bright))
}

fn group_content(ui: Ui, group: Memo<Group>) -> impl IntoElement {
    let theme = ui.theme;
    let ink = theme.color(|p| p.on_surface);
    let quiet = theme.color(|p| p.on_surface_variant);
    let note = move |title: &'static str, line: String| {
        item(theme)
            .pt(px(12.0))
            .pr(px(16.0))
            .pb(px(16.0))
            .pl(px(68.0))
            .child(words(title, Type::BodyLarge, ink))
            .child(words(line, Type::BodyMedium, quiet).mt(px(4.0)))
    };
    let interrupted = computed(move || group.with(|g| g.interrupted.clone()));
    let notice = computed(move || group.with(|g| g.notice));
    let is_reading = computed(move || group.with(|g| g.skeleton));
    view()
        .child(each(
            move || group.with(|g| g.saves.clone()),
            |save: &Save| save.id.clone(),
            move |save, _| save_row(ui, save),
        ))
        .child(dynamic(move || {
            interrupted
                .get()
                .iter()
                .map(|save| {
                    note(panel::INTERRUPTED.0, panel::interrupted_text(save)).child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .gap_x(px(8.0))
                            .mt(px(4.0))
                            .mb(px(-8.0))
                            .ml(px(-12.0))
                            .children(ways_out(ui, save)),
                    )
                })
                .collect::<Vec<_>>()
        }))
        .child(dynamic(move || {
            notice
                .get()
                .map(|(title, next_step)| note(title, next_step.into()))
        }))
        .child(when(is_reading, move || skeleton(theme)))
}

/// Of a save that a restore left in pieces.
fn ways_out(ui: Ui, save: &Save) -> Vec<AnyElement> {
    let color = ui.theme.color(|p| p.primary);
    let kind = Type::LabelLarge;
    let id = save.id.clone();
    let has_backup = computed({
        let id = id.clone();
        move || ui.reading.with(|reading| reading.shelf.count_of(&id) > 0)
    });
    let restore = has_backup.get().then(|| {
        let open = move || ui.open_backups(Some(id.clone()));
        text_button(
            Some(Icon::Restore),
            "Restaurar um backup",
            kind,
            color,
            open,
        )
        .into_element()
    });
    let save = save.clone();
    let ask = move || ui.ask_restore(Request::accept(&save));
    let accept = text_button(Some(Icon::Check), ACCEPT, kind, color, ask).into_element();
    restore.into_iter().chain([accept]).collect()
}

fn skeleton(theme: Theme) -> impl IntoElement {
    let bone = move |width: f32, height: f32| {
        view()
            .w(px(width))
            .h(px(height))
            .rounded(px(height / 2.0))
            .bg(theme.color(|p| p.surface_container_high))
            .style_when(
                || !reduce_motion(),
                |s| s.animation(KeyframeAnimation::new(Keyframes::Pulse).duration(2800.0)),
            )
    };
    item(theme)
        .test_id("skeleton")
        .accessibility_elements_hidden(true)
        .flex_row()
        .items_center()
        .gap(px(20.0))
        .min_h(px(68.0))
        .pl(px(24.0))
        .child(bone(24.0, 24.0))
        .child(
            view()
                .gap(px(8.0))
                .child(bone(144.0, 14.0))
                .child(bone(96.0, 12.0)),
        )
}

fn save_row(ui: Ui, save: ReadSignal<Save>) -> impl IntoElement {
    let theme = ui.theme;
    let ink = theme.color(|p| p.on_surface);
    let quiet = theme.color(|p| p.on_surface_variant);
    let id = move || save.with(|save| save.id.clone());
    let shown = computed(move || ui.reading.with(|r| r.outlook.as_ref()?.badge(&id())));
    let date = computed(move || {
        if shown.with(|badge| badge.is_some_and(|badge| !badge.with_date)) {
            return None;
        }
        let version = ui
            .reading
            .with(|r| r.outlook.as_ref()?.moving_version(&id()).cloned())
            .unwrap_or_else(|| save.get());
        version.warning.is_none().then(|| {
            let saved = clock::moment(version.saved_at);
            text::support(&version, saved, clock::moment(ui.now.get()))
        })
    });
    let warning = computed(move || {
        // The badge already says that it did not open.
        let is_told = shown.with(|b| b.is_some_and(|b| b.tone == BadgeTone::Problem));
        let warning = save.with(|save| save.warning).filter(|_| !is_told)?;
        Some(text::warning(warning).0)
    });
    let spoken = move || {
        let (name, kind) = save.with(|save| (save.name.clone(), text::kind_label(save.kind)));
        let parts = [
            shown.get().map(|badge| badge.text.to_owned()),
            warning.get().map(ToOwned::to_owned),
            date.get(),
        ];
        let state = parts.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let hint = if shown.with(Option::is_some) {
            "Ver detalhes e comparar os celulares"
        } else {
            "Ver detalhes"
        };
        Some(SharedString::from(format!(
            "{name}, {kind}. {state}. {hint}"
        )))
    };
    let kind = save.with_untracked(|save| match save.kind {
        SaveKind::Farm => Icon::Farm,
        SaveKind::Character => Icon::Character,
        SaveKind::World => Icon::World,
    });
    let support = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(8.0))
        .child(dynamic(move || {
            shown
                .get()
                .map(|shown| badge(theme, shown.tone, shown.mark, shown.text))
        }))
        .child(dynamic(move || {
            warning
                .get()
                .map(|label| badge(theme, BadgeTone::Problem, Mark::Icon(Icon::Error), label))
        }))
        .child(dynamic(move || {
            date.get()
                .map(|date| words(date, Type::BodyMedium, quiet).tabular_nums())
        }));
    let more = view()
        .size(px(48.0))
        .items_center()
        .justify_center()
        .child(
            view()
                .absolute()
                .inset(px(4.0))
                .rounded(px(20.0))
                .bg(theme.color(|p| p.surface_container_high)),
        )
        .child(icon(Icon::Details, 22.0, quiet));
    button()
        .on_press(move || ui.open_save(save.with_untracked(|save| save.id.clone())))
        .accessibility_label(spoken)
        .has_popup(true)
        .group()
        .flex_row()
        .items_center()
        .gap(px(20.0))
        .min_h(px(68.0))
        .mt(px(2.0))
        .py(px(8.0))
        .pr(px(8.0))
        .pl(px(24.0))
        .style_when(is_large_text, |s| s.gap(px(12.0)).pl(px(16.0)))
        .overflow_hidden()
        .rounded(px(4.0))
        .bg(theme.color(|p| p.surface_bright))
        .child(state_layer(ink))
        .child(
            // Beside a name of many lines, it goes with the first.
            view()
                .style_with(|s| {
                    if is_large_text() {
                        s.self_start().mt(px((Type::BodyLarge.line() - 24.0) / 2.0))
                    } else {
                        s
                    }
                })
                .child(icon(kind, 24.0, quiet)),
        )
        .child(
            view()
                .flex_1()
                .child(words(
                    move || save.with(|save| save.name.clone()),
                    Type::BodyLarge,
                    ink,
                ))
                .child(support),
        )
        .child(more)
}

fn status_panel(ui: Ui, height: Signal<f32>) -> impl IntoElement {
    let Ui { theme, panel, .. } = ui;
    let tone = computed(move || panel.with(|p| p.tone));
    let ink = move || {
        let tone = tone.get();
        theme.0.with(|p| panel_colors(p, tone).1)
    };
    let title = computed(move || panel.with(|p| p.title.clone()));
    let support = computed(move || panel.with(Panel::whole_support));
    let shape = computed(move || panel.with(|p| p.shape));
    let progress = computed(move || panel.with(|p| p.progress.clone()));
    let primary = computed(move || panel.with(|p| p.primary));
    let secondary = computed(move || panel.with(|p| p.secondary));

    // The new state takes the place of the last one in the same commit, so its height
    // moves with it.
    let region = element_ref();
    let heading = element_ref();
    let enter = animated_value(1.0);
    let before = stored(None::<String>);
    let is_pressed = stored(false);
    effect(move || {
        let now = title.get();
        let has_changed = before
            .replace(Some(now.clone()))
            .is_some_and(|before| before != now);
        if !has_changed {
            return;
        }
        // The pressed button may be gone from this state.
        if is_pressed.replace(false) && untracked(screen_reader) {
            heading.set_accessibility_focus();
        }
        if !untracked(reduce_motion) {
            region.animate_layout(panel_motion());
            enter.set(0.0);
            enter.timing(1.0, 300.0, EASE_OUT);
        }
    });

    let is_busy = computed(move || ui.reading.with(|reading| reading.is_busy));
    // Looking again after everything went well, or just reading again, is optional.
    let look = move || {
        let is_optional = tone.get() == Tone::Neutral
            && !matches!(primary.get(), Some(PanelAction::Search | PanelAction::Pair));
        if is_optional {
            Look::Tonal
        } else {
            Look::Filled(tone.get())
        }
    };
    let run = move |action: PanelAction| {
        is_pressed.replace(true);
        ui.run(action);
    };
    let status = view()
        .style_when(
            move || shape.get().is_some() && !is_large_text(),
            |s| s.flex_row().items_center(),
        )
        .gap(px(16.0))
        .accessibility_live_region(|| LiveRegion::Polite)
        .child(dynamic(move || {
            shape.get().map(|shape| cookie(theme, shape))
        }))
        .child(
            view()
                .flex_shrink(1.0)
                .child(
                    words(move || title.get(), Type::HeadlineMedium, ink)
                        .letter_spacing(px(-0.28))
                        .role(AccessibilityRole::Header)
                        .test_id("panel-title")
                        .element_ref(&heading),
                )
                .child(dynamic(move || {
                    support
                        .get()
                        .map(|line| words(line, Type::BodyLarge, ink).mt(px(6.0)))
                })),
        );
    let copy = move || {
        view().child(progress_bar(theme, progress)).child(
            words(
                move || {
                    progress
                        .with(|p| p.as_ref()?.position.clone())
                        .unwrap_or_default()
                },
                Type::BodyMedium,
                ink,
            )
            .tabular_nums()
            .mt(px(8.0))
            // The bar says it.
            .accessibility_elements_hidden(true),
        )
    };
    let actions = move || {
        view()
            .flex_shrink_0()
            .px(px(24.0))
            .pt(px(20.0))
            .gap(px(4.0))
            .child(main_button(
                theme,
                move || {
                    let action = primary.get().unwrap_or(PanelAction::Refresh);
                    let reads = matches!(
                        action,
                        PanelAction::Refresh
                            | PanelAction::Retry
                            | PanelAction::Search
                            | PanelAction::Verify
                    );
                    if reads && is_busy.get() {
                        return Face {
                            busy: true,
                            disabled: true,
                            ..Face::new(look(), action.icon(), "Lendo os saves")
                        };
                    }
                    Face::new(look(), action.icon(), action.label())
                },
                move || {
                    if let Some(action) = primary.get_untracked() {
                        run(action);
                    }
                },
            ))
            .child(dynamic(move || {
                secondary.get().map(|action| {
                    text_button(
                        Some(action.icon()),
                        action.label(),
                        Type::TitleMedium,
                        ink,
                        move || run(action),
                    )
                })
            }))
    };
    view()
        .element_ref(&region)
        .test_id("panel")
        .flex_shrink_0()
        .on_layout(move |frame: &Bounds<Points>| height.set(frame.size.height.0))
        .overflow_hidden()
        .style_with(|s| {
            if is_wide() {
                s.self_end()
                    .w(px((window().width.0 * 0.45).clamp(280.0, 360.0)))
                    .max_h(relative(0.92))
                    .mr(px(16.0))
                    .mb(px(safe_bottom() + 16.0))
                    .pb(px(24.0))
                    .rounded(px(32.0))
            } else {
                s.max_h(relative(if is_large_text() { 0.6 } else { 0.72 }))
                    .pb(px(safe_bottom() + 16.0))
                    .rounded_t(px(32.0))
            }
        })
        .bg(move || {
            let tone = tone.get();
            theme.0.with(|p| panel_colors(p, tone).0)
        })
        .transition_colors()
        .duration(300.0)
        .child(
            scroll().flex_shrink(1.0).child(
                view()
                    .px(px(24.0))
                    .pt(px(24.0))
                    .bind_opacity(&enter.interpolate(&[0.0, 1.0], &[0.2, 1.0]))
                    .bind_translate_y(&enter.interpolate(&[0.0, 1.0], &[8.0, 0.0]))
                    .child(status)
                    .child(when(move || progress.with(Option::is_some), copy)),
            ),
        )
        .child(when(move || primary.with(Option::is_some), actions))
}
