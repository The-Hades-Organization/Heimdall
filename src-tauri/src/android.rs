//! This phone as the ADB server that Heimdall connects to, and the pairing with it.

use std::time::Duration;

use heimdall_adb::{Doubt, Key, KeyError, KeyStore, PairError, RunError};
use heimdall_bridge::Bridge;
use serde::Deserialize;
use serde_json::json;
use tauri::{AppHandle, Manager, State, Wry};
use tokio::time::{sleep, timeout};

use crate::access::{Access, Door, Errand};
use crate::connection::private_folder;

pub const KEY_FOLDER: &str = "adb";

/// The phone says yes to a key a moment before it stores it.
const GRANT_TRIES: u32 = 3;
const GRANT_PAUSE: Duration = Duration::from_secs(1);
const GRANT_LIMIT: Duration = Duration::from_secs(15);

const NOT_PAIRED: &str = "O Heimdall ainda não está pareado com este celular. \
     Faça o pareamento e tente de novo.";
const DAMAGED_KEY: &str = "O pareamento com este celular foi danificado. \
     Pareie o Heimdall de novo e repita.";
const NO_KEY: &str = "O Heimdall não conseguiu ler ou guardar o pareamento neste celular. \
     Confira se há espaço livre e tente de novo.";
const ALREADY_PAIRING: &str = "O pareamento já está em andamento. \
     Digite o código na notificação do Heimdall.";
/// Android closes the window with the code after a failed try.
const WRONG_CODE: &str = "Código errado. Abra \"Parear com código\" de novo e digite o novo.";
const WINDOW_GONE: &str =
    "A janela com o código fechou. Abra \"Parear com código\" de novo e digite o novo.";

fn explain(error: &KeyError) -> String {
    eprintln!("adb: {error}");
    match error {
        KeyError::Damaged(_) => DAMAGED_KEY.into(),
        KeyError::Storage(_) | KeyError::Failed(_) => NO_KEY.into(),
    }
}

fn key_store(app: &AppHandle) -> Result<KeyStore, String> {
    Ok(KeyStore::new(private_folder(app)?.join(KEY_FOLDER)))
}

pub struct ThisPhone {
    app: AppHandle,
    key: Key,
}

#[derive(Deserialize)]
struct Program {
    path: String,
}

#[derive(Deserialize)]
struct Found {
    port: Option<u16>,
}

#[derive(Deserialize)]
struct Switch {
    on: bool,
}

impl ThisPhone {
    /// Fails before the first pairing. The error is ready for the person to read.
    pub fn new(app: &AppHandle) -> Result<Self, String> {
        let key = key_store(app)?.paired().map_err(|error| explain(&error))?;
        Ok(Self {
            app: app.clone(),
            key: key.ok_or(NOT_PAIRED)?,
        })
    }

    fn bridge(&self) -> State<'_, Bridge<Wry>> {
        self.app.state()
    }
}

impl Door for ThisPhone {
    async fn program(&self) -> Result<String, String> {
        let program: Program = self.bridge().call("privilegedProgram", ()).await?;
        Ok(program.path)
    }

    async fn make_boxes(&self) -> Result<(), String> {
        Ok(self.bridge().call("createBoxes", ()).await?)
    }

    async fn find_port(&self) -> Result<Option<u16>, String> {
        let found: Found = self.bridge().call("findAdb", ()).await?;
        Ok(found.port)
    }

    async fn turn_on(&self) -> bool {
        match self.bridge().call("turnOnWirelessDebugging", ()).await {
            Ok(Switch { on }) => on,
            Err(error) => {
                eprintln!("adb: turn on: {error:?}");
                false
            }
        }
    }

    async fn attempt(&self, port: u16, errand: &Errand) -> Result<String, RunError> {
        let nothing = |()| String::new();
        match errand {
            Errand::Knock => heimdall_adb::check(port, &self.key)
                .await
                .map(nothing)
                .map_err(RunError::NotStarted),
            Errand::Grant => {
                let package = &self.app.config().identifier;
                heimdall_adb::grant_secure_settings(port, &self.key, package)
                    .await
                    .map(nothing)
            }
            Errand::Run(command, limits) => {
                let output = heimdall_adb::run(port, &self.key, command, *limits).await?;
                if !output.stderr.is_empty() {
                    eprintln!("privileged: {}", output.stderr.trim_end());
                }
                String::from_utf8(output.stdout)
                    .map_err(|error| RunError::Unsure(Doubt::Unclear(error.to_string())))
            }
        }
    }
}

/// Only one at a time: there is one notification to type the code in.
#[derive(Default)]
pub struct Pairing(tokio::sync::Mutex<()>);

#[derive(Deserialize)]
struct Typed {
    port: Option<u16>,
    code: Option<String>,
}

/// The two sides of a pairing: the person with the code, and the window that shows it.
trait Desk {
    async fn ask(&self, problem: Option<&str>) -> Result<Typed, String>;
    async fn pair(&self, port: u16, code: &str) -> Result<(), PairError>;
}

struct Window<'a> {
    bridge: &'a Bridge<Wry>,
    key: &'a Key,
}

impl Desk for Window<'_> {
    async fn ask(&self, problem: Option<&str>) -> Result<Typed, String> {
        let payload = json!({ "problem": problem });
        Ok(self.bridge.call("awaitPairingCode", payload).await?)
    }

    async fn pair(&self, port: u16, code: &str) -> Result<(), PairError> {
        heimdall_adb::pair(port, self.key, code).await
    }
}

/// `false` when the person gave up. A code that does not work asks for another, which
/// comes from another window, at another port.
async fn conduct(desk: &impl Desk) -> Result<bool, String> {
    let mut problem = None;
    loop {
        let Typed {
            port: Some(port),
            code: Some(code),
        } = desk.ask(problem).await?
        else {
            return Ok(false);
        };
        let failure = match desk.pair(port, &code).await {
            Ok(()) => return Ok(true),
            Err(failure) => failure,
        };
        eprintln!("adb: pair: {failure}");
        problem = Some(match failure {
            PairError::WrongCode => WRONG_CODE,
            PairError::Unreachable(_) => WINDOW_GONE,
        });
    }
}

/// Makes the key, which takes a while. Until [`pair`] is waiting for the code the person
/// must stay in the app, or Android refuses the notification that takes it.
#[tauri::command]
pub async fn prepare_pairing(app: AppHandle) -> Result<(), String> {
    pairing_key(&app).await.map(drop)
}

/// `false` when the person gave up.
#[tauri::command]
pub async fn pair(
    app: AppHandle,
    access: State<'_, Access>,
    pairing: State<'_, Pairing>,
) -> Result<bool, String> {
    let _turn = pairing.0.try_lock().map_err(|_| ALREADY_PAIRING)?;
    let bridge = app.state::<Bridge<Wry>>();
    let result = pair_with_a_key(&app, &bridge).await;
    let is_paired = result == Ok(true);
    // Before the end of the pairing, whose service keeps Android from freezing the app.
    if is_paired {
        grant(&app, &access).await;
    }
    let payload = json!({ "paired": is_paired });
    if let Err(error) = bridge.call::<()>("endPairing", payload).await {
        eprintln!("adb: end of the pairing: {error:?}");
    }
    result
}

async fn pairing_key(app: &AppHandle) -> Result<(KeyStore, Key), String> {
    let store = key_store(app)?;
    // Making a key would hold back everything else on this thread.
    let making = tauri::async_runtime::spawn_blocking(move || {
        let key = store.for_pairing();
        (store, key)
    });
    let (store, key) = making.await.map_err(|error| {
        eprintln!("adb: key: {error}");
        NO_KEY
    })?;
    let key = key.map_err(|error| explain(&error))?;
    Ok((store, key))
}

async fn pair_with_a_key(app: &AppHandle, bridge: &Bridge<Wry>) -> Result<bool, String> {
    let (store, key) = pairing_key(app).await?;
    let is_paired = conduct(&Window { bridge, key: &key }).await?;
    if is_paired {
        store.confirm(&key).map_err(|error| explain(&error))?;
    }
    Ok(is_paired)
}

/// Without this permission the person turns on Wireless debugging by hand, so failing
/// does not undo the pairing.
async fn grant(app: &AppHandle, access: &Access) {
    let granting = async {
        let phone = ThisPhone::new(app)?;
        let mut granted = access.grant(&phone).await;
        for _ in 1..GRANT_TRIES {
            if granted.is_ok() {
                break;
            }
            sleep(GRANT_PAUSE).await;
            granted = access.grant(&phone).await;
        }
        granted
    };
    match timeout(GRANT_LIMIT, granting).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => eprintln!("adb: grant: {error}"),
        Err(_) => eprintln!("adb: grant: no answer in time"),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Types each code in turn, from a window of its own, and then gives up.
    struct Person {
        codes: Vec<&'static str>,
        problems: RefCell<Vec<Option<String>>>,
        tried: RefCell<Vec<u16>>,
    }

    impl Person {
        fn with(codes: &[&'static str]) -> Self {
            Self {
                codes: codes.to_vec(),
                problems: RefCell::default(),
                tried: RefCell::default(),
            }
        }
    }

    impl Desk for Person {
        async fn ask(&self, problem: Option<&str>) -> Result<Typed, String> {
            let mut problems = self.problems.borrow_mut();
            let code = self.codes.get(problems.len());
            let port = 40_000 + u16::try_from(problems.len()).unwrap();
            problems.push(problem.map(Into::into));
            Ok(Typed {
                port: code.map(|_| port),
                code: code.map(|code| (*code).into()),
            })
        }

        async fn pair(&self, port: u16, code: &str) -> Result<(), PairError> {
            self.tried.borrow_mut().push(port);
            match code {
                "right" => Ok(()),
                "late" => Err(PairError::Unreachable("closed".into())),
                _ => Err(PairError::WrongCode),
            }
        }
    }

    #[tokio::test]
    async fn a_code_that_fails_is_asked_again_with_the_reason_and_the_new_port() {
        let person = Person::with(&["wrong", "late", "right"]);
        assert_eq!(conduct(&person).await, Ok(true));
        let problems = person.problems.borrow();
        let problems: Vec<_> = problems.iter().map(Option::as_deref).collect();
        assert_eq!(problems, [None, Some(WRONG_CODE), Some(WINDOW_GONE)]);
        assert_eq!(*person.tried.borrow(), [40_000, 40_001, 40_002]);
    }

    #[tokio::test]
    async fn giving_up_is_no_error() {
        for codes in [&[][..], &["wrong"]] {
            assert_eq!(conduct(&Person::with(codes)).await, Ok(false));
        }
    }

    #[test]
    fn a_port_and_a_code_may_be_missing() {
        let typed: Typed = serde_json::from_str(r#"{"port":null,"code":null}"#).unwrap();
        assert_eq!((typed.port, typed.code), (None, None));
        let found: Found = serde_json::from_str(r#"{"port":40883}"#).unwrap();
        assert_eq!(found.port, Some(40_883));
    }
}
