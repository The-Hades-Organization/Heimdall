//! The program as the phone runs it: a process, an argument and two pipes.

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};

use heimdall_core::backup;
use heimdall_privileged::wire;
use heimdall_types::{Backups, Catalog, Game, Parcel, Reply, Request, Restored, Snapshot};
use serde::de::DeserializeOwned;

const SAVE: &str = "terraria/Worlds/earth.wld";
/// More than a pipe holds, so that the program waits for whoever reads.
const MANY_SAVES: usize = 1_000;
const PIPE_BYTES: usize = 64 * 1024;

struct Phone(PathBuf);

impl Phone {
    fn new(test: &str) -> Self {
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
        if let Err(error) = fs::remove_dir_all(&folder) {
            assert_eq!(error.kind(), ErrorKind::NotFound);
        }
        let phone = Self(folder);
        for folder in [phone.worlds(), phone.at("backups"), phone.at("outbox")] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(phone.save(), "first").unwrap();
        phone
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn worlds(&self) -> PathBuf {
        let package = Game::Terraria.package();
        self.at("saves").join(package).join("Worlds")
    }

    fn save(&self) -> PathBuf {
        self.worlds().join("earth.wld")
    }

    /// Keeps a backup of the save and changes it. Returns the backup.
    fn play(&self) -> String {
        let id = backup::create(&self.at("saves"), &self.at("backups"), SAVE).unwrap();
        fs::write(self.save(), "second").unwrap();
        id
    }

    fn start(&self, arguments: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_heimdall-privileged"))
            .args(arguments)
            .env("HEIMDALL_TEST_PHONE", &self.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn ask<T: DeserializeOwned>(&self, request: &Request) -> Reply<T> {
        let output = self.start(&[&wire::encode(request)]).wait_with_output();
        let output = output.unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

fn hang_up(program: &Child) {
    let pid = libc::pid_t::try_from(program.id()).unwrap();
    // SAFETY: a signal to a child that was not waited for, so the pid is still its own.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGHUP) }, 0);
}

fn ok<T: std::fmt::Debug>(reply: Reply<T>) -> T {
    match reply {
        Reply::Ok(value) => value,
        failure => panic!("{failure:?}"),
    }
}

#[test]
fn every_request_is_answered() {
    let phone = Phone::new("requests");
    let backup_id = phone.play();
    let snapshot: Snapshot = ok(phone.ask(&Request::ReadSaves));
    assert_eq!(snapshot.games.len(), Game::ALL.len());
    let catalog: Catalog = ok(phone.ask(&Request::Catalog));
    assert_eq!(catalog.versions[0].save.id, SAVE);
    let listed: Backups = ok(phone.ask(&Request::Backups));
    assert_eq!(listed.backups[0].id, backup_id);

    let parcel: Parcel = ok(phone.ask(&Request::Stage {
        save_id: SAVE.into(),
    }));
    let restored: Restored = ok(phone.ask(&Request::Restore { backup_id }));
    assert!(restored.replaced.is_some());
    assert_eq!(fs::read(phone.save()).unwrap(), b"first");

    // The parcel goes around and comes back as if from the other phone.
    let boxes = [phone.at("outbox"), phone.at("inbox")];
    fs::rename(&boxes[0], &boxes[1]).unwrap();
    let catalog: Catalog = ok(phone.ask(&Request::Catalog));
    let install = |expected: Option<String>| Request::Install {
        save_id: SAVE.into(),
        parcel_id: parcel.id.clone(),
        expected,
    };
    let _: Restored = ok(phone.ask(&install(catalog.versions[0].fingerprint.clone())));
    assert_eq!(fs::read(phone.save()).unwrap(), b"second");
    let again: Reply<Restored> = phone.ask(&install(None));
    assert!(matches!(again, Reply::Error(_)), "{again:?}");
}

#[test]
fn anything_but_one_request_gets_an_error_as_the_answer() {
    let phone = Phone::new("arguments");
    let request = wire::encode(&Request::ReadSaves);
    for arguments in [&[][..], &["--help"], &[&request, &request]] {
        let output = phone.start(arguments).wait_with_output().unwrap();
        assert!(output.status.success());
        let reply: Reply<()> = serde_json::from_slice(&output.stdout).unwrap();
        assert!(matches!(reply, Reply::Error(_)));
    }
}

/// What is left of the connection when it falls: nobody at the other end.
fn run_with_nobody_listening(phone: &Phone, request: &Request) -> ExitStatus {
    let mut program = phone.start(&[&wire::encode(request)]);
    drop((program.stdout.take(), program.stderr.take()));
    program.wait().unwrap()
}

#[test]
fn a_restore_ends_with_nobody_listening() {
    let phone = Phone::new("nobody");
    let backup_id = phone.play();
    let status = run_with_nobody_listening(&phone, &Request::Restore { backup_id });
    // A code, not a signal.
    assert_eq!(status.code(), Some(1));
    assert_eq!(fs::read(phone.save()).unwrap(), b"first");
    let listed: Backups = ok(phone.ask(&Request::Backups));
    assert_eq!(listed.backups.len(), 2);
}

#[test]
fn the_signal_of_a_lost_connection_does_not_stop_it() {
    let phone = Phone::new("signal");
    for index in 0..MANY_SAVES {
        fs::write(phone.worlds().join(format!("{index}.wld")), "").unwrap();
    }
    let mut program = phone.start(&[&wire::encode(&Request::ReadSaves)]);
    let mut stdout = program.stdout.take().unwrap();
    let mut json = vec![0];
    stdout.read_exact(&mut json).unwrap();
    // It has begun to answer and is stuck until someone reads the rest.
    hang_up(&program);
    stdout.read_to_end(&mut json).unwrap();
    assert!(program.wait().unwrap().success());
    assert!(json.len() > PIPE_BYTES);
    let snapshot: Snapshot = ok(serde_json::from_slice(&json).unwrap());
    let saves: usize = snapshot.games.iter().map(|game| game.saves.len()).sum();
    assert_eq!(saves, MANY_SAVES + 1);
}
