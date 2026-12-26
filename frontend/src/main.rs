//! Heimdall interface: Shizuku setup, the saves on this phone, their backups and the sync with the other phone.

mod app;
mod backups;
mod bridge;
mod clock;
mod compare;
mod glance;
mod home;
mod icons;
mod link;
mod outlook;
mod pairing;
mod panel;
mod problem;
mod restore;
#[cfg(feature = "samples")]
mod samples;
mod setup;
mod sheet;
mod shortcuts;
mod storage;
mod text;

fn main() {
    leptos::mount::mount_to_body(app::Root);
}
