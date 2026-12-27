//! Heimdall drawn by Native Shell, on top of the Kotlin layer that the app already has.

#[cfg(not(feature = "samples"))]
mod bridge;
mod clock;
mod compare;
mod home;
#[cfg(not(feature = "samples"))]
mod live;
mod pieces;
#[cfg(feature = "samples")]
mod samples;
#[cfg(feature = "samples")]
mod scenes;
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
