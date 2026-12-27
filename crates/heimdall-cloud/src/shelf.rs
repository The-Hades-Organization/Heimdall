//! The contract with whoever keeps the files.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Boxed, so that a place can be chosen while the app runs. `Box::pin(async move { .. })`
/// makes one.
pub type Work<'a, T> = Pin<Box<dyn Future<Output = Result<T, ShelfError>> + Send + 'a>>;

/// A file that is whole on the shelf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub size: u64,
    /// Lowercase hexadecimal, as the shelf computed it. `None` if it does not say.
    pub sha256: Option<String>,
    /// By the clock of the shelf, in milliseconds since 1970.
    pub created_ms: u64,
}

/// A place with files that never change: they are created whole, read and deleted.
///
/// Every call may be dropped halfway, and may have been carried out even so. None waits
/// for a person. Names may repeat, and mean nothing to the shelf. No name nor content goes
/// to a log.
pub trait Shelf: Send + Sync {
    /// Every file, following the pages. An incomplete list is an error, never a shorter
    /// list. It may still miss what was created a moment ago.
    fn list(&self) -> Work<'_, Vec<Entry>>;

    /// Ids to create files with, so that a repeated upload does not duplicate.
    fn reserve(&self, count: usize) -> Work<'_, Vec<String>>;

    /// Creates a file. If the id exists already, it is a success only when the content is
    /// the same. Success means that the shelf has all of it.
    fn put<'a>(&'a self, id: &'a str, name: &'a str, content: &'a [u8]) -> Work<'a, Entry>;

    /// Refuses above `limit` bytes, while reading, whatever size was announced.
    fn get<'a>(&'a self, id: &'a str, limit: u64) -> Work<'a, Vec<u8>>;

    /// `NotFound` if there is no such file, also when a repeated call finds it gone.
    fn delete<'a>(&'a self, id: &'a str) -> Work<'a, ()>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShelfError {
    Offline,
    /// The person has to sign in or allow again.
    NeedsPerson,
    Full,
    NotFound,
    /// Try later; never treated as success.
    Busy,
    /// Another failure. For the log, with no name of a save and no token.
    Other(String),
}

impl fmt::Display for ShelfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline => f.write_str("offline"),
            Self::NeedsPerson => f.write_str("needs the person"),
            Self::Full => f.write_str("full"),
            Self::NotFound => f.write_str("not found"),
            Self::Busy => f.write_str("busy"),
            Self::Other(reason) => f.write_str(reason),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountState {
    /// This phone cannot sign in, for example without Google Play services.
    Unavailable,
    SignedOut,
    /// It was signed in, and only the person can go on.
    NeedsPerson,
    SignedIn,
}

/// The account whose shelf is used. Knowing the state and getting the shelf never put
/// anything on the screen.
pub trait Account: Send + Sync {
    /// What is known without the network.
    fn state(&self) -> Work<'_, AccountState>;

    /// Shows the screens of the account. Only when the person asked. `NeedsPerson` if they
    /// gave up.
    fn sign_in(&self) -> Work<'_, ()>;

    /// Forgets the account on this phone. Deletes no file, and does not take away what the
    /// person allowed, which would sign out the other phones too.
    fn sign_out(&self) -> Work<'_, ()>;

    /// The shelf of whoever is signed in at each call. Without an account, every call to
    /// it says `NeedsPerson`.
    fn shelf(&self) -> Arc<dyn Shelf>;
}
