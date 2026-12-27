//! What the sheet of a save shows once both phones were compared.

use heimdall_types::{Comparison, Direction, Save};
use nsh_base::{radio, radio_group};
use nsh_core::element::StyleRefinement;
use nsh_core::prelude::*;

use crate::clock;
use crate::pieces::{icon, state_layer};
use crate::theme::{Theme, Type, is_large_text, words};
use heimdall_view::compare::{Facts, compare_facts, equal_line};
use heimdall_view::icons::Icon;
use heimdall_view::outlook::{Body, Pick, newest};
use heimdall_view::text;

const HERE: &str = "Neste celular";

const SIDES: [Direction; 2] = [Direction::Send, Direction::Receive];

/// Both versions, or the choice between them.
#[derive(Clone)]
pub struct Versions {
    theme: Theme,
    facts: Facts,
    names: [String; 2],
    newest: Option<Direction>,
    is_choice: bool,
    comparison: Comparison,
    /// The one that stays, when the plan already knows.
    planned: Option<Direction>,
    picked: Signal<Option<Pick>>,
}

impl Versions {
    pub fn new(
        theme: Theme,
        comparison: &Comparison,
        peer: &str,
        body: Body,
        picked: Signal<Option<Pick>>,
        now: u64,
    ) -> Self {
        let facts = |save: &Option<Save>| {
            save.as_ref().map_or_else(Vec::new, |save| {
                text::facts(save, clock::moment(save.saved_at), clock::moment(now))
            })
        };
        Self {
            theme,
            facts: compare_facts(&facts(&comparison.here), &facts(&comparison.there)),
            names: [HERE.into(), peer.into()],
            newest: newest(comparison),
            is_choice: body == Body::Choice,
            comparison: comparison.clone(),
            planned: match body {
                Body::Sides(direction) => direction,
                Body::Facts | Body::Choice | Body::BringBack(_) => None,
            },
            picked,
        }
    }

    fn pick(&self) -> Option<Direction> {
        self.picked.with(|pick| pick.as_ref()?.of(&self.comparison))
    }

    fn is_picked(&self, side: Direction) -> bool {
        self.is_choice && self.pick() == Some(side)
    }

    fn loses(&self, side: Direction) -> bool {
        self.planned
            .or_else(|| self.pick())
            .is_some_and(|winner| winner != side)
    }

    fn value(fact: &(&'static str, String, String), side: Direction) -> String {
        match side {
            Direction::Send => fact.1.clone(),
            Direction::Receive => fact.2.clone(),
        }
    }

    /// The whole card in one sentence, for TalkBack.
    fn spoken(&self, side: Direction) -> String {
        let mut parts = vec![self.names[side as usize].clone()];
        if self.newest == Some(side) {
            parts.push("Mais novo".into());
        }
        if self.loses(side) {
            parts.push("Vira backup".into());
        }
        for fact in &self.facts.different {
            parts.push(format!("{} {}", fact.0, Self::value(fact, side)));
        }
        parts.join(", ")
    }

    fn ink(&self, side: Direction) -> impl Fn() -> AdaptiveColor + Clone + use<> {
        let this = self.clone();
        move || {
            let is_picked = this.is_picked(side);
            this.theme.0.with(|p| {
                if is_picked {
                    p.on_primary_container
                } else {
                    p.on_surface
                }
            })
        }
    }

    fn quiet_ink(&self, side: Direction) -> impl Fn() -> AdaptiveColor + Clone + use<> {
        let this = self.clone();
        move || {
            let is_picked = this.is_picked(side);
            this.theme.0.with(|p| {
                if is_picked {
                    p.on_primary_container
                } else {
                    p.on_surface_variant
                }
            })
        }
    }

    /// The surface of one side, which takes the press.
    fn card(&self, side: Direction) -> AnyElement {
        let look = |card: &Self| {
            let (this, theme) = (card.clone(), card.theme);
            move |s: StyleRefinement| {
                let is_picked = this.is_picked(side);
                theme.0.with(|p| {
                    let (fill, border) = if is_picked {
                        (p.primary_container, p.primary)
                    } else {
                        (p.surface_container_high, p.surface_container_high)
                    };
                    s.bg(fill).border_color(border)
                })
            }
        };
        let spoken = self.clone();
        if self.is_choice {
            let (checked, picked) = (self.clone(), self.picked);
            let about = self.comparison.clone();
            radio()
                .checked(move || checked.is_picked(side))
                .on_change(move |_: &bool| {
                    picked.set(Some(Pick::new(about.clone(), side)));
                })
                .accessibility_label(move || Some(SharedString::from(spoken.spoken(side))))
                .group()
                .flex_1()
                .overflow_hidden()
                .rounded(px(20.0))
                .border(px(2.0))
                .style_with(look(self))
                .child(state_layer(self.ink(side)))
                .into_element()
        } else {
            view()
                .role(AccessibilityRole::Group)
                .accessible(true)
                .label(move || spoken.spoken(side))
                .flex_1()
                .rounded(px(20.0))
                .border(px(2.0))
                .style_with(look(self))
                .into_element()
        }
    }

    fn name(&self, side: Direction) -> View {
        let (dot, ring, theme) = (self.clone(), self.clone(), self.theme);
        view()
            .flex_row()
            .items_start()
            .gap(px(8.0))
            .min_h(px(24.0))
            .children(self.is_choice.then(|| {
                view()
                    .flex_shrink_0()
                    .size(px(20.0))
                    // In the middle of the first line of the name.
                    .style_with(|s| s.mt(px((Type::LabelLarge.line() - 20.0) / 2.0)))
                    .items_center()
                    .justify_center()
                    .rounded(px(10.0))
                    .border(px(2.0))
                    .border_color(move || {
                        let is_picked = ring.is_picked(side);
                        theme.0.with(|p| {
                            if is_picked {
                                p.primary
                            } else {
                                p.on_surface_variant
                            }
                        })
                    })
                    .child(when(
                        move || dot.is_picked(side),
                        move || {
                            view()
                                .size(px(10.0))
                                .rounded(px(5.0))
                                .bg(theme.color(|p| p.primary))
                        },
                    ))
            }))
            .child(
                words(
                    self.names[side as usize].clone(),
                    Type::LabelLarge,
                    self.ink(side),
                )
                .flex_shrink(1.0),
            )
    }

    fn tags(&self, side: Direction) -> View {
        let tag = |mark, label: &'static str, color: AdaptiveColor| {
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .min_h(px(24.0))
                .child(icon(mark, 18.0, move || color))
                .child(words(label, Type::LabelLarge, move || color).flex_shrink(1.0))
        };
        let this = self.clone();
        let quiet = self.quiet_ink(side);
        view().min_h(px(24.0)).mb(px(6.0)).child(dynamic(move || {
            let is_picked = this.is_picked(side);
            let newest = this.theme.0.with(|p| {
                if is_picked {
                    p.on_primary_container
                } else {
                    p.primary
                }
            });
            let quiet = quiet();
            [
                (this.newest == Some(side)).then(|| tag(Icon::Newest, "Mais novo", newest)),
                this.loses(side)
                    .then(|| tag(Icon::History, "Vira backup", quiet)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
        }))
    }

    fn fact(&self, index: usize, side: Direction) -> View {
        let fact = &self.facts.different[index];
        let kind = if index == 0 {
            Type::TitleLarge
        } else {
            Type::BodyLarge
        };
        view()
            .mt(px(8.0))
            .child(words(fact.0, Type::BodyMedium, self.quiet_ink(side)))
            .child(words(Self::value(fact, side), kind, self.ink(side)).tabular_nums())
    }

    /// The same line of both sides, one beside the other.
    fn line(&self, cell: impl Fn(Direction) -> View) -> View {
        view()
            .flex_row()
            .gap(px(8.0))
            .children(SIDES.map(|side| cell(side).flex_1().px(px(16.0))))
    }

    /// The cards stay behind and the lines run over both, so that each fact is level with
    /// its pair however many lines the text takes.
    fn beside(&self) -> View {
        let content = view()
            .py(px(16.0))
            .pointer_events(PointerEvents::None)
            // The cards already say it.
            .accessibility_elements_hidden(true)
            .child(self.line(|side| self.name(side)))
            .child(self.line(|side| self.tags(side)))
            .children(
                (0..self.facts.different.len()).map(|i| self.line(|side| self.fact(i, side))),
            );
        view()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .flex_row()
                    .gap(px(8.0))
                    .children(SIDES.map(|side| self.card(side))),
            )
            .child(content)
    }

    /// One under the other, for enlarged text.
    fn stacked(&self) -> View {
        view().gap(px(8.0)).children(SIDES.map(|side| {
            view()
                .child(view().absolute().inset_0().child(self.card(side)))
                .child(
                    view()
                        .p(px(16.0))
                        .pointer_events(PointerEvents::None)
                        .accessibility_elements_hidden(true)
                        .child(self.name(side))
                        .child(self.tags(side))
                        .children((0..self.facts.different.len()).map(|i| self.fact(i, side))),
                )
        }))
    }

    pub fn view(self) -> View {
        let theme = self.theme;
        let is_choice = self.is_choice;
        let same_facts = self.facts.different.is_empty();
        let equal = equal_line(&self.facts.equal);
        let sides = dynamic(move || {
            // Side by side again where there is room for it.
            if is_large_text() && window().width.0 <= 700.0 {
                self.stacked()
            } else {
                self.beside()
            }
        });
        let ink = theme.color(|p| p.on_surface_variant);
        view()
            .mt(px(16.0))
            .child(if is_choice {
                radio_group()
                    .accessibility_label("Versões")
                    .child(sides)
                    .into_element()
            } else {
                sides
            })
            .children(same_facts.then(|| {
                words(
                    "O que dá para ver é igual, mas os arquivos são diferentes.",
                    Type::BodyMedium,
                    ink,
                )
                .mt(px(12.0))
            }))
            .children(equal.map(|line| {
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .mt(px(12.0))
                    .child(icon(Icon::Check, 20.0, ink))
                    .child(words(line, Type::BodyMedium, ink).flex_shrink(1.0))
            }))
    }
}
