//! Saves left where another phone of the same person finds them later, even with the first
//! one off.
//!
//! Nothing here knows of Google, of Android or of the games. The place comes in through
//! [`Shelf`], and who may use it through [`Account`].

mod shelf;

pub use shelf::{Account, AccountState, Entry, Shelf, ShelfError, Work};
