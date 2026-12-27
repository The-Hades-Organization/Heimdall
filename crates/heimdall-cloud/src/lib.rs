//! Saves left where another phone of the same person finds them later, even with the first
//! one off.
//!
//! Nothing here knows of Google, of Android or of the games. The place comes in through
//! [`Shelf`], and who may use it through [`Account`].
//!
//! A version is two files that never change: its content, and then a small manifest. Without
//! both, whole, it does not exist. A phone only writes files of its own, and deletes none but
//! those: see `clean.rs`.

mod clean;
#[cfg(any(test, feature = "testing"))]
mod folder;
mod format;
mod history;
mod mailbox;
mod shelf;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_unchanged;

pub use clean::{Cleaned, KEPT};
#[cfg(any(test, feature = "testing"))]
pub use folder::FolderShelf;
pub use format::{File, MAX_CONTENT, Package};
pub use history::{Histories, History, Relation};
pub use mailbox::{Listing, MailError, Mailbox, Offered, Sent};
pub use shelf::{Account, AccountState, Entry, Shelf, ShelfError, Work};
