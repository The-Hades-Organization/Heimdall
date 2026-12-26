//! Heimdall interface: Shizuku setup, the saves on this phone and their details.

mod app;
mod bridge;
mod clock;
mod home;
mod icons;
mod panel;
#[cfg(feature = "samples")]
mod samples;
mod setup;
mod sheet;
mod storage;
mod text;

fn main() {
    leptos::mount::mount_to_body(app::Root);
}
