//! Heimdall interface: the setup of this phone, its saves, their backups and the sync with the other phone.

mod ahead;
mod app;
mod arrivals;
mod backups;
mod bridge;
mod clock;
mod closing;
mod compare;
mod home;
mod icons;
mod link;
mod pairing;
mod problem;
mod restore;
#[cfg(feature = "samples")]
mod samples;
mod setup;
mod sheet;
mod shortcuts;
mod storage;
mod widgets;

use heimdall_view::{glance, outlook, panel, record, text};

fn main() {
    leptos::mount::mount_to_body(app::Root);
}
