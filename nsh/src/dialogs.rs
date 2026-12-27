//! The questions that stay open while their answer is carried out, and say why it did not
//! work: closing a game and unpairing.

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

#[derive(Clone, PartialEq)]
struct Question {
    title: String,
    text: String,
    answer: Label,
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
                answer: Label::new(icon, label, *stage == Closing::Running),
            })
        })
    };
    let cancel = move || ui.ask(Ask::CancelCloseGame);
    staged_dialog(ui.theme, question, cancel, move || ui.ask(Ask::GoOnClosing))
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
                answer: Label::new(Icon::Unlink, pairing::UNPAIR, is_busy),
            })
        })
    };
    let cancel = move || ui.ask(Ask::CloseUnpair);
    staged_dialog(ui.theme, question, cancel, move || ui.ask(Ask::Unpair))
}

fn staged_dialog(
    theme: Theme,
    question: impl Fn() -> Option<Question> + 'static,
    cancel: impl Fn() + Copy + 'static,
    go: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let question = computed(question);
    let is_open = computed(move || question.with(Option::is_some));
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
    when(is_open, move || {
        let color = theme.color(|p| p.primary);
        let answer = move || {
            question
                .with(|question| question.as_ref().map(|question| question.answer.clone()))
                .unwrap_or_else(|| Label::new(Icon::Check, "", true))
        };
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
            .on_cancel(move || cancel())
            .flex_1()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x0000_0066))
                    .accessibility_elements_hidden(true)
                    .on_press(move || cancel()),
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
                            .child(text_button(
                                None,
                                "Cancelar",
                                Type::LabelLarge,
                                color,
                                cancel,
                            ))
                            .child(live_button(Type::LabelLarge, color, answer, go)),
                    ),
            )
    })
}
