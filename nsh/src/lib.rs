//! Heimdall drawn by Native Shell, on top of the Kotlin layer that the app already has.
//! For now with made-up saves.

mod bridge;
mod clock;
mod compare;
mod home;
mod pieces;
mod samples;
mod sheets;
mod theme;
mod ui;

use nsh_core::prelude::*;

#[native_module("heimdall/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    home::home()
}
