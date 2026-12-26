//! Calls about the other phone.

use std::cell::Cell;
use std::rc::Rc;

use heimdall_types::{Choice, Invitation, LINK_EVENT, LinkState, Peer, Plan, Report};
use serde::Serialize;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use super::{CallError, NoArgs, call, in_app, log};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], js_name = listen, catch)]
    fn listen(event: &str, handler: &js_sys::Function) -> Result<js_sys::Promise, JsValue>;
}

/// These only read or write a file of the app itself.
const QUICK_MS: i32 = 15_000;
/// Two phones listing their saves, after a search. Only a safety net.
const COMPARE_MS: i32 = 300_000;
/// How long the app may outlive the invitation before the screen gives up on it.
const INVITATION_GRACE_MS: i32 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncFailure {
    /// The app said why.
    Said(String),
    /// Nothing understandable came back, so any save may have been copied.
    Unknown,
}

impl From<CallError> for SyncFailure {
    fn from(error: CallError) -> Self {
        match error {
            CallError::TimedOut | CallError::Unexpected => Self::Unknown,
            CallError::Refused(_) | CallError::Outside => Self::Said(error.into()),
        }
    }
}

pub async fn peer() -> Result<Option<Peer>, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::sync::peer().await;
    }
    Ok(call("peer", NoArgs {}, Some(QUICK_MS)).await?)
}

/// No timeout: Android may ask the person for permission first.
pub async fn invite() -> Result<Invitation, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::sync::invite().await;
    }
    Ok(call("invite", NoArgs {}, None).await?)
}

/// `valid_ms` is how long the invitation still lasts.
pub async fn wait_for_peer(valid_ms: i32) -> Result<Peer, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::sync::wait_for_peer().await;
    }
    let limit = valid_ms.saturating_add(INVITATION_GRACE_MS);
    Ok(call("wait_for_peer", NoArgs {}, Some(limit)).await?)
}

/// `None` when the person gave up. No timeout: the camera waits for the person.
pub async fn scan_invitation() -> Result<Option<Peer>, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::sync::scan_invitation().await;
    }
    Ok(call("scan_invitation", NoArgs {}, None).await?)
}

/// Best effort: whatever was under way also ends on its own.
pub async fn cancel_link() {
    if !in_app() {
        return;
    }
    if let Err(CallError::Refused(reason)) =
        call::<()>("cancel_link", NoArgs {}, Some(QUICK_MS)).await
    {
        log("cancel_link", &reason);
    }
}

pub async fn forget_peer() -> Result<(), String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::sync::forget_peer().await;
    }
    Ok(call("forget_peer", NoArgs {}, Some(QUICK_MS)).await?)
}

/// Unless `may_ask`, a missing permission is just a failure.
pub async fn compare(may_ask: bool) -> Result<Plan, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        may_ask: bool,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::sync::compare().await;
    }
    Ok(call("compare", Args { may_ask }, Some(COMPARE_MS)).await?)
}

/// No timeout: how long it takes depends on the saves, and the caller watches the events.
pub async fn sync(plan_id: String, choices: Vec<Choice>) -> Result<Report, SyncFailure> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        plan_id: String,
        choices: Vec<Choice>,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::sync::sync(plan_id, choices).await;
    }
    Ok(call("sync", Args { plan_id, choices }, None).await?)
}

/// Calls `handler` with every state of the connection until the page goes away,
/// starting with the current one: the screen may have been recreated during a copy.
pub async fn watch(handler: impl Fn(LinkState) + 'static) {
    #[cfg(feature = "samples")]
    if !in_app() {
        crate::samples::sync::watch(handler);
        return;
    }
    if !in_app() {
        return;
    }
    let handler = Rc::new(handler);
    let heard = Rc::new(Cell::new(false));
    let (on_event, heard_event) = (handler.clone(), heard.clone());
    let received = Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
        let state = js_sys::Reflect::get(&event, &"payload".into())
            .and_then(|payload| serde_wasm_bindgen::from_value(payload).map_err(JsValue::from));
        match state {
            Ok(state) => {
                heard_event.set(true);
                on_event(state);
            }
            Err(error) => log(LINK_EVENT, &error),
        }
    });
    let listening = match listen(LINK_EVENT, received.as_ref().unchecked_ref()) {
        Ok(promise) => JsFuture::from(promise).await,
        Err(error) => Err(error),
    };
    // Without the events the copy still works, it just shows no progress.
    if let Err(error) = listening {
        log(LINK_EVENT, &error);
    }
    // It listens for as long as the app is open.
    received.forget();
    let current = call::<LinkState>("link_state", NoArgs {}, Some(QUICK_MS)).await;
    // An event is newer than this answer.
    if heard.get() {
        return;
    }
    match current {
        Ok(state) => handler(state),
        Err(error) => log("link_state", &String::from(error).into()),
    }
}
