//! Sign-in to the Google Drive of the person, which Kotlin does. The token stays in memory,
//! and nothing here logs an answer that has it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use heimdall_cloud::{Account, AccountState, Shelf, ShelfError, Work};
use heimdall_drive::{DriveShelf, Token, Tokens};
use heimdall_types::DriveTrouble;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout};

use heimdall_engine::Host;
use heimdall_engine::auto::Errand;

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
    fn token(self) -> Result<Token, DriveTrouble> {
        Err(match self {
            Self::SignedIn { token } => return Ok(Token::new(token)),
            Self::NeedsPerson => DriveTrouble::NeedsPerson,
            Self::Refused => DriveTrouble::Refused,
            Self::NoServices => DriveTrouble::NoServices,
            Self::Offline => DriveTrouble::Offline,
            Self::NotSetUp => DriveTrouble::NotSetUp,
            Self::Failed => DriveTrouble::Failed,
        })
    }
}

/// A token lasts an hour, and Play services give the same one again until near its end.
const FRESH: Duration = Duration::from_secs(5 * 60);

/// For what waits for the network and not for a person.
const NO_SCREEN_LIMIT: Duration = Duration::from_secs(30);

/// The calls to Kotlin, for the screen and for whoever moves the files.
pub struct GoogleAccount<H> {
    host: H,
    /// The last token and when it came. Only in memory.
    token: Mutex<Option<(Token, Instant)>>,
    /// Google asked for the person the last time.
    needs_person: AtomicBool,
}

impl<H: Host> GoogleAccount<H> {
    pub fn new(host: H) -> Arc<Self> {
        Arc::new(Self {
            host,
            token: Mutex::default(),
            needs_person: AtomicBool::new(false),
        })
    }

    fn keep(&self, token: Option<&Token>) {
        let mut kept = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        *kept = token.map(|token| (token.clone(), Instant::now()));
    }

    fn kept(&self) -> Option<Token> {
        let kept = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        let (token, since) = kept.as_ref()?;
        (since.elapsed() < FRESH).then(|| token.clone())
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
    async fn fetch(&self, refused: &str) -> Result<Token, DriveTrouble> {
        let answer = self.ask("driveToken", json!({ "refused": refused }));
        let answer = timeout(NO_SCREEN_LIMIT, answer).await;
        answer.unwrap_or(Err(DriveTrouble::Offline))
    }

    /// Waits for the person on the screen of Google.
    pub async fn enter(&self) -> Result<(), DriveTrouble> {
        self.ask("driveSignIn", json!({})).await.map(drop)
    }

    /// Only on this phone. What is in Drive stays there.
    pub async fn leave(&self) -> Result<(), DriveTrouble> {
        self.keep(None);
        let answer: Result<(), _> = self.host.call("driveSignOut", ()).await;
        // One may have been on its way.
        self.keep(None);
        self.needs_person.store(false, Ordering::Relaxed);
        answer.map_err(DriveTrouble::Told)
    }

    async fn ask(&self, command: &str, payload: Value) -> Result<Token, DriveTrouble> {
        let answer: Result<Answer, _> = self.host.call(command, payload).await;
        let token = answer.map_err(DriveTrouble::Told)?.token();
        self.keep(token.as_ref().ok());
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

impl<H: Host> Tokens for GoogleAccount<H> {
    fn token(&self) -> Work<'_, Token> {
        Box::pin(async {
            match self.kept() {
                Some(token) => Ok(token),
                None => self.fetch("").await.map_err(shelf_error),
            }
        })
    }

    fn renew<'a>(&'a self, refused: &'a Token) -> Work<'a, Token> {
        Box::pin(async { self.fetch(refused.expose()).await.map_err(shelf_error) })
    }
}

/// For the engine: the account, and the shelf that its tokens open.
pub struct GoogleDrive<H> {
    account: Arc<GoogleAccount<H>>,
    shelf: Arc<dyn Shelf>,
}

impl<H: Host> GoogleDrive<H> {
    pub fn new(account: Arc<GoogleAccount<H>>) -> Arc<Self> {
        let shelf = Arc::new(DriveShelf::new(account.clone()));
        Arc::new(Self { account, shelf })
    }
}

impl<H: Host> Account for GoogleDrive<H> {
    fn state(&self) -> Work<'_, AccountState> {
        Box::pin(async { self.account.look().await.map_err(shelf_error) })
    }

    fn sign_in(&self) -> Work<'_, ()> {
        Box::pin(async { self.account.enter().await.map_err(shelf_error) })
    }

    fn sign_out(&self) -> Work<'_, ()> {
        Box::pin(async { self.account.leave().await.map_err(shelf_error) })
    }

    fn shelf(&self) -> Arc<dyn Shelf> {
        self.shelf.clone()
    }
}

/// The answer to `driveToken`, for a run with the app closed. It cannot ask for another.
struct Given(Result<Token, DriveTrouble>);

impl Tokens for Given {
    fn token(&self) -> Work<'_, Token> {
        Box::pin(async { self.0.clone().map_err(shelf_error) })
    }

    fn renew<'a>(&'a self, _refused: &'a Token) -> Work<'a, Token> {
        Box::pin(async { Err(ShelfError::Other("the token was refused".into())) })
    }
}

/// What `DriveSender.kt` asks for. `answer` is what `driveToken` told. Returns what to write
/// in the log.
pub async fn send_with_app_closed(errand: String, answer: String) -> String {
    // The errors of the parser may have the token inside.
    let answer = serde_json::from_str::<Answer>(&answer).unwrap_or(Answer::Failed);
    let errand: Errand = match serde_json::from_str(&errand) {
        Ok(errand) => errand,
        Err(error) => return error.to_string(),
    };
    let shelf = Arc::new(DriveShelf::new(Arc::new(Given(answer.token()))));
    format!("{:?}", heimdall_engine::auto::run(&errand, shelf).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wrong name here is only noticed by a phone.
    #[test]
    fn kotlin_and_rust_agree_on_the_answers() {
        let kotlin =
            include_str!("../../android/src/main/java/dev/hades/heimdall/bridge/DriveCommands.kt");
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
            assert_eq!(answer.token().err(), Some(trouble));
        }
        let signed_in = json!({ "state": "signedIn", "token": "t" });
        let answer: Answer = serde_json::from_value(signed_in).unwrap();
        assert_eq!(answer.token().unwrap().expose(), "t");
        for state in ["signedIn", "signedOut", "noServices"] {
            assert!(kotlin.contains(&format!("= \"{state}\"")), "{state}");
            serde_json::from_value::<Known>(json!({ "state": state })).unwrap();
        }
        for command in [
            "driveState",
            "driveToken",
            "driveSignIn",
            "driveSignOut",
            "driveAuto",
            "setDriveAuto",
        ] {
            assert!(kotlin.contains(&format!("fun {command}(invoke: Invoke)")));
        }
    }

    #[tokio::test]
    async fn the_log_of_a_run_never_has_the_token() {
        let folder = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.tmp/heimdall-host-tests")
            .join(format!("{}-closed", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let errand = json!({
            "folder": folder, "program": "/p", "port": 1, "name": "Ana", "sends": false,
        });
        for answer in [
            json!({ "state": "signedIn", "token": "ya29.secret" }),
            json!({ "state": "ya29.secret" }),
        ] {
            let told = send_with_app_closed(errand.to_string(), answer.to_string()).await;
            assert!(told.contains("not paired"), "{told}");
            assert!(!told.contains("secret"));
        }
        let kotlin =
            include_str!("../../android/src/main/java/dev/hades/heimdall/bridge/DriveSender.kt");
        assert!(kotlin.contains("external fun send("));
        let native = "fn Java_dev_hades_heimdall_bridge_DriveSender_send(";
        assert!(include_str!("../../src/bridge.rs").contains(native));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
