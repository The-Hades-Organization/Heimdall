//! Calls about the work with the app closed.

use heimdall_types::Ahead;
use serde::Serialize;

#[cfg(feature = "samples")]
use super::in_app;
use super::{NoArgs, call};

const QUICK_MS: i32 = 15_000;

pub async fn works_ahead() -> Result<Ahead, String> {
    #[cfg(feature = "samples")]
    if !in_app() {
        return Ok(crate::samples::works_ahead());
    }
    Ok(call("works_ahead", NoArgs {}, Some(QUICK_MS)).await?)
}

pub async fn set_works_ahead(on: bool, sends: bool) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        on: bool,
        sends: bool,
    }
    #[cfg(feature = "samples")]
    if !in_app() {
        return Ok(());
    }
    Ok(call("set_works_ahead", Args { on, sends }, Some(QUICK_MS)).await?)
}
