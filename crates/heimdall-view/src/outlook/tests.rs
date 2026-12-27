use heimdall_types::{Difficulty, Peer, Warning};

use super::*;

const HERE: u64 = 2_000;
const THERE: u64 = 1_000;

fn save(id: &str, saved_at: u64) -> Save {
    Save {
        id: id.into(),
        game: Game::Terraria,
        kind: if id.starts_with('w') {
            SaveKind::World
        } else {
            SaveKind::Character
        },
        name: id.to_uppercase(),
        saved_at,
        size: 100,
        details: Some(Details::Character {
            difficulty: Some(Difficulty::Classic),
            played_ms: 1,
        }),
        warning: None,
    }
}

fn compared(id: &str, verdict: Verdict) -> Comparison {
    Comparison {
        save_id: id.into(),
        here: Some(save(id, HERE)),
        there: Some(save(id, THERE)),
        verdict,
    }
}

fn plan(comparisons: Vec<Comparison>) -> Plan {
    Plan {
        id: "plan".into(),
        peer: Peer {
            id: "p".into(),
            name: "Moto".into(),
        },
        comparisons,
        unread_there: vec![],
    }
}

fn outlook(phase: Phase) -> Outlook {
    Outlook {
        peer: "Moto".into(),
        phase,
        ..Outlook::default()
    }
}

fn planned(comparisons: Vec<Comparison>) -> Outlook {
    outlook(Phase::Planned(plan(comparisons)))
}

fn finished(comparisons: Vec<Comparison>, copied: Vec<Copied>) -> Outlook {
    let queue = planned(comparisons.clone()).queue();
    outlook(Phase::Finished {
        plan: plan(comparisons),
        queue,
        report: Report {
            copied,
            others_same: false,
            open_here: None,
        },
    })
}

fn result(id: &str, failure: Option<&str>) -> Copied {
    Copied {
        save_id: id.into(),
        direction: Direction::Send,
        failure: failure.map(str::to_owned),
        replaced: None,
    }
}

fn panel(outlook: &Outlook) -> Panel {
    outlook.panel(Panel::new(Tone::Neutral, "base", "base"), true, true)
}

fn every_verdict() -> Vec<Verdict> {
    let mut verdicts = vec![Verdict::Same];
    verdicts.extend([Direction::Send, Direction::Receive].map(Verdict::Go));
    verdicts.extend(
        [
            Conflict::BothChanged,
            Conflict::NeverSynced,
            Conflict::Unrecognized,
            Conflict::WentBack,
            Conflict::NoProgress,
            Conflict::DeletedHere,
            Conflict::DeletedThere,
        ]
        .map(Verdict::Ask),
    );
    verdicts.extend(
        [
            Obstacle::UnreadableHere,
            Obstacle::UnreadableThere,
            Obstacle::NoFolderHere,
            Obstacle::NoFolderThere,
            Obstacle::OutdatedThere,
        ]
        .map(Verdict::Blocked),
    );
    verdicts
}

#[test]
fn every_verdict_has_its_own_words() {
    let mut badges = Vec::new();
    let mut leads = Vec::new();
    for verdict in every_verdict() {
        let outlook = planned(vec![compared("a", verdict)]);
        badges.push(outlook.badge("a").unwrap().text);
        leads.push(outlook.story("a").unwrap().lead);
    }
    // The conflicts of version ask the same thing in the list.
    badges.dedup();
    assert_eq!(badges.len(), 11);
    leads.sort();
    leads.dedup();
    assert_eq!(leads.len(), 15);
}

#[test]
fn the_panel_counts_each_direction() {
    let go = |id, direction| compared(id, Verdict::Go(direction));
    let both = panel(&planned(vec![
        go("a", Direction::Send),
        go("b", Direction::Send),
        go("c", Direction::Receive),
        compared("d", Verdict::Same),
    ]));
    assert_eq!(both.title, "3 saves para sincronizar");
    assert_eq!(both.support.as_deref(), Some("Enviar 2, receber 1."));
    assert_eq!(both.primary, Some(PanelAction::Sync));
    let one = panel(&planned(vec![go("a", Direction::Receive)]));
    assert_eq!(one.title, "1 save para receber");
}

#[test]
fn a_question_comes_first_and_the_others_can_go_without_it() {
    let outlook = planned(vec![
        compared("a", Verdict::Go(Direction::Send)),
        compared("b", Verdict::Ask(Conflict::BothChanged)),
    ]);
    let panel = panel(&outlook);
    assert_eq!(panel.title, "Qual B vale?");
    assert_eq!(panel.primary, Some(PanelAction::CompareVersions));
    assert_eq!(panel.secondary, Some(PanelAction::SyncOthers(1)));
    assert_eq!(outlook.queue(), [("a".to_owned(), Direction::Send)]);
}

#[test]
fn a_decision_moves_the_save_or_leaves_it() {
    let mut outlook = planned(vec![compared("a", Verdict::Ask(Conflict::NeverSynced))]);
    assert!(outlook.queue().is_empty());
    outlook
        .decisions
        .insert("a".into(), Decision::Copy(Direction::Receive));
    assert_eq!(outlook.queue(), [("a".to_owned(), Direction::Receive)]);
    assert_eq!(outlook.badge("a").unwrap().text, "Receber");
    outlook.decisions.insert("a".into(), Decision::Leave);
    assert!(outlook.queue().is_empty() && outlook.questions().is_empty());
    assert_eq!(panel(&outlook).title, "Nada para copiar agora");
}

#[test]
fn a_repeated_name_carries_the_kind() {
    let mut world = compared("w", Verdict::Same);
    world.here.as_mut().unwrap().name = "A".into();
    let outlook = planned(vec![
        compared("a", Verdict::Ask(Conflict::BothChanged)),
        world,
    ]);
    assert_eq!(panel(&outlook).title, "Qual personagem A vale?");
}

#[test]
fn equal_is_only_said_when_every_folder_was_read() {
    let outlook = planned(vec![compared("a", Verdict::Same)]);
    assert_eq!(panel(&outlook).title, "Tudo igual nos dois");
    let base = Panel::new(Tone::Attention, "base", "base");
    assert_eq!(outlook.panel(base, true, false).title, "base");
}

#[test]
fn equal_is_not_said_when_the_other_phone_could_not_read_a_folder() {
    let mut outlook = planned(vec![compared("a", Verdict::Same)]);
    let Phase::Planned(plan) = &mut outlook.phase else {
        panic!("not planned")
    };
    plan.unread_there = vec![Game::Terraria];
    assert_eq!(panel(&outlook).title, "Não deu para ver tudo no Moto");
}

#[test]
fn a_blocked_save_is_never_called_equal() {
    let outlook = planned(vec![
        compared("a", Verdict::Same),
        compared("b", Verdict::Blocked(Obstacle::UnreadableThere)),
    ]);
    assert_eq!(panel(&outlook).title, "Nada para copiar agora");
    let go = compared("c", Verdict::Go(Direction::Send));
    let blocked = compared("b", Verdict::Blocked(Obstacle::NoFolderThere));
    let done = finished(vec![go, blocked], vec![result("c", None)]);
    assert_eq!(panel(&done).title, "1 save sincronizado");
    assert_eq!(
        panel(&done).support.as_deref(),
        Some("As versões antigas estão nos backups. 1 save fica de fora.")
    );
}

#[test]
fn a_failure_keeps_its_reason_and_counts_the_rest() {
    let go = |id| compared(id, Verdict::Go(Direction::Send));
    let outlook = finished(
        vec![go("a"), go("b"), go("c")],
        vec![
            result("a", None),
            result("b", Some("Motivo.")),
            result("c", None),
        ],
    );
    let panel = panel(&outlook);
    assert_eq!(panel.tone, Tone::Failure);
    assert_eq!(panel.title, "Problema ao copiar B");
    assert_eq!(
        panel.support.as_deref(),
        Some("Motivo. Os outros 2 chegaram.")
    );
    assert_eq!(outlook.badge("a").unwrap().text, "Enviado");
    assert_eq!(outlook.badge("b").unwrap().text, "Com problema");
    assert!(!outlook.all_arrived());
}

#[test]
fn a_copy_that_came_out_different_can_be_undone() {
    let mut copied = result("a", Some("Motivo."));
    copied.replaced = Some("backup".into());
    let go = compared("a", Verdict::Go(Direction::Receive));
    let story = finished(vec![go], vec![copied]).story("a").unwrap();
    assert_eq!(story.failure.as_deref(), Some("Motivo."));
    assert_eq!(story.undo.as_deref(), Some("backup"));
}

#[test]
fn a_save_missing_from_the_report_is_not_called_copied() {
    let go = |id| compared(id, Verdict::Go(Direction::Send));
    let outlook = finished(vec![go("a"), go("b")], vec![result("a", None)]);
    assert_eq!(panel(&outlook).title, "Falta o resultado de 1 save");
    assert_eq!(outlook.badge("b").unwrap().text, "Sem resultado");
    assert!(!outlook.all_arrived());
}

#[test]
fn after_a_sync_equal_depends_on_what_the_phones_said_then() {
    let mut outlook = finished(
        vec![
            compared("a", Verdict::Go(Direction::Send)),
            compared("b", Verdict::Same),
        ],
        vec![result("a", None)],
    );
    assert_eq!(panel(&outlook).title, "1 save sincronizado");
    let Phase::Finished { report, .. } = &mut outlook.phase else {
        panic!("not finished")
    };
    report.others_same = true;
    assert_eq!(panel(&outlook).title, "Tudo igual nos dois");
}

#[test]
fn a_sync_that_did_not_begin_leaves_no_doubt() {
    let comparisons = vec![compared("a", Verdict::Go(Direction::Receive))];
    let outlook = outlook(Phase::Stopped {
        queue: planned(comparisons.clone()).queue(),
        plan: plan(comparisons),
        reason: Some("Motivo.".into()),
    });
    let support = panel(&outlook).support.unwrap();
    assert_eq!(support, "Motivo. Nenhum save foi copiado.");
    assert_eq!(outlook.badge("a").unwrap().text, "Receber");
}

#[test]
fn without_an_answer_nothing_is_promised() {
    let comparisons = vec![compared("a", Verdict::Go(Direction::Receive))];
    let outlook = outlook(Phase::Stopped {
        queue: planned(comparisons.clone()).queue(),
        plan: plan(comparisons),
        reason: None,
    });
    let panel = panel(&outlook);
    assert!(panel.support.unwrap().starts_with("Não dá para saber"));
    assert_eq!(panel.primary, Some(PanelAction::Verify));
    assert!(
        outlook
            .story("a")
            .unwrap()
            .lead
            .starts_with("Não dá para saber")
    );
}

#[test]
fn progress_follows_the_queue() {
    let go = |id| compared(id, Verdict::Go(Direction::Send));
    let comparisons = vec![go("a"), go("b")];
    let mut outlook = outlook(Phase::Syncing {
        queue: planned(comparisons.clone()).queue(),
        plan: plan(comparisons),
    });
    let step = |id: &str, done| CopyStep {
        save_id: id.into(),
        name: id.into(),
        direction: Direction::Send,
        done,
        total: 100,
    };
    outlook.copying.advance(step("a", 100));
    outlook.copying.advance(step("b", 50));
    let progress = panel(&outlook).progress.unwrap();
    assert_eq!(progress.position.as_deref(), Some("2 de 2"));
    assert!((progress.fraction - 0.75).abs() < 1e-9);
    // The turn is over, but only the report says how it ended.
    assert_eq!(outlook.badge("a").unwrap().text, "Conferindo");
    assert_eq!(outlook.badge("b").unwrap().text, "Enviando");
}

#[test]
fn a_size_of_zero_does_not_break_the_progress() {
    let mut outlook = outlook(Phase::Serving);
    outlook.copying.advance(CopyStep {
        save_id: "a".into(),
        name: "A".into(),
        direction: Direction::Receive,
        done: 0,
        total: 0,
    });
    let panel = panel(&outlook);
    assert_eq!(panel.title, "Recebendo A");
    assert!(panel.progress.unwrap().fraction.abs() < 1e-9);
}

#[test]
fn a_phone_that_cannot_read_its_saves_says_so_first() {
    let base = Panel::new(Tone::Attention, "base", "base");
    let outlook = planned(vec![compared("a", Verdict::Go(Direction::Send))]);
    assert_eq!(outlook.panel(base.clone(), false, true).title, "base");
    // Except during a copy, which is what matters most.
    let serving = super::Outlook {
        phase: Phase::Serving,
        ..outlook
    };
    assert_eq!(serving.panel(base, false, true).tone, Tone::Action);
}

#[test]
fn a_phone_that_answered_is_not_called_silent() {
    let title = |reached| {
        panel(&outlook(Phase::NotCompared {
            reason: "Motivo.".into(),
            reached,
        }))
        .title
    };
    assert_eq!(title(false), "Sem ligação com o Moto");
    assert_eq!(title(true), "Não deu para comparar os saves");
}

#[test]
fn a_long_reason_leaves_the_rest_for_the_help() {
    assert_eq!(at_a_glance("Um. Dois."), ("Um. Dois.", false));
    assert_eq!(at_a_glance("Um. Dois. Três."), ("Um. Dois.", true));
}

#[test]
fn newest_needs_two_known_dates() {
    let mut comparison = compared("a", Verdict::Same);
    assert_eq!(newest(&comparison), Some(Direction::Send));
    comparison.there.as_mut().unwrap().saved_at = 0;
    assert_eq!(newest(&comparison), None);
}

#[test]
fn a_collapsed_game_lists_what_is_pending() {
    let outlook = planned(vec![
        compared("a", Verdict::Go(Direction::Send)),
        compared("b", Verdict::Ask(Conflict::BothChanged)),
    ]);
    assert_eq!(
        outlook.summary(&[save("a", 1), save("b", 1)]),
        Some((BadgeTone::Question, "1 para escolher, 1 para enviar".into()))
    );
    assert_eq!(outlook.summary(&[save("unknown", 1)]), None);
}

#[test]
fn saves_only_on_the_other_phone_join_the_list() {
    let mut only_there = compared("w", Verdict::Go(Direction::Receive));
    only_there.here = None;
    let outlook = planned(vec![only_there, compared("a", Verdict::Same)]);
    let ids: Vec<_> = outlook
        .only_there(Game::Terraria)
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, ["w"]);
    assert_eq!(
        outlook.story("w").unwrap().lead,
        "Este celular ainda não tem este save. Nada será substituído aqui."
    );
}

fn world(id: &str, seed: &str, times_saved: u32) -> Save {
    Save {
        details: Some(Details::World {
            seed: seed.into(),
            width: 1,
            height: 1,
            mode: None,
            times_saved,
        }),
        ..save(id, HERE)
    }
}

#[test]
fn less_progress_is_told_as_the_save_measures_it() {
    let ask = |here, there| {
        planned(vec![Comparison {
            here: Some(here),
            there: Some(there),
            ..compared("x", Verdict::Ask(Conflict::WentBack))
        }])
    };
    for (outlook, told, guesses) in [
        (
            ask(save("x", HERE), save("x", THERE)),
            "A versão que mudou tem menos tempo jogado.",
            true,
        ),
        (
            ask(world("w", "1", 3), world("w", "1", 9)),
            "A versão que mudou foi salva menos vezes.",
            true,
        ),
        (
            ask(world("w", "1", 12), world("w", "2", 9)),
            "As duas versões são mundos diferentes.",
            false,
        ),
    ] {
        let panel = panel(&outlook);
        assert_eq!(panel.support.as_deref(), Some(told));
        assert_eq!(panel.primary, Some(PanelAction::CompareVersions));
        assert_eq!(outlook.badge("x").unwrap().text, "Escolher versão");
        let story = outlook.story("x").unwrap();
        assert_eq!(story.body, Body::Choice);
        assert!(story.lead.starts_with(told), "{}", story.lead);
        assert_eq!(story.lead.contains("Pode ser"), guesses);
        assert!(!outlook.can_copy_unattended());
    }
}

#[test]
fn only_a_plan_with_nothing_to_look_at_is_copied_unattended() {
    let go = |id| compared(id, Verdict::Go(Direction::Send));
    let same = || compared("s", Verdict::Same);
    assert!(planned(vec![go("a"), same()]).can_copy_unattended());
    assert!(!planned(vec![]).can_copy_unattended());
    assert!(!planned(vec![same()]).can_copy_unattended());
    for verdict in every_verdict() {
        let alone = matches!(verdict, Verdict::Same | Verdict::Go(_));
        let outlook = planned(vec![go("a"), compared("b", verdict)]);
        assert_eq!(outlook.can_copy_unattended(), alone, "{verdict:?}");
    }
    let mut damaged = go("a");
    damaged.there.as_mut().unwrap().warning = Some(Warning::UnknownFormat);
    assert!(!planned(vec![damaged]).can_copy_unattended());
    let mut unread = plan(vec![go("a")]);
    unread.unread_there = vec![Game::Stardew];
    assert!(!outlook(Phase::Planned(unread)).can_copy_unattended());
    let over = finished(vec![go("a")], vec![result("a", None)]);
    assert!(!over.can_copy_unattended());
}

#[test]
fn reasons_that_differ_send_the_person_to_the_list() {
    let go = |id| compared(id, Verdict::Go(Direction::Send));
    let outlook = finished(
        vec![go("a"), go("b"), go("c")],
        vec![
            result("a", Some("Um.")),
            result("b", Some("Dois.")),
            result("c", None),
        ],
    );
    let panel = panel(&outlook);
    assert_eq!(panel.support.as_deref(), Some("O outro chegou."));
    assert_eq!(panel.list_note.as_deref(), Some(SEE_EACH_REASON));
}

#[test]
fn the_other_phone_copying_first_takes_no_turn_from_the_queue() {
    let go = |id| compared(id, Verdict::Go(Direction::Send));
    let comparisons = vec![go("a"), go("b"), compared("c", Verdict::Same)];
    let mut outlook = outlook(Phase::Syncing {
        queue: planned(comparisons.clone()).queue(),
        plan: plan(comparisons.clone()),
    });
    let step = |id: &str| CopyStep {
        save_id: id.into(),
        name: id.into(),
        direction: Direction::Receive,
        done: 50,
        total: 100,
    };
    outlook.copying.serve(step("c"));
    let theirs = panel(&outlook);
    assert_eq!(theirs.title, "Recebendo C");
    assert_eq!(theirs.progress.unwrap().position, None);
    assert_eq!(outlook.badge("c").unwrap().text, "Recebendo");
    assert_eq!(outlook.badge("a").unwrap().text, "Na fila");
    outlook.copying.advance(step("a"));
    let ours = panel(&outlook).progress.unwrap();
    assert_eq!(ours.position.as_deref(), Some("1 de 2"));
    assert!(outlook.copying.passed.is_empty());

    outlook.phase = Phase::Stopped {
        plan: plan(comparisons),
        queue: vec![],
        reason: Some("Motivo.".into()),
    };
    assert_eq!(panel(&outlook).support.as_deref(), Some("Motivo."));
}

#[test]
fn a_bad_or_unknown_result_waits_for_the_person() {
    let go = |id| compared(id, Verdict::Go(Direction::Send));
    let both = || vec![go("a"), go("b")];
    let good = finished(both(), vec![result("a", None), result("b", None)]);
    assert!(!good.is_unresolved());
    let missing = finished(both(), vec![result("a", None)]);
    let failed = finished(
        both(),
        vec![result("a", None), result("b", Some("Motivo."))],
    );
    assert!(missing.is_unresolved() && failed.is_unresolved());
    for reason in [None, Some("Motivo.".to_owned())] {
        let stopped = Phase::Stopped {
            plan: plan(both()),
            queue: vec![],
            reason,
        };
        assert!(outlook(stopped).is_unresolved());
    }
    assert!(!planned(both()).is_unresolved());
}

#[test]
fn a_version_in_doubt_is_not_called_the_newest() {
    let comparison = compared("a", Verdict::Ask(Conflict::WentBack));
    assert_eq!(newest(&comparison), None);
}

#[test]
fn a_game_open_here_offers_to_close_it() {
    let mut outlook = finished(
        vec![compared("a", Verdict::Go(Direction::Send))],
        vec![result("a", Some("Motivo."))],
    );
    // Open on the other phone, or any other failure: nothing here to close.
    assert_eq!(panel(&outlook).primary, Some(PanelAction::Retry));
    let Phase::Finished { report, .. } = &mut outlook.phase else {
        panic!("not finished");
    };
    report.open_here = Some(Game::Terraria);
    let panel = panel(&outlook);
    let close = PanelAction::CloseGame(Game::Terraria);
    assert_eq!(panel.primary, Some(close));
    assert_eq!(panel.secondary, Some(PanelAction::Retry));
    assert!(!close.works_outside());
}
