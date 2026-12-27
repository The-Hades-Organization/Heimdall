//! Heimdall interface: the setup of this phone, its saves, their backups and the sync with the other phone.

mod ahead;
mod app;
mod arrivals;
mod backups;
mod bridge;
mod clock;
mod closing;
mod compare;
mod glance;
mod home;
mod icons;
mod link;
mod outlook;
mod pairing;
mod panel;
mod problem;
mod record;
mod restore;
#[cfg(feature = "samples")]
mod samples;
mod setup;
mod sheet;
mod shortcuts;
mod storage;
mod text;
mod widgets;

fn main() {
    leptos::mount::mount_to_body(app::Root);
}
