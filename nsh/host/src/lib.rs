//! What the app drawn by Native Shell has around `heimdall-engine`. No Native Shell and no
//! Android here, so that all of it runs in tests:
//!
//! - [`Phone`] is the host of the engine: it takes the calls to Kotlin and waits for their
//!   answers.
//! - [`Session`] is what goes on behind the main screen: it reads, compares and copies in
//!   the runtime of the process, so a copy does not depend on a screen being there.

mod phone;
mod reading;
mod session;
mod store;
#[cfg(test)]
mod tests;

pub use phone::{Kotlin, Phone, Waiting};
pub use reading::Reading;
pub use session::{Cover, Keeper, Note, Session, Shelf, Work};
pub use store::Closed;

/// Where the backups of this app are, inside Documents. Today's app has its own.
pub const BACKUPS_FOLDER: &str = "Heimdall-NSH";
