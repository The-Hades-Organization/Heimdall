//! The Material 3 pieces of DESIGN.md, on the unstyled components of Native Shell.

use std::f32::consts::{PI, TAU};

use heimdall_types::SETUP_STEPS;
use nsh_base::{SheetEvent, button, dialog, sheet, switch};
use nsh_core::canvas::{FillRule, svg_path};
use nsh_core::prelude::*;
use nsh_core::{AccessibilityValue, LiveRegion};

use crate::theme::{
    EASE_OUT, EASE_OUT_LONG, Theme, Type, is_large_text, is_wide, safe_bottom, words,
};
use heimdall_view::icons::Icon;
use heimdall_view::outlook::{BadgeTone, Mark};
use heimdall_view::panel::{Progress, Shape, Tone};

fn paint(color: AdaptiveColor) -> Hsla {
    if dark() { color.dark } else { color.light }
}

pub fn icon(icon: Icon, size: f32, color: impl Fn() -> AdaptiveColor + 'static) -> CanvasView {
    const UNITS: f32 = 960.0;
    let path = svg_path(icon.path());
    canvas(move || {
        Painter::new()
            .scale(size / UNITS, size / UNITS)
            .translate(0.0, UNITS)
            .fill_color(paint(color()))
            .fill_path(&path, FillRule::NonZero)
    })
    .size(px(size))
    .flex_shrink_0()
    .accessibility_elements_hidden(true)
}

pub fn spinner(size: f32, color: impl Fn() -> AdaptiveColor + 'static) -> CanvasView {
    let (width, center) = (size / 8.0, size / 2.0);
    let radius = center - width / 2.0;
    canvas(move || {
        let color = paint(color());
        Painter::new()
            .line_width(width)
            .stroke_color(color.opacity(0.3))
            .begin_path()
            .arc(center, center, radius, 0.0, TAU)
            .stroke()
            .stroke_color(color)
            .begin_path()
            .arc(center, center, radius, -0.75 * PI, -0.25 * PI)
            .stroke()
    })
    .size(px(size))
    .flex_shrink_0()
    .accessibility_elements_hidden(true)
    .style_when(
        || !reduce_motion(),
        |s| s.animation(KeyframeAnimation::new(Keyframes::Spin).duration(1000.0)),
    )
}

/// The layer that darkens what a finger is on. The parent is its group and clips it.
pub fn state_layer(color: impl Fn() -> AdaptiveColor + 'static) -> View {
    view()
        .absolute()
        .inset_0()
        .bg(color)
        .opacity(0.0)
        .group_active(|s| s.opacity(0.12))
        .transition_opacity()
        .duration(150.0)
        .pointer_events(PointerEvents::None)
        .accessibility_elements_hidden(true)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// The main action, in the color of the panel it is on.
    Filled(Tone),
    /// Optional.
    Tonal,
}

/// What a button shows and whether it takes presses.
#[derive(Clone, PartialEq)]
pub struct Face {
    pub look: Look,
    /// A spinner takes the place of the icon.
    pub busy: bool,
    pub icon: Option<Icon>,
    pub label: String,
    pub disabled: bool,
}

impl Face {
    pub fn new(look: Look, icon: Icon, label: impl Into<String>) -> Self {
        Self {
            look,
            busy: false,
            icon: Some(icon),
            label: label.into(),
            disabled: false,
        }
    }
}

/// The 56 dp button, whose corners go from 28 to 16 under the finger.
pub fn main_button(
    theme: Theme,
    face: impl Fn() -> Face + 'static,
    run: impl Fn() + 'static,
) -> impl IntoElement {
    let face = computed(face);
    let colors = move || {
        let (look, disabled) = face.with(|face| (face.look, face.disabled));
        theme.0.with(|p| match look {
            Look::Filled(tone) if disabled => {
                let color = panel_colors(p, tone).1;
                (color.opacity(0.12), color)
            }
            Look::Tonal if disabled => (p.on_surface.opacity(0.12), p.on_surface),
            Look::Filled(Tone::Attention) => (p.tertiary, p.on_tertiary),
            Look::Filled(Tone::Failure) => (p.error, p.on_error),
            Look::Filled(Tone::Neutral | Tone::Action) => (p.primary, p.on_primary),
            Look::Tonal => (p.secondary_container, p.on_secondary_container),
        })
    };
    let ink = move || colors().1;
    let mark = computed(move || face.with(|face| (face.busy, face.icon)));
    button()
        .test_id("main-button")
        .disabled(move || face.with(|face| face.disabled))
        .on_press(run)
        .group()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .w_full()
        .min_h(px(56.0))
        .px(px(24.0))
        .py(px(12.0))
        .overflow_hidden()
        .rounded(px(28.0))
        .active(|s| s.rounded(px(16.0)))
        .bg(move || colors().0)
        .transition_all()
        .duration(200.0)
        .ease_bezier(0.2, 0.0, 0.0, 1.0)
        .style_when(reduce_motion, |s| s.transition_colors())
        .child(state_layer(ink))
        .child(dynamic(move || match mark.get() {
            (true, _) => Some(spinner(20.0, ink)),
            (false, shown) => shown.map(|shown| icon(shown, 20.0, ink)),
        }))
        .child(
            words(
                move || face.with(|face| face.label.clone()),
                Type::TitleMedium,
                ink,
            )
            .flex_shrink(1.0)
            .text_center(),
        )
}

pub fn text_button(
    shown: Option<Icon>,
    label: impl Into<SharedString>,
    kind: Type,
    color: impl Fn() -> AdaptiveColor + Copy + 'static,
    run: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(run)
        .group()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .min_h(px(48.0))
        .px(px(12.0))
        .py(px(8.0))
        .overflow_hidden()
        .rounded(px(24.0))
        .child(state_layer(color))
        .children(shown.map(|shown| icon(shown, 20.0, color)))
        .child(
            words(label.into(), kind, color)
                .flex_shrink(1.0)
                .text_center(),
        )
}

pub fn icon_button(
    theme: Theme,
    shown: Icon,
    name: &'static str,
    run: impl Fn() + 'static,
) -> impl IntoElement {
    let color = theme.color(|p| p.on_surface_variant);
    button()
        .accessibility_label(name)
        .on_press(run)
        .group()
        .items_center()
        .justify_center()
        .size(px(48.0))
        .overflow_hidden()
        .rounded(px(24.0))
        .child(state_layer(color))
        .child(icon(shown, 24.0, color))
}

pub fn badge_color(theme: Theme, tone: BadgeTone) -> impl Fn() -> AdaptiveColor + Copy + 'static {
    theme.color(match tone {
        BadgeTone::Quiet => |p| p.on_surface_variant,
        BadgeTone::Moving => |p| p.primary,
        BadgeTone::Question => |p| p.tertiary,
        BadgeTone::Problem => |p| p.error,
    })
}

pub fn badge(
    theme: Theme,
    tone: BadgeTone,
    mark: Mark,
    label: impl Into<SharedString>,
) -> impl IntoElement {
    let color = badge_color(theme, tone);
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .children(match mark {
            Mark::None => None,
            Mark::Spinner => Some(spinner(16.0, color)),
            Mark::Icon(shown) => Some(icon(shown, 18.0, color)),
        })
        .child(words(label.into(), Type::LabelLarge, color).flex_shrink(1.0))
}

/// Background and text of the base panel.
pub fn panel_colors(p: &crate::theme::Palette, tone: Tone) -> (AdaptiveColor, AdaptiveColor) {
    match tone {
        Tone::Neutral => (p.surface_container_highest, p.on_surface),
        Tone::Attention => (p.tertiary_container, p.on_tertiary_container),
        Tone::Action => (p.primary_container, p.on_primary_container),
        Tone::Failure => (p.error_container, p.on_error_container),
    }
}

/// Material's `Cookie9Sided`: a circle with nine waves. It turns while working and
/// blooms once done.
pub fn cookie(theme: Theme, shape: Shape) -> impl IntoElement {
    const POINTS: u16 = 180;
    const SIZE: f32 = 56.0;
    let fill = theme.color(|p| p.primary);
    let outline = canvas(move || {
        let start = Painter::new()
            .scale(SIZE / 100.0, SIZE / 100.0)
            .fill_color(paint(fill()))
            .begin_path()
            .move_to(99.6, 50.0);
        (1..=POINTS)
            .fold(start, |painter, i| {
                let angle = f32::from(i) / f32::from(POINTS) * TAU;
                let radius = 46.0 + 3.6 * (9.0 * angle).cos();
                painter.line_to(50.0 + radius * angle.cos(), 50.0 + radius * angle.sin())
            })
            .fill()
    })
    .absolute()
    .inset_0()
    .accessibility_elements_hidden(true);
    let outline = match shape {
        Shape::Working => outline.style_when(
            || !reduce_motion(),
            |s| s.animation(KeyframeAnimation::new(Keyframes::Spin).duration(5000.0)),
        ),
        Shape::Done => {
            let bloom = animated_value(if untracked(reduce_motion) { 1.0 } else { 0.0 });
            if !untracked(reduce_motion) {
                bloom.timing(1.0, 700.0, EASE_OUT_LONG);
            }
            outline
                .bind_rotate(&bloom.interpolate(&[0.0, 1.0], &[-120.0, 0.0]))
                .bind_scale(&bloom.interpolate(&[0.0, 1.0], &[0.4, 1.0]))
        }
    };
    view()
        .flex_shrink_0()
        .size(px(SIZE))
        .items_center()
        .justify_center()
        .child(outline)
        .child(icon(
            match shape {
                Shape::Working => Icon::Retry,
                Shape::Done => Icon::Check,
            },
            24.0,
            theme.color(|p| p.on_primary),
        ))
}

/// A wave that grows over a thin track.
pub fn progress_bar(theme: Theme, progress: Memo<Option<Progress>>) -> impl IntoElement {
    /// One wave, and the widest that the panel gets.
    const WAVE: f32 = 40.0;
    const WIDEST: u16 = 640;
    let color = theme.color(|p| p.primary);
    let fraction = move || progress.with(|p| p.as_ref().map_or(0.0, |p| p.fraction as f32));
    let phase = animated_value(0.0);
    effect(move || {
        if reduce_motion() {
            phase.set(0.0);
        } else {
            phase.keyframes(
                [Keyframe::new(0.0), Keyframe::new(WAVE)],
                KeyframeTiming::new(1200.0)
                    .easing(Easing::Linear)
                    .infinite(),
            );
        }
    });
    let wave = canvas(move || {
        let start = Painter::new()
            .stroke_color(paint(color()))
            .line_width(4.0)
            .begin_path()
            .move_to(0.0, 6.0);
        (1..=WIDEST)
            .step_by(2)
            .fold(start, |painter, x| {
                let x = f32::from(x);
                painter.line_to(x, 6.0 + 3.6 * (x / WAVE * TAU).sin())
            })
            .stroke()
    })
    .absolute()
    .top_0()
    .left(px(-WAVE))
    .w(px(f32::from(WIDEST)))
    .h(px(12.0))
    .bind_translate_x(&phase);
    view()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .h(px(12.0))
        .mt(px(20.0))
        .role(AccessibilityRole::Progressbar)
        .label("Andamento da sincronização")
        .accessibility_value(move || {
            Some(AccessibilityValue {
                min: Some(0.0),
                max: Some(100.0),
                now: Some((fraction() * 100.0).round()),
                text: progress.with(|p| p.as_ref().map(|p| p.spoken.as_str().into())),
                ..AccessibilityValue::default()
            })
        })
        .child(
            view()
                .w(move || relative(fraction()))
                .min_w(px(12.0))
                .h(px(12.0))
                .overflow_hidden()
                .child(wave),
        )
        .child(
            view()
                .flex_1()
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(move || color().opacity(0.28)),
        )
}

/// The segments of the setup, which join once all are done.
pub fn step_progress(
    theme: Theme,
    steps: impl Fn() -> [bool; SETUP_STEPS] + Copy + 'static,
) -> impl IntoElement {
    let count = move || steps().iter().filter(|done| **done).count();
    let is_complete = move || count() == SETUP_STEPS;
    let segment = move |n: usize| {
        let joined = move |outer: bool| px(if is_complete() && !outer { 0.0 } else { 4.0 });
        view()
            .flex_1()
            .overflow_hidden()
            .bg(theme.color(|p| p.secondary_container))
            .rounded_l(move || joined(n == 0))
            .rounded_r(move || joined(n == SETUP_STEPS - 1))
            .child(
                view()
                    .flex_1()
                    .bg(theme.color(|p| p.primary))
                    .translate_x(move || relative(if steps()[n] { 0.0 } else { -1.01 }))
                    .style_when(
                        || !reduce_motion(),
                        |s| {
                            s.transition_transform()
                                .duration(550.0)
                                .ease_bezier(0.16, 1.0, 0.3, 1.0)
                        },
                    ),
            )
    };
    view()
        .flex_row()
        .h(px(8.0))
        .gap(move || px(if is_complete() { 0.0 } else { 4.0 }))
        .role(AccessibilityRole::Progressbar)
        .label("Preparo do celular")
        .accessibility_value(move || {
            Some(AccessibilityValue {
                min: Some(0.0),
                max: Some(SETUP_STEPS as f32),
                now: Some(count() as f32),
                text: Some(format!("{} de {SETUP_STEPS}", count()).into()),
                ..AccessibilityValue::default()
            })
        })
        .children((0..SETUP_STEPS).map(segment))
}

/// A setting that takes effect at once: the whole row is the target.
pub fn switch_row(theme: Theme, label: &'static str, on: Signal<bool>) -> impl IntoElement {
    let is_locked = computed(|| false);
    let is_on = computed(move || on.get());
    switch_line(theme, label, None, is_on, is_locked, move |next| {
        on.set(next)
    })
}

/// The same, with a line that explains it, for what somebody else decides.
pub fn switch_line(
    theme: Theme,
    label: &'static str,
    support: Option<&'static str>,
    on: Memo<bool>,
    is_locked: Memo<bool>,
    change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    let text = view()
        .flex_shrink(1.0)
        .child(words(label, Type::BodyLarge, theme.color(|p| p.on_surface)))
        .children(support.map(|support| {
            words(
                support,
                Type::BodyMedium,
                theme.color(|p| p.on_surface_variant),
            )
        }));
    let is_item = support.is_some();
    switch()
        .checked(on)
        .disabled(is_locked)
        .on_change(move |next: &bool| change(*next))
        // The label is the last child, and comes first on the screen.
        .flex_row_reverse()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .min_h(px(if is_item { 72.0 } else { 56.0 }))
        .px(px(if is_item { 16.0 } else { 0.0 }))
        .py(px(if is_item { 10.0 } else { 0.0 }))
        .child(text)
        .track_style(move |s| {
            let p = theme.0.get();
            let (track, border) = if on.get() {
                (p.primary, p.primary)
            } else {
                (p.surface_container_highest, p.on_surface_variant)
            };
            s.w(px(52.0))
                .h(px(32.0))
                .rounded(px(16.0))
                .border(px(2.0))
                .border_color(border)
                .bg(track)
                .justify_center()
        })
        .thumb_style(move |s| {
            let p = theme.0.get();
            let (size, place, color) = if on.get() {
                (24.0, 22.0, p.on_primary)
            } else {
                (16.0, 6.0, p.on_surface_variant)
            };
            let s = s
                .size(px(size))
                .rounded(px(12.0))
                .bg(color)
                .translate_x(px(place));
            if reduce_motion() {
                s
            } else {
                s.transition_all().duration(200.0)
            }
        })
}

/// The modal sheet, up to 88% of the screen. `content` scrolls and `footer` stays in
/// sight. Both are made again when what they read changes.
pub fn bottom_sheet<C: IntoElement, F: IntoElement>(
    theme: Theme,
    open: Signal<bool>,
    name: impl Fn() -> SharedString + 'static,
    content: impl Fn() -> C + 'static,
    footer: impl Fn() -> Option<F> + 'static,
) -> impl IntoElement {
    let handle = button()
        .accessibility_label("Fechar")
        .on_press(move || open.set(false))
        .w_full()
        .h(px(48.0))
        // It takes 32 of layout, but the target has 48.
        .mb(px(-16.0))
        .z_index(1)
        .flex_shrink_0()
        .items_center()
        .child(
            view()
                .mt(px(14.0))
                .w(px(32.0))
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(theme.color(|p| p.on_surface_variant)),
        );
    sheet()
        .open(move || Some(open.get()))
        .close_on_swipe(true)
        .accessibility_label(move || Some(name()))
        .on_open_change(move |event: &SheetEvent| {
            if let SheetEvent::OpenChange(next, _) = event {
                open.set(*next);
            }
        })
        .backdrop_style(|s| s.bg(rgba(0x0000_0066)))
        .popup_style(|s| s.max_h(relative(0.88)).items_center())
        .child(
            view()
                .w_full()
                .max_w(px(640.0))
                .max_h_full()
                .flex_shrink(1.0)
                .overflow_hidden()
                .rounded_t(px(28.0))
                .bg(theme.color(|p| p.surface_container_low))
                .child(handle)
                .child(
                    scroll()
                        .flex_shrink(1.0)
                        .child(view().px(px(24.0)).pb(px(12.0)).child(dynamic(content))),
                )
                .child(
                    view()
                        .flex_shrink_0()
                        .px(px(24.0))
                        .gap(px(4.0))
                        .pb(move || px(safe_bottom() + 16.0))
                        .child(dynamic(footer)),
                ),
        )
}

/// A question with its answers, which nothing answers by accident.
#[allow(dead_code)] // For the restores: what stays open meanwhile is in `dialogs.rs`.
pub fn question_dialog(
    theme: Theme,
    open: Signal<bool>,
    question: impl Fn() -> (String, &'static str) + 'static,
    answer: impl Fn() -> (Icon, String) + 'static,
    run: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    let question = computed(question);
    let answer = computed(answer);
    when(open, move || {
        let color = theme.color(|p| p.primary);
        let run = run.clone();
        let (mark, label) = answer.get_untracked();
        dialog()
            .animation(ModalAnimation::Fade)
            .role(AccessibilityRole::AlertDialog)
            .label(move || question.with(|q| q.0.clone()))
            .accessibility_description(move || question.with(|q| q.1))
            .on_cancel(move || open.set(false))
            .flex_1()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x0000_0066))
                    .accessibility_elements_hidden(true)
                    .on_press(move || open.set(false)),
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
                    .child(
                        scroll().flex_shrink(1.0).child(
                            view()
                                .gap(px(16.0))
                                .child(
                                    words(
                                        move || question.with(|q| q.0.clone()),
                                        Type::HeadlineSmall,
                                        theme.color(|p| p.on_surface),
                                    )
                                    .role(AccessibilityRole::Header),
                                )
                                .child(words(
                                    move || question.with(|q| q.1),
                                    Type::BodyMedium,
                                    theme.color(|p| p.on_surface_variant),
                                )),
                        ),
                    )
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
                                move || open.set(false),
                            ))
                            .child(text_button(
                                Some(mark),
                                label,
                                Type::LabelLarge,
                                color,
                                move || {
                                    open.set(false);
                                    run();
                                },
                            )),
                    ),
            )
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub undo: bool,
}

/// Over the panel, never over its buttons. `base` is the height it keeps clear.
pub fn snackbar(
    theme: Theme,
    notice: Signal<Option<Notice>>,
    base: impl Fn() -> f32 + 'static,
    undo: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    view()
        .absolute()
        .right(px(16.0))
        .style_with(|s| {
            if is_wide() {
                s.w(px(344.0))
            } else {
                s.left(px(16.0))
            }
        })
        .bottom(move || px(base()))
        .pointer_events(PointerEvents::BoxNone)
        .role(AccessibilityRole::Status)
        .accessibility_live_region(|| LiveRegion::Polite)
        .child(dynamic(move || {
            let notice = notice.get()?;
            let color = theme.color(|p| p.inverse_on_surface);
            let emerge = animated_value(if untracked(reduce_motion) { 1.0 } else { 0.0 });
            if !untracked(reduce_motion) {
                emerge.timing(1.0, 250.0, EASE_OUT);
            }
            Some(
                view()
                    .test_id("snackbar")
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .style_when(
                        move || notice.undo && is_large_text(),
                        |s| s.flex_col().items_end().gap(px(0.0)),
                    )
                    .min_h(px(48.0))
                    .py(px(4.0))
                    .pl(px(16.0))
                    .pr(px(8.0))
                    .rounded(px(12.0))
                    .bg(theme.color(|p| p.inverse_surface))
                    .shadow_lg()
                    .bind_opacity(&emerge.interpolate(&[0.0, 1.0], &[0.2, 1.0]))
                    .bind_translate_y(&emerge.interpolate(&[0.0, 1.0], &[8.0, 0.0]))
                    .child(
                        words(notice.text, Type::BodyMedium, color)
                            .py(px(10.0))
                            .flex_grow(1.0)
                            .flex_shrink(1.0),
                    )
                    .children(
                        notice
                            .undo
                            .then(|| text_button(None, "Desfazer", Type::LabelLarge, color, undo)),
                    ),
            )
        }))
}
