//! Heimdall app: exposes what the Kotlin bridge can do to the Leptos interface.

use heimdall_bridge::Bridge;
use heimdall_types::{Action, Colors, Reply, Snapshot, Status};
use serde::Deserialize;
use tauri::{State, Wry};

/// JSON from the privileged process, passed along unopened by Kotlin.
#[derive(Deserialize)]
struct RawSnapshot {
    json: String,
}

#[tauri::command]
async fn status(bridge: State<'_, Bridge<Wry>>) -> Result<Status, String> {
    bridge.call("status", ()).await
}

#[tauri::command]
async fn read_saves(bridge: State<'_, Bridge<Wry>>) -> Result<Snapshot, String> {
    let raw: RawSnapshot = bridge.call("readSaves", ()).await?;
    parse_reply(&raw.json)
}

#[tauri::command]
async fn colors(bridge: State<'_, Bridge<Wry>>) -> Result<Colors, String> {
    bridge.call("colors", ()).await
}

#[tauri::command]
async fn perform(bridge: State<'_, Bridge<Wry>>, action: Action) -> Result<(), String> {
    bridge.call(action.command(), ()).await
}

fn parse_reply(json: &str) -> Result<Snapshot, String> {
    match serde_json::from_str(json) {
        Ok(Reply::Ok(snapshot)) => Ok(snapshot),
        Ok(Reply::Error(message)) => Err(message),
        Err(error) => {
            eprintln!("read_saves: unreadable reply: {error}");
            Err(
                "O Heimdall não entendeu a resposta da leitura. Atualize o app e tente de novo."
                    .into(),
            )
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(heimdall_bridge::init())
        .invoke_handler(tauri::generate_handler![
            status, read_saves, colors, perform
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the app");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_reply_becomes_a_snapshot() {
        let snapshot = parse_reply(r#"{"ok":{"takenAt":7,"games":[]}}"#).unwrap();
        assert_eq!(snapshot.taken_at, 7);
    }

    #[test]
    fn error_from_the_privileged_process_reaches_the_person() {
        assert_eq!(parse_reply(r#"{"error":"reason"}"#), Err("reason".into()));
    }

    #[test]
    fn truncated_reply_is_an_error() {
        assert!(parse_reply(r#"{"ok":{"takenAt":7"#).is_err());
    }
}
