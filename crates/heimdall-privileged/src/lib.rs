//! JNI entry point of the core, loaded in the shell uid process that Shizuku
//! creates. Does not depend on Tauri, the Activity or the WebView.

use std::fmt::Write;
use std::io::ErrorKind;
#[cfg(target_os = "android")]
use std::os::android::net::SocketAddrExt;
#[cfg(target_os = "linux")]
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::panic::{UnwindSafe, catch_unwind};
use std::path::Path;

use heimdall_core::{backup, saves, transfer};
use heimdall_types::{Catalog, Parcel, Reply, Restored};
use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;
use serde::Serialize;

/// Binder shares about 1 MB between the calls in flight of a process and
/// carries text as UTF-16. A quarter of it leaves room for the rest of the app.
const BINDER_LIMIT: usize = 256 * 1024;

/// Far above any id in the list; the core decides which ids are valid.
const MAX_ID_BYTES: usize = 4 * 1024;

/// Abstract socket held while a save is replaced or copied to be sent. See
/// [`alone`].
const RESTORE_LOCK: &str = "dev.hades.heimdall.restore";

/// What to say when the core gives no answer that can be delivered.
struct Failures {
    too_large: &'static str,
    internal: &'static str,
}

const READ_SAVES: Failures = Failures {
    too_large: "Há saves demais para esta versão do Heimdall mostrar de uma vez. \
         Nada foi alterado. Atualize o Heimdall e tente de novo.",
    internal: "O Heimdall falhou ao ler os saves. Nada foi alterado. \
         Tente de novo; se continuar, atualize o app.",
};

const LIST_BACKUPS: Failures = Failures {
    too_large: "Há backups demais para esta versão do Heimdall mostrar de uma vez. \
         Nada foi alterado. Atualize o Heimdall e tente de novo.",
    internal: "O Heimdall falhou ao ler os backups. Nada foi alterado. \
         Tente de novo; se continuar, atualize o app.",
};

/// The failure may come after the save was replaced, so neither text denies it.
const RESTORE: Failures = Failures {
    too_large: RESTORE_UNCONFIRMED,
    internal: RESTORE_UNCONFIRMED,
};
const RESTORE_UNCONFIRMED: &str = "O Heimdall falhou durante a restauração e não sabe se ela \
     terminou. Confira o save na lista antes de abrir o jogo.";

const CATALOG: Failures = Failures {
    too_large: "Há saves demais para esta versão do Heimdall comparar de uma vez. \
         Atualize o Heimdall nos dois celulares e tente de novo.",
    internal: "O Heimdall falhou ao comparar os saves. \
         Tente de novo; se continuar, atualize o app.",
};

const STAGE: Failures = Failures {
    too_large: STAGE_FAILED,
    internal: STAGE_FAILED,
};
const STAGE_FAILED: &str = "O Heimdall falhou ao preparar o envio do save. \
     Tente de novo; se continuar, atualize o app.";

/// As in [`RESTORE`], the save may already have been replaced.
const INSTALL: Failures = Failures {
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
const LOCK_FAILED: &str = "O Heimdall não conseguiu começar. Nada foi alterado. \
     Tente de novo; se continuar, reinicie o celular.";

/// `PrivilegedCore.read(): String?`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_bridge_PrivilegedCore_read<'l>(
    env: JNIEnv<'l>,
    _class: JClass<'l>,
) -> jstring {
    let json = reply(&READ_SAVES, || {
        let root = Path::new(saves::ROOT);
        recover(RESTORE_LOCK, root, Path::new(backup::STORE));
        Ok(saves::read(root))
    });
    into_java(&env, json)
}

/// `PrivilegedCore.backups(): String?`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_bridge_PrivilegedCore_backups<'l>(
    env: JNIEnv<'l>,
    _class: JClass<'l>,
) -> jstring {
    let json = reply(&LIST_BACKUPS, || {
        let store = Path::new(backup::STORE);
        recover(RESTORE_LOCK, Path::new(saves::ROOT), store);
        backup::list(store)
    });
    into_java(&env, json)
}

/// `PrivilegedCore.restore(backupId: String): String?`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_bridge_PrivilegedCore_restore<'l>(
    mut env: JNIEnv<'l>,
    _class: JClass<'l>,
    backup_id: JString<'l>,
) -> jstring {
    let id = env.get_string(&backup_id).map(String::from).ok();
    let json = reply(&RESTORE, || restore(id.as_deref()));
    into_java(&env, json)
}

fn restore(id: Option<&str>) -> Result<Restored, String> {
    let id = id.filter(|id| is_plausible(id)).ok_or(INVALID_ID)?;
    alone(RESTORE_LOCK, || {
        backup::restore(Path::new(saves::ROOT), Path::new(backup::STORE), id)
    })
}

/// `PrivilegedCore.catalog(): String?`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_bridge_PrivilegedCore_catalog<'l>(
    env: JNIEnv<'l>,
    _class: JClass<'l>,
) -> jstring {
    let json = reply(&CATALOG, || {
        let store = Path::new(backup::STORE);
        recover(RESTORE_LOCK, Path::new(saves::ROOT), store);
        Ok(catalog(Path::new(saves::ROOT), store))
    });
    into_java(&env, json)
}

/// `PrivilegedCore.stage(saveId: String): String?`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_bridge_PrivilegedCore_stage<'l>(
    mut env: JNIEnv<'l>,
    _class: JClass<'l>,
    save_id: JString<'l>,
) -> jstring {
    let id = env.get_string(&save_id).map(String::from).ok();
    let json = reply(&STAGE, || stage(id.as_deref()));
    into_java(&env, json)
}

/// `PrivilegedCore.install(saveId: String, parcelId: String, expected: String): String?`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_bridge_PrivilegedCore_install<'l>(
    mut env: JNIEnv<'l>,
    _class: JClass<'l>,
    save_id: JString<'l>,
    parcel_id: JString<'l>,
    expected: JString<'l>,
) -> jstring {
    let save_id = env.get_string(&save_id).map(String::from).ok();
    let id = env.get_string(&parcel_id).map(String::from).ok();
    let expected = env.get_string(&expected).map(String::from).ok();
    let json = reply(&INSTALL, || {
        install(save_id.as_deref(), id.as_deref(), expected.as_deref())
    });
    into_java(&env, json)
}

/// Two versions mixed by a dead restore would look like a change to be sent.
fn catalog(root: &Path, store: &Path) -> Catalog {
    let mut catalog = transfer::catalog(root);
    for version in &mut catalog.versions {
        if !backup::is_settled(store, &version.save.id) {
            version.fingerprint = None;
        }
    }
    catalog
}

fn stage(id: Option<&str>) -> Result<Parcel, String> {
    let id = id.filter(|id| is_plausible(id)).ok_or(INVALID_SAVE)?;
    alone(RESTORE_LOCK, || {
        let root = Path::new(saves::ROOT);
        backup::settle(root, Path::new(backup::STORE), id)?;
        transfer::stage(root, Path::new(transfer::OUTBOX), id)
    })
}

/// `expected` is empty for no save. One that did not arrive is not the same.
fn install(
    save_id: Option<&str>,
    id: Option<&str>,
    expected: Option<&str>,
) -> Result<Restored, String> {
    let save_id = save_id.filter(|id| is_plausible(id)).ok_or(INVALID_SAVE)?;
    let id = id.filter(|id| is_plausible(id)).ok_or(INVALID_PARCEL)?;
    let expected = expected.ok_or(INVALID_PARCEL)?;
    alone(RESTORE_LOCK, || {
        transfer::install(
            Path::new(saves::ROOT),
            Path::new(backup::STORE),
            Path::new(transfer::INBOX),
            save_id,
            id,
            Some(expected).filter(|expected| !expected.is_empty()),
        )
    })
}

/// A restore killed halfway can leave a save in pieces, and the person may open
/// the game next. Failing, or finding a restore under way, never stops the caller.
fn recover(lock: &str, root: &Path, store: &Path) {
    match catch_unwind(|| alone(lock, || backup::recover(root, store))) {
        Ok(Ok(())) => {}
        Ok(Err(error)) => eprintln!("recover: {error}"),
        Err(_) => eprintln!("recover: panicked"),
    }
}

fn is_plausible(id: &str) -> bool {
    (1..=MAX_ID_BYTES).contains(&id.len())
}

/// Runs `work` unless another process is doing it. The work outlives the app
/// that asked for it, so a reopened app can ask for more meanwhile. The
/// system frees the socket when its owner ends, however that happens.
fn alone<T>(lock: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let held =
        SocketAddr::from_abstract_name(lock).and_then(|address| UnixListener::bind_addr(&address));
    match held {
        Ok(_held) => work(),
        Err(error) if error.kind() == ErrorKind::AddrInUse => Err(ALREADY_RUNNING.into()),
        Err(error) => {
            eprintln!("lock: {error}");
            Err(LOCK_FAILED.into())
        }
    }
}

fn into_java(env: &JNIEnv, json: String) -> jstring {
    env.new_string(json)
        .map_or(std::ptr::null_mut(), JString::into_raw)
}

/// No panic may cross the JNI boundary.
fn reply<T: Serialize>(
    failures: &Failures,
    work: impl FnOnce() -> Result<T, String> + UnwindSafe,
) -> String {
    let json = catch_unwind(|| serde_json::to_string(&work().map_or_else(Reply::Error, Reply::Ok)));
    match json {
        Ok(Ok(json)) => {
            let json = escape_beyond_bmp(&json);
            if json.encode_utf16().count() * size_of::<u16>() > BINDER_LIMIT {
                error(failures.too_large)
            } else {
                json
            }
        }
        Ok(Err(_)) | Err(_) => error(failures.internal),
    }
}

fn error(message: &str) -> String {
    serde_json::json!({ "error": message }).to_string()
}

/// Java hands emoji to Tauri in modified UTF-8, which is not valid UTF-8 and
/// crashes the app when read. Escaped, the JSON means the same and gets through.
fn escape_beyond_bmp(json: &str) -> String {
    let mut output = String::with_capacity(json.len());
    for c in json.chars() {
        if c.len_utf16() == 1 {
            output.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(output, "\\u{unit:04x}").expect("writing to a String cannot fail");
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use heimdall_types::{FolderState, Game, GameSaves, Save, SaveKind, Snapshot, Warning};

    use super::*;

    fn snapshot(name: &str) -> Snapshot {
        Snapshot {
            taken_at: 1,
            games: vec![GameSaves {
                game: Game::Terraria,
                folder: FolderState::Read,
                saves: vec![Save {
                    id: "terraria/Worlds/x.wld".into(),
                    game: Game::Terraria,
                    kind: SaveKind::World,
                    name: name.into(),
                    saved_at: 1,
                    size: 1,
                    details: None,
                    warning: Some(Warning::Incomplete),
                }],
            }],
        }
    }

    fn parse(json: &str) -> Reply<Snapshot> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn snapshot_arrives_whole() {
        let original = snapshot("Zoë's island");
        let copy = original.clone();
        assert_eq!(parse(&reply(&READ_SAVES, || Ok(copy))), Reply::Ok(original));
    }

    #[test]
    fn emoji_in_a_name_is_escaped_and_round_trips() {
        let original = snapshot("World 🌳");
        let copy = original.clone();
        let json = reply(&READ_SAVES, || Ok(copy));
        assert!(json.chars().all(|c| c.len_utf16() == 1));
        assert_eq!(parse(&json), Reply::Ok(original));
    }

    #[test]
    fn panic_becomes_an_error() {
        let json = reply::<Snapshot>(&READ_SAVES, || panic!("test"));
        assert_eq!(parse(&json), Reply::Error(READ_SAVES.internal.into()));
    }

    #[test]
    fn limit_counts_utf16_bytes() {
        let overhead = reply(&READ_SAVES, || Ok(snapshot("")))
            .encode_utf16()
            .count();
        let room = BINDER_LIMIT / size_of::<u16>() - overhead;
        // Same size in UTF-16, different sizes in UTF-8.
        for letter in ["a", "é"] {
            let at_limit = reply(&READ_SAVES, || Ok(snapshot(&letter.repeat(room))));
            assert!(matches!(parse(&at_limit), Reply::Ok(_)));
            let above = reply(&READ_SAVES, || Ok(snapshot(&letter.repeat(room + 1))));
            assert_eq!(parse(&above), Reply::Error(READ_SAVES.too_large.into()));
        }
    }

    #[test]
    fn emoji_in_an_error_from_the_core_is_escaped_too() {
        let json = reply::<Snapshot>(&LIST_BACKUPS, || Err("World 🌳".into()));
        assert!(json.chars().all(|c| c.len_utf16() == 1));
        assert_eq!(parse(&json), Reply::Error("World 🌳".into()));
    }

    #[test]
    fn a_failed_install_never_says_nothing_changed() {
        let json = reply::<Restored>(&INSTALL, || panic!("test"));
        assert_eq!(json, error(INSTALL_UNCONFIRMED));
        for text in [INSTALL.internal, INSTALL.too_large] {
            assert!(!text.contains("Nada foi alterado"));
        }
    }

    #[test]
    fn a_save_left_in_pieces_has_no_fingerprint() {
        let target = std::env::current_exe().unwrap();
        let folder = target.ancestors().nth(3).unwrap().join("tmp");
        let root = folder.join(lock_name("catalog"));
        let worlds = root.join(Game::Terraria.package()).join("Worlds");
        let store = root.join("backups");
        std::fs::create_dir_all(&worlds).unwrap();
        std::fs::create_dir_all(&store).unwrap();
        for name in ["earth.wld", "mars.wld"] {
            std::fs::write(worlds.join(name), "world").unwrap();
        }
        let readable = || {
            let versions = catalog(&root, &store).versions.into_iter();
            let whole = versions.filter(|version| version.fingerprint.is_some());
            let mut ids: Vec<_> = whole.map(|version| version.save.id).collect();
            ids.sort();
            ids
        };
        let before = readable();
        let journal = r#"{"version":1,"saveId":"terraria/Worlds/earth.wld","makesFolder":false,"changes":[]}"#;
        std::fs::write(store.join(".pending-terraria"), journal).unwrap();
        let after = readable();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(before.len(), 2);
        assert_eq!(after, ["terraria/Worlds/mars.wld"]);
    }

    #[test]
    fn a_failed_restore_never_says_nothing_changed() {
        let json = reply::<Restored>(&RESTORE, || panic!("test"));
        assert_eq!(json, error(RESTORE_UNCONFIRMED));
        for text in [RESTORE.internal, RESTORE.too_large] {
            assert!(!text.contains("Nada foi alterado"));
        }
    }

    #[test]
    fn ids_of_absurd_size_are_refused() {
        assert_eq!(restore(None), Err(INVALID_ID.into()));
        assert_eq!(restore(Some("")), Err(INVALID_ID.into()));
        let above = "a".repeat(MAX_ID_BYTES + 1);
        assert_eq!(restore(Some(&above)), Err(INVALID_ID.into()));
        assert!(is_plausible(&above[1..]));
        assert_eq!(stage(None), Err(INVALID_SAVE.into()));
        assert_eq!(stage(Some(&above)), Err(INVALID_SAVE.into()));
        let save = Some("terraria/Worlds/x.wld");
        for (save, parcel, expected, message) in [
            (save, Some(above.as_str()), Some(""), INVALID_PARCEL),
            (save, Some("1"), None, INVALID_PARCEL),
            (None, Some("1"), Some(""), INVALID_SAVE),
            (Some(above.as_str()), Some("1"), Some(""), INVALID_SAVE),
        ] {
            assert_eq!(install(save, parcel, expected), Err(message.into()));
        }
    }

    fn lock_name(test: &str) -> String {
        format!("heimdall-test-{test}-{}", std::process::id())
    }

    #[test]
    fn a_second_restore_is_refused_until_the_first_ends() {
        let lock = lock_name("second");
        let inner = alone(&lock, || {
            Ok(alone(&lock, || -> Result<(), String> {
                panic!("ran together")
            }))
        });
        assert_eq!(inner, Ok(Err(ALREADY_RUNNING.into())));
        assert_eq!(alone(&lock, || Ok(7)), Ok(7));
    }

    #[test]
    fn recovery_is_skipped_while_the_lock_is_held() {
        let target = std::env::current_exe().unwrap();
        let folder = target.ancestors().nth(3).unwrap().join("tmp");
        let store = folder.join(lock_name("recover"));
        std::fs::create_dir_all(&store).unwrap();
        // The core drops a journal that says nothing, which shows it ran.
        let journal = store.join(".pending-terraria");
        std::fs::write(&journal, "{}").unwrap();

        let lock = lock_name("recover");
        alone(&lock, || {
            recover(&lock, &folder, &store);
            Ok(())
        })
        .unwrap();
        let skipped = journal.exists();
        recover(&lock, &folder, &store);
        let ran = !journal.exists();
        std::fs::remove_dir_all(&store).unwrap();
        assert!(skipped && ran);
    }

    #[test]
    fn a_panic_releases_the_lock() {
        let lock = lock_name("panic");
        let failed = catch_unwind(|| alone::<()>(&lock, || panic!("test")));
        assert!(failed.is_err());
        assert_eq!(alone(&lock, || Ok(7)), Ok(7));
    }
}
