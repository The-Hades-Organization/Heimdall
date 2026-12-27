//! The questions that stay open while their answer is carried out, and say why it did not
//! work: closing a game, unpairing, and putting a backup back.

use nsh_base::dialog;
use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use crate::cards::{Label, live_button};
use crate::pieces::text_button;
use crate::screens::Ask;
use crate::theme::{Theme, Type, words};
use crate::ui::Ui;
use heimdall_view::closing::Closing;
use heimdall_view::icons::Icon;
use heimdall_view::outlook::peer_name;
use heimdall_view::pairing::{self, Unpairing};
use heimdall_view::text::close_label;

const CANCEL: &str = "Cancelar";

#[derive(Clone, PartialEq)]
struct Question {
    title: String,
    text: String,
    /// `None` while there is no way to give up.
    leave: Option<&'static str>,
    /// Another way out, between the two.
    other: Option<Label>,
    /// `None` when it can not be tried again.
    answer: Option<Label>,
}

pub fn closing(ui: Ui) -> impl IntoElement {
    let question = move || {
        ui.reading.with(|reading| {
            let (game, stage) = reading.screens.closing.as_ref()?;
            let (title, text) = stage.text(*game);
            let (icon, label) = stage.answer(*game);
            Some(Question {
                title,
                text,
                leave: Some(CANCEL),
                other: None,
                answer: Some(Label::new(icon, label, *stage == Closing::Running)),
            })
        })
    };
    let cancel = move || ui.ask(Ask::CancelCloseGame);
    let go = move || ui.ask(Ask::GoOnClosing);
    staged_dialog(ui.theme, question, cancel, || {}, go)
}

pub fn unpairing(ui: Ui) -> impl IntoElement {
    let question = move || {
        ui.reading.with(|reading| {
            let stage = reading.screens.unpairing.as_ref()?;
            let name = peer_name(reading.outlook.as_ref().map_or("", |o| &o.peer));
            let is_busy = *stage == Unpairing::Running;
            Some(Question {
                title: pairing::unpair_question(&name),
                text: stage.text().into(),
                leave: Some(CANCEL),
                other: None,
                answer: Some(Label::new(Icon::Unlink, pairing::UNPAIR, is_busy)),
            })
        })
    };
    let cancel = move || ui.ask(Ask::CloseUnpair);
    let go = move || ui.ask(Ask::Unpair);
    staged_dialog(ui.theme, question, cancel, || {}, go)
}

/// Also the one that says that a save in pieces is good.
pub fn restoring(ui: Ui) -> impl IntoElement {
    let question = move || {
        ui.reading.with(|reading| {
            let (request, stage) = reading.shelf.dialog.as_ref()?;
            let (title, text) = stage.text(request);
            let is_running = stage.is_running();
            let close = |game| Label::new(Icon::Stop, close_label(game), false);
            let answer = stage.go_on(request);
            Some(Question {
                title,
                text,
                leave: (!is_running).then(|| stage.leave()),
                other: stage.open_game().map(close),
                answer: answer.map(|(icon, label)| Label::new(icon, label, is_running)),
            })
        })
    };
    let leave = move || ui.ask(Ask::DismissRestore);
    let close = move || ui.ask(Ask::CloseGameOfRestore);
    let go = move || ui.ask(Ask::ConfirmRestore);
    staged_dialog(ui.theme, question, leave, close, go)
}

fn staged_dialog(
    theme: Theme,
    question: impl Fn() -> Option<Question> + 'static,
    cancel: impl Fn() + Copy + 'static,
    other: impl Fn() + Copy + 'static,
    go: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let asked = computed(question);
    let is_open = computed(move || asked.with(Option::is_some));
    // The last one, for as long as the dialog takes to close.
    let last = stored(None::<Question>);
    let question = computed(move || {
        let now = asked.get();
        if now.is_some() {
            last.replace(now.clone());
        }
        now.or_else(|| last.with(|last| last.clone()))
    });
    let title = computed(move || {
        question
            .with(|question| question.as_ref().map(|question| question.title.clone()))
            .unwrap_or_default()
    });
    let detail = computed(move || {
        question
            .with(|question| question.as_ref().map(|question| question.text.clone()))
            .unwrap_or_default()
    });
    let leave = computed(move || question.with(|question| question.as_ref()?.leave));
    let way_out = computed(move || question.with(|question| question.as_ref()?.other.clone()));
    let answer = computed(move || question.with(|question| question.as_ref()?.answer.clone()));
    let has_way_out = computed(move || way_out.with(Option::is_some));
    let has_answer = computed(move || answer.with(Option::is_some));
    let shown = |label: Option<Label>| label.unwrap_or_else(|| Label::new(Icon::Check, "", true));
    when(is_open, move || {
        let color = theme.color(|p| p.primary);
        let content = view()
            .gap(px(16.0))
            .accessibility_live_region(|| LiveRegion::Polite)
            .child(
                words(
                    move || title.get(),
                    Type::HeadlineSmall,
                    theme.color(|p| p.on_surface),
                )
                .role(AccessibilityRole::Header)
                .test_id("dialog-title"),
            )
            .child(dynamic(move || {
                let detail = detail.get();
                (!detail.is_empty()).then(|| {
                    words(
                        detail,
                        Type::BodyMedium,
                        theme.color(|p| p.on_surface_variant),
                    )
                })
            }));
        dialog()
            .animation(ModalAnimation::Fade)
            .role(AccessibilityRole::AlertDialog)
            .label(move || title.get())
            .accessibility_description(move || detail.get())
            .on_cancel(cancel)
            .flex_1()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x0000_0066))
                    .accessibility_elements_hidden(true)
                    .on_press(cancel),
            )
            .child(
                view()
                    .m(auto())
                    .w(move || px((window().width.0 - 48.0).min(400.0)))
                    .max_h(relative(0.8))
                    .flex_shrink(1.0)
                    .p(px(24.0))
                    .rounded(px(28.0))
                    .bg(theme.color(|p| p.surface_container_high))
                    .child(scroll().flex_shrink(1.0).child(content))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(8.0))
                            .mt(px(20.0))
                            .child(dynamic(move || {
                                let label = leave.get()?;
                                Some(text_button(None, label, Type::LabelLarge, color, cancel))
                            }))
                            .child(when(has_way_out, move || {
                                let label = move || shown(way_out.get());
                                live_button(Type::LabelLarge, color, label, other)
                            }))
                            .child(when(has_answer, move || {
                                let label = move || shown(answer.get());
                                live_button(Type::LabelLarge, color, label, go)
                                    .test_id("dialog-answer")
                            })),
                    ),
            )
    })
}
