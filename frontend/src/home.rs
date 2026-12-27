//! Main screen: the games, their saves and the status panel at the bottom.

use std::time::Duration;

use heimdall_types::{Game, Save, SaveKind};
use heimdall_view::restore::{ACCEPT, Request};
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::prelude::*;

use crate::app::{App, Layer, Sheet, reduced_motion};
use crate::arrivals::ArrivalNotes;
use crate::icons::{Icon, draw};
use crate::outlook::{BadgeTone, Mark};
use crate::panel::{self, Group, Panel, PanelAction, Progress, Shape, Tone};
use crate::problem::warning_badge;
use crate::storage::GameList;
use crate::{bridge, clock, text};

/// Takes focus back when the Backups screen closes.
pub const BACKUPS_BUTTON: &str = "open-backups";

#[component]
pub fn Home() -> impl IntoView {
    let app = expect_context::<App>();
    let linked_to = Memo::new(move |_| {
        app.outlook.with(|outlook| {
            let outlook = outlook.as_ref()?;
            outlook
                .is_linked()
                .then(|| format!("Pareado com o {}", outlook.peer))
        })
    });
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
                    {move || {
                        linked_to
                            .get()
                            .or_else(read_at)
                            .map(|line| view! { <p class="body-medium tabular">{line}</p> })
                    }}
                </div>
                <button
                    id=BACKUPS_BUTTON
                    class="icon-button pressable"
                    aria-label="Backups"
                    on:click=move |_| app.open(Layer::Backups(None))
                >
                    {draw(Icon::History)}
                </button>
                <button
                    class="icon-button pressable"
                    aria-label="Mais opções"
                    aria-haspopup="menu"
                    on:click=move |_| app.open(Layer::Menu)
                >
                    {draw(Icon::More)}
                </button>
            </header>
            <div class="scroll">
                <ArrivalNotes />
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
        let group = app.status.with(|status| {
            app.snapshot
                .with(|snapshot| panel::group(game, status.as_ref(), snapshot.as_ref(), failed))
        });
        let only_there = app
            .outlook
            .with(|o| o.as_ref().map_or_else(Vec::new, |o| o.only_there(game)));
        group.with_more(only_there)
    });
    let summary = Memo::new(move |_| {
        group.with(|group| {
            let own_problem = (BadgeTone::Problem, group.summary.clone());
            // A folder that did not open matters more than the comparison.
            if group.has_problem {
                return own_problem;
            }
            app.outlook
                .with(|o| o.as_ref()?.summary(&group.saves))
                .unwrap_or((BadgeTone::Quiet, own_problem.1))
        })
    });
    view! {
        <GameSection list=GameList::Saves game summary>
            <GroupContent group />
        </GameSection>
    }
}

/// One game with what belongs to it, which the person opens and closes. `summary` stands
/// for it while closed.
#[component]
pub fn GameSection(
    list: GameList,
    game: Game,
    #[prop(into)] summary: Signal<(BadgeTone, String)>,
    children: Children,
) -> impl IntoView {
    let app = expect_context::<App>();
    let summary_icon = move || match summary.with(|s| s.0) {
        BadgeTone::Problem => Some(draw(Icon::Error)),
        BadgeTone::Question => Some(draw(Icon::Choose)),
        BadgeTone::Quiet | BadgeTone::Moving => None,
    };
    let games = app.collapsed_in(list);
    let collapsed = Memo::new(move |_| games.with(|games| games.contains(&game)));
    let id = format!("{list:?}-{game:?}").to_lowercase();
    view! {
        <section class="game" class:collapsed=move || collapsed.get()>
            <h2>
                <button
                    class="game-header pressable"
                    aria-expanded=move || (!collapsed.get()).to_string()
                    aria-controls=id.clone()
                    on:click=move |_| app.toggle_group(list, game)
                >
                    <GameIcon game />
                    <span class="text">
                        <span class="title-medium">{game.name()}</span>
                        <Show when=move || collapsed.get()>
                            <span class=move || {
                                format!("summary label-large {}", summary.with(|s| s.0.class()))
                            }>{summary_icon} <span>{move || summary.with(|s| s.1.clone())}</span></span>
                        </Show>
                    </span>
                    {draw(Icon::Chevron)}
                </button>
            </h2>
            <div class="fold" id=id inert=move || collapsed.get()>
                <div>{children()}</div>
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
        <For
            each=move || group.with(|g| g.interrupted.clone())
            key=|save| save.id.clone()
            children=move |save| view! { <InterruptedNote save /> }
        />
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

/// Which save a restore left in pieces, and the two ways out.
#[component]
fn InterruptedNote(save: Save) -> impl IntoView {
    let app = expect_context::<App>();
    let text = panel::interrupted_text(&save);
    let save = StoredValue::new(save);
    let has_backup = Memo::new(move |_| {
        app.backups.with(|backups| {
            save.with_value(|save| backups.iter().flatten().any(|b| b.save.id == save.id))
        })
    });
    view! {
        <div class="item note">
            <p class="body-large">{panel::INTERRUPTED.0}</p>
            <p class="body-medium">{text}</p>
            <div class="ways-out">
                <Show when=move || has_backup.get()>
                    <button
                        class="text-button label-large pressable"
                        on:click=move |_| {
                            app.open(Layer::Backups(Some(save.with_value(|s| s.id.clone()))));
                        }
                    >
                        {draw(Icon::Restore)}
                        <span>"Restaurar um backup"</span>
                    </button>
                </Show>
                <button
                    class="text-button label-large pressable"
                    aria-haspopup="dialog"
                    on:click=move |_| app.ask_restore(save.with_value(Request::accept))
                >
                    {draw(Icon::Check)}
                    <span>{ACCEPT}</span>
                </button>
            </div>
        </div>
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
    let badge = Memo::new(move |_| {
        app.outlook
            .with(|o| id.with_value(|id| o.as_ref()?.badge(id)))
    });
    let moving = Memo::new(move |_| {
        app.outlook
            .with(|o| id.with_value(|id| o.as_ref()?.moving_version(id).cloned()))
    });
    let badge_view = move || {
        badge.get().map(|badge| {
            let mark = match badge.mark {
                Mark::None => None,
                Mark::Spinner => Some(view! { <i class="spinner"></i> }.into_any()),
                Mark::Icon(icon) => Some(draw(icon).into_any()),
            };
            view! {
                <span class=format!("badge label-large {}", badge.tone.class())>
                    {mark} <span>{badge.text}</span>
                </span>
            }
        })
    };
    let warning = move || {
        // The badge already says that it did not open.
        let told = badge.with(|b| b.is_some_and(|b| b.tone == BadgeTone::Problem));
        save.with(|save| save.warning)
            .filter(|_| !told)
            .map(warning_badge)
    };
    let date = move || {
        if badge.with(|b| b.is_some_and(|b| !b.with_date)) {
            return None;
        }
        let version = moving.get().unwrap_or_else(|| save.get());
        version.warning.is_none().then(|| {
            let now = clock::moment(app.now.get());
            let date = text::support(&version, clock::moment(version.saved_at), now);
            view! { <span class="body-medium tabular">{date}</span> }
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
                    <span class="support">{badge_view} {warning} {date}</span>
                </span>
                <span class="details-mark" aria-hidden="true">
                    {draw(Icon::Details)}
                </span>
                <span class="sr-only">
                    {move || {
                        if badge.with(Option::is_some) {
                            "Ver detalhes e comparar os celulares"
                        } else {
                            "Ver detalhes"
                        }
                    }}
                </span>
            </button>
        </li>
    }
}

/// Its height takes 350 ms to change.
const PANEL_SETTLES: Duration = Duration::from_millis(450);

fn place_snackbar(panel_height: f64) {
    if let Some(root) = bridge::root() {
        // The CSS has a fallback for the snackbar position.
        root.style()
            .set_property("--panel-height", &format!("{panel_height}px"))
            .ok();
    }
}

#[component]
fn StatusPanel() -> impl IntoView {
    let app = expect_context::<App>();
    let panel = app.panel;
    let section = NodeRef::<html::Section>::new();
    let content = NodeRef::<html::Div>::new();
    let heading = NodeRef::<html::H2>::new();
    let height = StoredValue::new(0.0);
    // The pressed button may be gone from the next state.
    let pressed = StoredValue::new(false);
    Effect::new(move |before: Option<Panel>| {
        let now = panel.get();
        let changed = before.is_some_and(|before| before.title != now.title);
        request_animation_frame(move || {
            let section_ref = section;
            let (Some(section), Some(content)) = (section.get_untracked(), content.get_untracked())
            else {
                return;
            };
            let focus_lost = document()
                .active_element()
                .is_none_or(|e| e.tag_name() == "BODY");
            if pressed.get_value()
                && focus_lost
                && let Some(heading) = heading.get_untracked()
            {
                // The heading is on screen and has a tabindex.
                heading.focus().ok();
            }
            let new_height = f64::from(section.offset_height());
            let old_height = height.get_value();
            height.set_value(new_height);
            place_snackbar(new_height);
            // A panel still growing from the previous state measures wrong.
            set_timeout(
                move || {
                    if let Some(section) = section_ref.try_get_untracked().flatten() {
                        let settled = f64::from(section.offset_height());
                        height.set_value(settled);
                        place_snackbar(settled);
                    }
                },
                PANEL_SETTLES,
            );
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
    // A button that opens a screen of Android stays usable during a reload.
    let reading = move || {
        busy()
            && matches!(
                primary.get(),
                Some(
                    PanelAction::Refresh
                        | PanelAction::Retry
                        | PanelAction::Search
                        | PanelAction::Verify
                )
            )
    };
    let tone = Memo::new(move |_| panel.with(|p| p.tone));
    // Looking again after everything went well, or just reading again, is optional.
    let is_tonal = move || {
        tone.get() == Tone::Neutral
            && !matches!(primary.get(), Some(PanelAction::Search | PanelAction::Pair))
    };
    let run = move |action| {
        pressed.set_value(true);
        app.run(action);
    };
    view! {
        <section
            class="panel"
            class:attention=move || tone.get() == Tone::Attention
            class:action=move || tone.get() == Tone::Action
            class:failure=move || tone.get() == Tone::Failure
            aria-label="Estado dos saves"
            node_ref=section
        >
            <div node_ref=content>
                <div class:with-shape=move || panel.with(|p| p.shape.is_some()) role="status">
                    {move || panel.with(|p| p.shape).map(shape)}
                    <div>
                        <h2 class="headline-medium" tabindex="-1" node_ref=heading>{move || panel.with(|p| p.title.clone())}</h2>
                        {move || {
                            panel
                                .with(Panel::whole_support)
                                .map(|support| view! { <p class="body-large">{support}</p> })
                        }}
                    </div>
                </div>
                <ProgressBar progress=Memo::new(move |_| panel.with(|p| p.progress.clone())) />
                <Show when=move || primary.get().is_some()>
                    <div class="actions">
                        <button
                            class="button title-medium pressable"
                            class:filled=move || !is_tonal()
                            class:tonal=is_tonal
                            aria-disabled=move || reading().then_some("true")
                            on:click=move |_| {
                                if let Some(action) = primary.get_untracked() {
                                    run(action);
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
                                        "Lendo os saves".into()
                                    } else {
                                        primary.get().map_or_else(String::new, PanelAction::label)
                                    }
                                }}
                            </span>
                        </button>
                        {move || {
                            secondary
                                .get()
                                .map(|action| {
                                    view! {
                                        <button class="text-button title-medium pressable" on:click=move |_| run(action)>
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

#[component]
fn ProgressBar(progress: Memo<Option<Progress>>) -> impl IntoView {
    let percent = move || progress.with(|p| p.as_ref().map_or(0.0, |p| p.fraction * 100.0));
    let spoken = move || progress.with(|p| p.as_ref().map(|p| p.spoken.clone()));
    let position = move || progress.with(|p| p.as_ref()?.position.clone());
    view! {
        <Show when=move || progress.with(Option::is_some)>
            <div
                class="copy-progress"
                role="progressbar"
                aria-label="Andamento da sincronização"
                aria-valuemin="0"
                aria-valuemax="100"
                aria-valuenow=move || format!("{:.0}", percent())
                aria-valuetext=spoken
                style:--done=move || format!("{:.1}%", percent())
            >
                <b></b>
                <u></u>
            </div>
            <p class="copy-position body-medium tabular" aria-hidden="true">
                {position}
            </p>
        </Show>
    }
}

/// Material's `Cookie9Sided`: a circle with nine waves.
fn shape(shape: Shape) -> impl IntoView {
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
        <span class="shape" class:done=shape == Shape::Done>
            <svg class="outline" viewBox="0 0 100 100" aria-hidden="true">
                <path d=outline></path>
            </svg>
            {draw(match shape {
                Shape::Working => Icon::Retry,
                Shape::Done => Icon::Check,
            })}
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
