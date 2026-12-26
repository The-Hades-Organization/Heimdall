//! Backups screen: the copies kept on this phone, grouped by save.

use heimdall_types::{Backup, FolderState, Save, Snapshot, Status};
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::app::{App, focus_heading};
use crate::clock;
use crate::home::BACKUPS_BUTTON;
use crate::icons::{Icon, draw};
use crate::panel::{self, Failure, PanelAction};
use crate::problem::{Problem, ProblemCard, warning_badge};
use crate::restore::{Errand, Request};
use crate::text::{self, Current};

#[derive(Clone, Debug, PartialEq)]
struct Group {
    save_id: String,
    title: String,
    backups: Vec<Backup>,
}

pub fn find_save<'a>(snapshot: &'a Snapshot, id: &str) -> Option<&'a Save> {
    snapshot
        .games
        .iter()
        .flat_map(|game| &game.saves)
        .find(|save| save.id == id)
}

/// In the order of the main list; saves no longer on the phone come last.
fn groups(backups: &[Backup], snapshot: Option<&Snapshot>) -> Vec<Group> {
    let on_phone: Vec<&Save> = snapshot
        .iter()
        .flat_map(|snapshot| &snapshot.games)
        .flat_map(|game| &game.saves)
        .collect();
    let mut groups: Vec<(usize, &Save, Vec<Backup>)> = Vec::new();
    for backup in backups {
        let id = &backup.save.id;
        if let Some((.., kept)) = groups.iter_mut().find(|(_, save, _)| save.id == *id) {
            kept.push(backup.clone());
            continue;
        }
        let position = on_phone.iter().position(|save| save.id == *id);
        let save = position.map_or(&backup.save, |i| on_phone[i]);
        let position = position.unwrap_or(on_phone.len());
        groups.push((position, save, vec![backup.clone()]));
    }
    groups.sort_by_key(|(position, ..)| *position);
    let repeated = |save: &Save| {
        groups
            .iter()
            .filter(|(_, s, _)| s.name == save.name)
            .count()
            > 1
    };
    groups
        .iter()
        .map(|(_, save, backups)| Group {
            save_id: save.id.clone(),
            title: if repeated(save) {
                format!("{}, {}", save.name, text::kind_label(save.kind))
            } else {
                save.name.clone()
            },
            backups: backups.clone(),
        })
        .collect()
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
            Some(
                app.snapshot
                    .with(|snapshot| groups(backups, snapshot.as_ref())),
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
                    <For
                        each=move || list.get().unwrap_or_default()
                        key=|group| group.save_id.clone()
                        children=move |group| {
                            let is_target = target.with_value(|t| t.as_ref() == Some(&group.save_id));
                            view! { <SaveBackups initial=group list is_target /> }
                        }
                    />
                    <p class="closing-note body-medium">
                        "O Heimdall guarda uma cópia antes de substituir um save. Os 10 mais recentes de cada save ficam em Documentos/Heimdall, mesmo se você desinstalar o app."
                    </p>
                </Show>
            </div>
        </main>
    }
}

#[component]
fn SaveBackups(initial: Group, list: Memo<Option<Vec<Group>>>, is_target: bool) -> impl IntoView {
    let id = StoredValue::new(initial.save_id.clone());
    // The group stays in place when a reload changes it, so its rows keep focus.
    let group = Memo::new(move |before: Option<&Group>| {
        list.with(|list| {
            list.iter()
                .flatten()
                .find(|g| id.with_value(|id| *id == g.save_id))
                .or(before)
                .unwrap_or(&initial)
                .clone()
        })
    });
    let heading = NodeRef::<html::H2>::new();
    if is_target {
        Effect::new(move || {
            let Some(heading) = heading.get() else { return };
            // One frame after the closing sheet and the new screen settle their own focus.
            request_animation_frame(move || {
                request_animation_frame(move || {
                    heading.scroll_into_view();
                    // Focus fails only if the screen is already gone.
                    heading.focus().ok();
                });
            });
        });
    }
    view! {
        <section>
            <h2 class="group-title label-large" tabindex="-1" node_ref=heading>
                {move || group.with(|g| g.title.clone())}
            </h2>
            <ul class="kept">
                <For
                    each=move || group.with(|g| g.backups.clone())
                    key=|backup| backup.id.clone()
                    children=move |backup| view! { <BackupRow backup group /> }
                />
            </ul>
        </section>
    }
}

#[component]
fn BackupRow(backup: Backup, group: Memo<Group>) -> impl IntoView {
    let app = expect_context::<App>();
    let warning = backup.save.warning;
    let backup = StoredValue::new(backup);
    let row = Memo::new(move |_| {
        let now = clock::moment(app.now.get());
        backup.with_value(|b| text::backup_row(b, clock::moment(b.created_at), now))
    });
    let ask = move |_| {
        let now = clock::moment(app.now.get_untracked());
        let up_to_date = app.failure.with_untracked(Option::is_none);
        app.ask_restore(backup.with_value(|b| {
            let current = app
                .snapshot
                .with_untracked(|s| current(&b.save, s.as_ref(), up_to_date));
            Request {
                errand: Errand::Restore(b.id.clone()),
                save_name: group.with_untracked(|g| g.title.clone()),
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
            <button class="item pressable" aria-haspopup="dialog" on:click=ask>
                <span class="text">
                    <span class="body-large name">{move || row.with(|r| r.0.clone())}</span>
                    <span class="support body-medium tabular">{move || row.with(|r| r.1.clone())}</span>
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

    fn backup(id: &str, save: Save) -> Backup {
        Backup {
            id: id.into(),
            created_at: 1,
            save,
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
    fn groups_follow_the_main_list_and_gone_saves_come_last() {
        let snapshot = snapshot(
            FolderState::Read,
            vec![save("c1", "Ana"), save("c2", "Bia")],
        );
        let backups = [
            backup("1", save("gone", "Caio")),
            backup("2", save("c2", "Bia")),
            backup("3", save("c1", "Ana")),
            backup("4", save("c2", "Bia")),
        ];
        let order: Vec<_> = groups(&backups, Some(&snapshot))
            .into_iter()
            .map(|g| (g.title, g.backups.into_iter().map(|b| b.id).collect()))
            .collect();
        let expected: Vec<(String, Vec<String>)> = vec![
            ("Ana".into(), vec!["3".into()]),
            ("Bia".into(), vec!["2".into(), "4".into()]),
            ("Caio".into(), vec!["1".into()]),
        ];
        assert_eq!(order, expected);
    }

    #[test]
    fn the_current_name_wins_and_a_repeated_one_carries_the_kind() {
        let snapshot = snapshot(FolderState::Read, vec![save("c1", "Ana")]);
        let backups = [
            backup("1", save("c1", "Old name")),
            backup("2", save("w1", "Ana")),
        ];
        let titles: Vec<_> = groups(&backups, Some(&snapshot))
            .into_iter()
            .map(|g| g.title)
            .collect();
        assert_eq!(titles, ["Ana, personagem", "Ana, mundo"]);
        assert!(groups(&[], None).is_empty());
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
