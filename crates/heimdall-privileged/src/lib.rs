//! What the app cannot do with its own uid: read the saves of the games, and replace
//! them. Does not depend on Tauri, the Activity or the WebView.

pub mod wire;

use std::io::ErrorKind;
#[cfg(target_os = "android")]
use std::os::android::net::SocketAddrExt;
#[cfg(target_os = "linux")]
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::panic::{UnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use heimdall_core::backup::Unadopted;
pub use heimdall_core::log;
use heimdall_core::{backup, closing, saves, transfer};
use heimdall_types::{
    Backups, Catalog, Game, Parcel, Reply, Request, RestoreFailure, Restored, Save, Snapshot,
    Survey,
};
use serde::Serialize;

use wire::MAX_REPLY_BYTES;

/// Far above any id in the list; the core decides which ids are valid.
const MAX_ID_BYTES: usize = 4 * 1024;

/// Abstract socket held while a save is replaced or copied to be sent. See
/// [`alone`]. The same in every Heimdall of the phone, as the saves are the same.
const RESTORE_LOCK: &str = "dev.hades.heimdall.restore";

/// Every request holds the lock for an instant at least, which is no reason to fail.
const LOCK_PATIENCE: Duration = Duration::from_secs(5);
const LOCK_PAUSE: Duration = Duration::from_millis(20);

/// Where the saves are, and where Heimdall keeps what is its own.
#[derive(Clone, Debug)]
pub struct Phone {
    saves: PathBuf,
    store: PathBuf,
    inbox: PathBuf,
    outbox: PathBuf,
    ahead: PathBuf,
    lock: String,
    lock_patience: Duration,
    /// Where earlier versions kept the backups.
    old_store: PathBuf,
    adopt: Adopt,
    adopt_to_restore: Adopt,
}

/// Brings the backups from the old store to the new one, both under these saves.
type Adopt = fn(&Path, &Path, &Path) -> Result<usize, Unadopted>;

impl Phone {
    pub fn here() -> Self {
        Self {
            saves: saves::ROOT.into(),
            store: backup::STORE.into(),
            inbox: transfer::INBOX.into(),
            outbox: transfer::OUTBOX.into(),
            ahead: transfer::AHEAD.into(),
            lock: RESTORE_LOCK.into(),
            lock_patience: LOCK_PATIENCE,
            old_store: backup::OLD_STORE.into(),
            adopt: backup::adopt_old_store,
            adopt_to_restore: backup::adopt_to_restore,
        }
    }

    /// A phone made for a test, away from any other.
    pub fn inside(folder: &Path) -> Self {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        Self {
            saves: folder.join("saves"),
            store: folder.join("backups"),
            inbox: folder.join("inbox"),
            outbox: folder.join("outbox"),
            ahead: folder.join("ahead"),
            lock: format!("heimdall-test-{name}"),
            lock_patience: LOCK_PAUSE * 10,
            old_store: folder.join("old"),
            adopt: backup::adopt_old_store,
            adopt_to_restore: backup::adopt_to_restore,
        }
    }

    /// How many backups it could not read, and so left where they were.
    fn adopt(&self) -> Result<usize, Unadopted> {
        self.adopt_with(self.adopt)
    }

    fn adopt_to_restore(&self) -> Result<usize, Unadopted> {
        self.adopt_with(self.adopt_to_restore)
    }

    fn adopt_with(&self, adopt: Adopt) -> Result<usize, Unadopted> {
        let left = adopt(&self.saves, &self.store, &self.old_store)?;
        if left > 0 {
            log(&format!("adopt: {left} backups cannot be read"));
        }
        Ok(left)
    }
}

/// What to say when the core gives no answer that can be delivered.
struct Failures {
    /// Whether the saves may have changed by then.
    as_reply: fn(String) -> Reply<()>,
    too_large: &'static str,
    internal: &'static str,
}

const READ_SAVES: Failures = Failures {
    as_reply: Reply::Error,
    too_large: "Há saves demais para esta versão do Heimdall mostrar de uma vez. \
         Atualize o Heimdall e tente de novo.",
    internal: "O Heimdall falhou ao ler os saves. \
         Tente de novo; se continuar, atualize o app.",
};

const LIST_BACKUPS: Failures = Failures {
    as_reply: Reply::Error,
    too_large: "Há backups demais para esta versão do Heimdall mostrar de uma vez. \
         Atualize o Heimdall e tente de novo.",
    internal: "O Heimdall falhou ao ler os backups. \
         Tente de novo; se continuar, atualize o app.",
};

/// The failure may come after the save was replaced, so neither text denies it.
const RESTORE: Failures = Failures {
    as_reply: Reply::Unsure,
    too_large: RESTORE_UNCONFIRMED,
    internal: RESTORE_UNCONFIRMED,
};
const RESTORE_UNCONFIRMED: &str = "O Heimdall falhou durante a restauração e não sabe se ela \
     terminou. Confira o save na lista antes de abrir o jogo.";

/// A restore that was left halfway may have been finished before the failure.
const ACCEPT: Failures = Failures {
    as_reply: Reply::Unsure,
    too_large: ACCEPT_UNCONFIRMED,
    internal: ACCEPT_UNCONFIRMED,
};
const ACCEPT_UNCONFIRMED: &str = "O Heimdall falhou e não sabe se terminou. \
     Atualize a lista e confira se o aviso continua.";

const CATALOG: Failures = Failures {
    as_reply: Reply::Error,
    too_large: "Há saves demais para esta versão do Heimdall comparar de uma vez. \
         Atualize o Heimdall nos dois celulares e tente de novo.",
    internal: "O Heimdall falhou ao comparar os saves. \
         Tente de novo; se continuar, atualize o app.",
};

const STAGE: Failures = Failures {
    as_reply: Reply::Error,
    too_large: STAGE_FAILED,
    internal: STAGE_FAILED,
};
const STAGE_FAILED: &str = "O Heimdall falhou ao preparar o envio do save. \
     Tente de novo; se continuar, atualize o app.";

const CLOSE: Failures = Failures {
    as_reply: Reply::Error,
    too_large: CLOSE_FAILED,
    internal: CLOSE_FAILED,
};
const CLOSE_FAILED: &str = "O Heimdall falhou ao fechar o jogo.";

/// As in [`RESTORE`], the save may already have been replaced.
const INSTALL: Failures = Failures {
    as_reply: Reply::Unsure,
    too_large: INSTALL_UNCONFIRMED,
    internal: INSTALL_UNCONFIRMED,
};
const INSTALL_UNCONFIRMED: &str = "O Heimdall falhou durante a cópia e não sabe se ela terminou. \
     Confira o save na lista antes de abrir o jogo.";

const INVALID_SAVE: &str = "Este save não foi encontrado. Nada foi alterado. \
     Compare os celulares de novo.";
const INVALID_PARCEL: &str = "O save recebido não foi encontrado. Nada foi alterado. \
     Sincronize de novo.";

const INVALID_ID: &str = "Este backup não foi encontrado. Nada foi alterado. \
     Atualize a lista e escolha de novo.";
const ALREADY_RUNNING: &str = "Outra cópia ou restauração ainda está em andamento. \
     Espere ela terminar e tente de novo.";
const PREPARING: &str = "O Heimdall está preparando um save em segundo plano. Nada foi \
     alterado. Espere um minuto e tente de novo.";
/// Only for the log: nobody is waiting.
const LEFT_HALFWAY: &str = "Uma restauração ficou pela metade.";
const LOCK_FAILED: &str = "O Heimdall não conseguiu começar. \
     Tente de novo; se continuar, reinicie o celular.";

const NOT_UNDERSTOOD: &str = "O Heimdall não entendeu o próprio pedido. Nada foi alterado. \
     Feche o app, abra de novo e repita.";

/// JSON of the `Reply` that [`Request`] promises for each request.
pub fn answer(phone: &Phone, argument: &[u8]) -> String {
    let Some(request) = wire::decode(argument) else {
        log("the argument is not a request");
        return to_json(&Reply::<()>::Error(NOT_UNDERSTOOD.into()));
    };
    match request {
        Request::ReadSaves => reply(&READ_SAVES, || Reply::Ok(read(phone))),
        Request::Backups => reply(&LIST_BACKUPS, || list(phone).into()),
        Request::Restore { backup_id } => reply(&RESTORE, || restore(phone, &backup_id).into()),
        Request::Accept { save_id } => reply(&ACCEPT, || accept(phone, &save_id).into()),
        Request::Catalog => reply(&CATALOG, || catalog(phone).into()),
        Request::Stage { save_id } => reply(&STAGE, || stage(phone, &save_id).into()),
        Request::StageUnless { save_id, known } => {
            reply(&STAGE, || stage_unless(phone, &save_id, &known).into())
        }
        Request::Survey => reply(&CATALOG, || Reply::Ok(survey(phone))),
        Request::Prepare { save_id } => reply(&STAGE, || prepare(phone, &save_id).into()),
        Request::Install {
            save_id,
            parcel_id,
            expected,
        } => reply(&INSTALL, || {
            install(phone, &save_id, &parcel_id, expected.as_deref()).into()
        }),
        Request::CloseGame { game } => reply(&CLOSE, || closing::close(game).into()),
    }
}

/// Without the backups of an earlier version, the ones already in the store are still the
/// way out of a save in pieces.
fn list(phone: &Phone) -> Result<Backups, String> {
    let adopted = recover_first(phone, LIST_BACKUPS.internal)?.adopted;
    let mut backups = backup::list(&phone.store)?;
    match adopted {
        Ok(left) => backups.left_behind = u32::try_from(left).unwrap_or(u32::MAX),
        Err(reason) if backups.backups.is_empty() => return Err(reason),
        Err(reason) => backups.not_moved = Some(reason),
    }
    Ok(backups)
}

/// The saves can be shown even while the backups of an earlier version are stuck.
fn read(phone: &Phone) -> Snapshot {
    let interrupted = match recover(phone, Duration::ZERO) {
        Ok(recovered) => recovered.interrupted,
        // One may be under way.
        Err(Skipped::Refused(Refused::Taken | Refused::TakenAhead)) => Vec::new(),
        Err(Skipped::Refused(Refused::Failed) | Skipped::Panicked) => {
            backup::unsettled(&phone.saves, &[&phone.store, &phone.old_store])
        }
    };
    let mut snapshot = saves::read(&phone.saves);
    if interrupted.is_empty() {
        return snapshot;
    }
    let ids = backup::unsettled_saves(&phone.saves, &[&phone.store, &phone.old_store]);
    for game in &mut snapshot.games {
        game.interrupted = interrupted.contains(&game.game);
        // Half of a version may have come in, so the person has to see it.
        let in_pieces = |save: &mut Save| ids.contains(&save.id);
        game.saves.extend(game.untouched.extract_if(.., in_pieces));
        let is_here = |id: &&String| game.saves.iter().any(|save| save.id == **id);
        if game.interrupted {
            game.interrupted_saves = ids.iter().filter(is_here).cloned().collect();
        }
    }
    snapshot
}

fn restore(phone: &Phone, id: &str) -> Result<Restored, RestoreFailure> {
    if !is_plausible(id) {
        return Err(RestoreFailure::Unchanged(INVALID_ID.into()));
    }
    alone(&phone.lock, phone.lock_patience, || {
        phone.adopt_to_restore().map_err(refuse)?;
        backup::restore(&phone.saves, &phone.store, id)
    })
    .map_err(Refused::into_failure)?
}

fn accept(phone: &Phone, id: &str) -> Result<(), RestoreFailure> {
    if !is_plausible(id) {
        return Err(RestoreFailure::Unchanged(INVALID_SAVE.into()));
    }
    alone(&phone.lock, phone.lock_patience, || {
        // A journal left in the old store would undo later what is accepted now.
        phone.adopt_to_restore().map_err(refuse)?;
        backup::accept(&phone.saves, &phone.store, id)
    })
    .map_err(Refused::into_failure)?
}

fn catalog(phone: &Phone) -> Result<Catalog, String> {
    recover_first(phone, CATALOG.internal)?.adopted?;
    Ok(settled_catalog(phone))
}

/// Two versions mixed by a dead restore would look like a change to be sent.
fn settled_catalog(phone: &Phone) -> Catalog {
    let mut catalog = transfer::catalog(&phone.saves);
    for version in catalog.versions.iter_mut().chain(&mut catalog.untouched) {
        if !backup::is_settled(&phone.saves, &phone.store, &version.save.id) {
            version.fingerprint = None;
        }
    }
    catalog
}

fn stage(phone: &Phone, id: &str) -> Result<Parcel, RestoreFailure> {
    once_settled(phone, id, || {
        transfer::stage(&phone.saves, &phone.outbox, id)
    })
}

fn stage_unless(phone: &Phone, id: &str, known: &str) -> Result<Option<Parcel>, RestoreFailure> {
    once_settled(phone, id, || {
        if transfer::is_still(&phone.saves, id, known)? {
            return Ok(None);
        }
        transfer::stage(&phone.saves, &phone.outbox, id).map(Some)
    })
}

/// To read one save for the other phone, alone with it and with nothing left halfway.
fn once_settled<T>(
    phone: &Phone,
    id: &str,
    work: impl FnOnce() -> Result<T, RestoreFailure>,
) -> Result<T, RestoreFailure> {
    if !is_plausible(id) {
        return Err(RestoreFailure::Unchanged(INVALID_SAVE.into()));
    }
    alone(&phone.lock, phone.lock_patience, || {
        phone
            .adopt()
            .map_err(|unadopted| RestoreFailure::Unchanged(unadopted.reason))?;
        backup::settle(&phone.saves, &phone.store, id)?;
        work()
    })
    .map_err(Refused::into_unchanged)?
}

/// Takes no lock, so that it never holds back what a person asked for.
fn survey(phone: &Phone) -> Survey {
    let mut busy = unsettled(phone);
    busy.extend(transfer::open_games());
    busy.sort_unstable();
    busy.dedup();
    Survey {
        catalog: settled_catalog(phone),
        busy,
    }
}

/// Finishing or undoing a restore changes a save, which is not for work that nobody asked
/// for. In doubt, a game is here.
fn unsettled(phone: &Phone) -> Vec<Game> {
    backup::unsettled(&phone.saves, &[&phone.store, &phone.old_store])
}

fn prepare(phone: &Phone, id: &str) -> Result<Parcel, RestoreFailure> {
    if !is_plausible(id) {
        return Err(RestoreFailure::Unchanged(INVALID_SAVE.into()));
    }
    let refuse_unsettled = || match unsettled(phone).is_empty() {
        true => Ok(()),
        false => Err(RestoreFailure::Unchanged(LEFT_HALFWAY.into())),
    };
    // Before taking the lock too, which would hide from the person what is halfway.
    refuse_unsettled()?;
    alone(&phone.lock, Duration::ZERO, || {
        refuse_unsettled()?;
        // Held inside the other, it tells whoever finds that one taken what is going on.
        alone(&ahead_lock(&phone.lock), Duration::ZERO, || {
            transfer::stage(&phone.saves, &phone.ahead, id)
        })
        .map_err(Refused::into_unchanged)?
    })
    .map_err(Refused::into_unchanged)?
}

fn install(
    phone: &Phone,
    save_id: &str,
    id: &str,
    expected: Option<&str>,
) -> Result<Restored, RestoreFailure> {
    let unchanged = |message: &str| RestoreFailure::Unchanged(message.into());
    if !is_plausible(save_id) {
        return Err(unchanged(INVALID_SAVE));
    }
    if !is_plausible(id) {
        return Err(unchanged(INVALID_PARCEL));
    }
    alone(&phone.lock, phone.lock_patience, || {
        phone.adopt().map_err(refuse)?;
        let Phone {
            saves,
            store,
            inbox,
            ..
        } = phone;
        transfer::install(saves, store, inbox, save_id, id, expected)
    })
    .map_err(Refused::into_failure)?
}

/// What was left behind when a request arrived.
struct Recovered {
    /// Games where a restore is still pending.
    interrupted: Vec<Game>,
    /// Whether the store has every backup, except this many that cannot be read. The
    /// error is for the person.
    adopted: Result<usize, String>,
}

/// Why [`recover`] did not run.
#[derive(Debug, PartialEq)]
enum Skipped {
    Refused(Refused),
    Panicked,
}

/// A restore killed halfway can leave a save in pieces, and the person may open
/// the game next.
fn recover(phone: &Phone, patience: Duration) -> Result<Recovered, Skipped> {
    let work = || (phone.adopt(), backup::recover(&phone.saves, &phone.store));
    let (adopted, recovered) = match catch_unwind(|| alone(&phone.lock, patience, work)) {
        Ok(done) => done.map_err(Skipped::Refused)?,
        Err(_) => {
            log("recover: panicked");
            return Err(Skipped::Panicked);
        }
    };
    let mut interrupted = recovered.map_or_else(
        |unrecovered| {
            log(&format!("recover: {}", unrecovered.reason));
            unrecovered.games
        },
        |()| Vec::new(),
    );
    let adopted = adopted.map_err(|unadopted| {
        interrupted.extend(unadopted.games);
        unadopted.reason
    });
    Ok(Recovered {
        interrupted,
        adopted,
    })
}

/// For whoever needs every backup in the store: another process may be bringing them
/// from the old folder. `panicked` is what the person reads if it breaks.
fn recover_first(phone: &Phone, panicked: &str) -> Result<Recovered, String> {
    match recover(phone, phone.lock_patience) {
        Ok(recovered) => Ok(recovered),
        Err(Skipped::Refused(Refused::Taken)) => Err(ALREADY_RUNNING.into()),
        Err(Skipped::Refused(Refused::TakenAhead)) => Err(PREPARING.into()),
        Err(Skipped::Refused(Refused::Failed)) => Err(LOCK_FAILED.into()),
        Err(Skipped::Panicked) => Err(panicked.into()),
    }
}

/// The save was not touched, but one in pieces is no good answer for "unchanged".
fn refuse(unadopted: Unadopted) -> RestoreFailure {
    if unadopted.games.is_empty() {
        RestoreFailure::Unchanged(unadopted.reason)
    } else {
        RestoreFailure::Unsure(unadopted.reason)
    }
}

fn is_plausible(id: &str) -> bool {
    (1..=MAX_ID_BYTES).contains(&id.len())
}

/// Why [`alone`] did not run the work.
#[derive(Debug, PartialEq)]
enum Refused {
    Taken,
    /// By work that nobody is waiting for and that replaces no save.
    TakenAhead,
    Failed,
}

impl Refused {
    /// For work that only reads the saves.
    fn into_unchanged(self) -> RestoreFailure {
        RestoreFailure::Unchanged(match self {
            Self::Taken => ALREADY_RUNNING.into(),
            Self::TakenAhead => PREPARING.into(),
            Self::Failed => LOCK_FAILED.into(),
        })
    }

    /// For work that replaces a save.
    fn into_failure(self) -> RestoreFailure {
        match self {
            // The one under way may be of this same save.
            Self::Taken => RestoreFailure::Unsure(ALREADY_RUNNING.into()),
            Self::TakenAhead | Self::Failed => self.into_unchanged(),
        }
    }
}

/// Runs `work` unless another process is doing it for longer than `patience`. The work
/// outlives the connection that asked for it, so a reopened app can ask for more
/// meanwhile. The system frees the socket when its owner ends, however that happens.
fn alone<T>(lock: &str, patience: Duration, work: impl FnOnce() -> T) -> Result<T, Refused> {
    let deadline = Instant::now() + patience;
    loop {
        let held = SocketAddr::from_abstract_name(lock)
            .and_then(|address| UnixListener::bind_addr(&address));
        match held {
            Ok(_held) => return Ok(work()),
            Err(error) if error.kind() == ErrorKind::AddrInUse => {
                if Instant::now() >= deadline {
                    return Err(if is_held(&ahead_lock(lock)) {
                        Refused::TakenAhead
                    } else {
                        Refused::Taken
                    });
                }
                sleep(LOCK_PAUSE);
            }
            Err(error) => {
                log(&format!("lock: {error}"));
                return Err(Refused::Failed);
            }
        }
    }
}

fn ahead_lock(lock: &str) -> String {
    format!("{lock}-ahead")
}

fn is_held(lock: &str) -> bool {
    let held =
        SocketAddr::from_abstract_name(lock).and_then(|address| UnixListener::bind_addr(&address));
    held.is_err_and(|error| error.kind() == ErrorKind::AddrInUse)
}

fn reply<T: Serialize>(
    failures: &Failures,
    work: impl FnOnce() -> Reply<T> + UnwindSafe,
) -> String {
    match catch_unwind(|| serde_json::to_string(&work())) {
        Ok(Ok(json)) if json.len() <= MAX_REPLY_BYTES => json,
        Ok(Ok(_)) => failures.reply(failures.too_large),
        Ok(Err(_)) | Err(_) => failures.reply(failures.internal),
    }
}

fn to_json(reply: &Reply<()>) -> String {
    serde_json::json!(reply).to_string()
}

impl Failures {
    fn reply(&self, message: &str) -> String {
        to_json(&(self.as_reply)(message.into()))
    }
}

#[cfg(test)]
mod tests {
    use heimdall_types::Backups;

    use super::*;

    /// Deleted at the end, unless the test fails.
    struct TestPhone(PathBuf, Phone);

    impl TestPhone {
        fn new(test: &str) -> Self {
            let target = std::env::current_exe().unwrap();
            let name = format!("privileged-{test}-{}", std::process::id());
            let folder = target.ancestors().nth(3).unwrap().join("tmp").join(name);
            let phone = Phone::inside(&folder);
            for folder in [&phone.saves, &phone.store] {
                std::fs::create_dir_all(folder).unwrap();
            }
            Self(folder, phone)
        }

        fn game_folder(&self, name: &str) -> PathBuf {
            let folder = self.1.saves.join(Game::Terraria.package()).join(name);
            std::fs::create_dir_all(&folder).unwrap();
            folder
        }

        fn journal(&self) -> PathBuf {
            self.1.store.join(".pending-terraria")
        }
    }

    impl Drop for TestPhone {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                std::fs::remove_dir_all(&self.0).unwrap();
            }
        }
    }

    fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Reply<T> {
        serde_json::from_str(json).unwrap()
    }

    fn ask<T: serde::de::DeserializeOwned>(phone: &Phone, request: &Request) -> Reply<T> {
        parse(&answer(phone, wire::encode(request).as_bytes()))
    }

    #[test]
    fn panic_becomes_an_error() {
        let json = reply::<Snapshot>(&READ_SAVES, || panic!("test"));
        assert_eq!(
            parse::<Snapshot>(&json),
            Reply::Error(READ_SAVES.internal.into())
        );
    }

    #[test]
    fn the_size_of_a_reply_is_limited() {
        let overhead = reply(&LIST_BACKUPS, || Reply::Ok("")).len();
        let room = MAX_REPLY_BYTES - overhead;
        let at_limit = reply(&LIST_BACKUPS, || Reply::Ok("a".repeat(room)));
        assert_eq!(at_limit.len(), MAX_REPLY_BYTES);
        let above = reply(&LIST_BACKUPS, || Reply::Ok("a".repeat(room + 1)));
        assert_eq!(above, LIST_BACKUPS.reply(LIST_BACKUPS.too_large));
    }

    #[test]
    fn a_failed_replacement_never_says_nothing_changed() {
        for failures in [RESTORE, ACCEPT, INSTALL] {
            let json = reply::<Restored>(&failures, || panic!("test"));
            assert_eq!(
                parse::<Restored>(&json),
                Reply::Unsure(failures.internal.into())
            );
            let replaced = Some("a".repeat(MAX_REPLY_BYTES));
            let json = reply(&failures, || Reply::Ok(Restored { replaced }));
            assert_eq!(
                parse::<Restored>(&json),
                Reply::Unsure(failures.too_large.into())
            );
            for text in [failures.internal, failures.too_large] {
                assert!(!text.contains("Nada foi alterado"));
            }
        }
    }

    #[test]
    fn an_argument_that_is_no_request_changes_nothing() {
        let phone = TestPhone::new("argument");
        for argument in [&b""[..], b"zz", b"7b7d"] {
            let reply = parse::<()>(&answer(&phone.1, argument));
            assert_eq!(reply, Reply::Error(NOT_UNDERSTOOD.into()));
        }
    }

    /// Half done, and without the old version of the map to go back to.
    const STUCK_RESTORE: &str = r#"{"version":1,"saveId":"terraria/Players/ada.plr",
        "makesFolder":false,"changes":[
            {"part":{"map":"a.map"},"old":{"size":1,"sha256":""},"new":null},
            {"part":"main","old":null,"new":{"size":1,"sha256":""}}]}"#;

    #[test]
    fn a_save_left_in_pieces_has_no_fingerprint() {
        let phone = TestPhone::new("catalog");
        let worlds = phone.game_folder("Worlds");
        for name in ["earth.wld", "mars.wld"] {
            std::fs::write(worlds.join(name), "world").unwrap();
        }
        let readable = || {
            let versions = settled_catalog(&phone.1).versions.into_iter();
            let whole = versions.filter(|version| version.fingerprint.is_some());
            let mut ids: Vec<_> = whole.map(|version| version.save.id).collect();
            ids.sort();
            ids
        };
        assert_eq!(readable().len(), 2);
        let journal = r#"{"version":1,"saveId":"terraria/Worlds/earth.wld","makesFolder":false,"changes":[]}"#;
        std::fs::write(phone.journal(), journal).unwrap();
        assert_eq!(readable(), ["terraria/Worlds/mars.wld"]);
    }

    #[test]
    fn a_list_that_may_be_partial_is_not_shown() {
        let phone = &TestPhone::new("partial").1;
        let busy = || {
            let saves = ask::<Snapshot>(phone, &Request::ReadSaves);
            assert!(matches!(saves, Reply::Ok(_)));
            (ask::<Backups>(phone, &Request::Backups), catalog(phone))
        };
        let (listed, compared) = alone(&phone.lock, Duration::ZERO, busy).unwrap();
        assert_eq!(listed, Reply::Error(ALREADY_RUNNING.into()));
        assert_eq!(compared, Err(ALREADY_RUNNING.into()));
    }

    #[test]
    fn a_list_waits_for_whoever_ends_soon() {
        let phone = &TestPhone::new("soon").1;
        let (held, holding) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                alone(&phone.lock, Duration::ZERO, || {
                    held.send(()).unwrap();
                    sleep(LOCK_PAUSE * 2);
                })
            });
            holding.recv().unwrap();
            let listed = ask::<Backups>(phone, &Request::Backups);
            assert!(matches!(listed, Reply::Ok(_)), "{listed:?}");
        });
    }

    #[test]
    fn a_replacement_waits_for_whoever_ends_soon() {
        let phone = &TestPhone::new("soon-write").1;
        let (held, holding) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                alone(&phone.lock, Duration::ZERO, || {
                    held.send(()).unwrap();
                    sleep(LOCK_PAUSE * 2);
                })
            });
            holding.recv().unwrap();
            let refused = restore(phone, "1");
            // The core was asked, and there is no such backup.
            assert!(
                matches!(refused, Err(RestoreFailure::Unchanged(_))),
                "{refused:?}"
            );
        });
    }

    #[test]
    fn a_restore_of_an_earlier_version_that_cannot_be_moved_reaches_the_list() {
        let phone = TestPhone::new("stuck-old");
        phone.game_folder("Players");
        let Phone {
            store, old_store, ..
        } = &phone.1;
        std::fs::create_dir(old_store).unwrap();
        std::fs::write(old_store.join(".pending-terraria"), STUCK_RESTORE).unwrap();
        std::fs::remove_dir(store).unwrap();
        std::fs::write(store, "a file of the person").unwrap();
        let interrupted = |phone: &Phone| -> Vec<_> {
            let games = read(phone).games.into_iter();
            games.filter(|g| g.interrupted).map(|g| g.game).collect()
        };
        assert_eq!(interrupted(&phone.1), [Game::Terraria]);
        let refused = restore(&phone.1, "1");
        assert!(matches!(refused, Err(RestoreFailure::Unsure(_))));
        let mut broken = phone.1.clone();
        broken.adopt = |_, _, _| panic!("test");
        assert_eq!(interrupted(&broken), [Game::Terraria]);
    }

    #[test]
    fn a_panic_while_moving_the_backups_stops_everything_but_the_saves() {
        let mut phone = TestPhone::new("adopt-panic");
        phone.1.adopt = |_, _, _| panic!("test");
        let phone = &phone.1;
        assert!(matches!(
            ask::<Snapshot>(phone, &Request::ReadSaves),
            Reply::Ok(_)
        ));
        let listed = ask::<Backups>(phone, &Request::Backups);
        assert_eq!(listed, Reply::Error(LIST_BACKUPS.internal.into()));
        assert_eq!(catalog(phone), Err(CATALOG.internal.into()));
    }

    #[test]
    fn ids_of_absurd_size_are_refused() {
        let phone = &TestPhone::new("ids").1;
        let above = "a".repeat(MAX_ID_BYTES + 1);
        assert!(is_plausible(&above[1..]));
        let unchanged = |message: &str| Err(RestoreFailure::Unchanged(message.into()));
        for id in ["", &above] {
            assert_eq!(restore(phone, id), unchanged(INVALID_ID));
            let refused = RestoreFailure::Unchanged(INVALID_SAVE.into());
            assert_eq!(accept(phone, id), Err(refused));
            assert_eq!(
                stage(phone, id).map(drop),
                Err(RestoreFailure::Unchanged(INVALID_SAVE.into()))
            );
            let save = "terraria/Worlds/x.wld";
            assert_eq!(install(phone, id, "1", None), unchanged(INVALID_SAVE));
            assert_eq!(install(phone, save, id, None), unchanged(INVALID_PARCEL));
        }
    }

    #[test]
    fn a_second_restore_is_refused_until_the_first_ends() {
        let phone = &TestPhone::new("second").1;
        let request = Request::Restore {
            backup_id: "1".into(),
        };
        let second = alone(&phone.lock, Duration::ZERO, || {
            ask::<Restored>(phone, &request)
        });
        // The first may be of this same save.
        assert_eq!(second, Ok(Reply::Unsure(ALREADY_RUNNING.into())));
        assert_eq!(alone(&phone.lock, Duration::ZERO, || 7), Ok(7));
    }

    #[test]
    fn recovery_is_skipped_while_the_lock_is_held() {
        let phone = TestPhone::new("recover");
        // The core drops a journal that says nothing, which shows it ran.
        std::fs::write(phone.journal(), "{}").unwrap();
        let skipped = alone(&phone.1.lock, Duration::ZERO, || {
            recover(&phone.1, Duration::ZERO).err()
        })
        .unwrap();
        assert_eq!(skipped, Some(Skipped::Refused(Refused::Taken)));
        assert!(phone.journal().exists());
        assert!(recover(&phone.1, Duration::ZERO).is_ok());
        assert!(!phone.journal().exists());
    }

    #[test]
    fn a_restore_still_pending_reaches_the_list() {
        let phone = TestPhone::new("pending");
        phone.game_folder("Players");
        std::fs::write(phone.journal(), STUCK_RESTORE).unwrap();

        let interrupted = || -> Vec<_> {
            let games = read(&phone.1).games;
            let games = games.into_iter().filter(|g| Game::FIRST.contains(&g.game));
            games.map(|g| (g.game, g.interrupted)).collect()
        };
        let under_way = alone(&phone.1.lock, Duration::ZERO, interrupted).unwrap();
        assert_eq!(under_way, [(Game::Stardew, false), (Game::Terraria, false)]);
        let pending = interrupted();
        assert_eq!(pending, [(Game::Stardew, false), (Game::Terraria, true)]);
    }

    /// Half of another region may be inside it, whatever its map still says.
    #[test]
    fn a_region_that_nobody_touched_is_listed_once_it_is_in_pieces() {
        let phone = TestPhone::new("region");
        let folder = phone.1.saves.join(Game::Theotown.package());
        let folder = folder.join("files/regions/tributaries");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("region.json"), r#"{"id":"a"}"#).unwrap();
        // As they come with the game.
        for (file, id, counter) in [
            ("0_0.city", "Z4uphS9uJVGhJs1o", 27),
            ("0_12.city", "IMoHpSCibuVYIWAe", 10),
            ("0_8.city", "P1aWcKuF3kXVbhMG", 19),
            ("12_0.city", "Zt8po6lLmR1GsXWS", 15),
            ("12_4.city", "lM834kXzXHHIIEmk", 7),
            ("4_12.city", "dbG4znFFQ7qwm1NC", 6),
            ("4_8.city", "78WyNacXd7a356Y9", 9),
            ("8_0.city", "5P9l86zV0ZjXMAdz", 13),
            ("8_4.city", "k5CdOarqsYmvV9pl", 12),
            ("8_8.city", "Z214Dn9DYsqeqE0k", 28),
        ] {
            let header = format!(
                r#"{{"id":"{id}","name":"a","habitants":0,"save counter":{counter},"info":{{"playtime":0}}}}"#
            );
            let length = u16::try_from(header.len()).unwrap().to_be_bytes();
            let city = [&length, header.as_bytes(), b"\x1f\x8b"].concat();
            std::fs::write(folder.join(file), city).unwrap();
        }
        let shown = || {
            let games = read(&phone.1).games.into_iter();
            let mut game = games.filter(|game| game.game == Game::Theotown);
            let game = game.next().unwrap();
            (
                game.saves.len(),
                game.untouched.len(),
                game.interrupted_saves.len(),
            )
        };
        assert_eq!(shown(), (0, 1, 0));
        assert!(settled_catalog(&phone.1).untouched[0].fingerprint.is_some());
        let journal = STUCK_RESTORE
            .replace("terraria/Players/ada.plr", "theotown/regions/tributaries")
            .replace(r#"{"map":"a.map"}"#, r#"{"inside":"1_1.city"}"#)
            .replace(r#""main""#, r#"{"inside":"2_1.city"}"#);
        std::fs::write(phone.1.store.join(".pending-theotown"), journal).unwrap();
        assert_eq!(shown(), (1, 0, 1));
        assert_eq!(settled_catalog(&phone.1).untouched[0].fingerprint, None);
    }

    #[test]
    fn old_backups_that_are_stuck_stop_everything_but_the_saves() {
        let mut phone = TestPhone::new("adopt");
        let stuck: Adopt = |_, _, _| {
            Err(Unadopted {
                games: Vec::new(),
                reason: "stuck".into(),
            })
        };
        (phone.1.adopt, phone.1.adopt_to_restore) = (stuck, stuck);
        let phone = &phone.1;
        let stuck = "stuck".to_owned();
        assert!(matches!(
            ask::<Snapshot>(phone, &Request::ReadSaves),
            Reply::Ok(_)
        ));
        let listed = ask::<Backups>(phone, &Request::Backups);
        assert_eq!(listed, Reply::Error(stuck.clone()));
        assert_eq!(catalog(phone), Err(stuck.clone()));
        let unchanged = Err(RestoreFailure::Unchanged(stuck.clone()));
        assert_eq!(stage(phone, "a"), unchanged);
        let unchanged = Err(RestoreFailure::Unchanged(stuck));
        assert_eq!(restore(phone, "a"), unchanged);
        assert_eq!(install(phone, "a", "1", None), unchanged);
    }

    #[test]
    fn what_is_in_the_new_store_is_listed_even_when_the_old_one_is_stuck() {
        let mut phone = TestPhone::new("adopt-partly");
        let world = phone.game_folder("Worlds").join("earth.wld");
        std::fs::write(world, "world").unwrap();
        let id = "terraria/Worlds/earth.wld";
        let made = backup::create(&phone.1.saves, &phone.1.store, id).unwrap();
        phone.1.adopt = |_, _, _| {
            Err(Unadopted {
                games: Vec::new(),
                reason: "stuck".into(),
            })
        };
        let Reply::Ok(listed) = ask::<Backups>(&phone.1, &Request::Backups) else {
            panic!("no list");
        };
        assert_eq!(listed.backups[0].id, made);
        assert_eq!(listed.not_moved.as_deref(), Some("stuck"));
    }

    #[test]
    fn a_save_in_pieces_is_named_until_the_person_accepts_it() {
        let phone = TestPhone::new("accept");
        let players = phone.game_folder("Players");
        std::fs::write(players.join("ada.plr"), "x").unwrap();
        // As above, with the main file still the old one.
        let old = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881";
        let old = format!(r#""main","old":{{"size":1,"sha256":"{old}"}}"#);
        let journal = STUCK_RESTORE.replace(r#""main","old":null"#, &old);
        std::fs::write(phone.journal(), journal).unwrap();
        let named = || read(&phone.1).games[1].interrupted_saves.clone();
        let ada = "terraria/Players/ada.plr";
        assert_eq!(named(), [ada]);
        let request = Request::Accept {
            save_id: ada.into(),
        };
        // Accepting asks this computer whether the game is closed.
        assert_eq!(ask::<()>(&phone.1, &request), Reply::Ok(()));
        assert_eq!(named(), [""; 0]);
        assert!(!read(&phone.1).games[1].interrupted);
        assert_eq!(std::fs::read(players.join("ada.plr")).unwrap(), b"x");
        assert_eq!(backup::list(&phone.1.store).unwrap().backups.len(), 1);
    }

    const WORLD: &str = "terraria/Worlds/earth.wld";

    impl TestPhone {
        fn with_a_world(test: &str) -> (Self, PathBuf) {
            let phone = Self::new(test);
            let world = phone.game_folder("Worlds").join("earth.wld");
            std::fs::write(&world, "first").unwrap();
            (phone, world)
        }

        fn parcels(&self, folder: &Path) -> usize {
            std::fs::read_dir(folder).map_or(0, Iterator::count)
        }
    }

    fn known(phone: &Phone) -> String {
        let versions = survey(phone).catalog.versions;
        versions[0].fingerprint.clone().unwrap()
    }

    #[test]
    fn a_version_still_in_place_is_not_copied_again() {
        let (phone, world) = TestPhone::with_a_world("unless");
        let one = known(&phone.1);
        let request = |known: &str| Request::StageUnless {
            save_id: WORLD.into(),
            known: known.into(),
        };
        let reply = ask::<Option<Parcel>>(&phone.1, &request(&one));
        assert_eq!(reply, Reply::Ok(None));
        assert_eq!(phone.parcels(&phone.1.outbox), 0);

        std::fs::write(&world, "second").unwrap();
        let reply = ask::<Option<Parcel>>(&phone.1, &request(&one));
        let Reply::Ok(Some(parcel)) = reply else {
            panic!("{reply:?}");
        };
        assert_eq!(parcel.fingerprint, known(&phone.1));
        assert_ne!(parcel.fingerprint, one);

        std::fs::remove_file(&world).unwrap();
        let reply = ask::<Option<Parcel>>(&phone.1, &request(&one));
        assert!(matches!(reply, Reply::Error(_)), "{reply:?}");
    }

    #[test]
    fn what_is_made_ahead_leaves_the_outbox_alone() {
        let (phone, _) = TestPhone::with_a_world("ahead");
        let staged = stage(&phone.1, WORLD).unwrap();
        let ahead = prepare(&phone.1, WORLD).unwrap();
        assert_eq!(ahead.fingerprint, staged.fingerprint);
        assert!(phone.1.outbox.join(&staged.id).exists());
        assert!(phone.1.ahead.join(&ahead.id).exists());
        stage(&phone.1, WORLD).unwrap();
        assert!(phone.1.ahead.join(&ahead.id).exists());
    }

    #[test]
    fn work_ahead_gives_way_to_any_other() {
        let (phone, _) = TestPhone::with_a_world("gives-way");
        let refused = alone(&phone.1.lock, Duration::ZERO, || prepare(&phone.1, WORLD));
        let taken = RestoreFailure::Unchanged(ALREADY_RUNNING.into());
        assert_eq!(refused.unwrap(), Err(taken));
        // Looking takes no lock.
        let seen = alone(&phone.1.lock, Duration::ZERO, || survey(&phone.1)).unwrap();
        assert_eq!(seen.catalog.versions.len(), 1);
        assert_eq!(phone.parcels(&phone.1.ahead), 0);
    }

    #[test]
    fn a_restore_that_finds_work_ahead_changed_nothing() {
        let phone = &TestPhone::new("restore-ahead").1;
        let request = Request::Restore {
            backup_id: "1".into(),
        };
        let refused = alone(&phone.lock, Duration::ZERO, || {
            alone(&ahead_lock(&phone.lock), Duration::ZERO, || {
                ask::<Restored>(phone, &request)
            })
        });
        assert_eq!(refused, Ok(Ok(Reply::Error(PREPARING.into()))));
    }

    #[test]
    fn work_ahead_never_settles_a_restore() {
        let (phone, world) = TestPhone::with_a_world("unsettled");
        for journal in ["{}", STUCK_RESTORE] {
            std::fs::write(phone.journal(), journal).unwrap();
            assert_eq!(survey(&phone.1).busy, [Game::Terraria]);
            let halfway = RestoreFailure::Unchanged(LEFT_HALFWAY.into());
            assert_eq!(prepare(&phone.1, WORLD), Err(halfway));
            assert_eq!(std::fs::read_to_string(phone.journal()).unwrap(), journal);
            assert_eq!(std::fs::read(&world).unwrap(), b"first");
            assert_eq!(phone.parcels(&phone.1.ahead), 0);
        }
    }

    #[test]
    fn a_panic_releases_the_lock() {
        let lock = &TestPhone::new("panic").1.lock;
        let failed = catch_unwind(|| alone::<()>(lock, Duration::ZERO, || panic!("test")));
        assert!(failed.is_err());
        assert_eq!(alone(lock, Duration::ZERO, || 7), Ok(7));
    }
}
