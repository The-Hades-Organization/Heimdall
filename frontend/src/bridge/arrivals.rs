//! Calls about the versions that the other phone left here.

use heimdall_types::{ARRIVAL_EVENT, Arrival, Copied};
use serde::Serialize;
use wasm_bindgen::prelude::*;

use super::{NoArgs, call, in_app, subscribe};

/// Reads the saves, and only if there is something waiting.
const LIST_MS: i32 = 60_000;
const QUICK_MS: i32 = 15_000;

pub async fn arrivals() -> Result<Vec<Arrival>, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return Ok(crate::samples::arrivals());
    }
    Ok(call("arrivals", NoArgs {}, Some(LIST_MS)).await?)
}

/// No timeout: giving up would not stop it.
pub async fn use_arrival(arrival: &Arrival) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        arrival: &'a Arrival,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return Ok(());
    }
    let copied: Copied = call("use_arrival", Args { arrival }, None).await?;
    copied.failure.map_or(Ok(()), Err)
}

pub async fn drop_arrival(arrival: &Arrival) -> Result<(), String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args<'a> {
        save_id: &'a str,
        fingerprint: &'a str,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return Ok(());
    }
    let args = Args {
        save_id: &arrival.comparison.save_id,
        fingerprint: &arrival.fingerprint,
    };
    Ok(call("drop_arrival", args, Some(QUICK_MS)).await?)
}

/// Calls `handler` whenever something arrives.
pub async fn watch(handler: impl Fn() + 'static) {
    if !in_app() {
        return;
    }
    let received = Closure::<dyn FnMut(JsValue)>::new(move |_| handler());
    subscribe(ARRIVAL_EVENT, received).await;
}
