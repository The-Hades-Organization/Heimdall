//! The only two command lines sent to the shell of the phone.

use std::fmt;

/// Enough for any request, and far below what the system takes in one argument.
pub const MAX_ARGUMENT_BYTES: usize = 32 * 1024;
const MAX_PATH_BYTES: usize = 1024;
const MAX_PACKAGE_BYTES: usize = 255;

/// Text ready for the shell, made only of parts that mean nothing to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command(String);

/// A part that the shell could take for something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidCommand {
    Path,
    Argument,
    Package,
}

impl Command {
    /// Runs the program at `path` with one argument, in lowercase hexadecimal.
    pub fn program(path: &str, argument: &str) -> Result<Self, InvalidCommand> {
        if !is_plain_path(path) {
            return Err(InvalidCommand::Path);
        }
        let is_hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        if !(1..=MAX_ARGUMENT_BYTES).contains(&argument.len()) || !argument.bytes().all(is_hex) {
            return Err(InvalidCommand::Argument);
        }
        // Without `exec`, the shell could end before the program and take its answer.
        Ok(Self(format!("exec '{path}' {argument}")))
    }

    pub(crate) fn grant_secure_settings(package: &str) -> Result<Self, InvalidCommand> {
        let is_plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_');
        let starts_well = package.starts_with(|c: char| c.is_ascii_alphabetic());
        if !starts_well || package.len() > MAX_PACKAGE_BYTES || !package.bytes().all(is_plain) {
            return Err(InvalidCommand::Package);
        }
        Ok(Self(format!(
            "exec pm grant {package} android.permission.WRITE_SECURE_SETTINGS"
        )))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Absolute, with nothing to resolve and only what Android puts in the folder of an app.
fn is_plain_path(path: &str) -> bool {
    let is_plain =
        |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'~' | b'=' | b'+');
    path.len() <= MAX_PATH_BYTES
        && path.strip_prefix('/').is_some_and(|rest| {
            rest.split('/')
                .all(|part| !matches!(part, "" | "." | "..") && part.bytes().all(is_plain))
        })
}

impl fmt::Display for InvalidCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Path => "the path of the program is not plain",
            Self::Argument => "the argument is not short hexadecimal",
            Self::Package => "the package name is not plain",
        })
    }
}

impl std::error::Error for InvalidCommand {}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM: &str =
        "/data/app/~~Zk-1_x==/dev.hades.heimdall-Qw9_-g==/lib/arm64/libheimdall_privileged.so";

    #[test]
    fn a_path_of_android_is_quoted() {
        let command = Command::program(PROGRAM, "7b22").unwrap();
        assert_eq!(command.as_str(), format!("exec '{PROGRAM}' 7b22"));
    }

    #[test]
    fn a_path_the_shell_could_read_otherwise_is_refused() {
        let long = format!("/{}", "a".repeat(MAX_PATH_BYTES));
        for path in [
            "", "/", "a/b", "/a//b", "/a/", "/a/../b", "/a/./b", "/a'b", "/a b", "/a$b", "/a\nb",
            "/a\0b", "/a;b", "/a\\b", "/á", &long,
        ] {
            let refused = Command::program(path, "00");
            assert_eq!(refused, Err(InvalidCommand::Path), "{path:?}");
        }
    }

    #[test]
    fn only_short_lowercase_hexadecimal_is_an_argument() {
        let longest = "a".repeat(MAX_ARGUMENT_BYTES);
        assert!(Command::program(PROGRAM, &longest).is_ok());
        for argument in ["", "0g", "AB", "00 00", "$(id)", &format!("{longest}a")] {
            let refused = Command::program(PROGRAM, argument);
            assert_eq!(refused, Err(InvalidCommand::Argument));
        }
    }

    #[test]
    fn only_a_package_name_is_granted_anything() {
        let command = Command::grant_secure_settings("dev.hades.heimdall").unwrap();
        assert_eq!(
            command.as_str(),
            "exec pm grant dev.hades.heimdall android.permission.WRITE_SECURE_SETTINGS"
        );
        let long = "a".repeat(MAX_PACKAGE_BYTES + 1);
        for package in ["", "-r", ".a", "a b", "a;id", "a'", &long] {
            let refused = Command::grant_secure_settings(package);
            assert_eq!(refused, Err(InvalidCommand::Package), "{package:?}");
        }
    }
}
