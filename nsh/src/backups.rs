//! Backups screen: the copies kept on this phone, by game and by day. It takes the place
//! of the main one, which stays as it was behind.

use heimdall_host::BACKUPS_FOLDER;
use heimdall_view::backups::{
    Day, EMPTY, GameGroup, Row, closing_note, current, empty_note, groups, left_behind_note,
};
use heimdall_view::icons::Icon;
use heimdall_view::outlook::{BadgeTone, Mark};
use heimdall_view::panel::PanelAction;
use heimdall_view::problem::Problem;
use heimdall_view::restore::Request;
use heimdall_view::text;
use nsh_base::button;
use nsh_core::prelude::*;
use nsh_core::{LiveRegion, RevealOptions, ScrollAlignment};

use crate::clock;
use crate::home::section;
use crate::keeping::index;
use crate::pieces::{badge, icon, icon_button, spinner, state_layer};
use crate::theme::{Theme, Type, is_large_text, safe_bottom, words};
use crate::ui::Ui;

pub fn screen(ui: Ui) -> impl IntoElement {
    when(ui.keeping.are_backups_open, move || {
        on_back_press(move || {
            ui.keeping.are_backups_open.set(false);
            true
        });
        content(ui)
    })
}

fn content(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let quiet = theme.color(|p| p.on_surface_variant);
    let list = computed(move || {
        // Also after a trip to another time zone, which changes the days.
        ui.now.get();
        ui.reading.with(|reading| {
            let backups = reading.shelf.backups.as_ref()?;
            Some(groups(backups, reading.snapshot.as_ref(), clock::moment))
        })
    });
    let problem = computed(move || ui.reading.with(|reading| reading.backups_problem()));
    let is_loading = computed(move || list.with(Option::is_none) && problem.with(Option::is_none));
    let is_empty = computed(move || list.with(|l| l.as_ref().is_some_and(Vec::is_empty)));
    let has_groups = computed(move || list.with(|l| l.as_ref().is_some_and(|l| !l.is_empty())));
    let notes = computed(move || {
        ui.reading.with(|reading| {
            let shelf = &reading.shelf;
            let notes = [shelf.not_moved.clone(), left_behind_note(shelf.left_behind)];
            notes.into_iter().flatten().collect::<Vec<_>>()
        })
    });
    let aside = move |text: String| {
        words(text, Type::BodyMedium, quiet)
            .px(px(16.0))
            .pt(px(16.0))
    };
    view().flex_1().min_h(px(0.0)).child(top_bar(ui)).child(
        scroll().flex_1().test_id("backups").child(
            view()
                .pt(px(4.0))
                .px(px(16.0))
                .pb(move || px(safe_bottom() + 16.0))
                .child(
                    view()
                        .accessibility_live_region(|| LiveRegion::Polite)
                        .child(dynamic(move || {
                            problem.get().map(|problem| problem_card(ui, problem))
                        })),
                )
                .child(when(is_loading, move || skeleton(theme)))
                .child(dynamic(move || {
                    let notes = notes.get().into_iter();
                    notes
                        .map(|note| failure_note(theme, note))
                        .collect::<Vec<_>>()
                }))
                .child(when(is_empty, move || {
                    view()
                        .child(
                            words(EMPTY, Type::TitleMedium, theme.color(|p| p.on_surface))
                                .role(AccessibilityRole::Header)
                                .px(px(16.0))
                                .pt(px(16.0)),
                        )
                        .child(aside(empty_note(BACKUPS_FOLDER)).pt(px(4.0)))
                }))
                .child(when(has_groups, move || {
                    view()
                        .child(view().gap(px(12.0)).child(each(
                            move || list.get().unwrap_or_default(),
                            |group: &GameGroup| group.game,
                            move |group, _| game_backups(ui, group),
                        )))
                        .child(aside(closing_note(BACKUPS_FOLDER)))
                })),
        ),
    )
}

fn top_bar(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let heading = element_ref();
    effect(move || {
        if untracked(screen_reader) {
            heading.set_accessibility_focus();
        }
    });
    view()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .pt_safe_area()
        .px(px(4.0))
        .child(icon_button(theme, Icon::Back, "Voltar", move || {
            ui.keeping.are_backups_open.set(false);
        }))
        .child(
            view()
                .flex_1()
                .justify_center()
                .min_h(px(64.0))
                .px(px(8.0))
                .child(
                    words("Backups", Type::TitleLarge, theme.color(|p| p.on_surface))
                        .role(AccessibilityRole::Header)
                        .test_id("backups-title")
                        .element_ref(&heading),
                )
                .child(words(
                    "Deste celular",
                    Type::BodyMedium,
                    theme.color(|p| p.on_surface_variant),
                )),
        )
}

/// One line of the list of a game. Days and rows are told apart by their keys, so that they
/// stay in place, with the focus, when a reload changes the others.
#[derive(Clone, PartialEq)]
enum Line {
    Day(Day),
    Row(Row),
}

impl Line {
    fn key(&self) -> (Option<i64>, String) {
        match self {
            Self::Day(day) => (day.key(), String::new()),
            Self::Row(row) => (None, row.backup.id.clone()),
        }
    }
}

fn game_backups(ui: Ui, group: ReadSignal<GameGroup>) -> impl IntoElement {
    let game = group.with_untracked(|group| group.game);
    let summary = computed(move || {
        let count = group.with(GameGroup::count);
        (BadgeTone::Quiet, text::backups(count))
    });
    let lines = move || {
        let mut lines = Vec::new();
        for mut day in group.with(|group| group.days.clone()) {
            let rows = std::mem::take(&mut day.rows);
            lines.push(Line::Day(day));
            lines.extend(rows.into_iter().map(Line::Row));
        }
        lines
    };
    let content = view().child(each(lines, Line::key, move |line, _| {
        // What a key stands for never changes from one to the other.
        match line.get_untracked() {
            Line::Day(_) => day_title(ui, line).into_element(),
            Line::Row(row) => backup_row(ui, line, row).into_element(),
        }
    }));
    section(
        ui,
        game,
        ui.keeping.collapsed[index(game)],
        summary,
        content,
    )
}

fn day_title(ui: Ui, line: ReadSignal<Line>) -> impl IntoElement {
    let title = move || {
        let moment = line.with(|line| match line {
            Line::Day(day) => day.moment,
            Line::Row(_) => None,
        });
        text::day_title(moment, clock::moment(ui.now.get()))
    };
    words(title, Type::LabelLarge, ui.theme.color(|p| p.primary))
        .role(AccessibilityRole::Header)
        .pt(px(16.0))
        .px(px(16.0))
        .pb(px(8.0))
}

fn backup_row(ui: Ui, line: ReadSignal<Line>, first: Row) -> impl IntoElement {
    let theme = ui.theme;
    let backup = first.backup;
    // The save may have another name after a reload.
    let title = computed(move || {
        line.with(|line| match line {
            Line::Row(row) => row.title.clone(),
            Line::Day(_) => String::new(),
        })
    });
    let is_landing = {
        let id = backup.id.clone();
        ui.keeping
            .target
            .with_untracked(|target| target.as_ref() == Some(&id))
    };
    let on = move |normal: fn(&crate::theme::Palette) -> AdaptiveColor| {
        theme.color(if is_landing {
            |p| p.on_secondary_container
        } else {
            normal
        })
    };
    let ink = on(|p| p.on_surface);
    let quiet = on(|p| p.on_surface_variant);
    let accent = on(|p| p.primary);
    let detail = text::backup_progress(&backup.save);
    let created_at = backup.created_at;
    let time = (created_at > 0).then(|| clock::moment(created_at).time());
    let support: Vec<String> = time.into_iter().chain([detail]).collect();
    let warning = backup.save.warning.map(|warning| text::warning(warning).0);
    let spoken = {
        let support = support.join(", ");
        move || {
            let state = [Some(support.as_str()), warning].into_iter().flatten();
            let state = state.collect::<Vec<_>>().join(", ");
            SharedString::from(format!("{}, {state}. Restaurar", title.get()))
        }
    };
    let ask = move || {
        let request = ui.reading.with_untracked(|reading| {
            let is_up_to_date = reading.failure.is_none();
            let current = current(&backup.save, reading.snapshot.as_ref(), is_up_to_date);
            let now = ui.now.get_untracked();
            Request::restore(&backup, title.get_untracked(), current, now, clock::moment)
        });
        ui.ask_restore(request);
    };
    let place = element_ref();
    if is_landing {
        effect(move || {
            let mut options = RevealOptions::default();
            options.vertical = ScrollAlignment::Center;
            options.animated = false;
            place.reveal(options);
            if untracked(screen_reader) {
                place.set_accessibility_focus();
            }
        });
    }
    button()
        .on_press(ask)
        .accessibility_label(spoken)
        .has_popup(true)
        .group()
        .element_ref(&place)
        .flex_row()
        .items_center()
        .gap(px(16.0))
        .min_h(px(72.0))
        .mt(px(2.0))
        .px(px(16.0))
        .py(px(10.0))
        .style_when(is_large_text, |s| s.flex_col().items_start().gap(px(4.0)))
        .overflow_hidden()
        .rounded(px(4.0))
        .bg(theme.color(if is_landing {
            |p| p.secondary_container
        } else {
            |p| p.surface_bright
        }))
        .child(state_layer(ink))
        .child(
            view()
                .style_when(|| !is_large_text(), |s| s.flex_1())
                .child(words(move || title.get(), Type::BodyLarge, ink))
                .child(
                    view().flex_row().flex_wrap().gap_x(px(8.0)).children(
                        support
                            .into_iter()
                            .map(|part| words(part, Type::BodyMedium, quiet).tabular_nums()),
                    ),
                )
                .children(
                    warning.map(|label| {
                        badge(theme, BadgeTone::Problem, Mark::Icon(Icon::Error), label)
                    }),
                ),
        )
        .child(
            view()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.0))
                .child(icon(Icon::Restore, 20.0, accent))
                .child(words("Restaurar", Type::LabelLarge, accent)),
        )
}

fn failure_note(theme: Theme, note: String) -> impl IntoElement {
    view()
        .flex_row()
        .gap(px(8.0))
        .px(px(16.0))
        .pt(px(16.0))
        .pb(px(12.0))
        .child(icon(Icon::Error, 20.0, theme.color(|p| p.error)))
        .child(words(note, Type::BodyMedium, theme.color(|p| p.on_surface)).flex_1())
}

/// What went wrong, with the way out.
fn problem_card(ui: Ui, problem: Problem) -> impl IntoElement {
    let theme = ui.theme;
    let ink = theme.color(|p| p.on_tertiary_container);
    let Problem {
        title,
        reason,
        action,
    } = problem;
    let is_retrying = computed(move || {
        let is_busy = ui.reading.with(|r| r.is_busy || r.shelf.is_busy);
        action == PanelAction::Retry && is_busy
    });
    view()
        .mb(px(16.0))
        .px(px(16.0))
        .pt(px(16.0))
        .pb(px(8.0))
        .rounded(px(24.0))
        .bg(theme.color(|p| p.tertiary_container))
        .child(words(title, Type::TitleMedium, ink))
        .child(words(reason, Type::BodyMedium, ink).mt(px(4.0)))
        .child(
            button()
                .disabled(is_retrying)
                .on_press(move || ui.run(action))
                .group()
                .self_start()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .min_h(px(48.0))
                .mt(px(4.0))
                .ml(px(-12.0))
                .px(px(12.0))
                .py(px(8.0))
                .overflow_hidden()
                .rounded(px(24.0))
                .child(state_layer(ink))
                .child(dynamic(move || {
                    if is_retrying.get() {
                        spinner(20.0, ink)
                    } else {
                        icon(action.icon(), 20.0, ink)
                    }
                }))
                .child(words(action.label(), Type::TitleMedium, ink).flex_shrink(1.0)),
        )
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
    view()
        .role(AccessibilityRole::Status)
        .label("Lendo os backups")
        .gap(px(2.0))
        .overflow_hidden()
        .rounded(px(20.0))
        .children((0..3).map(move |_| {
            view()
                .accessibility_elements_hidden(true)
                .justify_center()
                .gap(px(8.0))
                .min_h(px(72.0))
                .px(px(16.0))
                .rounded(px(4.0))
                .bg(theme.color(|p| p.surface_bright))
                .child(bone(144.0, 14.0))
                .child(bone(96.0, 12.0))
        }))
}
