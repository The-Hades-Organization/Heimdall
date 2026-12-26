//! Main screen: the games, their saves and the status panel at the bottom.

use heimdall_types::{Game, Save, SaveKind};
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::prelude::*;

use crate::app::{App, Layer, Sheet, reduced_motion};
use crate::icons::{Icon, draw};
use crate::panel::{self, Failure, Group, Panel, PanelAction, Tone};
use crate::{bridge, clock, text};

/// Takes focus back when the Backups screen closes.
pub const BACKUPS_BUTTON: &str = "open-backups";

#[component]
pub fn Home() -> impl IntoView {
    let app = expect_context::<App>();
    let read_at = move || {
        app.snapshot.with(|l| {
            l.as_ref()
                .map(|l| text::read_label(clock::moment(l.taken_at), clock::moment(app.now.get())))
        })
    };
    view! {
        <main class="screen home">
            <header class="top-bar">
                <div class="heading">
                    <h1 class="title-large" tabindex="-1">
                        "Heimdall"
                    </h1>
                    {move || read_at().map(|read_at| view! { <p class="body-medium tabular">{read_at}</p> })}
                </div>
                <button
                    id=BACKUPS_BUTTON
                    class="icon-button pressable"
                    aria-label="Backups"
                    on:click=move |_| app.open(Layer::Backups(None))
                >
                    {draw(Icon::History)}
                </button>
            </header>
            <div class="scroll">
                {Game::ALL.map(|game| view! { <GameGroup game /> }).collect_view()}
            </div>
            <StatusPanel />
        </main>
    }
}

#[component]
fn GameGroup(game: Game) -> impl IntoView {
    let app = expect_context::<App>();
    let group = Memo::new(move |_| {
        let failed = app.failure.with(Option::is_some);
        app.status.with(|status| {
            app.snapshot
                .with(|snapshot| panel::group(game, status.as_ref(), snapshot.as_ref(), failed))
        })
    });
    let collapsed = Memo::new(move |_| app.collapsed.with(|m| m.contains(&game)));
    let id = match game {
        Game::Stardew => "group-stardew",
        Game::Terraria => "group-terraria",
    };
    view! {
        <section class="game" class:collapsed=move || collapsed.get()>
            <h2>
                <button
                    class="game-header pressable"
                    aria-expanded=move || (!collapsed.get()).to_string()
                    aria-controls=id
                    on:click=move |_| app.toggle_group(game)
                >
                    <GameIcon game />
                    <span class="text">
                        <span class="title-medium">{game.name()}</span>
                        <Show when=move || collapsed.get()>
                            <span class="summary label-large" class:problem=move || group.with(|g| g.has_problem)>
                                {move || group.with(|g| g.has_problem).then(|| draw(Icon::Error))}
                                {move || group.with(|g| g.summary.clone())}
                            </span>
                        </Show>
                    </span>
                    {draw(Icon::Chevron)}
                </button>
            </h2>
            <div class="fold" id=id inert=move || collapsed.get()>
                <div>
                    <GroupContent group />
                </div>
            </div>
        </section>
    }
}

#[component]
fn GameIcon(game: Game) -> impl IntoView {
    let app = expect_context::<App>();
    let icon = Memo::new(move |_| {
        app.status.with(|e| {
            e.as_ref()?
                .games
                .iter()
                .find(|j| j.game == game)?
                .icon
                .clone()
        })
    });
    let broken = RwSignal::new(false);
    move || match icon.get().filter(|_| !broken.get()) {
        Some(icon) => view! {
            <img class="game-icon" src=icon alt="" on:error=move |_| broken.set(true) />
        }
        .into_any(),
        None => {
            view! { <span class="game-icon placeholder">{draw(Icon::NoGame)}</span> }.into_any()
        }
    }
}

#[component]
fn GroupContent(group: Memo<Group>) -> impl IntoView {
    view! {
        <Show when=move || group.with(|g| !g.saves.is_empty())>
            <ul>
                <For
                    each=move || group.with(|g| g.saves.clone())
                    key=|save| save.id.clone()
                    children=move |save| view! { <SaveRow initial=save group /> }
                />
            </ul>
        </Show>
        {move || {
            group
                .with(|g| g.notice)
                .map(|(title, next_step)| {
                    view! {
                        <div class="item note">
                            <p class="body-large">{title}</p>
                            <p class="body-medium">{next_step}</p>
                        </div>
                    }
                })
        }}
        <Show when=move || group.with(|g| g.skeleton)>
            <div class="item skeleton" aria-hidden="true">
                <i></i>
                <span class="text">
                    <b></b>
                    <b></b>
                </span>
            </div>
        </Show>
    }
}

#[component]
fn SaveRow(initial: Save, group: Memo<Group>) -> impl IntoView {
    let app = expect_context::<App>();
    let id = StoredValue::new(initial.id.clone());
    // The row stays in place when a reload changes the save, so it keeps focus.
    let save = Memo::new(move |before: Option<&Save>| {
        group.with(|g| {
            g.saves
                .iter()
                .find(|s| id.with_value(|id| *id == s.id))
                .or(before)
                .unwrap_or(&initial)
                .clone()
        })
    });
    let support = move || {
        save.with(|save| match save.warning {
            Some(warning) => view! {
                <span class="badge label-large problem">{draw(Icon::Error)} {text::warning(warning).0}</span>
            }
            .into_any(),
            None => {
                let now = clock::moment(app.now.get());
                let support = text::support(save, clock::moment(save.saved_at), now);
                view! { <span class="body-medium tabular">{support}</span> }.into_any()
            }
        })
    };
    let icon = move || {
        draw(match save.with(|s| s.kind) {
            SaveKind::Farm => Icon::Farm,
            SaveKind::Character => Icon::Character,
            SaveKind::World => Icon::World,
        })
    };
    view! {
        <li>
            <button
                class="item pressable"
                aria-haspopup="dialog"
                on:click=move |_| app.open(Layer::Sheet(Sheet::Save(id.get_value())))
            >
                {icon}
                <span class="text">
                    <span class="body-large name">
                        {move || save.with(|s| s.name.clone())}
                        <span class="sr-only">
                            {move || format!(", {}.", text::kind_label(save.with(|s| s.kind)))}
                        </span>
                    </span>
                    <span class="support">{support}</span>
                </span>
                <span class="details-mark" aria-hidden="true">
                    {draw(Icon::Details)}
                </span>
                <span class="sr-only">"Ver detalhes"</span>
            </button>
        </li>
    }
}

#[component]
fn StatusPanel() -> impl IntoView {
    let app = expect_context::<App>();
    let panel = Memo::new(move |_| {
        app.status.with(|status| {
            app.snapshot.with(|snapshot| {
                app.failure.with(|failure: &Option<Failure>| {
                    panel::panel(status.as_ref(), snapshot.as_ref(), failure.as_ref())
                })
            })
        })
    });
    let section = NodeRef::<html::Section>::new();
    let content = NodeRef::<html::Div>::new();
    let height = StoredValue::new(0.0);
    Effect::new(move |before: Option<Panel>| {
        let now = panel.get();
        let changed = before.is_some_and(|before| before.title != now.title);
        request_animation_frame(move || {
            let (Some(section), Some(content)) = (section.get_untracked(), content.get_untracked())
            else {
                return;
            };
            let new_height = f64::from(section.offset_height());
            let old_height = height.get_value();
            height.set_value(new_height);
            if let Some(root) = bridge::root() {
                // The CSS has a fallback for the snackbar position.
                root.style()
                    .set_property("--panel-height", &format!("{new_height}px"))
                    .ok();
            }
            if !changed || reduced_motion() {
                return;
            }
            if old_height != new_height {
                let height = |h: f64| JsValue::from_str(&format!("{h}px"));
                animate(
                    &section,
                    "height",
                    [height(old_height), height(new_height)],
                    350,
                );
            }
            animate(&content, "opacity", [0.2.into(), 1.into()], 300);
            animate(
                &content,
                "transform",
                ["translateY(8px)".into(), "none".into()],
                300,
            );
        });
        now
    });

    let busy = move || app.busy.get();
    let primary = Memo::new(move |_| panel.with(|p| p.primary));
    let secondary = Memo::new(move |_| panel.with(|p| p.secondary));
    // The button that opens Shizuku stays usable during a reload.
    let reading = move || {
        busy()
            && matches!(
                primary.get(),
                Some(PanelAction::Refresh | PanelAction::Retry)
            )
    };
    view! {
        <section
            class="panel"
            class:attention=move || panel.with(|p| p.tone == Tone::Attention)
            aria-label="Saves deste celular"
            node_ref=section
        >
            <div node_ref=content>
                <div class:with-shape=move || panel.with(|p| p.reading) role="status">
                    {move || panel.with(|p| p.reading).then(shape)}
                    <div>
                        <h2 class="headline-medium">{move || panel.with(|p| p.title.clone())}</h2>
                        {move || {
                            panel
                                .with(|p| p.support.clone())
                                .map(|support| view! { <p class="body-large">{support}</p> })
                        }}
                    </div>
                </div>
                <Show when=move || primary.get().is_some()>
                    <div class="actions">
                        <button
                            class="button title-medium pressable"
                            class:filled=move || panel.with(|p| p.tone == Tone::Attention)
                            class:tonal=move || panel.with(|p| p.tone == Tone::Neutral)
                            aria-disabled=move || reading().then_some("true")
                            on:click=move |_| {
                                if let Some(action) = primary.get_untracked() {
                                    app.run(action);
                                }
                            }
                        >
                            {move || {
                                if reading() {
                                    Some(view! { <i class="spinner"></i> }.into_any())
                                } else {
                                    primary.get().map(|t| draw(t.icon()).into_any())
                                }
                            }}
                            <span>
                                {move || {
                                    if reading() {
                                        "Lendo os saves"
                                    } else {
                                        primary.get().map_or("", PanelAction::label)
                                    }
                                }}
                            </span>
                        </button>
                        {move || {
                            secondary
                                .get()
                                .map(|action| {
                                    view! {
                                        <button class="text-button title-medium pressable" on:click=move |_| app.run(action)>
                                            {draw(action.icon())}
                                            <span>{action.label()}</span>
                                        </button>
                                    }
                                })
                        }}
                    </div>
                </Show>
            </div>
        </section>
    }
}

/// Material's `Cookie9Sided`: a circle with nine waves.
fn shape() -> impl IntoView {
    const POINTS: u32 = 180;
    let outline: String = (0..=POINTS)
        .map(|i| {
            let angle = f64::from(i) / f64::from(POINTS) * std::f64::consts::TAU;
            let radius = 46.0 + 3.6 * (9.0 * angle).cos();
            format!(
                "{}{:.1} {:.1}",
                if i == 0 { "M" } else { "L" },
                50.0 + radius * angle.cos(),
                50.0 + radius * angle.sin()
            )
        })
        .collect();
    view! {
        <span class="shape">
            <svg class="outline" viewBox="0 0 100 100" aria-hidden="true">
                <path d=outline></path>
            </svg>
            {draw(Icon::Retry)}
        </span>
    }
}

#[wasm_bindgen]
extern "C" {
    /// `web-sys` only exposes `Element.animate` behind an unstable flag.
    type Animatable;
    #[wasm_bindgen(method)]
    fn animate(this: &Animatable, keyframes: &JsValue, options: &JsValue);
}

fn animate(target: &web_sys::Element, property: &str, values: [JsValue; 2], ms: u32) {
    let object = |entries: &[(&str, JsValue)]| {
        let object = js_sys::Object::new();
        for (key, value) in entries {
            // Setting a key on a fresh object cannot fail.
            js_sys::Reflect::set(&object, &(*key).into(), value).ok();
        }
        object
    };
    let keyframes = object(&[(property, js_sys::Array::from_iter(values).into())]);
    let options = object(&[
        ("duration", ms.into()),
        ("easing", "cubic-bezier(0.2, 0, 0, 1)".into()),
    ]);
    target
        .unchecked_ref::<Animatable>()
        .animate(&keyframes, &options);
}
