//! The sheet that adds the ways into Heimdall from outside the app: the tile and the
//! widgets. What Android answers is in `keeping.rs`.

use heimdall_view::icons::Icon;
use heimdall_view::outlook::{BadgeTone, Mark};
use heimdall_view::shortcuts::{
    HEADING, LEAD, ON_HOME_SCREEN, SETS, Shortcut, TITLE, WAITING, WIDGETS, WIDGETS_NOTE,
    WidgetSet, support,
};
use nsh_base::button;
use nsh_core::LiveRegion;
use nsh_core::prelude::*;

use crate::pieces::{badge, bottom_sheet, icon, spinner, state_layer};
use crate::theme::{Type, is_large_text, words};
use crate::ui::Ui;
use crate::widgets::miniature;

pub fn shortcuts_sheet(ui: Ui) -> impl IntoElement {
    bottom_sheet(
        ui.theme,
        ui.keeping.are_shortcuts_open,
        || TITLE.into(),
        move || content(ui),
        || None::<View>,
    )
}

fn content(ui: Ui) -> impl IntoElement {
    let ink = ui.theme.color(|p| p.on_surface);
    let title = move |text, kind| words(text, kind, ink).role(AccessibilityRole::Header);
    view()
        .child(title(HEADING, Type::HeadlineSmall).test_id("shortcuts-title"))
        .child(
            words(
                LEAD,
                Type::BodyLarge,
                ui.theme.color(|p| p.on_surface_variant),
            )
            .mt(px(8.0)),
        )
        .child(group().mt(px(16.0)).child(row(ui, Shortcut::Tile)))
        .child(title(WIDGETS, Type::TitleLarge).mt(px(32.0)))
        .child(words(
            WIDGETS_NOTE,
            Type::BodyMedium,
            ui.theme.color(|p| p.on_surface_variant),
        ))
        .children(SETS.iter().map(move |set: &'static WidgetSet| {
            view()
                .child(title(set.title, Type::TitleMedium).mt(px(24.0)))
                .child(
                    group().mt(px(8.0)).children(
                        set.kinds
                            .iter()
                            .map(|kind| row(ui, Shortcut::Widget(*kind))),
                    ),
                )
        }))
}

fn group() -> View {
    view().gap(px(2.0)).overflow_hidden().rounded(px(20.0))
}

fn row(ui: Ui, shortcut: Shortcut) -> impl IntoElement {
    let theme = ui.theme;
    let ink = theme.color(|p| p.on_surface);
    let quiet = theme.color(|p| p.on_surface_variant);
    let is_there = computed(move || {
        ui.keeping.found.with(|found| {
            let found = found.as_ref()?;
            Some(shortcut.is_there(found.as_ref()))
        })
    });
    let is_asking = computed(move || ui.keeping.adding.with(|adding| adding.contains(&shortcut)));
    let is_locked = move || is_asking.get() || !shortcut.can_add(is_there.get());
    let said = computed(move || {
        ui.keeping.told.with(|told| {
            let (about, text) = told.as_ref()?;
            (*about == shortcut).then(|| text.clone())
        })
    });
    let kind = match shortcut {
        Shortcut::Tile => None,
        Shortcut::Widget(kind) => Some(kind),
    };
    let is_on_screen = computed(move || is_there.get() == Some(true));
    let spoken = move || {
        let state = kind.map(|kind| {
            if is_on_screen.get() {
                ON_HOME_SCREEN
            } else {
                support(kind)
            }
        });
        let action = if is_asking.get() {
            Some(WAITING)
        } else {
            shortcut.action(is_there.get()).map(|(_, label)| label)
        };
        let parts = [Some(shortcut.label()), state, action]
            .into_iter()
            .flatten();
        SharedString::from(parts.collect::<Vec<_>>().join(", "))
    };
    let label = view()
        .style_when(|| !is_large_text(), |s| s.flex_1())
        .child(words(shortcut.label(), Type::BodyLarge, ink))
        .children(kind.map(|kind| {
            dynamic(move || {
                if is_on_screen.get() {
                    badge(
                        theme,
                        BadgeTone::Moving,
                        Mark::Icon(Icon::Check),
                        ON_HOME_SCREEN,
                    )
                    .into_element()
                } else {
                    words(support(kind), Type::BodyMedium, quiet).into_element()
                }
            })
        }));
    // With large text the action goes under the label, or it would not fit.
    let sides = view()
        .flex_1()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .style_when(is_large_text, |s| s.flex_col().items_start().gap(px(4.0)))
        .child(label)
        .child(dynamic(move || action(ui, shortcut, is_there, is_asking)));
    let caption = view()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .children(
            kind.is_none()
                .then(|| icon(Icon::Tile, 24.0, theme.color(|p| p.on_surface_variant))),
        )
        .child(sides);
    let press = button()
        .test_id(shortcut.label())
        .disabled(is_locked)
        .on_press(move || ui.add_shortcut(shortcut))
        .accessibility_label(spoken)
        .group()
        .justify_center()
        .min_h(px(72.0))
        .overflow_hidden()
        .child(state_layer(ink));
    let press = match kind {
        None => press.px(px(16.0)).py(px(10.0)).child(caption),
        Some(kind) => press
            .gap(px(10.0))
            .pt(px(12.0))
            .px(px(12.0))
            .pb(px(14.0))
            .child(miniature(ui, kind))
            .child(caption.px(px(4.0))),
    };
    view()
        .overflow_hidden()
        .rounded(px(4.0))
        .bg(theme.color(|p| p.surface_container_high))
        .child(press)
        .child(
            view()
                .accessibility_live_region(|| LiveRegion::Polite)
                .child(dynamic(move || {
                    said.get().map(|text| {
                        words(text, Type::BodyMedium, quiet)
                            .px(px(16.0))
                            .pb(px(16.0))
                    })
                })),
        )
}

fn action(
    ui: Ui,
    shortcut: Shortcut,
    is_there: Memo<Option<bool>>,
    is_asking: Memo<bool>,
) -> Option<AnyElement> {
    let theme = ui.theme;
    if is_asking.get() {
        return Some(spinner(20.0, theme.color(|p| p.primary)).into_element());
    }
    let (mark, label) = shortcut.action(is_there.get())?;
    let is_done = !shortcut.can_add(is_there.get());
    let color = theme.color(if is_done {
        |p| p.on_surface_variant
    } else {
        |p| p.primary
    });
    Some(
        view()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.0))
            .child(icon(mark, 20.0, color))
            .child(words(label, Type::LabelLarge, color))
            .into_element(),
    )
}
