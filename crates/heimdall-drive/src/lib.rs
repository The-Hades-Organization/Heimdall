//! The saves on the person's own Google Drive, in the folder that only this app sees.

mod http;
mod reply;
mod shelf;
#[cfg(test)]
mod tests;

use std::fmt;

use heimdall_cloud::Work;

pub use shelf::DriveShelf;

/// What lets the app into the folder. Nothing prints it.
#[derive(Clone)]
pub struct Token(String);

impl Token {
    pub fn new(secret: String) -> Self {
        Self(secret)
    }

    /// For whoever has to tell Google Play services that it stopped working.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

/// Where the tokens come from. Neither call shows a screen: if only the person can go on,
/// the answer is `NeedsPerson`.
pub trait Tokens: Send + Sync {
    /// Called before every request, so it should answer from memory when it can.
    fn token(&self) -> Work<'_, Token>;

    /// Another token, after Drive refused this one.
    fn renew<'a>(&'a self, refused: &'a Token) -> Work<'a, Token>;
}
