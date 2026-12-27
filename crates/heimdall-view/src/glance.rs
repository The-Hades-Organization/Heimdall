//! The panel in the shape that the tile, the widget and the notifications show.

use heimdall_types::{Glance, GlanceTone};

use crate::panel::{Panel, PanelAction, Shape, Tone};

/// `None` while the panel only says that something is under way: the last sentence that
/// decided something is worth more. `seen_at` is when the panel was true.
pub fn of_panel(panel: &Panel, seen_at: u64) -> Option<Glance> {
    if panel.progress.is_some() || panel.shape == Some(Shape::Working) {
        return None;
    }
    Some(Glance {
        tone: match panel.tone {
            Tone::Neutral => GlanceTone::Quiet,
            Tone::Attention => GlanceTone::Attention,
            Tone::Action => GlanceTone::Action,
            Tone::Failure => GlanceTone::Failure,
        },
        title: panel.title.clone(),
        support: panel.support.clone(),
        action: panel
            .primary
            .filter(|action| action.works_outside())
            .map(PanelAction::label),
        short: panel.short.clone(),
        is_question: panel.is_question(),
        seen_at,
        ..Glance::default()
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use heimdall_types::{
        Access, Comparison, Conflict, Copied, Direction, FolderState, Game, GameSaves, Peer, Plan,
        Report, Save, SaveKind, Snapshot, Status, Verdict,
    };

    use super::*;
    use crate::outlook::{Outlook, Phase};
    use crate::panel::{self, Failure, Progress};

    /// What fits under the name of the app in a tile.
    const TILE_WIDTH: usize = 18;

    fn save(id: &str) -> Save {
        Save {
            id: id.into(),
            game: Game::Stardew,
            kind: SaveKind::Farm,
            name: "Cambucá".into(),
            saved_at: 1,
            size: 1,
            details: None,
            warning: None,
        }
    }

    fn compared(id: &str, verdict: Verdict) -> Comparison {
        Comparison {
            save_id: id.into(),
            here: Some(save(id)),
            there: Some(save(id)),
            verdict,
        }
    }

    fn plan(verdicts: &[Verdict]) -> Plan {
        let comparisons = verdicts.iter().enumerate();
        Plan {
            id: "plan".into(),
            peer: Peer {
                id: "p".into(),
                name: "Moto".into(),
            },
            comparisons: comparisons
                .map(|(i, verdict)| compared(&i.to_string(), *verdict))
                .collect(),
            unread_there: vec![],
        }
    }

    /// Paired, but it did not answer.
    fn silent(on_wifi: bool, wireless_debugging: Option<bool>) -> Status {
        Status {
            access: Access {
                paired: true,
                connected: false,
            },
            developer_options: true,
            wireless_debugging,
            on_wifi,
            ..Status::default()
        }
    }

    fn outlook_panel(phase: Phase) -> Panel {
        let outlook = Outlook {
            peer: "Moto".into(),
            phase,
            decisions: BTreeMap::new(),
            ..Outlook::default()
        };
        outlook.panel(Panel::new(Tone::Neutral, "base", "base"), true, true)
    }

    fn planned(verdicts: &[Verdict]) -> Panel {
        outlook_panel(Phase::Planned(plan(verdicts)))
    }

    #[test]
    fn it_says_the_same_as_the_panel() {
        let send = Verdict::Go(Direction::Send);
        let glance = of_panel(&planned(&[send, send, send]), 7).unwrap();
        assert_eq!(
            glance,
            Glance {
                tone: GlanceTone::Action,
                title: "3 saves para enviar".into(),
                support: None,
                action: Some("Sincronizar".into()),
                short: "3 para enviar".into(),
                is_question: false,
                seen_at: 7,
                ..Glance::default()
            }
        );
        let both = planned(&[send, Verdict::Go(Direction::Receive)]);
        assert_eq!(of_panel(&both, 7).unwrap().short, "2 para copiar");
    }

    #[test]
    fn every_conflict_is_a_question() {
        for (conflict, short) in [
            (Conflict::BothChanged, "Escolher versão"),
            (Conflict::NeverSynced, "Escolher versão"),
            (Conflict::Unrecognized, "Escolher versão"),
            (Conflict::WentBack, "Escolher versão"),
            (Conflict::NoProgress, "Escolher versão"),
            (Conflict::DeletedHere, "Receber de novo?"),
            (Conflict::DeletedThere, "Enviar de novo?"),
        ] {
            let glance = of_panel(&planned(&[Verdict::Ask(conflict)]), 1).unwrap();
            assert!(glance.is_question);
            assert_eq!(glance.tone, GlanceTone::Attention);
            assert_eq!(glance.short, short);
        }
        assert!(!of_panel(&planned(&[Verdict::Same]), 1).unwrap().is_question);
    }

    #[test]
    fn work_under_way_is_not_a_sentence() {
        assert_eq!(of_panel(&outlook_panel(Phase::Searching), 1), None);
        assert_eq!(of_panel(&outlook_panel(Phase::Serving), 1), None);
        assert_eq!(of_panel(&panel::panel(None, None, None), 1), None);
        let copying = Panel {
            progress: Some(Progress {
                fraction: 0.0,
                position: None,
                spoken: String::new(),
            }),
            ..Panel::new(Tone::Action, "a", "a")
        };
        assert_eq!(of_panel(&copying, 1), None);
    }

    #[test]
    fn notes_about_the_list_stay_in_the_app() {
        let snapshot = Snapshot::default();
        let panel = panel::panel(Some(&Status::default()), Some(&snapshot), None);
        assert!(panel.list_note.is_some());
        assert_eq!(of_panel(&panel, 1).unwrap().support, panel.support);
    }

    #[test]
    fn only_what_a_shortcut_does_gets_a_button() {
        let off = panel::panel(Some(&silent(true, Some(false))), None, None);
        assert_eq!(off.primary, Some(PanelAction::OpenDebugging));
        assert_eq!(of_panel(&off, 1).unwrap().action, None);
        let away = panel::panel(Some(&silent(false, Some(false))), None, None);
        assert_eq!(
            of_panel(&away, 1).unwrap().action.as_deref(),
            Some("Tentar de novo")
        );
        let alone = Panel::new(Tone::Neutral, "a", "a").with_actions(PanelAction::Pair, None);
        assert_eq!(of_panel(&alone, 1).unwrap().action, None);
        let same = of_panel(&planned(&[Verdict::Same]), 1).unwrap();
        assert_eq!(same.action.as_deref(), Some("Verificar de novo"));
    }

    #[test]
    fn the_short_text_fits_in_a_tile() {
        let status = Status {
            access: Access {
                paired: true,
                connected: true,
            },
            ..Status::default()
        };
        let snapshot = |folder, saves: usize| Snapshot {
            taken_at: 1,
            games: vec![GameSaves {
                game: Game::Stardew,
                folder,
                interrupted: false,
                interrupted_saves: Vec::new(),
                saves: vec![save("a"); saves],
                untouched: vec![],
            }],
        };
        let own = |snapshot: &Snapshot, failure: Option<&Failure>| {
            panel::panel(Some(&status), Some(snapshot), failure)
        };
        let send = Verdict::Go(Direction::Send);
        let ended = |failure: Option<&str>, others_same, results| {
            let plan = plan(&[send; 12]);
            let copied = plan.comparisons.iter().take(results).map(|c| Copied {
                save_id: c.save_id.clone(),
                direction: Direction::Send,
                failure: failure.map(str::to_owned),
                replaced: None,
            });
            outlook_panel(Phase::Finished {
                queue: plan
                    .comparisons
                    .iter()
                    .map(|c| (c.save_id.clone(), Direction::Send))
                    .collect(),
                report: Report {
                    copied: copied.collect(),
                    others_same,
                    open_here: None,
                },
                plan,
            })
        };
        let stopped = |reason: Option<&str>| {
            outlook_panel(Phase::Stopped {
                plan: plan(&[send]),
                queue: vec![],
                reason: reason.map(str::to_owned),
            })
        };
        let not_compared = |reached| {
            outlook_panel(Phase::NotCompared {
                reason: "Motivo.".into(),
                reached,
            })
        };
        let read_failure = Failure::Read("Motivo.".into());
        let no_status = Failure::Status("Motivo.".into());
        let panels = [
            own(&snapshot(FolderState::Read, 0), None),
            own(&snapshot(FolderState::Read, 120), None),
            own(&snapshot(FolderState::Failed, 0), None),
            own(&snapshot(FolderState::Read, 1), Some(&read_failure)),
            own(&snapshot(FolderState::Read, 1), Some(&no_status)),
            panel::panel(Some(&Status::default()), None, None),
            panel::panel(Some(&silent(false, Some(false))), None, None),
            panel::panel(Some(&silent(true, Some(false))), None, None),
            panel::panel(Some(&silent(true, Some(true))), None, None),
            panel::panel(Some(&status), Some(&Snapshot::default()), None),
            planned(&[]),
            planned(&[Verdict::Same]),
            planned(&[send; 120]),
            planned(&[Verdict::Go(Direction::Receive); 120]),
            planned(&[Verdict::Ask(Conflict::WentBack)]),
            planned(&[Verdict::Ask(Conflict::DeletedHere)]),
            planned(&[Verdict::Ask(Conflict::DeletedThere)]),
            planned(&[Verdict::Blocked(heimdall_types::Obstacle::NoFolderHere)]),
            ended(None, true, 12),
            ended(None, false, 12),
            ended(None, false, 11),
            ended(Some("Motivo."), false, 12),
            stopped(None),
            stopped(Some("Motivo.")),
            not_compared(true),
            not_compared(false),
            outlook_panel(Phase::Served),
        ];
        let shorts = panels.iter().map(|panel| of_panel(panel, 1).unwrap().short);
        for short in shorts {
            assert!(!short.is_empty());
            assert!(short.chars().count() <= TILE_WIDTH, "{short}");
        }
    }
}
