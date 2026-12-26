//! Heimdall app: exposes what the Kotlin bridge can do to the Leptos interface.

mod connection;
mod phone;
mod presence;

use connection::Connection;
use heimdall_bridge::Bridge;
use heimdall_types::{Action, Backups, Colors, Reply, Restored, Snapshot, Status};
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
    bridge.call("status", ()).await
}

#[tauri::command]
async fn read_saves(bridge: State<'_, Bridge<Wry>>) -> Result<Snapshot, String> {
    let raw: RawReply = bridge.call("readSaves", ()).await?;
    parse_reply(&raw.json, UNREADABLE_LIST)
}

#[tauri::command]
async fn backups(bridge: State<'_, Bridge<Wry>>) -> Result<Backups, String> {
    let raw: RawReply = bridge.call("backups", ()).await?;
    parse_reply(&raw.json, UNREADABLE_LIST)
}

#[tauri::command]
async fn restore(bridge: State<'_, Bridge<Wry>>, id: String) -> Result<Restored, String> {
    let raw: RawReply = bridge
        .call("restore", serde_json::json!({ "id": id }))
        .await?;
    parse_reply(&raw.json, UNREADABLE_RESTORE)
}

#[tauri::command]
async fn colors(bridge: State<'_, Bridge<Wry>>) -> Result<Colors, String> {
    bridge.call("colors", ()).await
}

#[tauri::command]
async fn perform(bridge: State<'_, Bridge<Wry>>, action: Action) -> Result<(), String> {
    bridge.call(action.command(), ()).await
}

/// `unreadable` is what the person reads when the text is not a valid reply.
fn parse_reply<T: DeserializeOwned>(json: &str, unreadable: &str) -> Result<T, String> {
    match serde_json::from_str(json) {
        Ok(Reply::Ok(value)) => Ok(value),
        Ok(Reply::Error(message)) => Err(message),
        Err(error) => {
            eprintln!("unreadable reply from the privileged process: {error}");
            Err(unreadable.into())
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(heimdall_bridge::init())
        .manage(Connection::default())
        .setup(|app| {
            tauri::async_runtime::spawn(connection::follow_the_screen(app.handle().clone()));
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
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the app");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_reply_becomes_the_value() {
        let snapshot: Snapshot =
            parse_reply(r#"{"ok":{"takenAt":7,"games":[]}}"#, UNREADABLE_LIST).unwrap();
        assert_eq!(snapshot.taken_at, 7);
        let restored: Restored =
            parse_reply(r#"{"ok":{"replaced":"id"}}"#, UNREADABLE_RESTORE).unwrap();
        assert_eq!(restored.replaced.as_deref(), Some("id"));
    }

    #[test]
    fn error_from_the_privileged_process_reaches_the_person() {
        let reply = parse_reply::<Backups>(r#"{"error":"reason"}"#, UNREADABLE_LIST);
        assert_eq!(reply, Err("reason".into()));
    }

    #[test]
    fn truncated_reply_is_an_error() {
        let reply = parse_reply::<Restored>(r#"{"ok":{"replaced":"i"#, UNREADABLE_RESTORE);
        assert_eq!(reply, Err(UNREADABLE_RESTORE.into()));
    }
}
