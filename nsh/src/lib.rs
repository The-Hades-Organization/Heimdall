//! Heimdall drawn by Native Shell, on top of the Kotlin layer that the app already has.
//! For now with made-up saves.

mod bridge;
mod clock;
mod closing;
mod compare;
mod home;
mod icons;
mod pieces;
mod samples;
mod sheets;
mod theme;
mod ui;

// The texts and the decisions of the app, read from where they are until both interfaces
// share a crate. They draw nothing. What only the other interface uses is dead code here.
#[allow(dead_code)]
#[path = "../../frontend/src/outlook.rs"]
mod outlook;
#[allow(dead_code)]
#[path = "../../frontend/src/panel.rs"]
mod panel;
#[allow(dead_code)]
#[path = "../../frontend/src/text.rs"]
mod text;

use nsh_core::prelude::*;

#[native_module("heimdall/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    home::home()
}
