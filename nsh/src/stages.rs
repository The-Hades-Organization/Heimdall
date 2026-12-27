//! The made-up states of the screens around the main one, and what their buttons do.

use heimdall_host::{Arrivals, Code, Drive, Pairing, Reading, Setup, Task};
use heimdall_types::{
    Access, Arrival, CloudAuto, CloudList, CloudState, CloudVersion, Conflict, Direction,
    DriveTrouble, Game, Peer, Standing, Status, Verdict,
};
use heimdall_view::arrivals::{Failure as ArrivalFailure, used};
use heimdall_view::closing::{Closing, closed};
use heimdall_view::drive::SEND_CUT;
use heimdall_view::outlook::{COPY_CONTINUES, Phase, peer_name};
use heimdall_view::pairing::{QrPicture, Scan, Tab, Unpairing, unpaired};
use heimdall_view::panel::Failure;
use heimdall_view::setup::CodePairing;
use nsh_core::prelude::*;

use crate::pieces::{bottom_sheet, text_button};
use crate::samples::{self, Scene};
use crate::screens::Ask;
use crate::theme::{Type, words};
use crate::ui::Ui;

#[derive(Clone, Copy, PartialEq)]
pub enum Stage {
    SetupNew,
    SetupWifi,
    SetupPair,
    SetupCode,
    SetupCodeFailed,
    SetupDone,
    SetupAgain,
    SetupNoStatus,
    PairCode,
    PairMaking,
    PairFailed,
    PairScan,
    PairOther,
    Unpair,
    UnpairFailed,
    CloseFailed,
    Arrivals,
    ArrivalFailed,
    DriveNew,
    Drive,
    DriveEmpty,
    DriveSending,
    DriveAuto,
    DriveAutoFailed,
    DriveCut,
    DriveSignIn,
}

const ALL: [(Stage, &str); 26] = [
    (Stage::SetupNew, "Preparo do zero"),
    (Stage::SetupWifi, "Preparo na Depuração"),
    (Stage::SetupPair, "Preparo no pareamento"),
    (Stage::SetupCode, "Esperando o código"),
    (Stage::SetupCodeFailed, "Código errado"),
    (Stage::SetupDone, "Celular pronto"),
    (Stage::SetupAgain, "Acesso perdido"),
    (Stage::SetupNoStatus, "Android sem resposta"),
    (Stage::PairCode, "Parear com QR"),
    (Stage::PairMaking, "Parear, fazendo o QR"),
    (Stage::PairFailed, "Parear, com problema"),
    (Stage::PairScan, "Parear lendo o QR"),
    (Stage::PairOther, "Parear outro"),
    (Stage::Unpair, "Desemparelhar"),
    (Stage::UnpairFailed, "Desemparelhar com problema"),
    (Stage::CloseFailed, "Jogo que não fechou"),
    (Stage::Arrivals, "Versões que chegaram"),
    (Stage::ArrivalFailed, "Versão com problema"),
    (Stage::DriveNew, "Drive sem conta"),
    (Stage::Drive, "Drive com saves"),
    (Stage::DriveEmpty, "Drive vazio"),
    (Stage::DriveSending, "Drive enviando"),
    (Stage::DriveAuto, "Drive com envio automático"),
    (Stage::DriveAutoFailed, "Drive automático com problema"),
    (Stage::DriveCut, "Drive com envio que parou"),
    (Stage::DriveSignIn, "Drive sem permissão"),
];

fn picture() -> Code {
    let picture = QrPicture::read(include_str!("sample-code.svg"));
    picture.map_or(Code::Expired, Code::Ready)
}

/// The saves of this phone, as two phones would have left them.
fn drive_list(reading: &Reading) -> CloudList {
    let saves = reading.snapshot.iter().flat_map(|snapshot| &snapshot.games);
    let saves = saves.flat_map(|game| &game.saves).enumerate();
    let version = |(i, save): (usize, &heimdall_types::Save)| CloudVersion {
        id: save.id.clone(),
        phone: Peer {
            id: "b".into(),
            name: "Galaxy A54".into(),
        },
        is_mine: i % 2 == 0,
        is_latest: true,
        save: save.clone(),
        fingerprint: save.id.clone(),
        sent_at: save.saved_at + 60_000,
        standing: if i % 2 == 0 {
            Standing::Same
        } else {
            Standing::News
        },
    };
    CloudList {
        versions: saves.map(version).collect(),
        unread: 0,
    }
}

fn is_of_drive(stage: Stage) -> bool {
    matches!(
        stage,
        Stage::DriveNew
            | Stage::Drive
            | Stage::DriveEmpty
            | Stage::DriveSending
            | Stage::DriveAuto
            | Stage::DriveAutoFailed
            | Stage::DriveCut
            | Stage::DriveSignIn
    )
}

fn drive(stage: Stage, reading: &Reading) -> Drive {
    let mut list = match stage {
        Stage::DriveEmpty => CloudList::default(),
        _ => drive_list(reading),
    };
    list.unread = u32::from(stage == Stage::DriveAutoFailed);
    let is_failing = stage == Stage::DriveAutoFailed;
    let failure = "Sem internet. Conecte o celular e tente de novo.";
    let is_new = stage == Stage::DriveNew;
    let auto = CloudAuto {
        on: is_failing || stage == Stage::DriveAuto,
        refused: false,
        failure: is_failing.then(|| failure.into()),
    };
    Drive {
        state: Some(match stage {
            Stage::DriveNew => CloudState::SignedOut,
            Stage::DriveSignIn => CloudState::NeedsPerson,
            _ => CloudState::SignedIn,
        }),
        task: (stage == Stage::DriveSending).then_some(Task::Send),
        auto: (!is_new).then_some(auto),
        list: (!is_new).then_some(list),
        trouble: match stage {
            Stage::DriveCut => Some((Task::Send, DriveTrouble::Told(SEND_CUT.into()))),
            Stage::DriveSignIn => Some((Task::Load, DriveTrouble::NeedsPerson)),
            _ => None,
        },
        ..Drive::default()
    }
}

fn arrivals(reading: &Reading) -> Vec<Arrival> {
    let both = Verdict::Ask(Conflict::BothChanged);
    let arrival = |id: &str, verdict| {
        let save = reading.save(id)?;
        Some(Arrival {
            from: None,
            comparison: heimdall_types::Comparison {
                save_id: id.into(),
                here: Some(save.clone()),
                there: Some(save),
                verdict,
            },
            fingerprint: "new".into(),
            expected: Some("old".into()),
        })
    };
    [
        arrival("cambuca", Verdict::Go(Direction::Receive)),
        arrival("ravena", both),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn reading(stage: Stage, now: u64) -> Reading {
    let mut reading = samples::reading(
        match stage {
            Stage::PairOther | Stage::Unpair | Stage::UnpairFailed | Stage::SetupAgain => {
                Scene::Ready
            }
            Stage::CloseFailed => Scene::GameOpen,
            stage if is_of_drive(stage) => Scene::Ready,
            _ => Scene::Alone,
        },
        now,
    );
    let access = |paired, connected| Access { paired, connected };
    let status = |change: &dyn Fn(&mut Status)| {
        let mut status = reading.status.clone().unwrap_or_default();
        change(&mut status);
        Some(status)
    };
    let root = |code| Setup {
        is_root: true,
        code,
        ..Setup::default()
    };
    let pairing = |tab, code, scan| {
        Some(Pairing {
            tab,
            code,
            scan,
            replaces: None,
        })
    };
    let ready_to_pair = status(&|status| status.access = access(false, false));
    let failed: String = match stage {
        Stage::SetupCodeFailed => "O código não confere. Digite de novo o que está na janela.",
        Stage::PairFailed => "Este celular não está em uma rede Wi-Fi. Conecte e tente de novo.",
        Stage::UnpairFailed => "Não deu para apagar o pareamento. Tente de novo.",
        Stage::CloseFailed => {
            "O Terraria continua aberto. Nas informações do jogo, toque em Forçar parada."
        }
        Stage::ArrivalFailed => "O jogo está aberto. Feche o jogo e tente de novo.",
        _ => "",
    }
    .into();
    match stage {
        Stage::SetupNew => {
            reading.status = status(&|status| {
                status.access = access(false, false);
                status.developer_options = false;
                status.wireless_debugging = None;
            });
            reading.snapshot = None;
            reading.screens.setup = root(CodePairing::Idle);
        }
        Stage::SetupWifi => {
            reading.status = status(&|status| {
                status.access = access(false, false);
                status.wireless_debugging = None;
            });
            reading.screens.setup = root(CodePairing::Idle);
        }
        Stage::SetupPair | Stage::SetupCode | Stage::SetupCodeFailed => {
            reading.status = ready_to_pair;
            reading.screens.setup = root(match stage {
                Stage::SetupCode => CodePairing::Waiting,
                Stage::SetupCodeFailed => CodePairing::Failed(failed),
                _ => CodePairing::Idle,
            });
        }
        Stage::SetupDone => reading.screens.setup = root(CodePairing::Idle),
        Stage::SetupAgain => {
            reading.status = status(&|status| status.access = access(true, false));
            reading.screens.setup = Setup {
                is_open: true,
                undone: Some(2),
                ..Setup::default()
            };
        }
        Stage::SetupNoStatus => {
            reading.status = ready_to_pair;
            reading.failure = Some(Failure::Status("Feche o Heimdall e abra de novo.".into()));
            reading.screens.setup = root(CodePairing::Idle);
        }
        Stage::PairCode => {
            reading.screens.pairing = pairing(Tab::Show, picture(), Scan::Idle);
        }
        Stage::PairMaking => {
            reading.screens.pairing = pairing(Tab::Show, Code::Making, Scan::Idle);
        }
        Stage::PairFailed => {
            reading.screens.pairing = pairing(Tab::Show, Code::Failed(failed), Scan::Idle);
        }
        Stage::PairScan => {
            reading.screens.pairing = pairing(Tab::Scan, picture(), Scan::Running);
        }
        Stage::PairOther => {
            let peer = reading.outlook.as_ref().map(|outlook| outlook.peer.clone());
            reading.screens.pairing = Some(Pairing {
                code: picture(),
                replaces: peer,
                ..Pairing::default()
            });
        }
        Stage::Unpair => reading.screens.unpairing = Some(Unpairing::Asking),
        Stage::UnpairFailed => reading.screens.unpairing = Some(Unpairing::Failed(failed)),
        Stage::CloseFailed => {
            reading.screens.closing = Some((Game::Terraria, Closing::Failed(failed)));
        }
        Stage::Arrivals | Stage::ArrivalFailed => {
            let list = arrivals(&reading);
            let failure = (stage == Stage::ArrivalFailed)
                .then(|| Some(ArrivalFailure::new(list.first()?, failed)))
                .flatten();
            reading.screens.arrivals = Arrivals {
                list,
                is_busy: false,
                failure,
            };
        }
        stage => reading.screens.drive = drive(stage, &reading),
    }
    reading
}

/// The list of these states.
pub fn stages(ui: Ui) -> impl IntoElement {
    let ink = ui.theme.color(|p| p.on_surface);
    bottom_sheet(
        ui.theme,
        ui.stages,
        || "Outras telas".into(),
        move || {
            view()
                .child(
                    words("Outras telas de exemplo", Type::HeadlineSmall, ink)
                        .role(AccessibilityRole::Header),
                )
                .children(ALL.map(|(stage, label)| {
                    view().flex_row().child(text_button(
                        None,
                        label,
                        Type::BodyLarge,
                        ink,
                        move || {
                            ui.stages.set(false);
                            ui.notice.set(None);
                            ui.reading.set(reading(stage, ui.now.get_untracked()));
                            ui.keeping.is_drive_open.set(is_of_drive(stage));
                        },
                    ))
                }))
        },
        || None::<View>,
    )
}

impl Ui {
    /// Back at the main screen it always leads to the first state, so that the pictures
    /// can go from one to the next.
    pub fn may_leave(self) -> bool {
        let is_copying = self.reading.with_untracked(|reading| {
            let outlook = reading.outlook.as_ref();
            outlook.is_some_and(|o| matches!(o.phase, Phase::Syncing { .. } | Phase::Serving))
        });
        if is_copying {
            self.notify(COPY_CONTINUES, false);
        } else {
            let now = self.now.get_untracked();
            self.reading.set(samples::reading(Scene::Ready, now));
        }
        false
    }

    pub fn ask(self, ask: Ask) {
        let ask = match ask {
            Ask::ConfirmRestore => return self.confirm_restore(),
            Ask::UndoRestore(request) => return self.undo_restore(request),
            ask => ask,
        };
        let peer = self.reading.with_untracked(|reading| {
            let outlook = reading.outlook.as_ref()?;
            Some(peer_name(&outlook.peer))
        });
        let mut told = None;
        self.reading.update(|reading| {
            let in_drive = drive_list(reading);
            let screens = &mut reading.screens;
            match ask {
                Ask::OpenPairing => {
                    screens.pairing = Some(Pairing {
                        code: picture(),
                        replaces: peer,
                        ..Pairing::default()
                    });
                }
                Ask::LeavePairing => screens.pairing = None,
                Ask::ShowCode => {
                    if let Some(pairing) = &mut screens.pairing {
                        pairing.tab = Tab::Show;
                        pairing.code = picture();
                    }
                }
                Ask::Scan => {
                    if let Some(pairing) = &mut screens.pairing {
                        pairing.tab = Tab::Scan;
                        pairing.scan = Scan::Running;
                    }
                }
                Ask::OpenUnpair => screens.unpairing = Some(Unpairing::Asking),
                Ask::CloseUnpair => screens.unpairing = None,
                Ask::Unpair => {
                    screens.unpairing = None;
                    reading.outlook = None;
                    reading.is_unpaired = true;
                    told = peer.as_deref().map(unpaired);
                }
                Ask::OpenSetup => screens.setup.is_open = true,
                Ask::CloseSetup | Ask::ShowSaves => {
                    screens.setup.is_open = false;
                    screens.setup.is_root = false;
                }
                Ask::ConfirmWifi => screens.setup.has_confirmed_wifi = true,
                Ask::PairWithCode => screens.setup.code = CodePairing::Waiting,
                Ask::PairThisPhone => {
                    screens.setup.is_open = !screens.setup.is_root;
                    screens.setup.code = CodePairing::Waiting;
                }
                Ask::Perform(_) => told = Some("O exemplo não abre outras telas".into()),
                Ask::OpenCloseGame(game) => screens.closing = Some((game, Closing::Asking)),
                Ask::CancelCloseGame => screens.closing = None,
                Ask::GoOnClosing => {
                    told = screens.closing.take().map(|(game, _)| closed(game));
                }
                Ask::AnswerArrival(arrival, is_wanted) => {
                    screens.arrivals.list.retain(|other| *other != arrival);
                    screens.arrivals.failure = None;
                    told = is_wanted.then(|| used(&arrival));
                }
                Ask::OpenRestore(request) => {
                    reading.shelf.ask(request);
                }
                Ask::DismissRestore => reading.shelf.dismiss(),
                Ask::CloseGameOfRestore => {
                    let dialog = reading.shelf.dialog.take();
                    let game = dialog.and_then(|(_, stage)| stage.open_game());
                    screens.closing = game.map(|game| (game, Closing::Asking));
                }
                Ask::ConfirmRestore | Ask::UndoRestore(_) => {}
                Ask::OpenDrive => {
                    let state = screens.drive.state.get_or_insert(CloudState::SignedOut);
                    if *state == CloudState::SignedIn {
                        screens.drive.is_sent = false;
                    }
                }
                Ask::Drive(task) => match task {
                    Task::Load => {}
                    Task::SignIn => {
                        screens.drive.state = Some(CloudState::SignedIn);
                        screens.drive.list = Some(in_drive);
                        screens.drive.auto = Some(CloudAuto::default());
                        screens.drive.trouble = None;
                    }
                    Task::SignOut => {
                        screens.drive = Drive {
                            state: Some(CloudState::SignedOut),
                            ..Drive::default()
                        };
                    }
                    Task::Auto(on) => {
                        screens.drive.auto = Some(CloudAuto {
                            on,
                            ..CloudAuto::default()
                        });
                    }
                    Task::Send => {
                        screens.drive.is_sent = true;
                        screens.drive.trouble = None;
                    }
                    Task::Bring(_) => {
                        told = Some("O exemplo não traz saves".into());
                    }
                },
            }
        });
        if let Some(told) = told {
            self.notify(told, false);
        }
    }
}
