//! What an interface can ask of this phone.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use heimdall_core::transfer::AHEAD;
use heimdall_types::{
    Action, Ahead, Backups, Colors, Game, Reply, Request, RestoreFailure, Restored, Snapshot,
    Status,
};
use serde::de::{DeserializeOwned, IgnoredAny};
use tokio::time::Instant;

use crate::access::Failure;
use crate::android::ThisPhone;
use crate::{Engine, Host, background};

const UNREADABLE_LIST: &str =
    "O Heimdall não entendeu a resposta da leitura. Atualize o app e tente de novo.";
const UNREADABLE_RESTORE: &str = "O Heimdall não entendeu a resposta da restauração e não sabe se \
     ela terminou. Confira o save na lista antes de abrir o jogo.";

const UNREADABLE_ACCEPT: &str = "O Heimdall não entendeu a resposta e não sabe se terminou. \
     Atualize a lista e confira se o aviso continua.";

const NOT_NOTED: &str = "O Heimdall não conseguiu gravar os próprios dados, então não restaurou \
     nada.";

/// After losing touch with a restore, how long it may still take to begin: the program waits
/// a few seconds for its turn.
const LATE_START: Duration = Duration::from_secs(15);

const UNREADABLE_CLOSE: &str = "O Heimdall não sabe se o jogo fechou.";

impl<H: Host> Engine<H> {
    /// JSON of the `Reply` to a request, from the program with the shell uid.
    pub(crate) async fn ask(self: &Arc<Self>, request: &Request) -> Result<String, Failure> {
        let phone = ThisPhone::new(self).map_err(Failure::NotStarted)?;
        let asked = Instant::now();
        let answer = self.access.ask(&phone, request).await;
        self.hear(request, asked, &answer);
        answer
    }

    /// A restore that nobody saw the end of surely is over once the program does what it
    /// only does alone.
    pub(crate) fn hear(
        self: &Arc<Self>,
        request: &Request,
        asked: Instant,
        answer: &Result<String, Failure>,
    ) {
        let Some(unsure) = self.unsure_restore() else {
            return;
        };
        let is_alone = matches!(request, Request::Catalog | Request::Backups);
        let is_ok = || {
            let reply = answer.as_ref().ok().and_then(|json| parse_reply(json));
            matches!(reply, Some(Reply::Ok(IgnoredAny)))
        };
        if is_alone && asked >= unsure + LATE_START && is_ok() {
            let engine = self.clone();
            // Whoever asked does not wait for it.
            self.host.runtime().spawn(async move {
                let _turn = engine.restore_turn().await;
                // Another restore may have come first, and it is about that one now.
                if engine.unsure_restore() == Some(unsure) {
                    engine.after_restoring().await;
                }
            });
        }
    }

    /// Not being connected is an answer, not an error.
    pub async fn status(self: &Arc<Self>) -> Result<Status, String> {
        let mut status: Status = self.host.call("status", ()).await?;
        let phone = match ThisPhone::new(self) {
            Ok(phone) => phone,
            Err(reason) => {
                eprintln!("status: {reason}");
                return Ok(status);
            }
        };
        status.access.paired = true;
        status.access.connected = self.access.check(&phone).await;
        if status.access.connected {
            // It may have been turned on just now.
            status.wireless_debugging = Some(true);
            return Ok(status);
        }
        // The check may have turned it on too, and the reason shown depends on it.
        let access = status.access;
        let status: Status = self.host.call("status", ()).await?;
        Ok(Status { access, ..status })
    }

    pub async fn read_saves(self: &Arc<Self>) -> Result<Snapshot, String> {
        parse_list(&self.ask(&Request::ReadSaves).await?)
    }

    pub async fn backups(self: &Arc<Self>) -> Result<Backups, String> {
        parse_list(&self.ask(&Request::Backups).await?)
    }

    pub async fn restore(self: &Arc<Self>, id: String) -> Result<Restored, RestoreFailure> {
        let engine = self.clone();
        let request = Request::Restore { backup_id: id };
        let work = async move {
            let turn = engine.restore_turn().await;
            if let Err(reason) = engine.before_restoring().await {
                eprintln!("history: {reason}");
                return Err(Failure::NotStarted(format!("{NOT_NOTED} {reason}")));
            }
            let answer = engine.ask(&request).await;
            let reply = answer.as_ref().ok().and_then(|json| parse_reply(json));
            // Or the program may still be at it.
            let is_over = match reply {
                Some(Reply::<Restored>::Ok(_)) => true,
                // This one is, and an earlier one may not be.
                Some(Reply::Error(_) | Reply::GameOpen { .. }) => engine.unsure_restore().is_none(),
                Some(Reply::Unsure(_)) => false,
                None => {
                    let is_over = matches!(answer, Err(Failure::NotStarted(_)));
                    is_over && engine.unsure_restore().is_none()
                }
            };
            if !is_over {
                engine.doubt_restore();
            } else {
                let engine = engine.clone();
                let runtime = engine.host.runtime();
                // The person does not wait for it.
                runtime.spawn(async move {
                    engine.after_restoring().await;
                    drop(turn);
                });
            }
            answer
        };
        parse_restored(self.own(work).await)
    }

    /// The person says that a save left in pieces is good.
    pub async fn accept(self: &Arc<Self>, id: String) -> Result<(), RestoreFailure> {
        let engine = self.clone();
        let request = Request::Accept { save_id: id };
        let answer = self.own(async move { engine.ask(&request).await }).await;
        parse_change(answer, UNREADABLE_ACCEPT)
    }

    /// Only for a tap of the person who was told what may be lost: nothing else here asks
    /// for it.
    pub async fn close_game(self: &Arc<Self>, game: Game) -> Result<(), String> {
        let engine = self.clone();
        let request = Request::CloseGame { game };
        let answer = self.own(async move { engine.ask(&request).await }).await;
        parse_or(&answer?, UNREADABLE_CLOSE)
    }

    /// Whether the person lets Heimdall work with the app closed.
    pub async fn works_ahead(&self) -> Result<Ahead, String> {
        self.host.call("worksAhead", ()).await
    }

    pub async fn set_works_ahead(&self, on: bool, sends: bool) -> Result<(), String> {
        let payload = serde_json::json!({ "on": on, "sends": on && sends });
        self.host.call::<()>("setWorksAhead", payload).await?;
        if !on {
            background::forget(&self.host.private_folder()?, Path::new(AHEAD));
        }
        Ok(())
    }

    pub async fn colors(&self) -> Result<Colors, String> {
        self.host.call("colors", ()).await
    }

    pub async fn perform(&self, action: Action) -> Result<(), String> {
        let game = match action {
            Action::OpenGameInfo(game) => Some(game),
            Action::OpenAboutPhone | Action::OpenWirelessDebugging => None,
        };
        let payload = serde_json::json!({ "game": game });
        self.host.call(action.command(), payload).await
    }
}

pub fn parse_list<T: DeserializeOwned>(json: &str) -> Result<T, String> {
    parse_or(json, UNREADABLE_LIST)
}

/// `unreadable` is what the person reads when the text is not a valid reply.
pub fn parse_or<T: DeserializeOwned>(json: &str, unreadable: &str) -> Result<T, String> {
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
        .inspect_err(|error| {
            // Not the error itself, which may quote the name of a save.
            let (kind, column) = (error.classify(), error.column());
            eprintln!("unreadable reply from the privileged program: {kind:?} at {column}");
        })
        .ok()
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
