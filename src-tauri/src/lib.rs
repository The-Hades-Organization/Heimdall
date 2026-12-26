//! Heimdall app: exposes what the Kotlin bridge can do to the Leptos interface.

mod connection;
mod copies;
mod phone;
mod presence;
mod sentences;
mod shortcuts;

use connection::Connection;
use heimdall_bridge::{Bridge, CallError};
use heimdall_types::{Action, Backups, Colors, Reply, RestoreFailure, Restored, Snapshot, Status};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tauri::{State, Wry};

const UNREADABLE_LIST: &str =
    "O Heimdall não entendeu a resposta da leitura. Atualize o app e tente de novo.";
const UNREADABLE_RESTORE: &str = "O Heimdall não entendeu a resposta da restauração e não sabe se \
     ela terminou. Confira o save na lista antes de abrir o jogo.";

/// JSON from the privileged process, passed along unopened by Kotlin.
#[derive(Deserialize)]
struct RawReply {
    json: String,
}

#[tauri::command]
async fn status(bridge: State<'_, Bridge<Wry>>) -> Result<Status, String> {
    Ok(bridge.call("status", ()).await?)
}

#[tauri::command]
async fn read_saves(bridge: State<'_, Bridge<Wry>>) -> Result<Snapshot, String> {
    let raw: RawReply = bridge.call("readSaves", ()).await?;
    parse_list(&raw.json)
}

#[tauri::command]
async fn backups(bridge: State<'_, Bridge<Wry>>) -> Result<Backups, String> {
    let raw: RawReply = bridge.call("backups", ()).await?;
    parse_list(&raw.json)
}

#[tauri::command]
async fn restore(bridge: State<'_, Bridge<Wry>>, id: String) -> Result<Restored, RestoreFailure> {
    let args = serde_json::json!({ "id": id });
    parse_restored(bridge.call("restore", args).await)
}

#[tauri::command]
async fn colors(bridge: State<'_, Bridge<Wry>>) -> Result<Colors, String> {
    Ok(bridge.call("colors", ()).await?)
}

#[tauri::command]
async fn perform(bridge: State<'_, Bridge<Wry>>, action: Action) -> Result<(), String> {
    Ok(bridge.call(action.command(), ()).await?)
}

fn parse_list<T: DeserializeOwned>(json: &str) -> Result<T, String> {
    parse_or(json, UNREADABLE_LIST)
}

/// `unreadable` is what the person reads when the text is not a valid reply.
fn parse_or<T: DeserializeOwned>(json: &str, unreadable: &str) -> Result<T, String> {
    match parse_reply(json) {
        Some(Reply::Ok(value)) => Ok(value),
        Some(Reply::Error(message) | Reply::Unsure(message)) => Err(message),
        None => Err(unreadable.into()),
    }
}

/// Kotlin only refuses before the restore begins; anything unclear may have come later.
fn parse_restored(raw: Result<RawReply, CallError>) -> Result<Restored, RestoreFailure> {
    let reply = match raw {
        Ok(raw) => parse_reply(&raw.json),
        Err(CallError::Refused(message)) => Some(Reply::Error(message)),
        Err(CallError::NoAnswer(_)) => None,
    };
    match reply {
        Some(Reply::Ok(restored)) => Ok(restored),
        Some(Reply::Error(message)) => Err(RestoreFailure::Unchanged(message)),
        Some(Reply::Unsure(message)) => Err(RestoreFailure::Unsure(message)),
        None => Err(RestoreFailure::Unsure(UNREADABLE_RESTORE.into())),
    }
}

/// `None` when the text is not a valid reply.
fn parse_reply<T: DeserializeOwned>(json: &str) -> Option<Reply<T>> {
    serde_json::from_str(json)
        .inspect_err(|error| eprintln!("unreadable reply from the privileged process: {error}"))
        .ok()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(heimdall_bridge::init())
        .manage(Connection::default())
        .manage(shortcuts::Press::default())
        .setup(|app| {
            tauri::async_runtime::spawn(connection::follow_the_screen(app.handle().clone()));
            tauri::async_runtime::spawn(shortcuts::follow_the_copies(app.handle().clone()));
            tauri::async_runtime::spawn(phone::keep_screen_on_while_copying(app.handle().clone()));
            Ok(())
        })
        .on_window_event(connection::on_window_event)
        .invoke_handler(tauri::generate_handler![
            status,
            read_saves,
            backups,
            restore,
            colors,
            perform,
            connection::link_state,
            connection::peer,
            connection::invite,
            connection::wait_for_peer,
            connection::scan_invitation,
            connection::cancel_link,
            connection::forget_peer,
            connection::compare,
            connection::sync,
            shortcuts::show_glance,
            shortcuts::shortcuts,
            shortcuts::add_tile,
            shortcuts::add_widget,
            shortcuts::take_shortcut,
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the app");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_reply_becomes_the_value() {
        let snapshot: Snapshot = parse_list(r#"{"ok":{"takenAt":7,"games":[]}}"#).unwrap();
        assert_eq!(snapshot.taken_at, 7);
        let restored = parse_restored(raw(r#"{"ok":{"replaced":"id"}}"#)).unwrap();
        assert_eq!(restored.replaced.as_deref(), Some("id"));
    }

    fn raw(json: &str) -> Result<RawReply, CallError> {
        Ok(RawReply { json: json.into() })
    }

    #[test]
    fn error_from_the_privileged_process_reaches_the_person() {
        let reply = parse_list::<Backups>(r#"{"error":"reason"}"#);
        assert_eq!(reply, Err("reason".into()));
    }

    #[test]
    fn truncated_list_is_an_error() {
        let reply = parse_list::<Backups>(r#"{"ok":{"backups":["#);
        assert_eq!(reply, Err(UNREADABLE_LIST.into()));
    }

    #[test]
    fn a_failed_restore_says_whether_the_save_may_have_changed() {
        let unchanged = Err(RestoreFailure::Unchanged("reason".into()));
        let unsure = |reason: &str| Err(RestoreFailure::Unsure(reason.into()));
        for (reply, expected) in [
            (raw(r#"{"error":"reason"}"#), unchanged.clone()),
            (Err(CallError::Refused("reason".into())), unchanged),
            (raw(r#"{"unsure":"reason"}"#), unsure("reason")),
            (raw(r#"{"ok":{"replaced":"i"#), unsure(UNREADABLE_RESTORE)),
            (
                Err(CallError::NoAnswer("x".into())),
                unsure(UNREADABLE_RESTORE),
            ),
        ] {
            assert_eq!(parse_restored(reply), expected);
        }
    }
}
