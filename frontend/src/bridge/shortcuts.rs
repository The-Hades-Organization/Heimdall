//! Calls about what Heimdall shows outside the app.

use heimdall_types::{Glance, GlanceList, SHORTCUT_EVENT, Shortcuts, WidgetKind};
use leptos::task::spawn_local;
use serde::Serialize;
use wasm_bindgen::prelude::*;

use super::{CallError, NoArgs, call, in_app, log, subscribe};

/// None of these waits for the person.
const QUICK_MS: i32 = 15_000;

/// What the shortcuts say is a copy of the panel, so a failure is not worth a word to the
/// person. Returns whether it arrived.
pub async fn show_glance(glance: Glance) -> bool {
    #[derive(Serialize)]
    struct Args {
        glance: Glance,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        crate::samples::show_glance(&glance);
        return true;
    }
    if !in_app() {
        return false;
    }
    let shown = call::<()>("show_glance", Args { glance }, Some(QUICK_MS)).await;
    logged("show_glance", shown).is_some()
}

/// For the result of a copy that ends while the interface sleeps.
pub fn keep_list(list: GlanceList) {
    #[derive(Serialize)]
    struct Args {
        list: GlanceList,
    }
    if in_app() {
        spawn_local(async move {
            let kept = call::<()>("keep_list", Args { list }, Some(QUICK_MS)).await;
            logged("keep_list", kept);
        });
    }
}

/// `None` when it is not known what is there.
pub async fn shortcuts() -> Option<Shortcuts> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::shortcuts().await;
    }
    logged(
        "shortcuts",
        call("shortcuts", NoArgs {}, Some(QUICK_MS)).await,
    )
}

/// Whether it is there now. No timeout: Android asks the person.
pub async fn add_tile() -> Result<bool, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::add_shortcut().await;
    }
    Ok(call("add_tile", NoArgs {}, None).await?)
}

/// Whether Android asked the person, whose answer only `shortcuts` tells.
pub async fn add_widget(kind: WidgetKind) -> Result<bool, String> {
    #[derive(Serialize)]
    struct Args {
        kind: WidgetKind,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::add_widget(kind).await;
    }
    Ok(call("add_widget", Args { kind }, Some(QUICK_MS)).await?)
}

/// Whether the button of a shortcut opened the app. True only once for each tap.
pub async fn take_shortcut() -> bool {
    #[cfg(feature = "samples")]
    if !in_app() {
        return crate::samples::take_shortcut();
    }
    if !in_app() {
        return false;
    }
    let taken = call("take_shortcut", NoArgs {}, Some(QUICK_MS)).await;
    logged("take_shortcut", taken).unwrap_or(false)
}

/// Calls `handler` whenever a shortcut brings back the app that was already open.
pub async fn on_shortcut(handler: impl Fn() + 'static) {
    #[cfg(feature = "samples")]
    if !in_app() {
        crate::samples::on_shortcut(handler);
        return;
    }
    if in_app() {
        let received = Closure::<dyn FnMut(JsValue)>::new(move |_| handler());
        subscribe(SHORTCUT_EVENT, received).await;
    }
}

fn logged<T>(command: &str, reply: Result<T, CallError>) -> Option<T> {
    reply
        .inspect_err(|error| log(command, &error.describe()))
        .ok()
}
