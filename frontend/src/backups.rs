//! Backups screen: the copies kept on this phone, by game and by day.

mod groups;

use heimdall_types::{FolderState, Save, Snapshot, Status};
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::app::{App, focus_heading};
use crate::clock;
use crate::home::{BACKUPS_BUTTON, GameSection};
use crate::icons::{Icon, draw};
use crate::outlook::BadgeTone;
use crate::panel::{self, Failure, PanelAction};
use crate::problem::{Problem, ProblemCard, warning_badge};
use crate::restore::{Errand, Request};
use crate::storage::GameList;
use crate::text::{self, Current};
use groups::{Day, GameGroup, Row, groups, newest_of};

pub fn find_save<'a>(snapshot: &'a Snapshot, id: &str) -> Option<&'a Save> {
    snapshot
        .games
        .iter()
        .flat_map(|game| &game.saves)
        .find(|save| save.id == id)
}

/// Whether there is a version on the phone for the restore to replace.
fn current(save: &Save, snapshot: Option<&Snapshot>, up_to_date: bool) -> Current {
    let Some(snapshot) = snapshot else {
        return Current::Unknown;
    };
    if find_save(snapshot, &save.id).is_some() {
        return Current::Present;
    }
    let folder_failed = snapshot
        .games
        .iter()
        .any(|game| game.game == save.game && game.folder == FolderState::Failed);
    if up_to_date && !folder_failed {
        Current::Gone
    } else {
        Current::Unknown
    }
}

fn problem(
    status: Option<&Status>,
    failure: Option<&Failure>,
    backups_failure: Option<&str>,
) -> Option<Problem> {
    if let Some(problem) = failure.and_then(Problem::status) {
        return Some(problem);
    }
    if let Some(gap) = status.and_then(panel::access_gap)
        && let Some(action) = gap.action()
    {
        return Some(Problem {
            title: gap.title(),
            reason: gap.reason().into(),
            action,
        });
    }
    backups_failure.map(|reason| Problem {
        title: "Não deu para ler os backups",
        reason: reason.into(),
        action: PanelAction::Retry,
    })
}

fn left_behind_note(count: u32) -> Option<String> {
    match count {
        0 => None,
        1 => Some(
            "1 backup antigo não pôde ser lido. Se você desinstalar o app, ele será apagado."
                .into(),
        ),
        _ => Some(format!(
            "{count} backups antigos não puderam ser lidos. \
             Se você desinstalar o app, eles serão apagados."
        )),
    }
}

#[component]
pub fn BackupsScreen(
    /// The save whose details opened this screen.
    target: Option<String>,
) -> impl IntoView {
    let app = expect_context::<App>();
    let list = Memo::new(move |_| {
        app.backups.with(|backups| {
            let backups = backups.as_ref()?;
            // Also after a trip to another time zone, which changes the days.
            app.now.track();
            Some(
                app.snapshot
                    .with(|snapshot| groups(backups, snapshot.as_ref(), clock::moment)),
            )
        })
    });
    let problem = Memo::new(move |_| {
        app.status.with(|status| {
            app.failure.with(|failure| {
                app.backups_failure
                    .with(|reason| problem(status.as_ref(), failure.as_ref(), reason.as_deref()))
            })
        })
    });
    let busy = Signal::derive(move || app.busy.get() || app.backups_busy.get());
    let loading = move || list.with(Option::is_none) && problem.with(Option::is_none);
    let is_empty = move || list.with(|list| list.as_ref().is_some_and(Vec::is_empty));
    let has_groups = move || list.with(|list| list.as_ref().is_some_and(|l| !l.is_empty()));
    let target = StoredValue::new(target);

    focus_heading();
    on_cleanup(|| {
        request_animation_frame(|| {
            let opener = document()
                .get_element_by_id(BACKUPS_BUTTON)
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
            match opener {
                // The button is on screen, so it can take focus.
                Some(opener) => {
                    opener.focus().ok();
                }
                None => focus_heading(),
            }
        });
    });
    view! {
        <main class="screen backups" aria-busy=move || loading().to_string()>
            <header class="top-bar">
                <button class="icon-button pressable" aria-label="Voltar" on:click=move |_| app.close()>
                    {draw(Icon::Back)}
                </button>
                <div class="heading">
                    <h1 class="title-large" tabindex="-1">
                        "Backups"
                    </h1>
                    <p class="body-medium">"Deste celular"</p>
                </div>
            </header>
            <div class="scroll">
                <ProblemCard problem busy />
                <Show when=loading>
                    <p class="sr-only" role="status">
                        "Lendo os backups"
                    </p>
                    <div class="kept skeleton" aria-hidden="true">
                        {(0..3)
                            .map(|_| {
                                view! {
                                    <div class="item">
                                        <span class="text">
                                            <b></b>
                                            <b></b>
                                        </span>
                                    </div>
                                }
                            })
                            .collect_view()}
                    </div>
                </Show>
                {move || {
                    [app.not_moved.get(), left_behind_note(app.left_behind.get())]
                        .into_iter()
                        .flatten()
                        .map(|note| {
                            view! {
                                <p class="failure-note body-medium">
                                    {draw(Icon::Error)} <span>{note}</span>
                                </p>
                            }
                        })
                        .collect_view()
                }}
                <Show when=is_empty>
                    <div class="empty">
                        <h2 class="title-medium">"Nenhum backup ainda"</h2>
                        <p class="body-medium">
                            "Quando o Heimdall substituir um save, a versão antiga aparece aqui. Ela fica em Documentos/Heimdall, mesmo se você desinstalar o app."
                        </p>
                    </div>
                </Show>
                <Show when=has_groups>
                    <Shelf list landing=target.with_value(|t| land(app, t.as_deref())) />
                    <p class="closing-note body-medium">
                        "O Heimdall guarda uma cópia antes de substituir um save. Os 10 mais recentes de cada save ficam em Documentos/Heimdall, mesmo se você desinstalar o app."
                    </p>
                </Show>
            </div>
        </main>
    }
}

/// Finds the newest backup of the save whose details opened the screen, and opens its game
/// without changing what the person chose for the next time. Only once: a restore makes a
/// newer copy of the same save, and the focus stays.
fn land(app: App, target: Option<&str>) -> Option<String> {
    let (id, game) = app.backups.with_untracked(|backups| {
        let backup = newest_of(backups.as_ref()?, target?)?;
        Some((backup.id.clone(), backup.save.game))
    })?;
    if app
        .collapsed_backups
        .with_untracked(|games| games.contains(&game))
    {
        app.collapsed_backups.update(|games| {
            games.remove(&game);
        });
    }
    Some(id)
}

/// `landing` is the backup that takes the focus.
#[component]
fn Shelf(list: Memo<Option<Vec<GameGroup>>>, landing: Option<String>) -> impl IntoView {
    let landing = StoredValue::new(landing);
    view! {
        <For
            each=move || list.get().unwrap_or_default()
            key=|group| group.game
            children=move |group| view! { <GameBackups initial=group list landing /> }
        />
    }
}

/// The groups, days and rows below stay in place when a reload changes them, so that the
/// focus stays too.
#[component]
fn GameBackups(
    initial: GameGroup,
    list: Memo<Option<Vec<GameGroup>>>,
    landing: StoredValue<Option<String>>,
) -> impl IntoView {
    let game = initial.game;
    let group = Memo::new(move |before: Option<&GameGroup>| {
        list.with(|list| {
            list.iter()
                .flatten()
                .find(|group| group.game == game)
                .or(before)
                .unwrap_or(&initial)
                .clone()
        })
    });
    let summary = Signal::derive(move || {
        (
            BadgeTone::Quiet,
            text::backups(group.with(GameGroup::count)),
        )
    });
    view! {
        <GameSection list=GameList::Backups game summary>
            <For
                each=move || group.with(|group| group.days.clone())
                key=Day::key
                children=move |day| view! { <DayBackups initial=day group landing /> }
            />
        </GameSection>
    }
}

#[component]
fn DayBackups(
    initial: Day,
    group: Memo<GameGroup>,
    landing: StoredValue<Option<String>>,
) -> impl IntoView {
    let app = expect_context::<App>();
    let key = initial.key();
    let day = Memo::new(move |before: Option<&Day>| {
        group.with(|group| {
            group
                .days
                .iter()
                .find(|day| day.key() == key)
                .or(before)
                .unwrap_or(&initial)
                .clone()
        })
    });
    let title = move || text::day_title(day.with(|d| d.moment), clock::moment(app.now.get()));
    view! {
        <h3 class="group-title label-large">{title}</h3>
        <ul class="kept">
            <For
                each=move || day.with(|day| day.rows.clone())
                key=|row| row.backup.id.clone()
                children=move |row| view! { <BackupRow initial=row day landing /> }
            />
        </ul>
    }
}

#[component]
fn BackupRow(initial: Row, day: Memo<Day>, landing: StoredValue<Option<String>>) -> impl IntoView {
    let app = expect_context::<App>();
    let Row { backup, title } = initial;
    let warning = backup.save.warning;
    let progress = text::backup_progress(&backup.save);
    let time = (backup.created_at > 0).then(|| {
        let created_at = backup.created_at;
        move || {
            app.now.track();
            clock::moment(created_at).time()
        }
    });
    let is_landing = landing.with_value(|id| id.as_ref() == Some(&backup.id));
    let backup = StoredValue::new(backup);
    // The save may have another name after a reload.
    let title = Memo::new(move |before: Option<&String>| {
        day.with(|day| {
            backup.with_value(|backup| {
                let mut rows = day.rows.iter();
                rows.find(|row| row.backup.id == backup.id)
                    .map(|row| &row.title)
                    .or(before)
                    .unwrap_or(&title)
                    .clone()
            })
        })
    });
    let button = NodeRef::<html::Button>::new();
    if is_landing {
        Effect::new(move || {
            let Some(button) = button.get() else { return };
            // One frame after the closing sheet and the new screen settle their own focus.
            request_animation_frame(move || {
                request_animation_frame(move || {
                    // Focus also scrolls; it fails only if the screen is already gone.
                    button.focus().ok();
                });
            });
        });
    }
    let ask = move |_| {
        let now = clock::moment(app.now.get_untracked());
        let up_to_date = app.failure.with_untracked(Option::is_none);
        app.ask_restore(backup.with_value(|b| {
            let current = app
                .snapshot
                .with_untracked(|s| current(&b.save, s.as_ref(), up_to_date));
            Request {
                errand: Errand::Restore(b.id.clone()),
                save_name: title.get_untracked(),
                game: b.save.game,
                question: Some(text::restore_question(
                    b,
                    clock::moment(b.created_at),
                    now,
                    current,
                )),
            }
        }));
    };
    view! {
        <li>
            <button
                class="item pressable"
                class:landing=is_landing
                aria-haspopup="dialog"
                node_ref=button
                on:click=ask
            >
                <span class="text">
                    <span class="body-large name">{title}</span>
                    <span class="support body-medium tabular">
                        {time.map(|time| view! { <span>{time}</span> })} <span>{progress}</span>
                    </span>
                    {warning.map(warning_badge)}
                </span>
                <span class="row-action label-large">{draw(Icon::Restore)} "Restaurar"</span>
            </button>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use heimdall_types::{Access, Game, GameSaves, SaveKind};

    use super::*;

    fn save(id: &str, name: &str) -> Save {
        Save {
            id: id.into(),
            game: Game::Terraria,
            kind: if id.starts_with('w') {
                SaveKind::World
            } else {
                SaveKind::Character
            },
            name: name.into(),
            saved_at: 1,
            size: 1,
            details: None,
            warning: None,
        }
    }

    fn snapshot(folder: FolderState, saves: Vec<Save>) -> Snapshot {
        Snapshot {
            taken_at: 1,
            games: vec![GameSaves {
                game: Game::Terraria,
                folder,
                interrupted: false,
                interrupted_saves: Vec::new(),
                saves,
            }],
        }
    }

    #[test]
    fn a_save_counts_as_gone_only_after_a_good_read() {
        let missing = save("c1", "Ana");
        let read = snapshot(FolderState::Read, vec![]);
        let failed = snapshot(FolderState::Failed, vec![]);
        let present = snapshot(FolderState::Read, vec![missing.clone()]);
        assert_eq!(current(&missing, Some(&read), true), Current::Gone);
        assert_eq!(current(&missing, Some(&read), false), Current::Unknown);
        assert_eq!(current(&missing, Some(&failed), true), Current::Unknown);
        assert_eq!(current(&missing, None, true), Current::Unknown);
        assert_eq!(current(&missing, Some(&present), false), Current::Present);
    }

    #[test]
    fn a_silent_phone_explains_more_than_the_failed_read() {
        let status = |connected| Status {
            access: Access {
                paired: true,
                connected,
            },
            developer_options: true,
            wireless_debugging: Some(true),
            on_wifi: true,
            ..Status::default()
        };
        let action = |status, reason| problem(Some(&status), None, reason).map(|p| p.action);
        assert_eq!(
            action(status(false), Some("x")),
            Some(PanelAction::PairThisPhone)
        );
        assert_eq!(action(status(true), Some("x")), Some(PanelAction::Retry));
        assert_eq!(action(status(true), None), None);
    }
}
