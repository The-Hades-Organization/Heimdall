//! What can go wrong, told apart by what it says about the saves.

use std::fmt;

/// Why a command never ran. The text inside is for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// The phone does not know the key: never paired, or forgotten since.
    KeyRefused,
    /// Nobody at this port, or nobody that speaks ADB over TLS.
    Unreachable(String),
    /// The phone answered, but its shell could not start the program.
    CannotRun(String),
}

/// Why nobody knows what a command did. It may even be running still.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doubt {
    TimedOut,
    /// It wrote more than the caller takes.
    TooLarge,
    /// The connection fell, or the program ended badly. For the log.
    Unclear(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    /// Nothing happened, so trying again is safe.
    NotStarted(Obstacle),
    Unsure(Doubt),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairError {
    WrongCode,
    /// The pairing window closed, or the phone gave up. For the log.
    Unreachable(String),
}

impl fmt::Display for Obstacle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyRefused => f.write_str("the phone does not know the key"),
            Self::Unreachable(why) => write!(f, "no connection: {why}"),
            Self::CannotRun(why) => write!(f, "the shell could not start it: {why}"),
        }
    }
}

impl fmt::Display for Doubt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TimedOut => f.write_str("no answer in time"),
            Self::TooLarge => f.write_str("the answer is too large"),
            Self::Unclear(why) => f.write_str(why),
        }
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStarted(obstacle) => write!(f, "not started: {obstacle}"),
            Self::Unsure(doubt) => write!(f, "uncertain: {doubt}"),
        }
    }
}

impl fmt::Display for PairError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongCode => f.write_str("wrong pairing code"),
            Self::Unreachable(why) => write!(f, "no pairing: {why}"),
        }
    }
}

impl std::error::Error for Obstacle {}
impl std::error::Error for Doubt {}
impl std::error::Error for RunError {}
impl std::error::Error for PairError {}
