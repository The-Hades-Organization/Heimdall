//! Spike: one screen of Heimdall drawn by Native Shell, on top of the Kotlin layer
//! that the app already has.

mod bridge;
mod home;
mod palette;
mod samples;

use nsh_core::prelude::*;

#[native_module("heimdall/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    home::home()
}
