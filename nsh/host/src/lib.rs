//! What the app drawn by Native Shell has around `heimdall-engine`. No Native Shell and no
//! Android here, so that all of it runs in tests:
//!
//! - [`Phone`] is the host of the engine: it takes the calls to Kotlin and waits for their
//!   answers.
//! - [`Session`] is what goes on behind the main screen: it reads, compares and copies in
//!   the runtime of the process, so a copy does not depend on a screen being there.
//! - [`Screens`] is what is open over it, or in its place. Each one has its own file.

mod arrivals;
mod closing;
mod drive;
mod google;
mod pairing;
mod phone;
mod reading;
mod screens;
mod session;
mod setup;
mod store;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_drive;
#[cfg(test)]
mod tests_screens;
#[cfg(test)]
mod tests_together;

pub use arrivals::Arrivals;
pub use drive::{Drive, DriveWork, Task, WithDrive};
pub use google::{GoogleAccount, GoogleDrive, send_with_app_closed};
pub use pairing::{Code, Pairing};
pub use phone::{Kotlin, Phone, Waiting};
pub use reading::Reading;
pub use screens::{ScreenWork, Screens};
pub use session::{Cover, Keeper, Note, Session, Shelf, Work};
pub use setup::Setup;
pub use store::Closed;

/// Where the backups are, inside Documents. The prototype has its own.
pub const BACKUPS_FOLDER: &str = if cfg!(feature = "prototype") {
    "Heimdall-NSH"
} else {
    "Heimdall"
};
