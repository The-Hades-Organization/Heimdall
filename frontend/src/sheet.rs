//! Modal sheets: a save's details, with the comparison if there is one, and the help texts.

use heimdall_types::{Action, Comparison, Save};
use leptos::html;
use leptos::prelude::*;

use crate::app::{App, Layer, Sheet, hold_focus};
use crate::compare::{Decisions, FailureNote, Sides, UndoButton};
use crate::icons::{Icon, draw};
use crate::outlook::{Body, Decision, Story};
use crate::shortcuts::ShortcutsSheet;
use crate::{backups, clock, compare, outlook, panel, text};

#[component]
pub fn Sheets() -> impl IntoView {
    let app = expect_context::<App>();
    let sheet = Memo::new(move |_| app.sheet());
    move || {
        sheet.get().map(|sheet| match sheet {
            Sheet::Save(id) => view! { <Details id /> }.into_any(),
            Sheet::HowTo => view! { <HowTo /> }.into_any(),
            Sheet::HowToFix => view! { <HowToFix /> }.into_any(),
            Sheet::Shortcuts => view! { <ShortcutsSheet /> }.into_any(),
            Sheet::HowToConnect => view! { <HowToConnect /> }.into_any(),
        })
    }
}

#[component]
pub fn SheetFrame(#[prop(into)] name: Signal<String>, children: Children) -> impl IntoView {
    let app = expect_context::<App>();
    let dialog = NodeRef::<html::Div>::new();
    hold_focus(dialog);
    view! {
        <button class="scrim" aria-label="Fechar" tabindex="-1" on:click=move |_| app.close()></button>
        <div
            class="sheet"
            role="dialog"
            aria-modal="true"
            aria-label=move || name.get()
            tabindex="-1"
            node_ref=dialog
        >
            <button class="handle" aria-label="Fechar" on:click=move |_| app.close()></button>
            {children()}
        </div>
    }
}

#[component]
fn Details(id: String) -> impl IntoView {
    let app = expect_context::<App>();
    let id = StoredValue::new(id);
    let compared = Memo::new(move |_| {
        app.outlook.with(|outlook| {
            id.with_value(|id| {
                let outlook = outlook.as_ref()?;
                Some(Compared {
                    story: outlook.story(id)?,
                    comparison: outlook.comparison(id)?.clone(),
                    peer: outlook.peer.clone(),
                })
            })
        })
    });
    let save = Memo::new(move |_| {
        app.snapshot
            .with(|snapshot| {
                id.with_value(|id| backups::find_save(snapshot.as_ref()?, id).cloned())
            })
            // A save that only the other phone has.
            .or_else(|| compared.with(|c| outlook::any_version(&c.as_ref()?.comparison).cloned()))
    });
    let kept = Memo::new(move |_| {
        app.backups.with(|backups| {
            id.with_value(|id| {
                backups
                    .iter()
                    .flatten()
                    .filter(|b| b.save.id == *id)
                    .count()
            })
        })
    });
    Effect::new(move || {
        if save.with(Option::is_none) {
            app.close();
        }
    });
    let picked = RwSignal::new(None);
    Effect::new(move || {
        // A new comparison forgets the decisions, and so does an open sheet.
        let decision = app
            .link
            .decisions
            .with(|d| id.with_value(|id| d.get(id).copied()));
        compared.track();
        picked.set(match decision {
            Some(Decision::Copy(direction)) => Some(direction),
            Some(Decision::Leave) | None => None,
        });
    });
    let name = Signal::derive(move || {
        compared
            .with(|c| c.as_ref().map(|c| c.story.title.clone()))
            .or_else(|| save.get().map(|s| s.name))
            .unwrap_or_default()
    });
    let lead = move || {
        let compared = compared.get()?;
        if compared.story.body == Body::Choice
            && let Some(direction) = picked.get()
        {
            return app
                .outlook
                .with(|o| Some(o.as_ref()?.consequence(direction)));
        }
        Some(compared.story.lead)
    };
    let stale_note = Memo::new(move |_| {
        let stopped = app
            .status
            .with(|e| e.as_ref().is_some_and(|e| !e.shizuku.running));
        if stopped {
            Some("Dados da última leitura. Sem o Shizuku, o Heimdall não vê os saves.")
        } else if app.failure.with(Option::is_some) {
            Some("Dados da última leitura que funcionou.")
        } else {
            None
        }
    });
    let file = move || {
        let save = save.get()?;
        let own: Vec<Save> = app.snapshot.with(|s| {
            s.iter()
                .flat_map(|s| &s.games)
                .flat_map(|g| g.saves.clone())
                .collect()
        });
        app.outlook
            .with(|o| compare::file_note(o.as_ref(), &save, &own))
    };
    let body = move || {
        let save = save.get()?;
        let now = app.now.get();
        Some(match compared.get() {
            Some(Compared {
                story,
                comparison,
                peer,
            }) if matches!(story.body, Body::Sides(_) | Body::Choice) => view! {
                {side_warnings(&comparison, &peer)}
                <Sides comparison peer body=story.body picked />
                <p class="body-medium description">{text::description(&save)}</p>
            }
            .into_any(),
            Some(Compared { story, .. }) => view! {
                <FailureNote story />
                {fact_sheet(&save, now)}
            }
            .into_any(),
            None => fact_sheet(&save, now).into_any(),
        })
    };
    let undo = move || {
        let backup_id = compared.with(|c| c.as_ref()?.story.undo.clone())?;
        let save = save.get()?;
        Some(view! { <UndoButton backup_id save /> })
    };
    let decisions = move || {
        compared.get().map(|c| {
            view! { <Decisions save_id=id.get_value() peer=c.peer body=c.story.body picked /> }
        })
    };
    let has_footer = move || {
        kept.get() > 0
            || compared.with(|c| {
                c.as_ref().is_some_and(|c| {
                    c.story.undo.is_some()
                        || matches!(c.story.body, Body::Choice | Body::BringBack(_))
                })
            })
    };
    view! {
        <SheetFrame name>
            <div class="content">
                <h2 class="headline-small">{move || name.get()}</h2>
                <div role="status">
                    {move || stale_note.get().map(|note| view! { <p class="body-large lead">{note}</p> })}
                    {move || lead().map(|lead| view! { <p class="body-large lead">{lead}</p> })}
                </div>
                {body}
                {move || file().map(|file| view! { <p class="body-medium file">{file}</p> })}
            </div>
            <Show when=has_footer>
                <div class="footer">
                    {decisions} {undo} <Show when=move || { kept.get() > 0 }>
                        <button
                            class="text-button title-medium pressable"
                            on:click=move |_| app.replace_top(Layer::Backups(Some(id.get_value())))
                        >
                            {draw(Icon::History)}
                            <span>{move || format!("Ver {}", text::backups(kept.get()))}</span>
                        </button>
                    </Show>
                </div>
            </Show>
        </SheetFrame>
    }
}

/// What the last comparison says about the save of this sheet.
#[derive(Clone, PartialEq)]
struct Compared {
    story: Story,
    comparison: Comparison,
    peer: String,
}

/// A damaged version must not be picked, or replace the other, unnoticed.
fn side_warnings(comparison: &Comparison, peer: &str) -> impl IntoView + use<> {
    let place = |save: &Option<Save>, place: String| {
        save.as_ref()
            .and_then(|save| save.warning)
            .map(|warning| (format!("{} {place}", text::warning(warning).0), warning))
    };
    [
        place(&comparison.here, "neste celular".into()),
        place(&comparison.there, format!("no {peer}")),
    ]
    .into_iter()
    .flatten()
    .map(|(title, warning)| warning_note(title, text::warning(warning).1))
    .collect_view()
}

fn warning_note(title: String, explanation: &'static str) -> impl IntoView {
    view! {
        <div class="alert">
            {draw(Icon::Error)} <div>
                <p class="title-medium">{title}</p>
                <p class="body-medium">{explanation}</p>
            </div>
        </div>
    }
}

fn fact_sheet(save: &Save, now: u64) -> impl IntoView + use<> {
    let facts = text::facts(save, clock::moment(save.saved_at), clock::moment(now));
    view! {
        {save
            .warning
            .map(|warning| {
                let (title, explanation) = text::warning(warning);
                warning_note(title.into(), explanation)
            })}
        {(!facts.is_empty())
            .then(|| {
                view! {
                    <dl class="facts">
                        {facts
                            .into_iter()
                            .map(|(name, value)| {
                                view! {
                                    <div>
                                        <dt class="body-medium">{name}</dt>
                                        <dd class="body-large tabular">{value}</dd>
                                    </div>
                                }
                            })
                            .collect_view()}
                    </dl>
                }
            })}
        <p class="body-medium description">{text::description(save)}</p>
    }
}

const STEPS: [(&str, &str); 5] = [
    (
        "Instalar o Shizuku",
        "Baixe na Play Store. É ele que abre as pastas dos jogos para o Heimdall.",
    ),
    (
        "Ativar as Opções do desenvolvedor",
        "Fica em Configurações, Sobre o telefone, Informações do software. Toque 7 vezes em Número de compilação.",
    ),
    (
        "Ligar a Depuração por Wi-Fi",
        "Fica nas Opções do desenvolvedor. Pode desligar sozinha quando o celular muda de rede.",
    ),
    (
        "Parear e iniciar o Shizuku",
        "No Shizuku, toque em Pareamento. Digite na notificação dele o código que o Android mostrar. Depois toque em Iniciar.",
    ),
    (
        "Permitir o Heimdall",
        "O Shizuku pergunta se o Heimdall pode usar o acesso. Toque em Permitir.",
    ),
];

#[component]
fn HowTo() -> impl IntoView {
    view! {
        <SheetFrame name="Como fazer">
            <div class="content">
                <h2 class="headline-small">"Como fazer"</h2>
                <p class="body-medium">
                    "O Android não deixa um app ver a pasta de outro. O Shizuku abre essa porta. Faça isto uma vez em cada celular."
                </p>
                <ol class="how-to">
                    {STEPS
                        .map(|(title, explanation)| {
                            view! {
                                <li>
                                    <p class="title-medium">{title}</p>
                                    <p class="body-medium">{explanation}</p>
                                </li>
                            }
                        })
                        .collect_view()}
                </ol>
            </div>
        </SheetFrame>
    }
}

#[component]
fn HowToFix() -> impl IntoView {
    let app = expect_context::<App>();
    let action = panel::PanelAction::OpenShizuku;
    view! {
        <SheetFrame name="Iniciar o Shizuku">
            <div class="content">
                <h2 class="headline-small">"Iniciar o Shizuku"</h2>
                <ol class="how-to">
                    <li class="body-large">"Abra o Shizuku e toque em Iniciar."</li>
                    <li class="body-large">
                        "Se ele pedir, ligue de novo a Depuração por Wi-Fi, nas Opções do desenvolvedor."
                    </li>
                    <li class="body-large">"Volte ao Heimdall."</li>
                </ol>
                <p class="body-medium">
                    "O que você já configurou continua valendo. O Android para o Shizuku quando o celular reinicia."
                </p>
            </div>
            <div class="footer">
                <button
                    class="button title-medium pressable filled"
                    on:click=move |_| {
                        app.close();
                        app.perform(Action::OpenShizuku);
                    }
                >
                    {draw(action.icon())}
                    <span>{action.label()}</span>
                </button>
                <button class="text-button title-medium pressable" on:click=move |_| app.replace_top(Layer::Setup)>
                    {draw(Icon::Checklist)}
                    <span>"Conferir as etapas"</span>
                </button>
            </div>
        </SheetFrame>
    }
}

#[component]
fn HowToConnect() -> impl IntoView {
    let app = expect_context::<App>();
    let action = panel::PanelAction::Search;
    // Fixed when it opens, so that a new search does not empty it.
    let reason = app
        .outlook
        .with_untracked(|o| Some(o.as_ref()?.why_not_compared()?.to_owned()));
    view! {
        <SheetFrame name="Como resolver">
            <div class="content">
                <h2 class="headline-small">"Como resolver"</h2>
                <p class="body-large lead">{reason}</p>
            </div>
            <div class="footer">
                <button
                    class="button title-medium pressable filled"
                    on:click=move |_| {
                        app.close();
                        app.run(action);
                    }
                >
                    {draw(action.icon())}
                    <span>{action.label()}</span>
                </button>
            </div>
        </SheetFrame>
    }
}
