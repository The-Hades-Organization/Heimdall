//! What a save's sheet shows once both phones were compared.

use heimdall_types::{Backup, Comparison, Direction, Save};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::app::App;
use crate::clock;
use crate::icons::{Icon, draw};
use crate::outlook::{Body, Decision, Outlook, Story, direction_label, newest};
use crate::restore::{Errand, Request};
use crate::text::{self, Current};

const HERE: &str = "Neste celular";

type Fact = (&'static str, String);

/// The facts that differ, side by side, and the ones that do not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Facts {
    different: Vec<(&'static str, String, String)>,
    equal: Vec<Fact>,
}

fn compare_facts(here: &[Fact], there: &[Fact]) -> Facts {
    const UNKNOWN: &str = "Desconhecido";
    let find = |facts: &[Fact], name| {
        facts
            .iter()
            .find(|(n, _)| *n == name)
            .map_or_else(|| UNKNOWN.to_owned(), |(_, value)| value.clone())
    };
    let mut names: Vec<&'static str> = here.iter().map(|(name, _)| *name).collect();
    for (name, _) in there {
        if !names.contains(name) {
            names.push(name);
        }
    }
    let mut facts = Facts::default();
    for name in names {
        let (here, there) = (find(here, name), find(there, name));
        if here == there {
            facts.equal.push((name, here));
        } else {
            facts.different.push((name, here, there));
        }
    }
    facts
}

fn equal_line(equal: &[Fact]) -> Option<String> {
    let facts: Vec<String> = equal
        .iter()
        .map(|(name, value)| format!("{} {}", name.to_lowercase(), value.to_lowercase()))
        .collect();
    (!facts.is_empty()).then(|| format!("Igual nos dois: {}", facts.join(", ")))
}

/// Both versions, or the choice between them.
#[component]
pub fn Sides(
    comparison: Comparison,
    peer: String,
    body: Body,
    /// The version the person picked, as the direction it would travel.
    picked: RwSignal<Option<Direction>>,
) -> impl IntoView {
    let app = expect_context::<App>();
    let is_choice = body == Body::Choice;
    let now = clock::moment(app.now.get_untracked());
    let facts = |save: &Option<Save>| {
        save.as_ref().map_or_else(Vec::new, |save| {
            text::facts(save, clock::moment(save.saved_at), now)
        })
    };
    let facts = compare_facts(&facts(&comparison.here), &facts(&comparison.there));
    let newest = newest(&comparison);
    let winner = move || match body {
        Body::Sides(direction) => direction,
        _ => picked.get(),
    };
    let row_count = facts.different.len() + 2;
    let side = |side: Direction, name: String| {
        let tags = move || {
            let loses = winner().is_some_and(|winner| winner != side);
            view! {
                {(newest == Some(side))
                    .then(|| view! { <span class="tag newest">{draw(Icon::Newest)} "Mais novo"</span> })}
                {loses.then(|| view! { <span class="tag">{draw(Icon::History)} "Vira backup"</span> })}
            }
        };
        let rows = facts
            .different
            .iter()
            .enumerate()
            .map(|(i, (label, here, there))| {
                let value = match side {
                    Direction::Send => here.clone(),
                    Direction::Receive => there.clone(),
                };
                let class = if i == 0 {
                    "title-large tabular"
                } else {
                    "body-large tabular"
                };
                view! {
                    <span class="fact">
                        <span class="body-medium">{*label}</span>
                        <span class=class>{value}</span>
                    </span>
                }
            })
            .collect_view();
        let content = view! {
            <span class="side-name label-large">
                {is_choice.then(|| view! { <i class="radio"></i> })}
                <span>{name.clone()}</span>
            </span>
            <span class="tags label-large">{tags}</span>
            {rows}
        };
        let rows = format!("--rows: {row_count}");
        if is_choice {
            view! {
                <button
                    class="side pressable"
                    style=rows
                    role="radio"
                    aria-checked=move || (picked.get() == Some(side)).to_string()
                    tabindex=move || {
                        let first = picked.get().is_none() && side == Direction::Send;
                        if first || picked.get() == Some(side) { "0" } else { "-1" }
                    }
                    on:click=move |_| picked.set(Some(side))
                >
                    {content}
                </button>
            }
            .into_any()
        } else {
            view! {
                <div class="side" style=rows role="group" aria-label=name>
                    {content}
                </div>
            }
            .into_any()
        }
    };
    let sides = view! {
        {side(Direction::Send, HERE.to_owned())}
        {side(Direction::Receive, peer)}
    };
    let same_facts = facts.different.is_empty();
    view! {
        {if is_choice {
            view! {
                <div class="sides" role="radiogroup" aria-label="Versões" on:keydown=pick_with_arrows>
                    {sides}
                </div>
            }
                .into_any()
        } else {
            view! { <div class="sides">{sides}</div> }.into_any()
        }}
        {same_facts
            .then(|| {
                view! {
                    <p class="body-medium">
                        "O que dá para ver é igual, mas os arquivos são diferentes."
                    </p>
                }
            })}
        {equal_line(&facts.equal)
            .map(|line| {
                view! { <p class="equal body-medium">{draw(Icon::Check)} <span>{line}</span></p> }
            })}
    }
}

fn pick_with_arrows(event: web_sys::KeyboardEvent) {
    if !matches!(
        event.key().as_str(),
        "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown"
    ) {
        return;
    }
    event.prevent_default();
    let current = event
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
    // There are only two, so any arrow goes to the other one.
    let other = current
        .and_then(|e| {
            e.next_element_sibling()
                .or_else(|| e.previous_element_sibling())
        })
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(other) = other {
        // It is on screen, beside the one in focus.
        other.focus().ok();
        other.click();
    }
}

/// What the person can do about this save from its sheet.
#[component]
pub fn Decisions(
    save_id: String,
    peer: String,
    body: Body,
    picked: RwSignal<Option<Direction>>,
) -> impl IntoView {
    let app = expect_context::<App>();
    let save_id = StoredValue::new(save_id);
    let decide = move |decision| app.decide(save_id.get_value(), decision);
    match body {
        Body::Choice => {
            let label = move || match picked.get() {
                None => "Escolha uma versão".into(),
                Some(Direction::Send) => "Manter a deste celular".into(),
                Some(Direction::Receive) => format!("Manter a do {peer}"),
            };
            view! {
                <button
                    class="button title-medium pressable filled"
                    aria-disabled=move || picked.get().is_none().then_some("true")
                    on:click=move |_| {
                        if let Some(direction) = picked.get_untracked() {
                            decide(Decision::Copy(direction));
                        }
                    }
                >
                    {move || picked.get().map(|_| draw(Icon::Check))}
                    <span>{label}</span>
                </button>
                <button
                    class="text-button title-medium pressable"
                    on:click=move |_| decide(Decision::Leave)
                >
                    {draw(Icon::Check)}
                    <span>"Deixar como está"</span>
                </button>
            }
            .into_any()
        }
        Body::BringBack(direction) => {
            let icon = match direction {
                Direction::Send => Icon::Upload,
                Direction::Receive => Icon::Download,
            };
            view! {
                <button
                    class="button title-medium pressable filled"
                    on:click=move |_| decide(Decision::Copy(direction))
                >
                    {draw(icon)}
                    <span>{format!("{} de novo", direction_label(direction))}</span>
                </button>
                <button
                    class="text-button title-medium pressable"
                    on:click=move |_| decide(Decision::Leave)
                >
                    {draw(Icon::Check)}
                    <span>"Deixar como está"</span>
                </button>
            }
            .into_any()
        }
        Body::Facts | Body::Sides(_) => ().into_any(),
    }
}

/// Brings back the version that this sync replaced, through the usual confirmation.
#[component]
pub fn UndoButton(backup_id: String, save: Save) -> impl IntoView {
    let app = expect_context::<App>();
    let ask = move |_| {
        let now = clock::moment(app.now.get_untracked());
        let backup = app.backups.with_untracked(|backups| {
            backups
                .iter()
                .flatten()
                .find(|b| b.id == backup_id)
                .cloned()
        });
        app.ask_restore_from_sheet(Request {
            question: Some(undo_question(backup.as_ref(), &save, now)),
            errand: Errand::Restore(backup_id.clone()),
            save_name: save.name.clone(),
            game: save.game,
        });
    };
    view! {
        <button class="button title-medium pressable tonal" on:click=ask>
            {draw(Icon::Restore)}
            <span>"Voltar à versão anterior"</span>
        </button>
    }
}

fn undo_question(backup: Option<&Backup>, save: &Save, now: text::Moment) -> String {
    match backup {
        Some(backup) => text::restore_question(
            backup,
            clock::moment(backup.created_at),
            now,
            Current::Present,
        ),
        None => format!(
            "Volta para a versão que estava neste celular. A versão atual vira backup. Deixe o {} fechado.",
            save.game.name()
        ),
    }
}

/// A repeated name and kind only differ by the file.
pub fn file_note(outlook: Option<&Outlook>, save: &Save, others: &[Save]) -> Option<String> {
    let repeated = |other: &Save| {
        other.id != save.id
            && other.game == save.game
            && other.name == save.name
            && other.kind == save.kind
    };
    let there = outlook.map_or_else(Vec::new, |o| o.only_there(save.game));
    let file = save.id.rsplit('/').next()?;
    others
        .iter()
        .chain(&there)
        .any(repeated)
        .then(|| format!("Arquivo {file}"))
}

#[component]
pub fn FailureNote(story: Story) -> impl IntoView {
    story.failure.map(|reason| {
        view! {
            <div class="alert">
                {draw(Icon::Error)} <p class="body-large">{reason}</p>
            </div>
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_differs_goes_side_by_side() {
        let here = [("Dia", "14 do outono".to_owned()), ("Ano", "2".to_owned())];
        let there = [("Dia", "11 do outono".to_owned()), ("Ano", "2".to_owned())];
        let facts = compare_facts(&here, &there);
        assert_eq!(
            facts.different,
            [("Dia", "14 do outono".to_owned(), "11 do outono".to_owned())]
        );
        assert_eq!(
            equal_line(&facts.equal).as_deref(),
            Some("Igual nos dois: ano 2")
        );
    }

    #[test]
    fn a_fact_missing_on_one_side_is_unknown() {
        let there = [("Tempo jogado", "2 h 05 min".to_owned())];
        let facts = compare_facts(&[], &there);
        assert_eq!(facts.different[0].1, "Desconhecido");
        assert_eq!(equal_line(&facts.equal), None);
    }
}
