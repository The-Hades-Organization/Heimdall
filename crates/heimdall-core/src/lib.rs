//! Heimdall core: finds, reads, backs up and restores the saves. No Android and no Tauri.

pub mod backup;
pub mod closing;
pub mod saves;
pub mod transfer;

use std::io::{self, Write};

/// For whoever reads the log of the app. Unlike `eprintln`, it does not panic when the
/// connection is gone, which would stop the work.
pub fn log(line: &str) {
    writeln!(io::stderr(), "{line}").ok();
}
