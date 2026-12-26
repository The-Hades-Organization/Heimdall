//! The program the app runs with the shell uid, through the ADB of this phone. One
//! process per request, with the request as its only argument.

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

use heimdall_privileged::{Phone, answer, log};

fn main() -> ExitCode {
    outlive_the_connection();
    let Some(phone) = phone() else {
        log("no folder to work on");
        return ExitCode::FAILURE;
    };
    let mut arguments = env::args_os().skip(1);
    let argument = arguments.next().filter(|_| arguments.next().is_none());
    let json = answer(&phone, argument.unwrap_or_default().as_encoded_bytes());

    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(json.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log(&format!("nobody took the answer: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// `adbd` sends SIGHUP when the connection falls, and a write cut in half is worse than
/// one nobody hears about. Rust already ignores SIGPIPE.
fn outlive_the_connection() {
    // SAFETY: no handler is installed, and this is still the only thread.
    let previous = unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
    if previous == libc::SIG_ERR {
        log(&format!("SIGHUP: {}", io::Error::last_os_error()));
    }
}

#[cfg(target_os = "android")]
fn phone() -> Option<Phone> {
    Some(Phone::here())
}

/// Out of a phone it only works on a folder made for a test.
#[cfg(not(target_os = "android"))]
fn phone() -> Option<Phone> {
    let folder = env::var_os("HEIMDALL_TEST_PHONE")?;
    Some(Phone::inside(folder.as_ref()))
}
