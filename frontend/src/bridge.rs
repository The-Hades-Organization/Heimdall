//! Calls to the app. With the `samples` feature, replies come from made-up data.

use heimdall_types::{Action, Colors, Snapshot, Status};
use leptos::prelude::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    fn invoke(command: &str, args: JsValue) -> Result<js_sys::Promise, JsValue>;
}

/// Longer than the Kotlin limits combined (binder, service and read: 83 s), so
/// its own message arrives first.
const TIMEOUT_MS: i32 = 90_000;
const OUTSIDE_APP: &str = "Abra o Heimdall no celular.";
const UNEXPECTED_REPLY: &str = "O Heimdall não entendeu a resposta. Atualize o app.";
const TOOK_TOO_LONG: &str = "A resposta demorou demais.";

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
) -> Result<T, String> {
    if !in_app() {
        return Err(OUTSIDE_APP.into());
    }
    let unexpected = |e: serde_wasm_bindgen::Error| {
        log(command, &e.into());
        UNEXPECTED_REPLY.to_owned()
    };
    let args = args
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(unexpected)?;
    let rejected = |e: JsValue| {
        e.as_string().unwrap_or_else(|| {
            log(command, &e);
            UNEXPECTED_REPLY.to_owned()
        })
    };
    let request = invoke(command, args).map_err(rejected)?;
    let reply = match timeout_ms {
        Some(ms) => with_timeout(request, ms).await,
        None => JsFuture::from(request).await,
    };
    serde_wasm_bindgen::from_value(reply.map_err(rejected)?).map_err(unexpected)
}

async fn with_timeout(request: js_sys::Promise, ms: i32) -> Result<JsValue, JsValue> {
    let mut clock = None;
    let timeout = js_sys::Promise::new(&mut |_, reject| {
        let reason = JsValue::from_str(TOOK_TOO_LONG);
        clock = window()
            .set_timeout_with_callback_and_timeout_and_arguments_1(&reject, ms, &reason)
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
    call("status", NoArgs {}, Some(TIMEOUT_MS)).await
}

pub async fn read_saves() -> Result<Snapshot, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::read_saves().await;
    }
    call("read_saves", NoArgs {}, Some(TIMEOUT_MS)).await
}

/// No timeout: a permission request waits for the user's answer.
pub async fn perform(action: Action) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        action: Action,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::perform(action).await;
    }
    call("perform", Args { action }, None).await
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
