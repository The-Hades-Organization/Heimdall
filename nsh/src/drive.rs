//! Screen of the Google Drive of the person. It takes the place of the main one, as the
//! backups do.

use heimdall_host::{Drive, Task};
use heimdall_types::{CloudState, CloudVersion, Game};
use heimdall_view::drive::{
    self as view_of, AUTO, AUTO_SUPPORT, BRING, EMPTY, FACTS, INTRO, KEPT, LIST, RETRY, SEND,
    SENDING, SENT, SIGN_IN, SIGN_OUT, SIGN_OUT_NOTE, TITLE,
};
use heimdall_view::icons::Icon;
use heimdall_view::panel::Tone;
use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use crate::ahead::caution_box;
use crate::cards::{self, Label, live_button};
use crate::clock;
use crate::pieces::{Face, Look, icon, icon_button, main_button, spinner, switch_line};
use crate::screens::Ask;
use crate::theme::{Type, safe_bottom, words};
use crate::ui::Ui;

pub fn screen(ui: Ui) -> impl IntoElement {
    when(ui.keeping.is_drive_open, move || content(ui))
}

fn of<T: Clone + PartialEq + 'static>(ui: Ui, part: impl Fn(&Drive) -> T + 'static) -> Memo<T> {
    computed(move || ui.reading.with(|reading| part(&reading.screens.drive)))
}

fn content(ui: Ui) -> impl IntoElement {
    let state = of(ui, |drive| drive.state);
    let problem = of(ui, |drive| {
        let (task, trouble) = drive.trouble.as_ref()?;
        Some((task.clone(), view_of::problem(trouble)))
    });
    view().flex_1().min_h(px(0.0)).child(top_bar(ui)).child(
        scroll().flex_1().test_id("drive").child(
            view()
                .gap(px(16.0))
                .pt(px(4.0))
                .px(px(16.0))
                .pb(move || px(safe_bottom() + 16.0))
                .child(
                    view()
                        .accessibility_live_region(|| LiveRegion::Polite)
                        .child(dynamic(move || {
                            let (task, problem) = problem.get()?;
                            Some(problem_card(ui, task, problem))
                        })),
                )
                .child(dynamic(move || match state.get() {
                    None => waiting(ui).into_element(),
                    Some(CloudState::SignedIn) => signed_in(ui).into_element(),
                    Some(_) => signed_out(ui).into_element(),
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
            ui.keeping.is_drive_open.set(false);
        }))
        .child(
            view()
                .flex_1()
                .justify_center()
                .min_h(px(64.0))
                .px(px(8.0))
                .child(
                    words(TITLE, Type::TitleLarge, theme.color(|p| p.on_surface))
                        .role(AccessibilityRole::Header)
                        .test_id("drive-title")
                        .element_ref(&heading),
                ),
        )
}

/// Until Android says whether there is an account, or Drive what it has.
fn waiting(ui: Ui) -> impl IntoElement {
    let is_busy = of(ui, |drive| drive.task.is_some());
    let color = ui.theme.color(|p| p.primary);
    when(is_busy, move || {
        view()
            .role(AccessibilityRole::Status)
            .label("Carregando")
            .items_center()
            .py(px(32.0))
            .child(spinner(32.0, color))
    })
}

/// The way out of a permission is Google; of the rest, the same thing again.
fn problem_card(ui: Ui, task: Task, problem: view_of::Problem) -> View {
    let is_busy = move || ui.reading.with(|r| r.screens.drive.task.is_some());
    let (shown, name, task) = if problem.signs_in {
        (Icon::Open, SIGN_IN, Task::SignIn)
    } else {
        (Icon::Retry, RETRY, task)
    };
    cards::problem_card(
        ui.theme,
        problem.title,
        problem.reason,
        move || Label::new(shown, name, is_busy()),
        move || ui.ask(Ask::Drive(task.clone())),
    )
}

fn signed_out(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let task = of(ui, |drive| drive.task.clone());
    let fact = move |text: &'static str| {
        view()
            .flex_row()
            .gap(px(12.0))
            .child(icon(Icon::Details, 20.0, theme.color(|p| p.primary)))
            .child(words(text, Type::BodyMedium, theme.color(|p| p.on_surface)).flex_1())
    };
    view()
        .gap(px(16.0))
        .child(words(INTRO, Type::BodyLarge, theme.color(|p| p.on_surface)).px(px(8.0)))
        .child(
            view()
                .gap(px(12.0))
                .p(px(16.0))
                .rounded(px(20.0))
                .bg(theme.color(|p| p.surface_bright))
                .children(FACTS.map(fact)),
        )
        .child(main_button(
            theme,
            move || {
                let mut face = Face::new(Look::Filled(Tone::Action), Icon::Open, SIGN_IN);
                task.with(|task| {
                    face.busy = *task == Some(Task::SignIn);
                    face.disabled = task.is_some();
                });
                face
            },
            move || ui.ask(Ask::Drive(Task::SignIn)),
        ))
}

fn signed_in(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let quiet = theme.color(|p| p.on_surface_variant);
    let task = of(ui, |drive| drive.task.clone());
    let is_sent = of(ui, |drive| drive.is_sent && drive.task.is_none());
    let groups = of(ui, |drive| {
        let list = drive.list.as_ref()?;
        Some(view_of::by_game(&list.versions))
    });
    let unread = of(ui, |drive| {
        view_of::unread_note(drive.list.as_ref().map_or(0, |list| list.unread))
    });
    let note = move |text: String| words(text, Type::BodyMedium, quiet).px(px(8.0));
    view()
        .gap(px(16.0))
        .child(main_button(
            theme,
            move || {
                let is_sending = task.with(|task| *task == Some(Task::Send));
                let label = if is_sending { SENDING } else { SEND };
                let mut face = Face::new(Look::Filled(Tone::Action), Icon::Upload, label);
                face.busy = is_sending;
                face.disabled = task.with(Option::is_some);
                face
            },
            move || ui.ask(Ask::Drive(Task::Send)),
        ))
        .child(
            view()
                .accessibility_live_region(|| LiveRegion::Polite)
                .child(when(is_sent, move || {
                    let color = theme.color(|p| p.primary);
                    view()
                        .test_id("drive-sent")
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .child(icon(Icon::Check, 20.0, color))
                        .child(words(SENT, Type::TitleMedium, color))
                })),
        )
        .child(auto_card(ui))
        .child(
            words(LIST, Type::TitleMedium, theme.color(|p| p.on_surface))
                .role(AccessibilityRole::Header)
                .px(px(8.0)),
        )
        .child(dynamic(move || match groups.get() {
            None => waiting(ui).into_element(),
            Some(groups) if groups.is_empty() => note(EMPTY.into()).into_element(),
            Some(groups) => {
                let of_game = |(game, versions)| game_versions(ui, game, versions);
                view()
                    .gap(px(16.0))
                    .children(groups.into_iter().map(of_game))
                    .into_element()
            }
        }))
        .child(dynamic(move || unread.get().map(note)))
        .child(note(KEPT.into()))
        .child(
            view()
                .items_start()
                .child(live_button(
                    Type::LabelLarge,
                    theme.color(|p| p.primary),
                    move || {
                        let is_leaving = task.with(|task| *task == Some(Task::SignOut));
                        Label::new(Icon::Unlink, SIGN_OUT, is_leaving)
                    },
                    move || ui.ask(Ask::Drive(Task::SignOut)),
                ))
                .child(note(SIGN_OUT_NOTE.into())),
        )
}

/// Sending by itself, once Android says whether it is on.
fn auto_card(ui: Ui) -> impl IntoElement {
    let theme = ui.theme;
    let auto = of(ui, |drive| drive.auto.clone());
    let is_known = computed(move || auto.with(Option::is_some));
    let is_on = computed(move || auto.with(|auto| auto.as_ref().is_some_and(|auto| auto.on)));
    let is_locked = of(ui, |drive| drive.task.is_some());
    let problem = computed(move || auto.with(|auto| auto.as_ref().and_then(view_of::auto_problem)));
    when(is_known, move || {
        view()
            .test_id("drive-auto")
            .rounded(px(20.0))
            .bg(theme.color(|p| p.surface_bright))
            .child(switch_line(
                theme,
                AUTO,
                Some(AUTO_SUPPORT),
                is_on,
                is_locked,
                move |_| ui.ask(Ask::Drive(Task::Auto(!is_on.get_untracked()))),
            ))
            .child(
                view()
                    .accessibility_live_region(|| LiveRegion::Polite)
                    .child(dynamic(move || {
                        problem.get().map(|text| caution_box(theme, text))
                    })),
            )
    })
}

fn game_versions(ui: Ui, game: Game, versions: Vec<CloudVersion>) -> impl IntoElement {
    let theme = ui.theme;
    view()
        .gap(px(8.0))
        .child(
            words(game.name(), Type::LabelLarge, theme.color(|p| p.primary))
                .role(AccessibilityRole::Header)
                .px(px(8.0)),
        )
        .child(
            view()
                .gap(px(2.0))
                .overflow_hidden()
                .rounded(px(20.0))
                .children(versions.into_iter().map(|version| row(ui, version))),
        )
}

fn row(ui: Ui, version: CloudVersion) -> impl IntoElement {
    let theme = ui.theme;
    let quiet = theme.color(|p| p.on_surface_variant);
    let support = {
        let version = version.clone();
        move || {
            let now = clock::moment(ui.now.get());
            view_of::support(&version, clock::moment(version.sent_at), now)
        }
    };
    let bring = view_of::can_bring(&version).then(|| {
        let task = Task::Bring(version.id.clone());
        let is_busy = {
            let task = task.clone();
            of(ui, move |drive| drive.task.as_ref() == Some(&task))
        };
        live_button(
            Type::LabelLarge,
            theme.color(|p| p.primary),
            move || Label::new(Icon::Download, BRING, is_busy.get()),
            move || ui.ask(Ask::Drive(task.clone())),
        )
        .accessibility_label({
            let spoken = SharedString::from(format!("{BRING} {}", version.save.name));
            move || spoken.clone()
        })
    });
    let same = bring
        .is_none()
        .then(|| words(view_of::SAME, Type::BodyMedium, quiet));
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .min_h(px(72.0))
        .pl(px(16.0))
        .pr(px(8.0))
        .py(px(10.0))
        .rounded(px(4.0))
        .bg(theme.color(|p| p.surface_bright))
        .child(
            view()
                .flex_1()
                .child(words(
                    version.save.name.clone(),
                    Type::BodyLarge,
                    theme.color(|p| p.on_surface),
                ))
                .child(words(support, Type::BodyMedium, quiet).tabular_nums())
                .children(same),
        )
        .children(bring)
}
