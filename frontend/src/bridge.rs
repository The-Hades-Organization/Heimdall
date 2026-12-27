//! Calls to the app. With the `samples` feature, replies come from made-up data.

pub mod ahead;
pub mod arrivals;
pub mod link;
pub mod shortcuts;

use heimdall_types::{Action, Backups, Colors, Game, RestoreFailure, Restored, Snapshot, Status};
use leptos::prelude::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    fn invoke(command: &str, args: JsValue) -> Result<js_sys::Promise, JsValue>;
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], js_name = listen, catch)]
    fn listen(event: &str, handler: &js_sys::Function) -> Result<js_sys::Promise, JsValue>;
}

/// Longer than the limits of the app itself (120 s for the program, plus connecting), so
/// its own message arrives first.
const TIMEOUT_MS: i32 = 150_000;
/// The same for a restore, which the app limits to 180 s, plus connecting.
const RESTORE_TIMEOUT_MS: i32 = 240_000;
const OUTSIDE_APP: &str = "Abra o Heimdall no celular.";
const UNEXPECTED_REPLY: &str = "O Heimdall não entendeu a resposta. Atualize o app.";
const TOOK_TOO_LONG: &str = "A resposta demorou demais.";
const RESTORE_UNKNOWN: &str = "O Heimdall ficou sem resposta e não sabe se a restauração terminou. Confira o save na lista antes de abrir o jogo.";
const ACCEPT_UNKNOWN: &str = "O Heimdall ficou sem resposta e não sabe se terminou. Atualize a lista e confira se o aviso continua.";

enum CallError {
    /// The error of the command, in the shape it has in the app.
    Refused(JsValue),
    Outside,
    Unexpected,
    TimedOut,
}

impl CallError {
    /// For the log.
    fn describe(&self) -> JsValue {
        match self {
            Self::Refused(reason) => reason.clone(),
            Self::Outside => "outside the app".into(),
            Self::Unexpected => "unexpected reply".into(),
            Self::TimedOut => "timed out".into(),
        }
    }
}

impl From<CallError> for String {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Refused(reason) => reason.as_string().unwrap_or_else(|| {
                log("unexpected error", &reason);
                UNEXPECTED_REPLY.into()
            }),
            CallError::Outside => OUTSIDE_APP.into(),
            CallError::Unexpected => UNEXPECTED_REPLY.into(),
            CallError::TimedOut => TOOK_TOO_LONG.into(),
        }
    }
}

/// Without a clear answer, the save may or may not have changed.
fn change_failure(error: CallError, unknown: &str) -> RestoreFailure {
    let unknown = || RestoreFailure::Unsure(unknown.into());
    match error {
        CallError::Refused(reason) => serde_wasm_bindgen::from_value(reason.clone())
            .unwrap_or_else(|_| {
                log("change of a save", &reason);
                unknown()
            }),
        CallError::Outside => RestoreFailure::Unchanged(OUTSIDE_APP.into()),
        CallError::Unexpected | CallError::TimedOut => unknown(),
    }
}

fn in_app() -> bool {
    js_sys::Reflect::has(&window(), &"__TAURI__".into()).unwrap_or(false)
}

fn log(command: &str, error: &JsValue) {
    web_sys::console::error_2(&format!("heimdall: {command}").into(), error);
}

async fn call<T: DeserializeOwned>(
    command: &str,
    args: impl Serialize,
    timeout_ms: Option<i32>,
) -> Result<T, CallError> {
    if !in_app() {
        return Err(CallError::Outside);
    }
    let unexpected = |e: serde_wasm_bindgen::Error| {
        log(command, &e.into());
        CallError::Unexpected
    };
    let args = args
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(unexpected)?;
    let rejected = |e: JsValue| {
        if e.is_undefined() {
            CallError::TimedOut
        } else {
            CallError::Refused(e)
        }
    };
    let request = invoke(command, args).map_err(rejected)?;
    let reply = match timeout_ms {
        Some(ms) => with_timeout(request, ms).await,
        None => JsFuture::from(request).await,
    };
    serde_wasm_bindgen::from_value(reply.map_err(rejected)?).map_err(unexpected)
}

/// Listens for as long as the app is open.
async fn subscribe(event: &str, handler: Closure<dyn FnMut(JsValue)>) {
    let listening = match listen(event, handler.as_ref().unchecked_ref()) {
        Ok(promise) => JsFuture::from(promise).await,
        Err(error) => Err(error),
    };
    if let Err(error) = listening {
        log(event, &error);
    }
    handler.forget();
}

/// Rejects with `undefined` when the time runs out, which the app never does.
async fn with_timeout(request: js_sys::Promise, ms: i32) -> Result<JsValue, JsValue> {
    let mut clock = None;
    let timeout = js_sys::Promise::new(&mut |_, reject| {
        clock = window()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&reject, ms)
            .ok();
    });
    let race_promise = js_sys::Promise::race(&js_sys::Array::of2(&request, &timeout));
    let reply = JsFuture::from(race_promise).await;
    if let Some(clock) = clock {
        window().clear_timeout_with_handle(clock);
    }
    reply
}

#[derive(Serialize)]
struct NoArgs {}

pub async fn status() -> Result<Status, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::status().await;
    }
    Ok(call("status", NoArgs {}, Some(TIMEOUT_MS)).await?)
}

pub async fn read_saves() -> Result<Snapshot, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::read_saves().await;
    }
    Ok(call("read_saves", NoArgs {}, Some(TIMEOUT_MS)).await?)
}

/// Newest copy first.
pub async fn backups() -> Result<Backups, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::backups().await.map(|backups| Backups {
            backups,
            left_behind: crate::samples::left_behind(),
            not_moved: None,
        });
    }
    Ok(call("backups", NoArgs {}, Some(TIMEOUT_MS)).await?)
}

pub async fn restore(id: String) -> Result<Restored, RestoreFailure> {
    #[derive(Serialize)]
    struct Args {
        id: String,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::restore(id).await;
    }
    call("restore", Args { id }, Some(RESTORE_TIMEOUT_MS))
        .await
        .map_err(|error| change_failure(error, RESTORE_UNKNOWN))
}

/// The person says that the save `id`, left in pieces, is good.
pub async fn accept(id: String) -> Result<(), RestoreFailure> {
    #[derive(Serialize)]
    struct Args {
        id: String,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::accept().await;
    }
    call("accept", Args { id }, Some(RESTORE_TIMEOUT_MS))
        .await
        .map_err(|error| change_failure(error, ACCEPT_UNKNOWN))
}

/// Stops a game of this phone. Only after the person confirmed it.
pub async fn close_game(game: Game) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        game: Game,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::close_game(game).await;
    }
    Ok(call("close_game", Args { game }, Some(TIMEOUT_MS)).await?)
}

/// The person must not leave the app before this ends.
pub async fn prepare_pairing() -> Result<(), String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return Ok(());
    }
    Ok(call("prepare_pairing", NoArgs {}, None).await?)
}

/// Pairs with the Android of this phone. `false` when the person gave up.
///
/// No timeout: the code comes from the person, and the app sets the limit.
pub async fn pair() -> Result<bool, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::pair().await;
    }
    Ok(call("pair", NoArgs {}, None).await?)
}

/// No timeout: Android may ask the person something before it answers.
pub async fn perform(action: Action) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        action: Action,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::perform(action).await;
    }
    Ok(call("perform", Args { action }, None).await?)
}

/// Puts Android's dynamic colors on top of the CSS fallbacks.
pub async fn apply_colors() {
    if !in_app() {
        return;
    }
    // Without the system colors the fallbacks apply; `call` already logged the reason.
    let Ok(colors) = call::<Colors>("colors", NoArgs {}, Some(TIMEOUT_MS)).await else {
        return;
    };
    // Through the CSSOM, because Tauri's CSP may block a <style> tag.
    let Some(root) = root() else { return };
    for (theme, roles) in [("light", colors.light), ("dark", colors.dark)] {
        for (role, color) in roles {
            // A color rejected by the CSSOM leaves that role's fallback in place.
            root.style()
                .set_property(&format!("--{theme}-{role}"), &color)
                .ok();
        }
    }
}

pub fn root() -> Option<web_sys::HtmlElement> {
    document()
        .document_element()
        .and_then(|e| e.dyn_into().ok())
}
