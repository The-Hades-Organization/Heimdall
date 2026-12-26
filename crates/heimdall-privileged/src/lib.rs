//! JNI entry point of the core, loaded in the shell uid process that Shizuku
//! creates. Does not depend on Tauri, the Activity or the WebView.

use std::fmt::Write;
use std::panic::{UnwindSafe, catch_unwind};
use std::path::Path;

use heimdall_core::saves;
use heimdall_types::{Reply, Snapshot};
use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;

/// Binder shares about 1 MB between the calls in flight of a process and
/// carries text as UTF-16. A quarter of it leaves room for the rest of the app.
const BINDER_LIMIT: usize = 256 * 1024;

const TOO_LARGE: &str = "Há saves demais para esta versão do Heimdall mostrar de uma vez. \
     Nada foi alterado. Atualize o Heimdall e tente de novo.";
const INTERNAL_FAILURE: &str = "O Heimdall falhou ao ler os saves. Nada foi alterado. \
     Tente de novo; se continuar, atualize o app.";

/// `PrivilegedCore.read(): String?`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_bridge_PrivilegedCore_read<'l>(
    env: JNIEnv<'l>,
    _class: JClass<'l>,
) -> jstring {
    let json = reply(|| saves::read(Path::new(saves::ROOT)));
    env.new_string(json)
        .map_or(std::ptr::null_mut(), JString::into_raw)
}

/// No panic may cross the JNI boundary.
fn reply(read: impl FnOnce() -> Snapshot + UnwindSafe) -> String {
    let json = catch_unwind(|| serde_json::to_string(&Reply::Ok(read())));
    match json {
        Ok(Ok(json)) => {
            let json = escape_beyond_bmp(&json);
            if json.encode_utf16().count() * size_of::<u16>() > BINDER_LIMIT {
                error(TOO_LARGE)
            } else {
                json
            }
        }
        Ok(Err(_)) | Err(_) => error(INTERNAL_FAILURE),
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
    use heimdall_types::{FolderState, Game, GameSaves, Save, SaveKind, Warning};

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
        assert_eq!(parse(&reply(|| copy)), Reply::Ok(original));
    }

    #[test]
    fn emoji_in_a_name_is_escaped_and_round_trips() {
        let original = snapshot("World 🌳");
        let copy = original.clone();
        let json = reply(|| copy);
        assert!(json.chars().all(|c| c.len_utf16() == 1));
        assert_eq!(parse(&json), Reply::Ok(original));
    }

    #[test]
    fn panic_becomes_an_error() {
        let json = reply(|| panic!("test"));
        assert_eq!(parse(&json), Reply::Error(INTERNAL_FAILURE.into()));
    }

    #[test]
    fn limit_counts_utf16_bytes() {
        let overhead = reply(|| snapshot("")).encode_utf16().count();
        let room = BINDER_LIMIT / size_of::<u16>() - overhead;
        // Same size in UTF-16, different sizes in UTF-8.
        for letter in ["a", "é"] {
            let at_limit = reply(|| snapshot(&letter.repeat(room)));
            assert!(matches!(parse(&at_limit), Reply::Ok(_)));
            let above = reply(|| snapshot(&letter.repeat(room + 1)));
            assert_eq!(parse(&above), Reply::Error(TOO_LARGE.into()));
        }
    }
}
