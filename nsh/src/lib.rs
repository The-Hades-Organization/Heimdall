//! Heimdall drawn by Native Shell, on top of the Kotlin layer that the app already has.

mod ahead;
mod arrivals;
mod backups;
#[cfg(not(feature = "samples"))]
mod bridge;
mod cards;
mod clock;
mod compare;
mod dialogs;
mod drive;
mod help;
mod home;
mod keeping;
#[cfg(not(feature = "samples"))]
mod keeping_live;
#[cfg(feature = "samples")]
mod keeping_samples;
#[cfg(not(feature = "samples"))]
mod live;
mod menu;
mod pairing;
mod pieces;
#[cfg(feature = "samples")]
mod samples;
#[cfg(feature = "samples")]
mod scenes;
mod screens;
mod setup;
mod sheets;
mod shortcuts;
#[cfg(feature = "samples")]
mod stages;
mod theme;
mod ui;
mod widgets;

use nsh_core::prelude::*;

#[native_module("heimdall/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
    #[cfg(feature = "samples")]
    registry.assets(assets!());
}

#[cfg(not(feature = "samples"))]
#[component]
pub fn App() -> impl IntoElement {
    home::home()
}

/// The pictures are taken on a desktop, where only a window of the app shows.
#[cfg(feature = "samples")]
#[component]
pub fn App() -> impl IntoElement {
    nsh_core::element::desktop::window()
        .id("main")
        .title("Heimdall")
        .default_size(untracked(window))
        .content(home::home)
}
