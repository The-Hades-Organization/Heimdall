//! Heimdall interface: Shizuku setup, the saves on this phone, their details and their backups.

mod app;
mod backups;
mod bridge;
mod clock;
mod home;
mod icons;
mod panel;
mod problem;
mod restore;
#[cfg(feature = "samples")]
mod samples;
mod setup;
mod sheet;
mod storage;
mod text;

fn main() {
    leptos::mount::mount_to_body(app::Root);
}
