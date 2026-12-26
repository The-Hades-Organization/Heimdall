//! The program as the phone runs it: a process, an argument and two pipes.

use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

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
        let id = self.create("backups");
        fs::write(self.save(), "second").unwrap();
        id
    }

    /// Another test starting a program at this instant holds a copy of the open store,
    /// with its lock, until the program is under way.
    fn create(&self, store: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match backup::create(&self.at("saves"), &self.at(store), SAVE) {
                Ok(id) => return id,
                Err(error) => assert!(Instant::now() < deadline, "{error}"),
            }
            sleep(Duration::from_millis(5));
        }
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

/// Big enough to take a while to copy, so that the death comes halfway.
const BIG: usize = 12 * 1024 * 1024;

fn wait_for(what: &str, happened: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !happened() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        sleep(Duration::from_millis(1));
    }
}

/// SIGKILL, as when Wireless debugging goes off.
fn kill_when(phone: &Phone, request: &Request, what: &str, happened: impl Fn() -> bool) {
    let mut program = phone.start(&[&wire::encode(request)]);
    wait_for(what, happened);
    program.kill().unwrap();
    let status = program.wait().unwrap();
    assert_eq!(status.signal(), Some(libc::SIGKILL), "ended before {what}");
}

fn hidden(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let names = entries.map(|e| e.unwrap().file_name().into_string().unwrap());
    names.filter(|name| name.starts_with('.')).collect()
}

#[test]
fn a_restore_killed_halfway_is_settled_by_the_next_request() {
    let (old, new) = ("o".repeat(BIG), "n".repeat(BIG + 1));
    let journal = ".pending-terraria";
    for moment in ["the journal", "the new version aside", "the swap"] {
        let phone = Phone::new("killed");
        fs::write(phone.save(), &new).unwrap();
        let store = phone.at("backups");
        let backup_id = phone.create("backups");
        fs::write(phone.save(), &old).unwrap();
        let size = |path: PathBuf| fs::metadata(path).map_or(0, |m| m.len());
        let happened = || match moment {
            "the journal" => store.join(journal).exists(),
            "the new version aside" => size(phone.worlds().join(".heimdall-0.new")) > 0,
            _ => size(phone.save()) == new.len() as u64,
        };
        let request = Request::Restore {
            backup_id: backup_id.clone(),
        };
        kill_when(&phone, &request, moment, happened);
        assert!(store.join(journal).exists(), "too late for {moment}");

        let snapshot: Snapshot = ok(phone.ask(&Request::ReadSaves));
        assert!(snapshot.games.iter().all(|game| !game.interrupted));
        let save = fs::read_to_string(phone.save()).unwrap();
        let expected = if moment == "the swap" { &new } else { &old };
        assert!(save == *expected, "after {moment}");
        assert_eq!(hidden(&phone.worlds()), [""; 0], "after {moment}");
        assert!(!store.join(journal).exists());

        // Both versions are still in the store, and the lock is free.
        let listed: Backups = ok(phone.ask(&Request::Backups));
        assert_eq!(listed.backups.len(), 2, "after {moment}");
        let _: Restored = ok(phone.ask(&request));
        assert!(fs::read_to_string(phone.save()).unwrap() == new);
    }
}

/// Backups in the old store, the oldest first.
fn fill_old_store(phone: &Phone, contents: &[&str]) -> Vec<String> {
    let create = |content: &&str| {
        fs::write(phone.save(), content).unwrap();
        phone.create("old")
    };
    contents.iter().map(create).collect()
}

#[test]
fn a_migration_killed_halfway_goes_on_in_the_next_request() {
    let phone = Phone::new("migration-killed");
    let big = "b".repeat(BIG);
    let made = fill_old_store(&phone, &["first", &big, "last"]);
    let incoming = phone.at("backups/.heimdall-incoming/0");
    let halfway = || fs::metadata(&incoming).is_ok_and(|m| m.len() > BIG as u64 / 4);
    kill_when(&phone, &Request::ReadSaves, "the copy", halfway);
    assert!(phone.at("old").join(&made[1]).exists());

    let listed: Backups = ok(phone.ask(&Request::Backups));
    let ids: Vec<_> = listed.backups.into_iter().map(|b| b.id).rev().collect();
    assert_eq!(ids, made);
    assert!(!phone.at("old").exists());
    let request = Request::Restore {
        backup_id: made[1].clone(),
    };
    let _: Restored = ok(phone.ask(&request));
    assert!(fs::read_to_string(phone.save()).unwrap() == big);
}

#[test]
fn requests_that_arrive_together_share_one_migration() {
    let phone = Phone::new("migration-together");
    let made = fill_old_store(&phone, &["first", "second", "third"]);
    let restore = Request::Restore {
        backup_id: made[0].clone(),
    };
    let requests = [
        Request::ReadSaves,
        Request::Backups,
        Request::Catalog,
        restore,
    ];
    let programs = requests
        .each_ref()
        .map(|request| phone.start(&[&wire::encode(request)]));
    let [saves, listed, _, _] = programs.map(|program| {
        let output = program.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout
    });
    ok::<Snapshot>(serde_json::from_slice(&saves).unwrap());
    // Whoever waited too long says so, and never shows a part of the list.
    if let Reply::Ok(Backups { backups, .. }) = serde_json::from_slice(&listed).unwrap() {
        assert_eq!(backups.len(), made.len());
    }
    let listed: Backups = ok(phone.ask(&Request::Backups));
    assert_eq!(listed.backups.len(), made.len());
    // It may have been refused, or have given the backup in use another place.
    let first = listed.backups.last().unwrap().id.clone();
    let _: Restored = ok(phone.ask(&Request::Restore { backup_id: first }));
    assert_eq!(fs::read(phone.save()).unwrap(), b"first");
    assert!(!phone.at("old").exists());
}

#[test]
fn a_restore_0_3_left_halfway_is_undone_by_the_program() {
    let phone = Phone::new("migration-0-3");
    let players = phone
        .at("saves")
        .join(Game::Terraria.package())
        .join("Players");
    fs::create_dir_all(players.join("ada")).unwrap();
    fs::create_dir_all(phone.at("old")).unwrap();
    // The map came in, and the main file was about to.
    fs::write(players.join("ada/c.map"), "new c").unwrap();
    fs::write(players.join(".heimdall-1.new"), "new").unwrap();
    fs::write(
        phone.at("old/.pending-terraria"),
        r#"{"version":1,"saveId":"terraria/Players/ada.plr","makesFolder":true,"changes":[{"part":{"map":"c.map"},"old":null,"new":{"size":5,"sha256":"acbfca7972017c98b4be2b2ff728b4e511445bbb70734e039762cd56d5049d95"}},{"part":"main","old":null,"new":{"size":3,"sha256":"11507a0e2f5e69d5dfa40a62a1bd7b6ee57e6bcd85c67c9b8431b36fff21c437"}}]}"#,
    )
    .unwrap();
    let snapshot: Snapshot = ok(phone.ask(&Request::ReadSaves));
    assert!(snapshot.games.iter().all(|game| !game.interrupted));
    assert_eq!(fs::read_dir(&players).unwrap().count(), 0);
}

#[test]
fn backups_that_cannot_be_read_are_counted() {
    let phone = Phone::new("left-behind");
    let made = fill_old_store(&phone, &["first", "second"]);
    let bad = phone.at("old").join(&made[0]).join("manifest.json");
    fs::set_permissions(&bad, fs::Permissions::from_mode(0o000)).unwrap();
    let listed: Backups = ok(phone.ask(&Request::Backups));
    assert_eq!((listed.backups.len(), listed.left_behind), (1, 1));

    fs::set_permissions(&bad, fs::Permissions::from_mode(0o644)).unwrap();
    let listed: Backups = ok(phone.ask(&Request::Backups));
    assert_eq!((listed.backups.len(), listed.left_behind), (2, 0));
}

/// This computer runs no game, so nothing is stopped.
#[test]
fn closing_a_closed_game_is_a_success() {
    let phone = Phone::new("close");
    let request = Request::CloseGame {
        game: Game::Terraria,
    };
    ok(phone.ask::<()>(&request));
}
