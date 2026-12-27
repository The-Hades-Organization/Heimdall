//! Heimdall app: what the Leptos interface can ask of this phone.

mod access;
mod android;
#[cfg_attr(not(target_os = "android"), allow(dead_code))] // Called from Kotlin.
mod background;
mod connection;
mod copies;
mod phone;
mod presence;
mod sentences;
mod shortcuts;

use std::path::Path;

use access::{Access, Failure};
use android::{Pairing, ThisPhone};
use connection::Connection;
use heimdall_bridge::Bridge;
use heimdall_core::transfer::AHEAD;
use heimdall_types::{
    Action, Ahead, Backups, Colors, Game, Reply, Request, RestoreFailure, Restored, Snapshot,
    Status,
};
use serde::de::DeserializeOwned;
use tauri::{AppHandle, Manager, State, Wry};

const UNREADABLE_LIST: &str =
    "O Heimdall não entendeu a resposta da leitura. Atualize o app e tente de novo.";
const UNREADABLE_RESTORE: &str = "O Heimdall não entendeu a resposta da restauração e não sabe se \
     ela terminou. Confira o save na lista antes de abrir o jogo.";

const UNREADABLE_ACCEPT: &str = "O Heimdall não entendeu a resposta e não sabe se terminou. \
     Atualize a lista e confira se o aviso continua.";

const UNREADABLE_CLOSE: &str = "O Heimdall não sabe se o jogo fechou.";

/// JSON of the `Reply` to a request, from the program with the shell uid.
async fn ask(app: &AppHandle, request: &Request) -> Result<String, Failure> {
    let phone = ThisPhone::new(app).map_err(Failure::NotStarted)?;
    app.state::<Access>().ask(&phone, request).await
}

/// Not being connected is an answer, not an error.
#[tauri::command]
async fn status(app: AppHandle, bridge: State<'_, Bridge<Wry>>) -> Result<Status, String> {
    let mut status: Status = bridge.call("status", ()).await?;
    let phone = match ThisPhone::new(&app) {
        Ok(phone) => phone,
        Err(reason) => {
            eprintln!("status: {reason}");
            return Ok(status);
        }
    };
    status.access.paired = true;
    status.access.connected = app.state::<Access>().check(&phone).await;
    if status.access.connected {
        // It may have been turned on just now.
        status.wireless_debugging = Some(true);
        return Ok(status);
    }
    // The check may have turned it on too, and the reason shown depends on it.
    let access = status.access;
    let status: Status = bridge.call("status", ()).await?;
    Ok(Status { access, ..status })
}

#[tauri::command]
async fn read_saves(app: AppHandle) -> Result<Snapshot, String> {
    parse_list(&ask(&app, &Request::ReadSaves).await?)
}

#[tauri::command]
async fn backups(app: AppHandle) -> Result<Backups, String> {
    parse_list(&ask(&app, &Request::Backups).await?)
}

#[tauri::command]
async fn restore(app: AppHandle, id: String) -> Result<Restored, RestoreFailure> {
    parse_restored(ask(&app, &Request::Restore { backup_id: id }).await)
}

/// The person says that a save left in pieces is good.
#[tauri::command]
async fn accept(app: AppHandle, id: String) -> Result<(), RestoreFailure> {
    let answer = ask(&app, &Request::Accept { save_id: id }).await;
    parse_change(answer, UNREADABLE_ACCEPT)
}

/// Only for a tap of the person who was told what may be lost: nothing else here asks
/// for it.
#[tauri::command]
async fn close_game(app: AppHandle, game: Game) -> Result<(), String> {
    parse_or(
        &ask(&app, &Request::CloseGame { game }).await?,
        UNREADABLE_CLOSE,
    )
}

/// Whether the person lets Heimdall work with the app closed.
#[tauri::command]
async fn works_ahead(bridge: State<'_, Bridge<Wry>>) -> Result<Ahead, String> {
    Ok(bridge.call("worksAhead", ()).await?)
}

#[tauri::command]
async fn set_works_ahead(
    app: AppHandle,
    bridge: State<'_, Bridge<Wry>>,
    on: bool,
    sends: bool,
) -> Result<(), String> {
    let payload = serde_json::json!({ "on": on, "sends": on && sends });
    bridge.call::<()>("setWorksAhead", payload).await?;
    if !on {
        background::forget(&connection::private_folder(&app)?, Path::new(AHEAD));
    }
    Ok(())
}

#[tauri::command]
async fn colors(bridge: State<'_, Bridge<Wry>>) -> Result<Colors, String> {
    Ok(bridge.call("colors", ()).await?)
}

#[tauri::command]
async fn perform(bridge: State<'_, Bridge<Wry>>, action: Action) -> Result<(), String> {
    let game = match action {
        Action::OpenGameInfo(game) => Some(game),
        Action::OpenAboutPhone | Action::OpenWirelessDebugging => None,
    };
    let payload = serde_json::json!({ "game": game });
    Ok(bridge.call(action.command(), payload).await?)
}

fn parse_list<T: DeserializeOwned>(json: &str) -> Result<T, String> {
    parse_or(json, UNREADABLE_LIST)
}

/// `unreadable` is what the person reads when the text is not a valid reply.
fn parse_or<T: DeserializeOwned>(json: &str, unreadable: &str) -> Result<T, String> {
    match parse_reply(json) {
        Some(Reply::Ok(value)) => Ok(value),
        Some(
            Reply::Error(message)
            | Reply::Unsure(message)
            | Reply::GameOpen {
                reason: message, ..
            },
        ) => Err(message),
        None => Err(unreadable.into()),
    }
}

fn parse_restored(json: Result<String, Failure>) -> Result<Restored, RestoreFailure> {
    parse_change(json, UNREADABLE_RESTORE)
}

/// For what may change a save. `unreadable` is as in [`parse_or`].
fn parse_change<T: DeserializeOwned>(
    json: Result<String, Failure>,
    unreadable: &str,
) -> Result<T, RestoreFailure> {
    let json = json.map_err(|failure| match failure {
        Failure::NotStarted(message) => RestoreFailure::Unchanged(message),
        Failure::Unsure(message) => RestoreFailure::Unsure(message),
    })?;
    match parse_reply(&json) {
        Some(Reply::Ok(value)) => Ok(value),
        Some(Reply::Error(message)) => Err(RestoreFailure::Unchanged(message)),
        Some(Reply::Unsure(message)) => Err(RestoreFailure::Unsure(message)),
        Some(Reply::GameOpen { game, reason }) => Err(RestoreFailure::GameOpen { game, reason }),
        None => Err(RestoreFailure::Unsure(unreadable.into())),
    }
}

/// `None` when the text is not a valid reply.
fn parse_reply<T: DeserializeOwned>(json: &str) -> Option<Reply<T>> {
    serde_json::from_str(json)
        .inspect_err(|error| eprintln!("unreadable reply from the privileged program: {error}"))
        .ok()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(heimdall_bridge::init())
        .manage(Connection::default())
        .manage(Access::default())
        .manage(phone::OpenHere::default())
        .manage(Pairing::default())
        .manage(shortcuts::Press::default())
        .manage(shortcuts::LastList::default())
        .setup(|app| {
            tauri::async_runtime::spawn(connection::follow_the_screen(app.handle().clone()));
            tauri::async_runtime::spawn(shortcuts::follow_the_copies(app.handle().clone()));
            tauri::async_runtime::spawn(phone::keep_screen_on_while_copying(app.handle().clone()));
            Ok(())
        })
        .on_window_event(connection::on_window_event)
        .invoke_handler(tauri::generate_handler![
            status,
            android::prepare_pairing,
            android::pair,
            read_saves,
            backups,
            restore,
            accept,
            close_game,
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
            connection::arrivals,
            connection::use_arrival,
            connection::drop_arrival,
            shortcuts::show_glance,
            shortcuts::keep_list,
            shortcuts::shortcuts,
            shortcuts::add_tile,
            shortcuts::add_widget,
            shortcuts::take_shortcut,
            works_ahead,
            set_works_ahead,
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

    fn raw(json: &str) -> Result<String, Failure> {
        Ok(json.into())
    }

    #[test]
    fn error_from_the_privileged_program_reaches_the_person() {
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
            (Err(Failure::NotStarted("reason".into())), unchanged),
            (raw(r#"{"unsure":"reason"}"#), unsure("reason")),
            (raw(r#"{"ok":{"replaced":"i"#), unsure(UNREADABLE_RESTORE)),
            (Err(Failure::Unsure("reason".into())), unsure("reason")),
        ] {
            assert_eq!(parse_restored(reply), expected);
        }
    }

    #[test]
    fn an_accepted_save_has_nothing_to_tell() {
        let parse = |json| parse_change::<()>(raw(json), UNREADABLE_ACCEPT);
        assert_eq!(parse(r#"{"ok":null}"#), Ok(()));
        let unsure = RestoreFailure::Unsure(UNREADABLE_ACCEPT.into());
        assert_eq!(parse(r#"{"ok"#), Err(unsure));
    }
}
