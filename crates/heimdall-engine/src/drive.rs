//! Sign-in to the Google Drive of the person, which Kotlin does. The token stays in memory,
//! and nothing here logs an answer that has it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use heimdall_cloud::{Account, AccountState, Shelf, ShelfError, Work};
use heimdall_types::DriveTrouble;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Host;

/// The states of `DriveCommands.kt`.
#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
enum Answer {
    SignedIn { token: String },
    NeedsPerson,
    Refused,
    NoServices,
    Offline,
    NotSetUp,
    Failed,
}

#[derive(Deserialize)]
struct Known {
    state: State,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum State {
    NoServices,
    SignedOut,
    SignedIn,
}

impl Answer {
    fn token(self) -> Result<String, DriveTrouble> {
        Err(match self {
            Self::SignedIn { token } => return Ok(token),
            Self::NeedsPerson => DriveTrouble::NeedsPerson,
            Self::Refused => DriveTrouble::Refused,
            Self::NoServices => DriveTrouble::NoServices,
            Self::Offline => DriveTrouble::Offline,
            Self::NotSetUp => DriveTrouble::NotSetUp,
            Self::Failed => DriveTrouble::Failed,
        })
    }
}

/// The calls to Kotlin, for the screen and for whoever moves the files.
pub struct GoogleAccount<H> {
    host: H,
    /// Google asked for the person the last time.
    needs_person: AtomicBool,
    /// Made from the way to the tokens, which it asks for at each call.
    shelf: OnceLock<Arc<dyn Shelf>>,
}

impl<H: Host> GoogleAccount<H> {
    /// `shelf` gets the way to the tokens.
    pub fn new<S: Shelf + 'static>(host: H, shelf: impl FnOnce(Arc<Self>) -> S) -> Arc<Self> {
        let account = Arc::new(Self {
            host,
            needs_person: AtomicBool::new(false),
            shelf: OnceLock::new(),
        });
        let shelf: Arc<dyn Shelf> = Arc::new(shelf(account.clone()));
        account.shelf.set(shelf).ok();
        account
    }

    /// What is known without the network.
    pub async fn look(&self) -> Result<AccountState, DriveTrouble> {
        let answer: Result<Known, _> = self.host.call("driveState", ()).await;
        Ok(match answer.map_err(DriveTrouble::Told)?.state {
            State::NoServices => AccountState::Unavailable,
            State::SignedOut => AccountState::SignedOut,
            State::SignedIn if self.needs_person.load(Ordering::Relaxed) => {
                AccountState::NeedsPerson
            }
            State::SignedIn => AccountState::SignedIn,
        })
    }

    /// Never puts anything on the screen. `refused` is a token that Drive did not take, so
    /// that the same one does not come back.
    pub async fn token(&self, refused: Option<&str>) -> Result<String, DriveTrouble> {
        let refused = refused.unwrap_or_default();
        self.ask("driveToken", json!({ "refused": refused })).await
    }

    /// Waits for the person on the screen of Google.
    pub async fn enter(&self) -> Result<(), DriveTrouble> {
        self.ask("driveSignIn", json!({})).await.map(drop)
    }

    /// Only on this phone. What is in Drive stays there.
    pub async fn leave(&self) -> Result<(), DriveTrouble> {
        let answer: Result<(), _> = self.host.call("driveSignOut", ()).await;
        self.needs_person.store(false, Ordering::Relaxed);
        answer.map_err(DriveTrouble::Told)
    }

    async fn ask(&self, command: &str, payload: Value) -> Result<String, DriveTrouble> {
        let answer: Result<Answer, _> = self.host.call(command, payload).await;
        let token = answer.map_err(DriveTrouble::Told)?.token();
        match token {
            Ok(_) => self.needs_person.store(false, Ordering::Relaxed),
            Err(DriveTrouble::NeedsPerson) => self.needs_person.store(true, Ordering::Relaxed),
            Err(_) => {}
        }
        token
    }
}

/// In the words of whoever moves the files.
pub fn shelf_error(trouble: DriveTrouble) -> ShelfError {
    match trouble {
        DriveTrouble::NeedsPerson | DriveTrouble::Refused => ShelfError::NeedsPerson,
        DriveTrouble::Offline => ShelfError::Offline,
        DriveTrouble::NoServices => ShelfError::Other("no Google Play services".into()),
        DriveTrouble::NotSetUp => ShelfError::Other("Google does not know this app".into()),
        DriveTrouble::Told(_) | DriveTrouble::Failed => ShelfError::Other("no token".into()),
    }
}

impl<H: Host> Account for GoogleAccount<H> {
    fn state(&self) -> Work<'_, AccountState> {
        Box::pin(async { self.look().await.map_err(shelf_error) })
    }

    fn sign_in(&self) -> Work<'_, ()> {
        Box::pin(async { self.enter().await.map_err(shelf_error) })
    }

    fn sign_out(&self) -> Work<'_, ()> {
        Box::pin(async { self.leave().await.map_err(shelf_error) })
    }

    fn shelf(&self) -> Arc<dyn Shelf> {
        // Set before anyone else has the account.
        self.shelf.get().expect("made with it").clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wrong name here is only noticed by a phone.
    #[test]
    fn kotlin_and_rust_agree_on_the_answers() {
        let kotlin = include_str!(
            "../../../nsh/android/src/main/java/dev/hades/heimdall/bridge/DriveCommands.kt"
        );
        for (state, trouble) in [
            ("needsPerson", DriveTrouble::NeedsPerson),
            ("refused", DriveTrouble::Refused),
            ("noServices", DriveTrouble::NoServices),
            ("offline", DriveTrouble::Offline),
            ("notSetUp", DriveTrouble::NotSetUp),
            ("failed", DriveTrouble::Failed),
        ] {
            assert!(kotlin.contains(&format!("= \"{state}\"")), "{state}");
            let answer: Answer = serde_json::from_value(json!({ "state": state })).unwrap();
            assert_eq!(answer.token(), Err(trouble));
        }
        let signed_in = json!({ "state": "signedIn", "token": "t" });
        let answer: Answer = serde_json::from_value(signed_in).unwrap();
        assert_eq!(answer.token(), Ok("t".into()));
        for state in ["signedIn", "signedOut", "noServices"] {
            assert!(kotlin.contains(&format!("= \"{state}\"")), "{state}");
            serde_json::from_value::<Known>(json!({ "state": state })).unwrap();
        }
        for command in ["driveState", "driveToken", "driveSignIn", "driveSignOut"] {
            assert!(kotlin.contains(&format!("fun {command}(invoke: Invoke)")));
        }
    }
}
