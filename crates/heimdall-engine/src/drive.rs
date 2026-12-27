//! Sign-in to the Google Drive of the person, which Kotlin does. The token stays in memory,
//! and nothing here logs an answer that has it.

use heimdall_types::{DriveState, DriveTrouble};
use serde::Deserialize;
use serde_json::json;

use crate::{Engine, Host};

/// The states of `DriveCommands.kt`.
#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub(crate) enum Answer {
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
    state: DriveState,
}

impl Answer {
    pub(crate) fn token(self) -> Result<String, DriveTrouble> {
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

impl<H: Host> Engine<H> {
    /// What is known without the network.
    pub async fn drive_state(&self) -> Result<DriveState, DriveTrouble> {
        let answer: Result<Known, _> = self.host.call("driveState", ()).await;
        Ok(answer.map_err(DriveTrouble::Told)?.state)
    }

    /// Never puts anything on the screen. `refused` is a token that Drive did not take, so
    /// that the same one does not come back.
    pub async fn drive_token(&self, refused: Option<&str>) -> Result<String, DriveTrouble> {
        let refused = refused.unwrap_or_default();
        let answer: Result<Answer, _> = self
            .host
            .call("driveToken", json!({ "refused": refused }))
            .await;
        answer.map_err(DriveTrouble::Told)?.token()
    }

    /// Waits for the person on the screen of Google.
    pub async fn drive_sign_in(&self) -> Result<(), DriveTrouble> {
        let answer: Result<Answer, _> = self.host.call("driveSignIn", ()).await;
        answer.map_err(DriveTrouble::Told)?.token().map(drop)
    }

    /// Only on this phone. What is in Drive stays there.
    pub async fn drive_sign_out(&self) -> Result<(), DriveTrouble> {
        let answer: Result<(), _> = self.host.call("driveSignOut", ()).await;
        answer.map_err(DriveTrouble::Told)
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
